//! Parity oracles for `scripts/ci/catalog_default_plugin_lint.py` @ `a6d60ed`.
//!
//! Upstream source: `tests/ci/test_catalog_default_plugin_rebuild_lint.py` — the
//! `check_default_plugin_venv_rebuild` unit half (the `catalog_validate_pinned_entries.py`
//! end-to-end gate and its GHA escape helpers belong to that module's port).
//! The shared core fixture mirrors upstream core pins @ `a6d60ed` for the packages
//! these cases exercise (`cryptography==50.0.2`, `httpx==0.28.1`, `PyJWT[crypto]==2.15.1`,
//! `aiohttp==3.14.5`, `qrcode==7.4.2`, `silk/pilk==0.2.4`) with pinned Python `3.14.9`.

use hermes_tools::catalog_default_plugin_lint::check_default_plugin_venv_rebuild;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

fn base_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "hermes_catalog_lint_{}_{}",
        std::process::id(),
        tag
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn write_core(root: &Path) {
    std::fs::create_dir_all(root.join("pm")).unwrap();
    std::fs::write(
        root.join("pm").join("lock.json"),
        r#"{"packages": {"python": {"version": "3.14.9+20261021"}}}"#,
    )
    .unwrap();
    std::fs::write(
        root.join("pyproject.toml"),
        "[project]\nname = \"hermes-agent\"\nrequires-python = \">=3.11,<3.15\"\ndependencies = []\n\n[project.optional-dependencies]\nsilk = [\"pilk==0.2.4\"]\ntelegram = [\"python-telegram-bot[webhooks]==22.8\"]\n",
    )
    .unwrap();
    std::fs::write(
        root.join("uv.lock"),
        r#"version = 1
requires-python = ">=3.11, <3.15"
supported-markers = [
    "python_full_version >= '3.14'",
]

[[package]]
name = "hermes-agent"
version = "0.0.0"
source = { editable = "." }
dependencies = [
    { name = "aiohttp" },
    { name = "cryptography" },
    { name = "fastapi" },
    { name = "httpx", extra = ["socks"] },
    { name = "pydantic" },
    { name = "pyjwt", extra = ["crypto"] },
    { name = "qrcode" },
]

[package.optional-dependencies]
silk = [
    { name = "pilk" },
]
telegram = [
    { name = "python-telegram-bot", extra = ["webhooks"] },
]

[[package]]
name = "aiohttp"
version = "3.14.5"
source = { registry = "https://pypi.org/simple" }

[[package]]
name = "cryptography"
version = "50.0.2"
source = { registry = "https://pypi.org/simple" }

[[package]]
name = "fastapi"
version = "0.115.0"
source = { registry = "https://pypi.org/simple" }

[[package]]
name = "httpx"
version = "0.28.1"
source = { registry = "https://pypi.org/simple" }

[[package]]
name = "pydantic"
version = "2.14.1"
source = { registry = "https://pypi.org/simple" }

[[package]]
name = "pyjwt"
version = "2.15.1"
source = { registry = "https://pypi.org/simple" }

[[package]]
name = "qrcode"
version = "7.4.2"
source = { registry = "https://pypi.org/simple" }

[[package]]
name = "pilk"
version = "0.2.4"
source = { registry = "https://pypi.org/simple" }

[[package]]
name = "python-telegram-bot"
version = "22.8"
source = { registry = "https://pypi.org/simple" }
"#,
    )
    .unwrap();
}

fn write_plugin(dir: &Path, pyproject: Option<&str>, manifest: Option<&str>) -> PathBuf {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(
        dir.join("plugin.yaml"),
        manifest.unwrap_or("name: fixture-plugin\n"),
    )
    .unwrap();
    if let Some(toml) = pyproject {
        std::fs::write(dir.join("pyproject.toml"), toml).unwrap();
    }
    dir.to_path_buf()
}

fn core_and_plugin(
    tag: &str,
    pyproject: &str,
) -> (PathBuf, PathBuf, PathBuf) {
    let base = base_dir(tag);
    let core = base.join("core");
    write_core(&core);
    let plugin = write_plugin(&base.join("plugin"), Some(pyproject), None);
    (base, core, plugin)
}

#[test]
fn core_satisfied_mobile_connector_shape_passes_cleanly() {
    let (base, core, plugin) = core_and_plugin(
        "core_mobile",
        "[project]\nname = \"ok-default\"\nversion = \"1.0.0\"\nrequires-python = \">=3.11\"\ndependencies = [\"cryptography>=50,<51\"]\n",
    );
    let result =
        check_default_plugin_venv_rebuild(&plugin, Some(core.as_path()), None, None, None).unwrap();
    assert!(!result.triggers_rebuild);
    assert_eq!(result.unsatisfied_requirements, Vec::<String>::new());
    assert!(!result.pyproject_installs);
    assert_eq!(result.reason, "");
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn core_satisfied_google_shape_passes_cleanly() {
    let (base, core, plugin) = core_and_plugin(
        "core_google",
        "[project]\nname = \"ok-default\"\nversion = \"1.0.0\"\nrequires-python = \">=3.11\"\ndependencies = [\"httpx>=0.27,<1\", \"PyJWT[crypto]>=2.8\", \"cryptography>=50,<51\"]\n",
    );
    let result =
        check_default_plugin_venv_rebuild(&plugin, Some(core.as_path()), None, None, None).unwrap();
    assert!(!result.triggers_rebuild);
    assert_eq!(result.unsatisfied_requirements, Vec::<String>::new());
    assert!(!result.pyproject_installs);
    assert_eq!(result.reason, "");
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn core_satisfied_empty_deps_passes_cleanly() {
    let (base, core, plugin) = core_and_plugin(
        "core_empty",
        "[project]\nname = \"ok-default\"\nversion = \"1.0.0\"\nrequires-python = \">=3.11\"\ndependencies = []\n",
    );
    let result =
        check_default_plugin_venv_rebuild(&plugin, Some(core.as_path()), None, None, None).unwrap();
    assert!(!result.triggers_rebuild);
    assert_eq!(result.unsatisfied_requirements, Vec::<String>::new());
    assert!(!result.pyproject_installs);
    assert_eq!(result.reason, "");
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn unsatisfied_dep_triggers_rebuild_diagnostic() {
    let (base, core, plugin) = core_and_plugin(
        "unsat_langfuse",
        "[project]\nname = \"langfuse-default\"\nversion = \"1.0.0\"\nrequires-python = \">=3.11\"\ndependencies = [\"cryptography>=50,<51\", \"langfuse==4.15.2\"]\n",
    );
    let result =
        check_default_plugin_venv_rebuild(&plugin, Some(core.as_path()), None, None, None).unwrap();
    assert!(result.triggers_rebuild);
    assert_eq!(result.unsatisfied_requirements, vec!["langfuse==4.15.2".to_string()]);
    assert!(!result.pyproject_installs);
    assert!(result.reason.contains("langfuse==4.15.2"));
    assert!(result.guidance.contains("uv-cache"));
    assert!(result.guidance.contains("pyproject.toml"));
    assert!(result.guidance.contains("[build-system]"));
    assert!(result.guidance.contains("httpx"));
    assert!(result.guidance.contains("cryptography"));
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn pyproject_build_system_triggers_rebuild_diagnostic() {
    let (base, core, plugin) = core_and_plugin(
        "build_system",
        "[project]\nname = \"buildable-default\"\nversion = \"1.0.0\"\nrequires-python = \">=3.11\"\ndependencies = [\"cryptography>=50,<51\"]\n[build-system]\nrequires = [\"setuptools\"]\nbuild-backend = \"setuptools.build_meta\"\n",
    );
    let result =
        check_default_plugin_venv_rebuild(&plugin, Some(core.as_path()), None, None, None).unwrap();
    assert!(result.triggers_rebuild);
    assert!(result.pyproject_installs);
    assert_eq!(result.unsatisfied_requirements, Vec::<String>::new());
    assert!(result.reason.contains("[build-system]"));
    assert!(result.guidance.contains("[build-system]"));
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn pyproject_uv_package_true_triggers_rebuild_diagnostic() {
    let (base, core, plugin) = core_and_plugin(
        "uv_package",
        "[project]\nname = \"buildable-default\"\nversion = \"1.0.0\"\nrequires-python = \">=3.11\"\ndependencies = [\"cryptography>=50,<51\"]\n[tool.uv]\npackage = true\n",
    );
    let result =
        check_default_plugin_venv_rebuild(&plugin, Some(core.as_path()), None, None, None).unwrap();
    assert!(result.triggers_rebuild);
    assert!(result.pyproject_installs);
    assert_eq!(result.unsatisfied_requirements, Vec::<String>::new());
    assert!(result.reason.contains("tool.uv.package = true"));
    assert!(result.guidance.contains("[build-system]"));
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn default_messaging_weixin_needs_no_rebuild_on_any_platform() {
    let (base, core, plugin) = core_and_plugin(
        "msg_weixin",
        "[project]\nname = \"messaging-default\"\nversion = \"2.0.0\"\nrequires-python = \">=3.11\"\ndependencies = [\"aiohttp>=3.9,<4\", \"cryptography>=44,<51\"]\n",
    );
    let result =
        check_default_plugin_venv_rebuild(&plugin, Some(core.as_path()), None, None, None).unwrap();
    assert!(!result.triggers_rebuild);
    assert_eq!(result.reason, "");
    assert!(!result.pyproject_installs);
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn default_messaging_qqbot_needs_no_rebuild_on_any_platform() {
    let (base, core, plugin) = core_and_plugin(
        "msg_qqbot",
        "[project]\nname = \"messaging-default\"\nversion = \"2.0.0\"\nrequires-python = \">=3.11\"\ndependencies = [\"aiohttp>=3.14.5,<4\", \"httpx>=0.28.1,<1\", \"qrcode>=7.4.2,<8\"]\n[project.optional-dependencies]\nsilk = [\"pilk>=0.2.4,<0.3\"]\n",
    );
    let result =
        check_default_plugin_venv_rebuild(&plugin, Some(core.as_path()), None, None, None).unwrap();
    assert!(!result.triggers_rebuild);
    assert_eq!(result.reason, "");
    assert!(!result.pyproject_installs);
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn optional_extra_core_does_not_provide_triggers_rebuild_diagnostic() {
    let (base, core, plugin) = core_and_plugin(
        "extra_telegram",
        "[project]\nname = \"extra-default\"\nversion = \"1.0.0\"\nrequires-python = \">=3.11\"\ndependencies = [\"cryptography>=50,<51\"]\n[project.optional-dependencies]\ntelegram = [\"langfuse==4.15.2\"]\n",
    );
    let result =
        check_default_plugin_venv_rebuild(&plugin, Some(core.as_path()), None, None, None).unwrap();
    assert!(result.triggers_rebuild);
    assert!(result.pyproject_installs);
    assert!(result.reason.contains("[project.optional-dependencies]"));
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn windows_only_unsatisfied_dep_is_caught_on_linux_ci() {
    let (base, core, plugin) = core_and_plugin(
        "win_only",
        "[project]\nname = \"win-only\"\nversion = \"1.0.0\"\nrequires-python = \">=3.11\"\ndependencies = [\"win-only-third-party>=1; sys_platform == 'win32'\"]\n",
    );
    let result =
        check_default_plugin_venv_rebuild(&plugin, Some(core.as_path()), None, None, None).unwrap();
    assert!(result.triggers_rebuild);
    assert_eq!(
        result.unsatisfied_requirements,
        vec!["win-only-third-party>=1; sys_platform == 'win32'".to_string()]
    );
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn ci_default_check_uses_real_pinned_python_version_from_lock_json() {
    let (base, core, plugin) = core_and_plugin(
        "pinned_py",
        "[project]\nname = \"win-py314-patch\"\nversion = \"1.0.0\"\nrequires-python = \">=3.11\"\ndependencies = [\"fixturedep>=1; sys_platform == 'win32' and python_full_version >= '3.14.1'\"]\n",
    );
    let platforms = vec!["windows".to_string()];
    let result = check_default_plugin_venv_rebuild(
        &plugin,
        Some(core.as_path()),
        None,
        None,
        Some(platforms.as_slice()),
    )
    .unwrap();
    assert!(result.triggers_rebuild);
    assert_eq!(
        result.unsatisfied_requirements,
        vec!["fixturedep>=1; sys_platform == 'win32' and python_full_version >= '3.14.1'".to_string()]
    );
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn host_env_single_target_path_matches_explicit_env() {
    // `target_env` set (with `base_site_packages` unset) checks one host target
    // instead of the three desktop targets.
    let base = base_dir("host_env");
    let core = base.join("core");
    write_core(&core);
    let plugin = write_plugin(
        &base.join("plugin"),
        Some("[project]\nname = \"win-only\"\nversion = \"1.0.0\"\nrequires-python = \">=3.11\"\ndependencies = [\"win-only-third-party>=1; sys_platform == 'win32'\"]\n"),
        None,
    );
    let mut linux_env = HashMap::new();
    linux_env.insert("implementation_name".to_string(), "cpython".to_string());
    linux_env.insert("implementation_version".to_string(), "3.14.9".to_string());
    linux_env.insert("os_name".to_string(), "posix".to_string());
    linux_env.insert("platform_machine".to_string(), "x86_64".to_string());
    linux_env.insert("platform_python_implementation".to_string(), "CPython".to_string());
    linux_env.insert("platform_release".to_string(), "6.8.0".to_string());
    linux_env.insert("platform_system".to_string(), "Linux".to_string());
    linux_env.insert("platform_version".to_string(), String::new());
    linux_env.insert("python_full_version".to_string(), "3.14.9".to_string());
    linux_env.insert("python_version".to_string(), "3.14".to_string());
    linux_env.insert("sys_platform".to_string(), "linux".to_string());
    let skipped =
        check_default_plugin_venv_rebuild(&plugin, Some(core.as_path()), None, Some(&linux_env), None)
            .unwrap();
    assert!(!skipped.triggers_rebuild);
    let _ = std::fs::remove_dir_all(&base);
}
