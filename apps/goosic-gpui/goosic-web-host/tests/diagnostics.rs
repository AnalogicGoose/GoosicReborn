use std::io::Write;
use std::process::{Command, Stdio};

#[test]
#[cfg_attr(target_os = "linux", ignore = "requires a display, run under Xvfb")]
fn invalid_command_does_not_echo_input() {
    const SENTINEL: &str = "unique_private_command_sentinel_9f31";
    let mut child = Command::new(env!("CARGO_BIN_EXE_goosic-web-host"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start web host");
    let mut stdin = child.stdin.take().expect("piped stdin");
    writeln!(stdin, "{{\"command\":\"{SENTINEL}\"}}").unwrap();
    writeln!(stdin, "{{\"command\":\"quit\"}}").unwrap();
    drop(stdin);

    let output = child.wait_with_output().expect("wait for web host");
    assert!(
        output.status.success(),
        "web host failed: {:?}",
        output.status
    );
    let stdout = String::from_utf8(output.stdout).expect("stdout is UTF-8");
    let stderr = String::from_utf8(output.stderr).expect("stderr is UTF-8");
    assert!(
        stdout.lines().any(|line| {
            serde_json::from_str::<serde_json::Value>(line)
                .ok()
                .is_some_and(|value| value["event"] == "ready")
        }),
        "missing ready event: {stdout}"
    );
    assert!(!stdout.contains(SENTINEL), "stdout echoed input");
    assert!(!stderr.contains(SENTINEL), "stderr echoed input");
}
