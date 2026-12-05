//! Taking an order may land directly on its invoice form, before trade detail.
use super::*;

const PAY_ORDER_ID: &str = "pay.order_id";

fn taken_form(kind: OrderKind, identity: &str) -> FakeUi {
    let ui = FakeUi::default();
    ui.present(&[
        Ids::ORDER_ADD_FAB,
        Ids::ORDER_BOOK_TAB_BUY,
        Ids::ORDER_BOOK_TAB_SELL,
    ]);
    let (tab, form, id) = match kind {
        OrderKind::Sell => (
            Ids::ORDER_BOOK_TAB_BUY,
            Ids::INVOICE_TEXT,
            Ids::INVOICE_ORDER_ID,
        ),
        OrderKind::Buy => (
            Ids::ORDER_BOOK_TAB_SELL,
            Ids::PAY_INVOICE_TEXT,
            PAY_ORDER_ID,
        ),
    };
    ui.on_tap(tab, &["order.book.item.o1"]);
    ui.on_tap("order.book.item.o1", &[Ids::ORDER_TAKE_CONFIRM]);
    ui.on_tap(Ids::ORDER_TAKE_CONFIRM, &[form, id]);
    ui.on_tap_hide(
        Ids::ORDER_TAKE_CONFIRM,
        &[
            Ids::ORDER_ADD_FAB,
            Ids::ORDER_BOOK_TAB_BUY,
            Ids::ORDER_BOOK_TAB_SELL,
            Ids::ORDER_TAKE_CONFIRM,
        ],
    );
    ui.label(id, identity);
    ui.label(Ids::PAY_INVOICE_TEXT, "private-hold-invoice");
    ui
}

#[tokio::test]
async fn sell_take_accepts_only_the_bound_buyer_invoice_form_and_observes_taken() {
    take_and_observe_form(OrderKind::Sell, "waiting-invoice").await;
}

#[tokio::test]
async fn buy_take_accepts_only_the_bound_seller_pay_form_and_observes_taken() {
    take_and_observe_form(OrderKind::Buy, "waiting-payment").await;
}

async fn take_and_observe_form(kind: OrderKind, raw: &str) {
    let ui = taken_form(kind, "o1");
    let order = OrderReference::with_kind("o1", kind);
    let a = adapter();
    a.find_and_take_order(&device(&ui), &order).await.unwrap();
    let before = ui.calls();
    let state = a.observe_order(&device(&ui), &order).await.unwrap();
    assert_eq!(state.state, OrderState::Taken);
    assert_eq!(state.raw_label, raw);
    assert_eq!(
        ui.calls(),
        before,
        "reading the form must not navigate away"
    );
    assert_eq!(
        before
            .iter()
            .filter(|call| *call == "tap order.take.confirm")
            .count(),
        1
    );
}

#[tokio::test]
async fn a_foreign_take_form_never_proves_the_requested_order_was_taken() {
    for kind in [OrderKind::Sell, OrderKind::Buy] {
        let ui = taken_form(kind, "other-order");
        let order = OrderReference::with_kind("o1", kind);
        assert!(
            adapter()
                .find_and_take_order(&device(&ui), &order)
                .await
                .is_err()
        );
        assert!(adapter().observe_order(&device(&ui), &order).await.is_err());
    }
}

#[tokio::test]
async fn existing_bound_seller_form_exposes_the_invoice_without_reopening_or_paying() {
    let ui = FakeUi::default();
    ui.present(&[Ids::PAY_INVOICE_TEXT, PAY_ORDER_ID]);
    ui.label(PAY_ORDER_ID, "o1");
    ui.label(Ids::PAY_INVOICE_TEXT, "private-hold-invoice");
    let handoff = adapter()
        .pay_hold_invoice(
            &device(&ui),
            &OrderReference::with_kind("o1", OrderKind::Buy),
            PaymentPath::ExternalWallet,
        )
        .await
        .unwrap();
    assert_eq!(handoff.invoice.unwrap().expose(), "private-hold-invoice");
    assert!(
        ui.calls().is_empty(),
        "manual payment only reads the bound form"
    );
}

#[tokio::test]
async fn foreign_seller_form_never_exposes_an_invoice_for_payment() {
    let ui = FakeUi::default();
    ui.present(&[Ids::PAY_INVOICE_TEXT, PAY_ORDER_ID]);
    ui.label(PAY_ORDER_ID, "other-order");
    ui.label(Ids::PAY_INVOICE_TEXT, "private-hold-invoice");
    assert!(
        adapter()
            .pay_hold_invoice(
                &device(&ui),
                &OrderReference::with_kind("o1", OrderKind::Buy),
                PaymentPath::ExternalWallet,
            )
            .await
            .is_err()
    );
    assert!(ui.calls().is_empty());
}

#[tokio::test]
async fn buyer_submission_leaves_the_form_and_observes_the_returned_trade_status() {
    let ui = taken_form(OrderKind::Sell, "o1");
    let a = adapter();
    let order = OrderReference::with_kind("o1", OrderKind::Sell);
    a.find_and_take_order(&device(&ui), &order).await.unwrap();
    ui.present(&[Ids::INVOICE_SUBMIT]);
    ui.on_tap(
        Ids::INVOICE_SUBMIT,
        &[
            Ids::ORDER_STATUS,
            Ids::ORDER_ID,
            Ids::ORDER_ADD_FAB,
            Ids::NAV_TRADES,
            "trades.item.o1",
        ],
    );
    ui.on_tap_hide(
        Ids::INVOICE_SUBMIT,
        &[Ids::INVOICE_TEXT, Ids::INVOICE_ORDER_ID],
    );
    ui.label(Ids::ORDER_ID, "o1");
    ui.label(Ids::ORDER_STATUS, "active");
    a.provide_buyer_invoice(&device(&ui), &order, Some(&Secret::new("private-invoice")))
        .await
        .unwrap();
    let state = a.observe_order(&device(&ui), &order).await.unwrap();
    assert_eq!(state.state, OrderState::Active);
    assert_eq!(state.raw_label, "active");
}

/// A detail screen in transition reads its order id blank or stale for a
/// moment. The live Web run of 2026-09-09 polled Alice's screen while a
/// route settled and rejected her own trade as "a different order"; only a
/// readout that stays wrong after settling is foreign.
#[tokio::test]
async fn an_order_id_still_settling_is_waited_for_not_rejected() {
    let ui = taken_form(OrderKind::Sell, "o1");
    let a = adapter();
    let order = OrderReference::with_kind("o1", OrderKind::Sell);
    a.find_and_take_order(&device(&ui), &order).await.unwrap();
    ui.present(&[Ids::INVOICE_SUBMIT]);
    ui.on_tap(
        Ids::INVOICE_SUBMIT,
        &[
            Ids::ORDER_STATUS,
            Ids::ORDER_ID,
            Ids::ORDER_ADD_FAB,
            Ids::NAV_TRADES,
            "trades.item.o1",
        ],
    );
    ui.on_tap_hide(
        Ids::INVOICE_SUBMIT,
        &[Ids::INVOICE_TEXT, Ids::INVOICE_ORDER_ID],
    );
    ui.label(Ids::ORDER_ID, "o1");
    ui.label(Ids::ORDER_STATUS, "fiat-sent");
    a.provide_buyer_invoice(&device(&ui), &order, Some(&Secret::new("private-invoice")))
        .await
        .unwrap();

    ui.label_settles(Ids::ORDER_ID, "", 2);
    let state = a.observe_order(&device(&ui), &order).await.unwrap();
    assert_eq!(state.state, OrderState::FiatSent);

    ui.label(Ids::ORDER_ID, "o2");
    let failure = a.observe_order(&device(&ui), &order).await.unwrap_err();
    assert!(
        failure.message.contains("shows `o2`, expected `o1`"),
        "{failure:?}"
    );
}

/// The maker of a buy lands on the invoice form before the seller's hold is
/// accepted; the daemon's request then rebuilds the form and drops the typed
/// invoice. Bob's live Web buy of 2026-09-09 pressed a disabled submit over
/// an empty field. The invoice is typed again; submit is still pressed once.
#[tokio::test]
async fn an_invoice_the_app_dropped_is_typed_again_and_submitted_once() {
    let ui = taken_form(OrderKind::Sell, "o1");
    let a = adapter();
    let order = OrderReference::with_kind("o1", OrderKind::Sell);
    a.find_and_take_order(&device(&ui), &order).await.unwrap();
    ui.present(&[Ids::INVOICE_SUBMIT]);
    ui.on_tap(
        Ids::INVOICE_SUBMIT,
        &[
            Ids::ORDER_STATUS,
            Ids::ORDER_ID,
            Ids::ORDER_ADD_FAB,
            Ids::NAV_TRADES,
            "trades.item.o1",
        ],
    );
    ui.on_tap_hide(
        Ids::INVOICE_SUBMIT,
        &[Ids::INVOICE_TEXT, Ids::INVOICE_ORDER_ID],
    );
    ui.label(Ids::ORDER_ID, "o1");
    ui.label(Ids::ORDER_STATUS, "active");
    ui.wipes_text(Ids::INVOICE_TEXT, 1);

    a.provide_buyer_invoice(&device(&ui), &order, Some(&Secret::new("private-invoice")))
        .await
        .unwrap();

    let calls = ui.calls();
    assert_eq!(
        calls
            .iter()
            .filter(|c| c.starts_with("type invoice.text"))
            .count(),
        2,
        "{calls:?}"
    );
    assert_eq!(
        calls.iter().filter(|c| *c == "tap invoice.submit").count(),
        1,
        "{calls:?}"
    );
}

/// Opening a trade that waits on this user's invoice lands on the invoice
/// form, whose cancel button cancels the order. Cleanup must use it instead
/// of waiting for a detail screen that never comes.
#[tokio::test]
async fn cancel_from_the_invoice_form_uses_the_forms_cancel_button() {
    let ui = taken_form(OrderKind::Sell, "o1");
    let a = adapter();
    let order = OrderReference::with_kind("o1", OrderKind::Sell);
    a.find_and_take_order(&device(&ui), &order).await.unwrap();
    // Back leaves the form for the book, where the trade is listed; opening
    // it returns to the form.
    ui.present(&[Ids::NAV_TRADES, "trades.item.o1", Ids::APPBAR_BACK]);
    ui.on_tap(Ids::APPBAR_BACK, &[Ids::ORDER_ADD_FAB]);
    ui.on_tap_hide(
        Ids::APPBAR_BACK,
        &[Ids::INVOICE_TEXT, Ids::INVOICE_ORDER_ID],
    );
    ui.on_tap(
        "trades.item.o1",
        &[
            Ids::INVOICE_TEXT,
            Ids::INVOICE_ORDER_ID,
            Ids::INVOICE_CANCEL,
        ],
    );
    ui.on_tap(Ids::INVOICE_CANCEL, &[Ids::TRADE_CANCEL_CONFIRM]);

    let outcome = a.cancel_if_open(&device(&ui), &order).await.unwrap();

    assert_eq!(outcome, CancelOutcome::Cancelled);
    let calls = ui.calls();
    assert!(
        calls.contains(&"tap invoice.cancel".to_owned()),
        "{calls:?}"
    );
    assert!(
        calls.contains(&"tap trade.cancel.confirm".to_owned()),
        "{calls:?}"
    );
}

/// The detail read leaves an open form and reopens the trade: a trade the
/// app routes straight back to the invoice form is one the daemon has asked
/// an invoice for; one that opens on its detail shows that status instead.
#[tokio::test]
async fn the_detail_read_reports_where_the_reopened_trade_lands() {
    let ui = taken_form(OrderKind::Sell, "o1");
    let a = adapter();
    let order = OrderReference::with_kind("o1", OrderKind::Sell);
    a.find_and_take_order(&device(&ui), &order).await.unwrap();
    ui.present(&[Ids::NAV_TRADES, "trades.item.o1", Ids::APPBAR_BACK]);
    ui.on_tap(Ids::APPBAR_BACK, &[Ids::ORDER_ADD_FAB]);
    ui.on_tap_hide(
        Ids::APPBAR_BACK,
        &[Ids::INVOICE_TEXT, Ids::INVOICE_ORDER_ID],
    );
    ui.on_tap(
        "trades.item.o1",
        &[Ids::INVOICE_TEXT, Ids::INVOICE_ORDER_ID],
    );

    let state = a.observe_order_detail(&device(&ui), &order).await.unwrap();
    assert_eq!(state.raw_label, "waiting-invoice");
    assert_eq!(state.state, OrderState::Taken);

    // Before the daemon asks, the same trade opens on its detail.
    let ui = taken_form(OrderKind::Sell, "o1");
    a.find_and_take_order(&device(&ui), &order).await.unwrap();
    ui.present(&[Ids::NAV_TRADES, "trades.item.o1", Ids::APPBAR_BACK]);
    ui.on_tap(Ids::APPBAR_BACK, &[Ids::ORDER_ADD_FAB]);
    ui.on_tap_hide(
        Ids::APPBAR_BACK,
        &[Ids::INVOICE_TEXT, Ids::INVOICE_ORDER_ID],
    );
    ui.on_tap("trades.item.o1", &[Ids::ORDER_STATUS, Ids::ORDER_ID]);
    ui.label(Ids::ORDER_ID, "o1");
    ui.label(Ids::ORDER_STATUS, "waiting-payment");
    let state = a.observe_order_detail(&device(&ui), &order).await.unwrap();
    assert_eq!(state.raw_label, "waiting-payment");
}

/// With a wallet connected the app routes the seller to the wallet's pay
/// form: the pay button and the order id, no QR. A live run read that form
/// as no screen at all and timed out waiting for `taken`.
fn taken_with_a_connected_wallet() -> FakeUi {
    let ui = taken_form(OrderKind::Buy, "o1");
    ui.on_tap(Ids::ORDER_TAKE_CONFIRM, &[Ids::PAY_NWC, PAY_ORDER_ID]);
    ui
}

#[tokio::test]
async fn the_connected_wallets_pay_form_is_a_seller_waiting_to_pay() {
    let ui = taken_with_a_connected_wallet();
    let order = OrderReference::with_kind("o1", OrderKind::Buy);
    let a = adapter();
    a.find_and_take_order(&device(&ui), &order).await.unwrap();
    let before = ui.calls();

    let state = a.observe_order(&device(&ui), &order).await.unwrap();

    assert_eq!(state.state, OrderState::Taken);
    assert_eq!(state.raw_label, "waiting-payment");
    assert_eq!(
        ui.calls(),
        before,
        "reading the form must not navigate away"
    );
}

#[tokio::test]
async fn a_reopened_trade_on_the_connected_wallets_pay_form_is_waiting_payment() {
    let ui = taken_with_a_connected_wallet();
    let order = OrderReference::with_kind("o1", OrderKind::Buy);
    let a = adapter();
    a.find_and_take_order(&device(&ui), &order).await.unwrap();
    ui.present(&[Ids::NAV_TRADES, "trades.item.o1", Ids::APPBAR_BACK]);
    ui.on_tap(Ids::APPBAR_BACK, &[Ids::ORDER_ADD_FAB]);
    ui.on_tap_hide(Ids::APPBAR_BACK, &[Ids::PAY_NWC, PAY_ORDER_ID]);
    ui.on_tap("trades.item.o1", &[Ids::PAY_NWC, PAY_ORDER_ID]);

    let state = a.observe_order_detail(&device(&ui), &order).await.unwrap();

    assert_eq!(state.state, OrderState::Taken);
    assert_eq!(state.raw_label, "waiting-payment");
}

/// The wallet's pay form must still expose the hold invoice: without it the
/// run cannot authorize the payment. Its absence is named, not mistaken for
/// a screen that has to be reopened.
#[tokio::test]
async fn a_wallet_pay_form_without_its_invoice_readout_is_a_contract_failure() {
    let ui = taken_with_a_connected_wallet();
    let order = OrderReference::with_kind("o1", OrderKind::Buy);
    let a = adapter();
    a.find_and_take_order(&device(&ui), &order).await.unwrap();

    let err = a
        .pay_hold_invoice(&device(&ui), &order, PaymentPath::ExternalWallet)
        .await
        .unwrap_err();

    assert!(err.to_string().contains("pay.invoice.text"), "{err}");
    assert!(
        !ui.calls().iter().any(|c| c.starts_with("tap pay.nwc")),
        "{:?}",
        ui.calls()
    );
}

/// The wallet's pay form offers no cancel, and the trade reopens on it: a
/// seller with a wallet connected has no way out before paying. That is
/// the product's answer, named as such rather than as a screen the
/// harness failed to find.
#[tokio::test]
async fn a_wallet_pay_form_without_a_cancel_is_a_product_failure() {
    let ui = taken_with_a_connected_wallet();
    let order = OrderReference::with_kind("o1", OrderKind::Buy);
    let a = adapter();
    a.find_and_take_order(&device(&ui), &order).await.unwrap();
    ui.present(&[Ids::NAV_TRADES, "trades.item.o1", Ids::APPBAR_BACK]);
    ui.on_tap(Ids::APPBAR_BACK, &[Ids::ORDER_ADD_FAB]);
    ui.on_tap_hide(Ids::APPBAR_BACK, &[Ids::PAY_NWC, PAY_ORDER_ID]);
    ui.on_tap("trades.item.o1", &[Ids::PAY_NWC, PAY_ORDER_ID]);

    let err = a.cancel_payment(&device(&ui), &order).await.unwrap_err();

    assert_eq!(
        err.category,
        mortsom_common::FailureCategory::Product,
        "{err}"
    );
    assert!(err.to_string().contains("cancel"), "{err}");
}

/// Since app#954 the wallet's pay form carries the trade's cancel too:
/// the seller cancels there instead of being sent to a detail the trade
/// no longer opens on (2026-12-05, Linux: nwc_cancel_payment waited for
/// `order.status` with `pay.cancel` on screen).
#[tokio::test]
async fn a_seller_cancels_from_the_wallet_pay_form() {
    let ui = taken_with_a_connected_wallet();
    let order = OrderReference::with_kind("o1", OrderKind::Buy);
    let a = adapter();
    a.find_and_take_order(&device(&ui), &order).await.unwrap();
    ui.present(&[Ids::NAV_TRADES, "trades.item.o1", Ids::APPBAR_BACK]);
    ui.on_tap(Ids::APPBAR_BACK, &[Ids::ORDER_ADD_FAB]);
    ui.on_tap_hide(Ids::APPBAR_BACK, &[Ids::PAY_NWC, PAY_ORDER_ID]);
    ui.on_tap(
        "trades.item.o1",
        &[Ids::PAY_NWC, PAY_ORDER_ID, Ids::PAY_CANCEL],
    );
    ui.on_tap(Ids::PAY_CANCEL, &[Ids::TRADE_CANCEL_CONFIRM]);
    ui.on_tap(Ids::TRADE_CANCEL_CONFIRM, &[Ids::ORDER_ADD_FAB]);

    a.cancel_payment(&device(&ui), &order).await.unwrap();

    let calls = ui.calls();
    assert!(calls.iter().any(|c| c == "tap pay.cancel"), "{calls:?}");
    assert!(
        calls.iter().any(|c| c == "tap trade.cancel.confirm"),
        "{calls:?}"
    );
    assert!(!calls.iter().any(|c| c == "tap pay.nwc"), "{calls:?}");
}

#[tokio::test]
async fn a_wallet_payment_ends_on_the_trade_detail() {
    let ui = taken_with_a_connected_wallet();
    let order = OrderReference::with_kind("o1", OrderKind::Buy);
    let a = adapter();
    a.find_and_take_order(&device(&ui), &order).await.unwrap();
    ui.on_tap(Ids::PAY_NWC, &[Ids::ORDER_STATUS, Ids::ORDER_ID]);
    ui.on_tap_hide(Ids::PAY_NWC, &[Ids::PAY_NWC, PAY_ORDER_ID]);
    ui.label(Ids::ORDER_ID, "o1");

    let outcome = a
        .pay_with_connected_wallet(&device(&ui), &order)
        .await
        .unwrap();

    assert_eq!(outcome, mortsom_app_contract::WalletPayment::Paid);
}

#[tokio::test]
async fn a_wallet_that_fails_leaves_the_seller_on_the_manual_pay_screen() {
    let ui = taken_with_a_connected_wallet();
    let order = OrderReference::with_kind("o1", OrderKind::Buy);
    let a = adapter();
    a.find_and_take_order(&device(&ui), &order).await.unwrap();
    ui.on_tap(Ids::PAY_NWC, &[Ids::PAY_INVOICE_TEXT]);
    ui.on_tap_hide(Ids::PAY_NWC, &[Ids::PAY_NWC]);

    let outcome = a
        .pay_with_connected_wallet(&device(&ui), &order)
        .await
        .unwrap();

    // An app that says nothing about why: no reason to report.
    assert_eq!(
        outcome,
        mortsom_app_contract::WalletPayment::FellBackToManual { reason: None }
    );
}

/// Since app#955 the manual pay screen says why the wallet did not pay,
/// in `pay.nwc.error`; the fallback carries that reason.
#[tokio::test]
async fn a_wallet_fallback_carries_the_reason_the_app_gives() {
    let ui = taken_with_a_connected_wallet();
    let order = OrderReference::with_kind("o1", OrderKind::Buy);
    let a = adapter();
    a.find_and_take_order(&device(&ui), &order).await.unwrap();
    ui.on_tap(Ids::PAY_NWC, &[Ids::PAY_INVOICE_TEXT, Ids::PAY_NWC_ERROR]);
    ui.on_tap_hide(Ids::PAY_NWC, &[Ids::PAY_NWC]);
    ui.label(Ids::PAY_NWC_ERROR, "insufficient-balance");

    let outcome = a
        .pay_with_connected_wallet(&device(&ui), &order)
        .await
        .unwrap();

    assert_eq!(
        outcome,
        mortsom_app_contract::WalletPayment::FellBackToManual {
            reason: Some(mortsom_app_contract::WalletPayFailure::InsufficientBalance)
        }
    );
}

/// A reason word outside the contract is the app breaking it, not a
/// reason to guess at.
#[tokio::test]
async fn an_unknown_wallet_failure_word_is_a_contract_failure() {
    let ui = taken_with_a_connected_wallet();
    let order = OrderReference::with_kind("o1", OrderKind::Buy);
    let a = adapter();
    a.find_and_take_order(&device(&ui), &order).await.unwrap();
    ui.on_tap(Ids::PAY_NWC, &[Ids::PAY_INVOICE_TEXT, Ids::PAY_NWC_ERROR]);
    ui.on_tap_hide(Ids::PAY_NWC, &[Ids::PAY_NWC]);
    ui.label(Ids::PAY_NWC_ERROR, "Saldo insuficiente");

    let err = a
        .pay_with_connected_wallet(&device(&ui), &order)
        .await
        .unwrap_err();

    assert_eq!(
        err.category,
        mortsom_common::FailureCategory::AutomationContract,
        "{err}"
    );
    assert!(err.to_string().contains("pay.nwc.error"), "{err}");
}

#[tokio::test]
async fn a_wallet_payment_for_another_order_is_refused_before_pressing_pay() {
    let ui = taken_form(OrderKind::Buy, "o2");
    ui.on_tap(Ids::ORDER_TAKE_CONFIRM, &[Ids::PAY_NWC, PAY_ORDER_ID]);
    ui.present(&[Ids::PAY_NWC, PAY_ORDER_ID]);
    let order = OrderReference::with_kind("o1", OrderKind::Buy);

    assert!(
        adapter()
            .pay_with_connected_wallet(&device(&ui), &order)
            .await
            .is_err()
    );
    assert!(
        !ui.calls().iter().any(|c| c == "tap pay.nwc"),
        "{:?}",
        ui.calls()
    );
}

/// A trade that cannot be reached is a navigation failure, even while the
/// wallet's pay form is still on screen: only the form the trade reopens
/// on can say the seller has no cancel.
#[tokio::test]
async fn a_trade_not_reached_is_not_blamed_on_the_wallet_pay_form() {
    let ui = taken_with_a_connected_wallet();
    let order = OrderReference::with_kind("o1", OrderKind::Buy);
    let a = adapter();
    a.find_and_take_order(&device(&ui), &order).await.unwrap();
    ui.present(&[Ids::NAV_TRADES, Ids::APPBAR_BACK]);
    ui.on_tap(Ids::APPBAR_BACK, &[Ids::ORDER_ADD_FAB]);

    let err = a.cancel_payment(&device(&ui), &order).await.unwrap_err();

    assert_eq!(
        err.category,
        mortsom_common::FailureCategory::AutomationContract,
        "{err}"
    );
    assert!(err.to_string().contains("trades.item.o1"), "{err}");
}

/// Reopened from home, as after a restart, the taken trade lands straight
/// on the connected wallet's pay form instead of its detail: that form is
/// the pay screen, and its invoice is read there.
#[tokio::test]
async fn a_trade_reopened_on_the_wallet_pay_form_hands_over_its_invoice() {
    let ui = FakeUi::default();
    ui.present(&[Ids::ORDER_ADD_FAB, Ids::NAV_TRADES, "trades.item.o1"]);
    ui.on_tap(
        "trades.item.o1",
        &[Ids::PAY_NWC, PAY_ORDER_ID, Ids::PAY_INVOICE_TEXT],
    );
    ui.label(PAY_ORDER_ID, "o1");
    ui.label(Ids::PAY_INVOICE_TEXT, "private-hold-invoice");

    let handoff = adapter()
        .pay_hold_invoice(
            &device(&ui),
            &OrderReference::with_kind("o1", OrderKind::Buy),
            PaymentPath::ExternalWallet,
        )
        .await
        .unwrap();

    assert_eq!(handoff.invoice.unwrap().expose(), "private-hold-invoice");
    assert!(
        !ui.calls().iter().any(|c| c.starts_with("tap trade.")),
        "{:?}",
        ui.calls()
    );
}
