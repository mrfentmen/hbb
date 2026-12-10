//! Directories where tools install outside PATH, grouped by the ecosystem
//! that owns them.
//!
//! PARITY SCOPE: `hermes_platform/resolver/known_dirs.py` @ `a6d60ed` (whole
//! module, 103 lines). Every table in Hermes lives here; a directory literal
//! outside this module fails the upstream ratchet in
//! `tests/test_managed_runtime_resolution.py`. Each table is empty on an OS
//! where the ecosystem does not install there, so callers compose tables
//! without OS branches.
//!
//! ## Divergences (intentional)
//!
//! - Upstream picks a branch per call from `sys.platform`; the port picks the
//!   same branch per binary from `cfg!(...)`. Per-host observable behavior is
//!   identical: the same literals, the same empty-on-other-OS rule.
//! - Upstream returns `tuple[str, ...]`; the port returns `&'static [&str]`
//!   (an empty slice is an empty tuple). No allocation.
//! - Path literals are verbatim, including `~` and `%VAR%` markers:
//!   expansion stays the consumer's job, as in upstream `locate_command`
//!   (`tests/hermes_platform/test_resolver_core.py::test_known_dir_expands_home_and_env`).
//! - Upstream import hygiene (`tests/hermes_platform/test_import_hygiene.py`
//!   imports this module) requires it to be side-effect-free; the port has no
//!   imports beyond the std prelude.

/// Homebrew prefix `bin` directories (Apple silicon first, then Intel).
pub fn homebrew_dirs() -> &'static [&'static str] {
    if cfg!(target_os = "macos") {
        &["/opt/homebrew/bin", "/usr/local/bin"]
    } else {
        &[]
    }
}

/// Per-user `~/.local/bin` installs (pipx, pip `--user`, plain scripts).
pub fn user_local_bin() -> &'static [&'static str] {
    if cfg!(windows) {
        &["%USERPROFILE%/.local/bin"]
    } else {
        &["~/.local/bin"]
    }
}

/// Rust toolchain installs (`cargo`, `rustup` shims).
pub fn rust_tool_dirs() -> &'static [&'static str] {
    if cfg!(windows) {
        &["%USERPROFILE%/.cargo/bin"]
    } else {
        &["~/.cargo/bin"]
    }
}

/// JavaScript ecosystem global installs: npm, Bun, Volta.
pub fn node_tool_dirs() -> &'static [&'static str] {
    if cfg!(windows) {
        &[
            "%APPDATA%/npm",
            "%USERPROFILE%/.bun/bin",
            "%LOCALAPPDATA%/Volta/bin",
        ]
    } else {
        &["~/.npm-global/bin", "~/.bun/bin", "~/.volta/bin"]
    }
}

/// Tools Hermes itself vendors into its home.
pub fn hermes_vendored_dirs() -> &'static [&'static str] {
    if cfg!(windows) {
        &["%USERPROFILE%/.hermes/bin"]
    } else {
        &["~/.hermes/bin"]
    }
}

/// Where Hermes records that this OS user has used it. No Hermes data-dir
/// setting moves these. The first entry is the one written; the rest are read
/// too (Windows: MSIX builds that ran with filesystem virtualisation wrote
/// under the package's LocalCache).
pub fn machine_marker_files() -> &'static [&'static str] {
    if cfg!(windows) {
        &[
            "%LOCALAPPDATA%/Nous Research/.machine",
            "%LOCALAPPDATA%/Packages/NousResearch*_*/LocalCache/Local/Nous Research/.machine",
        ]
    } else if cfg!(target_os = "macos") {
        &["~/Library/Application Support/Nous Research/.machine"]
    } else {
        &[
            "$XDG_STATE_HOME/nous-research/.machine",
            "~/.local/state/nous-research/.machine",
        ]
    }
}

/// Every place a Hermes data root can sit by default: suffixed channel roots,
/// the legacy Windows root, and the per-package roots of MSIX builds that ran
/// with filesystem virtualisation.
pub fn hermes_home_globs() -> &'static [&'static str] {
    if cfg!(windows) {
        &[
            "%LOCALAPPDATA%/hermes*",
            "%USERPROFILE%/.hermes",
            "%LOCALAPPDATA%/Packages/NousResearch*_*/LocalCache/Local/hermes*",
        ]
    } else {
        &["~/.hermes*"]
    }
}

/// This OS user's gateway service definitions, each naming the HERMES_HOME it
/// serves.
pub fn gateway_service_definition_globs() -> &'static [&'static str] {
    if cfg!(windows) {
        &["%APPDATA%/Microsoft/Windows/Start Menu/Programs/Startup/Hermes_Gateway*"]
    } else if cfg!(target_os = "macos") {
        &["~/Library/LaunchAgents/ai.hermes.gateway*.plist"]
    } else {
        &[
            "$XDG_CONFIG_HOME/systemd/user/hermes-gateway*.service",
            "~/.config/systemd/user/hermes-gateway*.service",
        ]
    }
}

/// Machine-wide gateway services. Each runs as the account its ``User=``
/// names (root when none).
pub fn system_gateway_service_definition_globs() -> &'static [&'static str] {
    if !cfg!(windows) && !cfg!(target_os = "macos") {
        &["/etc/systemd/system/hermes-gateway*.service"]
    } else {
        &[]
    }
}

/// Folders macOS guards with a permission prompt (TCC); opening anything
/// inside raises it.
pub fn mac_privacy_protected_dirs() -> &'static [&'static str] {
    if !cfg!(target_os = "macos") {
        return &[];
    }
    // Upstream marks this tuple `# windows-footgun: ok — macOS only`.
    &[
        "~/Documents",
        "~/Desktop",
        "~/Downloads",
        "~/Library/Mobile Documents",
    ]
}

/// User-scope program install locations on Windows.
pub fn windows_user_program_dirs() -> &'static [&'static str] {
    if !cfg!(windows) {
        return &[];
    }
    &[
        "%LOCALAPPDATA%/Programs",
        "%USERPROFILE%/scoop/shims",
        "%LOCALAPPDATA%/Microsoft/WinGet/Links",
    ]
}

/// Where the Visual Studio installer puts vswhere.exe; it is never on PATH.
pub fn visual_studio_installer_dirs() -> &'static [&'static str] {
    if cfg!(windows) {
        &["%ProgramFiles(x86)%/Microsoft Visual Studio/Installer"]
    } else {
        &[]
    }
}

/// macOS application bundles, system scope then per-user.
pub fn mac_application_dirs() -> &'static [&'static str] {
    if cfg!(target_os = "macos") {
        &["/Applications", "~/Applications"]
    } else {
        &[]
    }
}

/// Where flatpak links each installed app's launcher, named by its app id
/// (system, then per-user).
pub fn flatpak_export_dirs() -> &'static [&'static str] {
    if cfg!(target_os = "linux") {
        &[
            "/var/lib/flatpak/exports/bin",
            "~/.local/share/flatpak/exports/bin",
        ]
    } else {
        &[]
    }
}

/// Snap's shared `bin` directory.
pub fn snap_bin_dirs() -> &'static [&'static str] {
    if cfg!(target_os = "linux") {
        &["/snap/bin"]
    } else {
        &[]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Port of `tests/hermes_platform/test_resolver_core.py::
    /// test_known_dir_tables_match_the_host_os`: at least one table applies on
    /// every host; no `%VAR%` markers off Windows; no `/`-rooted paths on
    /// Windows; Homebrew non-empty exactly on macOS.
    #[test]
    fn known_dir_tables_match_the_host_os() {
        let tables: [&[&str]; 6] = [
            homebrew_dirs(),
            user_local_bin(),
            rust_tool_dirs(),
            node_tool_dirs(),
            hermes_vendored_dirs(),
            windows_user_program_dirs(),
        ];
        let every: Vec<&str> = tables.iter().flat_map(|t| t.iter().copied()).collect();

        assert!(
            !every.is_empty(),
            "at least one table applies on every host"
        );
        if cfg!(windows) {
            assert!(!every.iter().any(|d| d.starts_with('/')));
        } else {
            assert!(!every.iter().any(|d| d.contains('%')));
            assert_eq!(!homebrew_dirs().is_empty(), cfg!(target_os = "macos"));
        }
    }

    /// Per-host literal parity against the upstream module: every table
    /// returns exactly the upstream tuple for the OS the binary runs on
    /// (upstream pins the contents only in the module itself, so the oracle
    /// is the module's observable behavior).
    #[test]
    fn tables_carry_the_upstream_literals_on_this_host() {
        if cfg!(windows) {
            assert_eq!(homebrew_dirs(), &[] as &[&str]);
            assert_eq!(user_local_bin(), &["%USERPROFILE%/.local/bin"][..]);
            assert_eq!(rust_tool_dirs(), &["%USERPROFILE%/.cargo/bin"][..]);
            assert_eq!(
                node_tool_dirs(),
                &[
                    "%APPDATA%/npm",
                    "%USERPROFILE%/.bun/bin",
                    "%LOCALAPPDATA%/Volta/bin"
                ][..]
            );
            assert_eq!(hermes_vendored_dirs(), &["%USERPROFILE%/.hermes/bin"][..]);
            assert_eq!(
                machine_marker_files(),
                &[
                    "%LOCALAPPDATA%/Nous Research/.machine",
                    "%LOCALAPPDATA%/Packages/NousResearch*_*/LocalCache/Local/Nous Research/.machine",
                ][..]
            );
            assert_eq!(
                hermes_home_globs(),
                &[
                    "%LOCALAPPDATA%/hermes*",
                    "%USERPROFILE%/.hermes",
                    "%LOCALAPPDATA%/Packages/NousResearch*_*/LocalCache/Local/hermes*",
                ][..]
            );
            assert_eq!(
                gateway_service_definition_globs(),
                &["%APPDATA%/Microsoft/Windows/Start Menu/Programs/Startup/Hermes_Gateway*"][..]
            );
            assert!(system_gateway_service_definition_globs().is_empty());
            assert!(mac_privacy_protected_dirs().is_empty());
            assert_eq!(
                windows_user_program_dirs(),
                &[
                    "%LOCALAPPDATA%/Programs",
                    "%USERPROFILE%/scoop/shims",
                    "%LOCALAPPDATA%/Microsoft/WinGet/Links",
                ][..]
            );
            assert_eq!(
                visual_studio_installer_dirs(),
                &["%ProgramFiles(x86)%/Microsoft Visual Studio/Installer"][..]
            );
            assert!(mac_application_dirs().is_empty());
            assert!(flatpak_export_dirs().is_empty());
            assert!(snap_bin_dirs().is_empty());
        } else if cfg!(target_os = "macos") {
            assert_eq!(
                homebrew_dirs(),
                &["/opt/homebrew/bin", "/usr/local/bin"][..]
            );
            assert_eq!(user_local_bin(), &["~/.local/bin"][..]);
            assert_eq!(rust_tool_dirs(), &["~/.cargo/bin"][..]);
            assert_eq!(
                node_tool_dirs(),
                &["~/.npm-global/bin", "~/.bun/bin", "~/.volta/bin"][..]
            );
            assert_eq!(hermes_vendored_dirs(), &["~/.hermes/bin"][..]);
            assert_eq!(
                machine_marker_files(),
                &["~/Library/Application Support/Nous Research/.machine"][..]
            );
            assert_eq!(hermes_home_globs(), &["~/.hermes*"][..]);
            assert_eq!(
                gateway_service_definition_globs(),
                &["~/Library/LaunchAgents/ai.hermes.gateway*.plist"][..]
            );
            assert!(system_gateway_service_definition_globs().is_empty());
            assert_eq!(
                mac_privacy_protected_dirs(),
                &[
                    "~/Documents",
                    "~/Desktop",
                    "~/Downloads",
                    "~/Library/Mobile Documents"
                ][..]
            );
            assert!(windows_user_program_dirs().is_empty());
            assert!(visual_studio_installer_dirs().is_empty());
            assert_eq!(
                mac_application_dirs(),
                &["/Applications", "~/Applications"][..]
            );
            assert!(flatpak_export_dirs().is_empty());
            assert!(snap_bin_dirs().is_empty());
        } else {
            // The module's POSIX default branch (Linux and every other
            // non-Windows, non-macOS host).
            assert!(homebrew_dirs().is_empty());
            assert_eq!(user_local_bin(), &["~/.local/bin"][..]);
            assert_eq!(rust_tool_dirs(), &["~/.cargo/bin"][..]);
            assert_eq!(
                node_tool_dirs(),
                &["~/.npm-global/bin", "~/.bun/bin", "~/.volta/bin"][..]
            );
            assert_eq!(hermes_vendored_dirs(), &["~/.hermes/bin"][..]);
            assert_eq!(
                machine_marker_files(),
                &[
                    "$XDG_STATE_HOME/nous-research/.machine",
                    "~/.local/state/nous-research/.machine",
                ][..]
            );
            assert_eq!(hermes_home_globs(), &["~/.hermes*"][..]);
            assert_eq!(
                gateway_service_definition_globs(),
                &[
                    "$XDG_CONFIG_HOME/systemd/user/hermes-gateway*.service",
                    "~/.config/systemd/user/hermes-gateway*.service",
                ][..]
            );
            assert_eq!(
                system_gateway_service_definition_globs(),
                &["/etc/systemd/system/hermes-gateway*.service"][..]
            );
            assert!(mac_privacy_protected_dirs().is_empty());
            assert!(windows_user_program_dirs().is_empty());
            assert!(visual_studio_installer_dirs().is_empty());
            assert!(mac_application_dirs().is_empty());
            // Upstream gates these on `sys.platform.startswith("linux")`.
            assert_eq!(flatpak_export_dirs().is_empty(), !cfg!(target_os = "linux"));
            assert_eq!(snap_bin_dirs().is_empty(), !cfg!(target_os = "linux"));
            if cfg!(target_os = "linux") {
                assert_eq!(
                    flatpak_export_dirs(),
                    &[
                        "/var/lib/flatpak/exports/bin",
                        "~/.local/share/flatpak/exports/bin"
                    ][..]
                );
                assert_eq!(snap_bin_dirs(), &["/snap/bin"][..]);
            }
        }
    }
}
