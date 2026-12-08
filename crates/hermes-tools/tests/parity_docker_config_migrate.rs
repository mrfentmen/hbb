//! Parity oracles for `scripts/docker_config_migrate.py` @ a6d60ed.
//! Upstream: `tests/tools/test_docker_config_migrate.py` (8 tests). The
//! migration steps themselves belong to the config owner; these oracles pin
//! the script's own contract: skip env, up-to-date no-op, below-floor
//! refusal, unversioned stamping path, malformed-YAML warning, backup
//! reuse, restore rollback, and the did-not-advance error.

use hermes_tools::docker_config_migrate::{
    backup_list_text, backup_plan, below_floor_warning, classify_post_migration,
    classify_pre_migration, error_line, migration_failed_note, migrating_message,
    normalize_versions, restore_backups, skip_message, stopped_at_message,
    support_floor_message, untouched_warning, DidNotAdvance, PostMigration, PreMigration,
    env_value_enabled,
};
use std::collections::BTreeMap;
use std::path::PathBuf;

#[test]
fn skip_env_truthy_values_match_utils() {
    for raw in ["1", "true", "TRUE", " yes ", "on", "ON"] {
        assert!(env_value_enabled(Some(raw)), "{raw:?} must skip");
    }
    for raw in [None, Some(""), Some("0"), Some("false"), Some("no"), Some("off")] {
        assert!(!env_value_enabled(raw), "{raw:?} must not skip");
    }
}

#[test]
fn skip_message_names_env_var() {
    assert!(skip_message().contains("HERMES_SKIP_CONFIG_MIGRATION is set; skipping config migration"));
}

#[test]
fn current_version_is_noop_without_backup_or_rewrite() {
    // Second boot after a migration: stamp == latest, no backup dance.
    let latest = 57;
    assert_eq!(
        classify_pre_migration(Some(latest), latest),
        PreMigration::UpToDate {
            current: latest,
            latest
        }
    );
    assert_eq!(
        classify_pre_migration(Some(latest + 1), latest),
        PreMigration::UpToDate {
            current: latest + 1,
            latest
        }
    );
}

#[test]
fn below_floor_warns_and_stays_untouched() {
    // test_docker_config_migrate_skips_below_floor_config_untouched: v11 is
    // refused with a warning, not migrated.
    assert_eq!(
        classify_pre_migration(Some(11), 57),
        PreMigration::BelowFloor {
            current: 11,
            latest: 57
        }
    );
    let warning = below_floor_warning("~/.hermes");
    assert!(warning.starts_with("[config-migrate] WARNING: "));
    assert!(warning.contains("can no longer be auto-migrated"));
    assert!(warning.contains("12"));
}

#[test]
fn unversioned_config_is_not_below_floor() {
    // A template-seeded volume with no _config_version is stamped by
    // migrate_config(), never refused by the floor gate.
    assert_eq!(
        classify_pre_migration(None, 57),
        PreMigration::Migrate {
            current: 0,
            latest: 57
        }
    );
}

#[test]
fn legacy_config_migrates_with_backup_text() {
    // test_docker_config_migrate_backs_up_and_migrates_legacy_config: v12
    // migrates, and the stdout line names both endpoints.
    assert_eq!(
        classify_pre_migration(Some(12), 57),
        PreMigration::Migrate {
            current: 12,
            latest: 57
        }
    );
    let line = migrating_message(12, 57, "none");
    assert!(line.contains("Migrating config schema 12 -> 57"));
    assert!(line.contains("backups: none"));
    let line = migrating_message(
        12,
        57,
        "/h/backups/config/config.yaml.pre-docker-migrate.20260101-000000",
    );
    assert!(line.contains("backups: /h/backups/config/config.yaml.pre-docker-migrate.20260101-000000"));
}

#[test]
fn malformed_yaml_warning_leaves_file_untouched() {
    // Both parametrize arms ("model: [unterminated", "- a\n- b\n") warn and
    // return 0 without the backup/migrate dance.
    for detail in [
        "Cannot inspect /h/config.yaml: config.yaml is not valid YAML (x)",
        "Cannot inspect /h/config.yaml: config.yaml top-level value must be a mapping, got list",
    ] {
        let warning = untouched_warning(detail);
        assert!(warning.contains("leaving config.yaml untouched"));
        assert!(warning.contains(detail));
    }
}

#[test]
fn backup_reuses_newest_existing_snapshot() {
    // `backup_config` returning None (identical bytes) falls back to the
    // newest `list_config_backups` entry instead of dropping the file.
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("config.yaml");
    let env = dir.path().join(".env");
    std::fs::write(&config, "a").unwrap();
    std::fs::write(&env, "b").unwrap();
    let existing = dir.path().join("config.yaml.pre-docker-migrate.20260101-000000");
    std::fs::write(&existing, "a").unwrap();

    let backups = backup_plan(
        &[config.as_path(), env.as_path()],
        &|_| None,
        &|path| {
            if path == config.as_path() {
                vec![existing.clone()]
            } else {
                vec![]
            }
        },
    );
    assert_eq!(backups.len(), 1);
    assert_eq!(backups.get(&config), Some(&existing));
    assert!(!backups.contains_key(&env));
}

#[test]
fn failed_migration_restores_original_bytes() {
    // Mirrors test_docker_config_migrate_restores_backups_after_failed_migration.
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("config.yaml");
    let env = dir.path().join(".env");
    std::fs::write(&config, "original-config").unwrap();
    std::fs::write(&env, "ORIGINAL_ENV=1\n").unwrap();
    let config_bak = dir.path().join("config.yaml.pre-docker-migrate.1");
    let env_bak = dir.path().join(".env.pre-docker-migrate.1");
    std::fs::write(&config_bak, "original-config").unwrap();
    std::fs::write(&env_bak, "ORIGINAL_ENV=1\n").unwrap();

    let backups: BTreeMap<PathBuf, PathBuf> =
        [(config.clone(), config_bak), (env.clone(), env_bak)]
            .into_iter()
            .collect();

    // The failing migration clobbers both files first.
    std::fs::write(&config, "gateway: {}\n").unwrap();
    std::fs::write(&env, "").unwrap();

    let restored = restore_backups(&backups).unwrap();
    assert_eq!(restored.len(), 2);
    assert_eq!(std::fs::read_to_string(&config).unwrap(), "original-config");
    assert_eq!(std::fs::read_to_string(&env).unwrap(), "ORIGINAL_ENV=1\n");

    let note = migration_failed_note(&restored).unwrap();
    assert!(note.contains("Migration failed; restored "));
    assert!(migration_failed_note(&[]).is_none());
}

#[test]
fn version_not_advancing_errors_with_restore_text() {
    // Mirrors
    // test_docker_config_migrate_restores_backups_when_version_does_not_advance.
    assert_eq!(
        classify_post_migration(None, 12, 12, 57),
        PostMigration::NotAdvanced { post: 12, latest: 57 }
    );
    let err = DidNotAdvance::new(57, 12, &[PathBuf::from("r1"), PathBuf::from("r2")]);
    let text = err.to_string();
    assert!(text.contains("migration did not advance config version to 57 (still 12)"));
    assert!(text.contains("restored: r1, r2"));
    let empty = DidNotAdvance::new(57, 12, &[]);
    assert!(empty.to_string().contains("restored: none"));
    assert_eq!(
        error_line(&empty.to_string()).lines().count(),
        1,
        "wrapped message is one line"
    );
    assert!(error_line("boom").starts_with("[config-migrate] ERROR: "));
}

#[test]
fn partial_stop_warns_and_keeps_progress() {
    // `results["failed_step"]` set: warn on stderr, exit 0, no restore.
    assert_eq!(
        classify_post_migration(Some(40), 12, 39, 57),
        PostMigration::StoppedAtStep {
            failed: 40,
            current: 12,
            post: 39
        }
    );
    let warning = stopped_at_message(40, 12, 39);
    assert!(warning.contains("migration stopped at v40; kept 12 -> 39"));
    assert_eq!(
        classify_post_migration(None, 12, 57, 57),
        PostMigration::Done { post: 57, latest: 57 }
    );
}

#[test]
fn version_normalization_matches_reader_fallbacks() {
    assert_eq!(normalize_versions(Some(-3), 57), (Some(0), 57));
    assert_eq!(normalize_versions(None, 0), (None, 1));
    assert_eq!(support_floor_message("~/.hermes").matches("12").count(), 2);
    assert_eq!(backup_list_text(&[]), "none");
}
