// Tier: unit — mirrors `tests/gateway/relay/test_inbound_media_flags.py`,
// `test_inbound_without_client_keeps_public_drops_rehost`,
// `test_inbound_failed_foreign_url_with_relay_path_is_kept_as_public`,
// `test_a_failed_download_does_not_shift_the_survivors`, and the parallel-array
// invariants in `tests/gateway/relay/test_wire_voice_media.py`.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use hermes_gateway::relay_inbound_media::{localize_inbound_media, InboundMediaEvent, MediaClient};

const DEAD: &str = "https://connector.example/relay/media/dead";
const KEPT: &str = "https://example.com/kept.txt";
const PUBLIC: &str = "https://example.com/public.txt";
const RELAY_PREFIX: &str = "https://connector.example/relay/media/";

#[derive(Clone)]
struct FakeClient {
    downloads: HashMap<String, Option<(String, String)>>,
    calls: Rc<RefCell<Vec<(String, Option<String>)>>>,
}

impl FakeClient {
    fn new() -> Self {
        Self {
            downloads: HashMap::new(),
            calls: Rc::new(RefCell::new(Vec::new())),
        }
    }

    fn with_download(mut self, url: &str, result: Option<(&str, &str)>) -> Self {
        self.downloads.insert(
            url.to_string(),
            result.map(|(path, name)| (path.to_string(), name.to_string())),
        );
        self
    }

    fn calls(&self) -> Vec<(String, Option<String>)> {
        self.calls.borrow().clone()
    }
}

impl MediaClient for FakeClient {
    fn download_with_name(
        &self,
        url: &str,
        suggested_name: Option<&str>,
    ) -> Option<(String, String)> {
        self.calls
            .borrow_mut()
            .push((url.to_string(), suggested_name.map(str::to_string)));
        self.downloads.get(url).cloned().flatten()
    }

    fn is_relay_media_url(&self, url: &str) -> bool {
        url.starts_with(RELAY_PREFIX)
    }
}

fn event(
    urls: Vec<&str>,
    types: Vec<&str>,
    names: Vec<&str>,
    flags: Vec<Option<bool>>,
) -> InboundMediaEvent {
    InboundMediaEvent {
        media_urls: urls.into_iter().map(str::to_string).collect(),
        media_types: types.into_iter().map(str::to_string).collect(),
        media_filenames: names.into_iter().map(str::to_string).collect(),
        media_text_inlined: flags,
    }
}

fn no_client() -> Option<FakeClient> {
    None
}

fn with_client(client: FakeClient) -> impl FnOnce() -> Option<FakeClient> {
    move || Some(client)
}

// Oracle: test_inbound_without_client_keeps_public_drops_rehost. Also pins the
// padding of short parallel fields and the legacy `[]` flag normalization.
#[test]
fn no_client_drops_rehost_and_keeps_public() {
    let mut ev = event(vec![DEAD, KEPT], vec![], vec![], vec![]);
    localize_inbound_media(&mut ev, no_client);
    assert_eq!(ev.media_urls, vec![KEPT]);
    assert_eq!(ev.media_types, vec![""]);
    assert_eq!(ev.media_filenames, vec![""]);
    assert_eq!(ev.media_text_inlined, vec![]);
}

// Oracle: test_localization_filters_flags_with_attachments, download=False,
// both flag rows.
#[test]
fn no_client_filters_flags_with_attachments() {
    let urls = vec![DEAD, KEPT, PUBLIC];
    let types = vec!["application/pdf", "text/plain", "text/plain"];
    let names = vec!["dropped.pdf", "kept.txt", "public.txt"];

    let mut legacy = event(urls.clone(), types.clone(), names.clone(), vec![]);
    localize_inbound_media(&mut legacy, no_client);
    assert_eq!(legacy.media_urls, vec![KEPT, PUBLIC]);
    assert_eq!(legacy.media_types, vec!["text/plain", "text/plain"]);
    assert_eq!(legacy.media_filenames, vec!["kept.txt", "public.txt"]);
    assert_eq!(legacy.media_text_inlined, vec![]);

    let flags = vec![Some(true), Some(false), Some(true)];
    let mut flagged = event(urls, types, names, flags);
    localize_inbound_media(&mut flagged, no_client);
    assert_eq!(flagged.media_urls, vec![KEPT, PUBLIC]);
    assert_eq!(flagged.media_text_inlined, vec![Some(false), Some(true)]);
}

// Oracle: test_localization_filters_flags_with_attachments, download=True.
#[test]
fn downloaded_entry_keeps_its_own_flag_and_resolved_name() {
    let client = FakeClient::new()
        .with_download(DEAD, None)
        .with_download(KEPT, Some(("/tmp/relay_media_x.txt", "downloaded.txt")))
        .with_download(PUBLIC, None);
    let mut ev = event(
        vec![DEAD, KEPT, PUBLIC],
        vec!["application/pdf", "text/plain", "text/plain"],
        vec!["dropped.pdf", "kept.txt", "public.txt"],
        vec![Some(true), Some(false), Some(true)],
    );
    localize_inbound_media(&mut ev, with_client(client));
    assert_eq!(ev.media_urls, vec!["/tmp/relay_media_x.txt", PUBLIC]);
    assert_eq!(ev.media_types, vec!["text/plain", "text/plain"]);
    assert_eq!(ev.media_filenames, vec!["downloaded.txt", "public.txt"]);
    assert_eq!(ev.media_text_inlined, vec![Some(false), Some(true)]);
}

// Oracle: test_a_failed_download_does_not_shift_the_survivors.
#[test]
fn failed_download_does_not_shift_survivor_metadata() {
    let a = "https://connector.example/relay/media/a";
    let dead = "https://connector.example/relay/media/dead";
    let c = "https://connector.example/relay/media/c";
    let client = FakeClient::new()
        .with_download(a, Some(("/tmp/relay_media_a.pdf", "first.pdf")))
        .with_download(dead, None)
        .with_download(c, Some(("/tmp/relay_media_c.csv", "third.csv")));
    let mut ev = event(
        vec![a, dead, c],
        vec!["application/pdf", "image/png", "text/csv"],
        vec!["first.pdf", "lost.png", "third.csv"],
        vec![],
    );
    localize_inbound_media(&mut ev, with_client(client));
    assert_eq!(ev.media_urls, vec!["/tmp/relay_media_a.pdf", "/tmp/relay_media_c.csv"]);
    assert_eq!(ev.media_types, vec!["application/pdf", "text/csv"]);
    assert_eq!(ev.media_filenames, vec!["first.pdf", "third.csv"]);
    assert_eq!(ev.media_text_inlined, vec![]);
}

// Oracle: test_inbound_failed_foreign_url_with_relay_path_is_kept_as_public.
#[test]
fn foreign_relay_path_survives_a_failed_download() {
    let foreign = "https://cdn.example/files/relay/media/photo.png";
    let mut ev = event(vec![DEAD, foreign], vec![], vec![], vec![]);
    localize_inbound_media(&mut ev, with_client(FakeClient::new()));
    assert_eq!(ev.media_urls, vec![foreign]);
    assert_eq!(ev.media_types, vec![""]);
}

// Oracle: test_localization_normalizes_a_short_media_types_from_any_source.
#[test]
fn short_parallel_fields_are_normalized() {
    let a = "https://example.com/a.png";
    let b = "https://example.com/b.png";
    let mut ev = event(vec![a, b], vec![], vec![], vec![]);
    localize_inbound_media(&mut ev, no_client);
    assert_eq!(ev.media_urls, vec![a, b]);
    assert_eq!(ev.media_types, vec!["", ""]);
    assert_eq!(ev.media_filenames, vec!["", ""]);
    assert_eq!(ev.media_text_inlined, vec![]);
}

// Upstream early-returns when there are no URLs, before asking for a client.
#[test]
fn no_urls_leaves_event_untouched_and_never_requests_a_client() {
    let requested = Cell::new(false);
    let mut ev = event(vec![], vec!["stale"], vec!["stale"], vec![Some(true)]);
    {
        let requested = &requested;
        localize_inbound_media(&mut ev, || {
            requested.set(true);
            None::<FakeClient>
        });
    }
    assert!(!requested.get());
    assert_eq!(ev.media_types, vec!["stale"]);
    assert_eq!(ev.media_filenames, vec!["stale"]);
    assert_eq!(ev.media_text_inlined, vec![Some(true)]);
}

// Upstream skips non-string/empty entries while keeping their later siblings.
#[test]
fn empty_url_is_skipped_without_shifting_later_entries() {
    let mut ev = event(
        vec!["", KEPT],
        vec!["text/plain", "text/plain"],
        vec!["", "kept.txt"],
        vec![Some(true), Some(false)],
    );
    localize_inbound_media(&mut ev, no_client);
    assert_eq!(ev.media_urls, vec![KEPT]);
    assert_eq!(ev.media_types, vec!["text/plain"]);
    assert_eq!(ev.media_filenames, vec!["kept.txt"]);
    assert_eq!(ev.media_text_inlined, vec![Some(false)]);
}

// Upstream passes `suggested_name=name or None` to the client.
#[test]
fn suggested_name_is_the_original_name_or_none() {
    let rehost = "https://connector.example/relay/media/named";
    let client = FakeClient::new()
        .with_download(rehost, Some(("/tmp/relay_media_n.pdf", "header.pdf")))
        .with_download(KEPT, Some(("/tmp/relay_media_k.pdf", "header.pdf")));
    let recorder = client.clone();
    let mut ev = event(vec![rehost, KEPT], vec![], vec!["From Slack.pdf", ""], vec![]);
    localize_inbound_media(&mut ev, with_client(client));
    assert_eq!(
        ev.media_filenames,
        vec!["header.pdf", "header.pdf"],
        "the client resolves the stored name; the localizer only suggests"
    );
    assert_eq!(
        recorder.calls(),
        vec![
            (rehost.to_string(), Some("From Slack.pdf".to_string())),
            (KEPT.to_string(), None),
        ]
    );
}
