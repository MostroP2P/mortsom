//! Shared test fixtures: a state-only adapter, a UI session that does
//! nothing, a wallet reader with no payments and a context factory.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use mortsom_app_contract::{
    AdapterError, AppAdapter, AppOrderState, AppProfile, CancelOutcome, CapabilitySet,
    DeviceContext, Identity, OrderDraft, OrderReference, OrderState, PaymentHandoff, PaymentPath,
    TestEnvironment, VisibleOrder, WalletConnection,
};
use mortsom_common::Actor;
use mortsom_common::{Lane, Secret};
use mortsom_observers::relay::{ObserverScope, RelayObserver};
use mortsom_observers::wallet::{WalletObserver, WalletReader};
use mortsom_ui_driver::error::UiError;
use mortsom_ui_driver::ui::UiSession;
use nostr_sdk::prelude::Keys;

use crate::budget::{Budget, SpendCaps};
use crate::cleanup::CleanupRegistry;
use crate::context::{ActorSession, Context};
use crate::evidence::NullSink;
use crate::recovery::{NoRelayControl, RelayControl};
use crate::timeline::Timeline;

/// Adapter whose only observation is a shared mutable state.
pub struct StateAdapter(pub Mutex<OrderState>);

#[async_trait]
impl AppAdapter for StateAdapter {
    fn profile(&self) -> AppProfile {
        AppProfile {
            name: "fake".into(),
        }
    }
    fn capabilities(&self) -> CapabilitySet {
        CapabilitySet::default()
    }
    async fn onboard(
        &self,
        _: &DeviceContext<'_>,
        _: &TestEnvironment,
    ) -> Result<Identity, AdapterError> {
        Err(AdapterError::infrastructure("no"))
    }
    async fn displayed_identity(&self, _: &DeviceContext<'_>) -> Result<Identity, AdapterError> {
        Err(AdapterError::infrastructure("no"))
    }
    async fn configure_node_and_relay(
        &self,
        _: &DeviceContext<'_>,
        _: &TestEnvironment,
    ) -> Result<(), AdapterError> {
        Ok(())
    }
    async fn configure_nwc(
        &self,
        _: &DeviceContext<'_>,
        _: &str,
        _: &Secret,
    ) -> Result<WalletConnection, AdapterError> {
        Err(AdapterError::infrastructure("no"))
    }
    async fn owned_orders(&self, _: &DeviceContext<'_>) -> Result<Vec<String>, AdapterError> {
        Ok(vec![])
    }
    async fn create_order(
        &self,
        _: &DeviceContext<'_>,
        _: &OrderDraft,
    ) -> Result<VisibleOrder, AdapterError> {
        Err(AdapterError::infrastructure("no"))
    }
    async fn find_and_take_order(
        &self,
        _: &DeviceContext<'_>,
        _: &OrderReference,
    ) -> Result<(), AdapterError> {
        Ok(())
    }
    async fn pay_hold_invoice(
        &self,
        _: &DeviceContext<'_>,
        _: &OrderReference,
        _: PaymentPath,
    ) -> Result<PaymentHandoff, AdapterError> {
        Err(AdapterError::infrastructure("no"))
    }
    async fn provide_buyer_invoice(
        &self,
        _: &DeviceContext<'_>,
        _: &OrderReference,
        _: Option<&Secret>,
    ) -> Result<Option<Secret>, AdapterError> {
        Ok(None)
    }
    async fn confirm_fiat_sent(
        &self,
        _: &DeviceContext<'_>,
        _: &OrderReference,
    ) -> Result<(), AdapterError> {
        Ok(())
    }
    async fn release(&self, _: &DeviceContext<'_>, _: &OrderReference) -> Result<(), AdapterError> {
        Ok(())
    }
    async fn cancel_if_open(
        &self,
        _: &DeviceContext<'_>,
        _: &OrderReference,
    ) -> Result<CancelOutcome, AdapterError> {
        Ok(CancelOutcome::NotFound)
    }
    async fn visible_actions(
        &self,
        _: &DeviceContext<'_>,
        _: &OrderReference,
    ) -> Result<Vec<String>, AdapterError> {
        Ok(vec![])
    }
    async fn cancel_payment(
        &self,
        _: &DeviceContext<'_>,
        _: &OrderReference,
    ) -> Result<(), AdapterError> {
        Ok(())
    }
    async fn observe_order(
        &self,
        _: &DeviceContext<'_>,
        _: &OrderReference,
    ) -> Result<AppOrderState, AdapterError> {
        let state = *self.0.lock().unwrap();
        Ok(AppOrderState {
            state,
            raw_label: state.as_str().into(),
        })
    }
}

/// UI session that accepts every command and finds nothing.
pub struct NoUi;
#[async_trait]
impl UiSession for NoUi {
    async fn exists(&self, _: &str) -> Result<bool, UiError> {
        Ok(false)
    }
    async fn wait_for(&self, _: &str, _: Duration) -> Result<(), UiError> {
        Ok(())
    }
    async fn wait_gone(&self, _: &str, _: Duration) -> Result<(), UiError> {
        Ok(())
    }
    async fn tap(&self, _: &str) -> Result<(), UiError> {
        Ok(())
    }
    async fn type_text(&self, _: &str, _: &str) -> Result<(), UiError> {
        Ok(())
    }
    async fn text_of(&self, _: &str) -> Result<String, UiError> {
        Ok(String::new())
    }
    async fn is_enabled(&self, _: &str) -> Result<bool, UiError> {
        Ok(true)
    }
    async fn label_of(&self, _: &str) -> Result<String, UiError> {
        Ok(String::new())
    }
    async fn screenshot_png(&self) -> Result<Vec<u8>, UiError> {
        Ok(vec![])
    }
    async fn page_source(&self) -> Result<String, UiError> {
        Ok(String::new())
    }
    async fn background(&self, _: u64) -> Result<(), UiError> {
        Ok(())
    }
    async fn terminate_app(&self) -> Result<(), UiError> {
        Ok(())
    }
    async fn activate_app(&self) -> Result<(), UiError> {
        Ok(())
    }
    async fn clear_app(&self) -> Result<(), UiError> {
        Ok(())
    }
    async fn set_connectivity(&self, _: bool) -> Result<(), UiError> {
        Ok(())
    }
    async fn hide_keyboard(&self) -> Result<(), UiError> {
        Ok(())
    }
    async fn set_orientation(&self, _: bool) -> Result<(), UiError> {
        Ok(())
    }
    async fn end(&self) -> Result<(), UiError> {
        Ok(())
    }
}

/// Wallet reader with no payments.
pub struct NoWallet;
#[async_trait]
impl WalletReader for NoWallet {
    async fn lookup(
        &self,
        _: &str,
    ) -> Result<Option<(u64, u64, mortsom_observers::wallet::PaymentState)>, String> {
        Ok(None)
    }
}

/// A context over `adapter` with two silent actors and short deadlines.
pub fn context(adapter: Arc<dyn AppAdapter>) -> Context {
    context_with(adapter, Arc::new(NoRelayControl))
}

/// Same as [`context`] with an explicit relay control.
pub fn context_with(adapter: Arc<dyn AppAdapter>, relay_control: Arc<dyn RelayControl>) -> Context {
    Context {
        journal: Arc::new(crate::journal::NoJournal),
        node_wallets: std::collections::BTreeMap::new(),
        app_wallets: std::collections::BTreeMap::new(),
        adapter,
        actors: vec![
            ActorSession {
                actor: Actor::Alice,
                ui: Arc::new(NoUi),
                wallet_label: "alice".into(),
            },
            ActorSession {
                actor: Actor::Bob,
                ui: Arc::new(NoUi),
                wallet_label: "bob".into(),
            },
        ],
        env: TestEnvironment {
            mostro_pubkey: "x".into(),
            relay_url: "ws://r".into(),
            lane: Lane::Local,
        },
        relay: Arc::new(RelayObserver::detached(ObserverScope::daemon_only(
            Keys::generate().public_key(),
        ))),
        relay_control,
        solver: None,
        wallets: Arc::new(WalletObserver::new(vec![(
            "alice".into(),
            Arc::new(NoWallet) as Arc<dyn WalletReader>,
        )])),
        budget: Arc::new(Mutex::new(Budget::new(SpendCaps::new(10, 10).unwrap()))),
        cleanup: Arc::new(CleanupRegistry::default()),
        timeline: Arc::new(Timeline::default()),
        evidence: Arc::new(NullSink),
        pending_holds: Mutex::new(std::collections::BTreeMap::new()),
        mainnet: None,
        limits: crate::context::PayoutLimits::default(),
        amount_sats: 5,
        fiat_code: "USD".into(),
        fiat_amount: 1,
        payment_method: "cash".into(),
        ui_timeout: Duration::from_millis(10),
        state_timeout: Duration::from_millis(300),
        settle_timeout: Duration::from_millis(10),
        expiration_timeout: Duration::from_millis(300),
        recovery: crate::context::RecoveryTiming {
            quiet_window: Duration::from_millis(20),
            background_secs: 1,
            outage: Duration::from_millis(5),
        },
    }
}

/// A connected wallet whose request log a test writes.
#[derive(Default)]
pub struct LoggedWallet {
    /// The requests it reports.
    pub log: Mutex<Vec<crate::app_wallet::WalletRequest>>,
    /// Authorizations it was given.
    pub authorized: Mutex<Vec<(String, u64)>>,
    /// Invoices an order handed in.
    pub claimed: Mutex<std::collections::BTreeSet<String>>,
    /// Authorizations withdrawn.
    pub revoked: Mutex<Vec<String>>,
    /// Faults it was told to inject.
    pub injected: Mutex<
        Vec<(
            crate::app_wallet::WalletMethod,
            crate::app_wallet::WalletFault,
        )>,
    >,
}

impl crate::app_wallet::AppWallet for LoggedWallet {
    fn authorize_payment(&self, payment_hash: &str, max_sats: u64) {
        self.authorized
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .push((payment_hash.to_owned(), max_sats));
    }
    fn revoke_payment(&self, payment_hash: &str) {
        self.revoked
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .push(payment_hash.to_owned());
    }
    fn inject(
        &self,
        method: crate::app_wallet::WalletMethod,
        fault: crate::app_wallet::WalletFault,
    ) {
        self.injected
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .push((method, fault));
    }
    fn requests(&self) -> Vec<crate::app_wallet::WalletRequest> {
        self.log.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }
    fn claim_invoice(&self, payment_hash: &str) -> bool {
        self.claimed
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(payment_hash.to_owned())
    }
    fn is_claimed(&self, payment_hash: &str) -> bool {
        self.claimed
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .contains(payment_hash)
    }
}
