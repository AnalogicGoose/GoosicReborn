use goosic_web_host::protocol::Command;
use serde_json::{json, Value};

#[test]
fn commands_round_trip_with_exact_wire_fields() {
    let commands = [
        json!({"command":"profile.open", "webkitProfileId":"123e4567-e89b-12d3-a456-426614174000"}),
        json!({"command":"profile.close", "webkitProfileId":"123e4567-e89b-12d3-a456-426614174000"}),
        json!({"command":"playback.load", "generation":1, "videoId":"abcdefghijk", "startPosition":0.0, "volume":0.5}),
        json!({"command":"playback.load", "generation":1, "videoId":"abcdefghijk", "startPosition":0.0, "volume":0.5, "title":"A song"}),
        json!({"command":"playback.play", "generation":1}),
        json!({"command":"playback.pause", "generation":1}),
        json!({"command":"playback.seek", "generation":1, "position":1.0}),
        json!({"command":"playback.volume", "generation":1, "volume":0.5}),
        json!({"command":"playback.present", "generation":1, "shown":null}),
        json!({"command":"playback.present", "generation":1, "shown":{"title":"A song", "artist":"", "album":"", "artwork":"https://example.test/a", "state":"paused", "position":1.0, "duration":2.0, "next":true, "previous":false, "seek":true}}),
        json!({"command":"login.begin", "requestId":1}),
        json!({"command":"login.cancel", "requestId":1}),
        json!({"command":"personal.read", "requestId":1, "reader":{"kind":"browse", "browseId":"VLabc"}, "cursor":null}),
        json!({"command":"personal.read", "requestId":1, "reader":{"kind":"browse", "browseId":"FEmusic_home", "shape":"shelves"}, "cursor":2}),
        json!({"command":"personal.change", "requestId":1, "change":{"operation":"rateTrack", "videoId":"abcdefghijk", "status":"LIKE"}}),
        json!({"command":"personal.change", "requestId":1, "change":{"operation":"createPlaylist", "title":"Mine", "privacy":"PRIVATE", "videoIds":["abcdefghijk"]}}),
        json!({"command":"personal.change", "requestId":1, "change":{"operation":"listUserPlaylists"}}),
        json!({"command":"personal.picture", "requestId":1}),
        json!({"command":"profile.erase", "webkitProfileId":"123e4567-e89b-12d3-a456-426614174000"}),
        json!({"command":"quit"}),
    ];
    for expected in commands {
        let command: Command = serde_json::from_value(expected.clone()).expect("parse command");
        let actual: Value = serde_json::to_value(command).expect("serialize command");
        assert_eq!(actual, expected);
    }
}

#[test]
fn command_rejects_unknown_fields() {
    let result = serde_json::from_value::<Command>(json!({"command":"quit", "unexpected":true}));
    assert!(result.is_err());
}

#[test]
fn invalid_inputs_do_not_reach_dispatch() {
    for bad in [
        json!({"command":"profile.open","webkitProfileId":"../profile"}),
        json!({"command":"playback.seek","generation":1,"position":-1}),
        json!({"command":"playback.volume","generation":1,"volume":1.1}),
        json!({"command":"playback.present","generation":1,"shown":{"title":"A song","artist":"","album":"","artwork":"file:///etc/hosts","state":"paused","position":1.0,"duration":2.0,"next":true,"previous":false,"seek":true}}),
        json!({"command":"login.begin","requestId":0}),
        json!({"command":"personal.change","requestId":1,"change":{"operation":"sendRequest","url":"x"}}),
        json!({"command":"personal.change","requestId":1,"change":{"operation":"renamePlaylist","playlistId":"PL1","title":" "}}),
        json!({"command":"profile.erase","webkitProfileId":".."}),
        json!({"command":"personal.read","requestId":1,"reader":{"kind":"radio","videoId":"https://invalid/"},"cursor":null}),
        json!({"command":"personal.read","requestId":1,"reader":{"kind":"browse","browseId":"abc"},"cursor":"raw"}),
    ] {
        assert!(serde_json::from_value::<Command>(bad).is_err());
    }
}
