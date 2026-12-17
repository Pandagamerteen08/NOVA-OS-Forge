//! Integration tests for the bounded package manager core.

use std::string::{String, ToString};
use std::vec::Vec;

use nova_formats::{Channel, Digest32, FormatError, RepoMetadataInfo, TrustStore};

use crate::db::{HistoryAction, PackageDatabase, PackageKey};
use crate::error::PackageError;
use crate::repo::{
    PackageOrigin, RepositoryState, accept_signed_metadata, check_package_origin, metadata_is_fresh,
};
use crate::resolve::{Catalog, ResolvedAction, resolve};
use crate::transaction::{
    PackageFileSystem, PackagePayload, install_package, remove_package, rollback_package,
    update_package,
};
use crate::types::{
    Dependency, InstalledFile, PackageId, PackageManifest, PackagePath, PackageScope, Permission,
    Permissions, UserLabel, Version, VersionConstraint,
};

fn id(text: &str) -> PackageId {
    PackageId::parse(text).unwrap()
}

fn ver(text: &str) -> Version {
    Version::parse(text).unwrap()
}

fn user(text: &str) -> UserLabel {
    UserLabel::parse(text).unwrap()
}

fn system_manifest(text: &str, version: &str) -> PackageManifest {
    PackageManifest::new(
        id(text),
        ver(version),
        PackageScope::System,
        UserLabel::EMPTY,
    )
}

fn add_file(manifest: &mut PackageManifest, path: &str, data: &[u8], mode: u16) {
    manifest
        .files
        .push(InstalledFile {
            path: PackagePath::parse(path).unwrap(),
            sha256: Digest32::compute(data),
            size: data.len() as u64,
            mode,
        })
        .unwrap();
}

fn payload_from<'a>(entries: &[(&'a str, &'a [u8])]) -> PackagePayload<'a> {
    let mut payload = PackagePayload::new();
    for (path, data) in entries {
        payload
            .push(PackagePath::parse(path).unwrap(), data)
            .unwrap();
    }
    payload
}

#[derive(Default)]
struct TestFs {
    files: Vec<(String, Vec<u8>, u16)>,
    fail_write_at: Option<usize>,
    fail_remove_at: Option<usize>,
    writes: usize,
    removes: usize,
}

impl TestFs {
    fn get(&self, path: &str) -> Option<&(String, Vec<u8>, u16)> {
        self.files.iter().find(|entry| entry.0 == path)
    }

    fn insert(&mut self, path: &str, data: &[u8], mode: u16) {
        if let Some(existing) = self.files.iter_mut().find(|entry| entry.0 == path) {
            existing.1 = data.to_vec();
            existing.2 = mode;
        } else {
            self.files.push((path.to_string(), data.to_vec(), mode));
        }
    }
}

impl PackageFileSystem for TestFs {
    fn write_file(&mut self, path: &str, data: &[u8], mode: u16) -> Result<(), PackageError> {
        let index = self.writes;
        self.writes += 1;
        if self.fail_write_at == Some(index) {
            return Err(PackageError::FileSystem);
        }
        self.insert(path, data, mode);
        Ok(())
    }

    fn remove_file(&mut self, path: &str) -> Result<(), PackageError> {
        let index = self.removes;
        self.removes += 1;
        if self.fail_remove_at == Some(index) {
            return Err(PackageError::FileSystem);
        }
        let before = self.files.len();
        self.files.retain(|entry| entry.0 != path);
        if self.files.len() == before {
            return Err(PackageError::FileSystem);
        }
        Ok(())
    }

    fn file_exists(&self, path: &str) -> bool {
        self.get(path).is_some()
    }

    fn file_len(&self, path: &str) -> Option<u64> {
        self.get(path).map(|entry| entry.1.len() as u64)
    }
}

fn install_system(
    db: &mut PackageDatabase,
    fs: &mut TestFs,
    manifest: PackageManifest,
    entries: &[(&str, &[u8])],
    granted: Permissions,
    autostart: bool,
    permission_increase_approved: bool,
) -> Result<(), PackageError> {
    let payload = payload_from(entries);
    let _ = permission_increase_approved;
    install_package(db, fs, manifest, &payload, granted, autostart, true, 10)
}

#[test]
fn resolution_orders_dependencies_and_reports_consent() {
    let mut lib = system_manifest("org.nova.lib", "1.2.0");
    lib.set_permissions(Permission::AudioPlayback.bit())
        .unwrap();
    let mut app = system_manifest("org.nova.app", "1.0.0");
    app.set_permissions(
        Permission::AudioPlayback
            .bit()
            .union(Permission::Autostart.bit()),
    )
    .unwrap();
    app.push_dependency(Dependency::parse("org.nova.lib^1.0.0").unwrap())
        .unwrap();
    let mut catalog = Catalog::new();
    catalog.add(lib).unwrap();
    catalog.add(app).unwrap();
    let db = PackageDatabase::new();
    let plan = resolve(
        &catalog,
        &db,
        PackageKey::system(id("org.nova.app")),
        VersionConstraint::Caret(ver("1.0.0")),
    )
    .unwrap();
    assert_eq!(plan.len(), 2);
    assert_eq!(plan.get(0).unwrap().manifest.id, id("org.nova.lib"));
    assert_eq!(plan.get(1).unwrap().manifest.id, id("org.nova.app"));
    assert_eq!(plan.get(0).unwrap().action, ResolvedAction::Install);
    assert!(plan.get(0).unwrap().requires_permission_consent);
    assert!(!plan.get(0).unwrap().requires_autostart_consent);
    assert!(plan.get(1).unwrap().requires_permission_consent);
    assert!(plan.get(1).unwrap().requires_autostart_consent);
}

#[test]
fn resolution_prefers_installed_and_updates_only_when_needed() {
    let mut db = PackageDatabase::new();
    let mut fs = TestFs::default();
    let mut old = system_manifest("org.nova.lib", "1.0.0");
    old.set_permissions(Permission::AudioPlayback.bit())
        .unwrap();
    add_file(&mut old, "lib/data", b"v1", 0o644);
    install_system(
        &mut db,
        &mut fs,
        old,
        &[("lib/data", b"v1")],
        Permission::AudioPlayback.bit(),
        false,
        false,
    )
    .unwrap();
    let mut newer = system_manifest("org.nova.lib", "1.5.0");
    newer
        .set_permissions(
            Permission::AudioPlayback
                .bit()
                .union(Permission::NetworkInternet.bit()),
        )
        .unwrap();
    let mut catalog = Catalog::new();
    catalog.add(newer).unwrap();
    let keep = resolve(
        &catalog,
        &db,
        PackageKey::system(id("org.nova.lib")),
        VersionConstraint::Caret(ver("1.0.0")),
    )
    .unwrap();
    assert_eq!(keep.len(), 1);
    assert_eq!(keep.get(0).unwrap().action, ResolvedAction::Keep);
    assert!(!keep.get(0).unwrap().requires_permission_consent);

    let update = resolve(
        &catalog,
        &db,
        PackageKey::system(id("org.nova.lib")),
        VersionConstraint::Min(ver("1.1.0")),
    )
    .unwrap();
    assert_eq!(
        update.get(0).unwrap().action,
        ResolvedAction::Update { from: ver("1.0.0") }
    );
    assert!(update.get(0).unwrap().requires_permission_consent);
}

#[test]
fn resolution_rejects_missing_conflict_cycle_and_downgrade() {
    let db = PackageDatabase::new();
    let mut missing_catalog = Catalog::new();
    let mut root = system_manifest("org.nova.root", "1.0.0");
    root.push_dependency(Dependency::parse("org.nova.missing^1.0.0").unwrap())
        .unwrap();
    missing_catalog.add(root).unwrap();
    assert_eq!(
        resolve(
            &missing_catalog,
            &db,
            PackageKey::system(id("org.nova.root")),
            VersionConstraint::Any,
        ),
        Err(PackageError::MissingDependency)
    );

    let mut conflict_catalog = Catalog::new();
    let mut app = system_manifest("org.nova.app", "1.0.0");
    app.push_dependency(Dependency::parse("org.nova.lib^1.0.0").unwrap())
        .unwrap();
    app.push_conflict(id("org.nova.lib")).unwrap();
    let lib = system_manifest("org.nova.lib", "1.0.0");
    conflict_catalog.add(app).unwrap();
    conflict_catalog.add(lib).unwrap();
    assert_eq!(
        resolve(
            &conflict_catalog,
            &db,
            PackageKey::system(id("org.nova.app")),
            VersionConstraint::Any,
        ),
        Err(PackageError::Conflict)
    );

    let mut cycle_catalog = Catalog::new();
    let mut a = system_manifest("org.nova.a", "1.0.0");
    a.push_dependency(Dependency::parse("org.nova.b^1.0.0").unwrap())
        .unwrap();
    let mut b = system_manifest("org.nova.b", "1.0.0");
    b.push_dependency(Dependency::parse("org.nova.a^1.0.0").unwrap())
        .unwrap();
    cycle_catalog.add(a).unwrap();
    cycle_catalog.add(b).unwrap();
    assert_eq!(
        resolve(
            &cycle_catalog,
            &db,
            PackageKey::system(id("org.nova.a")),
            VersionConstraint::Any,
        ),
        Err(PackageError::DependencyCycle)
    );

    let mut db = PackageDatabase::new();
    let mut fs = TestFs::default();
    let current = system_manifest("org.nova.lib", "2.0.0");
    install_system(
        &mut db,
        &mut fs,
        current,
        &[],
        Permissions::NONE,
        false,
        false,
    )
    .unwrap();
    let mut downgrade_catalog = Catalog::new();
    downgrade_catalog
        .add(system_manifest("org.nova.lib", "1.0.0"))
        .unwrap();
    assert_eq!(
        resolve(
            &downgrade_catalog,
            &db,
            PackageKey::system(id("org.nova.lib")),
            VersionConstraint::Exact(ver("1.0.0")),
        ),
        Err(PackageError::DowngradeNotAllowed)
    );
}

#[test]
fn resolution_rejects_conflicting_version_constraints() {
    let db = PackageDatabase::new();
    let mut catalog = Catalog::new();
    let mut app = system_manifest("org.nova.app", "1.0.0");
    app.push_dependency(Dependency::parse("org.nova.lib=1.0.0").unwrap())
        .unwrap();
    app.push_dependency(Dependency::parse("org.nova.mid^1.0.0").unwrap())
        .unwrap();
    let mut mid = system_manifest("org.nova.mid", "1.0.0");
    mid.push_dependency(Dependency::parse("org.nova.lib=2.0.0").unwrap())
        .unwrap();
    catalog.add(app).unwrap();
    catalog.add(mid).unwrap();
    catalog
        .add(system_manifest("org.nova.lib", "1.0.0"))
        .unwrap();
    catalog
        .add(system_manifest("org.nova.lib", "2.0.0"))
        .unwrap();
    let result = resolve(
        &catalog,
        &db,
        PackageKey::system(id("org.nova.app")),
        VersionConstraint::Any,
    );
    assert!(matches!(
        result,
        Err(PackageError::VersionConflict | PackageError::Conflict)
    ));
}

#[test]
fn install_checks_consent_payload_and_permissions() {
    let mut db = PackageDatabase::new();
    let mut fs = TestFs::default();
    let mut manifest = system_manifest("org.nova.app", "1.0.0");
    manifest
        .set_permissions(Permission::AudioPlayback.bit())
        .unwrap();
    add_file(&mut manifest, "bin/app", b"v1", 0o755);
    let payload = payload_from(&[("bin/app", b"v1")]);

    assert_eq!(
        install_package(
            &mut db,
            &mut fs,
            manifest,
            &payload,
            Permission::AudioPlayback.bit(),
            false,
            false,
            1,
        ),
        Err(PackageError::AdminApprovalRequired)
    );
    assert!(fs.files.is_empty());

    assert_eq!(
        install_package(
            &mut db,
            &mut fs,
            manifest,
            &payload,
            Permissions::NONE,
            false,
            true,
            1,
        ),
        Err(PackageError::ConsentRequired)
    );
    assert_eq!(
        install_package(
            &mut db,
            &mut fs,
            manifest,
            &payload,
            Permission::AudioPlayback
                .bit()
                .union(Permission::NetworkInternet.bit()),
            false,
            true,
            1,
        ),
        Err(PackageError::InvalidGrant)
    );

    add_file(&mut manifest, "bin/two", b"two", 0o644);
    let missing_payload = payload_from(&[("bin/app", b"v1")]);
    assert_eq!(
        install_package(
            &mut db,
            &mut fs,
            manifest,
            &missing_payload,
            Permission::AudioPlayback.bit(),
            false,
            true,
            1,
        ),
        Err(PackageError::FileMismatch)
    );
    let bad_payload = payload_from(&[("bin/app", b"bad"), ("bin/two", b"two")]);
    assert_eq!(
        install_package(
            &mut db,
            &mut fs,
            manifest,
            &bad_payload,
            Permission::AudioPlayback.bit(),
            false,
            true,
            1,
        ),
        Err(PackageError::SizeMismatch)
    );
    let wrong_hash_manifest = {
        let mut value = system_manifest("org.nova.other", "1.0.0");
        value.files = manifest.files;
        value
    };
    let wrong_hash_payload = payload_from(&[("bin/app", b"v2"), ("bin/two", b"two")]);
    assert_eq!(
        install_package(
            &mut db,
            &mut fs,
            wrong_hash_manifest,
            &wrong_hash_payload,
            Permissions::NONE,
            false,
            true,
            1,
        ),
        Err(PackageError::HashMismatch)
    );
    assert!(db.is_empty());
    assert!(fs.files.is_empty());
    assert_eq!(db.history_len(), 6);
    assert!(
        db.history()
            .all(|entry| entry.action == HistoryAction::Rejected)
    );
}

#[test]
fn install_update_rollback_and_remove_work_as_a_transaction() {
    let mut db = PackageDatabase::new();
    let mut fs = TestFs::default();
    let mut v1 = system_manifest("org.nova.app", "1.0.0");
    v1.set_permissions(Permission::AudioPlayback.bit()).unwrap();
    add_file(&mut v1, "bin/app", b"v1", 0o755);
    install_package(
        &mut db,
        &mut fs,
        v1,
        &payload_from(&[("bin/app", b"v1")]),
        Permission::AudioPlayback.bit(),
        false,
        true,
        10,
    )
    .unwrap();
    assert!(fs.file_exists("/system/apps/org.nova.app/1.0.0/bin/app"));
    assert_eq!(db.len(), 1);
    assert_eq!(
        db.history().next().unwrap().action,
        HistoryAction::Installed
    );
    let key = PackageKey::system(id("org.nova.app"));
    assert_eq!(db.find(key).unwrap().installed_at, 10);

    let mut v2 = system_manifest("org.nova.app", "1.1.0");
    v2.set_permissions(
        Permission::AudioPlayback
            .bit()
            .union(Permission::NetworkInternet.bit()),
    )
    .unwrap();
    add_file(&mut v2, "bin/app", b"v2", 0o755);
    let v2_payload = payload_from(&[("bin/app", b"v2")]);
    assert_eq!(
        update_package(
            &mut db,
            &mut fs,
            v2,
            &v2_payload,
            Permission::AudioPlayback
                .bit()
                .union(Permission::NetworkInternet.bit()),
            false,
            true,
            false,
            false,
            20,
        ),
        Err(PackageError::ConsentRequired)
    );
    update_package(
        &mut db,
        &mut fs,
        v2,
        &v2_payload,
        Permission::AudioPlayback
            .bit()
            .union(Permission::NetworkInternet.bit()),
        false,
        true,
        false,
        true,
        20,
    )
    .unwrap();
    assert!(fs.file_exists("/system/apps/org.nova.app/1.1.0/bin/app"));
    assert!(fs.file_exists("/system/apps/org.nova.app/1.0.0/bin/app"));
    let installed = db.find(key).unwrap();
    assert_eq!(installed.manifest.version, ver("1.1.0"));
    assert_eq!(installed.previous.unwrap().manifest.version, ver("1.0.0"));
    assert_eq!(installed.installed_at, 20);

    // Rollback requires the previous files to still be present.
    let previous_path = "/system/apps/org.nova.app/1.0.0/bin/app";
    fs.files.retain(|entry| entry.0 != previous_path);
    assert_eq!(
        rollback_package(&mut db, &fs, key, 30),
        Err(PackageError::MissingPreviousFiles)
    );
    fs.insert(previous_path, b"v1", 0o755);
    rollback_package(&mut db, &fs, key, 30).unwrap();
    let rolled = db.find(key).unwrap();
    assert_eq!(rolled.manifest.version, ver("1.0.0"));
    assert_eq!(rolled.previous.unwrap().manifest.version, ver("1.1.0"));
    assert!(
        db.history()
            .any(|entry| entry.action == HistoryAction::RolledBack)
    );

    let removed = remove_package(&mut db, &mut fs, key, 40).unwrap();
    assert_eq!(removed.manifest.version, ver("1.0.0"));
    assert!(db.is_empty());
    assert!(!fs.file_exists(previous_path));
    assert!(!fs.file_exists("/system/apps/org.nova.app/1.1.0/bin/app"));
    assert_eq!(db.history().last().unwrap().action, HistoryAction::Removed);
    assert_eq!(db.total_bytes(), 0);
}

#[test]
fn write_failure_rolls_back_staged_files() {
    let mut db = PackageDatabase::new();
    let mut fs = TestFs {
        fail_write_at: Some(1),
        ..TestFs::default()
    };
    let mut manifest = system_manifest("org.nova.app", "1.0.0");
    add_file(&mut manifest, "a", b"one", 0o644);
    add_file(&mut manifest, "b", b"two", 0o644);
    let payload = payload_from(&[("a", b"one"), ("b", b"two")]);
    assert_eq!(
        install_package(
            &mut db,
            &mut fs,
            manifest,
            &payload,
            Permissions::NONE,
            false,
            true,
            50,
        ),
        Err(PackageError::FileSystem)
    );
    assert!(db.is_empty());
    assert!(fs.files.is_empty());
    assert_eq!(db.history().last().unwrap().action, HistoryAction::Rejected);
}

#[test]
fn update_write_failure_keeps_old_version() {
    let mut db = PackageDatabase::new();
    let mut fs = TestFs::default();
    let mut v1 = system_manifest("org.nova.app", "1.0.0");
    add_file(&mut v1, "a", b"old", 0o644);
    install_package(
        &mut db,
        &mut fs,
        v1,
        &payload_from(&[("a", b"old")]),
        Permissions::NONE,
        false,
        true,
        1,
    )
    .unwrap();
    let key = PackageKey::system(id("org.nova.app"));
    let old = *db.find(key).unwrap();
    let mut v2 = system_manifest("org.nova.app", "2.0.0");
    add_file(&mut v2, "a", b"new", 0o644);
    fs.fail_write_at = Some(fs.writes);
    assert_eq!(
        update_package(
            &mut db,
            &mut fs,
            v2,
            &payload_from(&[("a", b"new")]),
            Permissions::NONE,
            false,
            true,
            false,
            false,
            2,
        ),
        Err(PackageError::FileSystem)
    );
    assert_eq!(db.find(key).unwrap().manifest.version, old.manifest.version);
    assert!(fs.file_exists("/system/apps/org.nova.app/1.0.0/a"));
    assert!(!fs.file_exists("/system/apps/org.nova.app/2.0.0/a"));
}

#[test]
fn dependencies_block_removal_and_failed_remove_keeps_database() {
    let mut db = PackageDatabase::new();
    let mut fs = TestFs::default();
    let lib = system_manifest("org.nova.lib", "1.0.0");
    install_package(
        &mut db,
        &mut fs,
        lib,
        &payload_from(&[]),
        Permissions::NONE,
        false,
        true,
        1,
    )
    .unwrap();
    let mut app = system_manifest("org.nova.app", "1.0.0");
    app.push_dependency(Dependency::parse("org.nova.lib^1.0.0").unwrap())
        .unwrap();
    add_file(&mut app, "app", b"x", 0o644);
    install_package(
        &mut db,
        &mut fs,
        app,
        &payload_from(&[("app", b"x")]),
        Permissions::NONE,
        false,
        true,
        2,
    )
    .unwrap();
    assert_eq!(
        remove_package(&mut db, &mut fs, PackageKey::system(id("org.nova.lib")), 3),
        Err(PackageError::DependencyInUse)
    );
    assert_eq!(db.len(), 2);

    let key = PackageKey::system(id("org.nova.app"));
    fs.fail_remove_at = Some(fs.removes);
    assert_eq!(
        remove_package(&mut db, &mut fs, key, 4),
        Err(PackageError::FileSystem)
    );
    assert_eq!(db.len(), 2);
    assert!(db.find(key).is_some());
}

#[test]
fn autostart_requires_explicit_consent_and_update_reconsent() {
    let mut db = PackageDatabase::new();
    let mut fs = TestFs::default();
    let mut manifest = system_manifest("org.nova.svc", "1.0.0");
    manifest
        .set_permissions(Permission::Autostart.bit())
        .unwrap();
    assert_eq!(
        install_system(
            &mut db,
            &mut fs,
            manifest,
            &[],
            Permission::Autostart.bit(),
            false,
            false,
        ),
        Err(PackageError::ConsentRequired)
    );
    install_package(
        &mut db,
        &mut fs,
        manifest,
        &payload_from(&[]),
        Permission::Autostart.bit(),
        true,
        true,
        5,
    )
    .unwrap();
    let key = PackageKey::system(id("org.nova.svc"));
    assert!(db.find(key).unwrap().autostart_consent);

    let mut v2 = system_manifest("org.nova.svc", "1.1.0");
    v2.set_permissions(
        Permission::Autostart
            .bit()
            .union(Permission::Background.bit()),
    )
    .unwrap();
    assert_eq!(
        update_package(
            &mut db,
            &mut fs,
            v2,
            &payload_from(&[]),
            Permission::Autostart
                .bit()
                .union(Permission::Background.bit()),
            false,
            true,
            false,
            false,
            6,
        ),
        Err(PackageError::ConsentRequired)
    );
    update_package(
        &mut db,
        &mut fs,
        v2,
        &payload_from(&[]),
        Permission::Autostart
            .bit()
            .union(Permission::Background.bit()),
        false,
        true,
        false,
        true,
        6,
    )
    .unwrap();
}

fn repo_info(sequence: u64, issued_at: u64, expires_at: u64, payload: &[u8]) -> RepoMetadataInfo {
    RepoMetadataInfo {
        channel: Channel::Stable,
        key_id: 7,
        sequence,
        issued_at,
        expires_at,
        payload_hash: Digest32::compute(payload),
    }
}

#[test]
fn repository_freshness_channel_replay_and_offline_rules() {
    let mut state = RepositoryState::new(Channel::Stable);
    assert_eq!(
        check_package_origin(
            PackageOrigin::Repository {
                channel: Channel::Stable,
                sequence: 1,
            },
            &state,
            100,
        ),
        Err(PackageError::RepositoryUnavailable)
    );
    assert_eq!(
        check_package_origin(PackageOrigin::LocalFile, &state, 100),
        Ok(())
    );

    let info = repo_info(5, 100, 200, b"stable-v1");
    assert!(metadata_is_fresh(info, 150));
    assert!(!metadata_is_fresh(info, 200));
    assert_eq!(
        state.accept_verified(info, 90),
        Err(PackageError::RepositoryNotYetValid)
    );
    assert_eq!(
        state.accept_verified(info, 200),
        Err(PackageError::RepositoryExpired)
    );
    state.accept_verified(info, 150).unwrap();
    assert_eq!(state.accepted_sequence(), Some(5));
    assert_eq!(
        state.accept_verified(info, 150),
        Err(PackageError::RepositoryReplay)
    );
    let same_sequence_new_data = repo_info(5, 100, 200, b"stable-v2");
    assert_eq!(
        state.accept_verified(same_sequence_new_data, 150),
        Err(PackageError::RepositoryInconsistent)
    );
    assert_eq!(
        state.accept_verified(repo_info(4, 100, 200, b"old"), 150),
        Err(PackageError::RepositoryRollback)
    );
    let mut development = repo_info(6, 100, 300, b"dev");
    development.channel = Channel::Development;
    assert_eq!(
        state.accept_verified(development, 150),
        Err(PackageError::ChannelMismatch)
    );
    state
        .accept_verified(repo_info(6, 100, 300, b"stable-v3"), 150)
        .unwrap();
    assert_eq!(
        check_package_origin(
            PackageOrigin::Repository {
                channel: Channel::Stable,
                sequence: 6,
            },
            &state,
            250,
        ),
        Ok(())
    );
    assert_eq!(
        check_package_origin(
            PackageOrigin::Repository {
                channel: Channel::Development,
                sequence: 6,
            },
            &state,
            250,
        ),
        Err(PackageError::ChannelMismatch)
    );
    assert_eq!(
        check_package_origin(
            PackageOrigin::Repository {
                channel: Channel::Stable,
                sequence: 5,
            },
            &state,
            250,
        ),
        Err(PackageError::RepositoryInconsistent)
    );
    assert_eq!(
        state.ensure_usable(300),
        Err(PackageError::RepositoryExpired)
    );
    assert_eq!(
        check_package_origin(
            PackageOrigin::Repository {
                channel: Channel::Stable,
                sequence: 6,
            },
            &state,
            300,
        ),
        Err(PackageError::RepositoryExpired)
    );
    assert_eq!(
        check_package_origin(PackageOrigin::LocalFile, &state, 300),
        Ok(())
    );

    let mut empty_store = TrustStore::new();
    let mut fresh = RepositoryState::new(Channel::Stable);
    let error = accept_signed_metadata(&mut empty_store, b"bad", 100, &mut fresh).unwrap_err();
    assert!(matches!(
        error,
        PackageError::Format(FormatError::TooSmall | FormatError::BadMagic)
    ));
    assert_eq!(fresh.accepted_sequence(), None);
}

#[test]
fn user_scope_requires_owner_and_admin_approval_is_separate() {
    let mut db = PackageDatabase::new();
    let mut fs = TestFs::default();
    let mut manifest = PackageManifest::new(
        id("org.nova.notes"),
        ver("1.0.0"),
        PackageScope::User,
        user("alice"),
    );
    add_file(&mut manifest, "app", b"x", 0o644);
    install_package(
        &mut db,
        &mut fs,
        manifest,
        &payload_from(&[("app", b"x")]),
        Permissions::NONE,
        false,
        false,
        1,
    )
    .unwrap();
    let key = PackageKey::user(id("org.nova.notes"), user("alice"));
    assert!(db.find(key).is_some());
    assert!(fs.file_exists("/users/alice/apps/org.nova.notes/1.0.0/app"));
    assert!(!db.has_previous(key));
    assert_eq!(
        rollback_package(&mut db, &fs, key, 2),
        Err(PackageError::NoPreviousVersion)
    );
}

#[test]
fn database_capacity_and_history_ring_are_bounded() {
    let mut db = PackageDatabase::new();
    let mut fs = TestFs::default();
    for index in 0..12u32 {
        let name = {
            use std::format;
            format!("org.nova.p{index}")
        };
        let manifest = system_manifest(&name, "1.0.0");
        let _ = install_package(
            &mut db,
            &mut fs,
            manifest,
            &payload_from(&[]),
            Permissions::NONE,
            false,
            true,
            index as u64,
        );
    }
    assert!(db.len() <= 8);
    assert!(db.history_len() <= 32);
    let mut catalog = Catalog::new();
    for index in 0..20u32 {
        let name = {
            use std::format;
            format!("org.nova.c{index}")
        };
        if catalog.add(system_manifest(&name, "1.0.0")).is_err() {
            break;
        }
    }
    assert_eq!(catalog.len(), 16);
}
