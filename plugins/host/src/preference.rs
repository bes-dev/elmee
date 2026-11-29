//! What the user last chose, shared by the host and its frontends.
//!
//! Every other source of a model is something written down on purpose: `-m`
//! for this run, `ELMEE_MODEL` for this shell, `defaultModel` for this project
//! or this machine. Those keep winning. This is the one below them — a note of
//! what was actually used last time, so that having picked a model once is
//! enough, and starting elmee never fails for a reason the last session
//! already answered.
//!
//! Kept machine-global for the same reason prompt history is: it follows the
//! person, and a project with an opinion has already stated it in a file that
//! outranks this. Written only by a session a human is driving — a subagent
//! runs whatever model it was handed, which is not a choice anyone made.

use std::{
    fs,
    path::{Path, PathBuf},
};

fn note() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("HOME")?).join(".elmee/last-model.json"))
}

/// The spec last used, if there is one and it still parses.
pub fn last_model() -> Option<String> {
    stored(&note()?)
}

/// Record a spec as the one to fall back on next time.
///
/// Best effort in both directions: a run is never failed over a preference,
/// and an unchanged choice is not rewritten, so the child processes that
/// inherit their parent's model never touch the file at all.
pub fn remember_model(spec: &str) {
    if let Some(note) = note() {
        record(&note, spec);
    }
}

fn reasoning_note() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("HOME")?).join(".elmee/reasoning-efforts.json"))
}

/// The machine-wide reasoning choice for this model, if one was saved.
pub fn reasoning_effort(spec: &str) -> Option<elmee_core::provider::ReasoningEffort> {
    reasoning_effort_at(&reasoning_note()?, spec)
}

fn reasoning_effort_at(note: &Path, spec: &str) -> Option<elmee_core::provider::ReasoningEffort> {
    let data = fs::read(note).ok()?;
    let data = serde_json::from_slice::<serde_json::Value>(&data).ok()?;
    let value = data.get(spec)?.as_str()?;
    (value != "auto").then(|| elmee_core::provider::ReasoningEffort::parse(value)).flatten()
}

/// Remember a reasoning choice per model on this machine, independently of
/// whichever project or session made the choice.
pub fn remember_reasoning_effort(spec: &str, effort: Option<elmee_core::provider::ReasoningEffort>) {
    let Some(note) = reasoning_note() else { return };
    remember_reasoning_effort_at(&note, spec, effort);
}

fn remember_reasoning_effort_at(
    note: &Path,
    spec: &str,
    effort: Option<elmee_core::provider::ReasoningEffort>,
) {
    let mut values = fs::read(note)
        .ok()
        .and_then(|data| serde_json::from_slice::<serde_json::Map<String, serde_json::Value>>(&data).ok())
        .unwrap_or_default();
    let value = effort.map_or("auto", |effort| effort.as_str());
    if values.get(spec).and_then(serde_json::Value::as_str) == Some(value) {
        return;
    }
    values.insert(spec.to_owned(), serde_json::Value::String(value.to_owned()));
    let _ = elmee_plugin_atomic::write_json(note, &values);
}

fn stored(note: &Path) -> Option<String> {
    let data = fs::read(note).ok()?;
    let model =
        serde_json::from_slice::<serde_json::Value>(&data).ok()?.get("model")?.as_str()?.trim().to_owned();
    (!model.is_empty()).then_some(model)
}

fn record(note: &Path, spec: &str) {
    if spec.trim().is_empty() || stored(note).as_deref() == Some(spec) {
        return;
    }
    let _ = elmee_plugin_atomic::write_json(note, &serde_json::json!({ "model": spec }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_choice_is_remembered_and_an_unchanged_one_is_not_rewritten() {
        let home = std::env::temp_dir().join(elmee_core::unique("elmee-preference-test"));
        let note = home.join(".elmee/last-model.json");

        assert_eq!(stored(&note), None, "nothing is remembered before anything is chosen");
        record(&note, "anthropic/claude-opus-5");
        assert_eq!(stored(&note).as_deref(), Some("anthropic/claude-opus-5"));

        let written = fs::metadata(&note).unwrap().modified().unwrap();
        record(&note, "anthropic/claude-opus-5");
        assert_eq!(fs::metadata(&note).unwrap().modified().unwrap(), written, "rewritten anyway");

        record(&note, "local/qwen3");
        assert_eq!(stored(&note).as_deref(), Some("local/qwen3"), "a new choice replaces it");
        record(&note, "   ");
        assert_eq!(stored(&note).as_deref(), Some("local/qwen3"), "an empty one is not a choice");

        fs::write(&note, b"not json at all").unwrap();
        assert_eq!(stored(&note), None, "a damaged note is no note, not a failure");
        let _ = fs::remove_dir_all(home);
    }

    #[test]
    fn reasoning_choices_are_saved_per_model_and_auto_clears_a_previous_choice() {
        let root = std::env::temp_dir().join(elmee_core::unique("elmee-reasoning-test"));
        let note = root.join("reasoning-efforts.json");
        use elmee_core::provider::ReasoningEffort;

        assert_eq!(reasoning_effort_at(&note, "local/alpha"), None);
        remember_reasoning_effort_at(&note, "local/alpha", Some(ReasoningEffort::High));
        remember_reasoning_effort_at(&note, "local/beta", Some(ReasoningEffort::Low));
        assert_eq!(reasoning_effort_at(&note, "local/alpha"), Some(ReasoningEffort::High));
        assert_eq!(reasoning_effort_at(&note, "local/beta"), Some(ReasoningEffort::Low));
        remember_reasoning_effort_at(&note, "local/alpha", None);
        assert_eq!(reasoning_effort_at(&note, "local/alpha"), None);
        assert_eq!(reasoning_effort_at(&note, "local/beta"), Some(ReasoningEffort::Low));
        let _ = fs::remove_dir_all(root);
    }
}
