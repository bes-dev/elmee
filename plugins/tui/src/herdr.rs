//! Reports terminal-agent state to Herdr when this process runs in one of its
//! panes. Herdr owns pane discovery; the agent only sends state transitions.

use std::{
    ffi::OsString,
    path::PathBuf,
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Sender},
    },
    thread,
    time::{SystemTime, UNIX_EPOCH},
};

use crate::app::App;

pub(super) struct Herdr {
    command: Option<PathBuf>,
    pane: Option<OsString>,
    reports: Option<Sender<Vec<OsString>>>,
    thread: Option<thread::JoinHandle<()>>,
    last: Option<Snapshot>,
}

#[derive(PartialEq, Eq)]
struct Snapshot {
    state: &'static str,
    model: String,
    session: String,
    cwd: PathBuf,
    reasoning_effort: String,
}

impl Herdr {
    pub(super) fn new() -> Self {
        let (command, pane) = match context(|key| std::env::var_os(key)) {
            Some((command, pane)) => (Some(command), Some(pane)),
            None => (None, None),
        };
        let (reports, thread) = match (&command, &pane) {
            (Some(_), Some(_)) => {
                let (sender, receiver) = mpsc::channel::<Vec<OsString>>();
                let thread = thread::spawn(move || {
                    while let Ok(arguments) = receiver.recv() {
                        if let Some((program, arguments)) = arguments.split_first() {
                            let _ = Command::new(program)
                                .args(arguments)
                                .stdin(Stdio::null())
                                .stdout(Stdio::null())
                                .stderr(Stdio::null())
                                .status();
                        }
                    }
                });
                (Some(sender), Some(thread))
            }
            _ => (None, None),
        };
        Self { command, pane, reports, thread, last: None }
    }

    /// Report only meaningful changes; spawning Herdr's CLI happens on one
    /// serial worker so a delayed old state cannot overtake a newer report.
    pub(super) fn sync(&mut self, app: &App) {
        let state = state(app);
        let snapshot = Snapshot {
            state,
            model: app.model.clone(),
            session: app.session.clone(),
            cwd: app.cwd.clone(),
            reasoning_effort: app.reasoning_effort.clone(),
        };
        if self.last.as_ref() == Some(&snapshot) {
            return;
        }
        self.last = Some(snapshot);
        let (Some(command), Some(pane), Some(reports)) = (&self.command, &self.pane, &self.reports) else {
            return;
        };
        let snapshot = self.last.as_ref().expect("just saved");
        let mut arguments = vec![
            "pane".into(),
            "report-agent".into(),
            pane.clone(),
            "--source".into(),
            "elmee".into(),
            "--agent".into(),
            "elmee".into(),
            "--state".into(),
            snapshot.state.into(),
            "--seq".into(),
            next_sequence().into(),
        ];
        if snapshot.state == "blocked" {
            arguments.extend(["--message".into(), "Waiting for your answer".into()]);
        }
        if snapshot.session != "ephemeral" {
            arguments.extend(["--agent-session-id".into(), snapshot.session.clone().into()]);
            if let Ok(executable) = std::env::current_exe() {
                arguments.push("--".into());
                arguments.push(executable.into_os_string());
                arguments.extend([
                    "--cwd".into(),
                    snapshot.cwd.clone().into_os_string(),
                    "--model".into(),
                    snapshot.model.clone().into(),
                    "--session".into(),
                    snapshot.session.clone().into(),
                    "--reasoning-effort".into(),
                    snapshot.reasoning_effort.clone().into(),
                ]);
            }
        }
        let mut invocation = vec![command.as_os_str().to_owned()];
        invocation.extend(arguments);
        let _ = reports.send(invocation);
    }
}

fn context(read: impl Fn(&str) -> Option<OsString>) -> Option<(PathBuf, OsString)> {
    if read("HERDR_ENV")?.as_os_str() != "1" {
        return None;
    }
    Some((PathBuf::from("herdr"), read("HERDR_PANE_ID")?))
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
        if self.last.is_some()
            && let (Some(command), Some(pane), Some(reports)) = (&self.command, &self.pane, &self.reports)
        {
            let invocation = vec![
                command.as_os_str().to_owned(),
                "pane".into(),
                "release-agent".into(),
                pane.clone(),
                "--source".into(),
                "elmee".into(),
                "--agent".into(),
                "elmee".into(),
                "--seq".into(),
                next_sequence().into(),
            ];
            let _ = reports.send(invocation);
        }
        drop(self.reports.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn next_sequence() -> String {
    static LAST: AtomicU64 = AtomicU64::new(0);
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos() as u64;
    loop {
        let previous = LAST.load(Ordering::Relaxed);
        let next = now.max(previous.saturating_add(1));
        if LAST.compare_exchange(previous, next, Ordering::Relaxed, Ordering::Relaxed).is_ok() {
            return next.to_string();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn herdr_context_uses_the_documented_pane_environment_and_cli_from_path() {
        let read = |key: &str| match key {
            "HERDR_ENV" => Some(OsString::from("1")),
            "HERDR_PANE_ID" => Some(OsString::from("w1:p2")),
            _ => None,
        };
        assert_eq!(context(read), Some((PathBuf::from("herdr"), OsString::from("w1:p2"))));
    }

    #[test]
    fn herdr_context_is_disabled_outside_a_managed_pane() {
        let read = |key: &str| match key {
            "HERDR_ENV" => Some(OsString::from("1")),
            _ => None,
        };
        assert_eq!(context(read), None);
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
