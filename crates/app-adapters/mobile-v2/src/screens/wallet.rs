//! NWC configuration: settings → wallet, URI typed, connect.

use mortsom_app_contract::{AdapterError, DeviceContext, WalletConnection};
use mortsom_common::Secret;

use super::connected_wallet::WALLET_PATIENCE;
use super::{SCREEN_POLL, first_present, label, label_if_present, present, tap, type_into};
use crate::selectors::Ids;

/// Label of `wallet.connection` when connected.
pub const CONNECTED: &str = "connected";
/// Label of `wallet.connection` on the connect form.
pub const DISCONNECTED: &str = "disconnected";

/// Opens the wallet entry in settings and reads its connection state,
/// touching nothing: a connected wallet's screen offers only disconnect.
pub async fn displayed(device: &DeviceContext<'_>) -> Result<WalletConnection, AdapterError> {
    tap(device, Ids::SETTINGS_WALLET).await?;
    // Without a wallet the entry opens the connect form, which may draw no
    // connection readout at all.
    let shown = first_present(device, &[Ids::WALLET_CONNECTION, Ids::WALLET_NWC_URI]).await?;
    let connected = match shown {
        Some(id) if id == Ids::WALLET_CONNECTION => {
            label(device, Ids::WALLET_CONNECTION).await? == CONNECTED
        }
        Some(_) => false,
        None => {
            return Err(AdapterError::contract(
                "the wallet settings show neither a connection state nor the connect form",
            ));
        }
    };
    Ok(WalletConnection {
        label: String::new(),
        connected,
    })
}

/// Connects the wallet and reads the connection state back.
///
/// The wallet entry in settings opens the connect form while no wallet is
/// configured, which a fresh run always is. A configured wallet offers only
/// `wallet.settings.disconnect`; the app has no control to connect another
/// one over it.
pub async fn connect(
    device: &DeviceContext<'_>,
    label_name: &str,
    uri: &Secret,
) -> Result<WalletConnection, AdapterError> {
    tap(device, Ids::SETTINGS_WALLET).await?;
    type_into(device, Ids::WALLET_NWC_URI, uri.expose()).await?;
    tap(device, Ids::WALLET_NWC_CONNECT).await?;
    let connected = await_connection(device, device.ui_timeout + WALLET_PATIENCE).await?;
    Ok(WalletConnection {
        label: label_name.to_owned(),
        connected,
    })
}

/// Waits, within `patience`, for the connect form to report the wallet
/// connected or for the app to leave it, which it does on success; the
/// wallet entry is then reopened and its state read. A form still up when
/// the patience runs out is a wallet the app could not connect.
///
/// The form labels `wallet.connection` `disconnected` the whole time the
/// app waits on the wallet's info event, so one read right after the tap
/// cannot tell a wallet that is connecting from one that failed.
pub async fn await_connection(
    device: &DeviceContext<'_>,
    patience: std::time::Duration,
) -> Result<bool, AdapterError> {
    let deadline = tokio::time::Instant::now() + patience;
    loop {
        if !present(device, Ids::WALLET_NWC_URI).await? {
            return Ok(displayed(device).await?.connected);
        }
        // The form takes its readout along when it leaves on success, so
        // the read may find it gone; the next look sees the form left.
        if label_if_present(device, Ids::WALLET_CONNECTION)
            .await?
            .is_some_and(|l| l == CONNECTED)
        {
            return Ok(true);
        }
        if tokio::time::Instant::now() >= deadline {
            // The form may have left between the looks above: one that is
            // gone at the deadline is a wallet that connected.
            if !present(device, Ids::WALLET_NWC_URI).await? {
                return Ok(displayed(device).await?.connected);
            }
            return Ok(false);
        }
        tokio::time::sleep(SCREEN_POLL).await;
    }
}
