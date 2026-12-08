// Tier: unit — upstream `gateway/platforms/base_media_flags.py` has no
// dedicated test file; these cases come from its in-tree callers' tests:
// tests/gateway/relay/test_inbound_media_flags.py,
// tests/plugins/platforms/telegram/test_cached_media_flags.py, and
// tests/plugins/platforms/telegram/test_album_media_flags.py.

use hermes_gateway::base_media_flags::pad_inline_flags;

fn pad(flags: &[Option<bool>], media_url_count: usize) -> Vec<Option<bool>> {
    pad_inline_flags(Some(flags), media_url_count)
}

// Relay localization filters flag slots with their attachments: a legacy
// event (no flags) gets one None per URL; an explicit flag list survives.
#[test]
fn pads_to_the_media_url_count() {
    assert_eq!(pad_inline_flags(None, 3), vec![None, None, None]);
    assert_eq!(pad(&[], 3), vec![None, None, None]);
    assert_eq!(
        pad(&[Some(true), Some(false), Some(true)], 3),
        vec![Some(true), Some(false), Some(true)]
    );
    assert_eq!(
        pad(&[Some(false), None], 4),
        vec![Some(false), None, None, None]
    );
}

// Cached reply attachments are appended as explicit non-inlined files;
// `(flags or [None]) + [False]` must keep each original attachment's slot.
#[test]
fn cached_reply_appends_an_explicit_false_flag() {
    for (existing, expected) in [
        (&[][..], vec![None, Some(false)]),
        (&[Some(true)][..], vec![Some(true), Some(false)]),
        (&[Some(false)][..], vec![Some(false), Some(false)]),
    ] {
        let mut with_cached = pad(existing, 1);
        with_cached.push(Some(false));
        assert_eq!(with_cached, expected);
    }
}

// Album batching pads each legacy (empty flag list) event to one None, while
// explicit flags — including False — stay attached to their own file.
#[test]
fn album_merge_keeps_one_flag_per_attachment() {
    let mut album = Vec::new();
    for flags in [
        &[][..],
        &[Some(true)][..],
        &[Some(false)][..],
        &[None][..],
        &[][..],
    ] {
        album.extend(pad(flags, 1));
    }
    assert_eq!(album, vec![None, Some(true), Some(false), None, None]);
}

// Upstream `[None] * (len(urls) - len(flags))` is empty for a negative count:
// an over-long flag list is never truncated.
#[test]
fn over_long_flag_list_is_left_intact() {
    let flags = [Some(true), Some(false), None];
    assert_eq!(pad(&flags, 1), flags);
    assert_eq!(pad(&flags, 0), flags);
    assert_eq!(pad_inline_flags(None, 0), Vec::<Option<bool>>::new());
}
