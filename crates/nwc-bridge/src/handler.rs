//! One NIP-47 request in, at most one response out. No transport here:
//! the service opens the event, this decides and talks to the node.

use std::sync::Mutex;

use mortsom_common::Secret;
use mortsom_observers::wallet::{amount_msats_of, payment_hash_of};
use mortsom_scenario_kit::app_wallet::WalletMethod;
use nostr_sdk::prelude::nip47::{
    ErrorCode, GetBalanceResponse, GetInfoResponse, MakeInvoiceRequest, MakeInvoiceResponse,
    Method, NIP47Error, PayInvoiceRequest, PayInvoiceResponse, Request, RequestParams, Response,
    ResponseResult,
};

use crate::backend::WalletBackend;
use crate::policy::{Entry, Policy, Verdict};

/// Description of every invoice the service issues when the app names none.
pub const DEFAULT_MEMO: &str = "mortsom nwc";

/// The methods the service offers, as advertised in its info event.
pub const OFFERED: [Method; 4] = [
    Method::PayInvoice,
    Method::MakeInvoice,
    Method::GetBalance,
    Method::GetInfo,
];

/// Serves `request`; `None` means no answer is sent.
pub async fn handle(
    request: Request,
    backend: &dyn WalletBackend,
    policy: &Mutex<Policy>,
) -> Option<Response> {
    let method = request.method.clone();
    match request.params {
        RequestParams::PayInvoice(params) => pay(method, params, backend, policy).await,
        RequestParams::MakeInvoice(params) => invoice(method, params, backend, policy).await,
        RequestParams::GetInfo => info(method, backend, policy).await,
        RequestParams::GetBalance => balance(method, backend, policy).await,
        _ => {
            let (verdict, _) = lock(policy).refuse_unknown();
            answer(method, verdict)
        }
    }
}

async fn pay(
    method: Method,
    params: PayInvoiceRequest,
    backend: &dyn WalletBackend,
    policy: &Mutex<Policy>,
) -> Option<Response> {
    let invoice = Secret::new(params.invoice);
    let hash = payment_hash_of(&invoice).ok();
    // An amount supplied beside the invoice means an amountless invoice the
    // payer prices: never one a run reserved, so it reads as unreadable.
    let amount = match params.amount {
        Some(_) => None,
        None => amount_msats_of(&invoice)
            .ok()
            .flatten()
            .and_then(whole_sats),
    };
    let (verdict, entry) = lock(policy).admit_payment(hash.as_deref(), amount);
    if verdict != Verdict::Serve {
        return answer(method, verdict);
    }
    match backend.pay(&invoice).await {
        Ok(paid) => success(
            method,
            ResponseResult::PayInvoice(PayInvoiceResponse {
                preimage: paid.preimage,
                fees_paid: Some(paid.fees_msats),
            }),
        ),
        Err(detail) => node_failure(method, policy, entry, ErrorCode::PaymentFailed, detail),
    }
}

async fn invoice(
    method: Method,
    params: MakeInvoiceRequest,
    backend: &dyn WalletBackend,
    policy: &Mutex<Policy>,
) -> Option<Response> {
    // Sub-sat amounts cannot be issued exactly; zero sats is refused as
    // outside the cap, like any amount the run would not invoice.
    let sats = if params.amount.is_multiple_of(1000) {
        params.amount / 1000
    } else {
        0
    };
    let (verdict, entry) = lock(policy).admit_invoice(sats, params.description_hash.is_some());
    if verdict != Verdict::Serve {
        return answer(method, verdict);
    }
    let memo = params
        .description
        .filter(|d| !d.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_MEMO.to_owned());
    let issued = match backend.make_invoice(sats, &memo, params.expiry).await {
        Ok(invoice) => invoice,
        Err(detail) => {
            return node_failure(method, policy, entry, ErrorCode::Internal, detail);
        }
    };
    let Ok(hash) = payment_hash_of(&issued) else {
        let detail = "the node issued an unreadable invoice".to_owned();
        return node_failure(method, policy, entry, ErrorCode::Internal, detail);
    };
    lock(policy).issued(entry, &hash);
    success(
        method,
        ResponseResult::MakeInvoice(MakeInvoiceResponse {
            invoice: issued.expose().to_owned(),
            payment_hash: Some(hash),
            description: Some(memo),
            description_hash: None,
            preimage: None,
            amount: Some(params.amount),
            created_at: None,
            expires_at: None,
        }),
    )
}

async fn info(
    method: Method,
    backend: &dyn WalletBackend,
    policy: &Mutex<Policy>,
) -> Option<Response> {
    let (verdict, entry) = lock(policy).admit_query(WalletMethod::GetInfo);
    if verdict != Verdict::Serve {
        return answer(method, verdict);
    }
    match backend.info().await {
        Ok(node) => success(
            method,
            ResponseResult::GetInfo(GetInfoResponse {
                alias: Some(node.alias),
                color: None,
                pubkey: None,
                network: Some(node.network),
                block_height: None,
                block_hash: None,
                methods: OFFERED.to_vec(),
                notifications: Vec::new(),
            }),
        ),
        Err(detail) => node_failure(method, policy, entry, ErrorCode::Internal, detail),
    }
}

async fn balance(
    method: Method,
    backend: &dyn WalletBackend,
    policy: &Mutex<Policy>,
) -> Option<Response> {
    let (verdict, entry) = lock(policy).admit_query(WalletMethod::GetBalance);
    if verdict != Verdict::Serve {
        return answer(method, verdict);
    }
    match backend.balance_msats().await {
        Ok(balance) => success(
            method,
            ResponseResult::GetBalance(GetBalanceResponse { balance }),
        ),
        Err(detail) => node_failure(method, policy, entry, ErrorCode::Internal, detail),
    }
}

/// `msats` in sats, or `None` when it is not a whole number of them: a
/// fraction would otherwise be rounded down under the authorized amount.
pub fn whole_sats(msats: u64) -> Option<u64> {
    msats.is_multiple_of(1000).then_some(msats / 1000)
}

fn node_failure(
    method: Method,
    policy: &Mutex<Policy>,
    entry: Entry,
    code: ErrorCode,
    detail: String,
) -> Option<Response> {
    tracing::warn!(method = %method, error = %detail, "nwc bridge: the node failed a request");
    lock(policy).node_failed(entry, code_name(code));
    failure(
        method,
        code,
        "the wallet's node could not complete the request".into(),
    )
}

fn answer(method: Method, verdict: Verdict) -> Option<Response> {
    match verdict {
        Verdict::Serve => None,
        Verdict::Silence => None,
        Verdict::Answer { code, message, .. } => failure(method, error_code(code), message),
    }
}

fn success(method: Method, result: ResponseResult) -> Option<Response> {
    Some(Response {
        result_type: method,
        error: None,
        result: Some(result),
    })
}

fn failure(method: Method, code: ErrorCode, message: String) -> Option<Response> {
    Some(Response {
        result_type: method,
        error: Some(NIP47Error { code, message }),
        result: None,
    })
}

/// The wire code for a policy's error name; unknown names read `OTHER`.
pub fn error_code(name: &str) -> ErrorCode {
    match name {
        "RATE_LIMITED" => ErrorCode::RateLimited,
        "NOT_IMPLEMENTED" => ErrorCode::NotImplemented,
        "INSUFFICIENT_BALANCE" => ErrorCode::InsufficientBalance,
        "PAYMENT_FAILED" => ErrorCode::PaymentFailed,
        "NOT_FOUND" => ErrorCode::NotFound,
        "QUOTA_EXCEEDED" => ErrorCode::QuotaExceeded,
        "RESTRICTED" => ErrorCode::Restricted,
        "UNAUTHORIZED" => ErrorCode::Unauthorized,
        "INTERNAL" => ErrorCode::Internal,
        _ => ErrorCode::Other,
    }
}

fn code_name(code: ErrorCode) -> &'static str {
    match code {
        ErrorCode::PaymentFailed => "PAYMENT_FAILED",
        ErrorCode::Internal => "INTERNAL",
        _ => "OTHER",
    }
}

fn lock(policy: &Mutex<Policy>) -> std::sync::MutexGuard<'_, Policy> {
    policy.lock().unwrap_or_else(|p| p.into_inner())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#[path = "handler_tests.rs"]
mod tests;
