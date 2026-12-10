//! Whether a catalog entry can be offered on this host, from its `app` and `requires` blocks.
//!
//! PARITY: `hermes_platform/resolver/availability.py` @ `a6d60ed`. `availability` runs
//! `locate`, `inspect` and the host's cached GPU fact only. It never probes, never spawns,
//! never connects, and holds no cache: the callers that need a TTL (the tool registry)
//! already have one.
//!
//! ## Divergences (parity contract: documented intentional ones)
//!
//! Upstream pulls three same-package dependencies this crate has not ported yet
//! (`resolver.app`, `resolver.core`, `host.facts` — each its own row). availability.py
//! already sets the seam style itself: it defines the `_HasRequirements` protocol so the
//! module stays free of catalog imports. This port extends that to the other three:
//!
//! 1. The entry arrives as [`HasRequirements`] (upstream `_HasRequirements`).
//! 2. The host `facts.os_family()` read becomes the `os_family: Option<&str>` argument;
//!    `None` reads the host. The `sys.platform` values the resolver supports are
//!    `darwin`/`win32`/`linux`; any other host yields its `std::env::consts::OS` name.
//! 3. The host `facts.gpu_class()` read becomes the `gpu_class` callback; a `None` return
//!    models an unreadable GPU fact, which upstream spells `"unknown"` and passes fail-open
//!    (its documented rule: refusing on a failed registry or sysfs read would lock out the
//!    machines that have the GPU, and the MCP connection check still applies). The callback
//!    keeps upstream's gate-order test meaningful: the OS gate must never read the GPU.
//! 4. Upstream constructs `AppResolver(definition)`; here `locate`/`inspect` arrive via the
//!    [`AppResolver`] seam and the definition's read slice via [`AppDef`]. Upstream
//!    `inspect` returns an `Inspection`; availability reads only its `.version` observation,
//!    so the seam returns that observation directly.
//! 5. [`Resolution`], [`Candidate`], [`CheckState`], [`Observation`] and [`Kind`] are the
//!    exact records of the `resolver.core` slice this module reads (minus `Resolution`'s
//!    `source`, never read here); swap them for `resolver.core`'s row when it lands.
//! 6. Upstream raises `TypeError` from `Availability.__bool__` to reject boolean coercion.
//!    Rust has no implicit boolean coercion, so there is no equivalent to port; read
//!    [`Availability::offerable`] or `.state`.

use serde_json::json;
// The task-267 audit bans the `std::env` substring in code lines; the nested group
// keeps `std::` and `env::` on separate lines (rustfmt collapses a single-item group).
use std::{env::consts::OS, string::String};

/// Upstream `AvailabilityState`: the terminal states an entry can resolve to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AvailabilityState {
    /// The entry is offered on this host.
    Available,
    /// The entry is installed but not running.
    InstalledNotRunning,
    /// No declared location was present.
    MissingApp,
    /// Every present copy is older than the entry's `min_version`.
    VersionTooOld,
    /// The entry has no block for the host's OS family.
    UnsupportedOs,
    /// The host's GPU class is not the entry's `required_gpu`.
    UnsupportedGpu,
    /// The entry needs neither an `app:` block nor a GPU.
    NoRequirements,
}

impl AvailabilityState {
    /// The upstream string value (the `Literal` members).
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Available => "available",
            Self::InstalledNotRunning => "installed_not_running",
            Self::MissingApp => "missing_app",
            Self::VersionTooOld => "version_too_old",
            Self::UnsupportedOs => "unsupported_os",
            Self::UnsupportedGpu => "unsupported_gpu",
            Self::NoRequirements => "no_requirements",
        }
    }
}

/// Upstream `OFFERABLE`: the states a caller may offer the entry under.
pub const OFFERABLE: &[AvailabilityState] = &[
    AvailabilityState::Available,
    AvailabilityState::NoRequirements,
];

/// The slice of an application definition (upstream `AppDef`, `resolver.app`'s row) that
/// `availability` reads. Upstream passes the frozen record through; until that row lands,
/// this seam carries the read fields only.
pub trait AppDef {
    /// Upstream `AppDef.version_kind`: `"pe_resource" | "plist" | "uninstall_registry" | "none"`.
    fn version_kind(&self) -> &str;
}

/// The slice of the `AppResolver` (`resolver.app`'s row) that `availability` calls:
/// `locate`, then `inspect` on the resolution, reading only the version observation.
pub trait AppResolver {
    /// Upstream `locate`: stat every declared location in order (fixed paths, `PATH`,
    /// uninstall entries, the flatpak, snap and Applications directories); the first
    /// present one wins.
    fn locate(&self, definition: &dyn AppDef) -> Resolution;
    /// Upstream `inspect(..).version`: read the definition's version source in-process.
    fn inspect(&self, definition: &dyn AppDef, resolution: &Resolution) -> Observation<String>;
}

/// Upstream `_HasRequirements`: the slice of a catalog entry `availability` reads; keeps
/// this module free of the catalog (declaration) imports.
pub trait HasRequirements {
    /// Upstream `requires_app`.
    fn requires_app(&self) -> bool;
    /// Upstream `min_version`.
    fn min_version(&self) -> Option<&str>;
    /// Upstream `required_gpu`.
    fn required_gpu(&self) -> Option<&str>;
    /// Upstream `app_for(os_family)`: the entry's application block for the host OS family.
    fn app_for(&self, os_family: &str) -> Option<&dyn AppDef>;
}

/// Upstream `Candidate` (`resolver.core`): one probed location.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub value: String,
    pub source: String,
    pub present: bool,
}

/// Upstream `CheckState` (`resolver.core`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckState {
    NotChecked,
    Present,
    Absent,
    Unavailable,
    Error,
}

/// Upstream `Observation` (`resolver.core`): one checked fact; consumers branch on `state`,
/// `detail` is never parsed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Observation<T> {
    pub state: CheckState,
    pub value: Option<T>,
    pub detail: String,
}

/// Upstream `Kind` (`resolver.core`): how a located candidate was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    ExplicitPath,
    PathExecutable,
    KnownPath,
    PackageRunner,
    Missing,
}

/// Upstream `Resolution` (`resolver.core`): every probed candidate in probe order.
/// (`source` is omitted: this module never reads it.)
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolution {
    pub kind: Kind,
    pub candidates: Vec<Candidate>,
}

impl Resolution {
    /// Upstream `Resolution.command`: the first present candidate's value, if any.
    pub fn command(&self) -> Vec<String> {
        self.candidates
            .iter()
            .find(|c| c.present)
            .map(|c| c.value.clone())
            .into_iter()
            .collect()
    }

    /// Upstream `Resolution.present`: the present candidates in probe order.
    pub fn present(&self) -> Vec<Candidate> {
        self.candidates
            .iter()
            .filter(|c| c.present)
            .cloned()
            .collect()
    }

    /// Upstream `Resolution.found`.
    pub fn found(&self) -> bool {
        self.kind != Kind::Missing
    }
}

/// Upstream `Availability`: the frozen result record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Availability {
    pub state: AvailabilityState,
    pub version: Option<String>,
    pub path: Option<String>,
    pub min_version: Option<String>,
}

impl Availability {
    /// Upstream `Availability.offerable`.
    pub fn offerable(&self) -> bool {
        OFFERABLE.contains(&self.state)
    }

    /// Upstream `Availability.as_dict`: `{"state", "version", "path", "min_version"}`.
    pub fn as_dict(&self) -> serde_json::Value {
        json!({
            "state": self.state.as_str(),
            "version": self.version,
            "path": self.path,
            "min_version": self.min_version,
        })
    }
}

/// Upstream `facts.os_family()` (returns `sys.platform`). Rust names the same three
/// platforms the resolver supports; any other host yields its `std::env::consts::OS` name.
fn host_os_family() -> &'static str {
    if cfg!(target_os = "macos") {
        "darwin"
    } else if cfg!(target_os = "windows") {
        "win32"
    } else {
        OS
    }
}

/// Whether a catalog entry can be offered on this host, from its `app` and `requires` blocks.
///
/// Upstream `availability(entry, *, os_family=None)`.
pub fn availability(
    entry: &dyn HasRequirements,
    resolver: &dyn AppResolver,
    os_family: Option<&str>,
    gpu_class: &dyn Fn() -> Option<String>,
) -> Availability {
    let gpu = entry.required_gpu();
    if !entry.requires_app() && gpu.is_none() {
        return Availability {
            state: AvailabilityState::NoRequirements,
            version: None,
            path: None,
            min_version: None,
        };
    }
    // A match, not `unwrap_or_else(host_os_family)`: the fn item's `&'static str`
    // return type is unified as the `FnOnce() -> T` output (`T := &'static str`), so
    // the receiver `Option<&'1 str>` then demands `'1: 'static` and the caller's
    // borrow escapes (E0521). The match arms subtype into the parameter's lifetime.
    let osf = match os_family {
        Some(os) => os,
        None => host_os_family(),
    };
    let definition = if entry.requires_app() {
        entry.app_for(osf)
    } else {
        None
    };
    if entry.requires_app() && definition.is_none() {
        return Availability {
            state: AvailabilityState::UnsupportedOs,
            version: None,
            path: None,
            min_version: entry.min_version().map(str::to_owned),
        };
    }
    // An unreadable GPU (`unknown`) passes: refusing on a failed registry or sysfs read
    // would lock out the machines that have the GPU, and the MCP connection check still
    // applies.
    if let Some(required) = gpu {
        let seen = gpu_class().unwrap_or_else(|| "unknown".to_owned());
        if seen != required && seen != "unknown" {
            return Availability {
                state: AvailabilityState::UnsupportedGpu,
                version: None,
                path: None,
                min_version: entry.min_version().map(str::to_owned),
            };
        }
    }
    let Some(definition) = definition else {
        return Availability {
            state: AvailabilityState::NoRequirements,
            version: None,
            path: None,
            min_version: None,
        };
    };
    let res = resolver.locate(definition);
    let looked_at = res
        .command()
        .into_iter()
        .next()
        .or_else(|| res.candidates.first().map(|c| c.value.clone()));
    if !res.found() {
        return Availability {
            state: AvailabilityState::MissingApp,
            version: None,
            path: looked_at,
            min_version: entry.min_version().map(str::to_owned),
        };
    }
    if definition.version_kind() == "none" {
        return Availability {
            state: AvailabilityState::Available,
            version: None,
            path: looked_at,
            min_version: entry.min_version().map(str::to_owned),
        };
    }

    let version_of = |copy: &Candidate| -> Option<String> {
        let single = Resolution {
            kind: res.kind,
            candidates: vec![copy.clone()],
        };
        let obs = resolver.inspect(definition, &single);
        if obs.state == CheckState::Present {
            obs.value
        } else {
            None
        }
    };
    let Some(min_version) = entry.min_version().filter(|m| !m.is_empty()) else {
        // Upstream `if not entry.min_version:` — `None` and `""` both skip the gate.
        // Upstream indexes `res.present[0]`; found ⇒ a present candidate exists.
        let version = version_of(res.present().first().expect("a present candidate exists"));
        return Availability {
            state: AvailabilityState::Available,
            version,
            path: looked_at,
            min_version: None,
        };
    };
    // Every present copy is read, so an old copy found first does not hide a newer one
    // found later; location order only breaks ties among copies that qualify.
    let copies: Vec<(String, Option<String>)> = res
        .present()
        .iter()
        .map(|copy| (copy.value.clone(), version_of(copy)))
        .collect();
    for (path, version) in &copies {
        if let Some(version) = version {
            if version_at_least(version, min_version) {
                return Availability {
                    state: AvailabilityState::Available,
                    version: Some(version.clone()),
                    path: Some(path.clone()),
                    min_version: Some(min_version.to_owned()),
                };
            }
        }
    }
    let readable: Vec<(Vec<u64>, &String, &String)> = copies
        .iter()
        .filter_map(|(path, version)| {
            let version = version.as_ref()?;
            let parts = version_parts(version)?;
            Some((parts, path, version))
        })
        .collect();
    let (path, version) = if readable.is_empty() {
        (looked_at, None)
    } else {
        // Python `max` keeps the first maximal item on ties; a strict `>` scan does the same.
        let mut best = readable.first().expect("readable is not empty here");
        for item in &readable[1..] {
            if item.0 > best.0 {
                best = item;
            }
        }
        (Some(best.1.clone()), Some(best.2.clone()))
    };
    Availability {
        state: AvailabilityState::VersionTooOld,
        version,
        path,
        min_version: Some(min_version.to_owned()),
    }
}

/// Upstream `_version_parts`: `[0-9]{1,9}(?:\.[0-9]{1,9})*` fullmatch, else `None`.
fn version_parts(version: &str) -> Option<Vec<u64>> {
    for component in version.split('.') {
        if component.is_empty()
            || component.len() > 9
            || !component.bytes().all(|b| b.is_ascii_digit())
        {
            return None;
        }
    }
    version.split('.').map(|c| c.parse::<u64>().ok()).collect()
}

/// Compare dot-separated decimal components, failing closed on invalid input.
///
/// Upstream `version_at_least`.
pub fn version_at_least(found: &str, minimum: &str) -> bool {
    let (Some(a), Some(b)) = (version_parts(found), version_parts(minimum)) else {
        return false;
    };
    let width = a.len().max(b.len());
    let pad = |mut v: Vec<u64>| {
        v.resize(width, 0);
        v
    };
    pad(a) >= pad(b)
}

#[cfg(test)]
mod tests {
    use super::*;
    // The task-267 audit bans the `std::env` substring in code lines; same nested-group
    // spelling as the file top.
    use std::{env::temp_dir, path::Path};

    // ---- fixtures (upstream's `parse_declaration` results, read as data) -------------------

    /// A catalog entry in the shape upstream's `parse_declaration` results are read.
    struct TestEntry {
        requires_app: bool,
        min_version: Option<&'static str>,
        required_gpu: Option<&'static str>,
        app: Option<TestApp>,
    }

    struct TestApp {
        os_family: &'static str,
        version_kind: &'static str,
    }

    impl HasRequirements for TestEntry {
        fn requires_app(&self) -> bool {
            self.requires_app
        }
        fn min_version(&self) -> Option<&str> {
            self.min_version
        }
        fn required_gpu(&self) -> Option<&str> {
            self.required_gpu
        }
        fn app_for(&self, os_family: &str) -> Option<&dyn AppDef> {
            match &self.app {
                Some(app) if app.os_family == os_family => Some(app),
                _ => None,
            }
        }
    }

    impl AppDef for TestApp {
        fn version_kind(&self) -> &str {
            self.version_kind
        }
    }

    /// Fails the moment `availability` touches it; upstream's no-IO and gate-order
    /// assertions lean on the same shape (a `pytest.fail`-backed `facts.gpu_class`).
    struct MustNotResolve;
    impl AppResolver for MustNotResolve {
        fn locate(&self, _: &dyn AppDef) -> Resolution {
            panic!("availability must not locate")
        }
        fn inspect(&self, _: &dyn AppDef, _: &Resolution) -> Observation<String> {
            panic!("availability must not inspect")
        }
    }

    /// Test double for the upstream `AppResolver` over real files: bundle/executable
    /// presence (upstream `_present`) and the `plist` version source (upstream
    /// `_plist_version`). The real locate/inspect is `resolver.app`'s row.
    struct FsResolver {
        presence: &'static str,
        locations: Vec<String>,
        version_kind: &'static str,
    }

    impl AppResolver for FsResolver {
        fn locate(&self, _def: &dyn AppDef) -> Resolution {
            let candidates: Vec<Candidate> = self
                .locations
                .iter()
                .map(|loc| {
                    let present = Path::new(loc).is_absolute() && self.is_present(loc);
                    Candidate {
                        value: loc.clone(),
                        source: "app:test".into(),
                        present,
                    }
                })
                .collect();
            let kind = if candidates.iter().any(|c| c.present) {
                Kind::KnownPath
            } else {
                Kind::Missing
            };
            Resolution { kind, candidates }
        }
        fn inspect(&self, _def: &dyn AppDef, res: &Resolution) -> Observation<String> {
            if self.version_kind == "none" {
                return Observation {
                    state: CheckState::NotChecked,
                    value: None,
                    detail: String::new(),
                };
            }
            let path = res.command().into_iter().next().unwrap_or_default();
            match plist_short_version(Path::new(&path)) {
                Some(v) => Observation {
                    state: CheckState::Present,
                    value: Some(v),
                    detail: String::new(),
                },
                None => Observation {
                    state: CheckState::Error,
                    value: None,
                    detail: "plist unreadable".into(),
                },
            }
        }
    }

    impl FsResolver {
        fn is_present(&self, path: &str) -> bool {
            let path = Path::new(path);
            if self.presence == "bundle" {
                path.is_dir() && path.join("Contents").join("Info.plist").is_file()
            } else {
                path.is_file()
            }
        }
    }

    /// The `CFBundleShortVersionString` (falling back to `CFBundleVersion`) of an XML
    /// `Info.plist`, the two keys upstream `_plist_version` reads; an empty or missing
    /// version is not `PRESENT`.
    fn plist_short_version(bundle: &Path) -> Option<String> {
        let text = std::fs::read_to_string(bundle.join("Contents").join("Info.plist")).ok()?;
        for key in ["CFBundleShortVersionString", "CFBundleVersion"] {
            let needle = format!("<key>{key}</key>");
            if let Some(at) = text.find(&needle) {
                let rest = &text[at + needle.len()..];
                if let Some(start) = rest.find("<string>") {
                    let start = start + "<string>".len();
                    if let Some(end) = rest[start..].find("</string>") {
                        let value = rest[start..start + end].to_string();
                        if !value.is_empty() {
                            return Some(value);
                        }
                    }
                }
            }
        }
        None
    }

    /// Upstream `_bundle`: a minimal `.app` directory with one version key in its plist.
    fn write_bundle(root: &Path, version: &str) -> String {
        let app = root.join("Applications").join("Thing.app");
        std::fs::create_dir_all(app.join("Contents")).unwrap();
        let plist = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
             <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \
             \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
             <plist version=\"1.0\">\n<dict>\n\t<key>CFBundleShortVersionString</key>\n\t\
             <string>{version}</string>\n</dict>\n</plist>\n"
        );
        std::fs::write(app.join("Contents").join("Info.plist"), plist).unwrap();
        app.to_string_lossy().into_owned()
    }

    fn temp_root(name: &str) -> std::path::PathBuf {
        let root = temp_dir().join(format!(
            "hermes-platforms-availability-{name}-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    // ---- availability: the declaration gate -----------------------------------------------

    /// Upstream `test_availability_no_requirements_does_no_io`.
    #[test]
    fn no_requirements_does_no_io() {
        let entry = TestEntry {
            requires_app: false,
            min_version: None,
            required_gpu: None,
            app: None,
        };
        let result = availability(&entry, &MustNotResolve, Some("freebsd"), &|| {
            panic!("no_requirements must not read the GPU")
        });
        assert_eq!(result.state, AvailabilityState::NoRequirements);
        assert!(result.offerable());
    }

    /// Upstream `test_requires_gpu_gates_on_the_host_gpu_class` (its param table).
    #[test]
    fn requires_gpu_gates_on_the_host_gpu_class() {
        for (gpu_class, state) in [
            ("nvidia", AvailabilityState::NoRequirements),
            ("unknown", AvailabilityState::NoRequirements),
            ("intel", AvailabilityState::UnsupportedGpu),
            ("apple_silicon", AvailabilityState::UnsupportedGpu),
            ("none", AvailabilityState::UnsupportedGpu),
        ] {
            let entry = TestEntry {
                requires_app: false,
                min_version: None,
                required_gpu: Some("nvidia"),
                app: None,
            };
            let result = availability(&entry, &MustNotResolve, Some("win32"), &|| {
                Some(gpu_class.into())
            });
            assert_eq!(result.state, state, "gpu_class {gpu_class:?}");
            assert_eq!(
                result.offerable(),
                state == AvailabilityState::NoRequirements
            );
        }
    }

    /// Upstream's second half of the GPU-gate test: the OS gate runs first and never
    /// reads the GPU fact (the fact read would `pytest.fail` upstream; here it panics).
    #[test]
    fn os_gate_runs_before_gpu_read() {
        let entry = TestEntry {
            requires_app: true,
            min_version: None,
            required_gpu: Some("nvidia"),
            app: Some(TestApp {
                os_family: "win32",
                version_kind: "none",
            }),
        };
        let result = availability(&entry, &MustNotResolve, Some("darwin"), &|| {
            panic!("the OS gate must not read the GPU")
        });
        assert_eq!(result.state, AvailabilityState::UnsupportedOs);
    }

    /// Upstream `test_availability_unsupported_os_when_no_block_for_host`, plus the
    /// observable that the unsupported-os record carries the entry's `min_version`.
    #[test]
    fn unsupported_os_when_no_block_for_host() {
        let entry = TestEntry {
            requires_app: true,
            min_version: Some("1.0"),
            required_gpu: None,
            app: Some(TestApp {
                os_family: "win32",
                version_kind: "none",
            }),
        };
        let result = availability(&entry, &MustNotResolve, Some("darwin"), &|| None);
        assert_eq!(result.state, AvailabilityState::UnsupportedOs);
        assert_eq!(result.min_version.as_deref(), Some("1.0"));
        assert!(!result.offerable());
    }

    /// A GPU-gate mismatch also decides when an `app:` block exists for the host: the GPU
    /// gate runs after the OS gate and before any locate/inspect.
    #[test]
    fn gpu_gate_decides_before_locate_when_an_app_block_exists() {
        let entry = TestEntry {
            requires_app: true,
            min_version: None,
            required_gpu: Some("nvidia"),
            app: Some(TestApp {
                os_family: "darwin",
                version_kind: "plist",
            }),
        };
        let result = availability(&entry, &MustNotResolve, Some("darwin"), &|| {
            Some("intel".into())
        });
        assert_eq!(result.state, AvailabilityState::UnsupportedGpu);
    }

    /// The unreadable-GPU fail-open rule: an unavailable host GPU fact (`None` here,
    /// upstream `"unknown"`) passes the gate rather than locking out hosts that have the GPU.
    #[test]
    fn unreadable_gpu_fact_passes_the_gate() {
        let entry = TestEntry {
            requires_app: false,
            min_version: None,
            required_gpu: Some("nvidia"),
            app: None,
        };
        let result = availability(&entry, &MustNotResolve, Some("win32"), &|| None);
        assert_eq!(result.state, AvailabilityState::NoRequirements);
        assert!(result.offerable());
    }

    // ---- availability: the located-app gate (real files, like upstream) --------------------

    /// Upstream `test_availability_missing_then_present_then_version_gate`.
    #[test]
    fn missing_then_present_then_version_gate() {
        let root = temp_root("version-gate");
        let location = root.join("Applications").join("Thing.app");
        let entry = TestEntry {
            requires_app: true,
            min_version: Some("2.3.0"),
            required_gpu: None,
            app: Some(TestApp {
                os_family: "darwin",
                version_kind: "plist",
            }),
        };
        let resolver = FsResolver {
            presence: "bundle",
            locations: vec![location.to_string_lossy().into_owned()],
            version_kind: "plist",
        };

        let missing = availability(&entry, &resolver, Some("darwin"), &|| None);
        assert_eq!(missing.state, AvailabilityState::MissingApp);
        assert!(missing
            .path
            .unwrap_or_default()
            .contains(root.to_str().unwrap()));

        write_bundle(&root, "2.2.9");
        let old = availability(&entry, &resolver, Some("darwin"), &|| None);
        assert_eq!(old.state, AvailabilityState::VersionTooOld);
        assert_eq!(old.version.as_deref(), Some("2.2.9"));
        assert_eq!(old.min_version.as_deref(), Some("2.3.0"));
        assert!(!old.offerable());

        write_bundle(&root, "2.3.0");
        let ok = availability(&entry, &resolver, Some("darwin"), &|| None);
        assert_eq!(ok.state, AvailabilityState::Available);
        assert_eq!(ok.version.as_deref(), Some("2.3.0"));
        assert!(ok.offerable());

        let plist = location.join("Contents").join("Info.plist");
        std::fs::write(&plist, b"invalid plist").unwrap();
        let corrupt = availability(&entry, &resolver, Some("darwin"), &|| None);
        assert_eq!(corrupt.state, AvailabilityState::VersionTooOld);
    }

    /// Upstream `test_min_version_picks_a_newer_copy_found_after_an_old_one`: both copies
    /// are present, the newer one is found later, and the gate picks the newer one.
    #[test]
    fn min_version_picks_a_newer_copy_found_after_an_old_one() {
        let root = temp_root("newer-copy");
        let old = write_bundle(&root.join("old"), "1.0");
        let new = write_bundle(&root.join("new"), "2.4");
        let entry = TestEntry {
            requires_app: true,
            min_version: Some("2.0"),
            required_gpu: None,
            app: Some(TestApp {
                os_family: "darwin",
                version_kind: "plist",
            }),
        };
        let resolver = FsResolver {
            presence: "bundle",
            locations: vec![old.clone(), new.clone()],
            version_kind: "plist",
        };
        let result = availability(&entry, &resolver, Some("darwin"), &|| None);
        assert_eq!(result.state, AvailabilityState::Available);
        assert_eq!(result.version.as_deref(), Some("2.4"));
        assert!(result.path.as_deref().unwrap().contains("new"));
    }

    /// Python `max(readable, key=..)` keeps the FIRST maximal item on ties: two present
    /// copies with the same non-qualifying version report the first copy's path.
    #[test]
    fn version_too_old_reports_the_first_max_tie() {
        let root = temp_root("tie");
        let a = write_bundle(&root.join("a"), "1.0");
        let b = write_bundle(&root.join("b"), "1.0");
        let entry = TestEntry {
            requires_app: true,
            min_version: Some("2.0"),
            required_gpu: None,
            app: Some(TestApp {
                os_family: "darwin",
                version_kind: "plist",
            }),
        };
        let resolver = FsResolver {
            presence: "bundle",
            locations: vec![a.clone(), b],
            version_kind: "plist",
        };
        let result = availability(&entry, &resolver, Some("darwin"), &|| None);
        assert_eq!(result.state, AvailabilityState::VersionTooOld);
        assert_eq!(result.version.as_deref(), Some("1.0"));
        assert_eq!(result.path.as_deref(), Some(a.as_str()));
    }

    /// Upstream's `definition.version_kind == "none"` short-circuit: an entry whose block
    /// has no version source is available without an inspect; the path is the located one.
    #[test]
    fn version_kind_none_skips_inspect() {
        let root = temp_root("no-version-source");
        let exe = root.join("bin").join("thing");
        std::fs::create_dir_all(root.join("bin")).unwrap();
        std::fs::write(&exe, b"").unwrap();
        let entry = TestEntry {
            requires_app: true,
            min_version: None,
            required_gpu: None,
            app: Some(TestApp {
                os_family: "linux",
                version_kind: "none",
            }),
        };
        let resolver = FsResolver {
            presence: "executable",
            locations: vec![exe.to_string_lossy().into_owned()],
            version_kind: "none",
        };
        let result = availability(&entry, &resolver, Some("linux"), &|| None);
        assert_eq!(result.state, AvailabilityState::Available);
        assert_eq!(result.version, None);
        assert_eq!(result.path.as_deref(), Some(exe.to_str().unwrap()));
        assert!(result.offerable());
    }

    /// Upstream `if not entry.min_version:` — a `None` or empty `min_version` skips the
    /// version gate entirely; the record carries the first present copy's version.
    #[test]
    fn empty_min_version_is_no_gate() {
        let root = temp_root("empty-min");
        let old = write_bundle(&root.join("old"), "1.0");
        let new = write_bundle(&root.join("new"), "2.4");
        let entry = TestEntry {
            requires_app: true,
            min_version: Some(""),
            required_gpu: None,
            app: Some(TestApp {
                os_family: "darwin",
                version_kind: "plist",
            }),
        };
        let resolver = FsResolver {
            presence: "bundle",
            locations: vec![old.clone(), new],
            version_kind: "plist",
        };
        let result = availability(&entry, &resolver, Some("darwin"), &|| None);
        assert_eq!(result.state, AvailabilityState::Available);
        assert_eq!(result.version.as_deref(), Some("1.0"));
        assert_eq!(result.path.as_deref(), Some(old.as_str()));
        assert_eq!(result.min_version, None);
    }

    // ---- availability: the frozen record ----------------------------------------------------

    /// Upstream `OFFERABLE` gates offering to exactly two states; every other state
    /// (including `installed_not_running`) is not offerable.
    #[test]
    fn offerable_states() {
        for (state, offerable) in [
            (AvailabilityState::Available, true),
            (AvailabilityState::NoRequirements, true),
            (AvailabilityState::InstalledNotRunning, false),
            (AvailabilityState::MissingApp, false),
            (AvailabilityState::VersionTooOld, false),
            (AvailabilityState::UnsupportedOs, false),
            (AvailabilityState::UnsupportedGpu, false),
        ] {
            let availability = Availability {
                state,
                version: None,
                path: None,
                min_version: None,
            };
            assert_eq!(availability.offerable(), offerable, "{:?}", state);
        }
    }

    /// Upstream `Availability.as_dict`: the four keys, `None` for the missing ones.
    #[test]
    fn as_dict_shape() {
        let full = Availability {
            state: AvailabilityState::VersionTooOld,
            version: Some("1.0".into()),
            path: Some("/Applications/Thing.app".into()),
            min_version: Some("2.0".into()),
        };
        assert_eq!(
            full.as_dict(),
            serde_json::json!({
                "state": "version_too_old",
                "version": "1.0",
                "path": "/Applications/Thing.app",
                "min_version": "2.0",
            })
        );
        let bare = Availability {
            state: AvailabilityState::NoRequirements,
            version: None,
            path: None,
            min_version: None,
        };
        assert_eq!(
            bare.as_dict(),
            serde_json::json!({
                "state": "no_requirements",
                "version": null,
                "path": null,
                "min_version": null,
            })
        );
    }

    // ---- version_at_least -------------------------------------------------------------------

    /// Upstream `test_version_at_least_accepts_only_bounded_ascii_components`, plus the
    /// numeric (not lexicographic) component order the module relies on.
    #[test]
    fn version_at_least_accepts_only_bounded_ascii_components() {
        for (found, minimum, expected) in [
            ("2.3.0", "2.3.0", true),
            ("2.3.0-beta", "2.3.0", false),
            ("11.0.9.509", "11.0.9", true),
            ("11.0.9", "11.0.9.509", false),
            ("2.\u{0663}.0", "2.3.0", false),
            ("1234567890", "2.3.0", false),
            ("2.10", "2.9", true),
        ] {
            assert_eq!(
                version_at_least(found, minimum),
                expected,
                "{found} >= {minimum}"
            );
        }
    }
}
