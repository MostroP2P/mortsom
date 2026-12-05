//! What the app does with its connected wallet: paying the hold invoice
//! and generating the buyer invoice, each ending either with the app on
//! the trade or with it falling back to its manual controls.

use mortsom_app_contract::{
    AdapterError, DeviceContext, OrderReference, WalletPayFailure, WalletPayment,
};
use mortsom_common::Secret;

use super::orders::verify_order_id;
use super::{SCREEN_POLL, appears_within, label, label_if_present, present, tap};
use crate::selectors::Ids;

/// How long the app may wait on its wallet: it gives each NWC request 30
/// seconds before falling back, and the daemon a moment more to answer.
pub const WALLET_PATIENCE: std::time::Duration = std::time::Duration::from_secs(45);

/// Presses "pay with wallet" on `order`'s open pay screen and waits for
/// the app to move on to the trade or fall back to the manual pay screen.
pub async fn pay(
    device: &DeviceContext<'_>,
    order: &OrderReference,
) -> Result<WalletPayment, AdapterError> {
    verify_order_id(device, Ids::PAY_ORDER_ID, order).await?;
    tap(device, Ids::PAY_NWC).await?;
    let deadline = tokio::time::Instant::now() + device.ui_timeout + WALLET_PATIENCE;
    loop {
        if on_trade(device, order).await? {
            return Ok(WalletPayment::Paid);
        }
        // The manual pay screen draws the invoice without the wallet's
        // button; the wallet's own screen has both until it pays.
        if !present(device, Ids::PAY_NWC).await?
            && present(device, Ids::PAY_INVOICE_TEXT).await?
            && present(device, Ids::PAY_ORDER_ID).await?
        {
            verify_order_id(device, Ids::PAY_ORDER_ID, order).await?;
            let reason = fallback_reason(device).await?;
            return Ok(WalletPayment::FellBackToManual { reason });
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(AdapterError::contract(format!(
                "after paying order {} with the connected wallet the app neither reached the \
                 trade nor offered manual payment",
                order.id
            )));
        }
        tokio::time::sleep(SCREEN_POLL).await;
    }
}

/// Why the app says its wallet did not pay, read off the manual pay
/// screen it fell back to; `None` when it says nothing. The notice is
/// drawn with the QR, so a short settle is enough to tell absent from late.
async fn fallback_reason(
    device: &DeviceContext<'_>,
) -> Result<Option<WalletPayFailure>, AdapterError> {
    if !appears_within(device, Ids::PAY_NWC_ERROR, super::orders::ID_SETTLE).await? {
        return Ok(None);
    }
    let Some(word) = label_if_present(device, Ids::PAY_NWC_ERROR).await? else {
        return Ok(None);
    };
    parse_failure(word.trim()).map(Some).ok_or_else(|| {
        AdapterError::contract(format!(
            "`{}` reads {word:?}, which is not a reason the contract names",
            Ids::PAY_NWC_ERROR
        ))
    })
}

/// The contract's words for [`WalletPayFailure`].
fn parse_failure(word: &str) -> Option<WalletPayFailure> {
    Some(match word {
        "insufficient-balance" => WalletPayFailure::InsufficientBalance,
        "quota-exceeded" => WalletPayFailure::QuotaExceeded,
        "restricted" => WalletPayFailure::Restricted,
        "payment-failed" => WalletPayFailure::PaymentFailed,
        "timeout" => WalletPayFailure::Timeout,
        "other" => WalletPayFailure::Other,
        _ => return None,
    })
}

/// Waits, on the invoice screen just opened, for the app to generate the
/// buyer invoice through its wallet and submit it, which takes it to the
/// trade. Returns the generated invoice when the app showed it on the way.
/// A fall back to the manual form is a product failure here.
pub async fn generated_invoice(
    device: &DeviceContext<'_>,
    order: &OrderReference,
) -> Result<Option<Secret>, AdapterError> {
    let deadline = tokio::time::Instant::now() + device.ui_timeout + WALLET_PATIENCE;
    let mut seen: Option<Secret> = None;
    loop {
        // The readout lasts a moment: gone between the look and the read,
        // it is simply not shown, and the wait goes on.
        if present(device, Ids::INVOICE_NWC_TEXT).await?
            && let Ok(text) = label(device, Ids::INVOICE_NWC_TEXT).await
            && !text.trim().is_empty()
        {
            seen = Some(Secret::new(text.trim()));
        }
        if on_trade(device, order).await? {
            return Ok(seen);
        }
        if present(device, Ids::INVOICE_MANUAL).await? || present(device, Ids::INVOICE_TEXT).await?
        {
            return Err(AdapterError::product(
                "the app fell back to the manual invoice form: the connected wallet did not \
                 generate one",
            ));
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(AdapterError::contract(format!(
                "the app neither submitted a wallet invoice for order {} nor offered the manual \
                 form",
                order.id
            )));
        }
        tokio::time::sleep(SCREEN_POLL).await;
    }
}

/// Whether the trade detail of `order` is what the app shows.
async fn on_trade(
    device: &DeviceContext<'_>,
    order: &OrderReference,
) -> Result<bool, AdapterError> {
    if !present(device, Ids::ORDER_STATUS).await? || !present(device, Ids::ORDER_ID).await? {
        return Ok(false);
    }
    Ok(label(device, Ids::ORDER_ID).await?.trim() == order.id)
}
