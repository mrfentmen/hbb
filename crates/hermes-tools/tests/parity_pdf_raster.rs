//! Parity oracles for `skills/productivity/pdf/scripts/_raster.py` @ a6d60ed.
//! Observable contract is the fallback chain and its error semantics, also
//! exercised by `skills/productivity/pdf/tests/test_pdf_skill.py`
//! (`test_page_image_export`, `test_page_image_bad_range`,
//! `test_form_layout_overlay`): `available_backends` preference order,
//! `missing_hints` content, 1-based page validation, fail-fast backend
//! errors, and `None` when no backend is usable.

use hermes_tools::pdf_raster::{
    available_backends, first_available, missing_hints, pdftoppm_argv, render_one_page,
    scale_for_dpi, RasterBackend, RasterBackendKind, RasterError, RasterRequest, RasterSuccess,
    DEFAULT_DPI,
};
use std::path::PathBuf;

struct OkBackend {
    kind: RasterBackendKind,
}

impl RasterBackend for OkBackend {
    fn kind(&self) -> RasterBackendKind {
        self.kind
    }

    fn rasterize(&self, request: &RasterRequest) -> Result<RasterSuccess, RasterError> {
        Ok(RasterSuccess {
            backend: self.kind,
            png_path: PathBuf::from(format!("/tmp/page{:03}.png", request.page())),
        })
    }
}

struct FailingBackend {
    kind: RasterBackendKind,
    error: RasterError,
}

impl RasterBackend for FailingBackend {
    fn kind(&self) -> RasterBackendKind {
        self.kind
    }

    fn rasterize(&self, _request: &RasterRequest) -> Result<RasterSuccess, RasterError> {
        Err(self.error.clone())
    }
}

fn request() -> RasterRequest {
    RasterRequest::new("report.pdf", 2, DEFAULT_DPI, None).expect("valid request")
}

#[test]
fn backend_preference_order_is_pdfium_then_pdftoppm() {
    assert_eq!(
        available_backends(true, true),
        vec![RasterBackendKind::Pypdfium2, RasterBackendKind::Pdftoppm]
    );
    assert_eq!(
        available_backends(true, false),
        vec![RasterBackendKind::Pypdfium2]
    );
    assert_eq!(
        available_backends(false, true),
        vec![RasterBackendKind::Pdftoppm]
    );
    assert!(available_backends(false, false).is_empty());
}

#[test]
fn first_available_picks_pdfium_over_pdftoppm() {
    assert_eq!(
        first_available(true, true),
        Some(RasterBackendKind::Pypdfium2)
    );
    assert_eq!(first_available(false, true), Some(RasterBackendKind::Pdftoppm));
    assert_eq!(first_available(false, false), None);
}

#[test]
fn missing_hints_name_both_backends() {
    let hints = missing_hints();
    assert_eq!(hints.len(), 2);
    assert!(hints[0].contains("pypdfium2"));
    assert!(hints[0].contains("$PY"));
    assert!(hints[1].contains("pdftoppm"));
    assert!(hints[1].contains("poppler-utils"));
}

#[test]
fn default_dpi_matches_upstream_and_scales_from_72() {
    assert_eq!(DEFAULT_DPI, 150);
    let scale = scale_for_dpi(150);
    assert!((scale - 150.0 / 72.0).abs() < 1e-12);
    assert!((scale_for_dpi(72) - 1.0).abs() < 1e-12);
}

#[test]
fn request_rejects_zero_page_zero_dpi_and_empty_path() {
    assert!(matches!(
        RasterRequest::new("a.pdf", 0, 150, None),
        Err(RasterError::InvalidRequest(_))
    ));
    assert!(matches!(
        RasterRequest::new("a.pdf", 1, 0, None),
        Err(RasterError::InvalidRequest(_))
    ));
    assert!(matches!(
        RasterRequest::new("", 1, 150, None),
        Err(RasterError::InvalidRequest(_))
    ));
}

#[test]
fn pdftoppm_argv_orders_flags_before_pdf_and_prefix() {
    let request = request();
    let argv = pdftoppm_argv(&request, std::path::Path::new("/tmp/pg/page"));
    assert_eq!(
        argv,
        vec![
            "pdftoppm",
            "-png",
            "-r",
            "150",
            "-f",
            "2",
            "-l",
            "2",
            "report.pdf",
            "/tmp/pg/page",
        ]
    );
}

#[test]
fn pdftoppm_argv_inserts_password_flag_when_set() {
    let request =
        RasterRequest::new("enc.pdf", 1, 72, Some("s3cret".to_string())).expect("valid request");
    let argv = pdftoppm_argv(&request, std::path::Path::new("/tmp/pg/page"));
    assert_eq!(
        argv,
        vec![
            "pdftoppm",
            "-png",
            "-r",
            "72",
            "-f",
            "1",
            "-l",
            "1",
            "-upw",
            "s3cret",
            "enc.pdf",
            "/tmp/pg/page",
        ]
    );
}

#[test]
fn render_with_no_backend_returns_none() {
    let request = request();
    assert_eq!(
        render_one_page(&request, &[]).expect("no-backend is Ok(None)"),
        None
    );
}

#[test]
fn render_uses_first_backend_and_reports_its_kind() {
    let request = request();
    let pdfium = OkBackend {
        kind: RasterBackendKind::Pypdfium2,
    };
    let ppm = OkBackend {
        kind: RasterBackendKind::Pdftoppm,
    };
    let order: Vec<&dyn RasterBackend> = vec![&pdfium, &ppm];
    let success = render_one_page(&request, &order)
        .expect("render succeeds")
        .expect("first backend renders");
    assert_eq!(success.backend, RasterBackendKind::Pypdfium2);
}

#[test]
fn backend_page_error_propagates_without_fallback() {
    // Upstream `_via_pdfium` / `_via_pdftoppm` raise; `rasterize_page`
    // never catches to try the next backend.
    let request = request();
    let failing = FailingBackend {
        kind: RasterBackendKind::Pypdfium2,
        error: RasterError::PageOutOfRange("page 2 out of range 1-1".to_string()),
    };
    let fallback = OkBackend {
        kind: RasterBackendKind::Pdftoppm,
    };
    let order: Vec<&dyn RasterBackend> = vec![&failing, &fallback];
    assert!(matches!(
        render_one_page(&request, &order),
        Err(RasterError::PageOutOfRange(_))
    ));
}

#[test]
fn backend_failure_message_carries_stderr() {
    let request = request();
    let failing = FailingBackend {
        kind: RasterBackendKind::Pdftoppm,
        error: RasterError::BackendFailed("pdftoppm failed: syntax error".to_string()),
    };
    let order: Vec<&dyn RasterBackend> = vec![&failing];
    let error = render_one_page(&request, &order).expect_err("backend failed");
    assert_eq!(error.to_string(), "pdftoppm failed: syntax error");
}
