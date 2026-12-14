//! Bake the payload's bytecode cache at staging time.
//!
//! PARITY: `scripts/bundles/bytecode.py` @ `a6d60ed` (196 LOC, whole module).
//!
//! A sealed payload ships no `__pycache__`: the runtime redirects bytecode
//! writes to a user-level cache, so every fresh install pays a cold-compile
//! stall on first launch. Baking turns that into a warm read by running the
//! payload's OWN staged interpreter over the payload roots with
//! `--invalidation-mode unchecked-hash`, asserting full coverage, chmodding
//! the pycs owner-writable before packaging, and writing the baked marker.
//!
//! Name divergences (private helpers are `pub` here so integration tests can
//! pin them, same as other ported script modules): `_HPKG_AUDIT` is
//! `HPKG_AUDIT_SCRIPT`, `_interpreter_stdlib` is [`interpreter_stdlib`],
//! `_import_roots` is [`import_roots`], `_uncovered` is [`uncovered`].
//!
//! Behavioral notes:
//! - `verify_hpkg_archive_bytecode` runs the staged interpreter with the
//!   same audit script: magic number, marshal shape, and grammar are the
//!   staged interpreter's, never the host's.
//! - `uncovered` checks pyc presence tag-agnostically (any
//!   `__pycache__/<stem>.*.pyc` counts): the staged tag may differ from the
//!   host's, and only presence is load-bearing for the coverage gate.
//!   Syntax classification still runs under the staged interpreter, matching
//!   upstream's `compile()` gate (deliberately invalid fixtures are counted
//!   and skipped, not failed).
//! - `bake_bytecode` formats a non-root-relative miss (an `archive:member`
//!   entry) with its full display instead of raising on `relative_to`,
//!   so the coverage error itself never masks the miss.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Marker file written into the payload root once the bake seals.
pub const MARKER: &str = ".hermes-baked-pycache";

/// Audit script run by the staged interpreter over one `.hpkg` archive.
///
/// Verbatim port of upstream `_HPKG_AUDIT`: judges every `.py` member by its
/// adjacent `.pyc` (legacy layout `zipimporter` loads directly) — magic
/// number, unchecked-hash flag, unmarshallable code object — and prints
/// `[checked, missing, unparseable]` as JSON.
const HPKG_AUDIT_SCRIPT: &str = r#"import importlib.util, json, marshal, sys, types, zipfile
checked, missing, unparseable = 0, [], 0
with zipfile.ZipFile(sys.argv[1]) as zf:
    names = set(zf.namelist())
    for info in zf.infolist():
        py = info.filename
        if info.is_dir() or not py.endswith('.py'):
            continue
        if py + 'c' in names:
            raw = zf.read(py + 'c')
            try:
                code = marshal.loads(raw[16:])
            except (EOFError, ValueError, TypeError):
                code = None
            if (raw[:4] == importlib.util.MAGIC_NUMBER and int.from_bytes(raw[4:8], 'little') == 1
                    and isinstance(code, types.CodeType)):
                checked += 1
                continue
        else:
            try:
                compile(zf.read(info), py, 'exec')
            except SyntaxError:
                unparseable += 1
                continue
        missing.append(py)
print(json.dumps([checked, missing, unparseable]))
"#;

/// Compile probe for one loose file under the staged interpreter.
///
/// Mirrors upstream's `compile(bytes, path, "exec")`: exit 0 parses, a
/// `SyntaxError` traceback means a deliberately invalid fixture, anything
/// else is a real failure.
const SYNTAX_PROBE: &str = "import sys; compile(open(sys.argv[1], 'rb').read(), sys.argv[1], 'exec')";

/// Result of [`bake_bytecode`]: upstream's `{"modules": n, "marker": str}`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BakeSummary {
    /// Baked `__pycache__/*.pyc` count across all roots.
    pub modules: usize,
    /// Absolute path of the written marker file.
    pub marker: PathBuf,
}

/// Typed bake failures. Messages keep the upstream text so callers matching
/// on `"outside the payload"` or `"missing import root"` keep working.
#[derive(Debug, thiserror::Error)]
pub enum BytecodeError {
    /// Staged interpreter binary is not a file.
    #[error("staged interpreter is missing: {0}")]
    MissingInterpreter(String),
    /// An expected import root is not a directory.
    #[error("missing import root: {0}")]
    MissingImportRoot(String),
    /// Zero or several stdlib candidates beside the staged interpreter.
    #[error("expected exactly one standard library beside {python}, found {found}")]
    AmbiguousStdlib { python: String, found: usize },
    /// The staged stdlib resolves outside the payload (never bake into it).
    #[error("the staged interpreter's standard library is outside the payload: {0}")]
    StdlibOutsidePayload(String),
    /// Zero or several venv site-packages.
    #[error("expected exactly one staged venv site-packages, found {0}")]
    AmbiguousVenvSite(usize),
    /// Zero or several PM runtime site-packages.
    #[error("expected exactly one PM runtime site-packages, found {0}")]
    AmbiguousPmSite(usize),
    /// The hpkg audit child failed (upstream `RuntimeError`).
    #[error("bytecode audit of {archive} failed under {python}: {stderr}")]
    AuditFailed {
        archive: String,
        python: String,
        stderr: String,
    },
    /// The audit child printed non-JSON (never happens upstream; fail closed).
    #[error("bytecode audit output was not JSON: {0}")]
    AuditParse(String),
    /// `compileall` exited non-zero: strict bake, fail the whole bake
    /// (upstream `CalledProcessError`).
    #[error("compileall failed with exit {code}: {stderr}")]
    CompileFailed { code: i32, stderr: String },
    /// Parseable modules with no pyc after the bake (upstream `ValueError`).
    #[error("{count} payload modules have no bytecode pyc ({sample}\u{2026}): a fresh install would cold-compile them every launch")]
    Uncovered { count: usize, sample: String },
    /// A staged-interpreter syntax probe failed unexpectedly.
    #[error("syntax probe failed for {path}: {detail}")]
    SyntaxProbe { path: String, detail: String },
    /// A child outlived its timeout and was killed.
    #[error("bytecode subprocess timed out: {0}")]
    Timeout(String),
    /// Filesystem failure.
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}

/// Run a staged-interpreter child, capturing stdout/stderr with a kill on
/// timeout. Mirrors `working_diff::_run` polling (equivalent of Python's
/// `timeout=`), but keeps stderr: the audit and compileall failures report it.
fn run_captured(
    program: &Path,
    args: &[String],
    timeout: Duration,
    what: &str,
) -> Result<(i32, String, String), BytecodeError> {
    let mut command = Command::new(program);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    let mut child = command.spawn()?;
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(BytecodeError::Timeout(what.to_string()));
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(BytecodeError::Io(e));
            }
        }
    };
    let mut stdout = String::new();
    let mut stderr = String::new();
    if let Some(mut out) = child.stdout.take() {
        use std::io::Read as _;
        let _ = out.read_to_string(&mut stdout);
    }
    if let Some(mut err) = child.stderr.take() {
        use std::io::Read as _;
        let _ = err.read_to_string(&mut stderr);
    }
    Ok((status.code().unwrap_or(-1), stdout, stderr))
}

/// Judge every `.py` member of a `.hpkg` archive by its adjacent `.pyc`
/// under the staged interpreter.
///
/// Returns `(checked, missing_or_invalid_members, unparseable)`.
/// PARITY: `verify_hpkg_archive_bytecode`.
pub fn verify_hpkg_archive_bytecode(
    archive_path: &Path,
    python: &Path,
) -> Result<(usize, Vec<String>, usize), BytecodeError> {
    let args = vec![
        "-I".to_string(),
        "-c".to_string(),
        HPKG_AUDIT_SCRIPT.to_string(),
        archive_path.to_string_lossy().into_owned(),
    ];
    let (code, stdout, stderr) = run_captured(
        python,
        &args,
        Duration::from_secs(10 * 60),
        "hpkg bytecode audit",
    )?;
    if code != 0 {
        let archive = archive_path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| archive_path.to_string_lossy().into_owned());
        return Err(BytecodeError::AuditFailed {
            archive,
            python: python.to_string_lossy().into_owned(),
            stderr: stderr.trim().to_string(),
        });
    }
    let (checked, missing, unparseable): (usize, Vec<String>, usize) =
        serde_json::from_str(stdout.trim())
            .map_err(|e| BytecodeError::AuditParse(e.to_string()))?;
    Ok((checked, missing, unparseable))
}

/// The staged interpreter's own library (`Lib` beside `python.exe`,
/// `lib/python3.N` above `bin/`), found by CPython's landmark `os.py`.
///
/// PARITY: `_interpreter_stdlib`.
pub fn interpreter_stdlib(root: &Path, python: &Path) -> Result<PathBuf, BytecodeError> {
    let home = python.parent().ok_or_else(|| BytecodeError::AmbiguousStdlib {
        python: python.to_string_lossy().into_owned(),
        found: 0,
    })?;
    let mut found: Vec<PathBuf> = Vec::new();
    if home.join("Lib").join("os.py").is_file() {
        found.push(home.join("Lib"));
    }
    if let Some(grandparent) = home.parent() {
        let lib = grandparent.join("lib");
        if lib.is_dir() {
            if let Ok(entries) = fs::read_dir(&lib) {
                let mut cands: Vec<PathBuf> = entries
                    .flatten()
                    .map(|e| e.path())
                    .filter(|p| {
                        p.is_dir()
                            && p.file_name()
                                .map(|n| n.to_string_lossy().starts_with("python3."))
                                .unwrap_or(false)
                            && p.join("os.py").is_file()
                    })
                    .collect();
                cands.sort();
                found.extend(cands);
            }
        }
    }
    if found.len() != 1 {
        return Err(BytecodeError::AmbiguousStdlib {
            python: python.to_string_lossy().into_owned(),
            found: found.len(),
        });
    }
    let lib = found.remove(0);
    // Never write into an interpreter the payload does not ship.
    let lib_resolved = fs::canonicalize(&lib).unwrap_or_else(|_| lib.clone());
    let root_resolved = fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    if !lib_resolved.starts_with(&root_resolved) {
        return Err(BytecodeError::StdlibOutsidePayload(
            lib.to_string_lossy().into_owned(),
        ));
    }
    Ok(lib)
}

/// Site-packages under `<venv>/lib/python*/site-packages` or
/// `<venv>/Lib/site-packages`, in upstream's sorted-then-concatenated order.
fn site_packages(venv: &Path) -> Vec<PathBuf> {
    let mut sites: Vec<PathBuf> = Vec::new();
    let lib = venv.join("lib");
    if lib.is_dir() {
        if let Ok(entries) = fs::read_dir(&lib) {
            let mut cands: Vec<PathBuf> = entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.is_dir()
                        && p.file_name()
                            .map(|n| n.to_string_lossy().starts_with("python"))
                            .unwrap_or(false)
                })
                .map(|p| p.join("site-packages"))
                .filter(|p| p.is_dir())
                .collect();
            cands.sort();
            sites.extend(cands);
        }
    }
    let win = venv.join("Lib").join("site-packages");
    if win.is_dir() {
        sites.push(win);
    }
    sites
}

/// The payload's import roots, in launcher order (repo, venv site, PM),
/// then the stdlib.
///
/// PARITY: `_import_roots`.
pub fn import_roots(root: &Path, python: &Path) -> Result<Vec<PathBuf>, BytecodeError> {
    let mut roots = vec![root.join("hermes-agent")];
    for source_root in [root.join("hermes-agent"), root.join("venv"), root.join("pm-runtime")] {
        if !source_root.is_dir() {
            return Err(BytecodeError::MissingImportRoot(
                source_root.to_string_lossy().into_owned(),
            ));
        }
    }
    let sites = site_packages(&root.join("venv"));
    if sites.len() != 1 {
        return Err(BytecodeError::AmbiguousVenvSite(sites.len()));
    }
    roots.push(sites.into_iter().next().expect("exactly one"));
    let pm_sites = site_packages(&root.join("pm-runtime"));
    if pm_sites.len() != 1 {
        return Err(BytecodeError::AmbiguousPmSite(pm_sites.len()));
    }
    roots.push(pm_sites.into_iter().next().expect("exactly one"));
    roots.push(interpreter_stdlib(root, python)?);
    Ok(roots)
}

/// True when any `__pycache__/<stem>.*.pyc` sits beside *source*.
fn has_baked_pyc(source: &Path) -> bool {
    let Some(stem) = source.file_stem().map(|s| s.to_string_lossy().into_owned()) else {
        return false;
    };
    let cache = source.parent().unwrap_or(Path::new("")).join("__pycache__");
    let Ok(entries) = fs::read_dir(&cache) else {
        return false;
    };
    entries.flatten().any(|e| {
        let name = e.file_name().to_string_lossy().into_owned();
        e.path().is_file() && name.starts_with(&format!("{stem}.")) && name.ends_with(".pyc")
    })
}

/// Collect `*.py` files under *root*, skipping symlinks and `__pycache__`.
fn collect_py_files(root: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_symlink() {
            continue;
        }
        if path.is_dir() {
            collect_py_files(&path, out);
        } else if path.is_file()
            && path.extension().map(|e| e == "py").unwrap_or(false)
            && !path
                .components()
                .any(|c| c.as_os_str() == "__pycache__")
        {
            out.push(path);
        }
    }
}

/// Parseable `.py` files without a pyc (loose files and `*.hpkg`
/// archives), plus the unparseable-skip count.
///
/// PARITY: `_uncovered`.
pub fn uncovered(root: &Path, python: &Path) -> Result<(Vec<PathBuf>, usize), BytecodeError> {
    let mut missing: Vec<PathBuf> = Vec::new();
    let mut unparseable = 0usize;
    let mut sources: Vec<PathBuf> = Vec::new();
    if root.is_dir() {
        collect_py_files(root, &mut sources);
        sources.sort();
    }
    for path in sources {
        if has_baked_pyc(&path) {
            continue;
        }
        let args = vec![
            "-I".to_string(),
            "-c".to_string(),
            SYNTAX_PROBE.to_string(),
            path.to_string_lossy().into_owned(),
        ];
        let (code, _, stderr) =
            run_captured(python, &args, Duration::from_secs(60), "syntax probe")?;
        if code == 0 {
            missing.push(path);
        } else if stderr.contains("SyntaxError") {
            // Deliberately invalid test fixtures ship in the snapshot; they
            // can never be imported, so no pyc is expected.
            unparseable += 1;
        } else {
            return Err(BytecodeError::SyntaxProbe {
                path: path.to_string_lossy().into_owned(),
                detail: format!("exit {code}: {}", stderr.trim()),
            });
        }
    }
    if root.is_dir() {
        let mut archives: Vec<PathBuf> = fs::read_dir(root)
            .map(|rd| {
                rd.flatten()
                    .map(|e| e.path())
                    .filter(|p| {
                        p.is_file() && p.extension().map(|e| e == "hpkg").unwrap_or(false)
                    })
                    .collect()
            })
            .unwrap_or_default();
        archives.sort();
        for archive in archives {
            let (_checked, archive_missing, archive_unparseable) =
                verify_hpkg_archive_bytecode(&archive, python)?;
            unparseable += archive_unparseable;
            missing.extend(
                archive_missing
                    .into_iter()
                    .map(|member| PathBuf::from(format!("{}:{member}", archive.display()))),
            );
        }
    }
    Ok((missing, unparseable))
}

/// Count baked `__pycache__/*.pyc` files under one root.
fn count_pycs(source_root: &Path) -> usize {
    fn visit(dir: &Path, count: &mut usize) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_symlink() {
                continue;
            }
            if path.is_dir() {
                visit(&path, count);
            } else if path.is_file()
                && path.extension().map(|e| e == "pyc").unwrap_or(false)
                && path
                    .parent()
                    .and_then(|p| p.file_name())
                    .map(|n| n == "__pycache__")
                    .unwrap_or(false)
            {
                *count += 1;
            }
        }
    }
    let mut count = 0;
    visit(source_root, &mut count);
    count
}

/// Chmod every baked pyc owner-writable (0o644) before packaging.
///
/// Squirrel.Mac's ShipIt clears the quarantine attribute off every file in
/// the .app and aborts the whole update with EACCES on any read-only one
/// (#138659); on Windows a read-only pyc stopped the next prepare's rmtree
/// (#137717). Default imports still leave these pycs alone: unchecked-hash
/// never revalidates and asserted coverage leaves no cache miss to write.
fn chmod_pycs_owner_writable(source_root: &Path) -> std::io::Result<()> {
    fn visit(dir: &Path) -> std::io::Result<()> {
        for entry in fs::read_dir(dir)?.flatten() {
            let path = entry.path();
            if path.is_symlink() {
                continue;
            }
            if path.is_dir() {
                visit(&path)?;
            } else if path.is_file()
                && path
                    .parent()
                    .and_then(|p| p.file_name())
                    .map(|n| n == "__pycache__")
                    .unwrap_or(false)
                && path.extension().map(|e| e == "pyc").unwrap_or(false)
            {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    fs::set_permissions(&path, fs::Permissions::from_mode(0o644))?;
                }
                #[cfg(not(unix))]
                {
                    let mut perms = fs::metadata(&path)?.permissions();
                    perms.set_readonly(false);
                    fs::set_permissions(&path, perms)?;
                }
            }
        }
        Ok(())
    }
    // Missing roots cannot happen (import_roots checked), but a vanished
    // tree between bake and chmod must not mask the baked count.
    if source_root.is_dir() {
        visit(source_root)?;
    }
    Ok(())
}

/// Compile every payload module with the staged interpreter and seal the
/// caches owner-writable. *root* is the payload root; *python* MUST be the
/// payload's own staged interpreter binary.
///
/// PARITY: `bake_bytecode`.
pub fn bake_bytecode(root: &Path, python: &Path) -> Result<BakeSummary, BytecodeError> {
    let root = if root.is_absolute() {
        root.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(root))
            .unwrap_or_else(|_| root.to_path_buf())
    };
    let root = fs::canonicalize(&root).unwrap_or(root);
    // Upstream keeps the unresolved absolute path for home derivation and
    // the resolved one for the actual runs; keep both like it does.
    let staged = if python.is_absolute() {
        python.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(python))
            .unwrap_or_else(|_| python.to_path_buf())
    };
    let resolved = fs::canonicalize(&staged).unwrap_or_else(|_| staged.clone());
    if !resolved.is_file() {
        return Err(BytecodeError::MissingInterpreter(
            resolved.to_string_lossy().into_owned(),
        ));
    }
    let roots = import_roots(&root, &staged)?;
    let mut total = 0usize;
    for source_root in &roots {
        // -f: compileall keeps a timestamp pyc whose mtime still matches
        // (uv's, the build's own imports'), and those ship stale once
        // packaging moves the sources' mtimes.
        let args = vec![
            "-I".to_string(),
            "-m".to_string(),
            "compileall".to_string(),
            "-q".to_string(),
            "-f".to_string(),
            "--invalidation-mode".to_string(),
            "unchecked-hash".to_string(),
            source_root.to_string_lossy().into_owned(),
        ];
        let (code, _, stderr) = run_captured(
            &resolved,
            &args,
            Duration::from_secs(30 * 60),
            "compileall",
        )?;
        if code != 0 {
            return Err(BytecodeError::CompileFailed {
                code,
                stderr: stderr.trim().to_string(),
            });
        }
        let (missing, _unparseable) = uncovered(source_root, &resolved)?;
        if !missing.is_empty() {
            let sample = missing
                .iter()
                .take(5)
                .map(|m| {
                    m.strip_prefix(&root)
                        .map(|r| r.to_string_lossy().into_owned())
                        .unwrap_or_else(|_| m.to_string_lossy().into_owned())
                })
                .collect::<Vec<_>>()
                .join(", ");
            return Err(BytecodeError::Uncovered {
                count: missing.len(),
                sample,
            });
        }
        total += count_pycs(source_root);
    }
    for source_root in &roots {
        chmod_pycs_owner_writable(source_root)?;
    }
    fs::write(root.join(MARKER), "unchecked-hash\n")?;
    Ok(BakeSummary {
        modules: total,
        marker: root.join(MARKER),
    })
}
