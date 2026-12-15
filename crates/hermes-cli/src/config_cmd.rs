//! Home/profile resolution and the `config path` / `config show` commands.
//!
//! Resolution follows SPEC §8.1–§8.2:
//!
//! - Root is `$HERMES_HOME`, else `$HOME/.hermes`.
//! - A named profile resolves to `<root>/profiles/<name>`; a missing
//!   explicitly named profile is an error, never a silent fallback.
//! - With no `--profile`, the sticky `<root>/active_profile` selector wins
//!   when present and non-empty; otherwise the root itself is the home.
//!
//! `config path` (R0) uses the CLI-local resolver below. `config show`
//! (R1 tasks 7–8) delegates to Lyra's `hermes-config` crate — its
//! `resolve_home` / `load` / `masked_view` are the week-one contract —
//! so the CLI never duplicates the resolver or the mask.

use std::path::PathBuf;

use crate::exit::HbbError;

/// Resolve the Hermes home for `config show` / `sessions` through the
/// `hermes-config` contract crate (SPEC §8.1). The explicit `--profile`
/// name wins; otherwise the sticky selector, otherwise the default
/// profile at the root.
pub fn resolve_contract_home(profile: Option<&str>) -> Result<hermes_config::HermesHome, HbbError> {
    match profile {
        Some(name) => hermes_config::resolve_home_for(name),
        None => hermes_config::resolve_home(),
    }
    .map_err(|err| HbbError::Failed(format!("cannot resolve Hermes home: {err}")))
}

/// Resolve the Hermes home directory for the selected profile.
pub fn resolve_home(profile: Option<&str>) -> Result<PathBuf, HbbError> {
    let root = hermes_root()?;
    match profile {
        Some(name) => {
            let name = validate_profile_name(name)?;
            let dir = root.join("profiles").join(name);
            if !dir.is_dir() {
                return Err(HbbError::Failed(format!(
                    "profile '{name}' not found under {} (no such directory: {})",
                    root.join("profiles").display(),
                    dir.display()
                )));
            }
            Ok(dir)
        }
        None => match sticky_profile(&root)? {
            Some(name) => {
                let dir = root.join("profiles").join(&name);
                if !dir.is_dir() {
                    return Err(HbbError::Failed(format!(
                        "active profile '{name}' not found under {} (no such directory: {})",
                        root.join("profiles").display(),
                        dir.display()
                    )));
                }
                Ok(dir)
            }
            None => Ok(root),
        },
    }
}

/// The `config.yaml` path for the selected profile.
pub fn config_path(profile: Option<&str>) -> Result<PathBuf, HbbError> {
    Ok(resolve_home(profile)?.join("config.yaml"))
}

/// The display name of the selected profile: the explicit flag, the sticky
/// selector, or `"default"`.
pub fn selected_profile_name(profile: Option<&str>) -> Result<String, HbbError> {
    if let Some(name) = profile {
        return Ok(validate_profile_name(name)?.to_string());
    }
    let root = hermes_root()?;
    match sticky_profile(&root)? {
        Some(name) => Ok(name),
        None => Ok("default".to_string()),
    }
}

/// The Hermes root: `$HERMES_HOME`, else `$HOME/.hermes`.
fn hermes_root() -> Result<PathBuf, HbbError> {
    if let Some(home) = std::env::var_os("HERMES_HOME") {
        if !home.is_empty() {
            return Ok(PathBuf::from(home));
        }
    }
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"));
    match home {
        Some(home) if !home.is_empty() => Ok(PathBuf::from(home).join(".hermes")),
        _ => Err(HbbError::Failed(
            "cannot resolve Hermes home: set HERMES_HOME or HOME".to_string(),
        )),
    }
}

/// The sticky profile named by `<root>/active_profile`, if the file exists
/// and names a profile. A read failure is an error, not a silent fallback.
fn sticky_profile(root: &std::path::Path) -> Result<Option<String>, HbbError> {
    let selector = root.join("active_profile");
    if !selector.is_file() {
        return Ok(None);
    }
    let raw = std::fs::read_to_string(&selector)
        .map_err(|err| HbbError::Failed(format!("cannot read {}: {err}", selector.display())))?;
    let name = raw.trim();
    if name.is_empty() {
        return Ok(None);
    }
    Ok(Some(validate_profile_name(name)?.to_string()))
}

/// A profile name is one path component: reject empty names, `.`, `..`,
/// and separators so a profile can never escape `<root>/profiles`.
fn validate_profile_name(name: &str) -> Result<&str, HbbError> {
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.contains('/')
        || name.contains('\\')
        || name.contains('\0')
    {
        return Err(HbbError::Usage(format!(
            "invalid profile name '{name}': use a single directory name"
        )));
    }
    Ok(name)
}

/// Implement `hbb config path`: print the config path for the selected
/// profile, resolved from the real filesystem layout.
pub fn cmd_path(profile: Option<&str>) -> Result<(), HbbError> {
    let path = config_path(profile)?;
    println!("{}", path.display());
    Ok(())
}

/// Implement `hbb config show [--masked] [--json]` (R1 tasks 7–8, SPEC
/// §8.3): print the loaded config with every secret value replaced by
/// `****`, as YAML by default or as JSON with `--json`. The mask applies
/// in both formats; `--masked` is accepted for explicitness.
///
/// A missing `config.yaml` is an empty config, not an error. A load
/// failure is reported with the path only: the YAML parser's error text
/// can embed the offending line, which may hold a secret, so it is never
/// printed.
pub fn cmd_show(profile: Option<&str>, json: bool) -> Result<(), HbbError> {
    let home = resolve_contract_home(profile)?;
    let config = hermes_config::load(&home).map_err(|_| {
        HbbError::Failed(format!(
            "cannot load config at {}: file is not valid YAML or cannot be read",
            home.config_path().display()
        ))
    })?;
    if json {
        let masked = hermes_config::mask::mask_document(config.document());
        let value = yaml_to_json(&masked);
        let text = serde_json::to_string_pretty(&value)
            .map_err(|err| HbbError::Failed(format!("cannot render config as JSON: {err}")))?;
        println!("{text}");
    } else {
        print!("{}", hermes_config::masked_view(&config));
    }
    Ok(())
}

/// Convert a `hermes-config` YAML value to JSON, preserving structure.
/// Map keys sort (serde_json's default map); values keep their types.
fn yaml_to_json(value: &hermes_config::yaml::Value) -> serde_json::Value {
    use hermes_config::yaml::Value;
    match value {
        Value::Null => serde_json::Value::Null,
        Value::Bool(b) => serde_json::Value::Bool(*b),
        Value::Int(n) => serde_json::Value::Number((*n).into()),
        Value::Float(f) => serde_json::Number::from_f64(*f)
            .map(serde_json::Value::Number)
            .unwrap_or(serde_json::Value::Null),
        Value::Str(s) => serde_json::Value::String(s.clone()),
        Value::List(items) => serde_json::Value::Array(items.iter().map(yaml_to_json).collect()),
        Value::Map(pairs) => {
            let mut obj = serde_json::Map::new();
            for (k, v) in pairs {
                obj.insert(k.clone(), yaml_to_json(v));
            }
            serde_json::Value::Object(obj)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_names_reject_traversal() {
        for bad in ["", ".", "..", "a/b", "a\\b", "..\\x"] {
            assert!(
                validate_profile_name(bad).is_err(),
                "{bad:?} must be rejected"
            );
        }
        assert_eq!(validate_profile_name("dev").unwrap(), "dev");
        assert_eq!(
            validate_profile_name("my-profile_2").unwrap(),
            "my-profile_2"
        );
    }
}
