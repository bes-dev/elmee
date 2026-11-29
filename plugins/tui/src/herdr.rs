//! Reports terminal-agent state to Herdr Core through its OSC 7501 protocol.

use std::io::{self, Write};

use crate::app::App;

pub(super) struct Herdr {
    enabled: bool,
    last: Option<&'static str>,
}

impl Herdr {
    pub(super) fn new() -> Self {
        Self { enabled: herdr_terminal(|key| std::env::var_os(key)), last: None }
    }

    /// State travels in the terminal stream; Herdr Core reads it from this PTY.
    pub(super) fn sync(&mut self, app: &App, out: &mut impl Write) {
        let current = state(app);
        if self.last == Some(current) {
            return;
        }
        if self.enabled && report(out, current).is_ok() {
            self.last = Some(current);
        }
    }
}

fn herdr_terminal(read: impl Fn(&str) -> Option<std::ffi::OsString>) -> bool {
    read("HC_TERMINAL_ID").is_some_and(|id| !id.is_empty())
}

fn report(out: &mut impl Write, state: &str) -> io::Result<()> {
    write!(out, "\x1b]7501;state={state}:app=elmee\x1b\\")?;
    out.flush()
}

fn state(app: &App) -> &'static str {
    if app.dialog.is_some() || !app.pending_dialogs.is_empty() {
        "blocked"
    } else if app.busy {
        "working"
    } else {
        "idle"
    }
}

impl Drop for Herdr {
    fn drop(&mut self) {
        if self.enabled && self.last.is_some() {
            let mut out = io::stdout().lock();
            let _ = report(&mut out, "clear");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn herdr_core_terminals_are_detected_from_their_terminal_id() {
        let read = |key: &str| (key == "HC_TERMINAL_ID").then(|| "t7".into());
        assert!(herdr_terminal(read));
    }

    #[test]
    fn other_terminals_are_not_told_they_are_herdr_agents() {
        assert!(!herdr_terminal(|_| None));
    }

    #[test]
    fn status_reports_use_herdr_cores_osc_7501_protocol() {
        let mut bytes = Vec::new();
        report(&mut bytes, "working").unwrap();
        assert_eq!(bytes, b"\x1b]7501;state=working:app=elmee\x1b\\");
    }

    #[test]
    fn failed_status_reports_are_retried_instead_of_being_marked_sent() {
        struct FailsOnce(bool);

        impl Write for FailsOnce {
            fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
                if !self.0 {
                    self.0 = true;
                    return Err(io::ErrorKind::BrokenPipe.into());
                }
                Ok(bytes.len())
            }

            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }

        let mut app = App::new(
            "local/model".into(),
            "session.jsonl".into(),
            Vec::new(),
            PathBuf::from("/tmp/project"),
            true,
        );
        let mut herdr = Herdr { enabled: true, last: None };
        let mut out = FailsOnce(false);
        herdr.sync(&app, &mut out);
        assert_eq!(herdr.last, None);
        herdr.sync(&app, &mut out);
        assert_eq!(herdr.last, Some("idle"));
        app.busy = true;
        herdr.sync(&app, &mut out);
        assert_eq!(herdr.last, Some("working"));
        herdr.enabled = false;
    }

    #[test]
    fn herdr_state_tracks_work_and_waits_for_the_person() {
        let mut app = App::new(
            "local/model".into(),
            "session.jsonl".into(),
            Vec::new(),
            PathBuf::from("/tmp/project"),
            true,
        );
        assert_eq!(state(&app), "idle");
        app.busy = true;
        assert_eq!(state(&app), "working");
        app.pending_dialogs.push_back((
            None,
            elmee_core::InteractionRequest::Questions { id: "question".into(), questions: Vec::new() },
        ));
        assert_eq!(state(&app), "blocked");
    }
}
