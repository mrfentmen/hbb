//! Parity oracles for `tools/connectors/gateway/files.py` @ a6d60ed.
//!
//! Mirrors `tests/tools/test_connector_files.py` (upstream file-input staging
//! and file-output saving) through the Rust seams: an in-memory
//! [`GatewayFilesClient`], temp files for local paths, and a temp downloads
//! folder. Checks deferred to CI — agent execution disabled (RULES §0.1).

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use hermes_tools::gateway_files::{
    GatewayFilesClient, PlannedCall, StagedFile, ToolGatewayError, clear_file_inputs_for_tests,
    connector_file_max_bytes, execute_error_family, file_input_paths, guess_mimetype,
    model_parameters, safe_name, save_outputs, set_backend_override_for_tests,
    set_connector_file_max_bytes_for_tests, set_downloads_dir_override_for_tests,
    set_media_validator_for_tests, set_path_resolver_for_tests, set_session_key_override_for_tests,
    stage_inputs, FileInputError, CONNECTOR_FILE_MAX_BYTES, DOWNLOAD_MAX_BYTES, FILE_INPUT_NOTE,
};
use serde_json::{Map, Value, json};

static SERIAL: Mutex<()> = Mutex::new(());

const UPLOAD_URL: &str = "https://storage.test/put?X-Amz-Signature=abc";
const DOWNLOAD_URL: &str = "https://storage.test/get?X-Amz-Signature=def";

fn gmail_send_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "recipient_email": {"type": "string"},
            "attachment": {"description": "File to attach.", "anyOf": [
                {"$ref": "#/$defs/File"},
                {"type": "array", "items": {"$ref": "#/$defs/File"}}
            ]}
        },
        "$defs": {"File": {"type": "object", "file_uploadable": true, "description": "A file.",
            "properties": {"name": {"type": "string"}, "mimetype": {"type": "string"},
                           "s3key": {"type": "string"}}}}
    })
}

fn allow_existing_files() -> Arc<hermes_tools::gateway_files::MediaValidator> {
    Arc::new(|candidate: &str, _key: &str| {
        let path = Path::new(candidate);
        if path.file_name().and_then(|n| n.to_str()) == Some(".env") {
            return None;
        }
        if path.is_file() {
            Some(candidate.to_string())
        } else {
            None
        }
    })
}

fn reset_seams() {
    clear_file_inputs_for_tests();
    set_backend_override_for_tests(None);
    set_path_resolver_for_tests(None);
    set_media_validator_for_tests(None);
    set_session_key_override_for_tests(None);
    set_downloads_dir_override_for_tests(None);
    set_connector_file_max_bytes_for_tests(None);
}

struct FakeClient {
    schema: Value,
    fail_schemas: bool,
    fail_stage_code: Option<String>,
    fail_put: bool,
    download_bytes: Vec<u8>,
    fail_get: bool,
    stage_calls: Mutex<Vec<StageCall>>,
    put_calls: Mutex<Vec<PutCall>>,
    get_calls: Mutex<Vec<String>>,
    schemas_calls: Mutex<usize>,
}

#[derive(Debug, Clone)]
struct StageCall {
    toolkit: String,
    tool: String,
    filename: String,
    mimetype: String,
    size: u64,
}

#[derive(Debug, Clone)]
struct PutCall {
    url: String,
    headers: Value,
    len: usize,
}

impl FakeClient {
    fn new(schema: Value) -> Self {
        Self {
            schema,
            fail_schemas: false,
            fail_stage_code: None,
            fail_put: false,
            download_bytes: b"%PDF received".to_vec(),
            fail_get: false,
            stage_calls: Mutex::new(Vec::new()),
            put_calls: Mutex::new(Vec::new()),
            get_calls: Mutex::new(Vec::new()),
            schemas_calls: Mutex::new(0),
        }
    }
}

impl GatewayFilesClient for FakeClient {
    fn schemas(&self, _slugs: &[String]) -> Result<Value, ToolGatewayError> {
        *self.schemas_calls.lock().unwrap() += 1;
        if self.fail_schemas {
            return Err(ToolGatewayError::with_code("schema fetch down", "GATEWAY_ERROR"));
        }
        Ok(json!({"schemas": {"GMAIL_SEND_EMAIL": self.schema.clone()}}))
    }

    fn stage_file(
        &self,
        toolkit: &str,
        tool: &str,
        filename: &str,
        mimetype: &str,
        size: u64,
    ) -> Result<StagedFile, ToolGatewayError> {
        self.stage_calls.lock().unwrap().push(StageCall {
            toolkit: toolkit.to_string(),
            tool: tool.to_string(),
            filename: filename.to_string(),
            mimetype: mimetype.to_string(),
            size,
        });
        if let Some(code) = &self.fail_stage_code {
            return Err(ToolGatewayError::with_code("stage refused", code.clone()));
        }
        Ok(StagedFile {
            upload_url: UPLOAD_URL.to_string(),
            headers: json!({"Content-Type": mimetype}),
            descriptor: json!({"name": filename, "mimetype": mimetype, "s3key": "key1"}),
        })
    }

    fn put_file(&self, url: &str, headers: &Value, data: &[u8]) -> Result<(), ToolGatewayError> {
        self.put_calls.lock().unwrap().push(PutCall {
            url: url.to_string(),
            headers: headers.clone(),
            len: data.len(),
        });
        if self.fail_put {
            return Err(ToolGatewayError::with_code("storage upload failed", "TRANSPORT_ERROR"));
        }
        Ok(())
    }

    fn get_file(
        &self,
        url: &str,
        max_bytes: usize,
        sink: &mut dyn FnMut(&[u8]),
    ) -> Result<(), ToolGatewayError> {
        self.get_calls.lock().unwrap().push(url.to_string());
        if self.fail_get {
            return Err(ToolGatewayError::with_code("download answered 404", "HTTP_404"));
        }
        if self.download_bytes.len() > max_bytes {
            return Err(ToolGatewayError::with_code(
                format!("file is larger than {} MiB", max_bytes / (1024 * 1024)),
                "TOO_LARGE",
            ));
        }
        sink(&self.download_bytes);
        Ok(())
    }
}

fn planned(name: &str, arguments: Value) -> PlannedCall {
    PlannedCall::new(0, name, "gmail", "SEND_EMAIL", arguments)
}

fn write_pdf(dir: &Path, name: &str, body: &[u8]) -> PathBuf {
    std::fs::create_dir_all(dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, body).unwrap();
    path
}

// ── model_parameters ────────────────────────────────────────────────────────

#[test]
fn describe_shows_paths_and_records_both_attachment_shapes() {
    let _serial = SERIAL.lock().unwrap();
    reset_seams();
    let schema = gmail_send_schema();
    let parameters = model_parameters("connectors__gmail__SEND_EMAIL", &schema);
    assert_eq!(
        parameters["$defs"]["File"],
        json!({"type": "string", "description": "A file. Pass a local file path."})
    );
    assert!(!json::to_string(&parameters).unwrap().contains("s3key"));
    assert_eq!(
        file_input_paths("connectors__gmail__SEND_EMAIL"),
        vec![vec!["attachment".to_string()], vec!["attachment".to_string(), "*".to_string()]]
    );
    reset_seams();
}

#[test]
fn model_parameters_non_dict_returns_empty_object() {
    let _serial = SERIAL.lock().unwrap();
    reset_seams();
    assert_eq!(model_parameters("n", &json!("string")), json!({}));
    assert!(file_input_paths("n").is_empty());
    reset_seams();
}

#[test]
fn file_uploadable_description_carries_the_path_note() {
    let _serial = SERIAL.lock().unwrap();
    reset_seams();
    let schema = json!({
        "type": "object",
        "properties": {
            "doc": {"type": "object", "file_uploadable": true, "description": "A file."},
            "bare": {"type": "object", "file_uploadable": true}
        }
    });
    let parameters = model_parameters("n", &schema);
    assert_eq!(parameters["properties"]["doc"]["description"], json!("A file. Pass a local file path."));
    assert_eq!(parameters["properties"]["bare"]["description"], json!(FILE_INPUT_NOTE));
    assert_eq!(parameters["properties"]["doc"]["type"], json!("string"));
    reset_seams();
}

// ── execute_error_family / FileInputError ───────────────────────────────────

#[test]
fn error_family_matches_the_wire_tables() {
    assert_eq!(execute_error_family("TOOL_NOT_ALLOWED", None).as_deref(), Some("product"));
    assert_eq!(execute_error_family("CONNECTION_REQUIRED", None).as_deref(), Some("product"));
    assert_eq!(execute_error_family("PROVIDER_ERROR", None).as_deref(), Some("backend"));
    assert_eq!(execute_error_family("FILE_NOT_FOUND", None).as_deref(), Some("product"));
    assert_eq!(execute_error_family("FILE_UPLOAD_FAILED", None).as_deref(), Some("backend"));
    assert_eq!(execute_error_family("NOPE", None), None);
    assert_eq!(execute_error_family("NOPE", Some("backend")).as_deref(), Some("backend"));
    assert_eq!(execute_error_family("TOOL_NOT_ALLOWED", Some("backend")).as_deref(), Some("backend"));
}

#[test]
fn file_input_error_result_has_execute_shape() {
    let err = FileInputError::with_hint("FILE_NOT_ALLOWED", "denied", "use local");
    let result = err.result();
    assert_eq!(result["data"], Value::Null);
    assert_eq!(result["error"]["code"], json!("FILE_NOT_ALLOWED"));
    assert_eq!(result["error"]["family"], json!("product"));
    assert_eq!(result["error"]["hint"], json!("use local"));
    let plain = FileInputError::new("FILE_UPLOAD_FAILED", "boom");
    assert_eq!(plain.result()["error"]["family"], json!("backend"));
    assert!(plain.result()["error"].get("hint").is_none());
}

// ── safe_name ─────────────────────────────────────────────────────────────

#[test]
fn safe_name_strips_dirs_controls_and_dots() {
    assert_eq!(safe_name("a/b\\c.pdf"), "c.pdf");
    assert_eq!(safe_name("..."), "file");
    assert_eq!(safe_name(""), "file");
    assert_eq!(safe_name("a:b?c"), "a_b_c");
    assert_eq!(safe_name("  padded  "), "padded");
    let long = "x".repeat(200);
    assert_eq!(safe_name(&long).len(), 150);
}

// ── stage_inputs ──────────────────────────────────────────────────────────

#[test]
fn a_local_path_is_staged_put_and_sent_as_the_descriptor() {
    let _serial = SERIAL.lock().unwrap();
    reset_seams();
    set_media_validator_for_tests(Some(allow_existing_files()));
    let dir = tempfile::TempDir::new().unwrap();
    let pdf = write_pdf(dir.path(), "q3.pdf", b"%PDF-1.4 local");
    let schema = gmail_send_schema();
    model_parameters("connectors__gmail__SEND_EMAIL", &schema);
    let client = FakeClient::new(schema);
    let plan = planned(
        "connectors__gmail__SEND_EMAIL",
        json!({"recipient_email": "me@example.com", "attachment": pdf.to_string_lossy()}),
    );
    let staged = stage_inputs(&client, &plan, None).expect("stage");
    assert_eq!(
        staged.arguments["attachment"],
        json!({"name": "q3.pdf", "mimetype": "application/pdf", "s3key": "key1"})
    );
    let calls = client.stage_calls.lock().unwrap();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].toolkit, "gmail");
    assert_eq!(calls[0].tool, "SEND_EMAIL");
    assert_eq!(calls[0].filename, "q3.pdf");
    assert_eq!(calls[0].mimetype, "application/pdf");
    assert_eq!(calls[0].size, pdf.metadata().unwrap().len());
    let puts = client.put_calls.lock().unwrap();
    assert_eq!(puts.len(), 1);
    assert_eq!(puts[0].url, UPLOAD_URL);
    assert_eq!(puts[0].headers, json!({"Content-Type": "application/pdf"}));
    assert_eq!(puts[0].len, b"%PDF-1.4 local".len());
    reset_seams();
}

#[test]
fn every_path_in_an_array_input_is_staged() {
    let _serial = SERIAL.lock().unwrap();
    reset_seams();
    set_media_validator_for_tests(Some(allow_existing_files()));
    let dir = tempfile::TempDir::new().unwrap();
    let a = write_pdf(dir.path(), "a.pdf", b"%PDF-1.4 local");
    let b = write_pdf(dir.path(), "b.pdf", b"%PDF-1.4 local");
    let schema = gmail_send_schema();
    let client = FakeClient::new(schema);
    let plan = planned(
        "connectors__gmail__SEND_EMAIL",
        json!({"attachment": [a.to_string_lossy(), b.to_string_lossy()]}),
    );
    let staged = stage_inputs(&client, &plan, None).expect("stage array");
    assert_eq!(staged.arguments["attachment"][0]["s3key"], json!("key1"));
    assert_eq!(staged.arguments["attachment"][1]["s3key"], json!("key1"));
    assert_eq!(client.stage_calls.lock().unwrap().len(), 2);
    // Cache spares a second schema lookup for a known tool.
    assert_eq!(*client.schemas_calls.lock().unwrap(), 1);
    let second = planned(
        "connectors__gmail__SEND_EMAIL",
        json!({"attachment": a.to_string_lossy()}),
    );
    stage_inputs(&client, &second, None).expect("second stage");
    assert_eq!(*client.schemas_calls.lock().unwrap(), 1);
    reset_seams();
}

#[test]
fn a_storage_descriptor_from_the_model_is_refused_with_a_hint() {
    let _serial = SERIAL.lock().unwrap();
    reset_seams();
    set_media_validator_for_tests(Some(allow_existing_files()));
    let schema = gmail_send_schema();
    model_parameters("connectors__gmail__SEND_EMAIL", &schema);
    let client = FakeClient::new(schema);
    let plan = planned(
        "connectors__gmail__SEND_EMAIL",
        json!({"attachment": {"name": "a", "mimetype": "b", "s3key": "x"}}),
    );
    let err = stage_inputs(&client, &plan, None).expect_err("descriptor refused");
    assert_eq!(err.code, "FILE_NOT_ALLOWED");
    assert!(err.hint.as_deref().unwrap_or_default().contains("path"));
    assert_eq!(err.result()["error"]["family"], json!("product"));
    reset_seams();
}

#[test]
fn refused_paths_fail_before_any_upload() {
    let _serial = SERIAL.lock().unwrap();
    reset_seams();
    set_media_validator_for_tests(Some(allow_existing_files()));
    let dir = tempfile::TempDir::new().unwrap();
    let schema = gmail_send_schema();
    model_parameters("connectors__gmail__SEND_EMAIL", &schema);
    // Missing file.
    let client = FakeClient::new(schema.clone());
    let plan = planned(
        "connectors__gmail__SEND_EMAIL",
        json!({"attachment": dir.path().join("missing.pdf").to_string_lossy()}),
    );
    let err = stage_inputs(&client, &plan, None).expect_err("missing");
    assert_eq!(err.code, "FILE_NOT_FOUND");
    assert_eq!(client.stage_calls.lock().unwrap().len(), 0);
    // A directory is not a regular file.
    let client = FakeClient::new(schema.clone());
    let plan = planned(
        "connectors__gmail__SEND_EMAIL",
        json!({"attachment": dir.path().to_string_lossy()}),
    );
    let err = stage_inputs(&client, &plan, None).expect_err("directory");
    assert_eq!(err.code, "FILE_NOT_FOUND");
    // Credential store: the media seam denies `.env`.
    let dot_env = write_pdf(dir.path(), ".env", b"SECRET=1");
    let client = FakeClient::new(schema);
    let plan = planned(
        "connectors__gmail__SEND_EMAIL",
        json!({"attachment": dot_env.to_string_lossy()}),
    );
    let err = stage_inputs(&client, &plan, None).expect_err("denied");
    assert_eq!(err.code, "FILE_NOT_ALLOWED");
    reset_seams();
}

#[test]
fn a_file_over_the_gateway_cap_is_refused_before_staging() {
    let _serial = SERIAL.lock().unwrap();
    reset_seams();
    set_media_validator_for_tests(Some(allow_existing_files()));
    set_connector_file_max_bytes_for_tests(Some(4));
    assert_eq!(connector_file_max_bytes(), 4);
    let dir = tempfile::TempDir::new().unwrap();
    let big = write_pdf(dir.path(), "big.pdf", b"12345");
    let schema = gmail_send_schema();
    model_parameters("connectors__gmail__SEND_EMAIL", &schema);
    let client = FakeClient::new(schema);
    let plan = planned(
        "connectors__gmail__SEND_EMAIL",
        json!({"attachment": big.to_string_lossy()}),
    );
    let err = stage_inputs(&client, &plan, None).expect_err("too large");
    assert_eq!(err.code, "FILE_TOO_LARGE");
    assert_eq!(client.stage_calls.lock().unwrap().len(), 0);
    assert_eq!(CONNECTOR_FILE_MAX_BYTES, 20 * 1024 * 1024);
    reset_seams();
}

#[test]
fn a_failed_storage_put_reports_upload_failed() {
    let _serial = SERIAL.lock().unwrap();
    reset_seams();
    set_media_validator_for_tests(Some(allow_existing_files()));
    let dir = tempfile::TempDir::new().unwrap();
    let pdf = write_pdf(dir.path(), "q3.pdf", b"%PDF-1.4 local");
    let schema = gmail_send_schema();
    model_parameters("connectors__gmail__SEND_EMAIL", &schema);
    let mut client = FakeClient::new(schema);
    client.fail_put = true;
    let plan = planned(
        "connectors__gmail__SEND_EMAIL",
        json!({"attachment": pdf.to_string_lossy()}),
    );
    let err = stage_inputs(&client, &plan, None).expect_err("put fails");
    assert_eq!(err.code, "FILE_UPLOAD_FAILED");
    assert_eq!(err.result()["error"]["family"], json!("backend"));
    assert!(!json::to_string(&err.result()).unwrap().contains("storage.test"));
    reset_seams();
}

#[test]
fn a_remote_terminal_backend_is_refused() {
    let _serial = SERIAL.lock().unwrap();
    reset_seams();
    set_media_validator_for_tests(Some(allow_existing_files()));
    set_backend_override_for_tests(Some("ssh".to_string()));
    let schema = gmail_send_schema();
    model_parameters("connectors__gmail__SEND_EMAIL", &schema);
    let client = FakeClient::new(schema);
    let plan = planned("connectors__gmail__SEND_EMAIL", json!({"attachment": "/home/me/q3.pdf"}));
    let err = stage_inputs(&client, &plan, None).expect_err("remote refused");
    assert_eq!(err.code, "FILE_NOT_ALLOWED");
    assert!(err.message.contains("ssh"));
    reset_seams();
}

#[test]
fn a_relative_path_resolves_in_the_calling_task_directory() {
    let _serial = SERIAL.lock().unwrap();
    reset_seams();
    let workspace = tempfile::TempDir::new().unwrap();
    write_pdf(workspace.path(), "q3.pdf", b"from the workspace");
    let base = workspace.path().to_path_buf();
    set_path_resolver_for_tests(Some(Arc::new(move |raw: &str, _task: &str| {
        if Path::new(raw).is_absolute() {
            raw.to_string()
        } else {
            base.join(raw).to_string_lossy().into_owned()
        }
    })));
    set_media_validator_for_tests(Some(allow_existing_files()));
    let schema = gmail_send_schema();
    model_parameters("connectors__gmail__SEND_EMAIL", &schema);
    let client = FakeClient::new(schema);
    let plan = planned("connectors__gmail__SEND_EMAIL", json!({"attachment": "q3.pdf"}));
    let staged = stage_inputs(&client, &plan, Some("task-files")).expect("relative stages");
    assert_eq!(staged.arguments["attachment"]["name"], json!("q3.pdf"));
    assert_eq!(client.put_calls.lock().unwrap().len(), 1);
    reset_seams();
}

// ── save_outputs ──────────────────────────────────────────────────────────

#[test]
fn a_returned_file_is_saved_and_the_model_sees_only_its_path() {
    let _serial = SERIAL.lock().unwrap();
    reset_seams();
    let downloads = tempfile::TempDir::new().unwrap();
    set_downloads_dir_override_for_tests(Some(downloads.path().to_path_buf()));
    let mut client = FakeClient::new(json!({}));
    client.download_bytes = b"%PDF received".to_vec();
    let result = json!({"data": {"attachments": [
        {"name": "invoice.pdf", "mimetype": "application/pdf", "url": DOWNLOAD_URL,
         "expiresAt": "2026-10-14T01:00:00Z"}]}, "error": null});
    let saved = save_outputs(&client, &result);
    let file = &saved["data"]["attachments"][0];
    assert_eq!(file.get("url"), None);
    assert_eq!(file.get("expiresAt"), None);
    assert_eq!(file["name"], json!("invoice.pdf"));
    assert_eq!(file["mimetype"], json!("application/pdf"));
    let path = Path::new(file["path"].as_str().expect("path"));
    assert_eq!(path.parent().unwrap(), downloads.path());
    assert!(path.file_name().unwrap().to_string_lossy().ends_with("-invoice.pdf"));
    assert_eq!(std::fs::read(path).unwrap(), b"%PDF received");
    assert!(!json::to_string(&saved).unwrap().contains("X-Amz"));
    assert_eq!(DOWNLOAD_MAX_BYTES, 50 * 1024 * 1024);
    reset_seams();
}

#[test]
fn a_second_download_of_the_same_name_never_overwrites_the_first() {
    let _serial = SERIAL.lock().unwrap();
    reset_seams();
    let downloads = tempfile::TempDir::new().unwrap();
    set_downloads_dir_override_for_tests(Some(downloads.path().to_path_buf()));
    let mut first_client = FakeClient::new(json!({}));
    first_client.download_bytes = b"one".to_vec();
    let output = json!({"name": "a.pdf", "mimetype": "application/pdf", "url": DOWNLOAD_URL});
    let first = save_outputs(&first_client, &json!({"data": output.clone(), "error": null}));
    let mut second_client = FakeClient::new(json!({}));
    second_client.download_bytes = b"two".to_vec();
    let second = save_outputs(&second_client, &json!({"data": output, "error": null}));
    assert_ne!(first["data"]["path"], second["data"]["path"]);
    let first_bytes =
        std::fs::read(first["data"]["path"].as_str().unwrap()).unwrap();
    let second_bytes =
        std::fs::read(second["data"]["path"].as_str().unwrap()).unwrap();
    assert_eq!((first_bytes, second_bytes), (b"one".to_vec(), b"two".to_vec()));
    reset_seams();
}

#[test]
fn a_failed_download_keeps_the_result_and_names_the_file_error() {
    let _serial = SERIAL.lock().unwrap();
    reset_seams();
    let downloads = tempfile::TempDir::new().unwrap();
    set_downloads_dir_override_for_tests(Some(downloads.path().to_path_buf()));
    let mut client = FakeClient::new(json!({}));
    client.fail_get = true;
    let result = json!({"data": {"file": {"name": "a.pdf", "mimetype": "application/pdf",
        "url": DOWNLOAD_URL}, "subject": "hi"}, "error": null});
    let saved = save_outputs(&client, &result);
    assert_eq!(saved["data"]["subject"], json!("hi"));
    assert!(saved["data"]["file"]["error"].as_str().unwrap().starts_with("download failed"));
    assert_eq!(saved["data"]["file"].get("url"), None);
    assert_eq!(std::fs::read_dir(downloads.path()).unwrap().count(), 0);
    reset_seams();
}

#[test]
fn a_replayed_file_without_a_link_passes_through() {
    let _serial = SERIAL.lock().unwrap();
    reset_seams();
    let client = FakeClient::new(json!({}));
    let replay = json!({"data": {"name": "a.pdf", "mimetype": "application/pdf"}, "error": null});
    assert_eq!(save_outputs(&client, &replay), replay);
    assert_eq!(client.get_calls.lock().unwrap().len(), 0);
    reset_seams();
}

#[test]
fn errors_and_empty_data_pass_through_untouched() {
    let _serial = SERIAL.lock().unwrap();
    reset_seams();
    let client = FakeClient::new(json!({}));
    let failed = json!({"data": null, "error": {"code": "PROVIDER_ERROR"}});
    assert_eq!(save_outputs(&client, &failed), failed);
    let empty: Value = json!(null);
    assert_eq!(save_outputs(&client, &empty), empty);
    let mut map = Map::new();
    map.insert("other".to_string(), json!(1));
    let other = Value::Object(map);
    assert_eq!(save_outputs(&client, &other), other);
    reset_seams();
}

#[test]
fn mime_guess_covers_the_staged_shapes() {
    assert_eq!(guess_mimetype("q3.pdf"), "application/pdf");
    assert_eq!(guess_mimetype("notes.txt"), "text/plain");
    assert_eq!(guess_mimetype("unknown.xyz"), "application/octet-stream");
}
