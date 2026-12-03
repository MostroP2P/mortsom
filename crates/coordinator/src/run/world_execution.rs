//! Scenario context ownership, cleanup verification and resource teardown.
use super::*;
impl World<'_> {
    /// Runs one scenario (with the retry policy) inside the live world.
    pub(super) async fn execute(
        &self,
        config: &Config,
        def: &ScenarioDef,
        summary: &mut RunSummary,
    ) -> ScenarioResult {
        let (Some(farm), Some(observer), Some(wallets)) =
            (&self.farm, &self.observer, &self.wallets)
        else {
            return ScenarioResult {
                name: def.name.into(),
                app_profile: summary.app_profile.clone(),
                app_version: summary.app_version.clone(),
                outcome: Outcome::Failed {
                    category: mortsom_common::FailureCategory::TestInfrastructure,
                    message: "world not ready".into(),
                },
                attempts: 0,
                duration: Duration::ZERO,
            };
        };
        let actors: Vec<ActorSession> = farm
            .sessions()
            .into_iter()
            .map(|(actor, ui)| ActorSession {
                actor,
                ui,
                wallet_label: actor.as_str().to_owned(),
            })
            .collect();
        let ctx = Context {
            journal: recovery::journal(&self.desktop),
            adapter: Arc::clone(&self.deps.adapter),
            actors,
            env: self.env(),
            relay: Arc::clone(observer),
            wallets: Arc::clone(wallets),
            node_wallets: self.node_wallets.clone(),
            app_wallets: self
                .bridges
                .iter()
                .map(|(label, bridge)| {
                    let wallet: Arc<dyn mortsom_scenario_kit::AppWallet> = bridge.clone();
                    (label.clone(), wallet)
                })
                .collect(),
            relay_control: Arc::new(NoRelayControl),
            solver: self
                .solver
                .clone()
                .map(|solver| solver as Arc<dyn mortsom_scenario_kit::context::DisputeSolver>),
            budget: Arc::clone(&self.budget),
            cleanup: Arc::clone(&self.cleanup),
            timeline: Arc::clone(&self.timeline),
            evidence: Arc::new(ArtifactSink::new(
                self.artifacts.clone(),
                Arc::clone(&self.recorder),
            )),
            pending_holds: Mutex::new(BTreeMap::new()),
            mainnet: self.mainnet,
            amount_sats: config.run.amount_sats,
            fiat_code: config.run.fiat_code.clone(),
            fiat_amount: config.run.fiat_amount,
            payment_method: config.run.payment_method.clone(),
            ui_timeout: Duration::from_secs(config.ui_timeout_secs()),
            state_timeout: Duration::from_secs(config.run.state_timeout_secs),
            settle_timeout: Duration::from_secs(config.run.settle_timeout_secs),
            expiration_timeout: Duration::from_secs(config.run.expiration_timeout_secs),
            recovery: RecoveryTiming {
                quiet_window: Duration::from_secs(config.run.quiet_window_secs),
                background_secs: config.run.background_secs,
                outage: Duration::from_secs(config.run.outage_secs),
            },
            limits: config.run.payout_limits,
        };
        if self.desktop.resume
            && let Some(journal) = self.desktop.recovery.as_ref()
        {
            for event in journal.snapshot().events {
                if let mortsom_scenario_kit::journal::RecoveryEvent::OrderFound { actor, order } =
                    event
                {
                    ctx.cleanup.register(actor, &order);
                }
            }
        }
        let result = self
            .timings
            .time(
                "scenario",
                None,
                execute_scenario(def, &ctx, &summary.app_profile, summary.app_version.clone()),
            )
            .await;
        // Before cleanup: the moment of interest is the failure, not after
        // the sweep has spent its own deadlines on a stack that is gone.
        let result = attribution::after_failure(
            config,
            self.deps.net,
            &self.timeline,
            &self.timings,
            result,
        )
        .await;
        if let Some(journal) = self.desktop.recovery.as_ref() {
            let discovery = self
                .timings
                .time("discovery", None, recovery::discover(&ctx, journal))
                .await;
            // Audited only after discovery, so an order the app lists wins,
            // and across the quiet window, so a request the client sent
            // before it died has had its chance to be published.
            let audit = match self.desktop.relay_audit.as_ref() {
                Some(source) if recovery::unresolved_submissions(journal) => Some(
                    self.timings
                        .time(
                            "relay-quiet",
                            None,
                            recovery::observe_relay_quiet(
                                journal,
                                ctx.recovery.quiet_window,
                                || source.fetch(),
                            ),
                        )
                        .await,
                ),
                _ => None,
            };
            recovery::settle_after_scenario(journal, discovery, audit, &mut summary.checks);
        }
        self.timings
            .time("cleanup", None, execute::sweep_cleanup(&ctx))
            .await;
        if let Some(journal) = self.desktop.recovery.as_ref()
            && let Err(error) = self
                .timings
                .time("payments", None, recovery::verify_payments(&ctx, journal))
                .await
        {
            summary
                .checks
                .push("recovery-payments", CheckStatus::Fail, error);
        }
        result
    }

    /// Cleanup report, teardown of devices and relay, evidence flush.
    pub(super) async fn tear_down(&mut self, summary: &mut RunSummary) {
        let started = tokio::time::Instant::now();
        let mut ui = BTreeMap::new();
        summary.cleanup = Some(self.cleanup.report());
        summary.budget = Some(
            self.budget
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .totals(),
        );
        if let Some(observer) = self.observer.take() {
            for event in observer.snapshot() {
                self.timeline.push_at(
                    event.received_at_ms,
                    TimelineKind::RelayEvent,
                    None,
                    format!(
                        "relay: kind {} from {} (event {})",
                        event.kind,
                        short(&event.author),
                        short(&event.id)
                    ),
                    Some(event.id.clone()),
                );
                if let Err(e) = self.artifacts.append_jsonl(files::RELAY_EVENTS, &event) {
                    self.evidence_failed(summary, files::RELAY_EVENTS, e);
                }
            }
            observer.stop().await;
        }
        if let Some(solver) = self.solver.take() {
            solver.stop().await;
        }
        self.stop_bridges(summary).await;
        if let Some(wallets) = self.wallets.take() {
            let payments = serde_json::json!({
                "observations": wallets.snapshot(),
                "budget": summary.budget,
            });
            if let Err(e) = self.artifacts.write_json(files::WALLET_PAYMENTS, &payments) {
                self.evidence_failed(summary, files::WALLET_PAYMENTS, e);
            }
        }
        if let Some(farm) = self.farm.take() {
            let clocks = farm.ui_clocks();
            // The clients' own logs go with their profiles; keep them first.
            for (actor, session) in farm.sessions() {
                for (name, text) in session.diagnostics().await {
                    if let Err(e) = self
                        .artifacts
                        .write_actor_text(actor.as_str(), &name, &text)
                    {
                        self.evidence_failed(summary, &format!("{actor}/{name}"), e);
                    }
                }
            }
            summary.farm_teardown = farm.tear_down().await;
            // Read once the sessions have ended, so their `end` is counted.
            ui = clocks.times();
            let ok = summary.farm_teardown.iter().all(|i| i.ok);
            summary.checks.push(
                "client-teardown",
                if ok {
                    CheckStatus::Pass
                } else {
                    CheckStatus::Fail
                },
                format!("{} items", summary.farm_teardown.len()),
            );
        }
        if let Err(e) = self.artifacts.write_text(
            files::TIMELINE,
            &self.timeline.render(&format!("Run {}", summary.run_id)),
        ) {
            self.evidence_failed(summary, files::TIMELINE, e);
        }
        if let Err(e) = self
            .artifacts
            .write_json(files::TIMELINE_JSON, &self.timeline.entries())
        {
            self.evidence_failed(summary, files::TIMELINE_JSON, e);
        }
        if let Some(journal) = self.desktop.recovery.as_ref() {
            recovery::finish(journal, summary, self.artifacts);
        }
        self.timings
            .record("teardown", None, started, tokio::time::Instant::now());
        self.timings.persist(self.artifacts, ui);
    }

    pub(super) fn evidence_failed(
        &self,
        summary: &mut RunSummary,
        file: &str,
        error: std::io::Error,
    ) {
        let detail = self
            .artifacts
            .redact(&format!("cannot persist {file}: {error}"));
        error!(%detail, "teardown evidence failed");
        // Retention and acceptance inspect checks after every resource has been stopped.
        summary
            .checks
            .push("teardown-evidence", CheckStatus::Fail, detail);
    }
}
