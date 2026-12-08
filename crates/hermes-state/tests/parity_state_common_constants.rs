//! Source-derived parity oracle for the a6d60ed `hermes_state_common.py`
//! surface, which shrank to the two title-provenance constants.

use hermes_state::common::{TITLE_SOURCE_DERIVED, TITLE_SOURCE_LLM};

#[test]
fn title_source_constants_match_upstream_values() {
    assert_eq!(TITLE_SOURCE_DERIVED, "derived");
    assert_eq!(TITLE_SOURCE_LLM, "llm");
}
