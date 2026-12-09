//! Parity tests for `gateway/run_profile_reconcile.py` @ a6d60ed, derived from
//! `tests/gateway/test_multiplex_hot_serve.py`, `test_profile_serve_signature.py`,
//! `test_reconcile_probe_skip_keeps_parked.py`, `test_reconcile_drops_stale_platform_verdicts.py`,
//! `test_hook_consent_resync.py`, `test_loop_offloads_profile_reads.py`, and
//! `tests/hermes_cli/test_file_cache_same_tick_rewrite.py`.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use hermes_gateway::run_profile_reconcile::{
    collect_live_signatures, filter_probe_candidates, for_each_served_profile, identity_verb_error,
    live_resource_claims, mcp_reconcile_due, plan_activation, plan_follow, plan_profile_changes,
    plan_serve, plan_unserve, prepare_served_signatures, profile_serve_signature,
    reconcile_served_profiles, resync_changed_hook_consent, retained_platform_notes,
    served_profile_names, stale_platform_keeps, validate_identity_change, validate_purge_name,
    watcher_plan, ActivationContext, ActivationPlan, AdapterClaims, AdapterStartError, ClaimMap,
    ConfigSignatureSource, FollowPlan, HookSync, IdentityError, OwnGatewayProbe, PlatformVerdicts,
    ProfileHomes, ProfileOps, ProfileSelect, ProfileSignature, ReconcileResult, ReconcileState,
    SignaturePart, AUTO_MIGRATION_OPTED_OUT_REASON, SINGLE_PROFILE_REASON,
};

#[derive(Default)]
struct Source {
    file_tooling: bool,
    version: RefCell<Option<Vec<String>>>,
    version_calls: Cell<usize>,
}

impl ConfigSignatureSource for Source {
    fn supports_file_tooling(&self) -> bool {
        self.file_tooling
    }

    fn config_version(&self, _config_path: &Path) -> Option<Vec<String>> {
        self.version_calls.set(self.version_calls.get() + 1);
        self.version.borrow().clone()
    }
}

fn file_source() -> Source {
    Source {
        file_tooling: true,
        ..Source::default()
    }
}

#[derive(Default)]
struct Ops {
    multiplex: bool,
    running: bool,
    draining: bool,
    primary: String,
    profiles: RefCell<ProfileHomes>,
    probes: RefCell<BTreeMap<String, OwnGatewayProbe>>,
    parked: RefCell<BTreeMap<String, String>>,
    starts: RefCell<Vec<String>>,
    start_errors: RefCell<BTreeMap<String, AdapterStartError>>,
    claims_seen: RefCell<Vec<ClaimMap>>,
    records: RefCell<Vec<ProfileHomes>>,
    unserved: RefCell<Vec<String>>,
    unreadable: RefCell<BTreeMap<String, ProfileSignature>>,
    verdicts: RefCell<BTreeMap<String, PlatformVerdicts>>,
    notes: RefCell<BTreeSet<(String, String)>>,
    dropped: RefCell<Vec<(String, BTreeSet<String>)>>,
    activation: ActivationContext,
    activations: Cell<usize>,
    blockers: RefCell<Vec<String>>,
    added_effects: Cell<usize>,
}

impl Ops {
    fn new(home: &Path) -> Self {
        let mut profiles = ProfileHomes::new();
        profiles.insert("default".to_owned(), home.to_path_buf());
        Self {
            multiplex: true,
            running: true,
            primary: "default".to_owned(),
            profiles: RefCell::new(profiles),
            ..Self::default()
        }
    }

    fn add(&self, name: &str, home: &Path) {
        self.profiles
            .borrow_mut()
            .insert(name.to_owned(), home.to_path_buf());
    }

    fn record(&self) -> ProfileHomes {
        self.records.borrow().last().cloned().unwrap_or_default()
    }

    fn probe(&self, name: &str, outcome: OwnGatewayProbe) {
        self.probes.borrow_mut().insert(name.to_owned(), outcome);
    }
}

impl ProfileOps for Ops {
    fn multiplex_on(&self) -> bool {
        self.multiplex
    }

    fn running(&self) -> bool {
        self.running
    }

    fn draining(&self) -> bool {
        self.draining
    }

    fn primary_profile_name(&self) -> String {
        self.primary.clone()
    }

    fn profiles_to_serve(&self, options: ProfileSelect) -> ProfileHomes {
        let parked = self.parked.borrow();
        self.profiles
            .borrow()
            .iter()
            .filter(|(name, _)| !options.parked || !parked.contains_key(*name))
            .map(|(name, home)| (name.clone(), home.clone()))
            .collect()
    }

    fn live_gateway_pid(&self, home: &Path) -> OwnGatewayProbe {
        let name = self
            .profiles
            .borrow()
            .iter()
            .find(|(_, candidate)| *candidate == home)
            .map(|(name, _)| name.clone());
        name.and_then(|name| self.probes.borrow().get(&name).copied())
            .unwrap_or(OwnGatewayProbe::Absent)
    }

    fn parked_profiles(&self) -> BTreeMap<String, String> {
        self.parked.borrow().clone()
    }

    fn park_profile(&self, name: &str, reason: &str) {
        self.parked
            .borrow_mut()
            .insert(name.to_owned(), reason.to_owned());
    }

    fn unpark_profile(&self, name: &str) {
        self.parked.borrow_mut().remove(name);
    }

    fn reserve_profile_home(&self, _name: &str, _home: &Path) -> Result<(), String> {
        Ok(())
    }

    fn has_session_authority(&self, _home: &Path) -> bool {
        false
    }

    fn serve_profile_runtime(&self, _name: &str, _home: &Path) -> Result<(), String> {
        Ok(())
    }

    fn release_profile_home(&self, _home: &Path) {}

    fn unserve_profile(&self, name: &str, _home: &Path) -> bool {
        self.unserved.borrow_mut().push(name.to_owned());
        true
    }

    fn start_adapters(
        &self,
        name: &str,
        home: &Path,
        claimed: &ClaimMap,
    ) -> Result<usize, AdapterStartError> {
        self.starts.borrow_mut().push(name.to_owned());
        self.claims_seen.borrow_mut().push(claimed.clone());
        if let Some(error) = self.start_errors.borrow().get(name) {
            return Err(error.clone());
        }
        let env = fs::read_to_string(home.join(".env")).unwrap_or_default();
        Ok(usize::from(env.contains("DISCORD_BOT_TOKEN")))
    }

    fn primary_claims(&self, _active: &str) -> ClaimMap {
        ClaimMap::new()
    }

    fn adapter_claims(&self) -> AdapterClaims {
        AdapterClaims::new()
    }

    fn unreadable_signatures(&self) -> BTreeMap<String, ProfileSignature> {
        self.unreadable.borrow().clone()
    }

    fn note_unreadable(&self, name: &str, signature: &ProfileSignature, _error: &str) {
        self.unreadable
            .borrow_mut()
            .insert(name.to_owned(), signature.clone());
    }

    fn clear_unreadable(&self, name: &str) {
        self.unreadable.borrow_mut().remove(name);
    }

    fn clear_profile_config(&self, _name: &str) {}

    fn platform_verdicts(&self, name: &str) -> PlatformVerdicts {
        self.verdicts
            .borrow()
            .get(name)
            .cloned()
            .unwrap_or_else(|| PlatformVerdicts {
                name: name.to_owned(),
                ..PlatformVerdicts::default()
            })
    }

    fn unserved_platform_notes(&self) -> BTreeSet<(String, String)> {
        self.notes.borrow().clone()
    }

    fn drop_stale_platform_verdicts(
        &self,
        name: &str,
        keep: &BTreeSet<String>,
        notes: &BTreeSet<(String, String)>,
    ) {
        self.dropped
            .borrow_mut()
            .push((name.to_owned(), keep.clone()));
        *self.notes.borrow_mut() = notes.clone();
    }

    fn record_served_profiles(&self, _active: &str, homes: &ProfileHomes) {
        self.records.borrow_mut().push(homes.clone());
    }

    fn recover_served_native_rows(&self) {}

    fn after_profiles_added(&self, _added: &[(String, PathBuf)]) {
        self.added_effects.set(self.added_effects.get() + 1);
    }

    fn open_receipts(&self, names: &[String]) -> Vec<String> {
        names.to_vec()
    }

    fn close_receipts(
        &self,
        before: &[String],
        _unreadable: &BTreeMap<String, String>,
    ) -> Vec<String> {
        before.to_vec()
    }

    fn activation_context(&self) -> ActivationContext {
        self.activation.clone()
    }

    fn apply_activation(&self, _launch_home: &Path, _signature: &ProfileSignature) {
        self.activations.set(self.activations.get() + 1);
    }

    fn publish_standalone_decision(&self, reason: &str) {
        self.blockers.borrow_mut().push(reason.to_owned());
    }

    fn log_activation_blocker(&self, reason: &str, _publish: bool) {
        self.blockers.borrow_mut().push(reason.to_owned());
    }
}

fn mkprofile(home: &Path, name: &str, env: &str) -> PathBuf {
    let dir = home.join("profiles").join(name);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("config.yaml"), "model: {default: m}\n").unwrap();
    fs::write(dir.join(".env"), env).unwrap();
    dir
}

fn seeded(ops: &Ops, source: &impl ConfigSignatureSource) -> ReconcileState {
    let homes = ops.profiles.borrow().clone();
    let signatures = prepare_served_signatures(&homes, &BTreeMap::new(), source);
    let mut state = ReconcileState::default();
    hermes_gateway::run_profile_reconcile::note_served_profiles(&mut state, &homes, signatures);
    state
}

fn expected(reason: &str, names: &[&str]) -> ReconcileResult {
    ReconcileResult {
        reason: reason.to_owned(),
        served_profiles: names.iter().map(|name| (*name).to_owned()).collect(),
        ..ReconcileResult::default()
    }
}

#[test]
fn signature_is_stable_and_sees_a_same_size_replacement() {
    let dir = tempfile::tempdir().unwrap();
    let source = file_source();
    let config = dir.path().join("config.yaml");
    fs::write(&config, "x".repeat(64)).unwrap();
    let before = profile_serve_signature(&source, dir.path());
    assert_eq!(before, profile_serve_signature(&source, dir.path()));
    fs::write(&config, "y".repeat(64)).unwrap();
    assert_ne!(before, profile_serve_signature(&source, dir.path()));
}

#[test]
fn same_tick_env_rewrite_changes_the_served_profile_signature() {
    let dir = tempfile::tempdir().unwrap();
    let source = file_source();
    let env = dir.path().join(".env");
    fs::write(&env, "OPENROUTER_API_KEY=sk-aaaa\n").unwrap();
    let before = profile_serve_signature(&source, dir.path());
    fs::write(&env, "OPENROUTER_API_KEY=sk-bbbb\n").unwrap();
    assert_ne!(before, profile_serve_signature(&source, dir.path()));
}

#[test]
fn remote_config_version_drives_the_signature_with_no_local_config() {
    let dir = tempfile::tempdir().unwrap();
    let source = Source::default();
    source.version.replace(Some(vec!["etag-1".to_owned()]));
    let before = profile_serve_signature(&source, dir.path());
    assert_eq!(before, profile_serve_signature(&source, dir.path()));
    assert!(!dir.path().join("config.yaml").exists());
    source.version.replace(Some(vec!["etag-2".to_owned()]));
    assert_ne!(before, profile_serve_signature(&source, dir.path()));
    assert!(matches!(before[0], SignaturePart::ConfigVersion(_)));
}

#[test]
fn served_names_put_active_first_and_include_a_missing_record() {
    let homes = ProfileHomes::from([
        ("alpha".to_owned(), PathBuf::from("/profiles/alpha")),
        ("default".to_owned(), PathBuf::from("/home")),
    ]);
    assert_eq!(
        served_profile_names(Some(&homes), "default"),
        vec!["default", "alpha"]
    );
    assert_eq!(
        served_profile_names(Some(&homes), "worker"),
        vec!["alpha", "default"]
    );
    assert_eq!(served_profile_names(None, "default"), vec!["default"]);
}

#[test]
fn off_loop_refill_hashes_only_missing_signatures() {
    let dir = tempfile::tempdir().unwrap();
    let source = Source::default();
    let homes = ProfileHomes::from([
        ("default".to_owned(), dir.path().to_path_buf()),
        ("alpha".to_owned(), dir.path().to_path_buf()),
    ]);
    let signatures = prepare_served_signatures(&homes, &BTreeMap::new(), &source);
    assert_eq!(signatures.len(), 2);
    assert_eq!(source.version_calls.get(), 2);
    prepare_served_signatures(&homes, &signatures, &source);
    assert_eq!(source.version_calls.get(), 2);
    let mut state = ReconcileState::default();
    hermes_gateway::run_profile_reconcile::note_served_profiles(&mut state, &homes, signatures);
    assert_eq!(state.served_profile_homes, Some(homes));
}

#[test]
fn created_then_credentialed_profile_is_served_without_touching_a_sibling() {
    let dir = tempfile::tempdir().unwrap();
    let source = file_source();
    let home = dir.path();
    let alpha = mkprofile(home, "alpha", "DISCORD_BOT_TOKEN=alpha-token\n");
    let ops = Ops::new(home);
    ops.add("alpha", &alpha);
    let mut state = seeded(&ops, &source);

    let gamma = mkprofile(home, "gamma", "");
    ops.add("gamma", &gamma);
    let first = reconcile_served_profiles(&ops, &source, &mut state, "request");
    assert_eq!(first.added, vec!["gamma"]);
    assert!(ops.record().contains_key("gamma"));
    assert!(ops.unserved.borrow().is_empty());

    fs::write(gamma.join(".env"), "DISCORD_BOT_TOKEN=gamma-token\n").unwrap();
    let second = reconcile_served_profiles(&ops, &source, &mut state, "request");
    assert_eq!(second.rescanned, vec!["gamma"]);
    assert_eq!(ops.starts.borrow().as_slice(), ["gamma", "gamma"]);
    assert_eq!(ops.added_effects.get(), 1);

    let third = reconcile_served_profiles(&ops, &source, &mut state, "request");
    assert_eq!(third, expected("request", &["default", "alpha", "gamma"]));
    assert_eq!(*ops.starts.borrow(), ["gamma", "gamma"]);
    assert!(ops.unserved.borrow().is_empty());
    assert_eq!(
        state.served_profile_signatures["alpha"],
        prepare_served_signatures(
            &ProfileHomes::from([("alpha".to_owned(), alpha.clone())]),
            &BTreeMap::new(),
            &source
        )["alpha"]
    );
}

#[test]
fn deleted_profile_is_unserved_and_removed_from_the_record() {
    let dir = tempfile::tempdir().unwrap();
    let source = file_source();
    let home = dir.path();
    let alpha = mkprofile(home, "alpha", "DISCORD_BOT_TOKEN=alpha-token\n");
    let gamma = mkprofile(home, "gamma", "DISCORD_BOT_TOKEN=gamma-token\n");
    let ops = Ops::new(home);
    ops.add("alpha", &alpha);
    ops.add("gamma", &gamma);
    let mut state = seeded(&ops, &source);
    ops.profiles.borrow_mut().remove("gamma");

    let result = reconcile_served_profiles(&ops, &source, &mut state, "request");
    assert_eq!(result.removed, vec!["gamma"]);
    assert_eq!(ops.unserved.borrow().as_slice(), ["gamma"]);
    assert!(!ops.record().contains_key("gamma"));
    assert_eq!(result.served_profiles, vec!["default", "alpha"]);
}

#[test]
fn transient_failure_retries_but_a_config_park_is_acknowledged() {
    let dir = tempfile::tempdir().unwrap();
    let source = file_source();
    let home = dir.path();
    let alpha = mkprofile(home, "alpha", "DISCORD_BOT_TOKEN=alpha-token\n");
    let ops = Ops::new(home);
    ops.add("alpha", &alpha);
    let mut state = seeded(&ops, &source);

    let gamma = mkprofile(home, "gamma", "DISCORD_BOT_TOKEN=gamma-token\n");
    ops.add("gamma", &gamma);
    ops.start_errors.borrow_mut().insert(
        "gamma".to_owned(),
        AdapterStartError::Failed("secret backend unreachable".to_owned()),
    );
    let first = reconcile_served_profiles(&ops, &source, &mut state, "request");
    assert_eq!(first.added, vec!["gamma"]);
    assert!(!state.served_profile_signatures.contains_key("gamma"));
    ops.start_errors.borrow_mut().remove("gamma");
    let second = reconcile_served_profiles(&ops, &source, &mut state, "request");
    assert_eq!(second.rescanned, vec!["gamma"]);
    assert_eq!(ops.starts.borrow().as_slice(), ["gamma", "gamma"]);

    let delta = mkprofile(home, "delta", "DISCORD_BOT_TOKEN=delta-token\n");
    ops.add("delta", &delta);
    ops.start_errors.borrow_mut().insert(
        "delta".to_owned(),
        AdapterStartError::Config("open dm_policy".to_owned()),
    );
    let parked = reconcile_served_profiles(&ops, &source, &mut state, "request");
    assert_eq!(parked.parked, vec!["delta"]);
    assert!(!parked.served_profiles.contains(&"delta".to_owned()));
    let again = reconcile_served_profiles(&ops, &source, &mut state, "request");
    assert!(again.parked.is_empty());
    assert!(!state.served_profile_signatures.contains_key("delta"));
    assert_eq!(
        ops.starts
            .borrow()
            .iter()
            .filter(|name| *name == "delta")
            .count(),
        1
    );
}

#[test]
fn probe_skip_keeps_a_parked_profile_and_an_explicit_rescan_retries_it() {
    let dir = tempfile::tempdir().unwrap();
    let source = file_source();
    let home = dir.path();
    let alpha = mkprofile(home, "alpha", "DISCORD_BOT_TOKEN=alpha-token\n");
    let delta = mkprofile(home, "delta", "DISCORD_BOT_TOKEN=delta-token\n");
    let ops = Ops::new(home);
    ops.add("alpha", &alpha);
    ops.add("delta", &delta);
    ops.park_profile("delta", "open dm_policy");
    let mut state = seeded(&ops, &source);
    ops.probe("delta", OwnGatewayProbe::TimedOut);

    let first = reconcile_served_profiles(&ops, &source, &mut state, "watcher");
    assert!(first.added.is_empty());
    assert_eq!(ops.parked_profiles()["delta"], "open dm_policy");
    assert!(state.probe_timeout_warned.contains("delta"));
    reconcile_served_profiles(&ops, &source, &mut state, "watcher");
    assert_eq!(ops.parked_profiles()["delta"], "open dm_policy");

    ops.probe("delta", OwnGatewayProbe::Absent);
    let explicit = reconcile_served_profiles(&ops, &source, &mut state, "control-socket");
    assert_eq!(explicit.added, vec!["delta"]);
    assert!(!ops.parked_profiles().contains_key("delta"));
}

#[test]
fn a_new_profile_with_its_own_gateway_is_skipped_once_and_warned_once() {
    let dir = tempfile::tempdir().unwrap();
    let source = file_source();
    let home = dir.path();
    let alpha = mkprofile(home, "alpha", "DISCORD_BOT_TOKEN=alpha-token\n");
    let gamma = mkprofile(home, "gamma", "DISCORD_BOT_TOKEN=gamma-token\n");
    let ops = Ops::new(home);
    ops.add("alpha", &alpha);
    let mut state = seeded(&ops, &source);
    ops.add("gamma", &gamma);
    ops.probe("gamma", OwnGatewayProbe::Pid(1234));
    let first = reconcile_served_profiles(&ops, &source, &mut state, "watcher");
    assert!(first.added.is_empty());
    assert!(state.own_gateway_warned.contains("gamma"));
    reconcile_served_profiles(&ops, &source, &mut state, "watcher");
    ops.probe("gamma", OwnGatewayProbe::Absent);
    let third = reconcile_served_profiles(&ops, &source, &mut state, "watcher");
    assert_eq!(third.added, vec!["gamma"]);
}

#[test]
fn a_changed_profile_drops_verdicts_about_removed_credentials() {
    let dir = tempfile::tempdir().unwrap();
    let source = file_source();
    let home = dir.path();
    let alpha = mkprofile(home, "alpha", "DISCORD_BOT_TOKEN=alpha-token\n");
    let ops = Ops::new(home);
    ops.add("alpha", &alpha);
    let mut state = seeded(&ops, &source);
    ops.verdicts.borrow_mut().insert(
        "alpha".to_owned(),
        PlatformVerdicts {
            name: "alpha".to_owned(),
            live: BTreeSet::from(["discord".to_owned()]),
            failed: BTreeSet::new(),
        },
    );
    ops.notes
        .borrow_mut()
        .insert(("alpha".to_owned(), "telegram".to_owned()));
    ops.notes
        .borrow_mut()
        .insert(("default".to_owned(), "telegram".to_owned()));
    fs::write(
        alpha.join(".env"),
        "DISCORD_BOT_TOKEN=alpha-token\n# edited\n",
    )
    .unwrap();

    let result = reconcile_served_profiles(&ops, &source, &mut state, "request");
    assert_eq!(result.rescanned, vec!["alpha"]);
    let dropped = ops.dropped.borrow();
    assert_eq!(dropped.len(), 1);
    assert_eq!(dropped[0].0, "alpha");
    assert_eq!(dropped[0].1, BTreeSet::from(["alpha:discord".to_owned()]));
    assert_eq!(
        *ops.notes.borrow(),
        BTreeSet::from([("default".to_owned(), "telegram".to_owned())])
    );
}

#[test]
fn unconfigured_and_pending_reconciles_report_their_state() {
    let dir = tempfile::tempdir().unwrap();
    let source = file_source();
    let mut ops = Ops::new(dir.path());
    ops.multiplex = false;
    let mut state = ReconcileState::default();
    let standalone = reconcile_served_profiles(&ops, &source, &mut state, "request");
    assert_eq!(standalone.multiplex, Some(false));
    assert_eq!(standalone.served_profiles, vec!["default"]);

    ops.multiplex = true;
    ops.running = false;
    let pending = reconcile_served_profiles(&ops, &source, &mut state, "request");
    assert_eq!(pending.pending, Some(true));
}

#[test]
fn claims_and_platform_keeps_are_computed_from_live_state() {
    let mut primary = ClaimMap::new();
    primary.insert(
        ("discord".to_owned(), "primary".to_owned()),
        "default".to_owned(),
    );
    let secondaries = AdapterClaims::from([(
        "alpha".to_owned(),
        BTreeMap::from([(
            "telegram".to_owned(),
            vec![("telegram".to_owned(), "alpha-token".to_owned())],
        )]),
    )]);
    let claims = live_resource_claims(primary, &secondaries);
    assert_eq!(
        claims[&("discord".to_owned(), "primary".to_owned())],
        "default"
    );
    assert_eq!(
        claims[&("telegram".to_owned(), "alpha-token".to_owned())],
        "alpha"
    );
    let verdicts = PlatformVerdicts {
        name: "alpha".to_owned(),
        live: BTreeSet::from(["discord".to_owned()]),
        failed: BTreeSet::from(["telegram".to_owned()]),
    };
    assert_eq!(
        stale_platform_keeps(&verdicts),
        BTreeSet::from(["alpha:discord".to_owned(), "alpha:telegram".to_owned()])
    );
    let notes = BTreeSet::from([
        ("alpha".to_owned(), "telegram".to_owned()),
        ("beta".to_owned(), "telegram".to_owned()),
    ]);
    assert_eq!(
        retained_platform_notes(&notes, "alpha"),
        BTreeSet::from([("beta".to_owned(), "telegram".to_owned())])
    );
}

#[test]
fn activation_arms_only_for_a_single_profile_boot_without_a_blocker() {
    let dir = tempfile::tempdir().unwrap();
    let launch = dir.path().join("default");
    let base = ActivationContext {
        running: true,
        recorded_standalone_reason: Some(SINGLE_PROFILE_REASON.to_owned()),
        launch_home: launch.clone(),
        default_root: launch.clone(),
        installed_profile_count: 2,
        ..ActivationContext::default()
    };
    assert_eq!(plan_activation(&base), ActivationPlan::Activate);
    assert_eq!(
        plan_activation(&ActivationContext {
            multiplex_on: true,
            ..base.clone()
        }),
        ActivationPlan::AlreadyOn
    );
    assert_eq!(
        plan_activation(&ActivationContext {
            draining: true,
            ..base.clone()
        }),
        ActivationPlan::NotArmed
    );
    assert_eq!(
        plan_activation(&ActivationContext {
            installed_profile_count: 1,
            ..base.clone()
        }),
        ActivationPlan::NotArmed
    );
    assert_eq!(
        plan_activation(&ActivationContext {
            default_root: dir.path().to_path_buf(),
            ..base.clone()
        }),
        ActivationPlan::NotArmed
    );
    assert_eq!(
        plan_activation(&ActivationContext {
            blocker: Some("a service still owns the profile".to_owned()),
            ..base.clone()
        }),
        ActivationPlan::Blocked {
            reason: "a service still owns the profile".to_owned(),
            publish: false
        }
    );
    assert_eq!(
        plan_activation(&ActivationContext {
            blocker: Some(AUTO_MIGRATION_OPTED_OUT_REASON.to_owned()),
            ..base.clone()
        }),
        ActivationPlan::Blocked {
            reason: AUTO_MIGRATION_OPTED_OUT_REASON.to_owned(),
            publish: true
        }
    );
    assert_eq!(
        plan_activation(&ActivationContext {
            shutdown_after_preflight: true,
            ..base
        }),
        ActivationPlan::NotArmed
    );
}

#[test]
fn activation_rechecks_shutdown_and_updates_the_served_record() {
    let dir = tempfile::tempdir().unwrap();
    let source = file_source();
    let launch = dir.path().join("default");
    fs::create_dir_all(&launch).unwrap();
    let mut ops = Ops::new(&launch);
    ops.multiplex = false;
    ops.activation = ActivationContext {
        running: true,
        recorded_standalone_reason: Some(SINGLE_PROFILE_REASON.to_owned()),
        launch_home: launch.clone(),
        default_root: launch.clone(),
        installed_profile_count: 2,
        ..ActivationContext::default()
    };
    let mut state = ReconcileState::default();
    let result = reconcile_served_profiles(&ops, &source, &mut state, "request");
    assert_eq!(ops.activations.get(), 1);
    assert_eq!(result.added, Vec::<String>::new());
    assert_eq!(state.served_profile_homes.unwrap().len(), 1);

    ops.running = false;
    let mut second = ReconcileState::default();
    let blocked = reconcile_served_profiles(&ops, &source, &mut second, "request");
    assert_eq!(blocked.multiplex, Some(false));
}

#[test]
fn lifecycle_verbs_refuse_launch_missing_served_and_parked_names() {
    let homes = ProfileHomes::from([
        ("default".to_owned(), PathBuf::from("/home")),
        ("worker".to_owned(), PathBuf::from("/profiles/worker")),
    ]);
    assert_eq!(
        plan_unserve(Some("default"), "default", Some(&homes), true, true)
            .unwrap_err()
            .message(),
        "a non-launch profile name is required"
    );
    assert_eq!(
        plan_unserve(Some("missing"), "default", Some(&homes), true, true)
            .unwrap_err()
            .message(),
        "profile 'missing' is not served"
    );
    assert_eq!(
        plan_unserve(Some("worker"), "default", Some(&homes), false, true)
            .unwrap_err()
            .message(),
        "host multiplexer is not ready"
    );
    assert!(
        !plan_unserve(Some("worker"), "default", Some(&homes), true, true)
            .unwrap()
            .contains_key("worker")
    );

    let installed = ProfileHomes::from([
        ("default".to_owned(), PathBuf::from("/home")),
        ("worker".to_owned(), PathBuf::from("/profiles/worker")),
    ]);
    assert_eq!(
        plan_serve(
            Some("missing"),
            "default",
            &homes,
            &installed,
            false,
            true,
            true
        )
        .unwrap_err()
        .message(),
        "unknown profile 'missing'"
    );
    assert_eq!(
        plan_serve(
            Some("worker"),
            "default",
            &homes,
            &installed,
            true,
            true,
            true
        )
        .unwrap_err()
        .message(),
        "profile 'worker' is parked (gateway.parked)"
    );
    assert_eq!(
        plan_serve(
            Some("worker"),
            "default",
            &homes,
            &installed,
            false,
            true,
            true
        )
        .unwrap_err()
        .message(),
        "profile 'worker' is already served"
    );
}

#[test]
fn verb_follow_and_identity_errors_keep_exact_messages() {
    let in_flight = BTreeSet::from(["worker".to_owned()]);
    assert_eq!(
        plan_follow(Some("worker"), false, &in_flight, true),
        FollowPlan::Start
    );
    assert_eq!(
        plan_follow(Some("worker"), true, &in_flight, true),
        FollowPlan::Follow
    );
    assert_eq!(
        plan_follow(Some("missing"), true, &in_flight, false),
        FollowPlan::Error("no unserve of 'missing' is in flight".to_owned())
    );
    assert_eq!(
        validate_identity_change(Some("old"), Some("old")),
        Err("old/new required and must differ".to_owned())
    );
    assert_eq!(
        validate_identity_change(Some(" old "), Some("new")),
        Ok(("old".to_owned(), "new".to_owned()))
    );
    assert_eq!(
        validate_purge_name(Some("  ")),
        Err("name required".to_owned())
    );
    assert_eq!(
        identity_verb_error(&IdentityError::Collision("duplicate".to_owned())),
        "ValueError: duplicate"
    );
    assert_eq!(
        identity_verb_error(&IdentityError::Store {
            class: "sqlite3.OperationalError".to_owned(),
            message: "locked".to_owned()
        }),
        "sqlite3.OperationalError: locked"
    );
}

struct ToggleSync {
    calls: Cell<usize>,
    fail: Cell<bool>,
}

impl HookSync for ToggleSync {
    fn sync_from_config(&self, _home: &Path, _multiplex: bool) -> Result<(), String> {
        self.calls.set(self.calls.get() + 1);
        if self.fail.get() {
            Err("unreadable config".to_owned())
        } else {
            Ok(())
        }
    }
}

#[test]
fn hook_consent_resync_retries_failure_and_notices_config_recovery() {
    let dir = tempfile::tempdir().unwrap();
    let home = fs::canonicalize(dir.path()).unwrap();
    fs::write(home.join("shell-hooks-allowlist.json"), "{}").unwrap();
    fs::write(home.join("config.yaml"), "hooks: {}\n").unwrap();
    let sync = ToggleSync {
        calls: Cell::new(0),
        fail: Cell::new(true),
    };
    let seen = BTreeMap::new();
    assert!(resync_changed_hook_consent([home.clone()], &seen, true, &sync).is_empty());
    assert_eq!(sync.calls.get(), 1);
    assert!(resync_changed_hook_consent([home.clone()], &seen, true, &sync).is_empty());
    assert_eq!(sync.calls.get(), 2);

    // Consent landed while config was unreadable: recovering the config alone
    // must register it, and later ticks with an unchanged signature do not.
    fs::write(home.join("config.yaml"), "hooks:\n  pre_tool_call: []\n").unwrap();
    sync.fail.set(false);
    let recovered = resync_changed_hook_consent([home.clone()], &seen, true, &sync);
    assert_eq!(recovered.len(), 1);
    assert_eq!(sync.calls.get(), 3);
    let later = resync_changed_hook_consent([home], &recovered, true, &sync);
    assert_eq!(later, recovered);
    assert_eq!(sync.calls.get(), 3);
}

#[test]
fn watcher_and_housekeeping_honor_profile_scopes() {
    assert_eq!(
        watcher_plan(false, false),
        vec![
            hermes_gateway::run_profile_reconcile::WatcherAction::SyncHooks,
            hermes_gateway::run_profile_reconcile::WatcherAction::ReconcilePrimaryPlatforms,
        ]
    );
    assert_eq!(watcher_plan(false, true).len(), 3);
    let homes = ProfileHomes::from([
        ("alpha".to_owned(), PathBuf::from("/alpha")),
        ("beta".to_owned(), PathBuf::from("/beta")),
    ]);
    let mut seen = Vec::new();
    for_each_served_profile(true, Path::new("/launch"), &homes, |name, home| {
        seen.push((name.to_owned(), home.to_path_buf()));
        if name == "alpha" {
            Err("unreadable store".to_owned())
        } else {
            Ok(())
        }
    });
    assert_eq!(
        seen,
        vec![
            ("alpha".to_owned(), PathBuf::from("/alpha")),
            ("beta".to_owned(), PathBuf::from("/beta"))
        ]
    );
    let mut standalone = Vec::new();
    for_each_served_profile(false, Path::new("/launch"), &homes, |name, home| {
        standalone.push((name.to_owned(), home.to_path_buf()));
        Ok(())
    });
    assert_eq!(
        standalone,
        vec![("default".to_owned(), PathBuf::from("/launch"))]
    );

    let mut primed = BTreeSet::new();
    assert!(!mcp_reconcile_due(&mut primed, "default"));
    assert!(mcp_reconcile_due(&mut primed, "default"));
}

// Keep the pure planner exercised directly: the probe result must not clear a
// parked verdict because `listed` is captured before the probe filter.
#[test]
fn planner_keeps_a_parked_verdict_after_a_probe_skip() {
    let dir = tempfile::tempdir().unwrap();
    let source = file_source();
    let delta = mkprofile(dir.path(), "delta", "");
    let mut live = ProfileHomes::from([("delta".to_owned(), delta)]);
    let known = ProfileHomes::new();
    let ops = Ops::new(dir.path());
    let listed: BTreeSet<String> = live.keys().cloned().collect();
    let (_, _) = filter_probe_candidates(
        &mut live,
        &known,
        "default",
        &ops,
        &BTreeSet::new(),
        &BTreeSet::new(),
    );
    let parked = BTreeSet::from(["delta".to_owned()]);
    let (added, _, _, _) = plan_profile_changes(
        &live,
        &known,
        "default",
        "watcher",
        &ReconcileState::default(),
        &BTreeMap::new(),
        &parked,
        &collect_live_signatures(&live, &[], &source),
    );
    assert!(added.is_empty());
    assert!(listed.contains("delta"));
}
