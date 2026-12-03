#![allow(clippy::unwrap_used, clippy::expect_used)]
//! The service end to end: an in-memory relay, the bridge over a fake
//! node, and the `nwc` client crate standing in for the app.

use std::str::FromStr;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use mortsom_common::Secret;
use mortsom_nwc_bridge::backend::{NodeInfo, Paid, WalletBackend};
use mortsom_nwc_bridge::{BridgeEndpoints, NwcBridge};
use mortsom_scenario_kit::app_wallet::{
    AppWallet, WalletDisposition, WalletErrorCode, WalletFault, WalletMethod,
};
use nostr_sdk::prelude::MockRelay;
use nostr_sdk::prelude::nip47::{MakeInvoiceRequest, NostrWalletConnectUri, PayInvoiceRequest};
use nwc::NostrWalletConnect;

const INVOICE: &str = "lnbc2500u1pvjluezsp5zyg3zyg3zyg3zyg3zyg3zyg3zyg3zyg3zyg3zyg3zyg3zyg3zygspp5qqqsyqcyq5rqwzqfqqqsyqcyq5rqwzqfqqqsyqcyq5rqwzqfqypqdq5xysxxatsyp3k7enxv4jsxqzpu9qrsgquk0rl77nj30yxdy8j9vdx85fkpmdla2087ne0xh8nhedh8w27kyke0lp53ut353s06fv3qfegext0eh0ymjpf39tuven09sam30g4vgpfna3rh";
const HASH: &str = "0001020304050607080900010203040506070809000102030405060708090102";
const SATS: u64 = 250_000;
const TIMEOUT: Duration = Duration::from_secs(5);

struct FakeNode;

#[async_trait]
impl WalletBackend for FakeNode {
    async fn info(&self) -> Result<NodeInfo, String> {
        Ok(NodeInfo {
            alias: "lnd-bob".into(),
            network: "regtest".into(),
        })
    }
    async fn balance_msats(&self) -> Result<u64, String> {
        Ok(7_000)
    }
    async fn make_invoice(&self, _: u64, _: &str, _: Option<u64>) -> Result<Secret, String> {
        Ok(Secret::new(INVOICE))
    }
    async fn pay(&self, _: &Secret) -> Result<Paid, String> {
        Ok(Paid {
            preimage: "11".repeat(32),
            fees_msats: 0,
        })
    }
}

/// A node whose payments stay in flight a while and then fail, which the
/// service would record as a node failure.
struct SlowFailingNode;

#[async_trait]
impl WalletBackend for SlowFailingNode {
    async fn info(&self) -> Result<NodeInfo, String> {
        FakeNode.info().await
    }
    async fn balance_msats(&self) -> Result<u64, String> {
        FakeNode.balance_msats().await
    }
    async fn make_invoice(
        &self,
        sats: u64,
        memo: &str,
        expiry: Option<u64>,
    ) -> Result<Secret, String> {
        FakeNode.make_invoice(sats, memo, expiry).await
    }
    async fn pay(&self, _: &Secret) -> Result<Paid, String> {
        tokio::time::sleep(Duration::from_millis(300)).await;
        Err("no route".into())
    }
}

async fn bridge(relay: &MockRelay) -> (NwcBridge, NostrWalletConnect) {
    bridge_over(relay, Arc::new(FakeNode)).await
}

async fn bridge_over(
    relay: &MockRelay,
    node: Arc<dyn WalletBackend>,
) -> (NwcBridge, NostrWalletConnect) {
    let url = relay.url().await.to_string();
    let bridge = NwcBridge::start(
        "bob",
        BridgeEndpoints {
            relay_url: &url,
            app_relay_url: &url,
        },
        node,
        SATS,
        TIMEOUT,
    )
    .await
    .expect("bridge starts");
    let uri = NostrWalletConnectUri::from_str(bridge.uri().expose()).expect("valid uri");
    let app = NostrWalletConnect::builder(uri).timeout(TIMEOUT).build();
    (bridge, app)
}

#[tokio::test]
async fn an_app_reads_info_and_balance_through_the_relay() {
    let relay = MockRelay::run().await.unwrap();
    let (bridge, app) = bridge(&relay).await;

    let info = app.get_info().await.unwrap();
    let balance = app.get_balance().await.unwrap();

    assert_eq!(info.network.as_deref(), Some("regtest"));
    assert_eq!(balance.balance, 7_000);
    bridge.stop().await;
}

#[tokio::test]
async fn an_app_pays_only_what_the_scenario_authorized() {
    let relay = MockRelay::run().await.unwrap();
    let (bridge, app) = bridge(&relay).await;

    let refused = app.pay_invoice(PayInvoiceRequest::new(INVOICE)).await;
    bridge.authorize_payment(HASH, SATS);
    let paid = app
        .pay_invoice(PayInvoiceRequest::new(INVOICE))
        .await
        .unwrap();

    assert!(refused.is_err());
    assert_eq!(paid.preimage, "11".repeat(32));
    let log = bridge.requests();
    assert_eq!(
        log[0].disposition,
        WalletDisposition::Refused("RESTRICTED".into())
    );
    assert_eq!(log[1].disposition, WalletDisposition::Served);
    bridge.stop().await;
}

#[tokio::test]
async fn an_app_gets_an_invoice_and_injected_failures() {
    let relay = MockRelay::run().await.unwrap();
    let (bridge, app) = bridge(&relay).await;
    let request = || MakeInvoiceRequest {
        amount: SATS * 1000,
        description: None,
        description_hash: None,
        expiry: Some(3_600),
    };

    bridge.inject(
        WalletMethod::MakeInvoice,
        WalletFault::Fail(WalletErrorCode::Internal),
    );
    let failed = app.make_invoice(request()).await;
    let made = app.make_invoice(request()).await.unwrap();

    assert!(failed.is_err());
    assert_eq!(made.invoice, INVOICE);
    let log = bridge.requests();
    assert_eq!(
        log[0].disposition,
        WalletDisposition::Faulted("INTERNAL".into())
    );
    assert_eq!(log[1].payment_hash.as_deref(), Some(HASH));
    bridge.stop().await;
}

/// Once `stop` returns, the request log is final: a payment still in flight
/// is ended with the service and records nothing afterwards.
#[tokio::test]
async fn the_request_log_is_final_once_the_bridge_stopped() {
    let relay = MockRelay::run().await.unwrap();
    let (bridge, app) = bridge_over(&relay, Arc::new(SlowFailingNode)).await;
    bridge.authorize_payment(HASH, SATS);
    let paying =
        tokio::spawn(async move { app.pay_invoice(PayInvoiceRequest::new(INVOICE)).await });
    let deadline = tokio::time::Instant::now() + TIMEOUT;
    while bridge.requests().is_empty() {
        assert!(
            tokio::time::Instant::now() < deadline,
            "the payment never arrived"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    bridge.stop().await;
    let at_stop = bridge.requests();
    tokio::time::sleep(Duration::from_millis(500)).await;

    assert_eq!(at_stop[0].disposition, WalletDisposition::Served);
    assert_eq!(bridge.requests(), at_stop);
    paying.abort();
}
