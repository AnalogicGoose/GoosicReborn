use goosic_shell_support::bridge::GUEST_PROFILE_ID;
use goosic_web_host::protocol::Event;
use std::io::Write;
use std::process::{Command, Stdio};

#[test]
#[cfg_attr(target_os = "linux", ignore = "requires a display, run under Xvfb")]
fn invalid_command_does_not_echo_input() {
    const SENTINEL: &str = "unique_private_command_sentinel_9f31";
    // Starting the host clears abandoned stores, which must never be the real ones.
    let data = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    let mut child = Command::new(env!("CARGO_BIN_EXE_goosic-web-host"))
        .env("GOOSIC_TEST_DATA_DIR", &data)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start web host");
    let mut stdin = child.stdin.take().expect("piped stdin");
    writeln!(stdin, "{{\"command\":\"{SENTINEL}\"}}").unwrap();
    let other = "123e4567-e89b-42d3-a456-426614174000";
    for command in [
        serde_json::json!({"command":"playback.play", "generation":1}),
        serde_json::json!({"command":"profile.open", "webkitProfileId":GUEST_PROFILE_ID.to_string()}),
        serde_json::json!({"command":"profile.open","webkitProfileId":other}),
        serde_json::json!({"command":"profile.close","webkitProfileId":other}),
        serde_json::json!({"command":"personal.read","requestId":3,"reader":{"kind":"browse","browseId":"test"},"cursor":null}),
        serde_json::json!({"command":"playback.pause", "generation":1}),
        serde_json::json!({"command":"profile.close", "webkitProfileId":GUEST_PROFILE_ID.to_string()}),
        serde_json::json!({"command":"login.begin","requestId":4}),
        serde_json::json!({"command":"quit"}),
    ] {
        writeln!(stdin, "{command}").unwrap();
    }
    drop(stdin);

    let output = child.wait_with_output().expect("wait for web host");
    assert!(
        output.status.success(),
        "web host failed: {:?}",
        output.status
    );
    let _ = std::fs::remove_dir_all(&data);
    let stdout = String::from_utf8(output.stdout).expect("stdout is UTF-8");
    let stderr = String::from_utf8(output.stderr).expect("stderr is UTF-8");
    let events: Vec<serde_json::Value> = stdout
        .lines()
        .map(|line| {
            let _: Event = serde_json::from_str(line).expect("stdout line is a C1 event");
            serde_json::from_str(line).expect("stdout line is JSON")
        })
        .collect();
    assert!(
        events.iter().any(|event| event["event"] == "ready"),
        "missing ready event: {stdout}"
    );
    assert!(
        events
            .iter()
            .any(|event| event["event"] == "error" && event["code"] == "noProfile"),
        "missing noProfile: {stdout}"
    );
    assert!(
        events.iter().any(|event| event["event"] == "error"
            && event["code"] == "noProfile"
            && event["requestId"] == 3),
        "a read outlived its profile: {stdout}"
    );
    assert!(
        events
            .iter()
            .any(|event| event["event"] == "rejected" && event["reason"] == "staleGeneration"),
        "missing staleGeneration: {stdout}"
    );
    let codes: Vec<_> = events
        .iter()
        .filter_map(|event| event["code"].as_str())
        .collect();
    assert_eq!(
        codes,
        [
            "invalidCommand",
            "noProfile",
            "invalidCommand",
            "noProfile",
            "noProfile",
            "noProfile"
        ]
    );
    assert!(events
        .iter()
        .any(|event| event["requestId"] == 4 && event["code"] == "noProfile"));
    assert!(!stdout.contains(SENTINEL), "stdout echoed input");
    assert!(!stderr.contains(SENTINEL), "stderr echoed input");
}
