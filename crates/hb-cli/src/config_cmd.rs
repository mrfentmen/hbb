//! Home/profile resolution and the `config path` command.
//!
//! Resolution follows SPEC §8.1–§8.2:
//!
//! - Root is `$HERMES_HOME`, else `$HOME/.hermes`.
//! - A named profile resolves to `<root>/profiles/<name>`; a missing
//!   explicitly named profile is an error, never a silent fallback.
//! - With no `--profile`, the sticky `<root>/active_profile` selector wins
//!   when present and non-empty; otherwise the root itself is the home.
//!
//! This is the CLI-local resolver. When Lyra's `hermes-config` crate lands
//! (hermes-config `resolve_home` / `load` / `masked_view`), `config show`
//! and this resolver should delegate to it instead of duplicating it.

use std::path::PathBuf;

use crate::exit::HbbError;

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
