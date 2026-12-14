//! Parity oracles for `bots/desktop/rfb_filter.py` @ a6d60ed
//! (shimmed as `tools/bot_desktop/rfb_filter.py`).
//!
//! Mirrors `tests/bots/desktop/test_bot_desktop_rfb_filter_limits.py` (clipboard
//! cap at header, SetDesktopSize framing + input gating, truncated-frame wait)
//! and the RFB half of `tests/bots/desktop/test_bot_desktop_lease.py`
//! (input follows the lease across arbitrary chunking, ClientInit forced
//! shared, QEMU Extended KeyEvent gated like input).

use std::cell::Cell;
use std::rc::Rc;

use hermes_tools::rfb_filter::{is_input_type, RfbClientFilter, RfbFilterError, MAX_CUT_TEXT};

const HANDSHAKE: &[u8] = b"RFB 003.008\n\x01\x01";
/// Handshake as a fresh viewer sends it: shared flag clear; filter forces it.
const FRESH_HANDSHAKE: &[u8] = b"RFB 003.008\n\x01\x00";
const KEY: &[u8] = b"\x04\x01\x00\x00\x00\x00\x00\x61";
const POINTER: &[u8] = b"\x05\x01\x00\x10\x00\x10";
const CUT_HI: &[u8] = b"\x06\x00\x00\x00\x00\x00\x00\x02hi";
const FBUR: &[u8] = b"\x03\x00\x00\x00\x00\x00\x00\x00\x00\x00";
const SETENC: &[u8] = b"\x02\x00\x00\x02\x00\x00\x00\x07\xff\xff\xff\x21";

fn qemu_key() -> Vec<u8> {
    let mut v = vec![255u8, 0, 0, 1];
    v.extend_from_slice(&0x65u32.to_be_bytes());
    v.extend_from_slice(&0x12u32.to_be_bytes());
    v
}

fn allow(flag: &Rc<Cell<bool>>) -> impl Fn() -> bool + 'static {
    let flag = Rc::clone(flag);
    move || flag.get()
}

fn clipboard_header(length: i64) -> Vec<u8> {
    let mut v = vec![6u8, 0, 0, 0];
    v.extend_from_slice(&(length as i32).to_be_bytes());
    v
}

fn set_desktop_size(width: u16, height: u16, screens: u8) -> Vec<u8> {
    let mut v = vec![251u8, 0];
    v.extend_from_slice(&width.to_be_bytes());
    v.extend_from_slice(&height.to_be_bytes());
    v.push(screens);
    v.push(0);
    for i in 0..screens {
        v.extend_from_slice(&(i as u32).to_be_bytes());
        v.extend_from_slice(&[0u8, 0, 0, 0]);
        v.extend_from_slice(&width.to_be_bytes());
        v.extend_from_slice(&height.to_be_bytes());
        v.extend_from_slice(&[0u8, 0, 0, 0]);
    }
    v
}

#[test]
fn client_init_is_forced_shared() {
    let mut f = RfbClientFilter::new(|| false);
    let head = f.feed(FRESH_HANDSHAKE).unwrap();
    assert_eq!(&head[head.len() - 1..], b"\x01");
    assert_eq!(f.handshake_left(), 0);
}

#[test]
fn handshake_split_across_chunks_forces_flag_only_at_end() {
    let mut f = RfbClientFilter::new(|| false);
    let mut out = Vec::new();
    for i in 0..FRESH_HANDSHAKE.len() {
        out.extend_from_slice(&f.feed(&FRESH_HANDSHAKE[i..i + 1]).unwrap());
    }
    assert_eq!(out.last(), Some(&1u8));
    assert_eq!(out.len(), FRESH_HANDSHAKE.len());
}

#[test]
fn input_follows_lease_across_arbitrary_chunking() {
    // tests/bots/desktop/test_bot_desktop_lease.py:36-44.
    let holder = Rc::new(Cell::new(false));
    let mut f = RfbClientFilter::new(allow(&holder));
    let head = f.feed(FRESH_HANDSHAKE).unwrap();
    assert_eq!(&head[head.len() - 1..], b"\x01");

    // Viewer without lease: read-only messages pass, input drops, byte by byte.
    let qemu = qemu_key();
    let mut stream = Vec::new();
    stream.extend_from_slice(KEY);
    stream.extend_from_slice(FBUR);
    stream.extend_from_slice(POINTER);
    stream.extend_from_slice(SETENC);
    stream.extend_from_slice(CUT_HI);
    stream.extend_from_slice(&qemu);
    let mut out = Vec::new();
    for i in 0..stream.len() {
        out.extend_from_slice(&f.feed(&stream[i..i + 1]).unwrap());
    }
    let mut expected = Vec::new();
    expected.extend_from_slice(FBUR);
    expected.extend_from_slice(SETENC);
    assert_eq!(out, expected);

    // Lease acquired: input flows on the very next message.
    holder.set(true);
    let mut gated = Vec::new();
    gated.extend_from_slice(KEY);
    gated.extend_from_slice(POINTER);
    gated.extend_from_slice(&qemu);
    assert_eq!(f.feed(&gated).unwrap(), gated);

    // Lease lost: the next input message drops again.
    holder.set(false);
    assert_eq!(f.feed(KEY).unwrap(), b"");
}

#[test]
fn non_input_passthrough_without_lease() {
    let mut f = RfbClientFilter::new(|| false);
    f.feed(HANDSHAKE).unwrap();
    // SetPixelFormat (20), FramebufferUpdateRequest (10), SetEncodings,
    // EnableContinuousUpdates (150, 10 bytes), Fence with 3-byte reason.
    let fence = vec![248u8, 0, 0, 0, 1, 2, 3, 4, 3, b'a', b'b', b'c'];
    let mut stream = vec![0u8; 20];
    stream.extend_from_slice(FBUR);
    stream.extend_from_slice(SETENC);
    stream.extend_from_slice(&[150u8, 0, 1, 2, 3, 4, 5, 6, 7, 8]);
    stream.extend_from_slice(&fence);
    assert_eq!(f.feed(&stream).unwrap(), stream);
}

#[test]
fn qemu_extended_key_event_is_gated_like_input() {
    let qemu = qemu_key();
    let mut denied = RfbClientFilter::new(|| false);
    denied.feed(HANDSHAKE).unwrap();
    assert_eq!(denied.feed(&qemu).unwrap(), b"");
    let mut allowed = RfbClientFilter::new(|| true);
    allowed.feed(HANDSHAKE).unwrap();
    assert_eq!(allowed.feed(&qemu).unwrap(), qemu);
}

#[test]
fn oversized_clipboard_rejected_at_header() {
    // test_bot_desktop_rfb_filter_limits.py:18-25, both lease states.
    for length in [
        MAX_CUT_TEXT as i64 + 1,
        -(MAX_CUT_TEXT as i64) - 1,
        (i32::MAX) as i64,
        (i32::MIN) as i64,
    ] {
        for holder in [false, true] {
            let mut parser = RfbClientFilter::new(move || holder);
            parser.feed(HANDSHAKE).unwrap();
            let header = clipboard_header(length);
            for byte in &header[..header.len() - 1] {
                assert_eq!(parser.feed(&[*byte]).unwrap(), b"");
            }
            let err = parser.feed(&header[header.len() - 1..]).unwrap_err();
            assert_eq!(err, RfbFilterError::ClipboardTooLarge);
            assert_eq!(err.to_string(), "clipboard message too large");
        }
    }
}

#[test]
fn max_cut_text_boundary_is_framed() {
    let mut f = RfbClientFilter::new(|| true);
    f.feed(HANDSHAKE).unwrap();
    let header = clipboard_header(MAX_CUT_TEXT as i64);
    for byte in &header {
        assert_eq!(f.feed(&[*byte]).unwrap(), b"");
    }
    // Payload still outstanding: empty feed yields nothing until it arrives.
    assert_eq!(f.feed(b"").unwrap(), b"");
    assert_eq!(f.pending_len(), header.len());
    let payload = vec![b'x'; MAX_CUT_TEXT];
    let out = f.feed(&payload).unwrap();
    assert_eq!(out.len(), header.len() + MAX_CUT_TEXT);
}

#[test]
fn negative_clipboard_length_uses_absolute_size() {
    // Extended clipboard: negative length, |n| bytes follow.
    let mut f = RfbClientFilter::new(|| true);
    f.feed(HANDSHAKE).unwrap();
    let header = clipboard_header(-3);
    assert_eq!(f.feed(&header).unwrap(), b"");
    assert_eq!(f.feed(b"abc").unwrap(), [header, b"abc".to_vec()].concat());
}

#[test]
fn set_desktop_size_framed_and_gated_like_input() {
    // Regression: filter once died with 'unknown RFB client message type 251'.
    for holder in [false, true] {
        let mut parser = RfbClientFilter::new(move || holder);
        parser.feed(HANDSHAKE).unwrap();
        let resize = set_desktop_size(1280, 800);
        let mut stream = resize.clone();
        stream.extend_from_slice(FBUR);
        let mut expected = Vec::new();
        if holder {
            expected.extend_from_slice(&resize);
        }
        expected.extend_from_slice(FBUR);
        assert_eq!(parser.feed(&stream).unwrap(), expected);
    }
}

#[test]
fn truncated_set_desktop_size_waits_for_rest() {
    let mut parser = RfbClientFilter::new(|| true);
    parser.feed(HANDSHAKE).unwrap();
    let msg = set_desktop_size(1280, 800, 2);
    for byte in &msg[..msg.len() - 1] {
        assert_eq!(parser.feed(&[*byte]).unwrap(), b"");
    }
    assert_eq!(parser.feed(&msg[msg.len() - 1..]).unwrap(), msg);
}

#[test]
fn truncated_frame_waits_for_rest() {
    let mut f = RfbClientFilter::new(|| true);
    f.feed(HANDSHAKE).unwrap();
    assert_eq!(f.feed(&KEY[..3]).unwrap(), b"");
    assert_eq!(f.feed(&KEY[3..]).unwrap(), KEY);
}

#[test]
fn unknown_message_type_drops_stream_with_typed_error() {
    let mut f = RfbClientFilter::new(|| true);
    f.feed(HANDSHAKE).unwrap();
    let err = f.feed(&[7u8]).unwrap_err();
    assert_eq!(err, RfbFilterError::UnknownMessageType(7));
    assert_eq!(err.to_string(), "unknown RFB client message type 7");
}

#[test]
fn input_type_set_matches_upstream() {
    for t in [4u8, 5, 6, 251, 255] {
        assert!(is_input_type(t), "type {t} must be gated");
    }
    for t in [0u8, 2, 3, 150, 248] {
        assert!(!is_input_type(t), "type {t} must pass through");
    }
}
