use goosic_web_host::protocol::Event;
use serde_json::{json, Value};

#[test]
fn events_round_trip_with_exact_wire_fields() {
    let events = [
        json!({"event":"ready", "engine":"WebView2"}),
        json!({"event":"sample", "generation":1, "sequence":1, "state":"playing", "position":0.0, "duration":1.0, "advertisement":true, "buffering":false, "volume":0.5, "muted":false}),
        json!({"event":"playOutcome", "generation":1, "outcome":"started"}),
        json!({"event":"movedOn", "generation":1, "outcome":"ended"}),
        json!({"event":"advertised", "generation":1, "signedIn":false, "premium":null}),
        json!({"event":"media", "generation":1, "press":{"command":"next"}}),
        json!({"event":"media", "generation":1, "press":{"command":"seekBy", "offset":-10.0}}),
        json!({"event":"rejected", "reason":"invalidSample"}),
        json!({"event":"login.state", "requestId":1, "state":"cancelled"}),
        json!({"event":"personal.page", "requestId":1, "page":{"id":"p", "title":"Mine", "subtitle":""}, "entries":["a", null], "cursor":3}),
        json!({"event":"personal.changed", "requestId":1, "playlistId":"PL1"}),
        json!({"event":"personal.picture", "requestId":1, "avatarUrl":"https://yt3.ggpht.com/a=s88"}),
        json!({"event":"personal.picture", "requestId":1, "avatarUrl":null}),
        json!({"event":"profile.erased", "webkitProfileId":"123e4567-e89b-12d3-a456-426614174000"}),
        json!({"event":"error", "code":"signedOut", "requestId":1}),
        json!({"event":"navigationRefused", "surface":"playback"}),
        json!({"event":"error", "code":"unavailable", "requestId":null}),
    ];
    for expected in events {
        let event: Event = serde_json::from_value(expected.clone()).expect("parse event");
        let actual: Value = serde_json::to_value(event).expect("serialize event");
        assert_eq!(actual, expected);
    }
}

#[test]
fn event_rejects_unknown_fields() {
    let result = serde_json::from_value::<Event>(
        json!({"event":"ready", "engine":"WebView2", "unexpected":true}),
    );
    assert!(result.is_err());
}
