//! `HERMES_HOME` resolution, named profiles, and the sticky
//! `active_profile` selector.
//!
//! Contract (SPEC.md §8.1, `research/option-b/week-one.md`):
//! - Root: `$HERMES_HOME`, else `$HOME/.hermes`.
//! - Named profile: `<root>/profiles/<name>`.
//! - Sticky selector: `<root>/active_profile` (a file holding one profile
//!   name); it is not `profile.yaml`.
//! - The default profile lives at the root itself; its `config.yaml` is
//!   `<root>/config.yaml`.
//! - A missing explicitly named profile is an error, never a silent
//!   fallback.

use std::path::PathBuf;

use anyhow::{Context, Result};

/// A resolved Hermes home: the root directory and the selected profile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HermesHome {
    /// `$HERMES_HOME`, or `$HOME/.hermes`.
    pub root: PathBuf,
    /// The selected profile.
    pub profile: Profile,
}

impl HermesHome {
    /// Path to `<root>/config.yaml` for the default profile, or
    /// `<root>/profiles/<name>/config.yaml` for a named one.
    pub fn config_path(&self) -> PathBuf {
        self.profile.config_path()
    }

    /// Path to `<root>/.env` for the default profile, or the profile
    /// directory's `.env` for a named one.
    pub fn env_path(&self) -> PathBuf {
        self.profile.env_path()
    }

    /// Path to `<root>/auth.json`. SPEC §2 lists `auth.json` as an
    /// on-disk format under the home root; whether profiles have their
    /// own copy is unconfirmed in the research files (see ledger).
    pub fn auth_path(&self) -> PathBuf {
        self.root.join("auth.json")
    }
}

/// One profile: a name and the directory that holds its files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    /// `"default"` for the root profile, otherwise the profile name.
    pub name: String,
    /// Root itself for the default profile, `<root>/profiles/<name>`
    /// for a named profile.
    pub path: PathBuf,
}

impl Profile {
    /// `true` when the profile name is the default.
    pub fn is_default(&self) -> bool {
        self.name == "default"
    }

    /// `<path>/config.yaml`.
    pub fn config_path(&self) -> PathBuf {
        self.path.join("config.yaml")
    }

    /// `<path>/.env`.
    pub fn env_path(&self) -> PathBuf {
        self.path.join(".env")
    }

    /// `<path>/profile.yaml` — per-profile metadata.
    pub fn profile_yaml_path(&self) -> PathBuf {
        self.path.join("profile.yaml")
    }

    /// Whether the profile directory exists on disk.
    pub fn exists(&self) -> bool {
        self.path.is_dir()
    }
}

/// Resolve the home from the real process environment, exactly as the
/// contract requires: `HERMES_HOME` wins, then `$HOME/.hermes`.
pub fn resolve_home() -> Result<HermesHome> {
    resolve_home_from(
        std::env::var("HERMES_HOME").ok(),
        std::env::var("HOME").ok(),
        None,
    )
}

/// Resolve the home for an explicitly named profile. A missing profile
/// is an error, never a silent fallback.
pub fn resolve_home_for(profile_name: &str) -> Result<HermesHome> {
    resolve_home_from(
        std::env::var("HERMES_HOME").ok(),
        std::env::var("HOME").ok(),
        Some(profile_name),
    )
}

/// Pure resolution over explicit inputs, so tests do not touch the
/// process environment. `hermes_home` is `$HERMES_HOME`, `home_dir` is
/// `$HOME`, `explicit_profile` is a profile named on the command line.
pub fn resolve_home_from(
    hermes_home: Option<String>,
    home_dir: Option<String>,
    explicit_profile: Option<&str>,
) -> Result<HermesHome> {
    let root = match hermes_home {
        Some(v) if !v.trim().is_empty() => PathBuf::from(v.trim()),
        _ => {
            let home = home_dir
                .filter(|v| !v.trim().is_empty())
                .context("neither HERMES_HOME nor HOME is set; cannot resolve the Hermes home")?;
            PathBuf::from(home.trim()).join(".hermes")
        }
    };

    let (name, path) = match explicit_profile {
        Some(name) => {
            let name = validate_profile_name(name)?;
            let path = profile_dir(&root, &name);
            // The default profile is the root itself; its absence only
            // means no config exists yet, not a missing profile.
            if name != "default" && !path.is_dir() {
                anyhow::bail!("profile {name:?} does not exist under {}", root.display());
            }
            (name, path)
        }
        None => match sticky_profile(&root)? {
            Some(name) => {
                let name = validate_profile_name(&name)?;
                let path = profile_dir(&root, &name);
                if name != "default" && !path.is_dir() {
                    anyhow::bail!(
                        "active_profile names {name:?} but {} does not exist",
                        path.display()
                    );
                }
                (name, path)
            }
            None => ("default".to_string(), root.clone()),
        },
    };

    Ok(HermesHome {
        root,
        profile: Profile { name, path },
    })
}

/// Read `<root>/active_profile` when present. Returns `None` when the
/// file is absent; a present-but-empty file is treated as absent.
fn sticky_profile(root: &std::path::Path) -> Result<Option<String>> {
    let path = root.join("active_profile");
    match std::fs::read_to_string(&path) {
        Ok(content) => {
            let name = content.trim().to_string();
            if name.is_empty() {
                Ok(None)
            } else {
                Ok(Some(name))
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| format!("reading {}", path.display())),
    }
}

/// A profile directory: the root for `"default"`, `<root>/profiles/<name>`
/// otherwise.
fn profile_dir(root: &std::path::Path, name: &str) -> PathBuf {
    if name == "default" {
        root.to_path_buf()
    } else {
        root.join("profiles").join(name)
    }
}

/// Reject names that could escape the profiles directory or are empty.
fn validate_profile_name(name: &str) -> Result<String> {
    let name = name.trim();
    if name.is_empty() {
        anyhow::bail!("profile name must not be empty");
    }
    if name == "."
        || name == ".."
        || name.contains('/')
        || name.contains('\\')
        || name.contains('\0')
    {
        anyhow::bail!("invalid profile name {name:?}");
    }
    Ok(name.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_root(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("hermes-config-test-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp root");
        dir
    }

    #[test]
    fn default_root_is_home_dot_hermes() {
        let home = resolve_home_from(None, Some("/home/del".to_string()), None).unwrap();
        assert_eq!(home.root, PathBuf::from("/home/del/.hermes"));
        assert_eq!(home.profile.name, "default");
        assert_eq!(
            home.config_path(),
            PathBuf::from("/home/del/.hermes/config.yaml")
        );
    }

    #[test]
    fn hermes_home_wins_over_home() {
        let home = resolve_home_from(
            Some("/srv/hermes".to_string()),
            Some("/home/del".to_string()),
            None,
        )
        .unwrap();
        assert_eq!(home.root, PathBuf::from("/srv/hermes"));
    }

    #[test]
    fn missing_home_is_an_error() {
        assert!(resolve_home_from(None, None, None).is_err());
        assert!(resolve_home_from(Some("   ".to_string()), Some("".to_string()), None).is_err());
    }

    #[test]
    fn sticky_active_profile_is_used() {
        let root = tmp_root("sticky");
        std::fs::create_dir_all(root.join("profiles/work")).unwrap();
        std::fs::write(root.join("active_profile"), "work\n").unwrap();
        let home =
            resolve_home_from(Some(root.to_string_lossy().into_owned()), None, None).unwrap();
        assert_eq!(home.profile.name, "work");
        assert_eq!(home.profile.path, root.join("profiles/work"));
        assert_eq!(home.config_path(), root.join("profiles/work/config.yaml"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn explicit_missing_profile_is_an_error() {
        let root = tmp_root("missing");
        let err = resolve_home_from(
            Some(root.to_string_lossy().into_owned()),
            None,
            Some("ghost"),
        )
        .unwrap_err();
        assert!(err.to_string().contains("ghost"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn sticky_profile_pointing_at_missing_dir_is_an_error() {
        let root = tmp_root("stale");
        std::fs::write(root.join("active_profile"), "gone\n").unwrap();
        let err =
            resolve_home_from(Some(root.to_string_lossy().into_owned()), None, None).unwrap_err();
        assert!(err.to_string().contains("gone"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn traversal_names_are_rejected() {
        assert!(resolve_home_from(None, Some("/home/del".into()), Some("../etc")).is_err());
        assert!(resolve_home_from(None, Some("/home/del".into()), Some("a/b")).is_err());
        assert!(resolve_home_from(None, Some("/home/del".into()), Some("")).is_err());
    }

    #[test]
    fn default_profile_name_maps_to_root() {
        let root = tmp_root("def");
        let home = resolve_home_from(
            Some(root.to_string_lossy().into_owned()),
            None,
            Some("default"),
        )
        .unwrap();
        assert_eq!(home.profile.path, root);
        let _ = std::fs::remove_dir_all(&root);
    }
}
