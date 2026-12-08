//! Parity oracles for
//! `skills/productivity/microsoft-office/scripts/xlsx_recalc.py` @ a6d60ed.
//! Upstream oracle: `test_recalc_reports_json_both_ways`
//! (`tests/.../test_xlsx_skill.py:560`) — the absent-`soffice` branch by
//! hiding `PATH`, the convert branch only when LibreOffice exists. Here the
//! lookup and the spawn are seams, so every branch runs through the real
//! orchestration with fixture workbooks.

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use hermes_tools::xlsx_recalc::{
    absent_report, convert_argv, converted_output_path, count_cached_formulas, failure_report,
    missing_file_report, recalculate, resolve_dest, set_soffice_override_for_test, soffice_lookup,
    soffice_path_env, stderr_tail, success_report, RealSofficeRunner, RunOutcome, SofficeRunner,
    ABSENT_REASON, CONVERT_FILTER, DEFAULT_TIMEOUT_SECS, GUIDANCE,
};

fn tmp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir();
    static CTR: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = CTR.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    dir.join(format!("xrecalc_{n}_{name}"))
}

/// Minimal workbook: A3 `SUM(A1:A2)` cached as 5, A4 formula with no
/// cached value. Mirrors the oracle spec
/// (`cells: {"A3": {"formula": "SUM(A1:A2)"}}`).
fn write_calc_book(path: &Path) {
    let workbook = r#"<?xml version="1.0" encoding="UTF-8"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="R" sheetId="1" r:id="rId1"/></sheets></workbook>"#;
    let rels = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#;
    let sheet = r#"<?xml version="1.0" encoding="UTF-8"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1"><v>2</v></c></row><row r="2"><c r="A2"><v>3</v></c></row><row r="3"><c r="A3"><f>SUM(A1:A2)</f><v>5</v></c></row><row r="4"><c r="A4"><f>B1</f></c></row></sheetData></worksheet>"#;
    let file = fs::File::create(path).expect("create book");
    let mut zf = zip::ZipWriter::new(file);
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    zf.start_file("xl/workbook.xml", opts).unwrap();
    zf.write_all(workbook.as_bytes()).unwrap();
    zf.start_file("xl/_rels/workbook.xml.rels", opts).unwrap();
    zf.write_all(rels.as_bytes()).unwrap();
    zf.start_file("xl/worksheets/sheet1.xml", opts).unwrap();
    zf.write_all(sheet.as_bytes()).unwrap();
    zf.finish().unwrap();
}

/// Runner that replays a successful `soffice` convert: copies `src` (last
/// argv element) to `<outdir>/<stem>.xlsx`, like the real converter would.
struct CopyRunner;

impl SofficeRunner for CopyRunner {
    fn run(
        &self,
        _exe: &Path,
        args: &[String],
        _home: &Path,
        _path_env: &str,
        _timeout: std::time::Duration,
    ) -> std::io::Result<RunOutcome> {
        let outdir = args
            .windows(2)
            .find(|w| w[0] == "--outdir")
            .map(|w| w[1].clone())
            .expect("outdir in argv");
        let src = args.last().cloned().expect("src in argv");
        let stem = Path::new(&src)
            .file_stem()
            .expect("stem")
            .to_string_lossy()
            .into_owned();
        fs::copy(&src, Path::new(&outdir).join(format!("{stem}.xlsx"))).unwrap();
        Ok(RunOutcome {
            code: 0,
            stderr: String::new(),
        })
    }
}

struct FailRunner {
    code: i32,
    stderr: String,
}

impl SofficeRunner for FailRunner {
    fn run(
        &self,
        _exe: &Path,
        _args: &[String],
        _home: &Path,
        _path_env: &str,
        _timeout: std::time::Duration,
    ) -> std::io::Result<RunOutcome> {
        Ok(RunOutcome {
            code: self.code,
            stderr: self.stderr.clone(),
        })
    }
}

#[test]
fn absent_report_shape_matches_upstream() {
    // Oracle: `absent["recalculated"] is False and "soffice" in
    // absent["reason"]`, plus `guidance`.
    let v = absent_report();
    assert_eq!(v["ok"], true);
    assert_eq!(v["recalculated"], false);
    assert!(v["reason"].as_str().unwrap().contains("soffice"));
    assert_eq!(v["reason"].as_str().unwrap(), ABSENT_REASON);
    assert_eq!(v["guidance"].as_str().unwrap(), GUIDANCE);
}

#[test]
fn defaults_and_filter_match_upstream_cli() {
    assert_eq!(DEFAULT_TIMEOUT_SECS, 180);
    assert_eq!(CONVERT_FILTER, "xlsx:Calc MS Excel 2007 XML");
}

#[test]
fn argv_matches_upstream_subprocess_list() {
    let argv = convert_argv(
        Path::new("/usr/bin/soffice"),
        Path::new("/w/book.xlsx"),
        Path::new("/w/tmp"),
    );
    let text: Vec<&str> = argv.iter().map(String::as_str).collect();
    assert_eq!(
        text,
        vec![
            "/usr/bin/soffice",
            "--headless",
            "--calc",
            "--convert-to",
            "xlsx:Calc MS Excel 2007 XML",
            "--outdir",
            "/w/tmp",
            "/w/book.xlsx",
        ]
    );
}

#[test]
fn child_env_matches_upstream() {
    // Upstream: `env={"HOME": tmp, "PATH": parent + ":/usr/bin:/bin"}`.
    assert_eq!(
        soffice_path_env(Path::new("/opt/lo/soffice")),
        "/opt/lo:/usr/bin:/bin"
    );
}

#[test]
fn produced_and_dest_paths_match_upstream() {
    assert_eq!(
        converted_output_path(Path::new("/w/tmp"), Path::new("/w/book.xlsx")),
        PathBuf::from("/w/tmp/book.xlsx")
    );
    // No `--out`: replace the input.
    assert_eq!(
        resolve_dest(Path::new("/w/book.xlsx"), None),
        PathBuf::from("/w/book.xlsx")
    );
    // `--out`: write there instead.
    assert_eq!(
        resolve_dest(
            Path::new("/w/book.xlsx"),
            Some(Path::new("/w/calced.xlsx"))
        ),
        PathBuf::from("/w/calced.xlsx")
    );
}

#[test]
fn stderr_tail_strips_and_keeps_last_500_chars() {
    assert_eq!(stderr_tail("  boom  "), "boom");
    assert_eq!(stderr_tail(""), "");
    let long = format!("  {}  ", "e".repeat(600));
    let tail = stderr_tail(&long);
    assert_eq!(tail.chars().count(), 500);
    assert_eq!(tail, "e".repeat(500));
    let report = failure_report(&tail);
    assert_eq!(report["ok"], false);
    assert_eq!(report["error"], "soffice conversion failed");
    assert_eq!(report["stderr"], serde_json::Value::String("e".repeat(500)));
}

#[test]
fn count_cached_formulas_matches_oracle_shape() {
    // Oracle convert branch: `formula_cells == 1`, `with_cached_values == 1`.
    let book = tmp("calc.xlsx");
    write_calc_book(&book);
    let (formulas, cached) = count_cached_formulas(&book).expect("count");
    // Fixture adds one uncached formula (A4) on top of the oracle shape.
    assert_eq!((formulas, cached), (2, 1));
}

#[test]
fn count_rejects_non_workbook() {
    let bad = tmp("bad.xlsx");
    fs::write(&bad, b"not a zip").unwrap();
    assert!(count_cached_formulas(&bad).is_err());
}

#[test]
fn recalculate_missing_file_exits_1_on_stderr() {
    let missing = tmp("nope.xlsx");
    let _ = fs::remove_file(&missing);
    let (code, stdout, stderr) =
        recalculate(&missing, None, DEFAULT_TIMEOUT_SECS, &RealSofficeRunner);
    assert_eq!(code, 1);
    assert!(stdout.is_none());
    let err = stderr.expect("stderr json");
    assert_eq!(err["ok"], false);
    assert!(err["error"].as_str().unwrap().contains("no such file"));
    assert_eq!(err, missing_file_report(&missing));
}

#[test]
fn recalculate_without_soffice_exits_0_uncalculated() {
    // Oracle absent branch: returncode 0, `recalculated is False`.
    set_soffice_override_for_test(Some(None));
    let book = tmp("absent.xlsx");
    write_calc_book(&book);
    let (code, stdout, stderr) =
        recalculate(&book, None, DEFAULT_TIMEOUT_SECS, &RealSofficeRunner);
    set_soffice_override_for_test(None);
    assert_eq!(code, 0);
    assert!(stderr.is_none());
    let v = stdout.expect("stdout json");
    assert_eq!(v["recalculated"], false);
    assert!(v["reason"].as_str().unwrap().contains("soffice"));
}

#[test]
fn recalculate_success_copies_and_counts() {
    set_soffice_override_for_test(Some(Some(PathBuf::from("/fake/soffice"))));
    let book = tmp("src.xlsx");
    write_calc_book(&book);
    let out = tmp("calced.xlsx");
    let (code, stdout, stderr) = recalculate(&book, Some(&out), 300, &CopyRunner);
    set_soffice_override_for_test(None);
    assert_eq!(code, 0);
    assert!(stderr.is_none());
    let v = stdout.expect("stdout json");
    assert_eq!(v["ok"], true);
    assert_eq!(v["recalculated"], true);
    assert_eq!(v["formula_cells"], 2);
    assert_eq!(v["with_cached_values"], 1);
    assert!(out.exists(), "--out copy must land");
    assert_eq!(
        v,
        success_report(&out.to_string_lossy(), 2, 1),
        "report shape must equal the success constructor"
    );
}

#[test]
fn recalculate_nonzero_exit_reports_soffice_failure() {
    set_soffice_override_for_test(Some(Some(PathBuf::from("/fake/soffice"))));
    let book = tmp("fail.xlsx");
    write_calc_book(&book);
    let runner = FailRunner {
        code: 1,
        stderr: "  conversion blew up  ".to_string(),
    };
    let (code, stdout, stderr) = recalculate(&book, None, 60, &runner);
    set_soffice_override_for_test(None);
    assert_eq!(code, 1);
    assert!(stdout.is_none());
    let err = stderr.expect("stderr json");
    assert_eq!(err["ok"], false);
    assert_eq!(err["error"], "soffice conversion failed");
    assert_eq!(err["stderr"], "conversion blew up");
}

#[test]
fn recalculate_missing_produced_file_is_failure() {
    // Exit 0 but no `<stem>.xlsx` in the outdir: same failure branch.
    set_soffice_override_for_test(Some(Some(PathBuf::from("/fake/soffice"))));
    let book = tmp("noconvert.xlsx");
    write_calc_book(&book);
    let runner = FailRunner {
        code: 0,
        stderr: String::new(),
    };
    let (code, stdout, stderr) = recalculate(&book, None, 60, &runner);
    set_soffice_override_for_test(None);
    assert_eq!(code, 1);
    assert!(stdout.is_none());
    assert_eq!(stderr.expect("stderr json")["error"], "soffice conversion failed");
}

#[test]
fn soffice_lookup_override_drives_both_branches() {
    set_soffice_override_for_test(Some(None));
    assert_eq!(soffice_lookup(), None);
    set_soffice_override_for_test(Some(Some(PathBuf::from("/fake/soffice"))));
    assert_eq!(soffice_lookup(), Some(PathBuf::from("/fake/soffice")));
    set_soffice_override_for_test(None);
}
