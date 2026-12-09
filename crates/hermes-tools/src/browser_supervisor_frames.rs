//! Frame / OOPIF target tracking half of the CDP supervisor.
//!
//! PARITY: `browser/supervisor_frames.py` @ a6d60ed (whole module, 170
//! lines). Maintains the supervisor's `_frames` map from `Page.frame*`
//! and `Target.*` events and renders the bounded `frame_tree` snapshot
//! payload. `FrameInfo` entries for OOPIFs carry the child CDP session id
//! so `browser_cdp(frame_id=)` can route calls into the iframe over the
//! supervisor's live socket.
//!
//! TRANSPORT SEAM: upstream is a mixin on `CDPSupervisor`, whose async
//! helpers (`_cdp`, `_enable_page_domains`, `_enable_child_domains`,
//! `_install_dialog_bridge`) send CDP over the live socket. This port
//! owns the pure state transitions (`_frames`, `_documents`, frame-tree
//! rendering); the owner supplies transport. [`FrameEventEffect`] tells
//! the owner when a child session needs its domains enabled, and
//! [`enable_page_domain_calls`] builds the exact upstream command
//! sequence (`Page.enable`, `Runtime.enable`, `Target.setAutoAttach`)
//! for the owner to send. The dialog bridge after it belongs to the
//! dialogs half (PENDING).

use indexmap::IndexMap;
use serde_json::{json, Value};

/// PARITY: `logger = logging.getLogger("browser.supervisor")` (upstream
/// line 17). Record names must look unchanged, so the target string is
/// shared here for the owner's `log` calls.
pub const SUPERVISOR_LOGGER: &str = "browser.supervisor";

/// PARITY: `FRAME_TREE_MAX_ENTRIES` (upstream line 20).
pub const FRAME_TREE_MAX_ENTRIES: usize = 30;

/// PARITY: `FRAME_TREE_MAX_OOPIF_DEPTH` (upstream line 21).
pub const FRAME_TREE_MAX_OOPIF_DEPTH: usize = 2;

/// PARITY: child-session setup timeout in `_enable_child_domains`
/// (upstream line 121: `timeout=3.0`).
pub const CHILD_DOMAIN_TIMEOUT_SECS: f64 = 3.0;

/// PARITY: `_AUTO_ATTACH_PARAMS` (upstream line 23).
pub fn auto_attach_params() -> Value {
    json!({"autoAttach": true, "waitForDebuggerOnStart": false, "flatten": true})
}

/// One CDP command the owner must send to enable a session, in order.
///
/// PARITY: the three awaits in `_enable_page_domains` (upstream lines
/// 52-54): `Page.enable`, `Runtime.enable`, then `Target.setAutoAttach`
/// with [`auto_attach_params`].
#[derive(Debug, Clone, PartialEq)]
pub struct CdpCall {
    /// CDP method name, e.g. `"Page.enable"`.
    pub method: &'static str,
    /// Command params (`autoAttach` params for `setAutoAttach`, else `{}`).
    pub params: Value,
    /// Session the command targets (`None` = root session).
    pub session_id: Option<String>,
}

/// Build the `_enable_page_domains` command sequence for `session_id`.
///
/// Pure data: the owner sends these over its live socket with its own
/// timeout. No transport here, so nothing can falsely report success.
pub fn enable_page_domain_calls(session_id: Option<&str>) -> Vec<CdpCall> {
    let sid = session_id
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    vec![
        CdpCall {
            method: "Page.enable",
            params: json!({}),
            session_id: sid.clone(),
        },
        CdpCall {
            method: "Runtime.enable",
            params: json!({}),
            session_id: sid.clone(),
        },
        CdpCall {
            method: "Target.setAutoAttach",
            params: auto_attach_params(),
            session_id: sid,
        },
    ]
}

/// One frame in the page's frame tree. `is_oopif` frames have their own
/// CDP target (reachable via `cdp_session_id`); same-origin / srcdoc
/// iframes share the parent process (`is_oopif=false`).
///
/// PARITY: `FrameInfo` (upstream lines 27-44).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrameInfo {
    pub frame_id: String,
    pub url: String,
    pub origin: String,
    pub parent_frame_id: Option<String>,
    pub is_oopif: bool,
    pub cdp_session_id: Option<String>,
    pub name: String,
}

impl FrameInfo {
    /// PARITY: `to_dict` (upstream lines 41-44). Base keys are always
    /// present; `cdp_session_id` serializes as `session_id` and the
    /// three optionals are included only when truthy.
    pub fn to_dict(&self) -> Value {
        let mut d = json!({
            "frame_id": self.frame_id,
            "url": self.url,
            "origin": self.origin,
            "is_oopif": self.is_oopif,
        });
        let obj = d.as_object_mut().expect("to_dict builds an object");
        if let Some(sid) = self.cdp_session_id.as_ref().filter(|s| !s.is_empty()) {
            obj.insert("session_id".to_string(), Value::String(sid.clone()));
        }
        if let Some(parent) = self.parent_frame_id.as_ref().filter(|s| !s.is_empty()) {
            obj.insert("parent_frame_id".to_string(), Value::String(parent.clone()));
        }
        if !self.name.is_empty() {
            obj.insert("name".to_string(), Value::String(self.name.clone()));
        }
        d
    }
}

/// What the owner must do after a frame event.
///
/// PARITY: upstream awaits nothing for sync handlers (`_read_loop` gets
/// `None`) but `Target.attachedToTarget` schedules
/// `_enable_child_domains(sid)` off-loop because awaiting the replies
/// there would deadlock the reader (upstream lines 113-115). The Rust
/// owner sends [`enable_page_domain_calls`] for the returned session,
/// then installs the dialog bridge (dialogs half, PENDING).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FrameEventEffect {
    /// No follow-up work.
    None,
    /// Enable Page/Runtime (+ nested auto-attach) plus the dialog
    /// bridge on this child session.
    EnableChildDomains(String),
}

/// Frame-tree bookkeeping for the CDP supervisor.
///
/// PARITY: `FrameTrackingMixin` (upstream lines 47-170). Insertion
/// order is preserved (`IndexMap`, like the upstream dict) because top
/// selection falls back to the first inserted top frame.
#[derive(Debug, Default)]
pub struct FrameTracker {
    frames: IndexMap<String, FrameInfo>,
    documents: IndexMap<String, u64>,
}

impl FrameTracker {
    /// Empty tracker.
    pub fn new() -> Self {
        Self::default()
    }

    /// PARITY: `self._frames[frame.frame_id] = frame` under the state
    /// lock (upstream lines 62-64).
    pub fn set_frame(&mut self, frame: FrameInfo) {
        self.frames.insert(frame.frame_id.clone(), frame);
    }

    /// Raw frame lookup, for `browser_cdp(frame_id=)` routing.
    pub fn frame(&self, frame_id: &str) -> Option<&FrameInfo> {
        self.frames.get(frame_id)
    }

    /// All tracked frames, in insertion order.
    pub fn frames(&self) -> &IndexMap<String, FrameInfo> {
        &self.frames
    }

    /// PARITY: `self._documents.get(session_id or "", 0)` (upstream
    /// `_document_of`).
    pub fn document_of(&self, session_id: &str) -> u64 {
        self.documents.get(session_id).copied().unwrap_or(0)
    }

    /// PARITY: `_on_frame_attached` (upstream lines 56-60). Missing or
    /// empty `frameId` is ignored.
    pub fn on_frame_attached(&mut self, params: &Value, session_id: Option<&str>) {
        let Some(frame_id) = str_field(params, "frameId").filter(|s| !s.is_empty()) else {
            return;
        };
        let parent = str_field(params, "parentFrameId").filter(|s| !s.is_empty());
        let sid = session_id.filter(|s| !s.is_empty()).map(str::to_string);
        self.set_frame(FrameInfo {
            frame_id,
            url: String::new(),
            origin: String::new(),
            parent_frame_id: parent,
            is_oopif: false,
            cdp_session_id: sid,
            name: String::new(),
        });
    }

    /// PARITY: `_on_frame_navigated` (upstream lines 66-82). Keeps the
    /// old OOPIF flag, session binding, parent, and name unless the
    /// event carries a truthy replacement; bumps the per-session
    /// document count when a new top-level document commits on a known
    /// session.
    pub fn on_frame_navigated(&mut self, params: &Value, session_id: Option<&str>) {
        let frame = params.get("frame").unwrap_or(&Value::Null);
        let Some(frame_id) = str_field(frame, "id").filter(|s| !s.is_empty()) else {
            return;
        };
        let sid = session_id.filter(|s| !s.is_empty());
        let old = self.frames.get(&frame_id).cloned().unwrap_or_else(|| FrameInfo {
            frame_id: frame_id.clone(),
            url: String::new(),
            origin: String::new(),
            parent_frame_id: None,
            is_oopif: false,
            cdp_session_id: sid.map(str::to_string),
            name: String::new(),
        });
        let parent = str_field(frame, "parentId")
            .filter(|s| !s.is_empty())
            .or(old.parent_frame_id.clone());
        let origin = str_field(frame, "securityOrigin")
            .filter(|s| !s.is_empty())
            .or_else(|| str_field(frame, "origin").filter(|s| !s.is_empty()))
            .unwrap_or_default();
        let name = str_field(frame, "name")
            .filter(|s| !s.is_empty())
            .unwrap_or(old.name.clone());
        self.frames.insert(
            frame_id.clone(),
            FrameInfo {
                frame_id,
                url: py_str_or_empty(frame.get("url")),
                origin,
                parent_frame_id: parent,
                is_oopif: old.is_oopif,
                cdp_session_id: old.cdp_session_id.clone(),
                name,
            },
        );
        if sid.is_some() && str_field(frame, "parentId").filter(|s| !s.is_empty()).is_none() {
            let key = sid.expect("checked Some above").to_string();
            let next = self.documents.get(&key).copied().unwrap_or(0) + 1;
            self.documents.insert(key, next);
        }
    }

    /// PARITY: `_on_frame_detached` (upstream lines 84-95). `reason`
    /// defaults to `"remove"`; `"swap"` (any case) never drops. Even
    /// with `remove`, a frame with a live OOPIF child session stays
    /// until `Target.detachedFromTarget` clears it.
    pub fn on_frame_detached(&mut self, params: &Value) {
        let Some(frame_id) = str_field(params, "frameId").filter(|s| !s.is_empty()) else {
            return;
        };
        let reason = str_field(params, "reason").unwrap_or_else(|| "remove".to_string());
        if reason.to_lowercase() == "swap" {
            return;
        }
        let keep = self
            .frames
            .get(&frame_id)
            .is_some_and(|old| old.is_oopif && old.cdp_session_id.as_ref().is_some_and(|s| !s.is_empty()));
        if !keep {
            self.frames.shift_remove(&frame_id);
        }
    }

    /// PARITY: `_on_target_attached` (upstream lines 97-115), minus the
    /// transport tail. Requires a truthy `sessionId` and
    /// `targetInfo.type` of `"iframe"` or `"worker"`; other targets are
    /// ignored. `iframe` targets are recorded with their OOPIF session
    /// id (origin is filled by a later `frameNavigated` on the child
    /// session). Both kinds return [`FrameEventEffect::EnableChildDomains`]
    /// so the owner enables child domains off-loop.
    pub fn on_target_attached(&mut self, params: &Value) -> FrameEventEffect {
        let sid = match str_field(params, "sessionId").filter(|s| !s.is_empty()) {
            Some(sid) => sid,
            None => return FrameEventEffect::None,
        };
        let info = params.get("targetInfo").unwrap_or(&Value::Null);
        let target_type = str_field(info, "type").unwrap_or_default();
        if target_type != "iframe" && target_type != "worker" {
            return FrameEventEffect::None;
        }
        if target_type == "iframe" {
            let Some(target_id) = str_field(info, "targetId").filter(|s| !s.is_empty()) else {
                return FrameEventEffect::None;
            };
            let old = self.frames.get(&target_id).cloned();
            let url = py_str_or_empty(info.get("url"));
            let name = str_field(info, "title")
                .filter(|s| !s.is_empty())
                .or_else(|| old.as_ref().and_then(|o| {
                    if o.name.is_empty() {
                        None
                    } else {
                        Some(o.name.clone())
                    }
                }))
                .unwrap_or_default();
            self.frames.insert(
                target_id.clone(),
                FrameInfo {
                    frame_id: target_id,
                    url,
                    origin: String::new(),
                    is_oopif: true,
                    cdp_session_id: Some(sid.clone()),
                    parent_frame_id: old.and_then(|o| o.parent_frame_id),
                    name,
                },
            );
        }
        FrameEventEffect::EnableChildDomains(sid)
    }

    /// PARITY: `_on_target_detached` (upstream lines 125-134). Clears
    /// the session binding of frames on a detached child session but
    /// deliberately keeps the frames: the parent learns the child left
    /// ITS process while the iframe may still be visible;
    /// `Page.frameDetached` cleans up if it truly went away.
    pub fn on_target_detached(&mut self, params: &Value) {
        let Some(sid) = str_field(params, "sessionId").filter(|s| !s.is_empty()) else {
            return;
        };
        for frame in self.frames.values_mut() {
            if frame.cdp_session_id.as_deref() == Some(sid.as_str()) {
                frame.cdp_session_id = None;
            }
        }
    }

    /// PARITY: `_build_frame_tree_locked` (upstream lines 136-161).
    /// Top frame = one with no parent, preferring `is_oopif=false`;
    /// BFS from it, capped by [`FRAME_TREE_MAX_ENTRIES`] with
    /// [`FRAME_TREE_MAX_OOPIF_DEPTH`] for OOPIF branches.
    pub fn build_frame_tree(&self) -> Value {
        let tops: Vec<&FrameInfo> = self
            .frames
            .values()
            .filter(|f| f.parent_frame_id.as_ref().is_none_or(|s| s.is_empty()))
            .collect();
        let Some(top) = tops
            .iter()
            .find(|f| !f.is_oopif)
            .or_else(|| tops.first())
            .copied()
        else {
            return json!({"top": null, "children": [], "truncated": false});
        };
        let mut children: Vec<Value> = Vec::new();
        let mut truncated = false;
        let mut queue: Vec<(&FrameInfo, usize)> = self
            .frames
            .values()
            .filter(|f| f.parent_frame_id.as_deref() == Some(top.frame_id.as_str()))
            .map(|f| (f, 1))
            .collect();
        let mut visited = std::collections::HashSet::from([top.frame_id.as_str()]);
        let mut head = 0;
        while head < queue.len() && children.len() < FRAME_TREE_MAX_ENTRIES {
            let (frame, depth) = queue[head];
            head += 1;
            if !visited.insert(frame.frame_id.as_str()) {
                continue;
            }
            if frame.is_oopif && depth > FRAME_TREE_MAX_OOPIF_DEPTH {
                truncated = true;
                continue;
            }
            children.push(frame.to_dict());
            queue.extend(
                self.frames
                    .values()
                    .filter(|f| {
                        f.parent_frame_id.as_deref() == Some(frame.frame_id.as_str())
                            && !visited.contains(f.frame_id.as_str())
                    })
                    .map(|f| (f, depth + 1)),
            );
        }
        truncated = truncated || head < queue.len();
        json!({"top": top.to_dict(), "children": children, "truncated": truncated})
    }

    /// PARITY: `EVENT_HANDLERS` (upstream lines 164-170). Routes one CDP
    /// event method to its handler; unknown methods have no effect.
    pub fn dispatch_frame_event(
        &mut self,
        method: &str,
        params: &Value,
        session_id: Option<&str>,
    ) -> FrameEventEffect {
        match method {
            "Page.frameAttached" => {
                self.on_frame_attached(params, session_id);
                FrameEventEffect::None
            }
            "Page.frameNavigated" => {
                self.on_frame_navigated(params, session_id);
                FrameEventEffect::None
            }
            "Page.frameDetached" => {
                self.on_frame_detached(params);
                FrameEventEffect::None
            }
            "Target.attachedToTarget" => self.on_target_attached(params),
            "Target.detachedFromTarget" => {
                self.on_target_detached(params);
                FrameEventEffect::None
            }
            _ => FrameEventEffect::None,
        }
    }
}

/// PARITY: the `EVENT_HANDLERS` keys (upstream lines 164-170); merged
/// into `CDPSupervisor._EVENT_HANDLERS` upstream.
pub const FRAME_EVENT_METHODS: [&str; 5] = [
    "Page.frameAttached",
    "Page.frameNavigated",
    "Page.frameDetached",
    "Target.attachedToTarget",
    "Target.detachedFromTarget",
];

/// True when `method` is one of the frame-tracking CDP events.
pub fn is_frame_event(method: &str) -> bool {
    FRAME_EVENT_METHODS.contains(&method)
}

/// Upstream `str(value or "")`: `None`/missing/null, empty string,
/// `false`, and numeric zero are all falsy and render as `""`;
/// anything else renders with `str()`.
fn py_str_or_empty(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) if s.is_empty() => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Bool(false)) => String::new(),
        Some(Value::Bool(true)) => "True".to_string(),
        Some(Value::Number(n)) => {
            if n.as_f64() == Some(0.0) {
                String::new()
            } else {
                n.to_string()
            }
        }
        Some(Value::Array(items)) if items.is_empty() => String::new(),
        Some(Value::Object(map)) if map.is_empty() => String::new(),
        Some(other) => other.to_string(),
    }
}

/// String field with upstream `params.get(key)` semantics: missing,
/// null, or non-string values yield `None` (callers apply the `or`
/// fallback, e.g. `securityOrigin or origin or ""`).
fn str_field(value: &Value, key: &str) -> Option<String> {
    match value.get(key) {
        Some(Value::String(s)) => Some(s.clone()),
        _ => None,
    }
}
