//! Pure UI-adjacent Desktop containers (P6).
//!
//! PARITY: these modules port the observable state/contract half of small
//! `apps/desktop` TypeScript modules whose rendering stays in the webview.
//! Browser-only constructors (`Blob`, DOM download) cross the seam as plain
//! data; React refs cross as `&mut T`; nanostores cross as small state holders.

pub mod group_setter {
    //! PARITY: `apps/desktop/src/app/shell/group-setter.ts` @ a6d60ed.

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Side {
        Left,
        Right,
    }

    pub type GroupSetter<T> = fn(&str, &[T], Option<Side>);
}

pub mod mutable_ref {
    //! PARITY: `apps/desktop/src/lib/mutable-ref.ts` @ a6d60ed.

    /// `ref.current = value` — Rust's `&mut T` is the same imperative write.
    pub fn set_mutable_ref<T>(slot: &mut T, value: T) {
        *slot = value;
    }
}

pub mod tour_active {
    //! PARITY: `apps/desktop/src/lib/tour/tour-active.ts` @ a6d60ed.

    use std::sync::atomic::{AtomicBool, Ordering};

    #[derive(Debug)]
    pub struct TourActive(AtomicBool);

    impl TourActive {
        pub fn new() -> Self {
            Self(AtomicBool::new(false))
        }

        pub fn get(&self) -> bool {
            self.0.load(Ordering::SeqCst)
        }

        pub fn set(&self, active: bool) {
            self.0.store(active, Ordering::SeqCst);
        }
    }

    impl Default for TourActive {
        fn default() -> Self {
            Self::new()
        }
    }
}

pub mod narrow_overlay_state {
    //! PARITY: `apps/desktop/src/components/pane-shell/narrow-overlay-state.ts` @ a6d60ed.
    //!
    //! Upstream exports `atom<ReadonlySet<string>>(new Set())`. The Rust holder
    //! keeps the same observable set operations; React subscription stays in
    //! the webview.

    use std::collections::HashSet;

    #[derive(Debug, Clone, Default, PartialEq, Eq)]
    pub struct NarrowOverlayPaneIds {
        ids: HashSet<String>,
    }

    impl NarrowOverlayPaneIds {
        pub fn new() -> Self {
            Self::default()
        }

        pub fn insert(&mut self, pane_id: impl Into<String>) -> bool {
            self.ids.insert(pane_id.into())
        }

        pub fn remove(&mut self, pane_id: &str) -> bool {
            self.ids.remove(pane_id)
        }

        pub fn contains(&self, pane_id: &str) -> bool {
            self.ids.contains(pane_id)
        }

        pub fn len(&self) -> usize {
            self.ids.len()
        }

        pub fn is_empty(&self) -> bool {
            self.ids.is_empty()
        }

        pub fn clear(&mut self) {
            self.ids.clear();
        }
    }
}

pub mod bot_wake_log {
    //! PARITY: `apps/desktop/src/sdk/bot-wake-log.ts` @ a6d60ed.

    use serde_json::Value;

    /// `[bot-wake] ${message} ${JSON.stringify(details)}`. The renderer's
    /// console capture persists this exact prefix/namespace; no console sink
    /// is wired in this crate.
    pub fn bot_wake_log_message(message: &str, details: &Value) -> String {
        format!(
            "[bot-wake] {message} {}",
            serde_json::to_string(details).unwrap_or_default()
        )
    }
}

pub mod download_text {
    //! PARITY: `apps/desktop/src/lib/download-text.ts` @ a6d60ed (`downloadTextFile`).
    //!
    //! The DOM `Blob` download stays in the webview. The observable half is the
    //! filename, content, and `mimeType;charset=utf-8` descriptor.

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct TextDownload {
        pub name: String,
        pub content: String,
        pub mime_type: String,
    }

    pub fn download_text_file(
        name: &str,
        content: &str,
        mime_type: Option<&str>,
    ) -> TextDownload {
        let mime_type = mime_type.unwrap_or("text/plain");
        TextDownload {
            name: name.to_string(),
            content: content.to_string(),
            mime_type: format!("{mime_type};charset=utf-8"),
        }
    }
}
