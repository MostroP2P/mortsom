//! Per-actor session bootstrap of the scenario runner: launch clean,
//! onboard, configure node and relay, connect the wallet if the app has one,
//! prove the identity survives a restart. Each step records evidence and a
//! check.

use mortsom_app_contract::{
    AppAdapter, DeviceContext, Identity, TestEnvironment, WalletConnection,
};
use mortsom_common::check::{CheckStatus, DoctorReport};
use mortsom_common::{Actor, Secret};
use mortsom_environment::WalletConfig;
use serde::{Deserialize, Serialize};

use crate::artifacts::RunArtifacts;
use crate::config::Config;
use crate::evidence::StepRecorder;
use crate::run::timings::RunTimings;

/// Per-actor outcome.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActorSetup {
    /// Actor name.
    pub actor: String,
    /// Identity as displayed after onboarding.
    pub identity: Option<Identity>,
    /// Identity displayed after a relaunch.
    pub identity_after_restart: Option<Identity>,
    /// Wallet connection (redacted).
    pub wallet: Option<WalletConnection>,
    /// Whether the app is expected to show a connected wallet. False on
    /// the LND path: the node is Mortsom's and the app is deliberately
    /// walletless, so `wallet` stays `None` on a successful bootstrap.
    #[serde(default = "default_wallet_expected")]
    pub wallet_expected: bool,
}

/// Summaries written before this field existed were all NWC runs.
fn default_wallet_expected() -> bool {
    true
}

/// What each bootstrap step leaves behind besides its check: its evidence,
/// and how long it took.
#[derive(Clone, Copy)]
pub struct StepRecords<'a> {
    /// Where the step's screenshot and accessibility tree go.
    pub artifacts: &'a RunArtifacts,
    /// Numbers the steps' evidence.
    pub recorder: &'a StepRecorder,
    /// The run's phase clock.
    pub timings: &'a RunTimings,
}

/// Runs the per-actor journey: launch, onboard, node and relay, NWC, restart.
/// Each step records evidence, one check and how long it took; a failed step
/// ends the journey.
pub async fn bootstrap_session(
    config: &Config,
    adapter: &dyn AppAdapter,
    ctx: DeviceContext<'_>,
    app_wallet: Option<&Secret>,
    env: &TestEnvironment,
    records: StepRecords<'_>,
    checks: &mut DoctorReport,
) -> ActorSetup {
    let actor = ctx.actor.as_str();
    let wallet = match ctx.actor {
        Actor::Alice => &config.wallets.alice,
        Actor::Bob => &config.wallets.bob,
    };
    let mut outcome = ActorSetup {
        actor: actor.to_owned(),
        identity: None,
        identity_after_restart: None,
        wallet: None,
        wallet_expected: app_wallet.is_some() || matches!(wallet, WalletConfig::Nwc { .. }),
    };
    let mut step = ActorStep {
        actor,
        ctx: &ctx,
        records,
        checks,
    };
    if step.run("launch", launch_app(&ctx)).await.is_err() {
        return outcome;
    }
    match step.run("onboarding", adapter.onboard(&ctx, env)).await {
        Ok(identity) => outcome.identity = Some(identity),
        Err(()) => return outcome,
    }
    if step
        .run(
            "node-and-relay",
            adapter.configure_node_and_relay(&ctx, env),
        )
        .await
        .is_err()
    {
        return outcome;
    }
    // Only an NWC actor has a wallet to configure into the app. On the LND
    // path the node is Mortsom's, the app stays deliberately walletless,
    // and asking it to show a connected wallet would fail a build that is
    // behaving exactly as intended.
    //
    // The exception is a scenario about the app's own wallet: the run then
    // serves the node over NWC and connects the app to that.
    let uri = match (app_wallet, wallet) {
        (Some(uri), _) | (None, WalletConfig::Nwc { uri }) => Some(uri),
        (None, WalletConfig::Lnd { .. }) => None,
    };
    match uri {
        Some(uri) => {
            if let Ok(wallet) = step
                .run("nwc", adapter.configure_nwc(&ctx, actor, uri))
                .await
            {
                if !wallet.connected {
                    step.fail("nwc-connected", "app does not show a connected wallet");
                }
                outcome.wallet = Some(wallet);
            }
        }
        None => {
            step.skip(
                "nwc",
                "wallet is an LND node held by Mortsom; the app has none by design",
            );
        }
    }
    if let Ok(after) = step.run("restart", relaunch_and_read(adapter, &ctx)).await {
        let same = outcome.identity.as_ref() == Some(&after);
        step.verdict(
            "identity-survives-restart",
            same,
            "same identity after relaunch",
            "identity changed after relaunch",
        );
        outcome.identity_after_restart = Some(after);
    }
    outcome
}

/// Records one named step for an actor: evidence checkpoint plus a check.
struct ActorStep<'a> {
    actor: &'a str,
    ctx: &'a DeviceContext<'a>,
    records: StepRecords<'a>,
    checks: &'a mut DoctorReport,
}

impl ActorStep<'_> {
    async fn run<T, E: std::fmt::Display>(
        &mut self,
        name: &str,
        action: impl std::future::Future<Output = Result<T, E>>,
    ) -> Result<T, ()> {
        // The step's evidence is part of the step, so it is timed with it.
        let started = tokio::time::Instant::now();
        let result = action.await;
        let suffix = if result.is_ok() { "" } else { "-failed" };
        self.records
            .recorder
            .checkpoint(
                self.records.artifacts,
                self.actor,
                &format!("{name}{suffix}"),
                self.ctx.ui,
            )
            .await;
        self.records.timings.record(
            &format!("bootstrap/{name}"),
            Some(self.actor),
            started,
            tokio::time::Instant::now(),
        );
        match result {
            Ok(value) => {
                self.checks
                    .push(format!("{} {name}", self.actor), CheckStatus::Pass, "ok");
                Ok(value)
            }
            Err(e) => {
                self.checks.push(
                    format!("{} {name}", self.actor),
                    CheckStatus::Fail,
                    e.to_string(),
                );
                Err(())
            }
        }
    }

    fn skip(&mut self, name: &str, detail: &str) {
        self.checks
            .push(format!("{} {name}", self.actor), CheckStatus::Skip, detail);
    }

    fn fail(&mut self, name: &str, detail: &str) {
        self.checks
            .push(format!("{} {name}", self.actor), CheckStatus::Fail, detail);
    }

    fn verdict(&mut self, name: &str, ok: bool, pass: &str, fail: &str) {
        let (status, detail) = if ok {
            (CheckStatus::Pass, pass)
        } else {
            (CheckStatus::Fail, fail)
        };
        self.checks
            .push(format!("{} {name}", self.actor), status, detail);
    }
}

/// Clears app data and brings the app to the foreground.
async fn launch_app(ctx: &DeviceContext<'_>) -> Result<(), String> {
    ctx.ui
        .clear_app()
        .await
        .map_err(|e| format!("clear app: {e}"))?;
    ctx.ui
        .activate_app()
        .await
        .map_err(|e| format!("activate app: {e}"))
}

async fn relaunch_and_read(
    adapter: &dyn AppAdapter,
    ctx: &DeviceContext<'_>,
) -> Result<Identity, String> {
    ctx.ui
        .terminate_app()
        .await
        .map_err(|e| format!("terminate: {e}"))?;
    ctx.ui
        .activate_app()
        .await
        .map_err(|e| format!("activate: {e}"))?;
    adapter
        .displayed_identity(ctx)
        .await
        .map_err(|e| e.to_string())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use std::time::Duration;

    use mortsom_common::{Redactor, RunId};
    use mortsom_ui_driver::ui::tests_support::ScriptedUi;

    use super::*;

    /// A step's evidence is part of the step: its screenshot and hierarchy
    /// are timed with it, not left to the enclosing bring-up.
    #[tokio::test(start_paused = true)]
    async fn a_steps_time_includes_its_evidence() {
        let dir = tempfile::tempdir().unwrap();
        let artifacts = RunArtifacts::create(dir.path(), RunId::new(), Redactor::new()).unwrap();
        let recorder = StepRecorder::default();
        let timings = RunTimings::default();
        let ui = ScriptedUi::default();
        ui.slow_screenshots(Duration::from_secs(3));
        let ctx = DeviceContext {
            actor: Actor::Alice,
            ui: &ui,
            ui_timeout: Duration::from_secs(30),
        };
        let mut checks = DoctorReport::default();
        let mut step = ActorStep {
            actor: "alice",
            ctx: &ctx,
            records: StepRecords {
                artifacts: &artifacts,
                recorder: &recorder,
                timings: &timings,
            },
            checks: &mut checks,
        };

        step.run("launch", async { Ok::<(), String>(()) })
            .await
            .unwrap();

        let phases = timings.phases();
        assert_eq!(phases[0].phase, "bootstrap/launch");
        assert!(phases[0].elapsed_ms >= 3000, "{phases:?}");
    }
}
