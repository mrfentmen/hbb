//! Shared PDF page-rasterizer request model, ported from
//! `skills/productivity/pdf/scripts/_raster.py` @ a6d60ed.
//!
//! Upstream renders one 1-based page to a PIL Image through a preference
//! ordered fallback chain (`pypdfium2` -> `pdftoppm`) and returns `None`
//! when no backend is usable. Errors for an out-of-range page (or a failing
//! `pdftoppm` invocation) raise `ValueError`; the loop does not swallow a
//! backend error to try the next backend.
//!
//! DOCUMENTED DIVERGENCE: `Cargo.toml` is frozen and provides no PDF render
//! library (no pypdfium2 equivalent, no image type), so actual rendering
//! stays behind the [`RasterBackend`] executor seam, implemented by a future
//! caller crate. Everything testable without a renderer lives here: backend
//! preference order, install hints (verbatim), request validation, DPI scale,
//! the `pdftoppm` argv builder, and first-available selection with
//! fail-fast error propagation.

use std::fmt;
use std::path::{Path, PathBuf};

/// Default render DPI used by `rasterize_page` and `pdf_page_image.py`.
pub const DEFAULT_DPI: u32 = 150;

/// Usable rasterizer backends, in upstream preference order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RasterBackendKind {
    /// `pypdfium2` Python package (preferred when importable).
    Pypdfium2,
    /// `pdftoppm` from poppler-utils (used when on `PATH`).
    Pdftoppm,
}

impl RasterBackendKind {
    /// Backend name as used by upstream (`available_backends` entries).
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Pypdfium2 => "pypdfium2",
            Self::Pdftoppm => "pdftoppm",
        }
    }
}

impl fmt::Display for RasterBackendKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Names of usable backends in preference order, mirroring
/// `available_backends()`. Probe results are injected (Python import /
/// `PATH` lookup belongs to the caller) so this stays pure and testable.
pub fn available_backends(has_pypdfium2: bool, has_pdftoppm: bool) -> Vec<RasterBackendKind> {
    let mut backends = Vec::with_capacity(2);
    if has_pypdfium2 {
        backends.push(RasterBackendKind::Pypdfium2);
    }
    if has_pdftoppm {
        backends.push(RasterBackendKind::Pdftoppm);
    }
    backends
}

/// First usable backend, if any. Upstream tries backends in order and the
/// first present backend decides the result.
pub fn first_available(
    has_pypdfium2: bool,
    has_pdftoppm: bool,
) -> Option<RasterBackendKind> {
    available_backends(has_pypdfium2, has_pdftoppm)
        .into_iter()
        .next()
}

/// Install hints returned when no backend is available, verbatim from
/// `missing_hints()`.
pub fn missing_hints() -> [&'static str; 2] {
    [
        "pypdfium2: rerun with the documents interpreter $PY from the pdf skill's Prerequisites setup block",
        "poppler-utils (provides pdftoppm), e.g. apt-get install poppler-utils",
    ]
}

/// Validated request for rendering one 1-based page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RasterRequest {
    pdf_path: String,
    page: u32,
    dpi: u32,
    password: Option<String>,
}

impl RasterRequest {
    /// Build a request. `page` is 1-based; `dpi` must be positive;
    /// `pdf_path` must be non-empty. Range checks against the document
    /// length happen in the backend (which knows the page count).
    pub fn new(
        pdf_path: impl Into<String>,
        page: u32,
        dpi: u32,
        password: Option<String>,
    ) -> Result<Self, RasterError> {
        let pdf_path = pdf_path.into();
        if pdf_path.is_empty() {
            return Err(RasterError::InvalidRequest(
                "pdf_path must not be empty".to_string(),
            ));
        }
        if page == 0 {
            return Err(RasterError::InvalidRequest(format!(
                "page {page} out of range: pages are 1-based"
            )));
        }
        if dpi == 0 {
            return Err(RasterError::InvalidRequest(
                "dpi must be positive".to_string(),
            ));
        }
        Ok(Self {
            pdf_path,
            page,
            dpi,
            password: password.filter(|p| !p.is_empty()),
        })
    }

    pub fn pdf_path(&self) -> &str {
        &self.pdf_path
    }

    pub fn page(&self) -> u32 {
        self.page
    }

    pub fn dpi(&self) -> u32 {
        self.dpi
    }

    pub fn password(&self) -> Option<&str> {
        self.password.as_deref()
    }
}

/// Render scale factor for a DPI, mirroring `render(scale=dpi / 72.0)`.
pub fn scale_for_dpi(dpi: u32) -> f64 {
    f64::from(dpi) / 72.0
}

/// Build the `pdftoppm` argv for one page, mirroring `_via_pdftoppm`:
/// `pdftoppm -png -r <dpi> -f <page> -l <page> [-upw <password>] <pdf> <prefix>`.
pub fn pdftoppm_argv(request: &RasterRequest, prefix: &Path) -> Vec<String> {
    let mut cmd = vec![
        "pdftoppm".to_string(),
        "-png".to_string(),
        "-r".to_string(),
        request.dpi().to_string(),
        "-f".to_string(),
        request.page().to_string(),
        "-l".to_string(),
        request.page().to_string(),
    ];
    if let Some(password) = request.password() {
        cmd.push("-upw".to_string());
        cmd.push(password.to_string());
    }
    cmd.push(request.pdf_path().to_string());
    cmd.push(prefix.to_string_lossy().into_owned());
    cmd
}

/// Successful render metadata. The pixel buffer itself is produced by the
/// [`RasterBackend`] implementor (upstream returns a PIL Image); the crate
/// boundary carries the PNG path the backend wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RasterSuccess {
    pub backend: RasterBackendKind,
    pub png_path: PathBuf,
}

/// Errors mirroring upstream `ValueError` cases plus the no-backend case
/// (`rasterize_page` returning `None`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RasterError {
    /// No backend usable; caller should surface [`missing_hints`].
    NoBackend,
    /// Request failed validation before reaching a backend.
    InvalidRequest(String),
    /// Page out of range, or `pdftoppm` produced no image for the page.
    PageOutOfRange(String),
    /// Backend invocation failed (`pdftoppm` non-zero exit and stderr).
    BackendFailed(String),
}

impl fmt::Display for RasterError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoBackend => write!(f, "no rasterizer backend available"),
            Self::InvalidRequest(message)
            | Self::PageOutOfRange(message)
            | Self::BackendFailed(message) => write!(f, "{message}"),
        }
    }
}

impl std::error::Error for RasterError {}

/// Executor seam for actual page rendering. Implementors wrap `pypdfium2`
/// (or equivalent) and `pdftoppm` invocation; selection order and error
/// semantics follow [`render_one_page`].
pub trait RasterBackend {
    fn kind(&self) -> RasterBackendKind;

    fn rasterize(&self, request: &RasterRequest) -> Result<RasterSuccess, RasterError>;
}

/// Render via the first backend in `order`, mirroring `rasterize_page`:
/// `None` when the order is empty, otherwise the first backend decides.
/// Backend errors propagate; there is no cross-backend retry, matching the
/// upstream loop whose `raise` paths are uncaught.
pub fn render_one_page(
    request: &RasterRequest,
    order: &[&dyn RasterBackend],
) -> Result<Option<RasterSuccess>, RasterError> {
    let Some(first) = order.first() else {
        return Ok(None);
    };
    first.rasterize(request).map(Some)
}
