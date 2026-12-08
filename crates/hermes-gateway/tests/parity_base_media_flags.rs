//! Parity tests for `gateway/platforms/base_media_flags.py` @ a6d60ed.
//!
//! Oracle: source-as-oracle (no dedicated upstream test). The function pads
//! missing flags with `None`; the Python negative-list-repetition arm leaves a
//! longer flag list untouched.

use hermes_gateway::base_media_flags::pad_inline_flags;

#[test]
fn missing_flags_are_padded_with_none() {
    assert_eq!(pad_inline_flags(0, None), Vec::<Option<bool>>::new());
    assert_eq!(pad_inline_flags(2, None), vec![None, None]);
    assert_eq!(
        pad_inline_flags(2, Some(&[Some(true)])),
        vec![Some(true), None]
    );
    assert_eq!(
        pad_inline_flags(3, Some(&[Some(false), None])),
        vec![Some(false), None, None]
    );
}

#[test]
fn longer_flag_list_is_never_truncated() {
    assert_eq!(
        pad_inline_flags(1, Some(&[Some(true), None])),
        vec![Some(true), None]
    );
    assert_eq!(
        pad_inline_flags(0, Some(&[Some(false)])),
        vec![Some(false)]
    );
}
