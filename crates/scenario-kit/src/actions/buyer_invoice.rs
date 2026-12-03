//! Exact payout invoice preparation before the public submission action.
use mortsom_app_contract::OrderReference;
use mortsom_common::Actor;
use mortsom_common::Secret;
use mortsom_observers::wallet::{amount_msats_of, expiry_secs_of, payment_hash_of};

use super::short;
use crate::app_wallet::{AppWallet, WalletDisposition, WalletMethod, WalletRequest};
use crate::{Context, ScenarioError, journal::RecoveryEvent};

/// Which invoice the buyer's node issues for the payout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuyerInvoice {
    /// An ordinary invoice the daemon can pay at once.
    Standard,
    /// An invoice that stops being payable `secs` after issue; below the
    /// daemon's declared floor it is refused at submission.
    Expiring {
        /// Lifetime in seconds.
        secs: u64,
    },
    /// A hold invoice: the daemon's payment is accepted and then held,
    /// unresolved, until the scenario settles it.
    Hold,
    /// An ordinary invoice from the buyer's node, typed into the manual
    /// form even though the app has a connected wallet: what a buyer does
    /// once that wallet failed to produce one.
    TypedByHand,
}

pub(super) struct Prepared {
    pub invoice: Option<Secret>,
    pub(super) expected: Option<(String, u64)>,
}

impl Prepared {
    /// The hash the node issued, when Mortsom holds the buyer's node.
    pub(super) fn hash(&self) -> Option<&str> {
        self.expected.as_ref().map(|(hash, _)| hash.as_str())
    }
}

pub(super) async fn prepare(
    ctx: &Context,
    actor: Actor,
    order: &OrderReference,
    kind: BuyerInvoice,
) -> Result<Prepared, ScenarioError> {
    // An app with a connected wallet asks it for the invoice itself; the
    // node it lands on is checked afterwards ([`confirm_from_app_wallet`]).
    let connected = ctx.app_wallet(actor).is_some() && kind == BuyerInvoice::Standard;
    let Some(node) = ctx.node_wallet(actor).filter(|_| !connected) else {
        return Ok(Prepared {
            invoice: None,
            expected: None,
        });
    };
    let session = ctx.actor(actor)?;
    let device = session.device(ctx.ui_timeout);
    let requested = ctx.adapter.buyer_invoice_amount(&device, order).await?;
    validate_request(requested, payout_cap(ctx, order))?;
    let memo = format!("mortsom {}", order.id);
    let invoice = match kind {
        BuyerInvoice::Standard | BuyerInvoice::TypedByHand => {
            node.make_invoice(requested, &memo).await
        }
        BuyerInvoice::Expiring { secs } => node.make_invoice_expiring(requested, &memo, secs).await,
        BuyerInvoice::Hold => node.make_hold_invoice(requested, &memo).await,
    }
    .map_err(ScenarioError::environment)?;
    ctx.protect(&invoice);
    let hash = validate_invoice(&invoice, requested)?;
    if let BuyerInvoice::Expiring { secs } = kind {
        validate_expiry(&invoice, secs)?;
    }
    ctx.journal
        .record(RecoveryEvent::PaymentExpected {
            order_id: order.id.clone(),
            wallet: actor.as_str().into(),
            hash: hash.clone(),
            incoming: true,
            amount_sats: requested,
            bond: false,
        })
        .map_err(ScenarioError::environment)?;
    if ctx.adapter.buyer_invoice_amount(&device, order).await? != requested {
        return Err(ScenarioError::product(
            "requested buyer invoice amount changed before submission",
        ));
    }
    Ok(Prepared {
        invoice: Some(invoice),
        expected: Some((hash, requested)),
    })
}

/// The invoice the app generated through its connected wallet must be one
/// that wallet issued on the actor's node, within the order, and that no
/// other order handed in: anything else would be a payout Mortsom cannot
/// observe or recover. The app asks its wallet the moment it takes the
/// order, often before the run reaches this step, and shows the invoice
/// only for the moment before it submits it; when that readout was missed
/// the wallet's own record names it, provided exactly one is unclaimed.
/// Once proven it is claimed, journaled like an invoice Mortsom issued
/// itself, and its hash returned. `from_wallet` is false when the run
/// supplied the invoice, which is then the one returned.
pub(super) fn confirm_from_app_wallet(
    ctx: &Context,
    actor: Actor,
    order: &OrderReference,
    readout: Option<&str>,
    from_wallet: bool,
) -> Result<Option<String>, ScenarioError> {
    let Some(wallet) = ctx.app_wallet(actor).filter(|_| from_wallet) else {
        return Ok(readout.map(str::to_owned));
    };
    let chosen = unclaimed_invoice(wallet.as_ref(), readout)?;
    let hash = chosen.payment_hash.clone().unwrap_or_default();
    let amount = chosen.amount_sats.unwrap_or(0);
    validate_request(amount, payout_cap(ctx, order))?;
    if !wallet.claim_invoice(&hash) {
        return Err(ScenarioError::product(format!(
            "the buyer invoice {} was already handed in for another order",
            short(&hash)
        )));
    }
    ctx.journal
        .record(RecoveryEvent::PaymentExpected {
            order_id: order.id.clone(),
            wallet: actor.as_str().into(),
            hash: hash.clone(),
            incoming: true,
            amount_sats: amount,
            bond: false,
        })
        .map_err(ScenarioError::environment)?;
    Ok(Some(hash))
}

/// The issued invoice no order has handed in yet that the app submitted:
/// the one its readout names, or the only one when the readout was missed.
fn unclaimed_invoice(
    wallet: &dyn AppWallet,
    readout: Option<&str>,
) -> Result<WalletRequest, ScenarioError> {
    let log = wallet.requests();
    let unclaimed: Vec<&WalletRequest> = issued(&log)
        .filter(|r| {
            !r.payment_hash
                .as_deref()
                .is_some_and(|h| wallet.is_claimed(h))
        })
        .collect();
    let chosen = match (readout, unclaimed.as_slice()) {
        (Some(hash), _) => unclaimed
            .iter()
            .find(|r| r.payment_hash.as_deref() == Some(hash))
            .copied(),
        (None, [only]) => Some(*only),
        (None, _) => None,
    };
    chosen.cloned().ok_or_else(|| {
        ScenarioError::product(format!(
            "the app handed in a buyer invoice that is not the one unclaimed invoice its \
             connected wallet issued ({} unclaimed)",
            unclaimed.len()
        ))
    })
}

/// The invoices a wallet issued, in order.
fn issued(log: &[WalletRequest]) -> impl Iterator<Item = &WalletRequest> {
    log.iter().filter(|r| {
        r.method == WalletMethod::MakeInvoice
            && r.disposition == WalletDisposition::Served
            && r.payment_hash.is_some()
    })
}

/// A fixed order's payout can never exceed the sats the maker named. An
/// order the daemon prices (market, range) has no such number: there the
/// bound is the per-order spend cap the operator set.
fn payout_cap(ctx: &Context, order: &OrderReference) -> u64 {
    if order.priced_by_daemon {
        ctx.budget
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .caps()
            .max_order_sats
    } else {
        ctx.amount_sats
    }
}

fn validate_request(requested: u64, cap: u64) -> Result<(), ScenarioError> {
    if requested == 0 || requested > cap || requested.checked_mul(1000).is_none() {
        return Err(ScenarioError::product(
            "requested buyer invoice amount is zero or exceeds the order cap",
        ));
    }
    Ok(())
}

/// The node must have encoded the lifetime that was asked for: a scenario
/// about the daemon's expiry floor proves nothing with a default lifetime.
fn validate_expiry(invoice: &Secret, secs: u64) -> Result<(), ScenarioError> {
    let encoded =
        expiry_secs_of(invoice).map_err(|_| ScenarioError::wallet("invalid buyer invoice"))?;
    if encoded != secs {
        return Err(ScenarioError::wallet(format!(
            "buyer invoice encodes a {encoded}s lifetime, not the {secs}s requested"
        )));
    }
    Ok(())
}

fn validate_invoice(invoice: &Secret, requested: u64) -> Result<String, ScenarioError> {
    let amount =
        amount_msats_of(invoice).map_err(|_| ScenarioError::wallet("invalid buyer invoice"))?;
    let expected = requested
        .checked_mul(1000)
        .ok_or_else(|| ScenarioError::wallet("buyer invoice amount overflows millisatoshis"))?;
    if amount != Some(expected) {
        return Err(ScenarioError::wallet(
            "buyer invoice does not encode the exact requested amount",
        ));
    }
    payment_hash_of(invoice)
        .map_err(|_| ScenarioError::wallet("invalid buyer invoice payment hash"))
}

pub(super) fn verify_returned(
    prepared: &Prepared,
    returned: Option<&Secret>,
) -> Result<Option<String>, ScenarioError> {
    match (&prepared.expected, returned) {
        (Some((expected_hash, amount)), Some(invoice)) => {
            let hash = validate_invoice(invoice, *amount)?;
            if &hash != expected_hash {
                return Err(ScenarioError::product(
                    "app returned a different buyer invoice payment hash",
                ));
            }
            Ok(Some(hash))
        }
        (Some(_), None) => Err(ScenarioError::product(
            "app did not return the supplied buyer invoice",
        )),
        (None, Some(invoice)) => payment_hash_of(invoice)
            .map(Some)
            .map_err(|_| ScenarioError::product("app returned an invalid buyer invoice")),
        (None, None) => Ok(None),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    const INVOICE: &str = "lnbc2500u1pvjluezsp5zyg3zyg3zyg3zyg3zyg3zyg3zyg3zyg3zyg3zyg3zyg3zyg3zygspp5qqqsyqcyq5rqwzqfqqqsyqcyq5rqwzqfqqqsyqcyq5rqwzqfqypqdq5xysxxatsyp3k7enxv4jsxqzpu9qrsgquk0rl77nj30yxdy8j9vdx85fkpmdla2087ne0xh8nhedh8w27kyke0lp53ut353s06fv3qfegext0eh0ymjpf39tuven09sam30g4vgpfna3rh";

    #[test]
    fn requested_amount_can_deduct_fees_but_cannot_exceed_the_order_cap() {
        assert!(validate_request(999, 1000).is_ok());
        for amount in [0, 1001, u64::MAX] {
            assert!(validate_request(amount, 1000).is_err());
        }
    }

    #[test]
    fn returned_invoice_must_match_both_the_supplied_hash_and_exact_amount() {
        let invoice = Secret::new(INVOICE);
        let hash = validate_invoice(&invoice, 250_000).unwrap();
        let mut prepared = Prepared {
            invoice: Some(invoice.clone()),
            expected: Some((hash.clone(), 250_000)),
        };
        assert_eq!(
            verify_returned(&prepared, Some(&invoice)).unwrap(),
            Some(hash)
        );
        assert!(verify_returned(&prepared, None).is_err());
        prepared.expected = Some(("different hash".into(), 250_000));
        assert!(verify_returned(&prepared, Some(&invoice)).is_err());
        prepared.expected = Some((payment_hash_of(&invoice).unwrap(), 249_999));
        assert!(verify_returned(&prepared, Some(&invoice)).is_err());
        let error = validate_invoice(&Secret::new("secret-invalid-invoice"), 1).unwrap_err();
        assert!(!error.message.contains("secret-invalid-invoice"));
    }

    /// The reference invoice encodes a one-minute lifetime; asking for
    /// anything else must be caught before submission.
    #[test]
    fn a_requested_lifetime_the_node_did_not_encode_is_refused() {
        let invoice = Secret::new(INVOICE);
        assert!(validate_expiry(&invoice, 60).is_ok());
        let error = validate_expiry(&invoice, 120).unwrap_err();
        assert!(error.message.contains("60s lifetime"), "{error}");
        assert!(validate_expiry(&Secret::new("not-an-invoice"), 120).is_err());
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod connected_tests {
    use std::sync::{Arc, Mutex};

    use mortsom_app_contract::{OrderKind, OrderState};

    use super::*;
    use crate::app_wallet::WalletRequest;
    use crate::test_support::{LoggedWallet, StateAdapter, context};

    fn order() -> OrderReference {
        OrderReference {
            id: "o1".into(),
            kind: Some(OrderKind::Sell),
            priced_by_daemon: false,
        }
    }

    fn issued(hash: &str, sats: u64, disposition: WalletDisposition) -> WalletRequest {
        WalletRequest {
            method: WalletMethod::MakeInvoice,
            payment_hash: Some(hash.into()),
            amount_sats: Some(sats),
            disposition,
        }
    }

    fn ctx_with(wallet: Arc<LoggedWallet>) -> Context {
        let mut ctx = context(Arc::new(StateAdapter(Mutex::new(OrderState::Taken))));
        ctx.amount_sats = 10;
        ctx.app_wallets.insert("bob".into(), wallet);
        ctx
    }

    #[test]
    fn accepts_an_invoice_the_connected_wallet_issued_within_the_order() {
        let wallet = Arc::new(LoggedWallet::default());
        wallet
            .log
            .lock()
            .unwrap()
            .push(issued("ff", 10, WalletDisposition::Served));
        let ctx = ctx_with(wallet.clone());

        assert_eq!(
            confirm_from_app_wallet(&ctx, Actor::Bob, &order(), Some("ff"), true).unwrap(),
            Some("ff".into())
        );
        assert!(wallet.is_claimed("ff"));
    }

    /// The app asks its wallet the moment it takes the order, before the
    /// run reaches the invoice step: the one invoice no order has handed in
    /// yet is this order's, whenever it was issued.
    #[test]
    fn an_invoice_issued_before_the_step_is_still_the_orders_own() {
        let wallet = Arc::new(LoggedWallet::default());
        wallet
            .log
            .lock()
            .unwrap()
            .push(issued("ff", 10, WalletDisposition::Served));
        let ctx = ctx_with(wallet);

        assert_eq!(
            confirm_from_app_wallet(&ctx, Actor::Bob, &order(), None, true).unwrap(),
            Some("ff".into())
        );
    }

    #[test]
    fn an_invoice_another_order_handed_in_is_never_handed_in_again() {
        let wallet = Arc::new(LoggedWallet::default());
        wallet.log.lock().unwrap().extend([
            issued("aa", 10, WalletDisposition::Served),
            issued("bb", 10, WalletDisposition::Served),
        ]);
        let ctx = ctx_with(wallet);
        confirm_from_app_wallet(&ctx, Actor::Bob, &order(), Some("aa"), true).unwrap();

        assert!(confirm_from_app_wallet(&ctx, Actor::Bob, &order(), Some("aa"), true).is_err());
        // With `aa` spoken for, `bb` is the one left to name.
        assert_eq!(
            confirm_from_app_wallet(&ctx, Actor::Bob, &order(), None, true).unwrap(),
            Some("bb".into())
        );
        assert!(confirm_from_app_wallet(&ctx, Actor::Bob, &order(), None, true).is_err());
    }

    #[test]
    fn refuses_an_invoice_the_wallet_never_issued_or_one_over_the_order() {
        let wallet = Arc::new(LoggedWallet::default());
        wallet.log.lock().unwrap().extend([
            issued("aa", 11, WalletDisposition::Served),
            issued("bb", 10, WalletDisposition::Faulted("INTERNAL".into())),
        ]);
        let ctx = ctx_with(wallet);

        for hash in [Some("aa"), Some("bb"), Some("cc")] {
            assert!(
                confirm_from_app_wallet(&ctx, Actor::Bob, &order(), hash, true).is_err(),
                "{hash:?}"
            );
        }
        // Over the order cap even when it is the only one issued.
        assert!(confirm_from_app_wallet(&ctx, Actor::Bob, &order(), None, true).is_err());
    }

    #[test]
    fn an_actor_without_a_connected_wallet_has_nothing_to_confirm() {
        let ctx = ctx_with(Arc::new(LoggedWallet::default()));

        assert_eq!(
            confirm_from_app_wallet(&ctx, Actor::Alice, &order(), Some("x"), true).unwrap(),
            Some("x".into())
        );
    }
}
