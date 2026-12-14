//! Permutation test for donation/contract timing correlation.
//!
//! PARITY: `optional-skills/research/osint-investigation/scripts/timing_analysis.py`
//! @ a6d60ed (252 LOC, whole module).
//!
//! For each (donor, vendor) pair, compute the mean days between each donation
//! and the nearest contract award, then shuffle award dates N times in the
//! observation window and recompute. One-tailed p-value = fraction of
//! permutations with mean <= observed (tighter clustering).
//!
//! DOCUMENTED DIVERGENCES:
//! - Upstream reads CSV with `csv.DictReader` (excel dialect). The parser
//!   below implements that dialect (`,` delimiter, `"` quoting with `""`
//!   escape, `\r\n`/`\n` breaks, quoted embedded newlines); missing fields
//!   read as `""`, extra fields are dropped, all-blank rows are skipped.
//!   Byte-level error messages for malformed CSV differ.
//! - Upstream parses dates with `datetime.strptime` over 5 formats. The
//!   parser below splits on `-`/`/` and validates with `NaiveDate`, same
//!   5 formats in the same order, same accept set (including non-padded
//!   `1/2/2026`); invalid dates return `None` exactly like upstream.
//! - Upstream draws permutations from `random.Random(seed)` (Mersenne
//!   Twister). Here a std-only SplitMix64 stream seeded from the same
//!   `seed` is used, so the same seed reproduces within Rust but exact
//!   permutation draws (and therefore exact p-values) differ from Python.
//!   The statistic, null construction, and p-value definition are verbatim.
//! - Upstream `round(x, n)` is banker's (half-even); [`py_round`] matches it.
//!   Rust's `f64::round` (half-away) would diverge on exact `.5` cases.
//! - Upstream `SystemExit("No parseable dates ...")` becomes
//!   [`TimingError::NoAwardDates`]; `statistics.mean([])` on
//!   `n_permutations=0` becomes [`TimingError::EmptyPermutations`].
//! - Upstream writes `json.dumps(payload, indent=2)` with no trailing
//!   newline; here `serde_json::to_string_pretty` (also 2-space) is written
//!   with no trailing newline. Structure is identical.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use chrono::NaiveDate;
use indexmap::IndexMap;
use serde_json::{json, Value};

/// One CSV row: every value is a string (upstream `DictReader` rows).
pub type CsvRow = HashMap<String, String>;

/// Split one CSV text into records (excel dialect).
fn csv_records(text: &str) -> Vec<Vec<String>> {
    let mut records: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut in_quotes = false;
    let mut chars = text.chars().peekable();
    let mut any = false;
    while let Some(c) = chars.next() {
        any = true;
        if in_quotes {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                field.push(c);
            }
        } else if c == '"' && field.is_empty() {
            in_quotes = true;
        } else if c == ',' {
            row.push(std::mem::take(&mut field));
        } else if c == '\r' {
            if chars.peek() == Some(&'\n') {
                chars.next();
            }
            row.push(std::mem::take(&mut field));
            records.push(std::mem::take(&mut row));
            any = false;
        } else if c == '\n' {
            row.push(std::mem::take(&mut field));
            records.push(std::mem::take(&mut row));
            any = false;
        } else {
            field.push(c);
        }
    }
    if any || !field.is_empty() || !row.is_empty() {
        row.push(field);
        records.push(row);
    }
    records
}

/// Map CSV text to dict rows: header maps each record, missing fields become
/// `""`, extra fields are dropped, all-blank rows are skipped.
pub fn parse_csv(text: &str) -> Vec<CsvRow> {
    let records = csv_records(text);
    if records.is_empty() {
        return Vec::new();
    }
    let header = &records[0];
    let mut out = Vec::new();
    for record in records.iter().skip(1) {
        if record.iter().all(|f| f.is_empty()) {
            continue;
        }
        let mut row = CsvRow::with_capacity(header.len());
        for (i, key) in header.iter().enumerate() {
            row.insert(key.clone(), record.get(i).cloned().unwrap_or_default());
        }
        out.push(row);
    }
    out
}

/// Read a CSV file into dict rows (upstream `_read`).
pub fn read_csv(path: &Path) -> io::Result<Vec<CsvRow>> {
    let text = fs::read_to_string(path)?;
    Ok(parse_csv(&text))
}

fn cell<'a>(row: &'a CsvRow, key: &str) -> &'a str {
    row.get(key).map(String::as_str).unwrap_or("")
}

fn parse_int(s: &str) -> Option<u32> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse::<u32>().ok()
}

/// Upstream `parse_date`: 5 formats in order `%Y-%m-%d`, `%m/%d/%Y`,
/// `%Y/%m/%d`, `%m-%d-%Y`, `%Y%m%d`. Empty/blank/invalid returns `None`.
pub fn parse_date(raw: &str) -> Option<NaiveDate> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    // `%Y-%m-%d` then `%m-%d-%Y`: both use `-`.
    if s.contains('-') && !s.contains('/') {
        let parts: Vec<&str> = s.split('-').collect();
        if parts.len() == 3 {
            // Try `%Y-%m-%d` first.
            if let (Some(y), Some(m), Some(d)) = (
                parse_int(parts[0]),
                parse_int(parts[1]),
                parse_int(parts[2]),
            ) {
                if let Some(date) = NaiveDate::from_ymd_opt(y as i32, m, d) {
                    // Disambiguate from `%m-%d-%Y`: upstream tries YMD first,
                    // so a 4-digit first part wins as a year.
                    if parts[0].len() == 4 {
                        return Some(date);
                    }
                    // Fall through to MDY when the first part is not a year.
                }
            }
            // Try `%m-%d-%Y`.
            if let (Some(m), Some(d), Some(y)) = (
                parse_int(parts[0]),
                parse_int(parts[1]),
                parse_int(parts[2]),
            ) {
                if parts[2].len() == 4 {
                    if let Some(date) = NaiveDate::from_ymd_opt(y as i32, m, d) {
                        return Some(date);
                    }
                }
            }
            // If the first part was a 4-digit year but the date was invalid
            // (e.g. month 13), upstream returns None without trying MDY.
            if parts[0].len() == 4 {
                return None;
            }
            return None;
        }
        return None;
    }
    // `%m/%d/%Y` then `%Y/%m/%d`: both use `/`.
    if s.contains('/') {
        let parts: Vec<&str> = s.split('/').collect();
        if parts.len() != 3 {
            return None;
        }
        // `%m/%d/%Y` first when the last part is a 4-digit year.
        if parts[2].len() == 4 {
            if let (Some(m), Some(d), Some(y)) = (
                parse_int(parts[0]),
                parse_int(parts[1]),
                parse_int(parts[2]),
            ) {
                if let Some(date) = NaiveDate::from_ymd_opt(y as i32, m, d) {
                    return Some(date);
                }
            }
            return None;
        }
        // `%Y/%m/%d` when the first part is a 4-digit year.
        if parts[0].len() == 4 {
            if let (Some(y), Some(m), Some(d)) = (
                parse_int(parts[0]),
                parse_int(parts[1]),
                parse_int(parts[2]),
            ) {
                if let Some(date) = NaiveDate::from_ymd_opt(y as i32, m, d) {
                    return Some(date);
                }
            }
            return None;
        }
        return None;
    }
    // `%Y%m%d`: exactly 8 digits.
    if s.len() == 8 && s.bytes().all(|b| b.is_ascii_digit()) {
        let (y, m, d) = (&s[0..4], &s[4..6], &s[6..8]);
        if let (Some(y), Some(m), Some(d)) = (parse_int(y), parse_int(m), parse_int(d)) {
            return NaiveDate::from_ymd_opt(y as i32, m, d);
        }
    }
    None
}

/// Upstream `_nearest_distance`: absolute days to the nearest award date.
pub fn nearest_distance(donation: NaiveDate, awards: &[NaiveDate]) -> i64 {
    awards
        .iter()
        .map(|a| (*a - donation).num_days().abs())
        .min()
        .unwrap_or(i64::MAX)
}

/// Upstream `statistics.mean`.
pub fn mean(values: &[f64]) -> f64 {
    values.iter().sum::<f64>() / values.len() as f64
}

/// Upstream `statistics.pstdev` (population standard deviation).
pub fn pstdev(values: &[f64]) -> f64 {
    if values.is_empty() {
        return f64::NAN;
    }
    let m = mean(values);
    let var = values.iter().map(|v| (v - m) * (v - m)).sum::<f64>() / values.len() as f64;
    var.sqrt()
}

/// Python `round(x, ndigits)`: half-to-even on the exact binary value.
pub fn py_round(value: f64, ndigits: u32) -> f64 {
    if !value.is_finite() {
        return value;
    }
    let factor = 10f64.powi(ndigits as i32);
    let y = value * factor;
    if !y.is_finite() {
        return value;
    }
    let floor = y.floor();
    let diff = y - floor;
    let rounded = if diff < 0.5 {
        floor
    } else if diff > 0.5 {
        floor + 1.0
    } else {
        // Exactly half: keep the even integer.
        if (floor % 2.0).abs() < 0.5 {
            floor
        } else {
            floor + 1.0
        }
    };
    rounded / factor
}

/// Deterministic std-only RNG (SplitMix64). Upstream uses Mersenne Twister;
/// the stream differs (see header), but the same seed reproduces here.
pub struct TimingRng {
    state: u64,
}

impl TimingRng {
    pub fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Upstream `rng.randint(low, high)` inclusive.
    pub fn next_range_inclusive(&mut self, low: i64, high: i64) -> i64 {
        debug_assert!(low <= high);
        let span = (high - low) as u64;
        (self.next_u64() % (span + 1)) as i64 + low
    }
}

fn seed_u64(seed: Option<i64>) -> u64 {
    match seed {
        Some(s) => s as u64,
        None => {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos() as u64)
                .unwrap_or(0x1234_5678);
            nanos ^ ((std::process::id() as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15))
        }
    }
}

/// One permutation: uniform random award dates, mean nearest-distance
/// (upstream `_permute`).
pub fn permute_mean(
    awards_count: usize,
    donations: &[NaiveDate],
    date_min: NaiveDate,
    date_max: NaiveDate,
    rng: &mut TimingRng,
) -> f64 {
    let span_days = (date_max - date_min).num_days().max(0);
    let span = if span_days == 0 { 1 } else { span_days };
    let rand_awards: Vec<NaiveDate> = (0..awards_count)
        .map(|_| date_min + chrono::Duration::days(rng.next_range_inclusive(0, span)))
        .collect();
    mean(
        &donations
            .iter()
            .map(|d| nearest_distance(*d, &rand_awards) as f64)
            .collect::<Vec<_>>(),
    )
}

/// Typed failures. Paths are echoed; file contents never are.
#[derive(Debug, thiserror::Error)]
pub enum TimingError {
    #[error("io error: {0}")]
    Io(#[from] io::Error),
    #[error("No parseable dates in {0}/{1}")]
    NoAwardDates(String, String),
    #[error("n_permutations must be > 0")]
    EmptyPermutations,
}

/// Analysis inputs (upstream `analyze()` arguments).
#[derive(Debug, Clone)]
pub struct TimingOptions {
    pub donations_path: String,
    pub donation_date_col: String,
    pub donation_amount_col: String,
    pub donation_donor_col: String,
    pub donation_recipient_col: String,
    pub contracts_path: String,
    pub contract_date_col: String,
    pub contract_vendor_col: String,
    pub cross_links_path: Option<String>,
    pub n_permutations: usize,
    pub min_donations: usize,
    pub p_threshold: f64,
    pub seed: Option<i64>,
    pub out_path: String,
}

impl TimingOptions {
    pub fn new(donations_path: &str, contracts_path: &str, out_path: &str) -> Self {
        Self {
            donations_path: donations_path.to_string(),
            donation_date_col: "date".to_string(),
            donation_amount_col: "amount".to_string(),
            donation_donor_col: "donor".to_string(),
            donation_recipient_col: "recipient".to_string(),
            contracts_path: contracts_path.to_string(),
            contract_date_col: "date".to_string(),
            contract_vendor_col: "vendor".to_string(),
            cross_links_path: None,
            n_permutations: 1000,
            min_donations: 3,
            p_threshold: 0.05,
            seed: None,
            out_path: out_path.to_string(),
        }
    }
}

/// Pure core of upstream `analyze`: parsed tables in, findings payload out.
/// File reading/writing lives in [`analyze`] so tests run without the
/// filesystem except for the final write path.
pub fn analyze_tables(
    donations: &[CsvRow],
    contracts: &[CsvRow],
    cross_links: Option<&[CsvRow]>,
    contracts_label: &str,
    donation_date_col: &str,
    donation_amount_col: &str,
    donation_donor_col: &str,
    donation_recipient_col: &str,
    contract_date_col: &str,
    contract_vendor_col: &str,
    n_permutations: usize,
    min_donations: usize,
    p_threshold: f64,
    seed: Option<i64>,
) -> Result<Value, TimingError> {
    if n_permutations == 0 {
        return Err(TimingError::EmptyPermutations);
    }
    let mut rng = TimingRng::new(seed_u64(seed));

    let mut donor_to_vendors: HashMap<String, HashSet<String>> = HashMap::new();
    if let Some(rows) = cross_links {
        for row in rows {
            let left = cell(row, "left_name").to_string();
            let right = cell(row, "right_name").to_string();
            donor_to_vendors.entry(left).or_default().insert(right);
        }
    }
    let cross_active = cross_links.is_some();

    let mut vendor_to_award_dates: HashMap<String, Vec<NaiveDate>> = HashMap::new();
    let mut all_award_dates: Vec<NaiveDate> = Vec::new();
    for row in contracts {
        let Some(d) = parse_date(cell(row, contract_date_col)) else {
            continue;
        };
        vendor_to_award_dates
            .entry(cell(row, contract_vendor_col).trim().to_string())
            .or_default()
            .push(d);
        all_award_dates.push(d);
    }
    if all_award_dates.is_empty() {
        return Err(TimingError::NoAwardDates(
            contracts_label.to_string(),
            contract_date_col.to_string(),
        ));
    }
    let global_min = *all_award_dates.iter().min().expect("non-empty");
    let global_max = *all_award_dates.iter().max().expect("non-empty");

    let mut grouped: IndexMap<(String, String), Vec<(NaiveDate, f64)>> = IndexMap::new();
    for row in donations {
        let donor = cell(row, donation_donor_col).trim().to_string();
        let recip = cell(row, donation_recipient_col).trim().to_string();
        let date = parse_date(cell(row, donation_date_col));
        let amount = {
            let raw = cell(row, donation_amount_col);
            if raw.trim().is_empty() {
                0.0
            } else {
                raw.trim().parse::<f64>().unwrap_or(0.0)
            }
        };
        let Some(d) = date else { continue };
        if donor.is_empty() || recip.is_empty() {
            continue;
        }
        grouped.entry((donor, recip)).or_default().push((d, amount));
    }

    let mut results: Vec<Value> = Vec::new();
    let mut skipped: usize = 0;
    for ((donor, recip), records) in &grouped {
        if records.len() < min_donations {
            skipped += 1;
            continue;
        }
        if cross_active && !donor_to_vendors.contains_key(donor) {
            skipped += 1;
            continue;
        }
        let mut award_dates: Vec<NaiveDate> = vendor_to_award_dates
            .get(donor)
            .cloned()
            .unwrap_or_default();
        if award_dates.is_empty() {
            award_dates = vendor_to_award_dates
                .get(recip)
                .cloned()
                .unwrap_or_default();
        }
        if award_dates.is_empty() {
            if let Some(vendors) = donor_to_vendors.get(donor) {
                for vendor in vendors {
                    if let Some(dates) = vendor_to_award_dates.get(vendor) {
                        award_dates.extend(dates.iter().copied());
                    }
                }
            }
        }
        if award_dates.is_empty() {
            skipped += 1;
            continue;
        }

        let donation_dates: Vec<NaiveDate> = records.iter().map(|(d, _)| *d).collect();
        let observed = mean(
            &donation_dates
                .iter()
                .map(|d| nearest_distance(*d, &award_dates) as f64)
                .collect::<Vec<_>>(),
        );
        let permuted_means: Vec<f64> = (0..n_permutations)
            .map(|_| {
                permute_mean(
                    award_dates.len(),
                    &donation_dates,
                    global_min,
                    global_max,
                    &mut rng,
                )
            })
            .collect();
        let p_value = permuted_means.iter().filter(|m| **m <= observed).count() as f64
            / n_permutations as f64;
        let null_mean = mean(&permuted_means);
        let null_std = {
            let s = pstdev(&permuted_means);
            if s == 0.0 {
                1.0
            } else {
                s
            }
        };
        let effect_size = (null_mean - observed) / null_std;
        let total: f64 = records.iter().map(|(_, a)| *a).sum();

        results.push(json!({
            "donor": donor,
            "recipient": recip,
            "n_donations": records.len(),
            "n_award_dates": award_dates.len(),
            "observed_mean_days": py_round(observed, 2),
            "null_mean_days": py_round(null_mean, 2),
            "p_value": py_round(p_value, 4),
            "effect_size_sd": py_round(effect_size, 2),
            "significant": p_value < p_threshold,
            "total_donation_amount": py_round(total, 2),
        }));
    }

    results.sort_by(|a, b| {
        let pa = a.get("p_value").and_then(Value::as_f64).unwrap_or(0.0);
        let pb = b.get("p_value").and_then(Value::as_f64).unwrap_or(0.0);
        pa.partial_cmp(&pb).unwrap_or(std::cmp::Ordering::Equal)
    });

    let n_significant = results
        .iter()
        .filter(|r| {
            r.get("significant")
                .and_then(Value::as_bool)
                .unwrap_or(false)
        })
        .count();
    Ok(json!({
        "metadata": {
            "n_permutations": n_permutations,
            "min_donations": min_donations,
            "p_threshold": p_threshold,
            "seed": seed,
            "n_pairs_tested": results.len(),
            "n_pairs_skipped": skipped,
            "n_significant": n_significant,
            "observation_window": [global_min.to_string(), global_max.to_string()],
        },
        "results": results,
    }))
}

/// Upstream `analyze`: read inputs, run [`analyze_tables`], write `out_path`,
/// return the payload.
pub fn analyze(opts: &TimingOptions) -> Result<Value, TimingError> {
    let donations = read_csv(Path::new(&opts.donations_path))?;
    let contracts = read_csv(Path::new(&opts.contracts_path))?;
    let cross_rows: Option<Vec<CsvRow>> = match opts.cross_links_path.as_deref() {
        Some(p) => Some(read_csv(Path::new(p))?),
        None => None,
    };
    let payload = analyze_tables(
        &donations,
        &contracts,
        cross_rows.as_deref(),
        &opts.contracts_path,
        &opts.donation_date_col,
        &opts.donation_amount_col,
        &opts.donation_donor_col,
        &opts.donation_recipient_col,
        &opts.contract_date_col,
        &opts.contract_vendor_col,
        opts.n_permutations,
        opts.min_donations,
        opts.p_threshold,
        opts.seed,
    )?;
    let out = Path::new(&opts.out_path);
    if let Some(parent) = out.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    fs::write(
        out,
        serde_json::to_string_pretty(&payload).unwrap_or_else(|_| "{}".to_string()),
    )?;
    Ok(payload)
}

/// Upstream `print(f"Tested ...")` summary line.
pub fn summary_message(payload: &Value, out_path: &str) -> String {
    let meta = payload.get("metadata");
    let tested = meta
        .and_then(|m| m.get("n_pairs_tested"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let skipped = meta
        .and_then(|m| m.get("n_pairs_skipped"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let threshold = meta
        .and_then(|m| m.get("p_threshold"))
        .and_then(Value::as_f64)
        .unwrap_or(0.05);
    let n_significant = meta
        .and_then(|m| m.get("n_significant"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    format!(
        "Tested {tested} pairs ({skipped} skipped). Significant (p<{threshold}): {n_significant}. Wrote {out_path}"
    )
}
