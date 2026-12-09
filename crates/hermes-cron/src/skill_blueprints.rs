//! PARITY: `cron/skill_blueprints.py` @ a6d60ed (150 LOC).
//!
//! A blueprint is an ordinary skill whose frontmatter declares
//! `metadata.hermes.blueprint`. This module parses that block and bridges it to
//! the cron job-spec and suggestion APIs. Upstream behavior tests:
//! `tests/cron/test_skill_blueprints.py`, `tests/cron/test_suggestions.py`
//! (`TestBlueprintBridge`), `tests/skills/test_live_dashboard_skill.py`,
//! `tests/agent/test_skill_utils.py` (BOM frontmatter).
//!
//! Upstream reads two process globals and returns a dataclass/dicts. This port
//! takes those values as arguments instead, like `crate::job_args`:
//! - `blueprint_spec_for_installed` takes the resolved skills directory
//!   (upstream imports `tools.skills_hub.SKILLS_DIR`).
//! - `register_blueprint_suggestion` takes the real `add_suggestion` callback
//!   (upstream imports `cron.suggestions.add_suggestion`); it still returns the
//!   stored record or `None` when the callback skips.
//! - `parse_blueprint` returns `Result<Option<_>, BlueprintError>`: `Ok(None)`
//!   is "not a blueprint", `Err` is the upstream malformed-block exception.
//!
//! Divergences (RULES §2):
//! - Frontmatter YAML is parsed by `serde_yaml` (YAML 1.2) rather than
//!   `hermes_yaml.safe_load` (YAML 1.1). Bare `yes/no/on/off` therefore stay
//!   strings instead of booleans; non-scalar values stringify as JSON rather
//!   than Python `repr`. Neither appears in a well-formed blueprint block.
//! - Installed-skill search is a deterministic recursive walk (upstream
//!   `Path.glob("**/<name>/SKILL.md")` has filesystem order).

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

/// `BlueprintError` (upstream subclasses `ValueError`); message text is part
/// of the CLI's "Blueprint block present but invalid" diagnostic.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct BlueprintError(pub String);

/// Parsed `metadata.hermes.blueprint` automation spec for a skill.
#[derive(Debug, Clone, PartialEq)]
pub struct BlueprintSpec {
    pub skill_name: String,
    pub schedule: String,
    pub deliver: String,
    pub prompt: Option<String>,
    pub no_agent: bool,
    pub model: Option<String>,
    pub provider: Option<String>,
    pub enabled_toolsets: Option<Vec<String>>,
    /// The unmodified blueprint mapping, as upstream's `raw` field.
    pub raw: Map<String, Value>,
}

impl Default for BlueprintSpec {
    fn default() -> Self {
        Self {
            skill_name: String::new(),
            schedule: String::new(),
            deliver: "origin".to_owned(),
            prompt: None,
            no_agent: false,
            model: None,
            provider: None,
            enabled_toolsets: None,
            raw: Map::new(),
        }
    }
}

/// The kwargs upstream passes to `cron.suggestions.add_suggestion`.
#[derive(Debug, Clone, PartialEq)]
pub struct SuggestionDraft {
    pub title: String,
    pub description: String,
    pub source: String,
    pub job_spec: Map<String, Value>,
    pub dedup_key: String,
}

/// Python `str()` for the YAML scalars that reach blueprint fields.
fn py_string(value: &Value) -> String {
    match value {
        Value::Null => "None".to_owned(),
        Value::Bool(true) => "True".to_owned(),
        Value::Bool(false) => "False".to_owned(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// Python truthiness of a parsed YAML value.
fn py_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_none_or(|n| n != 0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

/// `str(value).strip()` when the field is truthy, else `None` (upstream's
/// `str(model).strip() if model else None`).
fn optional_trimmed(value: Option<&Value>) -> Option<String> {
    let value = value?;
    if !py_truthy(value) {
        return None;
    }
    let text = py_string(value).trim().to_owned();
    (!text.is_empty()).then_some(text)
}

/// `_split_frontmatter` (`cron/skill_blueprints.py:47-61`). Public for parity
/// with the upstream test that imports this private helper directly.
pub fn split_frontmatter(text: &str) -> Option<Map<String, Value>> {
    // `str.lstrip()` does not strip U+FEFF; upstream strips it explicitly.
    let stripped = text.trim_start_matches('\u{feff}').trim_start();
    if !stripped.starts_with("---") {
        return None;
    }
    let end = stripped.find("\n---").filter(|&i| i >= 3)?;
    let parsed: Value = serde_yaml::from_str(&stripped[3..end]).ok()?;
    parsed.as_object().cloned()
}

/// `parse_blueprint` (`cron/skill_blueprints.py:64-101`).
pub fn parse_blueprint(skill_md_text: &str) -> Result<Option<BlueprintSpec>, BlueprintError> {
    let Some(fm) = split_frontmatter(skill_md_text) else {
        return Ok(None);
    };
    let Some(meta) = fm.get("metadata").and_then(Value::as_object) else {
        return Ok(None);
    };
    let Some(hermes) = meta.get("hermes").and_then(Value::as_object) else {
        return Ok(None);
    };
    let Some(blueprint) = hermes.get("blueprint") else {
        return Ok(None);
    };
    let Some(blueprint) = blueprint.as_object() else {
        return Err(BlueprintError(
            "metadata.hermes.blueprint must be a mapping".to_owned(),
        ));
    };

    let schedule = blueprint
        .get("schedule")
        .map(py_string)
        .unwrap_or_default()
        .trim()
        .to_owned();
    if schedule.is_empty() {
        return Err(BlueprintError(
            "blueprint.schedule is required and must be non-empty".to_owned(),
        ));
    }

    let enabled_toolsets = match blueprint.get("enabled_toolsets") {
        None | Some(Value::Null) => None,
        Some(Value::Array(items)) => Some(items.iter().map(py_string).collect::<Vec<_>>()),
        Some(_) => {
            return Err(BlueprintError(
                "blueprint.enabled_toolsets must be a list when present".to_owned(),
            ))
        }
    };
    let prompt = blueprint
        .get("prompt")
        .filter(|v| !v.is_null())
        .map(py_string);
    let deliver = blueprint
        .get("deliver")
        .map(py_string)
        .unwrap_or_else(|| "origin".to_owned())
        .trim()
        .to_owned();
    let skill_name = fm
        .get("name")
        .map(py_string)
        .unwrap_or_default()
        .trim()
        .to_owned();

    Ok(Some(BlueprintSpec {
        skill_name,
        schedule,
        deliver: if deliver.is_empty() {
            "origin".to_owned()
        } else {
            deliver
        },
        prompt,
        no_agent: blueprint.get("no_agent").is_some_and(py_truthy),
        model: optional_trimmed(blueprint.get("model")),
        provider: optional_trimmed(blueprint.get("provider")),
        enabled_toolsets: enabled_toolsets.filter(|items| !items.is_empty()),
        raw: blueprint.clone(),
    }))
}

/// Recursively collect `<dir>/<skill_name>/SKILL.md` paths, like upstream's
/// `Path(skills_dir).glob("**/<name>/SKILL.md")`. Symlinked directories are
/// not followed, matching `Path.glob`'s `**` behavior.
fn installed_skill_paths(skills_dir: &Path, skill_name: &str) -> Vec<PathBuf> {
    let name = OsStr::new(skill_name);
    let mut found = Vec::new();
    let mut stack = vec![skills_dir.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if !kind.is_dir() {
                continue;
            }
            let path = entry.path();
            if entry.file_name().as_os_str() == name {
                let skill_md = path.join("SKILL.md");
                if skill_md.is_file() {
                    found.push(skill_md);
                }
            }
            stack.push(path);
        }
    }
    found.sort();
    found
}

/// `blueprint_spec_for_installed` (`cron/skill_blueprints.py:104-120`).
/// `skills_dir` is the resolved skills tree; a `BlueprintError` from a
/// malformed block propagates (upstream does not swallow it here).
pub fn blueprint_spec_for_installed(
    skill_name: &str,
    skills_dir: &Path,
) -> Result<Option<BlueprintSpec>, BlueprintError> {
    for path in installed_skill_paths(skills_dir, skill_name) {
        let Ok(text) = fs::read_to_string(&path) else {
            continue;
        };
        if let Some(mut spec) = parse_blueprint(&text)? {
            // Frontmatter `name` wins over the directory name.
            if spec.skill_name.is_empty() {
                spec.skill_name = skill_name.to_owned();
            }
            return Ok(Some(spec));
        }
    }
    Ok(None)
}

/// `blueprint_to_job_spec` (`cron/skill_blueprints.py:123-130`): the
/// `cron.jobs.create_job` kwargs for a spec.
pub fn blueprint_to_job_spec(spec: &BlueprintSpec, name: Option<&str>) -> Map<String, Value> {
    let mut job = Map::new();
    let optional = |value: &Option<String>| match value {
        Some(value) => Value::String(value.clone()),
        None => Value::Null,
    };
    job.insert("prompt".to_owned(), optional(&spec.prompt));
    job.insert("schedule".to_owned(), Value::String(spec.schedule.clone()));
    job.insert(
        "name".to_owned(),
        Value::String(match name.filter(|n| !n.is_empty()) {
            Some(name) => name.to_owned(),
            None => format!("blueprint:{}", spec.skill_name),
        }),
    );
    job.insert("deliver".to_owned(), Value::String(spec.deliver.clone()));
    job.insert(
        "skills".to_owned(),
        if spec.skill_name.is_empty() {
            Value::Null
        } else {
            Value::Array(vec![Value::String(spec.skill_name.clone())])
        },
    );
    job.insert("model".to_owned(), optional(&spec.model));
    job.insert("provider".to_owned(), optional(&spec.provider));
    job.insert(
        "enabled_toolsets".to_owned(),
        match &spec.enabled_toolsets {
            Some(toolsets) => Value::Array(toolsets.iter().cloned().map(Value::String).collect()),
            None => Value::Null,
        },
    );
    job.insert("no_agent".to_owned(), Value::Bool(spec.no_agent));
    job
}

/// `register_blueprint_suggestion` (`cron/skill_blueprints.py:133-150`).
/// Nothing is auto-scheduled: the caller's `add_suggestion` decides whether to
/// store the draft (it returns `None` when seen, dismissed, or backlog-full).
pub fn register_blueprint_suggestion(
    spec: &BlueprintSpec,
    add_suggestion: &dyn Fn(SuggestionDraft) -> Option<Map<String, Value>>,
) -> Option<Map<String, Value>> {
    if spec.skill_name.is_empty() {
        return None;
    }
    let deliver = if !spec.deliver.is_empty() && spec.deliver != "origin" {
        format!(", delivering to {}", spec.deliver)
    } else {
        String::new()
    };
    let draft = SuggestionDraft {
        title: format!("Schedule '{}'", spec.skill_name),
        description: format!(
            "The '{}' blueprint runs on schedule {}{}.",
            spec.skill_name, spec.schedule, deliver
        ),
        source: "blueprint".to_owned(),
        job_spec: blueprint_to_job_spec(spec, None),
        dedup_key: format!("blueprint:{}:{}", spec.skill_name, spec.schedule),
    };
    add_suggestion(draft)
}
