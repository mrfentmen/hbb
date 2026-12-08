//! Output-budget stale-timeout scaling for multi-hop non-streaming API calls.
//!
//! PARITY: `agent/output_budget_timeout.py` @ a6d60ed (whole module, lines 1-26).
//!
//! A provider that spreads a large `extra_body.max_output_tokens` budget over
//! several server-capped unary hops uses one non-streaming stale timer across
//! every hop. Scaling that implicit timer by the upper-bound hop count keeps
//! healthy long-decode answers from being killed early; streaming re-arms on
//! every chunk and needs no scaling.

use serde_json::Value;

/// PARITY: `OUTPUT_BUDGET_HOP_TOKENS` (upstream line 14). Smallest per-request
/// unary cap; streamed hops get 65,536, so hop counts derived from it are upper bounds.
pub const OUTPUT_BUDGET_HOP_TOKENS: i64 = 32_768;

/// PARITY: `output_budget_hops` (upstream lines 17-20).
///
/// Python takes the value only when it is an `int` and not a `bool`; every
/// other value becomes 0. The result is `max(1, ceil(budget / 32768))`, which
/// is the same ceiling as Python's `-(-budget // HOP_TOKENS)` — negative
/// budgets land on the 1 floor too. CI's toolchain predates `int_roundings`,
/// so the ceiling uses stable integer division.
///
/// Divergence (Python has unbounded ints): a JSON integer above `i64::MAX`
/// saturates here instead of producing an arbitrarily large hop count.
pub fn output_budget_hops(max_output_tokens: Option<&Value>) -> i64 {
    let budget = match max_output_tokens {
        Some(Value::Number(number)) if number.is_i64() || number.is_u64() => {
            number.as_i64().unwrap_or(i64::MAX)
        }
        _ => 0,
    };
    let hop = OUTPUT_BUDGET_HOP_TOKENS;
    (budget / hop + i64::from(budget % hop != 0)).max(1)
}

/// PARITY: `output_budget_stale_multiplier` (upstream lines 23-26).
///
/// Reads `extra_body.max_output_tokens` from a dict payload; a non-dict
/// payload or a non-dict `extra_body` yields a single hop.
pub fn output_budget_stale_multiplier(api_payload: Option<&Value>) -> i64 {
    let Some(Value::Object(payload)) = api_payload else {
        return 1;
    };
    output_budget_hops(
        payload
            .get("extra_body")
            .and_then(Value::as_object)
            .and_then(|extra| extra.get("max_output_tokens")),
    )
}
