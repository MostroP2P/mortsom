use nostr_sdk::prelude::nip47::{GetBalanceResponse, Method, ResponseResult};

use super::*;

fn relay() -> RelayUrl {
    RelayUrl::parse("ws://127.0.0.1:7500").unwrap()
}

fn balance_response() -> Response {
    Response {
        result_type: Method::GetBalance,
        error: None,
        result: Some(ResponseResult::GetBalance(GetBalanceResponse {
            balance: 42_000,
        })),
    }
}

#[test]
fn round_trips_a_request_and_its_response_in_both_ciphers() {
    let connection = Connection::generate();
    let uri = connection.uri(relay());

    for cipher in [Nip47Ciphers::NIP44V2, Nip47Ciphers::NIP04] {
        let event = Request::get_balance().to_event(&uri, cipher).unwrap();
        let (request, used) = connection.open(&event).unwrap();
        assert_eq!(request.method, Method::GetBalance);
        assert_eq!(used, cipher);

        let sealed = connection.seal(&balance_response(), &event, used).unwrap();
        let read = Response::from_event(&uri, &sealed, used).unwrap();
        assert_eq!(read.to_get_balance().unwrap().balance, 42_000);
        assert!(sealed.tags.event_ids().any(|id| id == event.id));
    }
}

#[test]
fn refuses_a_request_signed_by_another_app() {
    let connection = Connection::generate();
    let stranger = Connection::generate();
    let mut uri = stranger.uri(relay());
    uri.public_key = connection.service().public_key();

    let event = Request::get_info()
        .to_event(&uri, Nip47Ciphers::NIP44V2)
        .unwrap();

    assert_eq!(connection.open(&event).unwrap_err(), OpenError::Stranger);
}

#[test]
fn refuses_events_that_are_not_requests() {
    let connection = Connection::generate();
    let info = connection.info_event().unwrap();

    assert_eq!(connection.open(&info).unwrap_err(), OpenError::NotARequest);
}

#[test]
fn the_info_event_offers_both_ciphers_and_the_served_methods() {
    let connection = Connection::generate();

    let info = connection.info_event().unwrap();

    assert_eq!(info.kind, Kind::WalletConnectInfo);
    assert_eq!(
        info.content,
        "pay_invoice make_invoice get_balance get_info"
    );
    let tag = info
        .tags
        .iter()
        .find(|t| t.as_slice()[0] == ENCRYPTION)
        .unwrap();
    assert_eq!(tag.content(), Some("nip44_v2 nip04"));
}

#[test]
fn the_uri_names_the_service_and_the_relay() {
    let connection = Connection::generate();

    let uri = connection.uri(relay());

    assert_eq!(uri.public_key, connection.service().public_key());
    assert_eq!(uri.relays, vec![relay()]);
    assert_eq!(
        Keys::new(uri.secret.clone()).public_key(),
        connection.client_public_key()
    );
}

#[test]
fn refuses_a_request_whose_signature_does_not_match_its_content() {
    let connection = Connection::generate();
    let uri = connection.uri(relay());
    let event = Request::get_balance()
        .to_event(&uri, Nip47Ciphers::NIP44V2)
        .unwrap();
    let mut json: serde_json::Value = serde_json::from_str(&event.as_json()).unwrap();
    json["created_at"] = serde_json::json!(json["created_at"].as_u64().unwrap() + 1);
    let forged = Event::from_json(json.to_string()).unwrap();

    assert_eq!(connection.open(&forged).unwrap_err(), OpenError::Forged);
}
