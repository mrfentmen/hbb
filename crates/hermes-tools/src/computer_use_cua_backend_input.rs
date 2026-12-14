//! Input side of the cua-driver backend: delivery-mode handling and the
//! pointer / keyboard / value-setter methods (mixed into `CuaDriverBackend`).
//!
//! PARITY: tools/computer_use/cua_backend_input.py @ a6d60ed (whole module,
//! 171 lines; observable input-action behavior ported 1:1).
//!
//! DEFERRED SEAMS (unported siblings — local mirrors until they land):
//! - `tools.computer_use.backend.ActionResult` — [`ActionResult`] mirrors its
//!   fields except `capture` (a `CaptureResult` input actions never set);
//!   when `tools.computer_use.backend` is ported this becomes a re-export.
//! - `CuaDriverBackend._session` (`supports_input_property`,
//!   `supports_capability`, `_has_tool`) plus `_action` / `bring_to_front` —
//!   the [`CuaInputTransport`] trait, implemented by the transport in
//!   `cua_backend.rs` when it lands.
//! - `_parse_key_combo` (`cua_backend_parse`) — [`parse_key_combo`] is a local
//!   copy (pure function, no I/O); it moves when that module lands.

use serde_json::{Map, Value, json};

/// Upstream `_NO_TARGET_MSG`: refused when no sticky target exists.
pub const NO_TARGET_MSG: &str = "No active window — call capture() first.";

/// Upstream `_BTF_UNSUPPORTED_MSG`: the driver lacks standalone bring_to_front.
pub const BRING_TO_FRONT_UNSUPPORTED_MSG: &str =
    "The connected cua-driver does not advertise the standalone bring_to_front tool.";

/// Upstream `_FOREGROUND_UNSUPPORTED_MSG`: the action schema takes no delivery_mode.
pub const FOREGROUND_UNSUPPORTED_MSG: &str = "The connected cua-driver action schema does not accept delivery_mode, so foreground delivery is unavailable. Use another verified rung without assuming the reported package version describes the live schema.";

/// Upstream `backend.ActionResult` fields carried by input actions.
/// (`capture` omitted: input refusals/actions never set it.)
#[derive(Debug, Clone, PartialEq)]
pub struct ActionResult {
    /// Tool/transport success only — NOT the semantic verdict.
    pub ok: bool,
    pub action: String,
    pub message: String,
    pub meta: Map<String, Value>,
    pub verified: Option<bool>,
    /// "confirmed" | "unverifiable" | "suspected_noop".
    pub effect: Option<String>,
    pub escalation: Option<Value>,
    /// Delivery rung that ran (e.g. "ax", "x11_pixel", "cgevent_fg").
    pub path: Option<String>,
    pub degraded: Option<bool>,
    /// The delivery_mode the caller requested, echoed back.
    pub delivery_mode: Option<String>,
    /// Refusal code, e.g. "background_unavailable".
    pub code: Option<String>,
}

impl ActionResult {
    /// Transport success carrying the action name.
    pub fn success(action: &str, message: &str) -> Self {
        ActionResult {
            ok: true,
            action: action.to_string(),
            message: message.to_string(),
            meta: Map::new(),
            verified: None,
            effect: None,
            escalation: None,
            path: None,
            degraded: None,
            delivery_mode: None,
            code: None,
        }
    }

    /// Upstream `_refuse(action, message, **fields)`.
    pub fn refusal(action: &str, message: &str) -> Self {
        ActionResult {
            ok: false,
            action: action.to_string(),
            message: message.to_string(),
            meta: Map::new(),
            verified: None,
            effect: None,
            escalation: None,
            path: None,
            degraded: None,
            delivery_mode: None,
            code: None,
        }
    }

    /// Attach a refusal `code` (upstream `_refuse(..., code=...)` kwarg).
    pub fn with_code(mut self, code: &str) -> Self {
        self.code = Some(code.to_string());
        self
    }

    /// Echo the requested delivery mode (upstream `_refuse(..., delivery_mode=...)`).
    pub fn with_delivery_mode(mut self, mode: &str) -> Self {
        self.delivery_mode = Some(mode.to_string());
        self
    }
}

/// Driver/session surface the input mixin calls through.
/// Mirrors `CuaDriverBackend._session` capability probes plus `_action` and
/// `bring_to_front` (both defined in `cua_backend.py`, unported).
pub trait CuaInputTransport {
    /// Live action schema probe (`_session.supports_input_property`).
    fn supports_input_property(&self, tool: &str, property: &str) -> bool;
    /// Driver capability probe (`_session.supports_capability`).
    fn supports_capability(&self, capability: &str, tool: &str) -> bool;
    /// Tool advertisement probe (`_session._has_tool`).
    fn has_tool(&self, name: &str) -> bool;
    /// Run one input action (`_action`: call tool, lift the verdict,
    /// echoing `requested_delivery=args.get("delivery_mode")`).
    fn run_action(&self, action: &str, args: &Map<String, Value>) -> ActionResult;
    /// Standalone focus tool (`bring_to_front`, never an input property).
    fn bring_to_front(&self, pid: i64, window_id: i64) -> ActionResult;
}

/// One addressing form for [`CuaInput::pointer_args`].
/// `Deferred` keeps the upstream laziness: the callable variant is computed
/// only when reached, after the refusal checks (capability probes must follow
/// them — see the `_Variant` comment upstream).
pub enum Addressing {
    /// Caller did not supply this form.
    Absent,
    /// Supplied form and its args.
    Args(Map<String, Value>),
    /// Computed only when this variant is reached.
    Deferred(Box<dyn FnOnce() -> Map<String, Value>>),
}

/// Sticky target plus transport: the `_InputMixin` receiver.
pub struct CuaInput<'t> {
    /// PID captured by the last `capture()` (`_active_pid`).
    pub active_pid: Option<i64>,
    /// Window captured by the last `capture()` (`_active_window_id`).
    pub active_window_id: Option<i64>,
    pub transport: &'t dyn CuaInputTransport,
}

impl<'t> CuaInput<'t> {
    /// Upstream `_target_args`: `(refusal, base args)` for an input action.
    pub fn target_args(
        &self,
        action: &str,
        need_window: bool,
    ) -> (Option<ActionResult>, Map<String, Value>) {
        if self.active_pid.is_none() || (need_window && self.active_window_id.is_none()) {
            return (Some(ActionResult::refusal(action, NO_TARGET_MSG)), Map::new());
        }
        let mut args = Map::new();
        args.insert("pid".to_string(), json!(self.active_pid));
        if need_window {
            args.insert("window_id".to_string(), json!(self.active_window_id));
        }
        (None, args)
    }

    /// Upstream `_pointer_args`: fill `args` from the first supplied
    /// addressing variant plus `window_id`; refuse when the target has a pid
    /// but no window_id yet, or with `missing` when no variant was supplied
    /// (`None` = bare window allowed).
    pub fn pointer_args(
        &self,
        tool: &str,
        args: &mut Map<String, Value>,
        variants: Vec<(&str, Addressing)>,
        missing: Option<&str>,
    ) -> Option<ActionResult> {
        for (what, addressing) in variants {
            let mut extra = match addressing {
                Addressing::Absent => continue,
                Addressing::Args(map) => map,
                Addressing::Deferred(compute) => compute(),
            };
            if self.active_window_id.is_none() {
                return Some(ActionResult::refusal(
                    tool,
                    &format!("No active window_id for {what}."),
                ));
            }
            extra.insert("window_id".to_string(), json!(self.active_window_id));
            args.extend(extra);
            return None;
        }
        missing.map(|message| ActionResult::refusal(tool, message))
    }

    /// Upstream `_apply_delivery`: attach `delivery_mode` to an input-action
    /// args dict. Background is the default and needs no flag; foreground is
    /// only sent when the live action schema accepts it, else refuse with
    /// `foreground_unsupported` instead of silently downgrading (which would
    /// land input where the model did not expect).
    pub fn apply_delivery(
        &self,
        action: &str,
        args: &mut Map<String, Value>,
        delivery_mode: Option<&str>,
    ) -> Option<ActionResult> {
        match delivery_mode {
            None | Some("background") => None,
            Some("foreground") => {
                if !self.transport.supports_input_property(action, "delivery_mode") {
                    return Some(
                        ActionResult::refusal(action, FOREGROUND_UNSUPPORTED_MSG)
                            .with_code("foreground_unsupported")
                            .with_delivery_mode("foreground"),
                    );
                }
                args.insert("delivery_mode".to_string(), json!("foreground"));
                None
            }
            Some(other) => Some(
                ActionResult::refusal(
                    action,
                    &format!(
                        "unknown delivery_mode '{other}' — use background|foreground."
                    ),
                )
                .with_code("bad_delivery_mode"),
            ),
        }
    }

    /// Upstream `_run_input_action`: one delivery rung, optionally focusing
    /// via the standalone tool first. `bring_to_front` is never an
    /// input-action property.
    fn run_input_action(
        &self,
        action: &str,
        mut args: Map<String, Value>,
        delivery_mode: Option<&str>,
        bring_to_front: bool,
    ) -> ActionResult {
        if let Some(refusal) = self.apply_delivery(action, &mut args, delivery_mode) {
            return refusal;
        }
        if bring_to_front {
            if delivery_mode != Some("foreground") {
                return ActionResult::refusal(
                    action,
                    "bring_to_front requires delivery_mode='foreground'.",
                )
                .with_code("bring_to_front_requires_foreground");
            }
            if !self.transport.has_tool("bring_to_front") {
                return ActionResult::refusal(action, BRING_TO_FRONT_UNSUPPORTED_MSG)
                    .with_code("bring_to_front_unsupported")
                    .with_delivery_mode("foreground");
            }
            let (Some(pid), Some(window_id)) = (self.active_pid, self.active_window_id)
            else {
                return ActionResult::refusal(
                    action,
                    "Capture an exact target before requesting persistent foreground focus.",
                )
                .with_code("bring_to_front_target_required")
                .with_delivery_mode("foreground");
            };
            let focused = self.transport.bring_to_front(pid, window_id);
            if !focused.ok {
                return focused;
            }
        }
        let mut result = self.transport.run_action(action, &args);
        if bring_to_front {
            result.meta.insert(
                "foreground_focus".to_string(),
                json!({"invoked": true, "tool": "bring_to_front"}),
            );
        }
        result
    }

    /// Upstream `click`. Tool is chosen by `click_count` only; `button` goes
    /// through `click`'s enum (the driver rejects unknown buttons).
    #[allow(clippy::too_many_arguments)]
    pub fn click(
        &self,
        element: Option<i64>,
        x: Option<i64>,
        y: Option<i64>,
        button: &str,
        click_count: i64,
        modifiers: Option<&[String]>,
        delivery_mode: Option<&str>,
        bring_to_front: bool,
    ) -> ActionResult {
        let (refusal, mut args) = self.target_args("click", false);
        if let Some(refusal) = refusal {
            return refusal;
        }
        // `button or "left"`, case-folded; unknown buttons are rejected here
        // because the driver would reject them (middle was once silently
        // mapped to a left-click via name-routing through `right_click`).
        let raw = if button.is_empty() { "left" } else { button };
        let button_norm = raw.to_lowercase();
        if !matches!(button_norm.as_str(), "left" | "right" | "middle") {
            return ActionResult::refusal(
                "click",
                &format!("unknown button '{button}' — expected left, right, middle."),
            );
        }
        let tool = if click_count == 2 { "double_click" } else { "click" };
        args.insert("button".to_string(), json!(button_norm));
        let mut element_args = Map::new();
        if let Some(index) = element {
            element_args.insert("element_index".to_string(), json!(index));
        }
        let mut coord_args = Map::new();
        if let (Some(x), Some(y)) = (x, y) {
            coord_args.insert("x".to_string(), json!(x));
            coord_args.insert("y".to_string(), json!(y));
        }
        let refusal = self.pointer_args(
            tool,
            &mut args,
            vec![
                (
                    "element_index click",
                    if element_args.is_empty() {
                        Addressing::Absent
                    } else {
                        Addressing::Args(element_args)
                    },
                ),
                (
                    "coordinate click",
                    if coord_args.is_empty() {
                        Addressing::Absent
                    } else {
                        Addressing::Args(coord_args)
                    },
                ),
            ],
            Some("click requires element= or x/y."),
        );
        if let Some(modifiers) = modifiers {
            if !modifiers.is_empty() {
                // Singular `modifier`: the click input property name.
                args.insert("modifier".to_string(), json!(modifiers));
            }
        }
        match refusal {
            Some(refusal) => refusal,
            None => self.run_input_action(tool, args, delivery_mode, bring_to_front),
        }
    }

    /// Upstream `drag`. `button`/`modifiers` are accepted for backend-signature
    /// parity but take no effect: the driver schema carries no button or
    /// modifier on drag (upstream lines 113–126 never add them to args).
    #[allow(clippy::too_many_arguments)]
    pub fn drag(
        &self,
        from_element: Option<i64>,
        to_element: Option<i64>,
        from_xy: Option<(i64, i64)>,
        to_xy: Option<(i64, i64)>,
        button: &str,
        modifiers: Option<&[String]>,
        delivery_mode: Option<&str>,
        bring_to_front: bool,
    ) -> ActionResult {
        let _ = (button, modifiers);
        let (refusal, mut args) = self.target_args("drag", false);
        if let Some(refusal) = refusal {
            return refusal;
        }
        let mut element_args = Map::new();
        if let (Some(from), Some(to)) = (from_element, to_element) {
            element_args.insert("from_element".to_string(), json!(from));
            element_args.insert("to_element".to_string(), json!(to));
        }
        let mut coord_args = Map::new();
        if let (Some(from), Some(to)) = (from_xy, to_xy) {
            coord_args.insert("from_x".to_string(), json!(from.0));
            coord_args.insert("from_y".to_string(), json!(from.1));
            coord_args.insert("to_x".to_string(), json!(to.0));
            coord_args.insert("to_y".to_string(), json!(to.1));
        }
        let refusal = self.pointer_args(
            "drag",
            &mut args,
            vec![
                (
                    "element-based drag",
                    if element_args.is_empty() {
                        Addressing::Absent
                    } else {
                        Addressing::Args(element_args)
                    },
                ),
                (
                    "coordinate drag",
                    if coord_args.is_empty() {
                        Addressing::Absent
                    } else {
                        Addressing::Args(coord_args)
                    },
                ),
            ],
            Some("drag requires from_element/to_element or from_coordinate/to_coordinate."),
        );
        match refusal {
            Some(refusal) => refusal,
            None => self.run_input_action("drag", args, delivery_mode, bring_to_front),
        }
    }

    /// Upstream `scroll`. Coordinates ride only when the driver advertises
    /// `input.scroll.coordinates` (probed lazily, after the refusal checks);
    /// otherwise the targeted window scrolls. `modifiers` is accepted for
    /// backend-signature parity and takes no effect (upstream never adds it).
    #[allow(clippy::too_many_arguments)]
    pub fn scroll(
        &self,
        direction: &str,
        amount: i64,
        element: Option<i64>,
        x: Option<i64>,
        y: Option<i64>,
        modifiers: Option<&[String]>,
        delivery_mode: Option<&str>,
        bring_to_front: bool,
    ) -> ActionResult {
        let _ = modifiers;
        let (refusal, mut args) = self.target_args("scroll", false);
        if let Some(refusal) = refusal {
            return refusal;
        }
        args.insert("direction".to_string(), json!(direction));
        args.insert("amount".to_string(), json!(amount.clamp(1, 50)));
        // An element without a known window_id is not an addressing form;
        // fall through to coordinates or the bare window.
        let element_variant = match (element, self.active_window_id) {
            (Some(index), Some(_)) => {
                let mut map = Map::new();
                map.insert("element_index".to_string(), json!(index));
                Addressing::Args(map)
            }
            _ => Addressing::Absent,
        };
        let coord_variant = match (x, y) {
            (Some(x), Some(y)) => {
                let transport = self.transport;
                Addressing::Deferred(Box::new(move || {
                    let mut map = Map::new();
                    if transport.supports_capability("input.scroll.coordinates", "scroll") {
                        map.insert("x".to_string(), json!(x));
                        map.insert("y".to_string(), json!(y));
                    }
                    map
                }))
            }
            _ => Addressing::Absent,
        };
        let refusal = self.pointer_args(
            "scroll",
            &mut args,
            vec![("element scroll", element_variant), ("coordinate scroll", coord_variant)],
            None,
        );
        match refusal {
            Some(refusal) => refusal,
            None => self.run_input_action("scroll", args, delivery_mode, bring_to_front),
        }
    }

    /// Upstream `type_text`.
    pub fn type_text(
        &self,
        text: &str,
        delivery_mode: Option<&str>,
        bring_to_front: bool,
    ) -> ActionResult {
        let (refusal, mut args) = self.target_args("type_text", true);
        if let Some(refusal) = refusal {
            return refusal;
        }
        args.insert("text".to_string(), json!(text));
        self.run_input_action("type_text", args, delivery_mode, bring_to_front)
    }

    /// Upstream `key`: combo with modifiers goes through `hotkey`,
    /// a bare key through `press_key`.
    pub fn key(
        &self,
        keys: &str,
        delivery_mode: Option<&str>,
        bring_to_front: bool,
    ) -> ActionResult {
        let (refusal, mut args) = self.target_args("key", true);
        if let Some(refusal) = refusal {
            return refusal;
        }
        let (key_name, modifiers) = parse_key_combo(keys);
        let Some(key_name) = key_name else {
            return ActionResult::refusal("key", &format!("Could not parse key from '{keys}'."));
        };
        if modifiers.is_empty() {
            args.insert("key".to_string(), json!(key_name));
            self.run_input_action("press_key", args, delivery_mode, bring_to_front)
        } else {
            let mut combo: Vec<Value> =
                modifiers.into_iter().map(Value::String).collect();
            combo.push(Value::String(key_name));
            args.insert("keys".to_string(), Value::Array(combo));
            self.run_input_action("hotkey", args, delivery_mode, bring_to_front)
        }
    }

    /// Upstream `set_value`: element values, including AXPopUpButton selects.
    pub fn set_value(&self, value: &str, element: Option<i64>) -> ActionResult {
        let (refusal, mut args) = self.target_args("set_value", true);
        if let Some(refusal) = refusal {
            return refusal;
        }
        let Some(element) = element else {
            return ActionResult::refusal(
                "set_value",
                "set_value requires element= (element index).",
            );
        };
        args.insert("element_index".to_string(), json!(element));
        args.insert("value".to_string(), json!(value));
        self.transport.run_action("set_value", &args)
    }
}

/// Upstream `_parse_key_combo` (`cua_backend_parse.py`): split `cmd+s` /
/// `ctrl-alt-t` into `(key, modifiers)`; the last non-modifier wins.
pub fn parse_key_combo(keys: &str) -> (Option<String>, Vec<String>) {
    const MODIFIER_NAMES: [&str; 8] =
        ["cmd", "command", "shift", "option", "alt", "ctrl", "control", "fn"];
    fn alias(part: &str) -> &str {
        match part {
            "command" => "cmd",
            "alt" => "option",
            "control" => "ctrl",
            other => other,
        }
    }
    let mut modifiers = Vec::new();
    let mut key = None;
    for part in keys
        .split(|c| c == '+' || c == '-')
        .map(|piece| piece.trim().to_lowercase())
        .filter(|piece| !piece.is_empty())
    {
        let normalized = alias(&part);
        if MODIFIER_NAMES.contains(&normalized) {
            modifiers.push(normalized.to_string());
        } else {
            key = Some(part);
        }
    }
    (key, modifiers)
}

