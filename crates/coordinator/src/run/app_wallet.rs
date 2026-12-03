//! The NWC wallet a run connects each app to, when a scenario is about the
//! app's own wallet: a service over the actor's node (`mortsom-nwc-bridge`).
//!
//! Only a stack Mortsom owns gives a run nodes to put behind it, and only
//! the Linux client has an NWC wallet at all (the app's Web build stubs it
//! out), so everywhere else such a scenario is skipped with its reason.

use super::*;
use mortsom_common::Secret;
use mortsom_desktop_driver::Platform;
use mortsom_nwc_bridge::backend::WalletBackend;
use mortsom_nwc_bridge::{BridgeEndpoints, NwcBridge};
use mortsom_scenario_kit::WalletRequest;

/// How long the service gets to reach the relay.
const BRIDGE_CONNECT_TIMEOUT: Duration = Duration::from_secs(30);

/// Whether this run can connect an app to a wallet Mortsom provides.
pub(super) fn bridged_app_wallets(options: &RunOptions) -> bool {
    options.stack.is_some() && options.desktop.platform == Platform::Linux
}

/// Why a scenario about the app's own wallet cannot run here.
pub(super) fn unbridged_reason(name: &str, platform: Platform) -> String {
    if platform == Platform::Linux {
        format!(
            "{name} is about the wallet the app is connected to, which a run provides only on \
             a stack Mortsom owns (`mortsom stack up`)"
        )
    } else {
        format!(
            "{name} is about the wallet the app is connected to, and the app has an NWC wallet \
             only on Linux"
        )
    }
}

/// An app connected to a wallet pays and invoices through it on its own:
/// it generates the buyer invoice the moment the form opens. A scenario
/// that pays by hand cannot share a run with one whose apps are connected,
/// so on a run that would mix them the connected-wallet scenarios are
/// skipped; `mortsom run` gives every scenario a run of its own anyway.
pub(super) fn gate_mixed<'a>(
    profile: &str,
    selected: Vec<&'a ScenarioDef>,
    bridged: bool,
) -> (Vec<&'a ScenarioDef>, Vec<ScenarioResult>) {
    let mixed = selected.iter().any(|def| def.needs_app_wallet)
        && selected.iter().any(|def| !def.needs_app_wallet);
    if !bridged || !mixed {
        return (selected, Vec::new());
    }
    let (wallet, rest): (Vec<_>, Vec<_>) = selected.into_iter().partition(|d| d.needs_app_wallet);
    let skipped = wallet
        .into_iter()
        .map(|def| ScenarioResult {
            name: def.name.into(),
            app_profile: profile.to_owned(),
            app_version: None,
            outcome: Outcome::Skipped {
                reason: format!(
                    "{} connects the apps to a wallet and needs a run of its own; this run also \
                     holds scenarios that pay by hand",
                    def.name
                ),
            },
            attempts: 0,
            duration: Duration::ZERO,
        })
        .collect();
    (rest, skipped)
}

impl World<'_> {
    /// Starts one service per actor over its node, before any app runs.
    pub(super) async fn start_bridges(
        &mut self,
        backends: Vec<(&str, Arc<dyn WalletBackend>)>,
        summary: &mut RunSummary,
    ) -> Result<(), String> {
        if backends.len() != mortsom_common::Actor::ALL.len() {
            return Err(record_fail(
                summary,
                "nwc-bridge",
                "both actors need a node Mortsom holds to back their app's wallet".into(),
            ));
        }
        let relay_url = self.env().relay_url;
        for (label, backend) in backends {
            let bridge = NwcBridge::start(
                label,
                BridgeEndpoints {
                    relay_url: &relay_url,
                    app_relay_url: &relay_url,
                },
                backend,
                self.config.run.max_order_sats,
                BRIDGE_CONNECT_TIMEOUT,
            )
            .await
            .map_err(|e| record_fail(summary, "nwc-bridge", e.to_string()))?;
            self.bridges.insert(label.to_owned(), Arc::new(bridge));
        }
        summary.checks.push(
            "nwc-bridge",
            CheckStatus::Pass,
            "alice and bob wallets served over NWC by their nodes",
        );
        Ok(())
    }

    /// The URI `actor`'s app connects with, when the run provides one.
    pub(super) fn app_wallet_uri(&self, actor: mortsom_common::Actor) -> Option<&Secret> {
        self.bridges.get(actor.as_str()).map(|bridge| bridge.uri())
    }

    /// Stops every service and keeps what each app asked of it.
    pub(super) async fn stop_bridges(&mut self, summary: &mut RunSummary) {
        if self.bridges.is_empty() {
            return;
        }
        // Stopped first, so a request answered during teardown is kept.
        let bridges = std::mem::take(&mut self.bridges);
        for bridge in bridges.values() {
            bridge.stop().await;
        }
        let requests: BTreeMap<String, Vec<WalletRequest>> = bridges
            .iter()
            .map(|(label, bridge)| {
                let log = mortsom_scenario_kit::AppWallet::requests(bridge.as_ref());
                (label.clone(), public_requests(log))
            })
            .collect();
        if let Err(e) = self.artifacts.write_json(files::NWC_REQUESTS, &requests) {
            self.evidence_failed(summary, files::NWC_REQUESTS, e);
        }
    }
}

/// The request log as the artifact keeps it: each payment hash cut to the
/// prefix the timeline prints. A whole hash is 64 hex characters, which
/// the redactor removes as a possible secret, and the log would lose what
/// tells one request from another.
pub(super) fn public_requests(log: Vec<WalletRequest>) -> Vec<WalletRequest> {
    log.into_iter()
        .map(|request| WalletRequest {
            payment_hash: request.payment_hash.as_deref().map(short),
            ..request
        })
        .collect()
}
