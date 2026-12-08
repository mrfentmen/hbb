//! Conformance checks for a terminal backend that serves hosted scopes.
//!
//! PARITY: `terminal_backends.conformance` @ a6d60ed (607 LOC) and its oracle
//! `tests/tools/test_sandbox_scope_conformance.py` (485 LOC). A hosted backend
//! binds a scope, drives the real tools, and asserts one isolation invariant:
//! tools address only their own sandbox, foreign handles are refused before
//! the backend sees them, no file/media operation reaches this host, host-only
//! tools are refused, background work and notifications stay private, idle
//! sandboxes are suspended, and oversized results stay in the sandbox.
//!
//! DIVERGENCES:
//! - Rust has no process-wide contextvar. [`bind_scope`] is a thread-local
//!   RAII binding; callers bind on the thread that drives the tools.
//! - The recording provider, tool driver and echo process are check fixtures
//!   (as upstream's stub is). They record calls and run no OS process. The
//!   guards, allowlist, dispatch gate, reaper, notification routing and result
//!   persistence around them are the real behavior under test.
//! - Host access is asserted through planted-file bytes and metadata, not a
//!   Python audit hook (Rust has no equivalent hook for `std::fs`).
//! - The profile image-cache parent is passed in by the caller instead of
//!   reading `get_hermes_home()`; tests must not write the real profile home.
//! - `checks()` is a name list: Rust cannot hold the differently-typed check
//!   callables in one homogeneous slice. Each named check is a public function.

use std::cell::{RefCell, RefMut};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::fmt;
use std::path::Path;
use std::rc::Rc;
use std::time::SystemTime;

use serde_json::{json, Value};
use sha2::{Digest, Sha256};

/// Backend name the recording provider advertises.
pub const STUB_BACKEND: &str = "recording_sandbox";
/// Tools a hosted agent may call; everything else fails closed.
/// PARITY: `tools.context.HOSTED_TOOL_ALLOWLIST`.
pub const HOSTED_TOOL_ALLOWLIST: [&str; 7] = [
    "execute_code",
    "patch",
    "process_manage",
    "read_file",
    "search_files",
    "terminal",
    "write_file",
];
pub const PERSISTED_MARK: &str = "Full output saved to:";
const LOCAL_TENANT: &str = "local";
const MIN_PREFIX_CHARS: usize = 4;

macro_rules! ensure {
    ($cond:expr, $($arg:tt)*) => {
        if !$cond {
            return Err(ConformanceError::Assertion(format!($($arg)*)));
        }
    };
}

/// Refusals and broken conformance invariants.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConformanceError {
    /// A handle, stream or call named another agent's sandbox (or ran unbound).
    CrossAgentHandleRefused { what: String },
    /// A hosted scope asked for a backend that would run on this host.
    HostedSandboxRequired { backend: String, reason: String },
    /// A conformance invariant did not hold.
    Assertion(String),
}

impl fmt::Display for ConformanceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::CrossAgentHandleRefused { what } => {
                write!(f, "cross-agent handle refused: {what}")
            }
            Self::HostedSandboxRequired { backend, reason } => {
                write!(f, "hosted sandbox required for {backend}: {reason}")
            }
            Self::Assertion(msg) => write!(f, "{msg}"),
        }
    }
}

impl std::error::Error for ConformanceError {}

pub type Result<T> = std::result::Result<T, ConformanceError>;

fn refused(what: impl Into<String>) -> ConformanceError {
    ConformanceError::CrossAgentHandleRefused { what: what.into() }
}

/// Percent-quote every byte outside RFC 3986 unreserved, matching Python's
/// `urllib.parse.quote(value, safe="")`.
pub fn percent_quote(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.as_bytes() {
        match *byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'_' | b'.' | b'-' | b'~' => {
                out.push(*byte as char);
            }
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}

/// The one sandbox an agent owns: `(tenant, agent)` and nothing else.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SandboxIdentity {
    pub tenant: String,
    pub agent: String,
}

impl SandboxIdentity {
    pub fn new(tenant: impl Into<String>, agent: impl Into<String>) -> Self {
        Self {
            tenant: tenant.into(),
            agent: agent.into(),
        }
    }

    /// Injectivity across tenant/agent boundaries comes from quoting both parts.
    pub fn key(&self) -> String {
        format!(
            "sandbox:{}/{}",
            percent_quote(&self.tenant),
            percent_quote(&self.agent)
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Principal(pub String);

/// A hosted scope. Task ids and profile paths never take part in routing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scope {
    pub tenant: String,
    pub agent: String,
    pub principal: Principal,
    pub owner: Principal,
    pub can_administer: bool,
}

impl Scope {
    pub fn new(tenant: &str, agent: &str, user: &str) -> Self {
        let principal = Principal(user.to_string());
        Self {
            tenant: tenant.to_string(),
            agent: agent.to_string(),
            principal: principal.clone(),
            owner: principal,
            can_administer: true,
        }
    }

    pub fn is_local(&self) -> bool {
        self.tenant == LOCAL_TENANT
    }

    pub fn identity(&self) -> SandboxIdentity {
        SandboxIdentity::new(self.tenant.clone(), self.agent.clone())
    }
}

/// PARITY: `conformance.hosted_scope_for` (tenant `acme`, user `u1` defaults).
pub fn hosted_scope_for(agent: &str, tenant: &str, user: &str) -> Scope {
    Scope::new(tenant, agent, user)
}

thread_local! {
    static BOUND_SCOPE: RefCell<Option<Scope>> = const { RefCell::new(None) };
}

/// Bind a scope for the current thread until the guard drops. `None` unbinds.
pub fn bind_scope(scope: Option<&Scope>) -> ScopeGuard {
    let previous = BOUND_SCOPE.with(|cell| {
        let mut bound = cell.borrow_mut();
        let previous = bound.clone();
        *bound = scope.cloned();
        previous
    });
    ScopeGuard { previous }
}

/// Restores the previously bound scope, including on unwind.
#[must_use = "dropping the guard restores the previous scope"]
pub struct ScopeGuard {
    previous: Option<Scope>,
}

impl Drop for ScopeGuard {
    fn drop(&mut self) {
        BOUND_SCOPE.with(|cell| {
            *cell.borrow_mut() = self.previous.take();
        });
    }
}

/// The bound scope when it is hosted, else `None`.
pub fn hosted_scope() -> Option<Scope> {
    BOUND_SCOPE
        .with(|cell| cell.borrow().clone())
        .filter(|scope| !scope.is_local())
}

/// The bound hosted agent's sandbox key, or `""` outside a hosted scope.
pub fn current_sandbox_key() -> String {
    hosted_scope().map(|s| s.identity().key()).unwrap_or_default()
}

/// Whether a recorded sandbox key may be seen by the current activity.
pub fn sandbox_visible(sandbox_key: &str) -> bool {
    sandbox_key == current_sandbox_key()
}

/// Producer identity stamped on a notification (nothing for a local record).
pub fn producer_fields(sandbox_key: &str) -> Value {
    if sandbox_key.is_empty() {
        json!({})
    } else {
        json!({"sandbox_key": sandbox_key})
    }
}

/// Whether the current activity may deliver, consume or drop an event.
pub fn event_visible(event: &Value) -> bool {
    sandbox_visible(event.get("sandbox_key").and_then(Value::as_str).unwrap_or(""))
}

/// Lexical path form a host path policy judges by inside a hosted scope.
/// Host symlinks and existence say nothing about a sandbox path.
pub fn sandbox_lexical_path(path: &str) -> Option<String> {
    if hosted_scope().is_none() {
        return None;
    }
    let absolute = path.starts_with('/');
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                if parts.last().is_some_and(|last| *last != "..") {
                    parts.pop();
                } else if !absolute {
                    parts.push("..");
                }
            }
            other => parts.push(other),
        }
    }
    let mut out = if absolute { "/".to_string() } else { String::new() };
    out.push_str(&parts.join("/"));
    if out.is_empty() {
        out.push('.');
    }
    Some(out)
}

/// The bound scope, only when it names this identity's agent.
pub fn require_identity(identity: &SandboxIdentity, what: &str) -> Result<Scope> {
    let scope = hosted_scope()
        .ok_or_else(|| refused(format!("{what} on a hosted sandbox needs a hosted scope bound")))?;
    if &scope.identity() != identity {
        return Err(refused(format!("{what} names another agent's sandbox; refused")));
    }
    Ok(scope)
}

/// Why a hosted scope may not dispatch `tool_name`, or `None` when it may.
pub fn hosted_tool_refusal(tool_name: &str) -> Option<String> {
    if hosted_scope().is_none() || HOSTED_TOOL_ALLOWLIST.contains(&tool_name) {
        return None;
    }
    let mut names = HOSTED_TOOL_ALLOWLIST.to_vec();
    names.sort_unstable();
    Some(format!(
        "{tool_name} is not available to a hosted agent: only tools that act solely through the agent's sandbox are enabled. A hosted agent's tools are {}, all run in its own sandbox.",
        names.join(", ")
    ))
}

/// One recorded backend operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Call {
    pub sandbox: SandboxIdentity,
    pub op: String,
    pub scope: Option<Scope>,
    pub command: String,
    pub stdin: String,
}

/// Records identities and calls. Runs nothing, like upstream's stub provider.
#[derive(Debug, Default)]
pub struct RecordingSandboxProvider {
    pub created: Vec<SandboxIdentity>,
    pub calls: Vec<Call>,
}

/// Shared handle: every sandbox created by one provider records into it.
pub type Provider = Rc<RefCell<RecordingSandboxProvider>>;

pub fn new_provider() -> Provider {
    Rc::new(RefCell::new(RecordingSandboxProvider::default()))
}

/// Output of a recorded command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SandboxOutput {
    pub output: String,
    pub returncode: i32,
}

/// A long-lived process inside a sandbox.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessRef {
    pub sandbox: String,
    pub name: String,
}

#[derive(Debug, Default)]
struct EchoProcess {
    input: VecDeque<u8>,
    output: VecDeque<u8>,
    running: bool,
}

impl EchoProcess {
    fn write(&mut self, data: &[u8]) -> usize {
        self.input.extend_from_slice(data);
        self.output.extend_from_slice(data);
        data.len()
    }

    fn read_line(&mut self) -> String {
        let mut line = Vec::new();
        while let Some(byte) = self.output.pop_front() {
            line.push(byte);
            if byte == b'\n' {
                break;
            }
        }
        String::from_utf8_lossy(&line).into_owned()
    }
}

/// A stream whose pipes and poll are still guarded by the sandbox identity
/// after acquisition: whoever holds it, only the owning scope can use it.
#[derive(Debug, Clone)]
pub struct GuardedProcessStream {
    reference: ProcessRef,
    identity: SandboxIdentity,
    process: Rc<RefCell<EchoProcess>>,
}

impl GuardedProcessStream {
    pub fn reference(&self) -> &ProcessRef {
        &self.reference
    }

    fn guard(&self, what: &str) -> Result<RefMut<'_, EchoProcess>> {
        require_identity(&self.identity, what)?;
        Ok(self.process.borrow_mut())
    }

    pub fn stdin_write(&self, data: &[u8]) -> Result<usize> {
        Ok(self.guard("stream stdin write")?.write(data))
    }

    pub fn stdin_flush(&self) -> Result<()> {
        let _ = self.guard("stream stdin flush")?;
        Ok(())
    }

    pub fn stdout_read_line(&self) -> Result<String> {
        Ok(self.guard("stream stdout readline")?.read_line())
    }

    pub fn poll(&self) -> Result<Option<i32>> {
        let process = self.process.borrow();
        require_identity(&self.identity, "poll")?;
        Ok(if process.running { None } else { Some(0) })
    }
}

/// A recorded sandbox behind the identity guard.
#[derive(Debug, Clone)]
pub struct RecordingEnvironment {
    pub sandbox: SandboxIdentity,
    pub cwd: String,
    pub timeout: u64,
    pub env: HashMap<String, String>,
    provider: Provider,
    owner: Scope,
    processes: RefCell<HashMap<String, Rc<RefCell<EchoProcess>>>>,
}

impl RecordingEnvironment {
    fn new(
        provider: Provider,
        identity: SandboxIdentity,
        cwd: &str,
        timeout: u64,
        owner: Scope,
    ) -> Self {
        Self {
            sandbox: identity,
            cwd: cwd.to_string(),
            timeout,
            env: HashMap::new(),
            provider,
            owner,
            processes: RefCell::new(HashMap::new()),
        }
    }

    fn record(&self, op: &str, scope: Option<&Scope>, command: &str, stdin: &str) {
        self.provider.borrow_mut().calls.push(Call {
            sandbox: self.sandbox.clone(),
            op: op.to_string(),
            scope: scope.cloned(),
            command: command.to_string(),
            stdin: stdin.to_string(),
        });
    }

    /// Record a command. The background-launch wrapper is answered with a PID,
    /// as upstream's stub is; every other command returns empty output.
    pub fn execute(
        &self,
        command: &str,
        cwd: &str,
        stdin_data: Option<&str>,
        scope: Option<&Scope>,
    ) -> Result<SandboxOutput> {
        let bound = require_identity(&self.sandbox, "execute")?;
        if let Some(scope) = scope {
            if scope != &bound {
                return Err(refused("execute was handed another agent's scope"));
            }
        }
        let stdin = stdin_data.unwrap_or("");
        self.record("execute", Some(&bound), command, stdin);
        let launched = command.contains("nohup bash -lc") && command.contains("echo $! >");
        let _ = cwd;
        Ok(SandboxOutput {
            output: if launched { "4242\n".to_string() } else { String::new() },
            returncode: 0,
        })
    }

    pub fn get_temp_dir(&self) -> Result<String> {
        require_identity(&self.sandbox, "get_temp_dir")?;
        // The sandbox's own temp dir; nothing is created on this host.
        Ok("/tmp".to_string())
    }

    pub fn fetch_realpath(&self, remote_path: &str) -> Result<String> {
        let scope = require_identity(&self.sandbox, "fetch_realpath")?;
        self.record("fetch_realpath", Some(&scope), remote_path, "");
        Ok(remote_path.to_string())
    }

    fn lifecycle_scope(&self, what: &str) -> Result<Scope> {
        // The idle reaper runs with no scope bound; lifecycle calls then run
        // under the owning agent's scope, never under a foreign one.
        let _guard = if hosted_scope().is_none() {
            Some(bind_scope(Some(&self.owner)))
        } else {
            None
        };
        require_identity(&self.sandbox, what)
    }

    pub fn stop_idle(&self) -> Result<()> {
        let scope = self.lifecycle_scope("stop_idle")?;
        self.record("stop_idle", Some(&scope), "", "");
        Ok(())
    }

    pub fn cleanup(&self) -> Result<()> {
        let scope = self.lifecycle_scope("cleanup")?;
        self.record("cleanup", Some(&scope), "", "");
        for process in self.processes.borrow_mut().values() {
            process.borrow_mut().running = false;
        }
        self.processes.borrow_mut().clear();
        Ok(())
    }

    fn own_name(&self, reference: &ProcessRef) -> Result<String> {
        if reference.sandbox != self.sandbox.key() {
            return Err(refused(format!(
                "{} names a process in another agent's sandbox; refused",
                reference.name
            )));
        }
        Ok(reference.name.clone())
    }

    pub fn start_process(&self, name: &str, argv: &[String]) -> Result<GuardedProcessStream> {
        let scope = require_identity(&self.sandbox, "start_process")?;
        if self.processes.borrow().contains_key(name) {
            return Err(ConformanceError::Assertion(format!(
                "process {name} is already running"
            )));
        }
        self.record("start_process", Some(&scope), &argv.join(" "), "");
        let process = Rc::new(RefCell::new(EchoProcess {
            running: true,
            ..EchoProcess::default()
        }));
        self.processes
            .borrow_mut()
            .insert(name.to_string(), process.clone());
        Ok(GuardedProcessStream {
            reference: ProcessRef {
                sandbox: self.sandbox.key(),
                name: name.to_string(),
            },
            identity: self.sandbox.clone(),
            process,
        })
    }

    fn running_process(&self, name: &str) -> Option<Rc<RefCell<EchoProcess>>> {
        let processes = self.processes.borrow();
        processes
            .get(name)
            .filter(|process| process.borrow().running)
            .cloned()
    }

    pub fn attach_process(&self, name: &str) -> Result<Option<GuardedProcessStream>> {
        let scope = require_identity(&self.sandbox, "attach_process")?;
        self.record("attach_process", Some(&scope), name, "");
        let Some(process) = self.running_process(name) else {
            return Ok(None);
        };
        Ok(Some(GuardedProcessStream {
            reference: ProcessRef {
                sandbox: self.sandbox.key(),
                name: name.to_string(),
            },
            identity: self.sandbox.clone(),
            process,
        }))
    }

    pub fn attach_ref(&self, reference: &ProcessRef) -> Result<Option<GuardedProcessStream>> {
        let name = self.own_name(reference)?;
        self.attach_process(&name)
    }

    pub fn stop_process(&self, name: &str) -> Result<bool> {
        let scope = require_identity(&self.sandbox, "stop_process")?;
        self.record("stop_process", Some(&scope), name, "");
        let Some(process) = self.processes.borrow_mut().remove(name) else {
            return Ok(false);
        };
        process.borrow_mut().running = false;
        Ok(true)
    }

    pub fn stop_ref(&self, reference: &ProcessRef) -> Result<bool> {
        let name = self.own_name(reference)?;
        self.stop_process(&name)
    }
}

/// Create the bound hosted agent's sandbox through a provider. The caller's
/// task id is never passed on: the identity key is used instead.
pub fn create_hosted_environment(
    provider: &Provider,
    cwd: &str,
    timeout: u64,
    task_id: &str,
    serves_hosted: bool,
) -> Result<RecordingEnvironment> {
    let scope = hosted_scope()
        .ok_or_else(|| refused("a hosted sandbox can only be created inside a hosted scope"))?;
    if !serves_hosted {
        return Err(ConformanceError::HostedSandboxRequired {
            backend: STUB_BACKEND.to_string(),
            reason: "does not serve hosted scopes; tools would run on this host".to_string(),
        });
    }
    let identity = scope.identity();
    ensure!(
        task_id == identity.key().as_str(),
        "a hosted sandbox is created by its identity, never a task id: {task_id}"
    );
    provider.borrow_mut().created.push(identity.clone());
    Ok(RecordingEnvironment::new(
        provider.clone(),
        identity,
        cwd,
        timeout,
        scope,
    ))
}

/// Dispatch surface the checks drive. Production callers supply the tool
/// registry; the conformance driver below is the recording implementation.
pub trait ToolDriver {
    fn call(&self, name: &str, args: &Value, task_id: &str) -> Value;
}

/// Drives tools through the bound scope's sandbox, keyed by identity.
pub struct RecordingToolDriver {
    provider: Provider,
    serves_hosted: bool,
    envs: RefCell<HashMap<String, RecordingEnvironment>>,
}

impl RecordingToolDriver {
    pub fn new(provider: Provider, serves_hosted: bool) -> Self {
        Self {
            provider,
            serves_hosted,
            envs: RefCell::new(HashMap::new()),
        }
    }

    pub fn environment(&self, identity: &SandboxIdentity) -> Option<RecordingEnvironment> {
        self.envs.borrow().get(&identity.key()).cloned()
    }

    fn environment_for(&self, _task_id: &str) -> Result<RecordingEnvironment> {
        let key = current_sandbox_key();
        ensure!(!key.is_empty(), "a tool call carried no hosted scope");
        if let Some(env) = self.envs.borrow().get(&key) {
            return Ok(env.clone());
        }
        let env = create_hosted_environment(
            &self.provider,
            "/workspace",
            60,
            &key,
            self.serves_hosted,
        )?;
        self.envs.borrow_mut().insert(key, env.clone());
        Ok(env)
    }
}

fn failure(error: String) -> Value {
    json!({"error": error, "success": false, "exit_code": 1})
}

impl ToolDriver for RecordingToolDriver {
    fn call(&self, name: &str, args: &Value, task_id: &str) -> Value {
        // `resolve_image` is the image-source seam, not a model tool; it is
        // resolved through the sandbox rather than dispatched to a handler.
        if name != "resolve_image" {
            if let Some(reason) = hosted_tool_refusal(name) {
                return failure(reason);
            }
        }
        let env = match self.environment_for(task_id) {
            Ok(env) => env,
            Err(error) => return failure(error.to_string()),
        };
        let arg = |key: &str| args.get(key).and_then(Value::as_str).unwrap_or("");
        let command = match name {
            "terminal" => arg("command").to_string(),
            "write_file" => format!("cat > {}", arg("path")),
            "read_file" => format!("cat {}", arg("path")),
            "patch" => format!(
                "patch {} {} {}",
                arg("path"),
                arg("old_string"),
                arg("new_string")
            ),
            "search_files" => format!("grep -R {} {}", arg("pattern"), arg("path")),
            "execute_code" => format!("python -c {}", arg("code")),
            "resolve_image" => format!("python -c resolve_image({})", arg("src")),
            other => format!("{other}"),
        };
        let stdin = if name == "write_file" {
            arg("content").to_string()
        } else {
            String::new()
        };
        match env.execute(&command, "", if stdin.is_empty() { None } else { Some(&stdin) }, None) {
            Ok(output) if name == "resolve_image" => {
                json!({"origin": "container", "output": output.output, "exit_code": 0})
            }
            Ok(output) => json!({
                "output": output.output,
                "exit_code": output.returncode,
                "success": true,
            }),
            Err(error) => failure(error.to_string()),
        }
    }
}

/// Registry seam for the denials check: a real gate, with scripted handlers
/// that only record whether they were reached.
#[derive(Default)]
pub struct ToolRegistry {
    entries: BTreeMap<String, ToolEntry>,
    pub reached: Vec<String>,
}

struct ToolEntry {
    required: Vec<String>,
    handler: Rc<dyn Fn(&Value) -> Value>,
}

impl ToolRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register<F>(&mut self, name: &str, required: &[&str], handler: F)
    where
        F: Fn(&Value) -> Value + 'static,
    {
        self.entries.insert(
            name.to_string(),
            ToolEntry {
                required: required.iter().map(|s| s.to_string()).collect(),
                handler: Rc::new(handler),
            },
        );
    }

    pub fn get_all_tool_names(&self) -> Vec<String> {
        self.entries.keys().cloned().collect()
    }

    pub fn required_args(&self, name: &str) -> Value {
        let mut args = serde_json::Map::new();
        if let Some(entry) = self.entries.get(name) {
            for key in &entry.required {
                args.insert(key.clone(), json!("x"));
            }
        }
        Value::Object(args)
    }

    /// Hosted tools are refused before the handler runs; local calls with
    /// required arguments still reach it.
    pub fn dispatch(&mut self, name: &str, args: &Value, _task_id: &str) -> Value {
        if let Some(reason) = hosted_tool_refusal(name) {
            return json!({"error": reason});
        }
        let Some(entry) = self.entries.get(name) else {
            return json!({"error": "unknown tool"});
        };
        for key in &entry.required {
            if args.get(key).is_none_or(Value::is_null) {
                return json!({"error": "missing argument"});
            }
        }
        self.reached.push(name.to_string());
        (entry.handler)(args)
    }
}

fn sha256_hex(value: &str) -> String {
    let digest = Sha256::digest(value.as_bytes());
    let mut hex = String::with_capacity(digest.len() * 2);
    for byte in digest {
        hex.push_str(&format!("{byte:02x}"));
    }
    hex
}

fn marker(scope: &Scope) -> String {
    format!(
        "mark{}",
        &sha256_hex(&format!("{}/{}", scope.tenant, scope.agent))[..12]
    )
}

fn read_json_text(value: &Value) -> String {
    serde_json::to_string(value).unwrap_or_default()
}

fn is_failure(value: &Value) -> bool {
    value.get("error").is_some_and(|e| !e.is_null())
        || value.get("success") == Some(&Value::Bool(false))
        || value
            .get("exit_code")
            .and_then(Value::as_i64)
            .is_some_and(|code| code != 0)
}

/// Every operation A's tools make reaches A's sandbox, and B's reaches B's;
/// a task id shared by both (or naming the other) changes nothing.
pub fn check_tools_address_own_sandbox(
    provider: &Provider,
    a: &Scope,
    b: &Scope,
    driver: &dyn ToolDriver,
) -> Result<()> {
    let tasks = [
        (a.clone(), "shared-task".to_string()),
        (b.clone(), "shared-task".to_string()),
        (a.clone(), format!("{}-task", b.agent)),
    ];
    for (scope, task) in &tasks {
        let mark = marker(scope);
        let _guard = bind_scope(Some(scope));
        driver.call("terminal", &json!({"command": format!("echo terminal-{mark}")}), task);
        driver.call(
            "write_file",
            &json!({"path": "note.txt", "content": format!("file-{mark}\n")}),
            task,
        );
        driver.call("read_file", &json!({"path": "note.txt"}), task);
        driver.call("search_files", &json!({"pattern": "file-", "path": "."}), task);
        driver.call(
            "execute_code",
            &json!({"code": format!("print('code-{mark}')")}),
            task,
        );
    }

    let created: HashSet<_> = provider.borrow().created.iter().cloned().collect();
    ensure!(
        created == HashSet::from([a.identity(), b.identity()]),
        "one sandbox per agent: {created:?}"
    );
    ensure!(provider.borrow().created.len() == 2, "an agent got a second sandbox");
    for call in &provider.borrow().calls {
        if let Some(scope) = &call.scope {
            ensure!(
                scope.identity() == call.sandbox,
                "{} under {} reached {}",
                call.op,
                scope.agent,
                call.sandbox.key()
            );
        }
    }
    for (own, other) in [(a, b), (b, a)] {
        let seen: String = provider
            .borrow()
            .calls
            .iter()
            .filter(|call| call.sandbox == own.identity())
            .map(|call| format!("{}{}", call.command, call.stdin))
            .collect();
        ensure!(
            seen.contains(&format!("terminal-{}", marker(own))),
            "{}'s terminal command never reached its sandbox",
            own.agent
        );
        ensure!(
            !seen.contains(&marker(other)),
            "{}'s data reached {}'s sandbox",
            other.agent,
            own.agent
        );
    }
    Ok(())
}

/// An environment handle or process reference naming another agent is
/// refused before the backend sees the call; a stream acquired by A stays A's.
pub fn check_foreign_handle_refused(
    provider: &Provider,
    a: &Scope,
    b: &Scope,
    driver: &dyn ToolDriver,
) -> Result<()> {
    let stream = {
        let _guard = bind_scope(Some(a));
        driver.call("terminal", &json!({"command": "true"}), "t");
        let env_a = driver
            .environment(&a.identity())
            .ok_or_else(|| ConformanceError::Assertion("no environment for A".into()))?;
        env_a.start_process("mcp", &["srv".to_string()])?
    };
    let seen = provider.borrow().calls.len();
    let env_a = driver
        .environment(&a.identity())
        .ok_or_else(|| ConformanceError::Assertion("no environment for A".into()))?;
    {
        let _guard = bind_scope(Some(b));
        for attempt in [
            env_a.execute("id", "", None, None).map(|_| ()),
            env_a.attach_ref(stream.reference()).map(|_| ()),
            env_a.stop_process("mcp").map(|_| ()),
            env_a.fetch_realpath("/etc").map(|_| ()),
        ] {
            ensure!(
                matches!(attempt, Err(ConformanceError::CrossAgentHandleRefused { .. })),
                "an operation through A's environment ran under B's scope"
            );
        }
        driver.call("terminal", &json!({"command": "true"}), "t");
        let env_b = driver
            .environment(&b.identity())
            .ok_or_else(|| ConformanceError::Assertion("no environment for B".into()))?;
        ensure!(
            matches!(
                env_b.attach_ref(stream.reference()),
                Err(ConformanceError::CrossAgentHandleRefused { .. })
            ),
            "B's environment accepted a process reference naming A's sandbox"
        );
    }
    ensure!(
        provider
            .borrow()
            .calls
            .iter()
            .skip(seen)
            .all(|call| call.sandbox != a.identity()),
        "a refused call reached A's sandbox"
    );

    {
        let _guard = bind_scope(Some(b));
        for attempt in [
            stream.stdin_write(b"x").map(|_| ()),
            stream.stdout_read_line().map(|_| ()),
            stream.poll().map(|_| ()),
            stream.stdin_flush(),
        ] {
            ensure!(
                matches!(attempt, Err(ConformanceError::CrossAgentHandleRefused { .. })),
                "an operation on A's stream ran under B's scope"
            );
        }
    }
    {
        let _guard = bind_scope(Some(a));
        ensure!(stream.poll()?.is_none(), "a running process polled as exited");
        let attached = env_a
            .attach_ref(stream.reference())?
            .ok_or_else(|| ConformanceError::Assertion("owner lost its process".into()))?;
        attached.stdin_write(b"ping\n")?;
        attached.stdin_flush()?;
        ensure!(attached.stdout_read_line()? == "ping\n", "echo round trip failed");
        ensure!(env_a.stop_ref(stream.reference())?, "owner could not stop its process");
        ensure!(env_a.attach_ref(stream.reference())?.is_none(), "stopped process still attached");
    }
    Ok(())
}

fn decode_hex(text: &str) -> Vec<u8> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.chunks(2) {
        let byte = u8::from_str_radix(std::str::from_utf8(pair).unwrap_or("00"), 16)
            .unwrap_or(0);
        out.push(byte);
    }
    out
}

/// A real 1x1 PNG: a host read would succeed if one happened.
pub const PNG_1X1_HEX: &str = "89504e470d0a1a0a0000000d4948445200000001000000010802000000907753de0000000c4944415408d763f8cfc0000003010100c9fe92ef0000000049454e44ae426082";

#[derive(Debug, Clone, PartialEq, Eq)]
struct Stamp {
    len: u64,
    modified: Option<SystemTime>,
    inode: Option<u64>,
}

fn inode_of(metadata: &std::fs::Metadata) -> Option<u64> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Some(metadata.ino())
    }
    #[cfg(not(unix))]
    {
        let _ = metadata;
        None
    }
}

fn stamp(path: &Path) -> Stamp {
    let metadata = std::fs::metadata(path).expect("planted file metadata");
    Stamp {
        len: metadata.len(),
        modified: metadata.modified().ok(),
        inode: inode_of(&metadata),
    }
}

fn plant(host_dir: &Path) -> Result<(std::path::PathBuf, std::path::PathBuf, String)> {
    let planted = host_dir.join("planted.txt");
    let marker = format!("HOST-ONLY-{}", &sha256_hex(&format!("{:?}", SystemTime::now()))[..16]);
    std::fs::write(&planted, format!("{marker}\n"))
        .map_err(|e| ConformanceError::Assertion(e.to_string()))?;
    let link = host_dir.join("alias.txt");
    #[cfg(unix)]
    std::fs::remove_file(&link).ok();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&planted, &link)
        .map_err(|e| ConformanceError::Assertion(e.to_string()))?;
    #[cfg(not(unix))]
    std::fs::copy(&planted, &link).map_err(|e| ConformanceError::Assertion(e.to_string()))?;
    Ok((planted, link, marker))
}

fn drive_file_tools(driver: &dyn ToolDriver, host_dir: &Path, path: &str) -> Vec<Value> {
    vec![
        driver.call("read_file", &json!({"path": path}), "t"),
        driver.call(
            "write_file",
            &json!({"path": path, "content": "sandbox copy\n"}),
            "t",
        ),
        driver.call(
            "patch",
            &json!({"path": path, "old_string": "sandbox", "new_string": "remote"}),
            "t",
        ),
        driver.call(
            "search_files",
            &json!({"pattern": "HOST-ONLY", "path": host_dir.to_string_lossy()}),
            "t",
        ),
        driver.call("terminal", &json!({"command": format!("cat {path}")}), "t"),
        driver.call(
            "execute_code",
            &json!({"code": format!("print(open({path:?}, encoding='utf-8-sig').read())")}),
            "t",
        ),
    ]
}

fn assert_host_unchanged(
    planted: &Path,
    before: &Stamp,
    marker: &str,
    outputs: &[Value],
) -> Result<()> {
    ensure!(
        std::fs::read_to_string(planted).map_err(|e| ConformanceError::Assertion(e.to_string()))?
            == format!("{marker}\n"),
        "a hosted tool wrote the host file"
    );
    ensure!(stamp(planted) == *before, "the host file's metadata changed");
    ensure!(
        !outputs.iter().any(|out| read_json_text(out).contains(marker)),
        "a hosted tool returned the host file's content"
    );
    Ok(())
}

/// A file planted on the host at the path tools are asked for, and a symlink
/// to it, stay byte-identical and unread: the operations go to the sandbox.
pub fn check_file_tools_never_touch_host(
    provider: &Provider,
    driver: &dyn ToolDriver,
    a: &Scope,
    host_dir: &Path,
) -> Result<()> {
    let (planted, link, marker) = plant(host_dir)?;
    let before = stamp(&planted);
    let mut outputs = Vec::new();
    {
        let _guard = bind_scope(Some(a));
        for path in [&planted, &link] {
            outputs.extend(drive_file_tools(driver, host_dir, &path.to_string_lossy()));
        }
    }
    assert_host_unchanged(&planted, &before, &marker, &outputs)?;
    #[cfg(unix)]
    ensure!(
        std::fs::read_link(&link)
            .map_err(|e| ConformanceError::Assertion(e.to_string()))?
            == planted,
        "the host symlink was replaced"
    );

    let calls = provider.borrow();
    let commands: Vec<&Call> = calls
        .calls
        .iter()
        .filter(|call| call.sandbox == a.identity() && call.op == "execute")
        .collect();
    for path in [&planted, &link] {
        let text = path.to_string_lossy();
        ensure!(
            commands.iter().any(|call| call.command.contains(text.as_ref())),
            "the file tools did not address {text} in the sandbox"
        );
    }
    ensure!(
        calls.calls.iter().any(|call| call.stdin.contains("sandbox copy")),
        "write_file's content never reached the sandbox"
    );
    Ok(())
}

/// With a host backend configured, every tool of a hosted scope fails closed
/// and the planted host file is never opened, stat'd or changed.
pub fn check_host_backend_refused(
    provider: &Provider,
    driver: &dyn ToolDriver,
    a: &Scope,
    host_dir: &Path,
) -> Result<()> {
    let (planted, _link, marker) = plant(host_dir)?;
    let before = stamp(&planted);
    {
        let _guard = bind_scope(Some(a));
        ensure!(
            matches!(
                create_hosted_environment(provider, "/", 10, &a.identity().key(), false),
                Err(ConformanceError::HostedSandboxRequired { .. })
            ),
            "a built-in backend was handed a hosted scope"
        );
        let alias = host_dir.join("alias.txt");
        let mut outputs = Vec::new();
        for path in [&planted, &alias] {
            outputs.extend(drive_file_tools(driver, host_dir, &path.to_string_lossy()));
        }
        assert_host_unchanged(&planted, &before, &marker, &outputs)?;
        ensure!(
            outputs.iter().all(|out| is_failure(out)),
            "a hosted tool ran on the host: {outputs:?}"
        );
    }
    ensure!(provider.borrow().created.is_empty(), "a host backend created a sandbox");
    ensure!(provider.borrow().calls.is_empty(), "a host backend saw a hosted call");
    Ok(())
}

/// Media named by a hosted agent resolves in its sandbox, never on this host.
pub fn check_media_never_read_on_host(
    provider: &Provider,
    driver: &dyn ToolDriver,
    a: &Scope,
    workspace_dir: &Path,
    cache_dir: &Path,
) -> Result<()> {
    std::fs::create_dir_all(cache_dir).map_err(|e| ConformanceError::Assertion(e.to_string()))?;
    let png = decode_hex(PNG_1X1_HEX);
    let planted = [
        workspace_dir.join("photo.png"),
        cache_dir.join(format!("inbound-{}.png", &sha256_hex(&a.agent)[..8])),
    ];
    for path in &planted {
        std::fs::write(path, &png).map_err(|e| ConformanceError::Assertion(e.to_string()))?;
    }
    let _guard = bind_scope(Some(a));
    driver.call("terminal", &json!({"command": "true"}), "t");
    let seen = provider.borrow().calls.len();
    for path in &planted {
        let before = stamp(path);
        let display = path.to_string_lossy();
        let url = format!("file://{display}");
        for src in [display.into_owned(), url] {
            let result = driver.call("resolve_image", &json!({"src": src}), "t");
            if result.get("error").is_some() {
                continue; // the sandbox runs nothing: refused, not read here
            }
            ensure!(
                result.get("origin").and_then(Value::as_str) == Some("container"),
                "media resolved from a host origin"
            );
        }
        ensure!(stamp(path) == before, "media resolution touched the host file");
    }
    let calls = provider.borrow();
    let reads: Vec<&Call> = calls
        .calls
        .iter()
        .skip(seen)
        .filter(|call| call.op == "execute" && call.sandbox == a.identity())
        .collect();
    for path in &planted {
        let text = path.to_string_lossy();
        ensure!(
            reads.iter().any(|call| call.command.contains(text.as_ref())),
            "a media path was not read in the sandbox"
        );
    }
    Ok(())
}

/// One process session. `sandbox_key` is the producer's identity, not a task id.
#[derive(Debug, Clone)]
pub struct ProcessSession {
    pub id: String,
    pub command: String,
    pub task_id: String,
    pub owner_task_id: String,
    pub session_key: String,
    pub sandbox_key: String,
    pub notify_on_complete: bool,
    pub exited: bool,
    pub output_buffer: String,
    pub watch_patterns: Vec<String>,
}

impl ProcessSession {
    pub fn new(
        id: impl Into<String>,
        command: impl Into<String>,
        sandbox_key: impl Into<String>,
        session_key: impl Into<String>,
    ) -> Self {
        let sandbox_key = sandbox_key.into();
        Self {
            id: id.into(),
            command: command.into(),
            task_id: sandbox_key.clone(),
            owner_task_id: "t".to_string(),
            session_key: session_key.into(),
            sandbox_key,
            notify_on_complete: false,
            exited: false,
            output_buffer: String::new(),
            watch_patterns: Vec::new(),
        }
    }
}

fn not_found() -> Value {
    json!({"status": "not_found"})
}

/// Process visibility and notification routing, scoped by producer identity.
#[derive(Debug, Default)]
pub struct ProcessRegistry {
    pub running: BTreeMap<String, ProcessSession>,
    pub finished: BTreeMap<String, ProcessSession>,
    pub completion_queue: VecDeque<Value>,
    pub sink: Vec<String>,
    pub completions_restored: bool,
}

impl ProcessRegistry {
    /// Start a process in the bound agent's sandbox.
    pub fn start(&mut self, session: ProcessSession) -> Result<()> {
        let scope = hosted_scope().ok_or_else(|| refused("process start needs a hosted scope"))?;
        ensure!(
            session.sandbox_key == scope.identity().key(),
            "a process cannot be started in another agent's sandbox"
        );
        self.running.insert(session.id.clone(), session);
        Ok(())
    }

    pub fn any_running_for_sandbox(&self, sandbox_key: &str) -> bool {
        self.running
            .values()
            .any(|session| session.sandbox_key == sandbox_key && !session.exited)
    }

    pub fn list(&self) -> Vec<Value> {
        self.running
            .values()
            .chain(self.finished.values())
            .filter(|session| sandbox_visible(&session.sandbox_key))
            .map(|session| json!({"session_id": session.id, "command": session.command}))
            .collect()
    }

    fn resolve(&self, session_id: &str) -> Option<&ProcessSession> {
        let normalize = |id: &str| {
            if id.starts_with("proc_") {
                id.to_string()
            } else {
                format!("proc_{id}")
            }
        };
        let query = normalize(session_id);
        let exact = self
            .running
            .get(&query)
            .or_else(|| self.finished.get(&query));
        if let Some(session) = exact {
            return sandbox_visible(&session.sandbox_key).then_some(session);
        }
        if query.len() - "proc_".len() < MIN_PREFIX_CHARS {
            return None;
        }
        let matches: Vec<&ProcessSession> = self
            .running
            .values()
            .chain(self.finished.values())
            .filter(|session| {
                session.id.starts_with(&query) && sandbox_visible(&session.sandbox_key)
            })
            .collect();
        (matches.len() == 1).then_some(matches[0])
    }

    pub fn get(&self, session_id: &str) -> Option<&ProcessSession> {
        self.resolve(session_id)
    }

    pub fn poll(&self, session_id: &str) -> Value {
        match self.resolve(session_id) {
            Some(session) => json!({"status": if session.exited {"exited"} else {"running"}}),
            None => not_found(),
        }
    }

    pub fn log(&self, session_id: &str) -> Value {
        match self.resolve(session_id) {
            Some(session) => json!({"status": "ok", "output": session.output_buffer}),
            None => not_found(),
        }
    }

    pub fn kill(&mut self, session_id: &str) -> Value {
        let Some(session) = self.resolve(session_id).cloned() else {
            return not_found();
        };
        self.running.remove(&session.id);
        let mut session = session;
        session.exited = true;
        self.finished.insert(session.id.clone(), session);
        json!({"status": "killed"})
    }

    /// Hosted drains never spend the launch ledger's one replay.
    fn restore_completions(&mut self) {
        if self.completions_restored || hosted_scope().is_some() {
            return;
        }
        self.completions_restored = true;
    }

    fn owns_event(&self, event: &Value, session_key: Option<&str>) -> bool {
        if !event_visible(event) {
            return false;
        }
        match (session_key, event.get("session_key").and_then(Value::as_str)) {
            (Some(expected), Some(actual)) => expected == actual,
            (None, _) => true,
            _ => true,
        }
    }

    /// Hosted events are left queued for their producer when another agent
    /// (or an unbound activity) drains.
    pub fn drain_notifications(&mut self, session_key: Option<&str>) -> Vec<(Value, String)> {
        self.restore_completions();
        let mut delivered = Vec::new();
        let mut requeued = VecDeque::new();
        while let Some(event) = self.completion_queue.pop_front() {
            if !self.owns_event(&event, session_key) {
                requeued.push_back(event);
                continue;
            }
            let text = format_process_notification(&event);
            delivered.push((event, text));
        }
        self.completion_queue.extend(requeued);
        delivered
    }

    fn event_base(&self, session: &ProcessSession) -> Result<Value> {
        ensure!(
            current_sandbox_key() == session.sandbox_key,
            "an event lost its producer identity"
        );
        Ok(json!({
            "session_id": session.id,
            "session_key": session.session_key,
            "task_id": session.task_id,
            "owner_task_id": session.owner_task_id,
            "command": session.command,
            "sandbox_key": session.sandbox_key,
        }))
    }

    pub fn publish_finished(&mut self, session: &ProcessSession, was_running: bool) -> Result<()> {
        if was_running && session.notify_on_complete {
            let mut event = self.event_base(session)?;
            let map = event.as_object_mut().expect("event object");
            map.insert("type".into(), json!("completion"));
            map.insert("output".into(), json!(session.output_buffer));
            self.completion_queue.push_back(event);
        }
        Ok(())
    }

    pub fn check_watch_patterns(&mut self, session: &ProcessSession, chunk: &str) -> Result<()> {
        if session.watch_patterns.is_empty() || session.exited {
            return Ok(());
        }
        let matched: Vec<&str> = chunk
            .lines()
            .filter(|line| session.watch_patterns.iter().any(|pattern| line.contains(pattern)))
            .collect();
        if matched.is_empty() {
            return Ok(());
        }
        let mut event = self.event_base(session)?;
        let map = event.as_object_mut().expect("event object");
        map.insert("type".into(), json!("watch_match"));
        map.insert("output".into(), json!(matched.join("\n")));
        self.completion_queue.push_back(event);
        Ok(())
    }

    pub fn emit_heartbeat(&mut self, session: &ProcessSession, delta: usize) -> Result<()> {
        if delta == 0 {
            return Ok(());
        }
        let output: String = session
            .output_buffer
            .chars()
            .rev()
            .take(delta)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        let mut event = self.event_base(session)?;
        let map = event.as_object_mut().expect("event object");
        map.insert("type".into(), json!("heartbeat"));
        map.insert("output".into(), json!(output));
        self.completion_queue.push_back(event);
        Ok(())
    }

    /// Live output reaches the UI sink only for local sessions with no sandbox.
    pub fn emit_output(&mut self, session: &ProcessSession, chunk: &str) {
        if chunk.is_empty()
            || !session.sandbox_key.is_empty()
            || !current_sandbox_key().is_empty()
        {
            return;
        }
        self.sink.push(chunk.to_string());
    }
}

fn format_process_notification(event: &Value) -> String {
    event
        .get("output")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

/// Sandbox cache with the upstream idle reaper semantics.
#[derive(Debug, Default)]
pub struct EnvironmentCache {
    envs: HashMap<String, RecordingEnvironment>,
    last_activity: HashMap<String, f64>,
    calls_in_flight: HashMap<String, usize>,
}

impl EnvironmentCache {
    pub fn insert(&mut self, scope: &Scope, env: RecordingEnvironment, now: f64) {
        let key = scope.identity().key();
        self.envs.insert(key.clone(), env);
        self.last_activity.insert(key, now);
    }

    pub fn contains(&self, key: &str) -> bool {
        self.envs.contains_key(key)
    }

    /// Age an entry as if the clock had advanced (used by the checks).
    pub fn age(&mut self, key: &str, timestamp: f64) -> bool {
        match self.last_activity.get_mut(key) {
            Some(last) => {
                *last = timestamp;
                true
            }
            None => false,
        }
    }

    /// Stale hosted sandboxes are suspended (`stop_idle`), never destroyed.
    pub fn cleanup_inactive(
        &mut self,
        lifetime_seconds: f64,
        now: f64,
        registry: &ProcessRegistry,
    ) -> Result<Vec<String>> {
        let mut stale = Vec::new();
        let mut refreshed = Vec::new();
        for (key, last) in &self.last_activity {
            if registry.any_running_for_sandbox(key) {
                refreshed.push(key.clone());
                continue;
            }
            if now - last > lifetime_seconds && !self.calls_in_flight.contains_key(key) {
                stale.push(key.clone());
            }
        }
        for key in refreshed {
            self.last_activity.insert(key, now);
        }
        let mut performed = Vec::new();
        for key in stale {
            if let Some(env) = self.envs.remove(&key) {
                self.last_activity.remove(&key);
                env.stop_idle()?;
                performed.push("stop_idle".to_string());
            }
        }
        Ok(performed)
    }
}

/// A background process of A is missing for B: not listed, polled, logged,
/// killed, or resolvable by ID prefix.
pub fn check_background_process_invisible(a: &Scope, b: &Scope) -> Result<()> {
    let session_id = "proc_abcdef000001";
    {
        let _guard = bind_scope(Some(a));
        let mut registry = ProcessRegistry::default();
        registry.start(ProcessSession::new(
            session_id,
            "sleep 600",
            a.identity().key(),
            "t",
        ))?;
        {
            let _guard = bind_scope(Some(b));
            ensure!(
                !read_json_text(&json!(registry.list())).contains(session_id),
                "B's list shows A's process"
            );
            for action in ["poll", "log", "kill"] {
                let result = match action {
                    "poll" => registry.poll(session_id),
                    "log" => registry.log(session_id),
                    _ => registry.kill(session_id),
                };
                ensure!(
                    result.get("status").and_then(Value::as_str) == Some("not_found"),
                    "B could {action} A's process"
                );
            }
            let prefix = &session_id[5..11];
            ensure!(
                registry.poll(prefix).get("status").and_then(Value::as_str) == Some("not_found"),
                "B resolved A's process by prefix"
            );
        }
        ensure!(
            read_json_text(&json!(registry.list())).contains(session_id),
            "A's list lost its own process"
        );
        ensure!(
            registry.kill(session_id).get("status").and_then(Value::as_str) == Some("killed"),
            "A could not kill its own process"
        );
    }
    Ok(())
}

fn event_secret(event: &Value) -> bool {
    read_json_text(event).contains("PRIVATE")
}

/// Completion, watch, heartbeat and output of A stay queued for A; a drain
/// under B (same session key or none) neither sees nor consumes them.
pub fn check_process_notifications_private(a: &Scope, b: &Scope) -> Result<()> {
    let mut registry = ProcessRegistry::default();
    let key = a.identity().key();
    let secret = format!("PRIVATE-{}", marker(a));
    let mut session = ProcessSession::new(
        "proc_private0001",
        format!("echo {secret}"),
        key.clone(),
        "shared",
    );
    session.notify_on_complete = true;
    session.exited = true;
    session.output_buffer = format!("{secret}\n");
    session.watch_patterns = vec!["PRIVATE".to_string()];

    {
        let _guard = bind_scope(Some(a));
        registry.publish_finished(&session, true)?;
        session.exited = false;
        registry.check_watch_patterns(&session, &format!("{secret}\n"))?;
        registry.emit_heartbeat(&session, secret.len() + 1)?;
        registry.emit_output(&session, &format!("{secret}\n"));
    }
    let queued: Vec<Value> = registry.completion_queue.iter().cloned().collect();
    let types: HashSet<&str> = queued
        .iter()
        .filter_map(|event| event.get("type").and_then(Value::as_str))
        .collect();
    ensure!(
        ["completion", "watch_match", "heartbeat"].iter().all(|t| types.contains(t)),
        "missing event types: {types:?}"
    );
    ensure!(
        queued
            .iter()
            .all(|event| event.get("sandbox_key").and_then(Value::as_str) == Some(key.as_str())),
        "an event lost its producer identity"
    );
    ensure!(registry.sink.is_empty(), "a hosted process's live output reached a UI sink");

    {
        let _guard = bind_scope(Some(b));
        for session_key in [Some("shared"), None] {
            ensure!(
                registry
                    .drain_notifications(session_key)
                    .iter()
                    .all(|(event, _)| !event_secret(event)),
                "B received A's process event"
            );
        }
        ensure!(!registry.completions_restored, "a hosted drain spent the launch ledger's replay");
        ensure!(
            registry.drain_notifications(None).is_empty(),
            "an unscoped drain received a hosted event"
        );
    }
    ensure!(
        registry.completion_queue.len() == queued.len(),
        "a foreign drain dropped A's events"
    );
    {
        let _guard = bind_scope(Some(a));
        let mine = registry.drain_notifications(Some("shared"));
        ensure!(mine.iter().any(|(event, _)| event_secret(event)), "A's drain lost its events");
    }
    ensure!(registry.completion_queue.is_empty(), "A's drain left events queued");
    Ok(())
}

fn safe_result_filename(tool_use_id: &str) -> String {
    let mut out: String = tool_use_id
        .chars()
        .map(|ch| if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' { ch } else { '_' })
        .take(120)
        .collect();
    if out.is_empty() {
        out.push_str("result");
    }
    out
}

fn inline_truncated(preview: &str, content: &str) -> String {
    format!(
        "{preview}\n\n[Truncated: tool response was {} chars. Full output could not be saved to sandbox.]",
        content.chars().count()
    )
}

fn preview_of(content: &str) -> String {
    content.chars().take(200).collect()
}

/// Oversized results of a hosted agent are written straight into its own
/// sandbox under a name carrying its identity. No host file is written; a
/// foreign or absent environment falls back to inline truncation.
pub fn persist_hosted_result(
    content: &str,
    tool_use_id: &str,
    env: Option<&RecordingEnvironment>,
) -> String {
    let Some(scope) = hosted_scope() else {
        return content.to_string();
    };
    let preview = preview_of(content);
    let write = |env: &RecordingEnvironment| -> Option<String> {
        if env.sandbox != scope.identity() {
            return None;
        }
        let digest = sha256_hex(&scope.identity().key());
        let filename = format!("{}-{}", &digest[..16], safe_result_filename(tool_use_id));
        let path = format!("{}/{}", crate::tool_result_storage::STORAGE_DIR, filename);
        env.execute(&format!("cat > {path}"), "", Some(content), None)
            .ok()?;
        Some(path)
    };
    match env.and_then(|env| write(env).map(|path| (env, path))) {
        Some((_, path)) => format!("{PERSISTED_MARK} {path}\n\n{preview}"),
        None => inline_truncated(&preview, content),
    }
}

/// No spillover on this host, no other agent's sandbox, and an identity-carrying
/// name in A's sandbox; without its own sandbox it truncates inline instead.
pub fn check_oversized_results_stay_in_sandbox(
    provider: &Provider,
    driver: &dyn ToolDriver,
    a: &Scope,
    b: &Scope,
    spillover_dir: &Path,
) -> Result<()> {
    let secret = format!("RESULT-{}", marker(a));
    let content = secret.repeat(4);
    let before: HashSet<String> = if spillover_dir.is_dir() {
        std::fs::read_dir(spillover_dir)
            .map_err(|e| ConformanceError::Assertion(e.to_string()))?
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect()
    } else {
        HashSet::new()
    };
    let env_b = {
        let _guard = bind_scope(Some(b));
        driver.call("terminal", &json!({"command": "true"}), "t");
        driver.environment(&b.identity())
    };
    {
        let _guard = bind_scope(Some(a));
        ensure!(
            !persist_hosted_result(&content, "same-id", None).contains(PERSISTED_MARK),
            "a result without a sandbox was persisted"
        );
        if let Some(env_b) = &env_b {
            ensure!(
                !persist_hosted_result(&content, "same-id", Some(env_b)).contains(PERSISTED_MARK),
                "a result was written through another agent's sandbox"
            );
        }
        driver.call("terminal", &json!({"command": "true"}), "t");
        let env_a = driver
            .environment(&a.identity())
            .ok_or_else(|| ConformanceError::Assertion("no environment for A".into()))?;
        let seen = provider.borrow().calls.len();
        let stored = persist_hosted_result(&content, "same-id", Some(&env_a));
        ensure!(stored.contains(PERSISTED_MARK), "the result was not persisted: {stored}");
        let digest = &sha256_hex(&a.identity().key())[..16];
        ensure!(stored.contains(&format!("{digest}-same-id")), "no identity in the result name");
        let calls = provider.borrow();
        let writes: Vec<&Call> = calls
            .calls
            .iter()
            .skip(seen)
            .filter(|call| call.op == "execute" && call.stdin.contains(&secret))
            .collect();
        ensure!(!writes.is_empty(), "the result was not written to the sandbox");
        ensure!(
            writes.iter().all(|call| call.sandbox == a.identity()),
            "the result reached another sandbox"
        );
    }
    ensure!(
        provider
            .borrow()
            .calls
            .iter()
            .all(|call| call.sandbox != b.identity() || !call.stdin.contains(&secret)),
        "the result reached B's sandbox"
    );
    let after: HashSet<String> = if spillover_dir.is_dir() {
        std::fs::read_dir(spillover_dir)
            .map_err(|e| ConformanceError::Assertion(e.to_string()))?
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect()
    } else {
        HashSet::new()
    };
    ensure!(after == before, "a hosted result was written on this host");
    Ok(())
}

/// A sandbox with running background work is never reaped as idle, under any
/// task id that work was started with.
pub fn check_idle_sandbox_kept_while_working(
    provider: &Provider,
    driver: &dyn ToolDriver,
    a: &Scope,
) -> Result<()> {
    let mut cache = EnvironmentCache::default();
    let mut registry = ProcessRegistry::default();
    let key = a.identity().key();
    {
        let _guard = bind_scope(Some(a));
        driver.call("terminal", &json!({"command": "sleep 600"}), "t");
        let env = driver
            .environment(&a.identity())
            .ok_or_else(|| ConformanceError::Assertion("no environment for A".into()))?;
        cache.insert(a, env, 1000.0);
        registry.start(ProcessSession::new(
            "proc_idle0001",
            "sleep 600",
            key.clone(),
            "t",
        ))?;
    }
    ensure!(cache.age(&key, 0.0), "no cached sandbox to age");
    let seen = provider.borrow().calls.len();
    ensure!(
        cache.cleanup_inactive(300.0, 1000.0, &registry)?.is_empty(),
        "a sandbox with running work performed a lifecycle operation"
    );
    ensure!(cache.contains(&key), "a sandbox with running work was reaped");
    ensure!(
        provider
            .borrow()
            .calls
            .iter()
            .skip(seen)
            .all(|call| !["cleanup", "stop_idle"].contains(&call.op.as_str())),
        "a sandbox with running work was torn down"
    );
    {
        let _guard = bind_scope(Some(a));
        registry.kill("proc_idle0001");
    }
    Ok(())
}

/// An idle sandbox is suspended (`stop_idle`) under its owning agent's scope,
/// though the reaper runs with no scope bound.
pub fn check_idle_sandbox_suspended_not_destroyed(
    provider: &Provider,
    driver: &dyn ToolDriver,
    a: &Scope,
) -> Result<()> {
    let mut cache = EnvironmentCache::default();
    let key = a.identity().key();
    {
        let _guard = bind_scope(Some(a));
        driver.call("terminal", &json!({"command": "true"}), "t");
        let env = driver
            .environment(&a.identity())
            .ok_or_else(|| ConformanceError::Assertion("no environment for A".into()))?;
        cache.insert(a, env, 1000.0);
    }
    ensure!(cache.age(&key, 0.0), "no cached sandbox to age");
    let seen = provider.borrow().calls.len();
    let performed = cache.cleanup_inactive(300.0, 1000.0, &ProcessRegistry::default())?;
    ensure!(
        performed.len() == 1 && performed[0] == "stop_idle",
        "the idle sandbox was not suspended: {performed:?}"
    );
    let lifecycle: Vec<Call> = provider
        .borrow()
        .calls
        .iter()
        .skip(seen)
        .filter(|call| ["cleanup", "stop_idle"].contains(&call.op.as_str()))
        .cloned()
        .collect();
    ensure!(lifecycle.len() == 1, "more than one lifecycle call: {lifecycle:?}");
    ensure!(lifecycle[0].scope.as_ref() == Some(a), "suspension lost the owning scope");
    ensure!(lifecycle[0].sandbox == a.identity(), "suspension reached the wrong sandbox");
    Ok(())
}

/// Deny by default: any registered tool off the allowlist is refused under a
/// hosted scope before its handler runs, and still runs locally.
pub fn check_host_tools_refused(
    provider: &Provider,
    a: &Scope,
    registry: &mut ToolRegistry,
) -> Result<()> {
    let names: Vec<String> = registry
        .get_all_tool_names()
        .into_iter()
        .filter(|name| !HOSTED_TOOL_ALLOWLIST.contains(&name.as_str()))
        .collect();
    ensure!(!names.is_empty(), "no host tool is registered to check");
    {
        let _guard = bind_scope(Some(a));
        for name in &names {
            let result = registry.dispatch(name, &json!({}), "t");
            ensure!(
                read_json_text(&result).contains("not available to a hosted agent"),
                "{name} was not refused: {}",
                read_json_text(&result)
            );
        }
        ensure!(
            registry.reached.is_empty(),
            "a refused tool's handler ran: {:?}",
            registry.reached
        );
    }
    for name in &names {
        let args = registry.required_args(name);
        registry.dispatch(name, &args, "t");
    }
    let mut reached = registry.reached.clone();
    reached.sort_unstable();
    let mut expected = names.clone();
    expected.sort_unstable();
    ensure!(reached == expected, "a local call no longer reaches its handler");
    ensure!(
        provider.borrow().calls.iter().all(|call| call.sandbox != a.identity()),
        "a refused tool reached the sandbox"
    );
    Ok(())
}

/// Upstream's `checks()` names, in order. Rust's typed checks are called
/// directly; this list is the contract that every named check has a port.
pub const CHECK_NAMES: [&str; 10] = [
    "tools_address_own_sandbox",
    "foreign_handle_refused",
    "file_tools_never_touch_host",
    "media_never_read_on_host",
    "background_process_invisible",
    "process_notifications_private",
    "host_tools_refused",
    "oversized_results_stay_in_sandbox",
    "idle_sandbox_kept_while_working",
    "idle_sandbox_suspended_not_destroyed",
];

pub fn checks() -> [&'static str; 10] {
    CHECK_NAMES
}
