//! WebView2 does not await JavaScript promises. Collect the listener request's
//! result after the shared retries, as in OfficialPlaybackHost.ReportPlayOutcomeAsync.
use goosic_shell_support::bridge;
use goosic_web_host::protocol::Outcome;
use std::time::{Duration, Instant};
use uuid::Uuid;

const WAIT: Duration = Duration::from_millis(2500);

pub struct Pending {
    id: Uuid,
    pub deadline: Instant,
    reading: bool,
}

impl Pending {
    pub fn new(now: Instant) -> Self {
        Self {
            id: Uuid::new_v4(),
            deadline: now + WAIT,
            reading: false,
        }
    }

    /// A late promise can only update its own result object.
    pub fn script(&self) -> String {
        let request = bridge::play_script(true);
        let id = self.id;
        format!(
            r#"(() => {{
            const result = {{id: '{id}', value: 'pending'}};
            window.goosicListenerResult = result;
            ({request}).then(value => {{
                result.value = value === 'played' ? 'started'
                    : value === 'failed:NotAllowedError' ? 'blocked' : 'failed';
            }}).catch(() => {{ result.value = 'failed'; }});
        }})()"#
        )
    }

    pub fn read(&mut self, now: Instant) -> Option<(Uuid, String)> {
        if self.reading || now < self.deadline {
            return None;
        }
        self.reading = true;
        self.deadline = now + WAIT;
        let id = self.id;
        Some((
            id,
            format!(
                r#"(() => {{
            const result = window.goosicListenerResult;
            if (result?.id !== '{id}') return 'failed';
            return result.value === 'started' ? 'started'
                : result.value === 'blocked' ? 'blocked' : 'failed';
        }})()"#
            ),
        ))
    }

    pub fn matches(&self, id: Uuid) -> bool {
        self.id == id && self.reading
    }
}

pub fn decode(value: &str) -> Outcome {
    match value {
        r#""started""# => Outcome::Started,
        r#""blocked""# => Outcome::Blocked,
        _ => Outcome::Failed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_once_and_ignore_callbacks_from_superseded_requests() {
        let now = Instant::now();
        let mut first = Pending::new(now);
        assert!(first.read(now).is_none());
        let (id, script) = first.read(now + WAIT).unwrap();
        assert!(first.script().contains(&id.to_string()));
        assert!(script.contains(&id.to_string()));
        assert!(first.matches(id));
        assert!(first.read(now + WAIT + WAIT).is_none());
        let mut next = Pending::new(now);
        next.read(now + WAIT).unwrap();
        assert!(!next.matches(id));
    }

    #[test]
    fn results_are_closed_codes() {
        assert!(matches!(decode(r#""started""#), Outcome::Started));
        assert!(matches!(decode(r#""blocked""#), Outcome::Blocked));
        for raw in ["", "null", "{}", "pending", "private"] {
            assert!(matches!(decode(raw), Outcome::Failed));
        }
    }
}

#[test]
#[ignore = "requires Node.js to evaluate the generated page scripts"]
fn execute_listener_scripts() {
    for (play, expected) in [
        ("Promise.resolve()", "started"),
        ("Promise.reject({name:'NotAllowedError'})", "blocked"),
        ("Promise.reject({name:'PrivateMessage'})", "failed"),
    ] {
        let now = Instant::now();
        let mut request = Pending::new(now);
        let start = request.script();
        let (_, read) = request.read(now + WAIT).unwrap();
        let js = format!(
            r#"
            const window = {{}};
            const media = {{play: () => {play}}};
            const document = {{
                querySelector: () => null,
                getElementsByTagName: name => name === 'video' ? [media] : []
            }};
            {start};
            setImmediate(() => require('node:assert/strict').equal({read},'{expected}'));
        "#
        );
        assert!(std::process::Command::new("node")
            .arg("-e")
            .arg(js)
            .status()
            .unwrap()
            .success());
    }
}
