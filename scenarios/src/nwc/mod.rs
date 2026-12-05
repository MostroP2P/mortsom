//! The app's connected wallet (spec §8.9): every step of a trade the app
//! pays or invoices through NWC, and what it does when that wallet fails,
//! falls silent or has to be found again after a relaunch.
//!
//! On a stack Mortsom owns, the run serves each actor's node over NWC and
//! connects the app to it (`mortsom-nwc-bridge`); the node underneath is
//! still where every payment is observed. Linux only: the app's Web build
//! has no NWC wallet.

use mortsom_app_contract::{Capability, OrderState};
use mortsom_common::Actor;
use mortsom_scenario_kit::actions;
use mortsom_scenario_kit::app_wallet::{WalletErrorCode, WalletFault, WalletMethod};
use mortsom_scenario_kit::cancel::cancel_payment;
use mortsom_scenario_kit::context::{Context, ScenarioError};
use mortsom_scenario_kit::recovery::restart_app;

use crate::flow;

/// Deadline for a trade through the connected wallet; a silent wallet
/// costs the app's own 30-second patience on top.
const TRADE_TIMEOUT_SECS: u64 = 30 * 60;
/// Deadline for a scenario that moves no value.
const NO_VALUE_TIMEOUT_SECS: u64 = 20 * 60;

/// A whole trade through both apps' wallets.
pub const NWC_TRADE_REQUIRES: &[Capability] = flow::TRADE_REQUIRES;

/// A trade where a wallet fails and the app's manual controls take over.
pub const NWC_FALLBACK_REQUIRES: &[Capability] = &[
    Capability::Onboarding,
    Capability::CustomNodeSelection,
    Capability::LocalRelayConfiguration,
    Capability::Nwc,
    Capability::ExternalWallet,
    Capability::CreateOrder,
    Capability::TakeOrder,
    Capability::HoldInvoicePayment,
    Capability::BuyerInvoice,
    Capability::FiatSent,
    Capability::Release,
    Capability::CompletedObservation,
];

/// The cancel-instead-of-pay path.
pub const NWC_CANCEL_REQUIRES: &[Capability] = &[
    Capability::Onboarding,
    Capability::CustomNodeSelection,
    Capability::LocalRelayConfiguration,
    Capability::Nwc,
    Capability::CreateOrder,
    Capability::TakeOrder,
    Capability::BuyerInvoice,
    Capability::HoldInvoicePayment,
    Capability::Cancel,
];

/// Alice sells, Bob buys: Bob's wallet issues the payout invoice, Alice's
/// pays the escrow, and the payout lands on Bob's node.
pub async fn nwc_happy_sell(ctx: &Context) -> Result<(), ScenarioError> {
    let taken = flow::create_and_take(ctx).await?;
    flow::fund(ctx, &taken.order).await?;
    flow::fiat_sent(ctx, &taken.order).await?;
    flow::release_and_settle(ctx, &taken).await
}

/// Bob buys, Alice takes as seller: her wallet pays the escrow, then his
/// wallet issues the payout invoice the daemon asks for.
pub async fn nwc_happy_buy(ctx: &Context) -> Result<(), ScenarioError> {
    let taken = flow::create_buy_and_fund(ctx).await?;
    flow::fiat_sent(ctx, &taken.order).await?;
    flow::release_and_settle(ctx, &taken).await
}

/// The seller opens the pay screen and cancels instead of paying: the
/// wallet is never asked to pay and the order is cancelled for both. It
/// never went active, so the relay is the proof and each app only has to
/// let go of the trade: app v2 drops it rather than showing it cancelled.
pub async fn nwc_cancel_payment(ctx: &Context) -> Result<(), ScenarioError> {
    let taken = flow::create_and_take(ctx).await?;
    cancel_payment(ctx, Actor::Alice, &taken.order).await?;
    flow::expect_cancelled_before_active(ctx, Actor::Alice, &taken.order).await?;
    actions::expect_closed(ctx, Actor::Bob, &taken.order, ctx.state_timeout).await?;
    actions::expect_no_wallet_payment(ctx, Actor::Alice)
}

/// Alice's wallet answers `INSUFFICIENT_BALANCE`: her app falls back to
/// its manual pay screen and says so, she pays the escrow by hand, and the
/// trade completes.
pub async fn nwc_payment_refused_then_manual(ctx: &Context) -> Result<(), ScenarioError> {
    pay_by_hand_after(ctx, WalletFault::Fail(WalletErrorCode::InsufficientBalance)).await
}

/// Alice's wallet never answers: after its own wait her app falls back to
/// the manual pay screen and says the wallet timed out, she pays by hand,
/// and the trade completes.
pub async fn nwc_wallet_unreachable_then_manual(ctx: &Context) -> Result<(), ScenarioError> {
    pay_by_hand_after(ctx, WalletFault::Silent).await
}

async fn pay_by_hand_after(ctx: &Context, fault: WalletFault) -> Result<(), ScenarioError> {
    let taken = flow::create_and_take(ctx).await?;
    actions::pay_hold_invoice_after_wallet_fails(ctx, Actor::Alice, &taken.order, fault).await?;
    actions::wait_both(ctx, &taken.order, OrderState::Active).await?;
    actions::wait_relay_state(ctx, &taken.order, OrderState::Taken).await?;
    flow::fiat_sent(ctx, &taken.order).await?;
    flow::release_and_settle(ctx, &taken).await
}

/// Bob's wallet fails to make the payout invoice: his app offers the
/// manual form, an invoice from his node is typed in, and the trade
/// completes with the payout on it.
pub async fn nwc_invoice_fails_then_manual(ctx: &Context) -> Result<(), ScenarioError> {
    let order = flow::create_pending(ctx).await?;
    // Bob's app asks its wallet for the invoice as it takes the order.
    actions::fail_wallet_next(
        ctx,
        Actor::Bob,
        WalletMethod::MakeInvoice,
        WalletFault::Fail(WalletErrorCode::Internal),
    )?;
    actions::take_order(ctx, Actor::Bob, &order).await?;
    actions::wait_both(ctx, &order, OrderState::Taken).await?;
    let payout_hash =
        actions::provide_buyer_invoice_after_wallet_fails(ctx, Actor::Bob, &order).await?;
    actions::wait_app_state(ctx, Actor::Alice, &order, OrderState::Taken).await?;
    let taken = flow::Taken { order, payout_hash };
    flow::fund(ctx, &taken.order).await?;
    flow::fiat_sent(ctx, &taken.order).await?;
    flow::release_and_settle(ctx, &taken).await
}

/// Alice's app is force-stopped and relaunched with a taken order: it must
/// find its wallet again from what it kept, show it connected, and pay the
/// escrow through it; the trade completes.
pub async fn nwc_wallet_survives_restart(ctx: &Context) -> Result<(), ScenarioError> {
    let taken = flow::create_and_take(ctx).await?;
    restart_app(
        ctx,
        Actor::Alice,
        &taken.order,
        OrderState::Taken,
        ctx.recovery.quiet_window,
    )
    .await?;
    actions::expect_wallet_connected(ctx, Actor::Alice).await?;
    flow::fund(ctx, &taken.order).await?;
    flow::fiat_sent(ctx, &taken.order).await?;
    flow::release_and_settle(ctx, &taken).await
}

crate::register_scenario! {
    name: "nwc_happy_sell",
    body: nwc_happy_sell,
    tags: &["nwc"],
    requires: NWC_TRADE_REQUIRES,
    timeout_secs: TRADE_TIMEOUT_SECS,
    moves_value: true,
    needs_app_wallet: true,
}
crate::register_scenario! {
    name: "nwc_happy_buy",
    body: nwc_happy_buy,
    tags: &["nwc"],
    requires: NWC_TRADE_REQUIRES,
    timeout_secs: TRADE_TIMEOUT_SECS,
    moves_value: true,
    needs_app_wallet: true,
}
crate::register_scenario! {
    name: "nwc_cancel_payment",
    body: nwc_cancel_payment,
    tags: &["nwc", "recovery", "wallet"],
    requires: NWC_CANCEL_REQUIRES,
    timeout_secs: NO_VALUE_TIMEOUT_SECS,
    moves_value: false,
    needs_app_wallet: true,
}
crate::register_scenario! {
    name: "nwc_payment_refused_then_manual",
    body: nwc_payment_refused_then_manual,
    tags: &["nwc"],
    requires: NWC_FALLBACK_REQUIRES,
    timeout_secs: TRADE_TIMEOUT_SECS,
    moves_value: true,
    needs_app_wallet: true,
}
crate::register_scenario! {
    name: "nwc_wallet_unreachable_then_manual",
    body: nwc_wallet_unreachable_then_manual,
    tags: &["nwc"],
    requires: NWC_FALLBACK_REQUIRES,
    timeout_secs: TRADE_TIMEOUT_SECS,
    moves_value: true,
    needs_app_wallet: true,
}
crate::register_scenario! {
    name: "nwc_invoice_fails_then_manual",
    body: nwc_invoice_fails_then_manual,
    tags: &["nwc"],
    requires: NWC_FALLBACK_REQUIRES,
    timeout_secs: TRADE_TIMEOUT_SECS,
    moves_value: true,
    needs_app_wallet: true,
}
crate::register_scenario! {
    name: "nwc_wallet_survives_restart",
    body: nwc_wallet_survives_restart,
    tags: &["nwc"],
    requires: NWC_TRADE_REQUIRES,
    timeout_secs: TRADE_TIMEOUT_SECS,
    moves_value: true,
    needs_app_wallet: true,
}

/// Keeps registrations linked.
pub fn link() {}
