//! A NIP-47 wallet service for one actor, backed by a node Mortsom holds.
//!
//! The app connects to it through its own settings, exactly as to any NWC
//! wallet, and pays and invoices through it over the run's relay. Mortsom
//! keeps the node, so every payment is still observed on it, and keeps the
//! rules: only payments a scenario authorized are made (see [`policy`]),
//! and scenarios can make the wallet fail or fall silent. The connection
//! URI is a [`Secret`] and never reaches logs or artifacts.

pub mod backend;
pub mod handler;
pub mod policy;
pub mod seen;
pub mod transport;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use std::pin::Pin;

use futures::{Stream, StreamExt};
use mortsom_common::Secret;
use mortsom_scenario_kit::app_wallet::{AppWallet, WalletFault, WalletMethod, WalletRequest};
use nostr_sdk::prelude::{Client, ClientNotification, Event, Filter, Kind, RelayUrl, Timestamp};
use thiserror::Error;
use tokio::sync::oneshot;
use tokio::task::{JoinHandle, JoinSet};

use crate::backend::WalletBackend;
use crate::policy::Policy;
use crate::seen::Seen;
use crate::transport::Connection;

/// Why the service could not start. Never carries key material.
#[derive(Debug, Error)]
pub enum BridgeError {
    /// A relay URL is malformed.
    #[error("{label}: NWC bridge relay URL `{url}` is invalid")]
    RelayUrl {
        /// Actor label.
        label: String,
        /// The URL.
        url: String,
    },
    /// The relay could not be reached or refused the service.
    #[error("{label}: NWC bridge cannot use the relay: {detail}")]
    Relay {
        /// Actor label.
        label: String,
        /// Why.
        detail: String,
    },
}

/// Where the service listens and what the app is told.
pub struct BridgeEndpoints<'a> {
    /// The relay as Mortsom reaches it.
    pub relay_url: &'a str,
    /// The relay as the app reaches it, written into the URI.
    pub app_relay_url: &'a str,
}

/// A running wallet service.
pub struct NwcBridge {
    label: String,
    uri: Secret,
    client: Client,
    policy: Arc<Mutex<Policy>>,
    task: Mutex<Option<JoinHandle<()>>>,
    shutdown: Mutex<Option<oneshot::Sender<()>>>,
}

impl NwcBridge {
    /// Starts a service for `label` over `backend`, issuing invoices of at
    /// most `max_invoice_sats` and paying nothing until authorized.
    pub async fn start(
        label: &str,
        endpoints: BridgeEndpoints<'_>,
        backend: Arc<dyn WalletBackend>,
        max_invoice_sats: u64,
        timeout: Duration,
    ) -> Result<Self, BridgeError> {
        let url = parse_url(label, endpoints.relay_url)?;
        let app_url = parse_url(label, endpoints.app_relay_url)?;
        let connection = Arc::new(Connection::generate());
        let relay_error = |detail: String| BridgeError::Relay {
            label: label.to_owned(),
            detail,
        };
        let client = connect(&url, timeout).await.map_err(relay_error)?;
        let info = connection.info_event().map_err(relay_error)?;
        client
            .send_event(&info)
            .await
            .map_err(|e| relay_error(e.to_string()))?;
        // Listening starts before the subscription: a request the relay
        // delivers before the serving task first polls is not missed.
        let notifications = client.notifications();
        client
            .subscribe(
                Filter::new()
                    .kind(Kind::WalletConnectRequest)
                    .author(connection.client_public_key())
                    .pubkey(connection.service().public_key())
                    .since(Timestamp::now()),
            )
            .await
            .map_err(|e| relay_error(e.to_string()))?;
        let policy = Arc::new(Mutex::new(Policy::new(max_invoice_sats)));
        let uri = Secret::new(connection.uri(app_url).to_string());
        let (shutdown, stopping) = oneshot::channel();
        let task = tokio::spawn(serve(
            client.clone(),
            Arc::clone(&connection),
            backend,
            Arc::clone(&policy),
            notifications,
            stopping,
        ));
        tracing::info!(wallet = %label, "nwc bridge listening");
        Ok(Self {
            label: label.to_owned(),
            uri,
            client,
            policy,
            task: Mutex::new(Some(task)),
            shutdown: Mutex::new(Some(shutdown)),
        })
    }

    /// The URI the app connects with.
    pub fn uri(&self) -> &Secret {
        &self.uri
    }

    /// Actor label.
    pub fn label(&self) -> &str {
        &self.label
    }

    /// Stops serving, waits for the serving loop to end, and disconnects:
    /// once it returns no request is answered or recorded any more. A
    /// payment the node already took is left to the node and its observer.
    pub async fn stop(&self) {
        let shutdown = self
            .shutdown
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .take();
        if let Some(shutdown) = shutdown {
            // The loop is gone already when the receiver is.
            let _ = shutdown.send(());
        }
        let task = self.task.lock().unwrap_or_else(|p| p.into_inner()).take();
        if let Some(task) = task
            && let Err(e) = task.await
        {
            tracing::warn!(error = %e, "nwc bridge: serving loop ended abnormally");
        }
        self.client.disconnect().await;
    }
}

impl AppWallet for NwcBridge {
    fn authorize_payment(&self, payment_hash: &str, max_sats: u64) {
        lock(&self.policy).authorize(payment_hash, max_sats);
    }

    fn inject(&self, method: WalletMethod, fault: WalletFault) {
        lock(&self.policy).inject(method, fault);
    }

    fn requests(&self) -> Vec<WalletRequest> {
        lock(&self.policy).requests()
    }

    fn claim_invoice(&self, payment_hash: &str) -> bool {
        lock(&self.policy).claim(payment_hash)
    }

    fn is_claimed(&self, payment_hash: &str) -> bool {
        lock(&self.policy).is_claimed(payment_hash)
    }

    fn revoke_payment(&self, payment_hash: &str) {
        lock(&self.policy).revoke(payment_hash);
    }
}

impl Drop for NwcBridge {
    fn drop(&mut self) {
        let task = self.task.get_mut().unwrap_or_else(|p| p.into_inner());
        if let Some(task) = task.take() {
            task.abort();
        }
    }
}

fn parse_url(label: &str, url: &str) -> Result<RelayUrl, BridgeError> {
    RelayUrl::parse(url).map_err(|_| BridgeError::RelayUrl {
        label: label.to_owned(),
        url: url.to_owned(),
    })
}

async fn connect(url: &RelayUrl, timeout: Duration) -> Result<Client, String> {
    let client = Client::default();
    client
        .add_relay(url.clone())
        .await
        .map_err(|e| e.to_string())?;
    let output = client.try_connect().timeout(timeout).await;
    if output.success.contains_key(url) {
        return Ok(client);
    }
    Err(output
        .failed
        .get(url)
        .map(ToString::to_string)
        .unwrap_or_else(|| "not connected".into()))
}

/// How many request ids are remembered to drop a relay's replays.
const SEEN_CAPACITY: usize = 1024;

/// Serves requests until told to stop. Each request runs on its own task: a
/// hold invoice's payment stays open until the trade releases it, and must
/// not hold up the next request. On stop the loop takes no more requests
/// and ends every request task, waiting until each has, so nothing is
/// recorded after it returns; a payment the node already took is left to
/// the node, which the run observes. A request seen before is not answered
/// again.
async fn serve(
    client: Client,
    connection: Arc<Connection>,
    backend: Arc<dyn WalletBackend>,
    policy: Arc<Mutex<Policy>>,
    mut notifications: Pin<Box<dyn Stream<Item = ClientNotification> + Send>>,
    mut stopping: oneshot::Receiver<()>,
) {
    let mut seen = Seen::new(SEEN_CAPACITY);
    let mut tasks = JoinSet::new();
    loop {
        let notification = tokio::select! {
            _ = &mut stopping => break,
            next = notifications.next() => match next {
                Some(notification) => notification,
                None => break,
            },
        };
        while tasks.try_join_next().is_some() {}
        let ClientNotification::Event { event, .. } = notification else {
            continue;
        };
        if !seen.first_time(event.id) {
            continue;
        }
        tasks.spawn(respond(
            client.clone(),
            Arc::clone(&connection),
            Arc::clone(&backend),
            Arc::clone(&policy),
            *event,
        ));
    }
    tasks.shutdown().await;
}

async fn respond(
    client: Client,
    connection: Arc<Connection>,
    backend: Arc<dyn WalletBackend>,
    policy: Arc<Mutex<Policy>>,
    event: Event,
) {
    let (request, cipher) = match connection.open(&event) {
        Ok(opened) => opened,
        Err(e) => {
            tracing::debug!(error = %e, "nwc bridge: event ignored");
            return;
        }
    };
    let Some(response) = handler::handle(request, backend.as_ref(), &policy).await else {
        return;
    };
    match connection.seal(&response, &event, cipher) {
        Ok(sealed) => {
            if let Err(e) = client.send_event(&sealed).await {
                tracing::warn!(error = %e, "nwc bridge: response not delivered");
            }
        }
        Err(e) => tracing::warn!(error = %e, "nwc bridge: response not sealed"),
    }
}

fn lock(policy: &Mutex<Policy>) -> std::sync::MutexGuard<'_, Policy> {
    policy.lock().unwrap_or_else(|p| p.into_inner())
}
