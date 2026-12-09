//! Catalog-cache identity of an external-process provider.
//!
//! PARITY: `hermes_cli/models_process_fingerprint.py` @ a6d60ed (whole
//! module), plus the `external_process_command` lookup it delegates to
//! (`hermes_cli/auth_external_process.py:13-17`).
//!
//! Such a provider discovers models through the launched program, so the
//! command / argv env overrides and the resolved binary identify the
//! catalog the way an API key identifies an HTTP one. Binary resolution
//! (`resolve_external_process_command`, the platform resolver lane) is
//! injected; `realpath` is std `canonicalize` semantics over its result.

use hermes_providers::ProviderProfile;

/// The command a launch uses: the first set (non-blank after strip)
/// `process_command_env_vars` override, else the profile's
/// `process_command`. A `None` profile has no command.
///
/// PARITY: `external_process_command(profile)`.
pub fn external_process_command(
    profile: Option<&ProviderProfile>,
    env: &dyn Fn(&str) -> Option<String>,
) -> String {
    let Some(profile) = profile else {
        return String::new();
    };
    for var in &profile.process_command_env_vars {
        let value = env(var).unwrap_or_default();
        let value = value.trim();
        if !value.is_empty() {
            return value.to_string();
        }
    }
    profile.process_command.clone()
}

/// `(profile, parts)` for an external-process provider, else `(None, [])`.
///
/// PARITY: `process_catalog_identity` — parts are `VAR=value` for each
/// command env var then the args env var (empty env var names skipped,
/// unset values read as `""`), then `binary=<realpath of the resolved
/// command>`, or `binary=` when nothing resolves.
pub fn process_catalog_identity(
    profile: Option<&ProviderProfile>,
    env: &dyn Fn(&str) -> Option<String>,
    resolve_command: &dyn Fn(&str) -> Option<String>,
) -> (Option<ProviderProfile>, Vec<String>) {
    let Some(profile) = profile else {
        return (None, Vec::new());
    };
    if profile.auth_type != "external_process" {
        return (None, Vec::new());
    }
    let mut parts: Vec<String> = profile
        .process_command_env_vars
        .iter()
        .chain(std::iter::once(&profile.process_args_env_var))
        .filter(|ev| !ev.is_empty())
        .map(|ev| format!("{ev}={}", env(ev).unwrap_or_default()))
        .collect();
    let binary = resolve_command(&external_process_command(Some(profile), env));
    let binary = binary
        .as_deref()
        .and_then(|path| std::fs::canonicalize(path).ok())
        .map(|path| path.to_string_lossy().into_owned())
        .unwrap_or_default();
    parts.push(format!("binary={binary}"));
    (Some(profile.clone()), parts)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(auth_type: &str) -> ProviderProfile {
        let mut profile = ProviderProfile::new("ext");
        profile.auth_type = auth_type.into();
        profile.process_command_env_vars = vec!["EXT_CMD_A".into(), "EXT_CMD_B".into()];
        profile.process_args_env_var = "EXT_ARGS".into();
        profile.process_command = "ext-agent".into();
        profile
    }

    fn env(map: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let map: Vec<(String, String)> =
            map.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        move |key| map.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone())
    }

    #[test]
    fn non_external_process_has_no_identity() {
        let (found, parts) = process_catalog_identity(
            Some(&profile("api_key")),
            &env(&[]),
            &|_| Some("/bin/x".into()),
        );
        assert!(found.is_none());
        assert!(parts.is_empty());
        let (found, parts) = process_catalog_identity(None, &env(&[]), &|_| None);
        assert!(found.is_none());
        assert!(parts.is_empty());
    }

    #[test]
    fn parts_carry_env_overrides_in_order_then_binary() {
        let env = env(&[("EXT_CMD_B", " /opt/b "), ("EXT_ARGS", "--fast")]);
        let (found, parts) =
            process_catalog_identity(Some(&profile("external_process")), &env, &|_| None);
        assert!(found.is_some());
        assert_eq!(
            parts,
            vec![
                "EXT_CMD_A=",
                "EXT_CMD_B= /opt/b ",
                "EXT_ARGS=--fast",
                "binary=",
            ]
        );
    }

    #[test]
    fn first_set_override_wins_stripped_else_profile_command() {
        let p = profile("external_process");
        assert_eq!(
            external_process_command(Some(&p), &env(&[("EXT_CMD_A", "  "), ("EXT_CMD_B", " b ")])),
            "b"
        );
        assert_eq!(external_process_command(Some(&p), &env(&[])), "ext-agent");
        assert_eq!(external_process_command(None, &env(&[])), "");
    }

    #[test]
    fn resolved_binary_is_canonicalized() {
        let dir = std::env::temp_dir();
        let resolved = dir.to_string_lossy().into_owned();
        let (_, parts) = process_catalog_identity(
            Some(&profile("external_process")),
            &env(&[]),
            &|_| Some(resolved),
        );
        let canonical = std::fs::canonicalize(&dir).unwrap();
        assert_eq!(parts.last().unwrap(), &format!("binary={}", canonical.display()));
    }

    #[test]
    fn empty_env_var_names_are_skipped() {
        let mut p = profile("external_process");
        p.process_command_env_vars = vec![String::new(), "EXT_CMD_A".into()];
        p.process_args_env_var = String::new();
        let (_, parts) = process_catalog_identity(Some(&p), &env(&[]), &|_| None);
        assert_eq!(parts, vec!["EXT_CMD_A=", "binary="]);
    }
}
