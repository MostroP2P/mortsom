//! What the wallet service lets through: pure state, no I/O.
//!
//! A payment goes to the node only when a scenario authorized its exact
//! hash, once, for at most the sats it reserved; an invoice is issued only
//! up to the run's per-order cap. Injected faults pre-empt both. Every
//! request is logged with how it was disposed of.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use mortsom_scenario_kit::app_wallet::{
    WalletDisposition, WalletFault, WalletMethod, WalletRequest,
};

/// NIP-47 code for a payment the run did not authorize.
pub const RESTRICTED: &str = "RESTRICTED";
/// NIP-47 code for an amount over the run's cap.
pub const QUOTA_EXCEEDED: &str = "QUOTA_EXCEEDED";
/// NIP-47 code for a method the service does not offer.
pub const NOT_IMPLEMENTED: &str = "NOT_IMPLEMENTED";

/// What to do with one request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// Hand it to the node.
    Serve,
    /// Answer with this error, without the node.
    Answer {
        /// NIP-47 error code.
        code: &'static str,
        /// Human-readable message.
        message: String,
        /// True when a scenario injected it; false for the service's own
        /// refusal.
        injected: bool,
    },
    /// Send nothing back.
    Silence,
}

/// A logged request's position, to record what the node made of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Entry(usize);

/// The service's rules and memory for one actor.
#[derive(Debug)]
pub struct Policy {
    max_invoice_sats: u64,
    authorized: BTreeMap<String, u64>,
    faults: BTreeMap<WalletMethod, VecDeque<WalletFault>>,
    log: Vec<WalletRequest>,
    claimed: BTreeSet<String>,
}

impl Policy {
    /// A policy that issues invoices of at most `max_invoice_sats` and
    /// pays nothing until authorized.
    pub fn new(max_invoice_sats: u64) -> Self {
        Self {
            max_invoice_sats,
            authorized: BTreeMap::new(),
            faults: BTreeMap::new(),
            log: Vec::new(),
            claimed: BTreeSet::new(),
        }
    }

    /// Allows one payment of `hash` for at most `max_sats`.
    pub fn authorize(&mut self, hash: &str, max_sats: u64) {
        self.authorized.insert(hash.to_ascii_lowercase(), max_sats);
    }

    /// Withdraws an authorization not yet used: the step that gave it ended
    /// without the wallet paying, so nothing may pay it later.
    pub fn revoke(&mut self, hash: &str) {
        self.authorized.remove(&hash.to_ascii_lowercase());
    }

    /// Queues `fault` for the next request of `method`.
    pub fn inject(&mut self, method: WalletMethod, fault: WalletFault) {
        self.faults.entry(method).or_default().push_back(fault);
    }

    /// Every request so far.
    pub fn requests(&self) -> Vec<WalletRequest> {
        self.log.clone()
    }

    /// Judges a `pay_invoice` for the invoice with `hash` and `amount_sats`
    /// (`None` when the invoice could not be read or names no amount).
    pub fn admit_payment(
        &mut self,
        hash: Option<&str>,
        amount_sats: Option<u64>,
    ) -> (Verdict, Entry) {
        let hash = hash.map(str::to_ascii_lowercase);
        let verdict = match self.take_fault(WalletMethod::PayInvoice) {
            Some(fault) => fault_verdict(fault),
            None => self.authorized_payment(hash.as_deref(), amount_sats),
        };
        let entry = self.log(WalletMethod::PayInvoice, hash, amount_sats, &verdict);
        (verdict, entry)
    }

    /// Judges a `make_invoice` for `amount_sats`. One asked for by
    /// `description_hash` is refused: the node cannot commit to a hash.
    pub fn admit_invoice(&mut self, amount_sats: u64, by_hash: bool) -> (Verdict, Entry) {
        let verdict = match self.take_fault(WalletMethod::MakeInvoice) {
            Some(fault) => fault_verdict(fault),
            None if by_hash => refusal(
                NOT_IMPLEMENTED,
                "invoices by description_hash are not offered by this wallet".into(),
            ),
            None if amount_sats == 0 || amount_sats > self.max_invoice_sats => refusal(
                QUOTA_EXCEEDED,
                format!(
                    "{amount_sats} sats is outside this wallet's 1..={} sats",
                    self.max_invoice_sats
                ),
            ),
            None => Verdict::Serve,
        };
        let entry = self.log(WalletMethod::MakeInvoice, None, Some(amount_sats), &verdict);
        (verdict, entry)
    }

    /// Judges a read-only request (`get_info`, `get_balance`).
    pub fn admit_query(&mut self, method: WalletMethod) -> (Verdict, Entry) {
        let verdict = self
            .take_fault(method)
            .map_or(Verdict::Serve, fault_verdict);
        let entry = self.log(method, None, None, &verdict);
        (verdict, entry)
    }

    /// Refuses a method the service does not offer.
    pub fn refuse_unknown(&mut self) -> (Verdict, Entry) {
        let verdict = refusal(NOT_IMPLEMENTED, "method not offered by this wallet".into());
        let entry = self.log(WalletMethod::Other, None, None, &verdict);
        (verdict, entry)
    }

    /// Records that an order handed in the invoice with `hash`; false when
    /// one already had.
    pub fn claim(&mut self, hash: &str) -> bool {
        self.claimed.insert(hash.to_ascii_lowercase())
    }

    /// Whether an order already handed in the invoice with `hash`.
    pub fn is_claimed(&self, hash: &str) -> bool {
        self.claimed.contains(&hash.to_ascii_lowercase())
    }

    /// Records the hash of the invoice the node issued for `entry`.
    pub fn issued(&mut self, entry: Entry, hash: &str) {
        if let Some(request) = self.log.get_mut(entry.0) {
            request.payment_hash = Some(hash.to_ascii_lowercase());
        }
    }

    /// Records that the node failed `entry` with `code`.
    pub fn node_failed(&mut self, entry: Entry, code: &str) {
        if let Some(request) = self.log.get_mut(entry.0) {
            request.disposition = WalletDisposition::Failed(code.to_owned());
        }
    }

    fn take_fault(&mut self, method: WalletMethod) -> Option<WalletFault> {
        self.faults.get_mut(&method).and_then(VecDeque::pop_front)
    }

    fn authorized_payment(&mut self, hash: Option<&str>, amount_sats: Option<u64>) -> Verdict {
        let (Some(hash), Some(amount)) = (hash, amount_sats) else {
            return refusal(
                RESTRICTED,
                "only invoices with an amount can be paid".into(),
            );
        };
        let Some(&max) = self.authorized.get(hash) else {
            return refusal(RESTRICTED, "this payment was not authorized".into());
        };
        if amount > max {
            return refusal(
                QUOTA_EXCEEDED,
                format!("{amount} sats exceeds the {max} sats authorized"),
            );
        }
        self.authorized.remove(hash);
        Verdict::Serve
    }

    fn log(
        &mut self,
        method: WalletMethod,
        payment_hash: Option<String>,
        amount_sats: Option<u64>,
        verdict: &Verdict,
    ) -> Entry {
        let disposition = match verdict {
            Verdict::Serve => WalletDisposition::Served,
            Verdict::Silence => WalletDisposition::Silenced,
            Verdict::Answer {
                code,
                injected: true,
                ..
            } => WalletDisposition::Faulted((*code).to_owned()),
            Verdict::Answer { code, .. } => WalletDisposition::Refused((*code).to_owned()),
        };
        self.log.push(WalletRequest {
            method,
            payment_hash,
            amount_sats,
            disposition,
        });
        Entry(self.log.len() - 1)
    }
}

fn refusal(code: &'static str, message: String) -> Verdict {
    Verdict::Answer {
        code,
        message,
        injected: false,
    }
}

fn fault_verdict(fault: WalletFault) -> Verdict {
    match fault {
        WalletFault::Silent => Verdict::Silence,
        WalletFault::Fail(code) => Verdict::Answer {
            code: code.as_str(),
            message: format!("injected {}", code.as_str()),
            injected: true,
        },
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#[path = "policy_tests.rs"]
mod tests;
