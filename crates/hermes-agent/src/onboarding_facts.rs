//! The safe facts (class A) a first-run onboarding is built from, read once when the run starts.
//!
//! PARITY: `agent/onboarding_facts.py` @ a6d60ed (whole module, lines 1-35).
//!
//! No consent is needed for any of them: OS, architecture, machine kind, the NVIDIA
//! platform, the locale, which onboarding plugins this OS runs, and whether tours are
//! on. They describe the machine running this backend; the desktop says when that is
//! not the user's own computer (`facts_source`).
//!
//! Seam (matching the crate's other dependency-safe ports): the source reads
//! `hermes_platform.host.summary()`, `hermes_cli.plugin_catalog_presence.onboarding_names()`
//! and `tools.tour_tool.check_tours_enabled()` on every call — those arrive here as
//! explicit fresh inputs, so a restarted desktop's locale/plugins win and no platform
//! or CLI layer is imported. The `Facts` dataclass itself is
//! `session_rules/onboarding_flow.py`'s row (separate ledger row): this module owns
//! only the reading/mapping, so the port returns the field set `read_facts` populates.

/// `host["machine"]` and the summary keys `read_facts` and `suggested_name` read.
///
/// PARITY: `hermes_platform.host.summary()` shape @ a6d60ed (`machine.os_family`,
/// `machine.native_arch`, `machine_kind`, `nvidia_platform`, `locale`, `full_name`).
pub struct HostSummaryInput<'a> {
    pub os_family: Option<&'a str>,
    pub native_arch: Option<&'a str>,
    pub machine_kind: &'a str,
    pub nvidia_platform: Option<&'a str>,
    pub locale: Option<&'a str>,
    pub full_name: Option<&'a str>,
}

/// The class-A fact set `read_facts` populates (`Facts` minus `full_name`, which
/// never leaves [`suggested_name`]: it reaches only the name card).
#[derive(Debug, PartialEq, Eq)]
pub struct OnboardingFacts {
    /// `macos | windows | linux`
    pub os: &'static str,
    pub arch: String,
    pub machine_kind: String,
    pub nvidia_platform: Option<String>,
    /// `local | remote`: whose computer these facts describe.
    pub facts_source: &'static str,
    pub locale: Option<String>,
    /// Onboarding catalog plugins this OS runs.
    pub plugins: Vec<String>,
    pub tours: bool,
}

/// Upstream `_OS` (line 12): known `os_family` spellings; everything else —
/// including a missing key — is a Linux box.
const _OS: &[(&str, &str)] = &[("darwin", "macos"), ("win32", "windows")];

/// The safe facts (class A), read once when the run starts.
///
/// PARITY: `read_facts` (upstream lines 15-27). `facts_source` normalizes to
/// `"remote"` only on an exact match (line 26's ternary). `locale` is the
/// desktop's UI language, preferred over the backend OS locale for wording —
/// and because Python guards with `locale or host[...]`, an empty-string locale
/// falls through to the host value, so the same guard applies here.
pub fn read_facts(
    facts_source: Option<&str>,
    locale: Option<&str>,
    host: HostSummaryInput<'_>,
    plugins: Vec<String>,
    tours: bool,
) -> OnboardingFacts {
    let os = _OS
        .iter()
        .find(|(family, _)| Some(*family) == host.os_family)
        .map(|(_, name)| *name)
        .unwrap_or("linux");
    OnboardingFacts {
        os,
        arch: host.native_arch.unwrap_or("").to_owned(),
        machine_kind: host.machine_kind.to_owned(),
        nvidia_platform: host.nvidia_platform.map(str::to_owned),
        facts_source: if facts_source == Some("remote") {
            "remote"
        } else {
            "local"
        },
        locale: match locale.filter(|value| !value.is_empty()) {
            Some(value) => Some(value.to_owned()),
            None => host.locale.map(str::to_owned),
        },
        plugins,
        tours,
    }
}

/// The OS account's real name for the name card. It goes to the card only: the
/// model sees it when the user picks it.
///
/// PARITY: `suggested_name` (upstream lines 30-35): the host summary's
/// `full_name`, freshly read.
pub fn suggested_name<'a>(host: &'a HostSummaryInput<'_>) -> Option<&'a str> {
    host.full_name
}
