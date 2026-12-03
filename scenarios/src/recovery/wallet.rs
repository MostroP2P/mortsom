//! Wallet-side hiccups (Phase 5.3) a run causes from outside the wallet:
//! the device being offline when the seller first tries to pay. What the
//! app's connected wallet itself does wrong is the `nwc` family.

use mortsom_app_contract::OrderState;
use mortsom_common::Actor;
use mortsom_scenario_kit::context::{Context, ScenarioError};
use mortsom_scenario_kit::recovery::payment_fails_while_offline;
use mortsom_scenario_kit::registry::Need;

use super::TRADE_TIMEOUT_SECS;
use crate::flow;

/// The seller's wallet is unreachable (device offline) when the order is
/// ready to fund; once connectivity returns the payment goes through and
/// the trade completes.
pub async fn wallet_unavailable_then_pay(ctx: &Context) -> Result<(), ScenarioError> {
    let taken = flow::create_and_take(ctx).await?;
    // The point of the scenario: funding is attempted while the wallet is
    // out of reach, not merely after an outage that already ended.
    payment_fails_while_offline(ctx, Actor::Alice, &taken.order, OrderState::Taken).await?;
    flow::fund(ctx, &taken.order).await?;
    flow::fiat_sent(ctx, &taken.order).await?;
    flow::release_and_settle(ctx, &taken).await
}

crate::register_scenario! {
    name: "wallet_unavailable_then_pay",
    body: wallet_unavailable_then_pay,
    tags: &["recovery", "wallet"],
    requires: flow::TRADE_REQUIRES,
    timeout_secs: TRADE_TIMEOUT_SECS,
    moves_value: true,
    needs: &[Need::Connectivity],
}

/// Keeps registrations linked.
pub fn link() {}
