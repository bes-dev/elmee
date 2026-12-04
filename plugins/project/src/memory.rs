//! Durable notes: what the agent keeps about the person, and what it keeps
//! about this project.
//!
//! Two stores, because they answer different questions and go stale at
//! different rates. What someone prefers outlives any repository. What turned
//! out to be true about *this* code — which refactor was tried and failed,
//! where the API surprises you — is worth nothing in the next project and
//! everything in this one, and a repository does not record it: the code says
//! what it is, not what was learnt getting there.
//!
//! The project store is an index plus bodies, which is the shape skills
//! already use here. Only `MEMORY.md` rides every request, cut at a ceiling
//! small enough that it can; a line naming a file is opened when its subject
//! comes up. That way depth costs no machinery, and the hot part cannot grow
//! until it crowds out the conversation.
//!
//! There is no tool for it. The agent edits these files the way it edits any
//! other, which is why the ceiling is applied where they are read rather than
//! where they are written.
//!
//! It lives at `.elmee/memory/` inside the project, beside the run state and
//! the project's own commands, and `.gitignore` treats it as machine state by
//! default. A team that wants to share what a repository has taught can unignore
//! it; that is their call and not this module's.
//!
//! Every entry carries where it came from. A line the person said and a line
//! the agent inferred off a fetched web page are worth different things, and
//! once both are prose in one file nothing can tell them apart again — which is
//! how a page gets to write the agent's instructions. The tag is asserted by
//! the writer and so is not proof; what makes it worth recording is the
//! consequence attached to it where the notes are shown: something sourced
//! from outside is a claim, never a rule that gates the agent's work.

use std::{
    fs::{self, File, OpenOptions},
    path::{Path, PathBuf},
};

use crate::{Error, Result};

/// Which store a note belongs in.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Scope {
    /// About the person: preferences, constraints, how they want to work.
    User,
    /// About this repository: what it turned out to be, and what it taught.
    Project,
}

impl Scope {
    pub fn name(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Project => "project",
        }
    }

    /// Roughly a thousand tokens for the person and five hundred for the
    /// project, on every request, forever. The ceiling is the point: it pushes
    /// bulk into files that load on demand instead of letting the always-on
    /// part grow.
    pub fn limit(self) -> usize {
        match self {
            Self::User => 4096,
            Self::Project => 2048,
        }
    }

    pub fn path(self, cwd: &Path) -> Option<PathBuf> {
        match self {
            Self::User => std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".elmee/MEMORY.md")),
            Self::Project => Some(directory(cwd).join("MEMORY.md")),
        }
    }
}

/// What is asked of a compaction beyond its summary.
///
/// Here rather than beside the compaction prompt because what makes a note
/// worth keeping is this module's question, not compaction's: compaction only
/// happens to be the moment with the whole conversation still in hand.
pub const ASK: &str = "After the summary, if this taught something durable about the project \
    itself — a convention nobody wrote down, an approach tried and abandoned and why, a place a \
    dependency behaves unexpectedly — add a <notes> block of at most three lines each starting \
    with '-'. Write what helps on a different task months from now, not what happened here: 'the \
    tests need DATABASE_URL set', not 'we fixed the failing test'. Omit the block when the answer \
    is nothing, which is usual.";

/// Split a compaction reply into the handoff summary and the durable notes it
/// offered.
///
/// The two are asked for in one request because the expensive part — sending
/// the whole conversation — is already being paid for. They must not be stored
/// as one thing, though: a handoff summary is about this piece of work and is
/// thrown away with it, while a note is meant to outlive the session that
/// found it.
pub fn split(reply: &str) -> (&str, &str) {
    match reply.split_once("<notes>") {
        Some((summary, rest)) => {
            (summary.trim_end(), rest.split_once("</notes>").map_or(rest, |(notes, _)| notes))
        }
        None => (reply, ""),
    }
}

/// Keep what a compaction found worth keeping.
///
/// Bounded hard, because this runs unattended in the middle of a turn with
/// nobody to ask: three notes is more than a stretch of work usually teaches,
/// and a store at its ceiling is a signal to consolidate rather than licence to
/// grow. A note already recorded is not recorded twice — the same compaction
/// runs again on a session that keeps going, and without this the store fills
/// with restatements of one fact.
///
/// Written as `agent`, never as `user`. What the model concluded from a
/// conversation is the model's conclusion, whoever it was talking to.
pub fn keep(cwd: &Path, notes: &str) -> usize {
    let mut kept = 0;
    for note in notes.lines().filter_map(|line| line.trim().strip_prefix('-')) {
        // The bound is on what is kept, not on what is looked at: a line too
        // short to be a note used to spend one of the three places.
        let note = note.trim();
        if kept == 3 {
            break;
        }
        if note.len() < 8 || load(Scope::Project, cwd).contains(note) {
            continue;
        }
        kept += usize::from(append(cwd, note).is_ok());
    }
    kept
}

/// Where a project's notes and their bodies live.
pub fn directory(cwd: &Path) -> PathBuf {
    cwd.join(".elmee/memory")
}

pub fn load(scope: Scope, cwd: &Path) -> String {
    scope.path(cwd).and_then(|path| fs::read_to_string(path).ok()).unwrap_or_default()
}

/// Add one agent note to the project store, unless it would take the store
/// past its ceiling: this runs unattended in the middle of a turn, and a store
/// at its ceiling is a signal to consolidate rather than licence to grow.
pub fn append(cwd: &Path, note: &str) -> Result<()> {
    let path = directory(cwd).join("MEMORY.md");
    fs::create_dir_all(directory(cwd))?;
    let _lock = lock_beside(&path)?;
    let current = fs::read_to_string(&path).unwrap_or_default();
    let entry = format!("{} [agent {}]", note.trim_end(), today());
    let updated = match current.trim_end() {
        "" => entry,
        current => format!("{current}\n{entry}"),
    };
    if updated.len() > Scope::Project.limit() {
        return Err(Error::Tool("project memory is at its ceiling".into()));
    }
    elmee_plugin_atomic::write(&path, updated.as_bytes(), Default::default())?;
    Ok(())
}

/// An append is a read-modify-write and two agents can compact at once, so it
/// holds this sibling lock across the read and the replacement.
fn lock_beside(path: &Path) -> Result<File> {
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path.with_extension("md.lock"))?;
    lock.lock()?;
    Ok(lock)
}

fn today() -> String {
    let seconds = elmee_core::now();
    let days = (seconds / 86_400) as i64 + 719_468;
    let era = days.div_euclid(146_097);
    let day_of_era = days - era * 146_097;
    let year_of_era = (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 { shifted_month + 3 } else { shifted_month - 9 };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

/// Keeps what a compaction found worth keeping. Showing the notes is the
/// system prompt's business, and writing them is the agent's own.
pub struct MemoryPlugin {
    cwd: PathBuf,
}

impl MemoryPlugin {
    pub fn new(cwd: impl Into<PathBuf>) -> Self {
        Self { cwd: cwd.into() }
    }
}

impl elmee_core::Middleware for MemoryPlugin {
    fn on<'a>(
        &'a mut self,
        event: elmee_core::MiddlewareEvent<'a>,
    ) -> elmee_core::PluginFuture<'a, Result<Vec<elmee_core::MiddlewareEffect>>> {
        Box::pin(async move {
            let effects = match event {
                elmee_core::MiddlewareEvent::BeforeCompaction { .. } => {
                    vec![elmee_core::MiddlewareEffect::AddContext(ASK.to_owned())]
                }
                elmee_core::MiddlewareEvent::Compacting { summary } => {
                    let (text, notes) = split(summary);
                    let kept = keep(&self.cwd, notes);
                    vec![elmee_core::MiddlewareEffect::ReplaceText { text: text.to_owned(), notes: kept }]
                }
                _ => Vec::new(),
            };
            Ok(effects)
        })
    }
}

impl elmee_core::Plugin for MemoryPlugin {
    fn id(&self) -> &'static str {
        "memory"
    }

    fn declare(self, plugins: &mut elmee_core::Registrar) -> Result<()> {
        plugins.provide_middleware(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("elmee-memory-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        path
    }

    /// Compaction is where a session's knowledge dies, and what is taken out
    /// of it first has to be bounded: it runs mid-turn with nobody to ask.
    #[test]
    fn what_compaction_saves_is_bounded_deduplicated_and_refusable() {
        let cwd = scratch("compact");
        let reply = "a handoff summary\n<notes>\n- the tests need DATABASE_URL set\n- no\n\
                     - the build script regenerates src/gen\n- a fourth thing worth knowing\n\
                     - a fifth thing worth knowing\n</notes>";
        let (summary, notes) = split(reply);
        assert_eq!(summary, "a handoff summary");
        assert!(notes.contains("DATABASE_URL"));

        // At most three, and a line too short to be a note is not one.
        assert_eq!(keep(&cwd, notes), 3);
        let stored = load(Scope::Project, &cwd);
        assert!(stored.contains("DATABASE_URL") && !stored.contains("- no"), "{stored}");
        // Compaction runs again on a session that keeps going. The same notes
        // must not pile up — only the one that did not fit last time is new,
        // and after that there is nothing left to take.
        assert_eq!(keep(&cwd, notes), 1);
        assert_eq!(keep(&cwd, notes), 0);

        // A reply with no block at all is all summary.
        assert_eq!(split("just a summary"), ("just a summary", ""));
        let _ = fs::remove_dir_all(cwd);
    }
}
