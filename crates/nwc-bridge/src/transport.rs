//! NIP-47 events: the service's info event, opening a request and sealing
//! its response. Pure: keys in, events out, nothing sent.

use nostr_sdk::prelude::nip47::{Nip47Ciphers, NostrWalletConnectUri, Request, Response};
use nostr_sdk::prelude::{
    Event, EventBuilder, FinalizeEvent, Keys, Kind, PublicKey, RelayUrl, Tag,
};
use thiserror::Error;

use crate::handler::OFFERED;

/// Why a request event was not opened. Never carries content.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum OpenError {
    /// Not a wallet request.
    #[error("not a NIP-47 request")]
    NotARequest,
    /// From a key other than the connected app's.
    #[error("request from a key that is not connected")]
    Stranger,
    /// Its signature does not match its content.
    #[error("request signature does not verify")]
    Forged,
    /// Could not be decrypted or parsed.
    #[error("request could not be read")]
    Unreadable,
}

/// The two halves of one connection: the service's keys and the secret the
/// app holds, which is what it signs its requests with.
pub struct Connection {
    service: Keys,
    client: Keys,
}

impl Connection {
    /// Mints fresh keys for both sides.
    pub fn generate() -> Self {
        Self {
            service: Keys::generate(),
            client: Keys::generate(),
        }
    }

    /// The service's keys.
    pub fn service(&self) -> &Keys {
        &self.service
    }

    /// The URI the app connects with: the service key, `relay` and the
    /// app's secret.
    pub fn uri(&self, relay: RelayUrl) -> NostrWalletConnectUri {
        NostrWalletConnectUri::new(
            self.service.public_key(),
            vec![relay],
            self.client.secret_key().clone(),
            None,
        )
    }

    /// The app's public key, the only author whose requests are served.
    pub fn client_public_key(&self) -> PublicKey {
        self.client.public_key()
    }

    /// The replaceable info event: the methods offered and both ciphers,
    /// NIP-44 first.
    pub fn info_event(&self) -> Result<Event, String> {
        let methods: Vec<&str> = OFFERED.iter().map(|m| m.as_str()).collect();
        EventBuilder::new(Kind::WalletConnectInfo, methods.join(" "))
            .tag(encryption_tag("nip44_v2 nip04")?)
            .finalize(&self.service)
            .map_err(|e| e.to_string())
    }

    /// Opens `event` as a request from the connected app, with the cipher
    /// it was sealed with.
    pub fn open(&self, event: &Event) -> Result<(Request, Nip47Ciphers), OpenError> {
        if event.kind != Kind::WalletConnectRequest {
            return Err(OpenError::NotARequest);
        }
        if event.pubkey != self.client.public_key() {
            return Err(OpenError::Stranger);
        }
        event.verify().map_err(|_| OpenError::Forged)?;
        let cipher = cipher_of(event);
        let plain = cipher
            .decrypt(self.service.secret_key(), &event.pubkey, &event.content)
            .map_err(|_| OpenError::Unreadable)?;
        let request = Request::from_json(&plain).map_err(|_| OpenError::Unreadable)?;
        Ok((request, cipher))
    }

    /// Seals `response` to the app, answering `request` with `cipher`.
    pub fn seal(
        &self,
        response: &Response,
        request: &Event,
        cipher: Nip47Ciphers,
    ) -> Result<Event, String> {
        let content = cipher
            .encrypt(
                self.service.secret_key(),
                &request.pubkey,
                &response.as_json(),
            )
            .map_err(|e| e.to_string())?;
        let encryption = if cipher == Nip47Ciphers::NIP44V2 {
            Some(encryption_tag("nip44_v2")?)
        } else {
            None
        };
        EventBuilder::new(Kind::WalletConnectResponse, content)
            .tag(Tag::public_key(request.pubkey))
            .tag(Tag::event(request.id))
            .tag_maybe(encryption)
            .finalize(&self.service)
            .map_err(|e| e.to_string())
    }
}

/// NIP-47's tag naming the ciphers a party speaks.
const ENCRYPTION: &str = "encryption";

fn encryption_tag(ciphers: &str) -> Result<Tag, String> {
    Tag::parse([ENCRYPTION, ciphers]).map_err(|e| e.to_string())
}

/// A request names NIP-44 in its `encryption` tag; one without the tag is
/// NIP-04, as NIP-47 specifies for clients that predate the tag.
fn cipher_of(event: &Event) -> Nip47Ciphers {
    let named = event
        .tags
        .iter()
        .find(|tag| tag.as_slice().first().map(String::as_str) == Some(ENCRYPTION))
        .and_then(|tag| tag.content())
        .is_some_and(|value| value.split_whitespace().any(|c| c == "nip44_v2"));
    if named {
        Nip47Ciphers::NIP44V2
    } else {
        Nip47Ciphers::NIP04
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#[path = "transport_tests.rs"]
mod tests;
