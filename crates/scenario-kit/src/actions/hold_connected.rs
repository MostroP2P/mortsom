//! The seller's escrow paid from the wallet Mortsom connected the app to.
use super::hold::{InFlight, accept_in_flight};
use super::hold_budget::PreparedReservation;
use super::*;
use crate::app_wallet::{AppWallet, WalletDisposition, WalletMethod};
use crate::context::NodeWallet;
use mortsom_common::Secret;

/// The app pays the hold invoice from its connected wallet.
///
/// The invoice is read off the pay screen first, journaled and authorized
/// for exactly its hash and the sats reserved, and only then is the app
/// asked to pay: the wallet pays nothing the run did not reserve. An
/// authorization the wallet did not use is withdrawn however the step ends.
/// The node underneath holds the HTLC until release, exactly as on the
/// manual path, so funding again ends with the payment accepted in flight.
pub(super) async fn pay(
    ctx: &Context,
    actor: Actor,
    order: &OrderReference,
    mut prepared: PreparedReservation<'_>,
    node: &dyn NodeWallet,
    wallet: &dyn AppWallet,
) -> Result<PaymentObservation, ScenarioError> {
    let session = ctx.actor(actor)?;
    let device = session.device(ctx.ui_timeout);
    let hold = read_and_journal(ctx, actor, order, &mut prepared, node).await?;
    prepared.payment_may_start(Some(hold.hash.clone()))?;
    let authorization = Authorization::grant(wallet, &hold.hash, hold.amount_sats);
    let outcome = ctx
        .adapter
        .pay_with_connected_wallet(&device, order)
        .await?;
    let reservation = prepared.into_reservation();
    if matches!(
        outcome,
        mortsom_app_contract::WalletPayment::FellBackToManual { .. }
    ) {
        mark_in_flight(ctx, &reservation, Some(hold.hash.clone()));
        return Err(ScenarioError::product(format!(
            "the app fell back to manual payment for order {}; its wallet answered: {}",
            order.id,
            describe_attempts(wallet, &hold.hash)
        )));
    }
    let text = format!(
        "paid hold invoice for order {} from the connected wallet (hash {})",
        order.id,
        short(&hold.hash)
    );
    record_step(ctx, actor, "pay-hold-invoice", text).await;
    let observation = accept_in_flight(
        ctx,
        actor,
        order,
        InFlight {
            key: &order.id,
            wallet_label: &session.wallet_label,
            reservation,
            hash: hold.hash.clone(),
            what: "hold invoice",
            then: "settlement follows release",
        },
    )
    .await?;
    expect_paid_through(wallet, &hold.hash)?;
    // Held until the wallet is seen to have paid, so a request that has not
    // reached it yet cannot pay after the step failed.
    drop(authorization);
    Ok(observation)
}

/// A hold invoice the app showed, journaled for its order.
pub(super) struct JournaledHold {
    /// The invoice itself, protected from every artifact.
    pub invoice: Secret,
    /// Its payment hash.
    pub hash: String,
    /// The sats reserved for it, routing fees included.
    pub amount_sats: u64,
}

/// Reads the hold invoice off `actor`'s pay screen, requotes the
/// reservation to it and journals the payment as expected, before anything
/// may pay it.
pub(super) async fn read_and_journal(
    ctx: &Context,
    actor: Actor,
    order: &OrderReference,
    prepared: &mut PreparedReservation<'_>,
    node: &dyn NodeWallet,
) -> Result<JournaledHold, ScenarioError> {
    let session = ctx.actor(actor)?;
    let shown = ctx
        .adapter
        .pay_hold_invoice(
            &session.device(ctx.ui_timeout),
            order,
            PaymentPath::ExternalWallet,
        )
        .await?;
    let invoice = shown.invoice.ok_or_else(|| {
        ScenarioError::product("the app did not expose the hold invoice; it cannot be paid")
    })?;
    ctx.protect(&invoice);
    let hash = payment_hash_of(&invoice).map_err(|e| ScenarioError::product(e.to_string()))?;
    let amount_sats = prepared.requote(&invoice, node.routing_fee_cap_sats())?;
    ctx.journal
        .record(RecoveryEvent::PaymentExpected {
            order_id: order.id.clone(),
            wallet: actor.as_str().into(),
            hash: hash.clone(),
            incoming: false,
            amount_sats,
            bond: false,
        })
        .map_err(ScenarioError::environment)?;
    Ok(JournaledHold {
        invoice,
        hash,
        amount_sats,
    })
}

/// Records a checkpoint of `actor`'s screen and a timeline step saying
/// `text`.
pub(super) async fn record_step(ctx: &Context, actor: Actor, name: &str, text: String) {
    let Ok(session) = ctx.actor(actor) else {
        return;
    };
    let step = ctx
        .evidence
        .checkpoint(actor.as_str(), name, session.ui.as_ref())
        .await;
    ctx.timeline
        .push(TimelineKind::Step, Some(actor.as_str()), text, Some(step));
}

/// One payment the wallet may make, withdrawn when the step that gave it
/// ends, however it ends: a step that errors, falls back or is cancelled,
/// even after the app showed the trade paid, leaves nothing payable. The
/// wallet drops an authorization it used, so withdrawing it then changes
/// nothing.
struct Authorization<'a> {
    wallet: &'a dyn AppWallet,
    hash: String,
}

impl<'a> Authorization<'a> {
    fn grant(wallet: &'a dyn AppWallet, hash: &str, max_sats: u64) -> Self {
        wallet.authorize_payment(hash, max_sats);
        Self {
            wallet,
            hash: hash.to_owned(),
        }
    }
}

impl Drop for Authorization<'_> {
    fn drop(&mut self) {
        self.wallet.revoke_payment(&self.hash);
    }
}

/// How the connected wallet disposed of each attempt to pay `hash`.
pub(super) fn describe_attempts(wallet: &dyn AppWallet, hash: &str) -> String {
    let attempts: Vec<String> = wallet
        .requests()
        .iter()
        .filter(|r| r.method == WalletMethod::PayInvoice && r.payment_hash.as_deref() == Some(hash))
        .map(|r| format!("{:?}", r.disposition))
        .collect();
    if attempts.is_empty() {
        "no payment request reached it".into()
    } else {
        attempts.join(", ")
    }
}

/// The node paid, and the connected wallet must be what told it to: a
/// payment that reached the node another way is not the path under test.
pub(super) fn expect_paid_through(wallet: &dyn AppWallet, hash: &str) -> Result<(), ScenarioError> {
    let served = wallet.requests().iter().any(|r| {
        r.method == WalletMethod::PayInvoice
            && r.disposition == WalletDisposition::Served
            && r.payment_hash.as_deref() == Some(hash)
    });
    if served {
        Ok(())
    } else {
        Err(ScenarioError::product(format!(
            "the hold invoice {} was paid, but not through the app's connected wallet",
            short(hash)
        )))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::app_wallet::WalletRequest;
    use crate::test_support::LoggedWallet;

    fn request(disposition: WalletDisposition, hash: &str) -> WalletRequest {
        WalletRequest {
            method: WalletMethod::PayInvoice,
            payment_hash: Some(hash.into()),
            amount_sats: Some(1_000),
            disposition,
        }
    }

    #[test]
    fn an_authorization_is_withdrawn_when_its_step_ends() {
        let wallet = LoggedWallet::default();

        drop(Authorization::grant(&wallet, "aa", 10));

        assert_eq!(
            *wallet.authorized.lock().unwrap(),
            vec![("aa".to_owned(), 10)]
        );
        assert_eq!(*wallet.revoked.lock().unwrap(), vec!["aa".to_owned()]);
    }

    #[test]
    fn a_payment_counts_only_when_the_connected_wallet_served_that_hash() {
        let wallet = LoggedWallet::default();
        wallet.log.lock().unwrap().extend([
            request(WalletDisposition::Refused("RESTRICTED".into()), "aa"),
            request(WalletDisposition::Served, "bb"),
        ]);

        assert!(expect_paid_through(&wallet, "bb").is_ok());
        let refused = expect_paid_through(&wallet, "aa").unwrap_err();
        assert!(refused.message.contains("not through"), "{refused}");
        assert!(expect_paid_through(&wallet, "cc").is_err());
    }
}
