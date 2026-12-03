//! The seller's escrow paid from the wallet Mortsom connected the app to.
use super::hold::{InFlight, accept_in_flight};
use super::hold_budget::PreparedReservation;
use super::*;
use crate::app_wallet::{AppWallet, WalletDisposition, WalletMethod};
use crate::context::NodeWallet;

/// The app pays the hold invoice from its connected wallet.
///
/// The invoice is read off the pay screen first, journaled and authorized
/// for exactly its hash and the sats reserved, and only then is the app
/// asked to pay: the wallet pays nothing the run did not reserve. The node
/// underneath holds the HTLC until release, exactly as on the manual path,
/// so funding again ends with the payment accepted in flight.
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
    let shown = ctx
        .adapter
        .pay_hold_invoice(&device, order, PaymentPath::ExternalWallet)
        .await?;
    let invoice = shown.invoice.as_ref().ok_or_else(|| {
        ScenarioError::product("the app did not expose the hold invoice; it cannot be authorized")
    })?;
    ctx.protect(invoice);
    let hash = payment_hash_of(invoice).map_err(|e| ScenarioError::product(e.to_string()))?;
    let amount_sats = prepared.requote(invoice, node.routing_fee_cap_sats())?;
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
    prepared.payment_may_start(Some(hash.clone()))?;
    wallet.authorize_payment(&hash, amount_sats);
    ctx.adapter
        .pay_with_connected_wallet(&device, order)
        .await?;
    let reservation = prepared.into_reservation();
    let step = ctx
        .evidence
        .checkpoint(actor.as_str(), "pay-hold-invoice", session.ui.as_ref())
        .await;
    ctx.timeline.push(
        TimelineKind::Step,
        Some(actor.as_str()),
        format!(
            "paid hold invoice for order {} from the connected wallet (hash {})",
            order.id,
            short(&hash)
        ),
        Some(step),
    );
    let observation = accept_in_flight(
        ctx,
        actor,
        order,
        InFlight {
            key: &order.id,
            wallet_label: &session.wallet_label,
            reservation,
            hash: hash.clone(),
            what: "hold invoice",
            then: "settlement follows release",
        },
    )
    .await?;
    expect_paid_through(wallet, &hash)?;
    Ok(observation)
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
