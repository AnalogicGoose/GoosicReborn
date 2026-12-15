//! Performance checks for the service process as a shell meets it: how long it takes to start
//! answering, and what one request costs on the pipe. Ignored in an ordinary `cargo test`; CI
//! runs them optimised with `cargo test --release --workspace --test performance -- --ignored`.

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::time::{Duration, Instant};

struct Service {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    _home: tempfile::TempDir,
}

impl Service {
    /// Starts the service with a throwaway home, so no real settings or accounts are touched.
    fn start() -> Self {
        let home = tempfile::tempdir().unwrap();
        let mut child = Command::new(env!("CARGO_BIN_EXE_goosic-service"))
            .env("HOME", home.path())
            .env("XDG_CONFIG_HOME", home.path().join("config"))
            .env("XDG_DATA_HOME", home.path().join("data"))
            .env("APPDATA", home.path().join("appdata"))
            .env("LOCALAPPDATA", home.path().join("localappdata"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("service binary should start");
        let input = child.stdin.take().unwrap();
        let output = BufReader::new(child.stdout.take().unwrap());
        Self {
            child,
            input,
            output,
            _home: home,
        }
    }

    fn ask(&mut self, id: usize, command: &str) -> String {
        writeln!(
            self.input,
            r#"{{"protocolVersion":"0.5.0","requestId":"{id}","command":"{command}","payload":{{}}}}"#
        )
        .unwrap();
        self.input.flush().unwrap();
        let mut line = String::new();
        self.output.read_line(&mut line).unwrap();
        assert!(line.contains(&format!(r#""requestId":"{id}""#)), "{line}");
        line
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
#[ignore = "performance: run optimised, see the module documentation"]
fn performance_the_service_answers_soon_after_it_starts() {
    let elapsed = (0..3)
        .map(|_| {
            let started = Instant::now();
            let mut service = Service::start();
            service.ask(1, "hello");
            started.elapsed()
        })
        .min()
        .unwrap();
    eprintln!("perf service: start to first answer {elapsed:?} (budget 2s)");
    assert!(
        elapsed <= Duration::from_secs(2),
        "first answer took {elapsed:?}"
    );
}

#[test]
#[ignore = "performance: run optimised, see the module documentation"]
fn performance_a_round_trip_on_the_pipe_is_cheap() {
    let mut service = Service::start();
    service.ask(0, "hello");
    let rounds = 2_000;
    let started = Instant::now();
    for id in 1..=rounds {
        service.ask(
            id,
            if id % 2 == 0 {
                "state.get"
            } else {
                "settings.get"
            },
        );
    }
    let elapsed = started.elapsed();
    let each = elapsed / rounds as u32;
    eprintln!("perf service: {rounds} request round trips {elapsed:?}, {each:?} each (budget 2ms)");
    assert!(
        each <= Duration::from_millis(2),
        "a round trip took {each:?}"
    );
}
