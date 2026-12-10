//! One summary of this machine and its OS account, for the desktop first-run
//! onboarding.
//!
//! PARITY: `hermes_platform/host/summary.py` @ `a6d60ed` — 1:1 observable
//! behavior.
//!
//! Hardware facts come from `hermes_platform.host.facts`; the NVIDIA platform
//! from `hermes_platform.host.products`; WSL/container flags from
//! `hermes_platform.host.runtime`. Account facts (login, full name) come from
//! OS user records through `pwd` or Win32/CoreFoundation calls, never from
//! environment variables such as HOME or LANG, never from a subprocess or the
//! network. They describe the machine that runs the Hermes backend; when the
//! desktop app drives a remote backend, that is not the user's laptop.
//!
//! ## Intentional divergences (the port's seams)
//!
//! - `host.facts`, `host.products` and `host.runtime` are separate, still
//!   unported ledger rows, and this crate carries no FFI dependencies, so
//!   every measured value arrives as a fresh [`SummaryInput`] field — the
//!   dependency-safe port seam this repo already uses (cf.
//!   `hermes-agent/src/onboarding_facts.rs`). The summary assembly itself —
//!   the `machine` key filtering, `machine_kind`, `os_release`,
//!   [`full_name_from`] — is ported 1:1.
//! - `_account()` needs `pwd.getpwuid` / Win32 `GetUserNameW`, and
//!   `_locale()`'s darwin and win32 branches need CoreFoundation /
//!   `GetUserDefaultLocaleName`; none is reachable from `std` alone, so the
//!   account and locale readings are inputs too. [`linux_locale`] is a real
//!   1:1 port of `_linux_locale()` (plain file reads suffice) for callers on
//!   that branch of `_locale()`.
//! - `functools.cache` memoizes upstream's zero-arg `summary()` for the
//!   process lifetime; [`summary`] here is a pure function of its injected
//!   inputs, so memoization lives at the call site (upstream consumers read
//!   the summary once per onboarding run).
//! - Upstream `"machine"` leaves out a key that was not measured
//!   (`value not in (None, "")`); expressed with `skip_serializing_if` on the
//!   JSON surface. `false` booleans (`wsl`, `container`) always serialize,
//!   matching Python's filter.
//! - Python `\d` (Unicode Nd) becomes `char::is_numeric` (Nd ∪ Nl ∪ No): a
//!   superset, fail-closed — a handle is never less rejected.
//! - Python `round()` rounds half to even; `round_half_even` replicates it.

use serde::Serialize;

/// Generic account names that are not a person's name.
const NON_NAMES: [&str; 9] = [
    "admin",
    "administrator",
    "default",
    "guest",
    "me",
    "owner",
    "root",
    "test",
    "user",
];

/// The measured inputs `summary` needs: one field per upstream source, in the
/// shape the source returns. Tests inject values exactly like upstream's
/// monkeypatched fixtures do.
pub struct SummaryInput<'a> {
    /// `host.facts.os_family()` — `sys.platform` (`darwin`, `win32`, `linux`, …).
    pub os_family: &'a str,
    /// `host.facts.native_arch()` — e.g. `amd64`, `arm64`.
    pub native_arch: &'a str,
    /// `host.facts.gpu_class()` — `"unknown"` keeps the key out of `machine`.
    pub gpu_class: &'a str,
    /// `host.facts.cpu_model()`.
    pub cpu_model: &'a str,
    /// `host.facts.cpu_vendor()`.
    pub cpu_vendor: &'a str,
    /// `host.facts.ram_total_bytes()` — `None` and `0` report no `ram_gb`.
    pub ram_total_bytes: Option<u64>,
    /// `products.nvidia_platform()` — `rtx_spark` | `dgx_spark` | `discrete` | `None`.
    pub nvidia_platform: Option<&'a str>,
    /// `runtime.is_wsl()`.
    pub wsl: bool,
    /// `runtime.is_container()`.
    pub container: bool,
    /// `_account()` → `(login, full name)` from the OS user database.
    pub account: (&'a str, &'a str),
    /// `_locale()` — the platform's preferred UI language; `""` = none.
    pub locale: &'a str,
    /// `platform.mac_ver()[0]` — `""` when the OS reports no macOS version.
    pub mac_ver: &'a str,
    /// `platform.release()` — the kernel-release fallback in `_os_release`.
    pub kernel_release: &'a str,
}

/// This machine and account as measured.
///
/// PARITY: the dict `summary()` returns. `machine` leaves out a key that was
/// not measured; `locale` and `full_name` are None when the OS has none to
/// give.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Summary {
    /// The `machine` dict, in upstream key order.
    pub machine: Machine,
    /// `_machine_kind(os_family, nvidia)`.
    pub machine_kind: &'static str,
    /// `gpu == "nvidia"`.
    pub has_nvidia_gpu: bool,
    /// `products.nvidia_platform()`.
    pub nvidia_platform: Option<String>,
    /// `_locale() or None`.
    pub locale: Option<String>,
    /// `full_name_from(*_account())`.
    pub full_name: Option<String>,
}

/// The `machine` sub-dict: hardware facts, unmeasured keys left out.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Machine {
    /// `host.facts.os_family()`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub os_family: String,
    /// `_os_release(os_family)`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub os_release: String,
    /// `host.facts.native_arch()`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub native_arch: String,
    /// `host.facts.cpu_model()`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub cpu_model: String,
    /// `round(ram / 2**30) if ram else None`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ram_gb: Option<u64>,
    /// `None if gpu == "unknown" else gpu`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gpu_class: Option<String>,
    /// `host.facts.cpu_vendor()`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub vendor: String,
    /// `runtime.is_wsl()`.
    pub wsl: bool,
    /// `runtime.is_container()`.
    pub container: bool,
}

/// This machine and account as measured.
///
/// PARITY: `summary()` (upstream line 131).
pub fn summary(input: SummaryInput<'_>) -> Summary {
    let machine = Machine {
        os_family: input.os_family.to_owned(),
        os_release: os_release(input.os_family, input.mac_ver, input.kernel_release),
        native_arch: input.native_arch.to_owned(),
        cpu_model: input.cpu_model.to_owned(),
        ram_gb: input
            .ram_total_bytes
            .filter(|ram| *ram != 0)
            .map(|ram| round_half_even(ram as f64 / (1u64 << 30) as f64) as u64),
        gpu_class: if input.gpu_class == "unknown" {
            None
        } else {
            Some(input.gpu_class.to_owned())
        },
        vendor: input.cpu_vendor.to_owned(),
        wsl: input.wsl,
        container: input.container,
    };
    Summary {
        machine,
        machine_kind: machine_kind(input.os_family, input.nvidia_platform),
        has_nvidia_gpu: input.gpu_class == "nvidia",
        nvidia_platform: input.nvidia_platform.map(str::to_owned),
        locale: if input.locale.is_empty() {
            None
        } else {
            Some(input.locale.to_owned())
        },
        full_name: full_name_from(input.account.0, input.account.1),
    }
}

/// A real full name only; a login handle is never offered as the user's name.
///
/// PARITY: `full_name_from` (upstream line 63).
pub fn full_name_from(login: &str, full: &str) -> Option<String> {
    // " ".join(full.split()): collapse every whitespace run to one space.
    let name = full.split_whitespace().collect::<Vec<_>>().join(" ");
    let lower = name.to_lowercase();
    if !(2..=40).contains(&name.chars().count())
        || NON_NAMES.contains(&lower.as_str())
        || lower == login.to_lowercase()
    {
        return None;
    }
    // Digits or underscores ("p14", "CD_01.05") or an all-lowercase cased name
    // mark a handle.
    if name.chars().any(is_handle_char) || (name == lower && lower != name.to_uppercase()) {
        return None;
    }
    Some(name)
}

/// `[\d_@/\\]` — upstream's `_HANDLE_CHARS`. `\d` is Unicode Nd; `is_numeric`
/// (Nd ∪ Nl ∪ No) is the std-available superset (see module doc).
fn is_handle_char(c: char) -> bool {
    c.is_numeric() || c == '_' || c == '@' || c == '/' || c == '\\'
}

/// `_machine_kind` (upstream line 111): only the NVIDIA Spark platforms rename
/// the machine; otherwise darwin is a Mac, win32 a PC, anything else a
/// computer.
fn machine_kind(os_family: &str, nvidia_platform: Option<&str>) -> &'static str {
    if nvidia_platform == Some("rtx_spark") || nvidia_platform == Some("dgx_spark") {
        return "Spark";
    }
    match os_family {
        "darwin" => "Mac",
        "win32" => "PC",
        _ => "computer",
    }
}

/// `_os_release` (upstream line 116): on a Mac `platform.release()` is the
/// Darwin kernel version (25.x), not the macOS version (26.x).
fn os_release(os_family: &str, mac_ver: &str, kernel_release: &str) -> String {
    if os_family == "darwin" && !mac_ver.is_empty() {
        mac_ver.to_owned()
    } else {
        kernel_release.to_owned()
    }
}

/// Python's `round()`: half to even. Only reached with `ram / 2**30 >= 0`.
fn round_half_even(value: f64) -> f64 {
    let floor = value.floor();
    let frac = value - floor;
    if frac > 0.5 {
        floor + 1.0
    } else if frac < 0.5 || (floor as i64) % 2 == 0 {
        floor
    } else {
        floor + 1.0
    }
}

/// System locale from its config file; the shell's LANG is deliberately not
/// read.
///
/// PARITY: `_linux_locale` (upstream line 94), read for real — plain file
/// reads need no FFI. Public because the `_locale()` dispatch on
/// `sys.platform` lives at the call site in this port (module doc).
pub fn linux_locale() -> String {
    linux_locale_from(&["/etc/locale.conf", "/etc/default/locale"])
}

/// [`linux_locale`] over injected candidate paths, for tests.
fn linux_locale_from<P: AsRef<str>>(paths: &[P]) -> String {
    for path in paths {
        match std::fs::read(path.as_ref()) {
            // OSError: try the next candidate file.
            Err(_) => continue,
            Ok(bytes) => match conf_lang(&bytes) {
                // UnicodeDecodeError (a ValueError) aborts the whole scan —
                // `_locale` catches it and returns "".
                None => return String::new(),
                Some(Some(lang)) => return lang,
                // No LANG line: the scan tries the next candidate file.
                Some(None) => {}
            },
        }
    }
    String::new()
}

/// The LANG value of one locale config file, from its raw bytes.
///
/// `Some(Some(lang))` = the LANG line's value, possibly empty after stripping
/// (a quoted-empty value is truthy before stripping, so it returns "" outright).
/// `Some(None)` = no LANG line: the scan tries the next candidate file.
/// `None` = the file is not valid UTF-8 (upstream UnicodeDecodeError, caught
/// by `_locale`, which returns "" without trying the next candidate file).
fn conf_lang(bytes: &[u8]) -> Option<Option<String>> {
    let normalized = universal_newlines(bytes);
    for (index, raw) in normalized.split(|byte| *byte == b'\n').enumerate() {
        // utf-8-sig: a leading BOM is stripped; decoding is lazy, so a bad
        // byte aborts only once reached (matching Python's per-line decode,
        // where a LANG line decoded before the bad byte already returned).
        let decoded = std::str::from_utf8(raw).ok()?;
        let line = if index == 0 {
            decoded.strip_prefix('\u{feff}').unwrap_or(decoded)
        } else {
            decoded
        };
        let Some((key, value)) = line.trim().split_once('=') else {
            continue;
        };
        if key == "LANG" && !value.is_empty() {
            let lang = value
                .trim_matches(['"', '\''])
                .split('.')
                .next()
                .unwrap_or_default();
            return Some(Some(lang.replace('_', "-")));
        }
    }
    Some(None)
}

/// Python text-mode line iteration: `\r\n` and a lone `\r` are line breaks.
/// Safe on UTF-8: multi-byte sequences never contain 0x0A/0x0D.
fn universal_newlines(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len());
    let mut iter = bytes.iter().copied().peekable();
    while let Some(byte) = iter.next() {
        if byte == b'\r' {
            if iter.peek() == Some(&b'\n') {
                iter.next();
            }
            out.push(b'\n');
        } else {
            out.push(byte);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    /// Upstream's `machine` fixture: every hardware fact pinned; a case
    /// overrides with struct-update syntax, exactly like the fixture's `pin`.
    fn pinned() -> SummaryInput<'static> {
        SummaryInput {
            os_family: "linux",
            native_arch: "amd64",
            gpu_class: "unknown",
            cpu_model: "",
            cpu_vendor: "",
            ram_total_bytes: Some(16 * 2u64.pow(30)),
            nvidia_platform: None,
            wsl: false,
            container: false,
            account: ("ada", "Ada Lovelace"),
            locale: "",
            mac_ver: "",
            kernel_release: "",
        }
    }

    #[test]
    fn shape() {
        let result = summary(pinned());

        let json = serde_json::to_value(&result).unwrap();
        let keys: BTreeSet<&str> = json
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(
            keys,
            BTreeSet::from([
                "machine",
                "machine_kind",
                "has_nvidia_gpu",
                "nvidia_platform",
                "locale",
                "full_name",
            ])
        );
        assert_eq!(json["machine"]["os_family"], "linux");
        assert_eq!(json["machine"]["ram_gb"], 16);
        assert_eq!(json["machine"]["wsl"], false);
        assert_eq!(json["machine"]["container"], false);
        assert!(json["machine"].get("gpu_class").is_none()); // unmeasured keys are left out, not sent as null
        assert!(json["machine"].get("vendor").is_none());
        assert!(json["machine"].get("cpu_model").is_none());
        assert_eq!(result.machine_kind, "computer");
        assert_eq!(result.full_name.as_deref(), Some("Ada Lovelace"));
        assert_eq!(result.locale, None); // pinned locale is ""
    }

    /// The display name NVIDIA ships for the RTX Spark SoC
    /// (tests/hermes_cli/test_local_n1x_pci_identity.py). Deriving
    /// `rtx_spark` from this CPU string is `products.nvidia_platform` (its
    /// own ledger row); the summary-observable half is `machine_kind`.
    #[test]
    fn n1x_cpu_string_is_an_rtx_spark() {
        const N1X: &str = "NVIDIA RTX Spark N1X";

        let input = SummaryInput {
            os_family: "win32",
            native_arch: "arm64",
            cpu_model: N1X,
            cpu_vendor: "NVIDIA",
            nvidia_platform: Some("rtx_spark"),
            ..pinned()
        };

        let result = summary(input);
        assert_eq!(result.nvidia_platform.as_deref(), Some("rtx_spark"));
        assert_eq!(result.machine_kind, "Spark");
    }

    #[test]
    fn ordinary_machines_are_not_sparks() {
        let cases = [
            ("win32", "amd64", "nvidia", "PC", Some("discrete"), true),
            ("darwin", "arm64", "unknown", "Mac", None, false),
            ("linux", "amd64", "amd", "computer", None, false),
        ];
        for (os_family, arch, gpu, kind, nvidia, has_nvidia) in cases {
            let input = SummaryInput {
                os_family,
                native_arch: arch,
                gpu_class: gpu,
                cpu_model: "Generic CPU",
                nvidia_platform: nvidia,
                ..pinned()
            };

            let result = summary(input);
            assert_eq!(result.nvidia_platform.as_deref(), nvidia);
            assert_eq!(result.machine_kind, kind);
            assert_eq!(result.has_nvidia_gpu, has_nvidia);
        }
    }

    #[test]
    fn a_login_handle_is_never_offered_as_the_name() {
        for full in ["ada", "Ada", "p14", "root", "x", "ada lovelace"] {
            let input = SummaryInput {
                account: ("ada", full),
                ..pinned()
            };

            assert_eq!(summary(input).full_name, None, "full={full:?}");
        }
    }

    #[test]
    fn os_release_is_the_macos_version_on_a_mac() {
        // (os_family, mac_ver, expected); the kernel release is pinned to
        // 25.0.0, like upstream's `platform.release` monkeypatch.
        let cases = [
            ("darwin", "26.0.1", "26.0.1"),
            ("darwin", "", "25.0.0"), // no macOS version reported: fall back to the kernel release
            ("linux", "26.0.1", "25.0.0"),
        ];
        for (os_family, mac_ver, expected) in cases {
            let input = SummaryInput {
                os_family,
                mac_ver,
                kernel_release: "25.0.0",
                ..pinned()
            };

            let result = summary(input);
            assert_eq!(result.machine.os_release, expected);
        }
    }

    #[test]
    fn repeated_calls_with_unchanged_inputs_are_equal() {
        // Upstream `functools.cache` returns the same dict object; this port
        // is a pure function of injected inputs (module doc, seam note), so
        // the memoization lives at the call site. Equality across repeated
        // calls is the observable half that survives the seam.
        assert_eq!(summary(pinned()), summary(pinned()));
    }

    #[test]
    fn machine_kind_is_a_spark_for_both_spark_platforms() {
        assert_eq!(machine_kind("linux", Some("dgx_spark")), "Spark");
        assert_eq!(machine_kind("linux", Some("rtx_spark")), "Spark");
        assert_eq!(machine_kind("linux", Some("discrete")), "computer");
        assert_eq!(machine_kind("darwin", None), "Mac");
        assert_eq!(machine_kind("win32", None), "PC");
        assert_eq!(machine_kind("freebsd", None), "computer");
    }

    #[test]
    fn full_name_boundaries() {
        // `2 <= len(name) <= 40`, counted in characters; whitespace is
        // normalized before the checks.
        assert_eq!(
            full_name_from("x", "  Ada   Lovelace\t"),
            Some("Ada Lovelace".to_owned())
        );
        assert_eq!(full_name_from("x", "AB"), Some("AB".to_owned()));
        assert_eq!(full_name_from("x", "A"), None);
        assert_eq!(
            full_name_from("x", &("A".repeat(39) + "b")),
            Some("A".repeat(39) + "b")
        );
        assert_eq!(full_name_from("x", &"A".repeat(41)), None);
        // Underscores and digits mark a handle ("CD_01.05" from upstream).
        assert_eq!(full_name_from("x", "CD_01.05"), None);
        assert_eq!(full_name_from("x", "user@host"), None);
        // The login comparison is case-insensitive; generic names are not names.
        assert_eq!(full_name_from("ada", "ADA"), None);
        assert_eq!(full_name_from("x", "Guest"), None);
        // An all-lowercase cased name is a handle; a caseless name is not.
        assert_eq!(full_name_from("x", "jean-luc"), None);
        assert_eq!(full_name_from("x", "李明"), Some("李明".to_owned()));
    }

    /// `round(ram / 2**30) if ram else None` — banker's rounding included.
    #[test]
    fn ram_gb_rounds_half_to_even() {
        let ram = |ram_total_bytes| {
            summary(SummaryInput {
                ram_total_bytes,
                ..pinned()
            })
            .machine
            .ram_gb
        };
        assert_eq!(ram(Some(16 * 2u64.pow(30))), Some(16));
        assert_eq!(ram(Some(16 * 2u64.pow(30) + 2u64.pow(29))), Some(16)); // 16.5 → 16
        assert_eq!(ram(Some(17 * 2u64.pow(30) + 2u64.pow(29))), Some(18)); // 17.5 → 18
        assert_eq!(ram(Some(2u64.pow(29))), Some(0)); // 0.5 → 0
        assert_eq!(ram(Some(0)), None);
        assert_eq!(ram(None), None);
    }

    fn temp_file(name: &str, contents: &[u8]) -> String {
        // Scratch under target/: disposable, never the source tree, and no
        // runtime environment read (the crate's no-live-credentials audit,
        // task 267). `env!` is a compile-time embed, like the audit itself.
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target");
        let dir = root.join("host-summary-tests");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(format!("{}-{name}", std::process::id()));
        std::fs::write(&path, contents).unwrap();
        path.to_string_lossy().into_owned()
    }

    #[test]
    fn linux_locale_reads_lang_from_the_config_file() {
        let conf = temp_file("locale.conf", b"LANG=de_DE.UTF-8\n");
        assert_eq!(linux_locale_from(&[&conf]), "de-DE");
    }

    #[test]
    fn linux_locale_strips_quotes_bom_and_encoding_suffix() {
        let quoted = temp_file("quoted", b"LANG=\"en_US.utf8\"\n");
        assert_eq!(linux_locale_from(&[&quoted]), "en-US");
        let bom = temp_file("bom", "\u{feff}LANG=fr_FR.UTF-8\n".as_bytes());
        assert_eq!(linux_locale_from(&[&bom]), "fr-FR");
        let bare = temp_file("bare", b"LANG=C\n");
        assert_eq!(linux_locale_from(&[&bare]), "C");
        // CRLF is a line break, like Python's text mode.
        let crlf = temp_file("crlf", b"LANG=nl_NL.UTF-8\r\n");
        assert_eq!(linux_locale_from(&[&crlf]), "nl-NL");
    }

    #[test]
    fn linux_locale_without_lang_tries_the_next_file() {
        let no_lang = temp_file("no-lang", b"LC_ALL=de_DE.UTF-8\n");
        let second = temp_file("second", b"LANG=es_ES.UTF-8\n");
        assert_eq!(linux_locale_from(&[&no_lang, &second]), "es-ES");
        assert_eq!(
            linux_locale_from(&["/hermes-summary/no/such/file", second.as_str()]),
            "es-ES"
        );
    }

    #[test]
    fn linux_locale_invalid_utf8_aborts_the_scan() {
        // Upstream: the decode error is a ValueError caught by `_locale`,
        // which returns "" without trying the next candidate file.
        let bad = temp_file("bad-utf8", b"\xff\xfe\nLANG=de\n");
        let good = temp_file("good-utf8", b"LANG=es_ES.UTF-8\n");
        assert_eq!(linux_locale_from(&[&bad, &good]), "");
    }

    #[test]
    fn linux_locale_edge_values() {
        let real = temp_file("real", b"LANG=nl_NL.UTF-8\n");
        // An empty LANG value is falsy: skipped, the scan continues.
        let empty = temp_file("empty", b"LC_CTYPE=C\nLANG=\n");
        assert_eq!(linux_locale_from(&[&empty, &real]), "nl-NL");
        // A quoted-empty value is truthy before stripping: returns "" outright.
        let quoted_empty = temp_file("quoted-empty", b"LANG=\"\"\n");
        assert_eq!(linux_locale_from(&[&quoted_empty, &real]), "");
        // The key must be exactly `LANG` — no trim around the `=`.
        let spaced = temp_file("spaced", b"LANG = de_DE.UTF-8\n");
        assert_eq!(linux_locale_from(&[&spaced, &real]), "nl-NL");
    }
}
