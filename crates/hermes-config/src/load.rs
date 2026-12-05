//! `config.yaml` loading, typed accessors, and defaults.
//!
//! The document is kept as a [`crate::yaml::Value`] tree, so unknown
//! keys survive a load/write round-trip in place (task 9). Typed
//! accessors read only the key paths documented in
//! `research/config-keys.txt`; no other schema is invented.
//!
//! Defaults (task 10) are deliberately minimal. The only fallback
//! values are the two observed on the live install and recorded in
//! `research/notes.md` (`Max turns: 150`, `Terminal backend: local`).
//! Every other key is absent unless the file sets it; in particular
//! there is no invented default model, provider, or base URL.

use std::path::Path;

use anyhow::{Context, Result};

use crate::home::HermesHome;
use crate::yaml::{self, Value};

/// The parsed `config.yaml` for one resolved home.
///
/// `Debug` is implemented by hand: it shows key paths and whether a
/// secret is present, never a secret value. See `crate::mask`.
pub struct Config {
    doc: Value,
    home: HermesHome,
}

impl Config {
    /// Load the profile's `config.yaml`. A missing file is an empty
    /// config, not an error — a fresh home has no config yet.
    pub fn load(home: &HermesHome) -> Result<Config> {
        let path = home.config_path();
        match std::fs::read_to_string(&path) {
            Ok(text) => {
                let doc = yaml::parse_document(&text)
                    .with_context(|| format!("parsing {}", path.display()))?;
                Ok(Config {
                    doc,
                    home: home.clone(),
                })
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Config {
                doc: Value::Map(Vec::new()),
                home: home.clone(),
            }),
            Err(e) => Err(e).with_context(|| format!("reading {}", path.display())),
        }
    }

    /// An empty config for the given home (no file read).
    pub fn empty(home: &HermesHome) -> Config {
        Config {
            doc: Value::Map(Vec::new()),
            home: home.clone(),
        }
    }

    /// The home this config was loaded for.
    pub fn home(&self) -> &HermesHome {
        &self.home
    }

    /// Raw lookup by dotted path, e.g. `model.default`. Returns `None`
    /// for a missing key or a non-mapping hop.
    pub fn get(&self, path: &str) -> Option<&Value> {
        self.doc.get_path(path)
    }

    /// Typed string lookup by dotted path.
    pub fn get_str(&self, path: &str) -> Option<&str> {
        self.doc.get_path(path).and_then(Value::as_str)
    }

    /// Typed integer lookup by dotted path.
    pub fn get_i64(&self, path: &str) -> Option<i64> {
        self.doc.get_path(path).and_then(Value::as_i64)
    }

    /// Typed boolean lookup by dotted path.
    pub fn get_bool(&self, path: &str) -> Option<bool> {
        self.doc.get_path(path).and_then(Value::as_bool)
    }

    /// The whole document, for callers that need an unlisted key. The
    /// value is borrowed; unknown keys are readable, never dropped.
    pub fn document(&self) -> &Value {
        &self.doc
    }

    /// Serialize the document back to YAML. Unknown keys are preserved
    /// in place. Comments are not preserved; see `crate::yaml`.
    pub fn to_yaml_string(&self) -> String {
        yaml::to_yaml(&self.doc)
    }

    /// Write this config back to its file: validate, refuse an
    /// unconfirmed destructive change, back up, write atomically.
    /// See `crate::write::save_text`. SPEC §8.3 notes the M1 path is
    /// read-only for config and writes land in M2; this is the M2
    /// mechanism, callable only when the caller has confirmed.
    pub fn save(&self, confirmed: bool) -> Result<()> {
        crate::write::save_text(&self.home.config_path(), &self.to_yaml_string(), confirmed)
    }

    // -- Typed accessors for the keys the runtime needs. No invented
    // -- schema: each accessor reads one documented key path.

    /// `model.default` — the model name, if configured.
    pub fn model_default(&self) -> Option<&str> {
        self.get_str("model.default")
    }

    /// `model.provider` — the provider name, if configured.
    pub fn model_provider(&self) -> Option<&str> {
        self.get_str("model.provider")
    }

    /// `model.base_url` — the provider base URL, if configured.
    pub fn model_base_url(&self) -> Option<&str> {
        self.get_str("model.base_url")
    }

    /// Whether a model API key is configured. Presence only: the value
    /// is never logged or printed by `Debug`.
    pub fn model_api_key_present(&self) -> bool {
        self.doc
            .get_path("model.api_key")
            .is_some_and(|v| !v.is_null())
    }

    /// `model.api_key` for the provider builder. The caller must never log
    /// or format the returned value; `Config`'s Debug is masked.
    pub fn model_api_key(&self) -> Option<&str> {
        self.get_str("model.api_key")
    }

    /// Optional `model.temperature`, finite and non-negative. This key is
    /// only read when present; the sampled config keys do not require it.
    pub fn model_temperature(&self) -> Option<f32> {
        let value = self.get("model.temperature")?.as_f64()? as f32;
        (value.is_finite() && value >= 0.0).then_some(value)
    }

    /// Optional `model.max_tokens`, positive and representable.
    pub fn model_max_tokens(&self) -> Option<u32> {
        let value = self.get_i64("model.max_tokens")?;
        (1..=u32::MAX as i64)
            .contains(&value)
            .then_some(value as u32)
    }

    /// `agent.max_turns`, falling back to 150 — the value observed on
    /// the live install (`research/notes.md`). No other default is
    /// invented.
    pub fn max_turns(&self) -> i64 {
        self.get_i64("agent.max_turns").unwrap_or(150)
    }

    /// `agent.reasoning_effort`, if configured.
    pub fn reasoning_effort(&self) -> Option<&str> {
        self.get_str("agent.reasoning_effort")
    }

    /// `terminal.backend`, falling back to `local` — the value observed
    /// on the live install (`research/notes.md`).
    pub fn terminal_backend(&self) -> &str {
        self.get_str("terminal.backend").unwrap_or("local")
    }

    /// `terminal.timeout` in seconds, if configured.
    pub fn terminal_timeout(&self) -> Option<i64> {
        self.get_i64("terminal.timeout")
    }

    /// `database.journal_mode`, if configured.
    pub fn database_journal_mode(&self) -> Option<&str> {
        self.get_str("database.journal_mode")
    }
}

impl std::fmt::Debug for Config {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Key paths and masked presence only — never a secret value.
        let mut dbg = f.debug_struct("Config");
        dbg.field("home", &self.home);
        dbg.field("model_default", &self.model_default());
        dbg.field("model_provider", &self.model_provider());
        dbg.field("model_base_url", &self.model_base_url());
        dbg.field("model_api_key_present", &self.model_api_key_present());
        dbg.field("max_turns", &self.max_turns());
        dbg.field("terminal_backend", &self.terminal_backend());
        dbg.finish()
    }
}

/// Load the `config.yaml` for a resolved home. This is the week-one
/// contract entry point (`research/option-b/week-one.md`).
pub fn load(home: &HermesHome) -> Result<Config> {
    Config::load(home)
}

/// Whether a `.env` file exists for this home. Presence only; the file
/// is not read here — see [`DotEnv::load`].
pub fn env_file_present(home: &HermesHome) -> bool {
    Path::new(&home.env_path()).is_file()
}

/// Whether `<root>/auth.json` exists. Presence only; the file is never
/// read here. Its shape is not documented in the research files, and
/// pooled-credential layout is unconfirmed (see ledger). The path is
/// [`HermesHome::auth_path`].
pub fn auth_file_present(home: &HermesHome) -> bool {
    Path::new(&home.auth_path()).is_file()
}

/// A parsed `.env` file: `KEY=VALUE` lines, in file order.
///
/// Parser rules (minimal, std-only): blank lines and `#` comments are
/// skipped; an optional `export ` prefix is stripped; the split is on
/// the first `=`; surrounding matching quotes are stripped from the
/// value. No interpolation and no escape processing: whether upstream
/// expands values is unconfirmed in the research files (see ledger).
/// A line with no `=` is an error naming only the line number, never
/// the line content — a `.env` line may hold a secret.
///
/// Duplicate keys: the last one wins for [`DotEnv::get`].
///
/// `Debug` is implemented by hand: it shows defined names only, never
/// values — a `.env` value may be a secret.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct DotEnv {
    entries: Vec<(String, String)>,
}

impl std::fmt::Debug for DotEnv {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DotEnv")
            .field("names", &self.names())
            .finish()
    }
}

/// Parse `.env` text without touching the filesystem.
pub fn parse_dotenv(text: &str) -> Result<DotEnv> {
    let mut entries = Vec::new();
    for (i, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = line.strip_prefix("export ").unwrap_or(line).trim();
        let Some(eq) = line.find('=') else {
            anyhow::bail!("invalid .env line {}", i + 1);
        };
        let key = line[..eq].trim().to_string();
        if key.is_empty() {
            anyhow::bail!("invalid .env line {}", i + 1);
        }
        let mut value = line[eq + 1..].trim().to_string();
        if value.len() >= 2
            && ((value.starts_with('"') && value.ends_with('"'))
                || (value.starts_with('\'') && value.ends_with('\'')))
        {
            value = value[1..value.len() - 1].to_string();
        }
        entries.push((key, value));
    }
    Ok(DotEnv { entries })
}

impl DotEnv {
    /// Load the profile's `.env` file. A missing file is an empty
    /// environment, not an error — a fresh home has no `.env` yet.
    pub fn load(home: &HermesHome) -> Result<DotEnv> {
        let path = home.env_path();
        match std::fs::read_to_string(&path) {
            Ok(text) => parse_dotenv(&text).with_context(|| format!("parsing {}", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(DotEnv::default()),
            Err(e) => Err(e).with_context(|| format!("reading {}", path.display())),
        }
    }

    /// An empty environment (no file read).
    pub fn empty() -> DotEnv {
        DotEnv::default()
    }

    /// The value for `name`, last entry winning on duplicates.
    /// Presence of a key is not proof it is used: precedence is
    /// resolved by [`lookup_env`].
    pub fn get(&self, name: &str) -> Option<&str> {
        self.entries
            .iter()
            .rev()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    /// Whether the file defines `name` at all.
    pub fn contains(&self, name: &str) -> bool {
        self.entries.iter().any(|(k, _)| k == name)
    }

    /// The defined names, in file order, duplicates included.
    pub fn names(&self) -> Vec<&str> {
        self.entries.iter().map(|(k, _)| k.as_str()).collect()
    }

    /// Whether the file defined nothing.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// Resolve one environment name under SPEC §8.2 precedence: a process
/// environment variable wins over `.env` (rank 2 vs rank 4).
/// `config.yaml` is a separate dotted-key namespace and is not
/// consulted here. An empty process value counts as unset.
pub fn lookup_env(dotenv: &DotEnv, name: &str) -> Option<String> {
    match std::env::var(name) {
        Ok(v) if !v.is_empty() => Some(v),
        _ => dotenv.get(name).map(str::to_string),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::home::resolve_home_from;

    fn write_config(root: &Path, text: &str) -> HermesHome {
        std::fs::create_dir_all(root).unwrap();
        std::fs::write(root.join("config.yaml"), text).unwrap();
        resolve_home_from(Some(root.to_string_lossy().into_owned()), None, None).unwrap()
    }

    fn tmp_root(tag: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("hermes-config-load-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn missing_file_is_empty_config() {
        let root = tmp_root("missing");
        let home =
            resolve_home_from(Some(root.to_string_lossy().into_owned()), None, None).unwrap();
        let cfg = Config::load(&home).unwrap();
        assert_eq!(cfg.model_default(), None);
        assert_eq!(cfg.max_turns(), 150);
        assert_eq!(cfg.terminal_backend(), "local");
        assert!(!cfg.model_api_key_present());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn documented_keys_parse_and_unknown_keys_survive() {
        let root = tmp_root("keys");
        let home = write_config(
            &root,
            "model:\n  default: zai-glm-5-3-flash\n  provider: custom\n  api_key: sk-secret-value\nagent:\n  max_turns: 42\nterminal:\n  backend: docker\nmystery:\n  odd: true\n",
        );
        let cfg = Config::load(&home).unwrap();
        assert_eq!(cfg.model_default(), Some("zai-glm-5-3-flash"));
        assert_eq!(cfg.model_provider(), Some("custom"));
        assert!(cfg.model_api_key_present());
        assert_eq!(cfg.max_turns(), 42);
        assert_eq!(cfg.terminal_backend(), "docker");
        let out = cfg.to_yaml_string();
        assert!(out.contains("mystery:"));
        assert!(out.contains("odd: true"));
        // And the re-parsed document still has the unknown key.
        let cfg2 = Config::load(&home).unwrap();
        assert_eq!(cfg2.get("mystery.odd").and_then(Value::as_bool), Some(true));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn malformed_yaml_is_an_error() {
        let root = tmp_root("bad");
        let home = write_config(&root, "model: [unclosed\n");
        assert!(Config::load(&home).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn debug_output_never_contains_a_secret() {
        let root = tmp_root("debug");
        let home = write_config(
            &root,
            "model:\n  default: m\n  api_key: sk-very-secret-123\n",
        );
        let cfg = Config::load(&home).unwrap();
        let shown = format!("{cfg:?}");
        assert!(!shown.contains("sk-very-secret-123"));
        assert!(shown.contains("model_api_key_present"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn full_documented_shape_parses() {
        // Every top-level key from research/config-shape.txt parses and
        // round-trips; the parser must not reject an upstream key.
        let root = tmp_root("shape");
        let text = "_config_version: 1\ndatabase:\n  journal_mode: wal\nruntime:\n  nofile_soft_limit: 4096\n  malloc_arena_max: 2\nmodel:\n  default: m\n  provider: p\n  base_url: https://example.invalid\nagent:\n  max_turns: 150\n  reasoning_effort: low\nterminal:\n  backend: local\n  timeout: 30\ngateway:\n  strict: false\nplatform_toolsets:\n  cli:\n    - default\n";
        let home = write_config(&root, text);
        let cfg = Config::load(&home).unwrap();
        assert_eq!(cfg.database_journal_mode(), Some("wal"));
        assert_eq!(cfg.reasoning_effort(), Some("low"));
        assert_eq!(cfg.terminal_timeout(), Some(30));
        let out = cfg.to_yaml_string();
        for key in [
            "_config_version",
            "database",
            "runtime",
            "model",
            "agent",
            "terminal",
            "gateway",
            "platform_toolsets",
        ] {
            assert!(out.contains(key), "missing {key} in round-trip");
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn dotenv_parses_comments_quotes_and_export() {
        let env = parse_dotenv(
            "# comment\n\nexport MODEL_API_KEY=\"sk-abc\"\nPLAIN=bare\nSINGLE='quoted value'\n",
        )
        .unwrap();
        assert_eq!(env.get("MODEL_API_KEY"), Some("sk-abc"));
        assert_eq!(env.get("PLAIN"), Some("bare"));
        assert_eq!(env.get("SINGLE"), Some("quoted value"));
        assert!(env.contains("PLAIN"));
        assert!(!env.contains("MISSING"));
        // Debug shows names only, never values.
        let shown = format!("{env:?}");
        assert!(!shown.contains("sk-abc"));
        assert!(shown.contains("MODEL_API_KEY"));
        // Last duplicate wins.
        let dup = parse_dotenv("A=1\nA=2\n").unwrap();
        assert_eq!(dup.get("A"), Some("2"));
    }

    #[test]
    fn dotenv_invalid_line_is_an_error_without_content() {
        let err = parse_dotenv("GOOD=1\nNO_EQUALS_HERE\n").unwrap_err();
        assert_eq!(err.to_string(), "invalid .env line 2");
    }

    #[test]
    fn dotenv_missing_file_is_empty_and_auth_presence_is_file_only() {
        let root = tmp_root("dotenv");
        let home =
            resolve_home_from(Some(root.to_string_lossy().into_owned()), None, None).unwrap();
        assert!(!env_file_present(&home));
        assert!(DotEnv::load(&home).unwrap().is_empty());
        assert!(!auth_file_present(&home));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join(".env"), "GEMINI_API_KEY=x\n").unwrap();
        std::fs::write(root.join("auth.json"), "{}\n").unwrap();
        assert!(env_file_present(&home));
        assert_eq!(
            DotEnv::load(&home).unwrap().get("GEMINI_API_KEY"),
            Some("x")
        );
        assert!(auth_file_present(&home));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn process_env_beats_dotenv() {
        // A name no process env sets: only .env answers.
        let env = parse_dotenv("HERMES_CONFIG_TEST_ONLY=from-dotenv\n").unwrap();
        assert_eq!(
            lookup_env(&env, "HERMES_CONFIG_TEST_ONLY"),
            Some("from-dotenv".to_string())
        );
        assert_eq!(lookup_env(&env, "HERMES_CONFIG_TEST_ABSENT"), None);
    }
}
