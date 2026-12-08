//! Localize Relay attachments while preserving their parallel metadata.
//!
//! PARITY: `gateway/relay/adapter_inbound_media.py` @ a6d60ed (whole module,
//! lines 1-49). Upstream is async only because its client downloads over HTTP;
//! this crate has no async runtime, so the client seam stays synchronous.

/// Inbound event fields that must stay positionally aligned.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct InboundMediaEvent {
    pub media_urls: Vec<String>,
    pub media_types: Vec<String>,
    pub media_filenames: Vec<String>,
    /// Empty represents both an absent list and `[]` upstream (legacy/falsy).
    pub media_text_inlined: Vec<Option<bool>>,
}

/// The connector media client seam used by `localize_inbound_media`.
pub trait MediaClient {
    /// Return `(local path, resolved original name)`, or `None` if the download failed.
    fn download_with_name(
        &self,
        url: &str,
        suggested_name: Option<&str>,
    ) -> Option<(String, String)>;

    /// True only for this connector's own re-host URL, not a path-substring match.
    fn is_relay_media_url(&self, url: &str) -> bool;
}

/// PARITY: `localize_inbound_media` (upstream lines 10-49). Best-effort per
/// entry: a failed download drops that entry, never the message. Without a
/// client, only re-host URLs are dropped; they would 401 downstream.
pub fn localize_inbound_media<C, F>(event: &mut InboundMediaEvent, get_media_client: F)
where
    C: MediaClient,
    F: FnOnce() -> Option<C>,
{
    if event.media_urls.is_empty() {
        return;
    }

    let urls = event.media_urls.clone();
    let mut types = event.media_types.clone();
    let mut names = event.media_filenames.clone();
    let legacy_unflagged = event.media_text_inlined.is_empty();
    let mut flags = std::mem::take(&mut event.media_text_inlined);
    types.resize(urls.len(), String::new());
    names.resize(urls.len(), String::new());
    flags.resize(urls.len(), None);

    let client = get_media_client();
    let mut localized: Vec<(String, String, String, Option<bool>)> = Vec::new();
    for (index, url) in urls.iter().enumerate() {
        if url.is_empty() {
            continue;
        }
        let mime = &types[index];
        let name = &names[index];
        let inlined = flags[index];
        match &client {
            None => {
                if !url.contains("/relay/media/") {
                    localized.push((url.clone(), mime.clone(), name.clone(), inlined));
                }
            }
            Some(client) => {
                let suggested = if name.is_empty() { None } else { Some(name.as_str()) };
                if let Some((path, downloaded_name)) = client.download_with_name(url, suggested) {
                    // The path is a random temp name; the original name rides beside it.
                    localized.push((path, mime.clone(), downloaded_name, inlined));
                } else if !client.is_relay_media_url(url) {
                    // A public URL still has value as a URL; a dead re-host does not.
                    localized.push((url.clone(), mime.clone(), name.clone(), inlined));
                }
            }
        }
    }

    event.media_urls = Vec::with_capacity(localized.len());
    event.media_types = Vec::with_capacity(localized.len());
    event.media_filenames = Vec::with_capacity(localized.len());
    event.media_text_inlined = Vec::with_capacity(localized.len());
    for (url, mime, name, inlined) in localized {
        event.media_urls.push(url);
        event.media_types.push(mime);
        event.media_filenames.push(name);
        event.media_text_inlined.push(inlined);
    }
    if legacy_unflagged {
        // [] and [None, ...] mean the same, but the admission payload stores the
        // list verbatim: keep [] so a retry of a delivery committed before
        // per-file flags still matches.
        event.media_text_inlined.clear();
    }
}
