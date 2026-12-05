//! What a scenario about the app's connected wallet asserts beyond the
//! ordinary trade: the wallet failing, falling silent, or surviving a
//! relaunch, and the app's answer to each.
use super::hold::{InFlight, accept_in_flight};
use super::hold_connected::{describe_attempts, read_and_journal, record_step};
use super::*;
use crate::app_wallet::{AppWallet, WalletDisposition, WalletErrorCode, WalletFault, WalletMethod};
use mortsom_app_contract::{WalletPayFailure, WalletPayment};

/// The connected wallet Mortsom gave `actor`, or an environment error.
pub fn connected_wallet(ctx: &Context, actor: Actor) -> Result<&dyn AppWallet, ScenarioError> {
    ctx.app_wallet(actor).map(|w| w.as_ref()).ok_or_else(|| {
        ScenarioError::environment(format!(
            "{actor}'s app is not connected to a wallet Mortsom provides"
        ))
    })
}

/// The seller presses pay with wallet while the wallet meets `fault`; the
/// app must fall back to its manual pay screen for the same order, and the
/// invoice it shows is then paid from the seller's node, by hand. Ends, as
/// funding always does, with the escrow accepted in flight.
///
/// The payment is never authorized, so even a fault that failed to fire
/// pays nothing, and the app may press pay before the run has read the
/// invoice. It has to: the wallet's pay form is not where the app shows the
/// invoice, the manual screen it falls back to is.
pub async fn pay_hold_invoice_after_wallet_fails(
    ctx: &Context,
    actor: Actor,
    order: &OrderReference,
    fault: WalletFault,
) -> Result<PaymentObservation, ScenarioError> {
    ctx.require_mainnet()?;
    let wallet = connected_wallet(ctx, actor)?;
    let node = ctx.node_wallet(actor).ok_or_else(|| {
        ScenarioError::environment(format!("{actor} has no node to pay by hand from"))
    })?;
    let session = ctx.actor(actor)?;
    let mut prepared = hold_budget::PreparedReservation::reserve(ctx, &order.id, ctx.amount_sats)?;
    wallet.inject(WalletMethod::PayInvoice, fault);
    expect_fallback(ctx, actor, order, wallet, fault).await?;
    let hold = read_and_journal(ctx, actor, order, &mut prepared, node.as_ref()).await?;
    expect_attempt_failed(wallet, &hold.hash)?;
    prepared.payment_may_start(Some(hold.hash.clone()))?;
    node.start_payment(&hold.invoice)
        .await
        .map_err(ScenarioError::environment)?;
    let reservation = prepared.into_reservation();
    let text = format!(
        "the wallet failed ({}); paid hold invoice for order {} by hand (hash {})",
        describe_attempts(wallet, &hold.hash),
        order.id,
        short(&hold.hash)
    );
    record_step(ctx, actor, "pay-hold-by-hand", text).await;
    accept_in_flight(
        ctx,
        actor,
        order,
        InFlight {
            key: &order.id,
            wallet_label: &session.wallet_label,
            reservation,
            hash: hold.hash,
            what: "hold invoice",
            then: "settlement follows release",
        },
    )
    .await
}

/// Presses pay with wallet and expects the app to fall back to its manual
/// pay screen rather than move on, saying why the way `fault` implies.
async fn expect_fallback(
    ctx: &Context,
    actor: Actor,
    order: &OrderReference,
    wallet: &dyn AppWallet,
    fault: WalletFault,
) -> Result<(), ScenarioError> {
    let session = ctx.actor(actor)?;
    let outcome = ctx
        .adapter
        .pay_with_connected_wallet(&session.device(ctx.ui_timeout), order)
        .await?;
    judge_fallback(outcome, fault).map_err(|e| {
        ScenarioError::product(format!(
            "order {}: {} ({})",
            order.id,
            e.message,
            describe_pay_attempts(wallet)
        ))
    })
}

/// The reason the app must give for a wallet that met `fault` (app#955).
fn expected_reason(fault: WalletFault) -> WalletPayFailure {
    match fault {
        WalletFault::Silent => WalletPayFailure::Timeout,
        WalletFault::Fail(code) => match code {
            WalletErrorCode::InsufficientBalance => WalletPayFailure::InsufficientBalance,
            WalletErrorCode::QuotaExceeded => WalletPayFailure::QuotaExceeded,
            WalletErrorCode::Restricted => WalletPayFailure::Restricted,
            WalletErrorCode::PaymentFailed => WalletPayFailure::PaymentFailed,
            WalletErrorCode::Internal => WalletPayFailure::Other,
        },
    }
}

/// Whether the app answered a wallet that met `fault` as it must: back on
/// its manual pay screen, telling the user why.
fn judge_fallback(outcome: WalletPayment, fault: WalletFault) -> Result<(), ScenarioError> {
    let expected = expected_reason(fault);
    match outcome {
        WalletPayment::FellBackToManual { reason: Some(r) } if r == expected => Ok(()),
        WalletPayment::FellBackToManual { reason: Some(r) } => Err(ScenarioError::product(
            format!("the app blamed its wallet's failure on {r:?}, expected {expected:?}"),
        )),
        WalletPayment::FellBackToManual { reason: None } => Err(ScenarioError::product(format!(
            "the app fell back to manual payment without saying why (expected {expected:?})"
        ))),
        WalletPayment::Paid => Err(ScenarioError::product(
            "the app moved on although its wallet did not pay",
        )),
    }
}

/// How the connected wallet disposed of every payment it was asked for.
fn describe_pay_attempts(wallet: &dyn AppWallet) -> String {
    let attempts: Vec<String> = wallet
        .requests()
        .iter()
        .filter(|r| r.method == WalletMethod::PayInvoice)
        .map(|r| format!("{:?}", r.disposition))
        .collect();
    if attempts.is_empty() {
        "no payment request reached it".into()
    } else {
        attempts.join(", ")
    }
}

/// The wallet saw the app's attempt to pay `hash` and did not serve it.
fn expect_attempt_failed(wallet: &dyn AppWallet, hash: &str) -> Result<(), ScenarioError> {
    let attempts: Vec<_> = wallet
        .requests()
        .into_iter()
        .filter(|r| r.method == WalletMethod::PayInvoice && r.payment_hash.as_deref() == Some(hash))
        .collect();
    let failed = |d: &WalletDisposition| {
        matches!(
            d,
            WalletDisposition::Faulted(_) | WalletDisposition::Silenced
        )
    };
    if attempts.is_empty() {
        return Err(ScenarioError::product(
            "the app fell back to manual payment without asking its wallet to pay",
        ));
    }
    if attempts.iter().all(|r| failed(&r.disposition)) {
        Ok(())
    } else {
        Err(ScenarioError::product(format!(
            "the wallet served a payment the scenario made fail ({})",
            describe_attempts(wallet, hash)
        )))
    }
}

/// The next request of `method` `actor`'s connected wallet receives meets
/// `fault`. Set it before the step that makes the app ask: the app asks for
/// the buyer invoice the moment it takes the order, not at the invoice step.
pub fn fail_wallet_next(
    ctx: &Context,
    actor: Actor,
    method: WalletMethod,
    fault: WalletFault,
) -> Result<(), ScenarioError> {
    connected_wallet(ctx, actor)?.inject(method, fault);
    Ok(())
}

/// After its wallet failed to make the payout invoice (see
/// [`fail_wallet_next`]), `actor`'s app must offer the manual form: an
/// invoice from the actor's node is typed into it. The wallet must have
/// been asked first, and failed.
pub async fn provide_buyer_invoice_after_wallet_fails(
    ctx: &Context,
    actor: Actor,
    order: &OrderReference,
) -> Result<Option<String>, ScenarioError> {
    let wallet = connected_wallet(ctx, actor)?;
    let hash = provide_buyer_invoice_of(ctx, actor, order, BuyerInvoice::TypedByHand).await?;
    let asked = wallet.requests().into_iter().any(|r| {
        r.method == WalletMethod::MakeInvoice
            && matches!(
                r.disposition,
                WalletDisposition::Faulted(_) | WalletDisposition::Silenced
            )
    });
    if !asked {
        return Err(ScenarioError::product(
            "the app offered the manual invoice form without asking its wallet first",
        ));
    }
    Ok(hash)
}

/// `actor`'s app shows its wallet connected, within `state_timeout`: after
/// a relaunch the app reconnects in the background, from what it kept.
pub async fn expect_wallet_connected(ctx: &Context, actor: Actor) -> Result<(), ScenarioError> {
    let session = ctx.actor(actor)?;
    let device = session.device(ctx.ui_timeout);
    let last: Mutex<Option<ScenarioError>> = Mutex::new(None);
    let connected = wait_until(ctx.state_timeout, WALLET_POLL, || async {
        match ctx.adapter.displayed_wallet(&device).await {
            Ok(wallet) if wallet.connected => Some(()),
            Ok(_) => {
                *last.lock().unwrap_or_else(|p| p.into_inner()) = None;
                None
            }
            Err(e) => {
                *last.lock().unwrap_or_else(|p| p.into_inner()) = Some(e.into());
                None
            }
        }
    })
    .await;
    let step = ctx
        .evidence
        .checkpoint(actor.as_str(), "wallet-connected", session.ui.as_ref())
        .await;
    if connected.is_none() {
        // A screen the harness could not read keeps its own category; only
        // a wallet the app shows disconnected is the product's answer.
        return Err(last
            .into_inner()
            .unwrap_or_else(|p| p.into_inner())
            .unwrap_or_else(|| {
                ScenarioError::product(format!("{actor}'s app does not show its wallet connected"))
            }));
    }
    ctx.timeline.push(
        TimelineKind::UiState,
        Some(actor.as_str()),
        "the app shows its wallet connected".to_owned(),
        Some(step),
    );
    Ok(())
}

/// How often the wallet settings are read while waiting for a reconnect.
const WALLET_POLL: Duration = Duration::from_secs(2);

/// No payment request reached `actor`'s connected wallet: the app paid
/// nothing through it.
pub fn expect_no_wallet_payment(ctx: &Context, actor: Actor) -> Result<(), ScenarioError> {
    let wallet = connected_wallet(ctx, actor)?;
    let paid = wallet
        .requests()
        .into_iter()
        .filter(|r| r.method == WalletMethod::PayInvoice)
        .count();
    if paid == 0 {
        Ok(())
    } else {
        Err(ScenarioError::product(format!(
            "{actor}'s app sent its wallet {paid} payment request(s)"
        )))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::sync::Arc;

    use mortsom_app_contract::OrderState;

    use super::*;
    use crate::app_wallet::WalletRequest;
    use crate::test_support::{LoggedWallet, StateAdapter, context};

    fn pay(hash: &str, disposition: WalletDisposition) -> WalletRequest {
        WalletRequest {
            method: WalletMethod::PayInvoice,
            payment_hash: Some(hash.into()),
            amount_sats: Some(1_000),
            disposition,
        }
    }

    fn ctx_with(wallet: Arc<LoggedWallet>) -> Context {
        let mut ctx = context(Arc::new(StateAdapter(std::sync::Mutex::new(
            OrderState::Taken,
        ))));
        ctx.app_wallets.insert("alice".into(), wallet);
        ctx
    }

    #[test]
    fn a_failed_attempt_counts_only_when_every_attempt_on_that_hash_failed() {
        let wallet = LoggedWallet::default();
        wallet.log.lock().unwrap().extend([
            pay(
                "aa",
                WalletDisposition::Faulted("INSUFFICIENT_BALANCE".into()),
            ),
            pay("bb", WalletDisposition::Silenced),
            pay("cc", WalletDisposition::Faulted("INTERNAL".into())),
            pay("cc", WalletDisposition::Served),
        ]);

        assert!(expect_attempt_failed(&wallet, "aa").is_ok());
        assert!(expect_attempt_failed(&wallet, "bb").is_ok());
        let served = expect_attempt_failed(&wallet, "cc").unwrap_err();
        assert!(served.message.contains("served a payment"), "{served}");
        let never = expect_attempt_failed(&wallet, "dd").unwrap_err();
        assert!(never.message.contains("without asking"), "{never}");
    }

    #[test]
    fn every_payment_attempt_is_described_or_their_absence_named() {
        let wallet = LoggedWallet::default();
        assert_eq!(
            describe_pay_attempts(&wallet),
            "no payment request reached it"
        );

        wallet.log.lock().unwrap().extend([
            pay("aa", WalletDisposition::Silenced),
            pay("bb", WalletDisposition::Served),
        ]);
        assert_eq!(describe_pay_attempts(&wallet), "Silenced, Served");
    }

    #[test]
    fn a_fault_is_queued_on_the_actors_wallet_and_a_missing_wallet_is_named() {
        let wallet = Arc::new(LoggedWallet::default());
        let ctx = ctx_with(wallet.clone());

        fail_wallet_next(
            &ctx,
            Actor::Alice,
            WalletMethod::MakeInvoice,
            WalletFault::Fail(WalletErrorCode::Internal),
        )
        .unwrap();

        assert_eq!(wallet.injected.lock().unwrap().len(), 1);
        let missing = fail_wallet_next(
            &ctx,
            Actor::Bob,
            WalletMethod::PayInvoice,
            WalletFault::Silent,
        )
        .unwrap_err();
        assert!(missing.message.contains("not connected"), "{missing}");
    }

    #[test]
    fn any_payment_request_breaks_a_promise_of_no_payment() {
        let wallet = Arc::new(LoggedWallet::default());
        let ctx = ctx_with(wallet.clone());
        assert!(expect_no_wallet_payment(&ctx, Actor::Alice).is_ok());

        wallet
            .log
            .lock()
            .unwrap()
            .push(pay("aa", WalletDisposition::Refused("RESTRICTED".into())));

        let paid = expect_no_wallet_payment(&ctx, Actor::Alice).unwrap_err();
        assert!(paid.message.contains("1 payment request"), "{paid}");
    }

    /// The fake adapter cannot read a wallet screen at all: that failure
    /// keeps its own category instead of being reported as the product's.
    #[tokio::test]
    async fn a_wallet_screen_that_cannot_be_read_keeps_its_own_category() {
        let ctx = ctx_with(Arc::new(LoggedWallet::default()));

        let err = expect_wallet_connected(&ctx, Actor::Alice)
            .await
            .unwrap_err();

        assert_eq!(
            err.category,
            mortsom_common::FailureCategory::AutomationContract,
            "{err}"
        );
    }

    #[test]
    fn each_injected_fault_expects_the_reason_the_app_names_for_it() {
        let expect = |f| expected_reason(f);

        assert_eq!(
            expect(WalletFault::Fail(WalletErrorCode::InsufficientBalance)),
            WalletPayFailure::InsufficientBalance
        );
        assert_eq!(
            expect(WalletFault::Fail(WalletErrorCode::QuotaExceeded)),
            WalletPayFailure::QuotaExceeded
        );
        assert_eq!(
            expect(WalletFault::Fail(WalletErrorCode::Restricted)),
            WalletPayFailure::Restricted
        );
        assert_eq!(
            expect(WalletFault::Fail(WalletErrorCode::PaymentFailed)),
            WalletPayFailure::PaymentFailed
        );
        assert_eq!(
            expect(WalletFault::Fail(WalletErrorCode::Internal)),
            WalletPayFailure::Other
        );
        assert_eq!(expect(WalletFault::Silent), WalletPayFailure::Timeout);
    }

    #[test]
    fn a_fallback_must_name_the_reason_the_wallet_gave() {
        let fault = WalletFault::Fail(WalletErrorCode::InsufficientBalance);
        let fell = |reason| WalletPayment::FellBackToManual { reason };

        assert!(judge_fallback(fell(Some(WalletPayFailure::InsufficientBalance)), fault).is_ok());
        let silent = judge_fallback(fell(None), fault).unwrap_err();
        assert_eq!(silent.category, mortsom_common::FailureCategory::Product);
        assert!(silent.message.contains("without saying why"), "{silent}");
        let wrong = judge_fallback(fell(Some(WalletPayFailure::Timeout)), fault).unwrap_err();
        assert_eq!(wrong.category, mortsom_common::FailureCategory::Product);
        assert!(wrong.message.contains("Timeout"), "{wrong}");
        assert!(judge_fallback(WalletPayment::Paid, fault).is_err());
    }
}
