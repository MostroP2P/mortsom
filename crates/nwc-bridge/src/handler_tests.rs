use std::sync::atomic::{AtomicUsize, Ordering};

use async_trait::async_trait;
use mortsom_scenario_kit::app_wallet::{WalletDisposition, WalletErrorCode, WalletFault};

use super::*;
use crate::backend::{NodeInfo, Paid};

/// BOLT11's own example: 250,000 sats.
const INVOICE: &str = "lnbc2500u1pvjluezsp5zyg3zyg3zyg3zyg3zyg3zyg3zyg3zyg3zyg3zyg3zyg3zyg3zygspp5qqqsyqcyq5rqwzqfqqqsyqcyq5rqwzqfqqqsyqcyq5rqwzqfqypqdq5xysxxatsyp3k7enxv4jsxqzpu9qrsgquk0rl77nj30yxdy8j9vdx85fkpmdla2087ne0xh8nhedh8w27kyke0lp53ut353s06fv3qfegext0eh0ymjpf39tuven09sam30g4vgpfna3rh";
const HASH: &str = "0001020304050607080900010203040506070809000102030405060708090102";
const SATS: u64 = 250_000;

#[derive(Default)]
struct FakeNode {
    payments: AtomicUsize,
    invoices: AtomicUsize,
    fail: bool,
}

#[async_trait]
impl WalletBackend for FakeNode {
    async fn info(&self) -> Result<NodeInfo, String> {
        Ok(NodeInfo {
            alias: "lnd-alice".into(),
            network: "regtest".into(),
        })
    }
    async fn balance_msats(&self) -> Result<u64, String> {
        Ok(500_000_000)
    }
    async fn make_invoice(&self, _: u64, _: &str, _: Option<u64>) -> Result<Secret, String> {
        self.invoices.fetch_add(1, Ordering::SeqCst);
        if self.fail {
            return Err("node down".into());
        }
        Ok(Secret::new(INVOICE))
    }
    async fn pay(&self, _: &Secret) -> Result<Paid, String> {
        self.payments.fetch_add(1, Ordering::SeqCst);
        if self.fail {
            return Err("no route".into());
        }
        Ok(Paid {
            preimage: "00".repeat(32),
            fees_msats: 0,
        })
    }
}

fn pay_request() -> Request {
    Request::pay_invoice(PayInvoiceRequest::new(INVOICE))
}

fn invoice_request(msats: u64) -> Request {
    Request::make_invoice(MakeInvoiceRequest {
        amount: msats,
        description: None,
        description_hash: None,
        expiry: Some(3_600),
    })
}

fn error_of(response: &Option<Response>) -> Option<ErrorCode> {
    response
        .as_ref()
        .and_then(|r| r.error.as_ref())
        .map(|e| e.code)
}

#[tokio::test]
async fn an_unauthorized_payment_never_reaches_the_node() {
    let node = FakeNode::default();
    let policy = Mutex::new(Policy::new(SATS));

    let response = handle(pay_request(), &node, &policy).await;

    assert_eq!(error_of(&response), Some(ErrorCode::Restricted));
    assert_eq!(node.payments.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn an_authorized_payment_is_paid_once_and_answered_with_the_preimage() {
    let node = FakeNode::default();
    let policy = Mutex::new(Policy::new(SATS));
    policy.lock().unwrap().authorize(HASH, SATS);

    let response = handle(pay_request(), &node, &policy).await.unwrap();

    let ResponseResult::PayInvoice(paid) = response.result.unwrap() else {
        panic!("not a pay_invoice result");
    };
    assert_eq!(paid.preimage, "00".repeat(32));
    assert_eq!(node.payments.load(Ordering::SeqCst), 1);
    let log = policy.lock().unwrap().requests();
    assert_eq!(log[0].payment_hash.as_deref(), Some(HASH));
    assert_eq!(log[0].amount_sats, Some(SATS));
}

#[tokio::test]
async fn a_failed_payment_answers_payment_failed_and_is_logged_as_the_nodes() {
    let node = FakeNode {
        fail: true,
        ..FakeNode::default()
    };
    let policy = Mutex::new(Policy::new(SATS));
    policy.lock().unwrap().authorize(HASH, SATS);

    let response = handle(pay_request(), &node, &policy).await;

    assert_eq!(error_of(&response), Some(ErrorCode::PaymentFailed));
    assert_eq!(
        policy.lock().unwrap().requests()[0].disposition,
        WalletDisposition::Failed("PAYMENT_FAILED".into())
    );
}

#[tokio::test]
async fn an_injected_failure_answers_without_paying() {
    let node = FakeNode::default();
    let policy = Mutex::new(Policy::new(SATS));
    policy.lock().unwrap().authorize(HASH, SATS);
    policy.lock().unwrap().inject(
        WalletMethod::PayInvoice,
        WalletFault::Fail(WalletErrorCode::InsufficientBalance),
    );

    let response = handle(pay_request(), &node, &policy).await;

    assert_eq!(error_of(&response), Some(ErrorCode::InsufficientBalance));
    assert_eq!(node.payments.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn a_silenced_request_gets_no_answer() {
    let node = FakeNode::default();
    let policy = Mutex::new(Policy::new(SATS));
    policy
        .lock()
        .unwrap()
        .inject(WalletMethod::MakeInvoice, WalletFault::Silent);

    assert!(
        handle(invoice_request(1_000_000), &node, &policy)
            .await
            .is_none()
    );
    assert_eq!(node.invoices.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn make_invoice_returns_the_nodes_invoice_and_logs_its_hash() {
    let node = FakeNode::default();
    let policy = Mutex::new(Policy::new(SATS));

    let response = handle(invoice_request(SATS * 1000), &node, &policy)
        .await
        .unwrap();

    let ResponseResult::MakeInvoice(made) = response.result.unwrap() else {
        panic!("not a make_invoice result");
    };
    assert_eq!(made.invoice, INVOICE);
    assert_eq!(made.payment_hash.as_deref(), Some(HASH));
    assert_eq!(
        policy.lock().unwrap().requests()[0].payment_hash.as_deref(),
        Some(HASH)
    );
}

#[tokio::test]
async fn make_invoice_refuses_sub_sat_and_over_cap_amounts() {
    let node = FakeNode::default();
    let policy = Mutex::new(Policy::new(SATS));

    let sub_sat = handle(invoice_request(1_500), &node, &policy).await;
    let over = handle(invoice_request((SATS + 1) * 1000), &node, &policy).await;

    assert_eq!(error_of(&sub_sat), Some(ErrorCode::QuotaExceeded));
    assert_eq!(error_of(&over), Some(ErrorCode::QuotaExceeded));
    assert_eq!(node.invoices.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn get_info_advertises_the_offered_methods_and_the_nodes_network() {
    let node = FakeNode::default();
    let policy = Mutex::new(Policy::new(SATS));

    let response = handle(Request::get_info(), &node, &policy).await.unwrap();

    let ResponseResult::GetInfo(info) = response.result.unwrap() else {
        panic!("not a get_info result");
    };
    assert_eq!(info.network.as_deref(), Some("regtest"));
    assert_eq!(info.methods.len(), OFFERED.len());
}

#[tokio::test]
async fn get_balance_reports_msats() {
    let node = FakeNode::default();
    let policy = Mutex::new(Policy::new(SATS));

    let response = handle(Request::get_balance(), &node, &policy)
        .await
        .unwrap();

    assert_eq!(
        response.result,
        Some(ResponseResult::GetBalance(GetBalanceResponse {
            balance: 500_000_000
        }))
    );
}

#[test]
fn unknown_error_names_read_other() {
    assert_eq!(error_code("RESTRICTED"), ErrorCode::Restricted);
    assert_eq!(error_code("nonsense"), ErrorCode::Other);
}

#[test]
fn only_whole_sats_are_an_amount_a_payment_can_be_judged_by() {
    assert_eq!(whole_sats(1_000_000), Some(1_000));
    assert_eq!(whole_sats(0), Some(0));
    assert_eq!(whole_sats(1_500), None);
}

#[tokio::test]
async fn an_invoice_asked_for_by_description_hash_is_refused_before_the_node() {
    let node = FakeNode::default();
    let policy = Mutex::new(Policy::new(SATS));
    let request = Request::make_invoice(MakeInvoiceRequest {
        amount: 1_000_000,
        description: None,
        description_hash: Some("ab".repeat(32)),
        expiry: None,
    });

    let response = handle(request, &node, &policy).await;

    assert_eq!(error_of(&response), Some(ErrorCode::NotImplemented));
    assert_eq!(node.invoices.load(Ordering::SeqCst), 0);
    let log = policy.lock().unwrap().requests();
    assert_eq!(
        log[0].disposition,
        WalletDisposition::Refused("NOT_IMPLEMENTED".into())
    );
}
