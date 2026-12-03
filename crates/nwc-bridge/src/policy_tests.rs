use super::*;
use mortsom_scenario_kit::app_wallet::WalletErrorCode;

const HASH: &str = "ab12cd";

fn code_of(verdict: &Verdict) -> Option<&'static str> {
    match verdict {
        Verdict::Answer { code, .. } => Some(code),
        _ => None,
    }
}

#[test]
fn refuses_a_payment_nobody_authorized() {
    let mut policy = Policy::new(5_000);

    let (verdict, _) = policy.admit_payment(Some(HASH), Some(1_000));

    assert_eq!(code_of(&verdict), Some(RESTRICTED));
    assert_eq!(
        policy.requests()[0].disposition,
        WalletDisposition::Refused(RESTRICTED.into())
    );
}

#[test]
fn serves_an_authorized_payment_exactly_once() {
    let mut policy = Policy::new(5_000);
    policy.authorize("AB12CD", 1_000);

    let (first, _) = policy.admit_payment(Some(HASH), Some(1_000));
    let (second, _) = policy.admit_payment(Some(HASH), Some(1_000));

    assert_eq!(first, Verdict::Serve);
    assert_eq!(code_of(&second), Some(RESTRICTED));
}

#[test]
fn refuses_an_authorized_hash_asking_more_than_reserved() {
    let mut policy = Policy::new(5_000);
    policy.authorize(HASH, 1_000);

    let (verdict, _) = policy.admit_payment(Some(HASH), Some(1_001));

    assert_eq!(code_of(&verdict), Some(QUOTA_EXCEEDED));
    // The authorization survives a refused attempt.
    assert_eq!(
        policy.admit_payment(Some(HASH), Some(1_000)).0,
        Verdict::Serve
    );
}

#[test]
fn refuses_an_amountless_or_unreadable_invoice() {
    let mut policy = Policy::new(5_000);
    policy.authorize(HASH, 1_000);

    assert_eq!(
        code_of(&policy.admit_payment(Some(HASH), None).0),
        Some(RESTRICTED)
    );
    assert_eq!(
        code_of(&policy.admit_payment(None, Some(1_000)).0),
        Some(RESTRICTED)
    );
}

#[test]
fn an_injected_fault_preempts_an_authorized_payment_and_keeps_it() {
    let mut policy = Policy::new(5_000);
    policy.authorize(HASH, 1_000);
    policy.inject(
        WalletMethod::PayInvoice,
        WalletFault::Fail(WalletErrorCode::PaymentFailed),
    );

    let (faulted, _) = policy.admit_payment(Some(HASH), Some(1_000));
    let (then, _) = policy.admit_payment(Some(HASH), Some(1_000));

    assert_eq!(code_of(&faulted), Some("PAYMENT_FAILED"));
    assert_eq!(
        policy.requests()[0].disposition,
        WalletDisposition::Faulted("PAYMENT_FAILED".into())
    );
    assert_eq!(then, Verdict::Serve);
}

#[test]
fn a_silent_fault_applies_to_one_request_only() {
    let mut policy = Policy::new(5_000);
    policy.inject(WalletMethod::MakeInvoice, WalletFault::Silent);

    assert_eq!(policy.admit_invoice(1_000, false).0, Verdict::Silence);
    assert_eq!(policy.admit_invoice(1_000, false).0, Verdict::Serve);
    assert_eq!(
        policy.requests()[0].disposition,
        WalletDisposition::Silenced
    );
}

#[test]
fn issues_invoices_only_within_the_cap() {
    let mut policy = Policy::new(5_000);

    assert_eq!(
        code_of(&policy.admit_invoice(0, false).0),
        Some(QUOTA_EXCEEDED)
    );
    assert_eq!(
        code_of(&policy.admit_invoice(5_001, false).0),
        Some(QUOTA_EXCEEDED)
    );
    assert_eq!(policy.admit_invoice(5_000, false).0, Verdict::Serve);
}

#[test]
fn records_the_issued_hash_and_node_failures() {
    let mut policy = Policy::new(5_000);
    let (_, issued) = policy.admit_invoice(1_000, false);
    policy.authorize(HASH, 1_000);
    let (_, paid) = policy.admit_payment(Some(HASH), Some(1_000));

    policy.issued(issued, "FFEE");
    policy.node_failed(paid, "PAYMENT_FAILED");

    let log = policy.requests();
    assert_eq!(log[0].payment_hash.as_deref(), Some("ffee"));
    assert_eq!(
        log[1].disposition,
        WalletDisposition::Failed("PAYMENT_FAILED".into())
    );
}

#[test]
fn queries_are_served_unless_a_fault_waits_and_unknown_methods_are_refused() {
    let mut policy = Policy::new(5_000);
    policy.inject(
        WalletMethod::GetBalance,
        WalletFault::Fail(WalletErrorCode::Internal),
    );

    assert_eq!(policy.admit_query(WalletMethod::GetInfo).0, Verdict::Serve);
    assert_eq!(
        code_of(&policy.admit_query(WalletMethod::GetBalance).0),
        Some("INTERNAL")
    );
    assert_eq!(code_of(&policy.refuse_unknown().0), Some(NOT_IMPLEMENTED));
}

#[test]
fn an_invoice_is_claimed_once_whatever_the_case_of_its_hash() {
    let mut policy = Policy::new(1_000);

    assert!(!policy.is_claimed("AB"));
    assert!(policy.claim("ab"));
    assert!(policy.is_claimed("AB"));
    assert!(!policy.claim("AB"));
}

#[test]
fn a_revoked_authorization_pays_nothing() {
    let mut policy = Policy::new(1_000);
    policy.authorize("AA", 100);

    policy.revoke("aa");

    let (verdict, _) = policy.admit_payment(Some("aa"), Some(100));
    assert!(
        matches!(
            verdict,
            Verdict::Answer {
                code: RESTRICTED,
                ..
            }
        ),
        "{verdict:?}"
    );
}

#[test]
fn an_invoice_by_description_hash_is_refused_unless_a_fault_comes_first() {
    let mut policy = Policy::new(5_000);
    policy.inject(WalletMethod::MakeInvoice, WalletFault::Silent);

    assert_eq!(policy.admit_invoice(1_000, true).0, Verdict::Silence);
    assert_eq!(
        code_of(&policy.admit_invoice(1_000, true).0),
        Some(NOT_IMPLEMENTED)
    );
}
