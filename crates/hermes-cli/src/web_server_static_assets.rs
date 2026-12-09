//! Static asset lookups the SPA catch-all must not answer with
//! `index.html`.
//!
//! PARITY: `hermes_cli/web_server_static_assets.py` @ a6d60ed (whole
//! module). The dashboard loads its bundled fonts (the terminal face)
//! from `/fonts/` and `/fonts-terminal/`. Those files ship in the
//! dashboard's `web/public` tree, which the dashboard build copies
//! into its own dist, but the Webapp serves `apps/desktop/dist-webapp`
//! and has no `fonts/` dir. A font missing from the served dist is
//! read from the packaged dashboard dist (`HERMES_WEB_DIST` /
//! `web_dist`, which is all a Nix or wheel install ships, since those
//! exclude `web/`), then from a source checkout's `web/public`.

use std::path::{Path, PathBuf};

/// Requests under these prefixes are files, never client-side routes,
/// so a miss is a 404 rather than the SPA shell (a font answered with
/// HTML renders in a fallback face, silently).
///
/// PARITY: `STATIC_ASSET_PREFIXES`.
pub const STATIC_ASSET_PREFIXES: &[&str] = &["assets/", "ds-assets/", "fonts/", "fonts-terminal/"];

/// Root page icons answer without sign-in, so a missing (or out-of-dist)
/// icon must be a 404, not the SPA shell served anonymously.
///
/// PARITY: `STATIC_ASSET_FILES`.
pub const STATIC_ASSET_FILES: &[&str] = &["apple-touch-icon.png", "favicon.ico"];

/// The font folders `public_font_file` searches.
///
/// PARITY: `_PUBLIC_FONT_DIRS`.
pub const PUBLIC_FONT_DIRS: &[&str] = &["fonts", "fonts-terminal"];

/// Whether *full_path* is a static asset the catch-all must not SPA.
///
/// PARITY: `is_static_asset_path`.
pub fn is_static_asset_path(full_path: &str) -> bool {
    STATIC_ASSET_FILES.contains(&full_path) || STATIC_ASSET_PREFIXES.iter().any(|p| full_path.starts_with(p))
}

/// The served dist's copy of `fonts/<name>` (or `fonts-terminal/<name>`),
/// else the packaged dashboard dist's, else the `web/public` copy the
/// dashboard build takes it from; `None` when none has it. Names with a
/// separator are refused by the resolve-inside-root check (a `../`
/// font name never escapes its folder).
///
/// PARITY: `public_font_file` — `_WEB_PUBLIC` is the source checkout's
/// `web/public` under the project root, injected here.
pub fn public_font_file(
    dist: &Path,
    dashboard_dist: &Path,
    web_public: &Path,
    full_path: &str,
) -> Option<PathBuf> {
    let (folder, name) = full_path.split_once('/')?;
    if !PUBLIC_FONT_DIRS.contains(&folder) || name.is_empty() {
        return None;
    }
    for root in [dist.join(folder), dashboard_dist.join(folder), web_public.join(folder)] {
        let candidate = root.join(name);
        if candidate.is_file() && is_relative_to(&candidate, &root) {
            return Some(candidate);
        }
    }
    None
}

fn is_relative_to(candidate: &Path, root: &Path) -> bool {
    // Both resolve (Python `Path.resolve().is_relative_to(...)`).
    let resolved_candidate = canonical_or_lexical(candidate);
    let resolved_root = canonical_or_lexical(root);
    resolved_candidate.starts_with(&resolved_root)
}

fn canonical_or_lexical(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_asset_classification_matches_upstream() {
        assert!(is_static_asset_path("assets/app.js"));
        assert!(is_static_asset_path("ds-assets/x.css"));
        assert!(is_static_asset_path("fonts/term.woff2"));
        assert!(is_static_asset_path("fonts-terminal/term.woff2"));
        assert!(is_static_asset_path("favicon.ico"));
        assert!(is_static_asset_path("apple-touch-icon.png"));
        assert!(!is_static_asset_path("sessions/abc"));
        assert!(!is_static_asset_path("assets"));
        assert!(!is_static_asset_path("myassets/app.js"));
    }

    fn fixture_tree() -> (PathBuf, PathBuf, PathBuf) {
        let base = std::env::temp_dir().join(format!("hbb-static-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let dist = base.join("dist");
        let dashboard = base.join("dashboard-dist");
        let web_public = base.join("web-public");
        for dir in [&dist, &dashboard, &web_public] {
            std::fs::create_dir_all(dir.join("fonts")).unwrap();
        }
        (dist, dashboard, web_public)
    }

    #[test]
    fn font_lookup_prefers_served_dist_then_dashboard_then_source() {
        let (dist, dashboard, web_public) = fixture_tree();
        std::fs::write(web_public.join("fonts/only-source.woff2"), b"s").unwrap();
        std::fs::write(dashboard.join("fonts/only-dash.woff2"), b"d").unwrap();
        std::fs::write(dist.join("fonts/both.woff2"), b"dist").unwrap();
        std::fs::write(dashboard.join("fonts/both.woff2"), b"dash").unwrap();

        assert_eq!(
            public_font_file(&dist, &dashboard, &web_public, "fonts/both.woff2"),
            Some(dist.join("fonts/both.woff2"))
        );
        assert_eq!(
            public_font_file(&dist, &dashboard, &web_public, "fonts/only-dash.woff2"),
            Some(dashboard.join("fonts/only-dash.woff2"))
        );
        assert_eq!(
            public_font_file(&dist, &dashboard, &web_public, "fonts/only-source.woff2"),
            Some(web_public.join("fonts/only-source.woff2"))
        );
        assert_eq!(
            public_font_file(&dist, &dashboard, &web_public, "fonts/missing.woff2"),
            None
        );
        let _ = std::fs::remove_dir_all(dist.parent().unwrap());
    }

    #[test]
    fn font_lookup_refuses_traversal_and_non_font_folders() {
        let (dist, dashboard, web_public) = fixture_tree();
        std::fs::write(dist.join("secret.txt"), b"s").unwrap();
        assert_eq!(
            public_font_file(&dist, &dashboard, &web_public, "fonts/../secret.txt"),
            None
        );
        assert_eq!(
            public_font_file(&dist, &dashboard, &web_public, "assets/app.js"),
            None
        );
        assert_eq!(public_font_file(&dist, &dashboard, &web_public, "fonts/"), None);
        let _ = std::fs::remove_dir_all(dist.parent().unwrap());
    }
}
