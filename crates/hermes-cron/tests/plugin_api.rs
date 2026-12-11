//! Parity tests for `cron.plugin_api` @ a6d60ed.
//!
//! Upstream: `tests/cron/test_cron_plugin_api.py`. The job store, scheduler
//! provider, delivery resolver and profile scope below are recording test
//! doubles; every validation, lookup, registration decision, platform filter
//! and home expansion comes from the ported module. Executable check deferred
//! to CI (RULES §0.1).

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use hermes_cron::plugin_api::{
    delivery_platforms, ensure_named_job, CreateJobRequest, DeliveryTarget, Job, PluginApiError,
    PluginApiServices, RegistrationFailure, ScopeError,
};

#[derive(Default)]
struct HomeData {
    jobs: Vec<Job>,
    next_id: u64,
}

#[derive(Default)]
struct TestServices {
    homes: RefCell<HashMap<PathBuf, HomeData>>,
    active_home: RefCell<Option<PathBuf>>,
    registrations: RefCell<Vec<(PathBuf, String)>>,
    register_failures_left: Cell<usize>,
    hosted: Cell<bool>,
    firing: RefCell<Option<Job>>,
    delegated: Cell<bool>,
    channels: RefCell<HashMap<PathBuf, String>>,
}

fn key(home: Option<&Path>) -> PathBuf {
    home.map(Path::to_path_buf).unwrap_or_default()
}

impl TestServices {
    fn storage_key(&self, home: Option<&Path>) -> PathBuf {
        if home.is_some() {
            key(home)
        } else {
            self.active_home.borrow().clone().unwrap_or_default()
        }
    }

    fn put(&self, home: Option<&Path>, job: Job) {
        self.homes
            .borrow_mut()
            .entry(self.storage_key(home))
            .or_default()
            .jobs
            .push(job);
    }

    fn all_jobs(&self, home: Option<&Path>) -> Vec<Job> {
        self.homes
            .borrow()
            .get(&self.storage_key(home))
            .map(|data| data.jobs.clone())
            .unwrap_or_default()
    }
}

impl PluginApiServices for TestServices {
    fn with_home_scope<T>(
        &self,
        home: Option<&Path>,
        f: impl FnOnce() -> Result<T, PluginApiError>,
    ) -> Result<T, PluginApiError> {
        if self.hosted.get() && home.is_some() {
            return Err(PluginApiError::Scope(ScopeError::ProfileSwitchRefused));
        }
        let previous = self.active_home.borrow().clone();
        *self.active_home.borrow_mut() = home.map(Path::to_path_buf);
        let result = f();
        *self.active_home.borrow_mut() = previous;
        result
    }

    fn list_jobs(
        &self,
        home: Option<&Path>,
        _include_disabled: bool,
    ) -> Result<Vec<Job>, PluginApiError> {
        Ok(self.all_jobs(home))
    }

    fn get_job(&self, home: Option<&Path>, id: &str) -> Result<Option<Job>, PluginApiError> {
        Ok(self.all_jobs(home).into_iter().find(|job| job.id == id))
    }

    fn create_job(
        &self,
        home: Option<&Path>,
        request: &CreateJobRequest,
    ) -> Result<Job, PluginApiError> {
        let storage = self.storage_key(home);
        let mut homes = self.homes.borrow_mut();
        let data = homes.entry(storage).or_default();
        data.next_id += 1;
        let job = Job {
            id: format!("job-{}", data.next_id),
            name: request.name.clone(),
            prompt: request.prompt.clone(),
            schedule: request.schedule.clone(),
            schedule_display: request.schedule.clone(),
            enabled: true,
            repeat: request.repeat,
            deliver: request.deliver.clone(),
            enabled_toolsets: request.enabled_toolsets.clone().unwrap_or_default(),
        };
        data.jobs.push(job.clone());
        Ok(job)
    }

    fn register_job(&self, home: Option<&Path>, job: &Job) -> Result<(), RegistrationFailure> {
        let storage = self.storage_key(home);
        self.registrations
            .borrow_mut()
            .push((storage, job.id.clone()));
        if self.register_failures_left.get() > 0 {
            self.register_failures_left
                .set(self.register_failures_left.get() - 1);
            return Err(RegistrationFailure {
                type_name: "OSError".to_owned(),
                message: "provider unreachable".to_owned(),
            });
        }
        Ok(())
    }

    fn resolve_delivery_targets(
        &self,
        home: Option<&Path>,
        job: &Job,
    ) -> Result<Vec<DeliveryTarget>, PluginApiError> {
        let storage = self.storage_key(home);
        let channels = self.channels.borrow();
        let deliver = job.deliver.as_deref().unwrap_or("");
        let all = deliver
            .split(',')
            .any(|part| part.trim().eq_ignore_ascii_case("all"));
        let mut targets = Vec::new();
        for part in deliver.split(',') {
            let platform = part.split(':').next().unwrap_or("").trim();
            let channel = channels.get(&storage).cloned().unwrap_or_default();
            if all || platform.eq_ignore_ascii_case("telegram") {
                targets.push(DeliveryTarget {
                    platform: "Telegram".to_owned(),
                    chat_id: if all {
                        channel.clone()
                    } else {
                        part.to_owned()
                    },
                });
            }
            if all || platform.eq_ignore_ascii_case("discord") {
                targets.push(DeliveryTarget {
                    platform: "Discord".to_owned(),
                    chat_id: channel.clone(),
                });
            }
        }
        Ok(targets)
    }

    fn current_cron_execution_job(&self) -> Option<Job> {
        if self.delegated.get() {
            None
        } else {
            self.firing.borrow().clone()
        }
    }
}

fn job(id: &str, name: &str, prompt: &str, deliver: Option<&str>, enabled: bool) -> Job {
    Job {
        id: id.to_owned(),
        name: name.to_owned(),
        prompt: prompt.to_owned(),
        schedule: "every 1h".to_owned(),
        schedule_display: "every 60m".to_owned(),
        enabled,
        repeat: None,
        deliver: deliver.map(str::to_owned),
        enabled_toolsets: Vec::new(),
    }
}

fn request(prompt: &str, schedule: &str) -> CreateJobRequest {
    CreateJobRequest {
        name: "follow-up".to_owned(),
        prompt: prompt.to_owned(),
        schedule: schedule.to_owned(),
        repeat: None,
        deliver: None,
        enabled_toolsets: None,
    }
}

fn home(tmp: &Path, name: &str) -> PathBuf {
    let path = tmp.join(name);
    std::fs::create_dir_all(&path).unwrap();
    path
}

fn error_text(error: &PluginApiError) -> String {
    error.to_string()
}

#[test]
fn missing_job_is_created_once_with_the_given_fields() {
    let services = TestServices::default();
    services.put(None, job("j-0", "Follow-Up", "other", None, false));

    let mut wanted = request("check in", "every 2h");
    wanted.repeat = Some(3);
    wanted.deliver = Some("telegram".to_owned());
    wanted.enabled_toolsets = Some(vec!["web".to_owned()]);
    let created = ensure_named_job("follow-up", &wanted, None, &services).unwrap();

    let stored = services.all_jobs(None);
    assert_eq!(stored.len(), 2);
    let saved = stored.iter().find(|j| j.id == created.id).unwrap();
    assert_eq!(saved.name, "follow-up");
    assert_eq!(saved.prompt, "check in");
    assert_eq!(saved.schedule, "every 2h");
    assert_eq!(saved.repeat, Some(3));
    assert_eq!(saved.deliver.as_deref(), Some("telegram"));
    assert_eq!(saved.enabled_toolsets, vec!["web"]);
    assert_eq!(
        *services.registrations.borrow(),
        vec![(PathBuf::new(), created.id.clone())]
    );

    let again =
        ensure_named_job("follow-up", &request("other", "every 5h"), None, &services).unwrap();
    assert_eq!(again.id, created.id);
    assert_eq!(services.all_jobs(None).len(), 2);
}

#[test]
fn existing_enabled_job_is_registered_again_and_left_unchanged() {
    let services = TestServices::default();
    let existing = job("j-1", "follow-up", "original", None, true);
    services.put(None, existing.clone());

    let found = ensure_named_job(
        "follow-up",
        &request("new prompt", "every 9h"),
        None,
        &services,
    )
    .unwrap();

    assert_eq!(found.id, existing.id);
    assert_eq!(found.prompt, "original");
    assert_eq!(found.schedule, existing.schedule);
    assert_eq!(
        *services.registrations.borrow(),
        vec![(PathBuf::new(), "j-1".to_owned())]
    );
}

#[test]
fn existing_disabled_job_is_returned_without_registering() {
    let services = TestServices::default();
    services.put(None, job("j-1", "follow-up", "original", None, false));

    let found = ensure_named_job(
        "follow-up",
        &request("new prompt", "every 9h"),
        None,
        &services,
    )
    .unwrap();

    assert_eq!(found.id, "j-1");
    assert!(!found.enabled);
    assert!(services.registrations.borrow().is_empty());
}

#[test]
fn two_jobs_with_the_name_raise_and_create_nothing() {
    let services = TestServices::default();
    services.put(None, job("j-1", "follow-up", "a", None, true));
    services.put(None, job("j-2", "follow-up", "b", None, false));

    let error =
        ensure_named_job("follow-up", &request("c", "every 1h"), None, &services).unwrap_err();
    let message = error_text(&error);

    match error {
        PluginApiError::Ambiguous(ambiguous) => {
            assert_eq!(ambiguous.reference, "follow-up");
            assert_eq!(ambiguous.matches, vec!["j-1", "j-2"]);
            assert_eq!(
                message,
                "Job name 'follow-up' is ambiguous — matches 2 jobs: j-1, j-2. Use the job ID instead."
            );
        }
        other => panic!("expected ambiguous, got {other:?}"),
    }
    assert_eq!(services.all_jobs(None).len(), 2);
    assert!(services.registrations.borrow().is_empty());
}

#[test]
fn failed_registration_keeps_the_job_and_next_call_registers_it() {
    let services = TestServices::default();
    services.register_failures_left.set(2);

    for _ in 0..2 {
        let error = ensure_named_job(
            "follow-up",
            &request("check in", "every 1h"),
            None,
            &services,
        )
        .unwrap_err();
        match error {
            PluginApiError::Registration(registration) => {
                assert_eq!(registration.job.id, "job-1");
                assert_eq!(registration.cause_type, "OSError");
                assert_eq!(
                    registration.to_dict()["error"],
                    serde_json::json!(registration.to_string())
                );
                assert_eq!(registration.to_dict()["job_id"], serde_json::json!("job-1"));
                assert_eq!(registration.to_dict()["job_saved"], serde_json::json!(true));
                assert_eq!(
                    registration.to_dict()["scheduler_registered"],
                    serde_json::json!(false)
                );
                assert_eq!(
                    registration.to_dict()["retry_create"],
                    serde_json::json!(false)
                );
                assert!(registration.user_message().contains("The job is kept"));
            }
            other => panic!("expected registration error, got {other:?}"),
        }
        assert_eq!(services.all_jobs(None).len(), 1);
    }

    let saved = ensure_named_job(
        "follow-up",
        &request("check in", "every 1h"),
        None,
        &services,
    )
    .unwrap();
    assert_eq!(saved.id, "job-1");
    let registrations = services.registrations.borrow();
    assert_eq!(registrations.len(), 3);
    assert!(registrations.iter().all(|(_, id)| id.as_str() == "job-1"));
}

#[test]
fn names_cron_cannot_store_verbatim_are_refused_before_anything_is_written() {
    let services = TestServices::default();
    for name in ["", "  ", " follow-up "] {
        let error =
            ensure_named_job(name, &request("check in", "every 1h"), None, &services).unwrap_err();
        assert!(error_text(&error).contains("non-empty with no leading or trailing whitespace"));
    }
    assert!(services.all_jobs(None).is_empty());
    assert!(services.registrations.borrow().is_empty());
}

#[test]
fn home_targets_that_store_and_restore_the_active_one() {
    let tmp = tempfile::tempdir().unwrap();
    let other = home(tmp.path(), "other-profile");
    let services = TestServices::default();

    let created = ensure_named_job(
        "follow-up",
        &request("check in", "every 1h"),
        Some(&other),
        &services,
    )
    .unwrap();

    assert!(services.active_home.borrow().is_none());
    assert!(services.all_jobs(None).is_empty());
    assert_eq!(services.all_jobs(Some(&other))[0].id, created.id);

    services.put(Some(&other), job("j-2", "follow-up", "dup", None, true));
    let error = ensure_named_job(
        "follow-up",
        &request("check in", "every 1h"),
        Some(&other),
        &services,
    )
    .unwrap_err();
    assert!(matches!(error, PluginApiError::Ambiguous(_)));
    assert!(services.active_home.borrow().is_none());
}

#[test]
fn missing_home_is_refused_and_not_created() {
    let tmp = tempfile::tempdir().unwrap();
    let missing = tmp.path().join("never-existed");
    let services = TestServices::default();

    let error = ensure_named_job(
        "follow-up",
        &request("check in", "every 1h"),
        Some(&missing),
        &services,
    )
    .unwrap_err();

    assert!(matches!(&error, PluginApiError::HomeNotFound(path) if path == &missing));
    assert!(error_text(&error).contains(missing.display().to_string().as_str()));
    assert!(!missing.exists());
    assert!(services.registrations.borrow().is_empty());
}

#[test]
fn home_wins_over_a_cron_store_the_caller_is_already_inside() {
    let tmp = tempfile::tempdir().unwrap();
    let mine = home(tmp.path(), "mine");
    let other = home(tmp.path(), "other-profile");
    let services = TestServices::default();
    *services.active_home.borrow_mut() = Some(mine.clone());

    ensure_named_job(
        "follow-up",
        &request("check in", "every 1h"),
        Some(&other),
        &services,
    )
    .unwrap();

    assert!(services.all_jobs(Some(&mine)).is_empty());
    assert_eq!(services.all_jobs(Some(&other)).len(), 1);
    assert_eq!(
        services.active_home.borrow().as_deref(),
        Some(mine.as_path())
    );
}

#[test]
fn a_hosted_activity_cannot_target_another_profile() {
    let tmp = tempfile::tempdir().unwrap();
    let other = home(tmp.path(), "other-profile");
    let services = TestServices::default();
    services.hosted.set(true);

    let error = ensure_named_job(
        "follow-up",
        &request("check in", "every 1h"),
        Some(&other),
        &services,
    )
    .unwrap_err();
    assert!(matches!(
        error,
        PluginApiError::Scope(ScopeError::ProfileSwitchRefused)
    ));

    assert!(services.all_jobs(Some(&other)).is_empty());
    assert!(services.registrations.borrow().is_empty());
}

#[test]
fn unique_unknown_job_and_no_cron_run_answer_none() {
    let services = TestServices::default();
    assert_eq!(
        delivery_platforms(Some("no-such-job"), None, &services).unwrap(),
        None
    );
    assert_eq!(delivery_platforms(None, None, &services).unwrap(), None);
}

#[test]
fn explicit_home_requires_a_job_id_and_a_missing_home_answers_none() {
    let tmp = tempfile::tempdir().unwrap();
    let missing = tmp.path().join("never-existed");
    let services = TestServices::default();

    let error = delivery_platforms(None, Some(tmp.path()), &services).unwrap_err();
    assert_eq!(
        error_text(&error),
        "job_id is required when home is specified"
    );
    assert_eq!(
        delivery_platforms(Some("j-1"), Some(&missing), &services).unwrap(),
        None
    );
    assert!(!missing.exists());
}

#[test]
fn no_job_id_uses_the_firing_run_even_after_a_disk_edit_or_delete() {
    let services = TestServices::default();
    let run = job("j-1", "run", "p", Some("telegram"), true);
    *services.firing.borrow_mut() = Some(run.clone());
    services.put(None, run);

    let mut saved = services.all_jobs(None).remove(0);
    saved.deliver = Some("local".to_owned());
    services
        .homes
        .borrow_mut()
        .get_mut(&PathBuf::new())
        .unwrap()
        .jobs[0] = saved;

    assert_eq!(
        delivery_platforms(None, None, &services).unwrap(),
        Some(vec!["telegram".to_owned()])
    );
    assert_eq!(
        delivery_platforms(Some("j-1"), None, &services).unwrap(),
        Some(vec![])
    );
    services
        .homes
        .borrow_mut()
        .get_mut(&PathBuf::new())
        .unwrap()
        .jobs
        .clear();
    assert_eq!(
        delivery_platforms(None, None, &services).unwrap(),
        Some(vec!["telegram".to_owned()])
    );

    services.delegated.set(true);
    assert_eq!(delivery_platforms(None, None, &services).unwrap(), None);
}

#[test]
fn platforms_are_lowercased_deduped_and_never_carry_chat_ids() {
    let services = TestServices::default();
    services
        .channels
        .borrow_mut()
        .insert(PathBuf::new(), "-100111222".to_owned());
    services.put(
        None,
        job("j-1", "run", "p", Some("all,telegram:-100999"), true),
    );

    let result = delivery_platforms(Some("j-1"), None, &services).unwrap();

    assert_eq!(
        result,
        Some(vec!["telegram".to_owned(), "discord".to_owned()])
    );
    assert!(!format!("{result:?}").contains("-100111222"));
    assert!(!format!("{result:?}").contains("-100999"));
}

#[test]
fn a_target_home_uses_that_profiles_channels() {
    let tmp = tempfile::tempdir().unwrap();
    let other = home(tmp.path(), "other-profile");
    let services = TestServices::default();
    services
        .channels
        .borrow_mut()
        .insert(key(Some(&other)), "987654321".to_owned());
    let created = ensure_named_job(
        "follow-up",
        &request("check in", "every 1h"),
        Some(&other),
        &services,
    )
    .unwrap();
    services.homes.borrow_mut().get_mut(&other).unwrap().jobs[0].deliver = Some("all".to_owned());

    let platforms = delivery_platforms(Some(&created.id), Some(&other), &services).unwrap();

    assert_eq!(
        platforms,
        Some(vec!["telegram".to_owned(), "discord".to_owned()])
    );
    assert!(services.active_home.borrow().is_none());
}

#[test]
fn home_expansion_happens_once_for_store_and_checks() {
    let tmp = tempfile::tempdir().unwrap();
    let named = home(tmp.path(), "other-profile");
    let literal = home(tmp.path(), "$SEAM_PROFILE_DIR");
    std::env::set_var("HOME", tmp.path());
    std::env::set_var("SEAM_PROFILE_DIR", "other-profile");

    let services = TestServices::default();
    let created = ensure_named_job(
        "follow-up",
        &request("check in", "every 1h"),
        Some(Path::new("~/$SEAM_PROFILE_DIR")),
        &services,
    )
    .unwrap();

    assert_eq!(services.all_jobs(Some(&named))[0].id, created.id);
    assert!(services.all_jobs(Some(&literal)).is_empty());
    assert!(!named.join("cron").exists());
}

#[test]
fn env_variables_are_expanded_once_not_recursively() {
    let tmp = tempfile::tempdir().unwrap();
    let literal = home(tmp.path(), "$CRON_PROFILE_INNER");
    let named = tmp.path().join("other-profile");
    std::env::set_var("CRON_PROFILE_OUTER", "$CRON_PROFILE_INNER");
    std::env::set_var("CRON_PROFILE_INNER", "other-profile");

    let services = TestServices::default();
    let created = ensure_named_job(
        "follow-up",
        &request("check in", "every 1h"),
        Some(&tmp.path().join("$CRON_PROFILE_OUTER")),
        &services,
    )
    .unwrap();

    assert_eq!(services.all_jobs(Some(&literal))[0].id, created.id);
    assert!(!named.exists());
}
