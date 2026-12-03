//! The node behind the wallet service: a trait, so the service is tested
//! against a fake, and its implementation over a node Mortsom holds.

use std::sync::Arc;

use async_trait::async_trait;
use mortsom_common::Secret;
use mortsom_environment::lnd::LndWallet;

/// What the node reports about itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeInfo {
    /// Node alias.
    pub alias: String,
    /// Network (`regtest`).
    pub network: String,
}

/// A settled payment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paid {
    /// Preimage, hex.
    pub preimage: String,
    /// Routing fees, in msats.
    pub fees_msats: u64,
}

/// The node operations the service performs.
#[async_trait]
pub trait WalletBackend: Send + Sync {
    /// Alias and network.
    async fn info(&self) -> Result<NodeInfo, String>;
    /// Spendable balance, in msats.
    async fn balance_msats(&self) -> Result<u64, String>;
    /// Issues an invoice for `sats` with `memo`, lasting `expiry_secs`
    /// when given.
    async fn make_invoice(
        &self,
        sats: u64,
        memo: &str,
        expiry_secs: Option<u64>,
    ) -> Result<Secret, String>;
    /// Pays `invoice`, resolving once it settles or fails. A hold invoice
    /// resolves only when its payee settles or cancels it.
    async fn pay(&self, invoice: &Secret) -> Result<Paid, String>;
}

/// The service backed by a node Mortsom holds.
pub struct LndBackend {
    node: Arc<LndWallet>,
}

impl LndBackend {
    /// Wraps `node`.
    pub fn new(node: Arc<LndWallet>) -> Self {
        Self { node }
    }
}

#[async_trait]
impl WalletBackend for LndBackend {
    async fn info(&self) -> Result<NodeInfo, String> {
        let (alias, network) = self.node.info().await.map_err(|e| e.to_string())?;
        Ok(NodeInfo { alias, network })
    }

    async fn balance_msats(&self) -> Result<u64, String> {
        let (outbound, _) = self
            .node
            .channel_balance()
            .await
            .map_err(|e| e.to_string())?;
        outbound
            .checked_mul(1000)
            .ok_or_else(|| "balance overflows millisatoshis".to_owned())
    }

    async fn make_invoice(
        &self,
        sats: u64,
        memo: &str,
        expiry_secs: Option<u64>,
    ) -> Result<Secret, String> {
        match expiry_secs {
            Some(secs) => self.node.make_invoice_expiring(sats, memo, secs).await,
            None => self.node.make_invoice(sats, memo).await,
        }
        .map_err(|e| e.to_string())
    }

    async fn pay(&self, invoice: &Secret) -> Result<Paid, String> {
        let paid = self
            .node
            .pay_invoice(invoice)
            .await
            .map_err(|e| e.to_string())?;
        Ok(Paid {
            preimage: paid.preimage,
            fees_msats: paid.fees_paid_sats.saturating_mul(1000),
        })
    }
}
