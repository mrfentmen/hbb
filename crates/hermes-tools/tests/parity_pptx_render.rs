//! Parity oracles for
//! `skills/productivity/microsoft-office/scripts/pptx_render.py` @ a6d60ed.
//!
//! Mirrors the oracles in upstream
//! `skills/productivity/microsoft-office/tests/test_powerpoint_skill.py`
//! (`test_render_all_slides`: rendered PNGs carry PNG magic when both
//! tools exist, else `rendered: false` with `missing` and `guidance`;
//! `test_render_help_flag`: CLI defaults). The lookup tests drive the
//! override seam (same shape as `read_extract`'s pdftotext seam); the
//! end-to-end test drives the REAL spawn path through fake executables.
//! Tier: `unit`.

use std::path::PathBuf;
use std::sync::Mutex;

use hermes_tools::pptx_render::{
    collect_rendered_files, find_produced_pdfs, find_tools, missing_for, out_prefix_for,
    output_to_json, render, select_splitter, set_soffice_override_for_test,
    set_splitter_override_for_test, soffice_command_line, splitter_command_line,
    splitter_tool_name, RenderError, RenderOutput, DEFAULT_DPI, DEFAULT_OUTDIR,
    DEFAULT_PREFIX, GUIDANCE, MISSING_SPLITTER_LABEL,
};

/// Serializes every test in this binary: the tool lookups are process-global.
static LOCK: Mutex<()> = Mutex::new(());

fn tmp(name: &str) -> PathBuf {
    static CTR: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = CTR.fetch_add(1, std::sync::atomic::AtomicU64::Relaxed);
    std::env::temp_dir().join(format!("prr_{n}_{name}"))
}

#[test]
fn cli_defaults_match_upstream_argparse() {
    // pptx_render.py: --outdir render, --prefix slide, --dpi 100.
    assert_eq!(DEFAULT_OUTDIR, "render");
    assert_eq!(DEFAULT_PREFIX, "slide");
    assert_eq!(DEFAULT_DPI, 100);
}

#[test]
fn missing_labels_match_find_tools() {
    // pptx_render.py find_tools: "soffice", "pdftoppm (or pdftocairo)".
    assert_eq!(
        missing_for(false, false),
        vec!["soffice".to_string(), "pdftoppm (or pdftocairo)".to_string()]
    );
    assert_eq!(missing_for(false, true), vec!["soffice".to_string()]);
    assert_eq!(
        missing_for(true, false),
        vec![MISSING_SPLITTER_LABEL.to_string()]
    );
    assert!(missing_for(true, true).is_empty());
}

#[test]
fn find_tools_reports_both_missing_with_guidance_shape() {
    // ORACLE: test_render_all_slides no-tools arm — rendered false with
    // missing + guidance (the script still exits 0).
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    set_soffice_override_for_test(Some(None));
    set_splitter_override_for_test(Some(None));
    let tools = find_tools();
    assert!(tools.soffice.is_none());
    assert!(tools.splitter.is_none());
    assert_eq!(tools.missing.len(), 2);
    let out = render(
        PathBuf::from("deck.pptx").as_path(),
        PathBuf::from("render").as_path(),
        "slide",
        100,
    )
    .expect("missing tools degrade, not error");
    let RenderOutput::MissingTools { missing } = &out else {
        panic!("expected MissingTools, got {out:?}");
    };
    assert_eq!(missing.len(), 2);
    let json = output_to_json(&out);
    assert_eq!(json.get("rendered").and_then(|v| v.as_bool()), Some(false));
    assert!(json.get("missing").and_then(|v| v.as_array()).is_some());
    let guidance = json
        .get("guidance")
        .and_then(|v| v.as_str())
        .expect("guidance");
    assert!(guidance.contains("LibreOffice"), "{guidance}");
    assert!(guidance.contains("pptx_read.py --outline"), "{guidance}");
    assert_eq!(guidance, GUIDANCE);
    set_soffice_override_for_test(None);
    set_splitter_override_for_test(None);
}

#[test]
fn missing_soffice_only_names_soffice() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    set_soffice_override_for_test(Some(None));
    set_splitter_override_for_test(Some(Some(tmp("fake_splitter"))));
    let tools = find_tools();
    assert_eq!(tools.missing, vec!["soffice".to_string()]);
    set_soffice_override_for_test(None);
    set_splitter_override_for_test(None);
}

#[test]
fn select_splitter_prefers_pdftoppm() {
    // pptx_render.py: shutil.which("pdftoppm") or shutil.which("pdftocairo").
    let ppm = Some(PathBuf::from("/usr/bin/pdftoppm"));
    let cairo = Some(PathBuf::from("/usr/bin/pdftocairo"));
    assert_eq!(select_splitter(ppm.clone(), cairo.clone()), ppm);
    assert_eq!(select_splitter(None, cairo.clone()), cairo);
    assert_eq!(select_splitter(None, None), None);
}

#[test]
fn soffice_argv_matches_upstream() {
    // [soffice, --headless, --convert-to, pdf, --outdir, tmp, pptx].
    let argv = soffice_command_line(
        PathBuf::from("/usr/bin/soffice").as_path(),
        PathBuf::from("/tmp/xyz").as_path(),
        PathBuf::from("deck.pptx").as_path(),
    );
    assert_eq!(
        argv,
        vec![
            "/usr/bin/soffice",
            "--headless",
            "--convert-to",
            "pdf",
            "--outdir",
            "/tmp/xyz",
            "deck.pptx"
        ]
    );
}

#[test]
fn splitter_argv_matches_upstream() {
    // [splitter, -png, -r, str(dpi), pdf, out_prefix].
    let argv = splitter_command_line(
        PathBuf::from("/usr/bin/pdftoppm").as_path(),
        100,
        PathBuf::from("/tmp/xyz/fake.pdf").as_path(),
        PathBuf::from("render/slide").as_path(),
    );
    assert_eq!(
        argv,
        vec![
            "/usr/bin/pdftoppm",
            "-png",
            "-r",
            "100",
            "/tmp/xyz/fake.pdf",
            "render/slide"
        ]
    );
}

#[test]
fn error_text_matches_system_exit_messages() {
    // pptx_render.py SystemExit arms, byte-identical.
    let err = RenderError::SofficeFailed {
        stderr: "boom".to_string(),
    };
    assert_eq!(err.to_string(), "soffice PDF conversion failed: boom");
    let err = RenderError::SplitterFailed {
        tool: "pdftocairo".to_string(),
        stderr: "boom".to_string(),
    };
    assert_eq!(err.to_string(), "pdftocairo failed: boom");
    // The splitter arm names the basename, not the full path.
    assert_eq!(
        splitter_tool_name(PathBuf::from("/usr/bin/pdftocairo").as_path()),
        "pdftocairo"
    );
    assert_eq!(
        splitter_tool_name(PathBuf::from("/usr/bin/pdftoppm").as_path()),
        "pdftoppm"
    );
}

#[test]
fn rendered_files_collect_sorted_png_only() {
    // Upstream sorted(glob(out_prefix + "*.png")).
    let dir = tmp("collect");
    std::fs::create_dir_all(&dir).expect("mkdir");
    for name in ["slide-2.png", "slide-1.png", "slide.txt", "other.png"] {
        std::fs::write(dir.join(name), b"x").expect("write");
    }
    let got = collect_rendered_files(&out_prefix_for(&dir, "slide"));
    assert_eq!(
        got,
        vec![
            dir.join("slide-1.png").to_string_lossy().into_owned(),
            dir.join("slide-2.png").to_string_lossy().into_owned(),
        ]
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn produced_pdfs_collect_sorted_pdf_only() {
    // Upstream glob(tmp/*.pdf): first PDF wins via pdfs[0].
    let dir = tmp("pdfs");
    std::fs::create_dir_all(&dir).expect("mkdir");
    for name in ["b.pdf", "a.pdf", "note.txt"] {
        std::fs::write(dir.join(name), b"x").expect("write");
    }
    let got = find_produced_pdfs(&dir);
    assert_eq!(got, vec![dir.join("a.pdf"), dir.join("b.pdf")]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn success_json_shape_matches_upstream_dict() {
    // {"rendered": true, "files": [...]}.
    let out = RenderOutput::Rendered { files: vec!["render/slide-1.png".to_string()] };
    let json = output_to_json(&out);
    assert_eq!(json.get("rendered").and_then(|v| v.as_bool()), Some(true));
    assert_eq!(
        json.get("files")
            .and_then(|v| v.as_array())
            .map(|a| a.len()),
        Some(1)
    );
}

#[cfg(unix)]
fn fake_executable(name: &str, body: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let p = tmp(name);
    std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).expect("write");
    let mut perm = std::fs::metadata(&p).expect("meta").permissions();
    perm.set_mode(0o755);
    std::fs::set_permissions(&p, perm).expect("chmod");
    p
}

#[cfg(unix)]
#[test]
fn end_to_end_fake_tools_render_pngs_with_magic() {
    // ORACLE: test_render_all_slides tools-present arm — one PNG per
    // slide, each starting with PNG magic. Fake binaries drive the REAL
    // spawn path (no mocks): the fake soffice drops a PDF into the
    // --outdir it is given, the fake splitter writes two PNGs.
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let soffice = fake_executable(
        "fake_soffice",
        r#"out=""; prev=""; for a in "$@"; do if [ "$prev" = "--outdir" ]; then out="$a"; fi; prev="$a"; done; echo "%PDF-1.4 fake" > "$out/fake.pdf""#,
    );
    let splitter = fake_executable(
        "fake_splitter",
        r#"prefix=""; for a in "$@"; do prefix="$a"; done; printf '\211PNG\r\n\032\none' > "${prefix}-1.png"; printf '\211PNG\r\n\032\ntwo' > "${prefix}-2.png""#,
    );
    set_soffice_override_for_test(Some(Some(soffice)));
    set_splitter_override_for_test(Some(Some(splitter)));
    let out_dir = tmp("render_out");
    let out = render(
        PathBuf::from("deck.pptx").as_path(),
        &out_dir,
        "slide",
        100,
    )
    .expect("fake tools render");
    let RenderOutput::Rendered { files } = &out else {
        panic!("expected Rendered, got {out:?}");
    };
    assert_eq!(files.len(), 2, "{files:?}");
    assert!(files[0].ends_with("slide-1.png"), "{files:?}");
    assert!(files[1].ends_with("slide-2.png"), "{files:?}");
    for png in files {
        let bytes = std::fs::read(png).expect("read png");
        assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
    }
    let json = output_to_json(&out);
    assert_eq!(json.get("rendered").and_then(|v| v.as_bool()), Some(true));
    set_soffice_override_for_test(None);
    set_splitter_override_for_test(None);
    let _ = std::fs::remove_dir_all(&out_dir);
}
