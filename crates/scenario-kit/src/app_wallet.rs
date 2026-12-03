//! The wallet an app is connected to over NWC, when Mortsom provides it.
//!
//! On a stack Mortsom owns, a scenario about the app's own wallet gets a
//! NIP-47 wallet service per actor, backed by the actor's node. The app
//! connects to it through its settings like to any NWC wallet, and pays
//! and invoices through it; the node underneath is still Mortsom's, so
//! every payment is observed and accounted exactly as on the manual path.
//!
//! Scenarios reach that service only through [`AppWallet`]: they authorize
//! the one payment they expect, inject the failures they are about, and
//! read back what the app asked for. Keys and the connection URI never
//! leave the provider.

use serde::Serialize;

/// The NIP-47 methods a scenario can steer or observe.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WalletMethod {
    /// `pay_invoice`.
    PayInvoice,
    /// `make_invoice`.
    MakeInvoice,
    /// `get_info`.
    GetInfo,
    /// `get_balance`.
    GetBalance,
    /// Any other method; the service answers `NOT_IMPLEMENTED`.
    Other,
}

impl WalletMethod {
    /// The NIP-47 method name.
    pub fn as_str(self) -> &'static str {
        match self {
            WalletMethod::PayInvoice => "pay_invoice",
            WalletMethod::MakeInvoice => "make_invoice",
            WalletMethod::GetInfo => "get_info",
            WalletMethod::GetBalance => "get_balance",
            WalletMethod::Other => "other",
        }
    }
}

/// What the service does with the next request of a method, instead of
/// serving it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WalletFault {
    /// Answers with this NIP-47 error code; nothing reaches the node.
    Fail(WalletErrorCode),
    /// Never answers: the wallet is unreachable for that request.
    Silent,
}

/// The NIP-47 error codes a fault can answer with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum WalletErrorCode {
    /// `INSUFFICIENT_BALANCE`.
    InsufficientBalance,
    /// `PAYMENT_FAILED`.
    PaymentFailed,
    /// `QUOTA_EXCEEDED`.
    QuotaExceeded,
    /// `RESTRICTED`.
    Restricted,
    /// `INTERNAL`.
    Internal,
}

impl WalletErrorCode {
    /// The NIP-47 wire name.
    pub fn as_str(self) -> &'static str {
        match self {
            WalletErrorCode::InsufficientBalance => "INSUFFICIENT_BALANCE",
            WalletErrorCode::PaymentFailed => "PAYMENT_FAILED",
            WalletErrorCode::QuotaExceeded => "QUOTA_EXCEEDED",
            WalletErrorCode::Restricted => "RESTRICTED",
            WalletErrorCode::Internal => "INTERNAL",
        }
    }
}

/// How the service disposed of one request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "code")]
pub enum WalletDisposition {
    /// Accepted and handed to the node.
    Served,
    /// Refused by the service's own rules (an unauthorized payment, an
    /// amount over the cap, an unknown method), with the code sent.
    Refused(String),
    /// Answered with an injected error code.
    Faulted(String),
    /// Deliberately left unanswered.
    Silenced,
    /// The node failed it; the error code sent.
    Failed(String),
}

/// One request the app sent, as the service saw it. Carries hashes and
/// amounts, never an invoice.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WalletRequest {
    /// Which method.
    pub method: WalletMethod,
    /// The payment hash of the invoice paid or issued, when there was one.
    pub payment_hash: Option<String>,
    /// The amount in sats, when the request named or implied one.
    pub amount_sats: Option<u64>,
    /// What the service did with it. A `pay_invoice` reads `Served` once
    /// the node took it, whether or not it has settled.
    pub disposition: WalletDisposition,
}

/// The connected wallet a scenario steers.
pub trait AppWallet: Send + Sync {
    /// Allows exactly one payment of the invoice with `payment_hash`, of at
    /// most `max_sats`. Any other `pay_invoice` is refused `RESTRICTED`, so
    /// the app can never spend what the run did not reserve.
    fn authorize_payment(&self, payment_hash: &str, max_sats: u64);
    /// Withdraws an authorization the wallet has not used: the step that
    /// gave it ended without the wallet paying.
    fn revoke_payment(&self, payment_hash: &str);
    /// The next request of `method` meets `fault` instead of the node.
    fn inject(&self, method: WalletMethod, fault: WalletFault);
    /// Every request so far, in arrival order.
    fn requests(&self) -> Vec<WalletRequest>;
    /// Records that an order handed in the invoice with `payment_hash`;
    /// false when one already had, so no invoice pays out twice.
    fn claim_invoice(&self, payment_hash: &str) -> bool;
    /// Whether an order already handed in the invoice with `payment_hash`.
    fn is_claimed(&self, payment_hash: &str) -> bool;
}
