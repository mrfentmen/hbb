//! Batch Lipinski Ro5 + Veber screening, ported from
//! `optional-skills/research/drug-discovery/scripts/ro5_screen.py` @ a6d60ed.
//!
//! The script resolves compound names through the PubChem PUG property API
//! and applies the Lipinski Rule of Five plus Veber oral-bioavailability
//! rules. This module ports every pure step: property URL construction,
//! Ro5/Veber evaluation, per-compound report lines, header/summary text,
//! and stdin-vs-argv input selection.
//!
//! DOCUMENTED DIVERGENCE: the upstream `fetch` performs a live
//! `urllib.request.urlopen` call with a 10s timeout and returns `None` on
//! any error. This crate takes no HTTP dependency, so the network call
//! itself is the caller's job: build the URL with [`property_url`], fetch
//! it, parse the JSON body, and pass the first entry of
//! `PropertyTable.Properties` to [`evaluate_json`]. The 0.3s batch pacing
//! is exported as [`REQUEST_DELAY_MS`]; this module never sleeps.
//! A second divergence: upstream `check` calls `float()`/`int()` directly,
//! so a JSON `null` property value raises `TypeError`. [`evaluate_json`]
//! treats `null`/missing/unparseable values as `0` instead of raising.

/// PubChem PUG base used by the upstream script.
pub const PUBCHEM_BASE: &str = "https://pubchem.ncbi.nlm.nih.gov/rest/pug/compound/name";

/// Property list requested by the upstream script, in order.
pub const PUBCHEM_PROPS: &str =
    "MolecularWeight,XLogP,HBondDonorCount,HBondAcceptorCount,RotatableBondCount,TPSA";

/// Upstream `time.sleep(0.3)` between batch requests.
pub const REQUEST_DELAY_MS: u64 = 300;

/// Raw molecular properties for one compound.
#[derive(Debug, Clone, PartialEq)]
pub struct Ro5Input {
    pub mw: f64,
    pub logp: f64,
    pub hbd: i64,
    pub hba: i64,
    pub rot: i64,
    pub tpsa: f64,
}

/// Ro5 + Veber verdict. Field names mirror the upstream `check` dict.
#[derive(Debug, Clone, PartialEq)]
pub struct Ro5Result {
    pub mw: f64,
    pub logp: f64,
    pub hbd: i64,
    pub hba: i64,
    pub rot: i64,
    pub tpsa: f64,
    pub violations: u8,
    pub ro5: bool,
    pub veber: bool,
    pub ok: bool,
}

/// Upstream `check`: count Ro5 violations and apply Veber cutoffs.
///
/// Thresholds: MW > 500, LogP > 5, HBD > 5, HBA > 10 count as violations
/// (`ro5` means at most one); Veber means TPSA <= 140 and rotatable bonds
/// <= 10; `ok` is both.
pub fn evaluate(mw: f64, logp: f64, hbd: i64, hba: i64, rot: i64, tpsa: f64) -> Ro5Result {
    let violations = u8::from(mw > 500.0)
        + u8::from(logp > 5.0)
        + u8::from(hbd > 5)
        + u8::from(hba > 10);
    let ro5 = violations <= 1;
    let veber = tpsa <= 140.0 && rot <= 10;
    let ok = ro5 && veber;
    Ro5Result {
        mw,
        logp,
        hbd,
        hba,
        rot,
        tpsa,
        violations,
        ro5,
        veber,
        ok,
    }
}

/// [`evaluate`] over a [`Ro5Input`].
pub fn evaluate_input(input: &Ro5Input) -> Ro5Result {
    evaluate(input.mw, input.logp, input.hbd, input.hba, input.rot, input.tpsa)
}

fn json_f64(value: &serde_json::Value, key: &str) -> f64 {
    match value.get(key) {
        Some(serde_json::Value::Number(n)) => n.as_f64().unwrap_or(0.0),
        Some(serde_json::Value::String(s)) => s.parse::<f64>().unwrap_or(0.0),
        _ => 0.0,
    }
}

fn json_i64(value: &serde_json::Value, key: &str) -> i64 {
    match value.get(key) {
        Some(serde_json::Value::Number(n)) => {
            if let Some(i) = n.as_i64() {
                i
            } else if let Some(f) = n.as_f64() {
                f as i64
            } else {
                0
            }
        }
        Some(serde_json::Value::String(s)) => s.parse::<i64>().unwrap_or(0),
        _ => 0,
    }
}

/// Upstream `check` over one PubChem `Properties[0]` object.
///
/// Missing keys, `null`s, and unparseable strings default to `0`, matching
/// the upstream `.get(..., 0)` defaults (see divergence note for `null`).
pub fn evaluate_json(props: &serde_json::Value) -> Ro5Result {
    evaluate(
        json_f64(props, "MolecularWeight"),
        json_f64(props, "XLogP"),
        json_i64(props, "HBondDonorCount"),
        json_i64(props, "HBondAcceptorCount"),
        json_i64(props, "RotatableBondCount"),
        json_f64(props, "TPSA"),
    )
}

/// Upstream `urllib.parse.quote(name)` with the default `safe='/'`:
/// unreserved bytes plus `/` pass through, every other UTF-8 byte becomes
/// uppercase `%XX`.
pub fn encode_compound_name(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for b in name.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => {
                out.push(*b as char);
            }
            _ => {
                out.push_str(&format!("%{b:02X}"));
            }
        }
    }
    out
}

/// Upstream `fetch` URL for a compound name.
pub fn property_url(name: &str) -> String {
    format!(
        "{}/{}/property/{}/JSON",
        PUBCHEM_BASE,
        encode_compound_name(name),
        PUBCHEM_PROPS
    )
}

/// Upstream `name.strip()` applied to CLI/stdin entries before fetch/report.
pub fn normalize_name(name: &str) -> &str {
    name.trim()
}

/// Upstream `report`: one output line per compound.
///
/// `None` (unresolved name) renders the `— not found` line; otherwise the
/// `✓ PASS`/`✗ FAIL` line with `MW/LogP/HBD/HBA/TPSA/RotB` and the
/// `[Ro5 violations:N]` / `[Veber fail]` flags.
pub fn report_line(name: &str, result: Option<&Ro5Result>) -> String {
    let Some(r) = result else {
        return format!("✗ {name:30} — not found");
    };
    let status = if r.ok { "✓ PASS" } else { "✗ FAIL" };
    let mut flags = String::new();
    if !r.ro5 {
        flags.push_str(&format!(" [Ro5 violations:{}]", r.violations));
    }
    if !r.veber {
        flags.push_str(" [Veber fail]");
    }
    format!(
        "{status}  {name:28} MW={:.0} LogP={:.2} HBD={} HBA={} TPSA={:.0} RotB={}{flags}",
        r.mw, r.logp, r.hbd, r.hba, r.tpsa, r.rot,
    )
}

/// Upstream table header: `f"\n{'Status':<8} {'Compound':<30} Properties\n" + "-"*85`.
pub fn header() -> String {
    format!("\n{:8} {:30} {}\n{}", "Status", "Compound", "Properties", "-".repeat(85))
}

/// Upstream `f"\nSummary: {passed}/{len(compounds)} passed Ro5 + Veber.\n"`.
pub fn summary(passed: usize, total: usize) -> String {
    format!("\nSummary: {passed}/{total} passed Ro5 + Veber.\n")
}

/// Upstream input selection: stdin lines when no CLI names were given or the
/// first arg is `"-"`, otherwise the CLI names.
pub fn reads_from_stdin(args: &[String]) -> bool {
    args.is_empty() || args[0] == "-"
}

/// Upstream `sys.stdin.read().splitlines()`.
pub fn split_stdin_lines(text: &str) -> Vec<String> {
    text.lines().map(str::to_string).collect()
}
