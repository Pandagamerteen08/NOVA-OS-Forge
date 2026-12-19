use std::format;
use std::string::String;

use crate::migrate::{MigrationRunner, MigrationStep};
use crate::model::{KeyName, Layer, List, Scalar, Section, Text, Value};
use crate::schema::{
    SCHEMA, SCHEMA_VERSION, SecretReference, default_value, is_secret_key, key_spec,
    validate_key_registered, validate_value,
};
use crate::store::{MAX_ENTRIES, SettingsStore};
use crate::toml_io::{export_toml, import_toml};
use crate::{MAX_IMPORT_ENTRIES, MAX_TOML_BYTES, SettingsError};

fn text(value: &str) -> Value {
    Value::Text(Text::new(value).expect("valid text"))
}

fn integer(value: i64) -> Value {
    Value::Integer(value)
}

fn list(items: &[&str]) -> Value {
    let mut output = List::empty();
    for item in items {
        output
            .push(Scalar::Text(Text::new(item).expect("valid list text")))
            .expect("list item");
    }
    Value::List(output)
}

#[test]
fn defaults_cover_privacy_and_diagnostics_policy() {
    let store = SettingsStore::new();
    assert_eq!(store.schema_version(), SCHEMA_VERSION);
    assert_eq!(store.revision(), 0);
    assert!(store.is_empty());
    assert!(!store.is_read_only());
    assert_eq!(
        store.get("privacy.telemetry_crash").unwrap(),
        Value::Bool(false)
    );
    assert_eq!(
        store.get("privacy.telemetry_hardware").unwrap(),
        Value::Bool(false)
    );
    assert_eq!(
        store.get("privacy.telemetry_usage").unwrap(),
        Value::Bool(false)
    );
    assert_eq!(
        store.get("privacy.telemetry_update").unwrap(),
        Value::Bool(false)
    );
    assert_eq!(
        store.get("privacy.diagnostics_enabled").unwrap(),
        Value::Bool(false)
    );
    assert_eq!(
        store.get("privacy.diagnostics_retention_days").unwrap(),
        integer(7)
    );
    assert_eq!(
        store.get("privacy.diagnostics_location").unwrap(),
        text("system")
    );
    assert_eq!(
        store.get("privacy.diagnostics_path").unwrap(),
        text("/system/diagnostics")
    );
    assert_eq!(
        store.get("diagnostics.runtime_log_level").unwrap(),
        text("Info")
    );
    assert_eq!(
        store.get("privacy.export_requires_confirmation").unwrap(),
        Value::Bool(true)
    );
    assert_eq!(
        store.get("privacy.update_check_metadata_only").unwrap(),
        Value::Bool(true)
    );
    assert_eq!(
        store.get("audio.startup_sound").unwrap(),
        Value::Bool(false)
    );
    assert_eq!(
        store.get("audio.startup_sound_volume").unwrap(),
        integer(40)
    );
    assert_eq!(store.get("display.text_scale").unwrap(), integer(100));
    assert_eq!(store.get("display.scale").unwrap(), integer(100));
    assert_eq!(store.get("locale.language").unwrap(), text("en"));
    assert_eq!(store.get("locale.region").unwrap(), text("US"));
    assert_eq!(store.get("input.layout").unwrap(), text("us"));
    assert_eq!(store.get("updates.channel").unwrap(), text("stable"));
    assert_eq!(store.get("updates.policy").unwrap(), text("notify"));
    assert_eq!(
        store.get("storage.removable_policy").unwrap(),
        text("user-action")
    );
    assert_eq!(
        store.get("audio.startup_sound").unwrap(),
        Value::Bool(false)
    );
}

#[test]
fn every_schema_default_is_valid_and_has_spec() {
    for spec in SCHEMA {
        assert_eq!(
            KeyName::new(spec.key).expect("schema key").as_str(),
            spec.key
        );
        assert_eq!(key_spec(spec.key).unwrap().key, spec.key);
        let default = default_value(spec.key).expect("default");
        validate_value(spec.key, &default).expect("schema defaults validate");
    }
}

#[test]
fn app_defaults_are_denied_and_registered() {
    let store = SettingsStore::new();
    let key = "apps.org.example.network";
    assert_eq!(store.get(key).unwrap(), Value::Bool(false));
    assert_eq!(default_value(key).unwrap(), Value::Bool(false));
    assert_eq!(
        validate_key_registered("apps.org.example.internet")
            .unwrap()
            .as_str(),
        "apps.org.example.internet"
    );
    assert_eq!(
        validate_key_registered("apps.bad.network").unwrap_err(),
        SettingsError::UnknownKey
    );
    assert_eq!(
        validate_key_registered("apps.org.example.unknown").unwrap_err(),
        SettingsError::UnknownKey
    );
}

#[test]
fn layers_apply_in_documented_order_with_sources() {
    let mut store = SettingsStore::new();
    assert_eq!(
        store.get_with_source("display.scale").unwrap(),
        (integer(100), Layer::Default)
    );
    store
        .set(Layer::SystemPolicy, "display.scale", integer(125), true)
        .unwrap();
    assert_eq!(
        store.get_with_source("display.scale").unwrap(),
        (integer(125), Layer::SystemPolicy)
    );
    store
        .set(Layer::User, "display.scale", integer(150), false)
        .unwrap();
    assert_eq!(
        store.get_with_source("display.scale").unwrap(),
        (integer(150), Layer::User)
    );
    store
        .set(Layer::AppOverride, "display.scale", integer(175), false)
        .unwrap();
    assert_eq!(
        store.get_with_source("display.scale").unwrap(),
        (integer(175), Layer::AppOverride)
    );
    assert_eq!(store.len(), 3);
    assert_eq!(store.revision(), 3);
    assert!(store.snapshot().entry_count() >= 3);
}

#[test]
fn validation_rejects_bad_keys_values_and_secrets() {
    let mut store = SettingsStore::new();
    assert_eq!(
        store
            .set(Layer::User, "display.scale", integer(250), false)
            .unwrap_err(),
        SettingsError::InvalidValue
    );
    assert_eq!(
        store
            .set(Layer::User, "display.scale", Value::Bool(true), false)
            .unwrap_err(),
        SettingsError::InvalidValue
    );
    assert_eq!(
        store
            .set(Layer::User, "missing.option", Value::Bool(true), false)
            .unwrap_err(),
        SettingsError::UnknownKey
    );
    assert_eq!(
        store
            .set(Layer::User, "accounts.password", text("secret"), false)
            .unwrap_err(),
        SettingsError::SecretRejected
    );
    assert_eq!(
        store
            .set(
                Layer::User,
                "apps.org.example.api_key",
                Value::Bool(true),
                false
            )
            .unwrap_err(),
        SettingsError::SecretRejected
    );
    assert!(is_secret_key("accounts.password"));
    assert!(is_secret_key("recovery.pin"));
    assert!(is_secret_key("apps.org.example.token"));
    assert!(!is_secret_key("display.scale"));
    assert_eq!(
        store
            .set(Layer::SystemPolicy, "display.scale", integer(120), false)
            .unwrap_err(),
        SettingsError::Permission
    );
    assert_eq!(
        store
            .set(Layer::Default, "display.scale", integer(120), true)
            .unwrap_err(),
        SettingsError::InvalidLayer
    );
    assert_eq!(
        store
            .set(
                Layer::User,
                "network.hostname",
                text("00:11:22:33:44:55"),
                false
            )
            .unwrap_err(),
        SettingsError::InvalidValue
    );
    assert_eq!(
        store
            .set(
                Layer::User,
                "privacy.diagnostics_path",
                text("/tmp/../etc"),
                false
            )
            .unwrap_err(),
        SettingsError::InvalidValue
    );
    let reference = SecretReference::new("accounts.owner.password", "accounts").unwrap();
    assert!(!reference.key_id_text().is_empty());
    assert_eq!(
        SecretReference::new("", "accounts").unwrap_err(),
        SettingsError::InvalidValue
    );
    assert!(store.is_empty());
}

#[test]
fn cross_setting_rules_are_atomic() {
    let mut store = SettingsStore::new();
    // Passwordless and sign-in-required cannot both be true.
    assert_eq!(
        store
            .set(
                Layer::User,
                "accounts.passwordless_single",
                Value::Bool(true),
                false
            )
            .unwrap_err(),
        SettingsError::InvalidValue
    );
    assert!(matches!(
        store.get("accounts.passwordless_single").unwrap(),
        Value::Bool(false)
    ));

    // Static network needs an IPv4 address first.
    assert_eq!(
        store
            .set(Layer::User, "network.mode", text("static"), false)
            .unwrap_err(),
        SettingsError::InvalidValue
    );
    store
        .set(
            Layer::User,
            "network.static_ip",
            text("192.168.1.20"),
            false,
        )
        .unwrap();
    store
        .set(Layer::User, "network.mode", text("static"), false)
        .unwrap();
    assert_eq!(store.get("network.mode").unwrap(), text("static"));
    assert_eq!(
        store
            .set(Layer::User, "network.mode", text("dhcp"), false)
            .unwrap(),
        ()
    );
    assert_eq!(
        store.get("network.static_ip").unwrap(),
        text("192.168.1.20")
    );

    // Update-check metadata privacy invariant cannot be turned off.
    assert_eq!(
        store
            .set(
                Layer::User,
                "privacy.update_check_metadata_only",
                Value::Bool(false),
                false
            )
            .unwrap_err(),
        SettingsError::InvalidValue
    );
    // Valid list updates round trip.
    store
        .set(
            Layer::User,
            "network.dns",
            list(&["1.1.1.1", "8.8.8.8"]),
            false,
        )
        .unwrap();
    assert_eq!(
        store.get("network.dns").unwrap(),
        list(&["1.1.1.1", "8.8.8.8"])
    );
}

#[test]
fn admin_locks_pin_system_policy_and_block_lower_overrides() {
    let mut store = SettingsStore::new();
    store
        .set(Layer::User, "display.scale", integer(125), false)
        .unwrap();
    assert_eq!(
        store
            .lock(false, "display.scale", "Managed by site")
            .unwrap_err(),
        SettingsError::Permission
    );
    assert_eq!(
        store.lock(true, "display.scale", "").unwrap_err(),
        SettingsError::InvalidValue
    );
    store
        .lock(true, "display.scale", "Managed by site")
        .unwrap();
    assert!(store.is_locked("display.scale").unwrap());
    assert_eq!(
        store
            .lock_reason("display.scale")
            .unwrap()
            .unwrap()
            .as_str(),
        "Managed by site"
    );
    assert_eq!(
        store.get_with_source("display.scale").unwrap(),
        (integer(125), Layer::SystemPolicy)
    );
    assert_eq!(
        store
            .set(Layer::User, "display.scale", integer(150), false)
            .unwrap_err(),
        SettingsError::Locked
    );
    assert_eq!(
        store
            .set(Layer::AppOverride, "display.scale", integer(150), false)
            .unwrap_err(),
        SettingsError::Locked
    );
    // System policy layer itself can still be changed by an admin while locked.
    store
        .set(Layer::SystemPolicy, "display.scale", integer(130), true)
        .unwrap();
    assert_eq!(store.get("display.scale").unwrap(), integer(130));
    assert_eq!(
        store
            .remove(Layer::SystemPolicy, "display.scale", true)
            .unwrap_err(),
        SettingsError::Locked
    );
    assert_eq!(
        store
            .reset_entry(Layer::SystemPolicy, "display.scale", true)
            .unwrap_err(),
        SettingsError::Locked
    );
    assert_eq!(
        store
            .reset_section(Layer::SystemPolicy, Section::Display, true)
            .unwrap_err(),
        SettingsError::Locked
    );
    store.unlock(true, "display.scale").unwrap();
    assert!(!store.is_locked("display.scale").unwrap());
    store
        .set(Layer::User, "display.scale", integer(140), false)
        .unwrap();
    assert_eq!(store.get("display.scale").unwrap(), integer(140));
    assert_eq!(
        store.unlock(false, "display.scale").unwrap_err(),
        SettingsError::Permission
    );
}

#[test]
fn preview_apply_revert_and_stale_tokens_are_transactional() {
    let mut store = SettingsStore::new();
    let mut draft = store.begin_draft().unwrap();
    draft
        .set(Layer::User, "display.scale", integer(125), false)
        .unwrap();
    draft
        .set(Layer::User, "startup.motion", text("reduced"), false)
        .unwrap();
    draft
        .set(
            Layer::AppOverride,
            "apps.org.example.network",
            Value::Bool(true),
            false,
        )
        .unwrap();
    assert_eq!(draft.base_revision(), 0);
    assert_eq!(draft.get("display.scale").unwrap(), integer(125));
    let preview = store.preview(&draft).unwrap();
    assert_eq!(preview.base_revision, 0);
    assert_eq!(preview.token, 1);
    assert!(preview.changed_count >= 3);
    assert!(preview.restart_required);
    let mut saw_scale = false;
    for key in &preview.changed_keys[..preview.changed_keys_len as usize] {
        if key.as_str() == "display.scale" {
            saw_scale = true;
        }
    }
    assert!(saw_scale);
    let report = store.apply_draft(draft, preview).unwrap();
    assert_eq!(report.changed_count, preview.changed_count);
    assert!(report.restart_required);
    assert_eq!(store.revision(), 1);
    assert_eq!(store.get("display.scale").unwrap(), integer(125));
    assert_eq!(store.get("startup.motion").unwrap(), text("reduced"));
    assert_eq!(
        store.get("apps.org.example.network").unwrap(),
        Value::Bool(true)
    );

    // A second preview token from the same base cannot be applied twice.
    let mut second = store.begin_draft().unwrap();
    second
        .set(Layer::User, "display.text_scale", integer(125), false)
        .unwrap();
    let second_preview = store.preview(&second).unwrap();
    store
        .set(Layer::User, "display.accent", text("teal"), false)
        .unwrap();
    assert_eq!(
        store.apply_draft(second, second_preview).unwrap_err(),
        SettingsError::Stale
    );
    assert_eq!(store.get("display.text_scale").unwrap(), integer(100));

    // A failed draft change never mutates the committed store.
    let before = store.clone();
    let mut bad = store.begin_draft().unwrap();
    assert!(
        bad.set(Layer::User, "display.scale", integer(999), false)
            .is_err()
    );
    assert_eq!(store.get("display.scale").unwrap(), integer(125));
    assert_eq!(store.len(), before.len());

    // Revert by restoring the snapshot returned from apply.
    store.restore_snapshot(true, &report.previous).unwrap();
    assert_eq!(store.get("display.scale").unwrap(), integer(100));
    assert_eq!(store.get("startup.motion").unwrap(), text("full"));
    assert_eq!(report.previous.schema_version(), SCHEMA_VERSION);
}

#[test]
fn preview_counts_dynamic_keys_once_even_in_multiple_layers() {
    let store = SettingsStore::new();
    let mut draft = store.begin_draft().unwrap();
    draft
        .set(
            Layer::User,
            "apps.org.example.network",
            Value::Bool(true),
            false,
        )
        .unwrap();
    draft
        .set(
            Layer::AppOverride,
            "apps.org.example.network",
            Value::Bool(false),
            false,
        )
        .unwrap();
    let preview = store.preview(&draft).unwrap();
    assert_eq!(preview.changed_count, 1);
    assert_eq!(preview.changed_keys_len, 1);
}

#[test]
fn reset_scopes_return_backups_and_restore_cleanly() {
    let mut store = SettingsStore::new();
    store
        .set(Layer::User, "display.scale", integer(125), false)
        .unwrap();
    store
        .set(Layer::User, "display.theme", text("high-contrast"), false)
        .unwrap();
    store
        .set(Layer::User, "audio.volume", integer(70), false)
        .unwrap();
    store
        .set(Layer::SystemPolicy, "audio.muted", Value::Bool(true), true)
        .unwrap();
    store
        .set(Layer::AppOverride, "display.scale", integer(150), false)
        .unwrap();

    let before = store.snapshot();
    let reset = store
        .reset_section(Layer::User, Section::Display, false)
        .unwrap();
    assert_eq!(reset.removed, 2);
    assert_eq!(store.get("display.scale").unwrap(), integer(150));
    assert_eq!(store.get("display.theme").unwrap(), text("dark"));
    assert_eq!(store.get("audio.volume").unwrap(), integer(70));
    store.restore_snapshot(true, &reset.backup).unwrap();
    assert_eq!(store.get("display.theme").unwrap(), text("high-contrast"));

    let app_reset = store.reset_app_overrides().unwrap();
    assert_eq!(app_reset.removed, 1);
    assert_eq!(store.get("display.scale").unwrap(), integer(125));
    store.restore_snapshot(true, &app_reset.backup).unwrap();
    assert_eq!(store.get("display.scale").unwrap(), integer(150));

    let user_reset = store.reset_user_profile().unwrap();
    assert_eq!(user_reset.removed, 4);
    assert_eq!(store.get("display.scale").unwrap(), integer(100));
    assert_eq!(store.get("audio.muted").unwrap(), Value::Bool(true));
    store.restore_snapshot(true, &user_reset.backup).unwrap();
    assert_eq!(store.get("display.scale").unwrap(), integer(150));

    assert_eq!(
        store.restore_snapshot(false, &before).unwrap_err(),
        SettingsError::Permission
    );
    assert_eq!(
        store.reset_all(false).unwrap_err(),
        SettingsError::Permission
    );
    let all = store.reset_all(true).unwrap();
    assert_eq!(all.removed, 5);
    assert!(store.is_empty());
    assert_eq!(store.get("display.scale").unwrap(), integer(100));
    assert_eq!(store.restore_snapshot(true, &all.backup).unwrap(), ());
    assert_eq!(store.get("display.scale").unwrap(), integer(150));
}

#[test]
fn reset_entry_works_and_missing_removal_is_noop() {
    let mut store = SettingsStore::new();
    assert!(!store.remove(Layer::User, "display.scale", false).unwrap());
    store
        .set(Layer::User, "display.scale", integer(120), false)
        .unwrap();
    let revision = store.revision();
    assert!(store.remove(Layer::User, "display.scale", false).unwrap());
    assert_eq!(store.revision(), revision + 1);
    assert_eq!(store.get("display.scale").unwrap(), integer(100));

    store
        .set(Layer::SystemPolicy, "display.scale", integer(130), true)
        .unwrap();
    let report = store
        .reset_entry(Layer::SystemPolicy, "display.scale", true)
        .unwrap();
    assert_eq!(report.removed, 1);
    assert_eq!(report.backup.entry_count(), 1);
    assert_eq!(store.get("display.scale").unwrap(), integer(100));
}

#[test]
fn toml_export_and_import_round_trip_all_layers() {
    let mut store = SettingsStore::new();
    store
        .set(Layer::SystemPolicy, "display.scale", integer(125), true)
        .unwrap();
    store
        .set(Layer::User, "display.scale", integer(150), false)
        .unwrap();
    store
        .set(Layer::User, "audio.device", text("a\"b\\c"), false)
        .unwrap();
    store
        .set(
            Layer::User,
            "network.dns",
            list(&["1.1.1.1", "8.8.8.8"]),
            false,
        )
        .unwrap();
    store
        .set(
            Layer::User,
            "privacy.diagnostics_enabled",
            Value::Bool(true),
            false,
        )
        .unwrap();
    store
        .set(
            Layer::AppOverride,
            "apps.org.example.network",
            Value::Bool(true),
            false,
        )
        .unwrap();
    store
        .lock(true, "audio.volume", "Keep quiet in lab")
        .unwrap();
    store
        .preserve_unknown_key("future.option", Value::Bool(true))
        .unwrap();
    store
        .preserve_unknown_key("future.list", list(&["x", "y"]))
        .unwrap();

    let mut buffer = [0u8; MAX_TOML_BYTES];
    let length = export_toml(&store, &mut buffer).unwrap();
    assert!(length > 0);
    let exported = core::str::from_utf8(&buffer[..length]).unwrap();
    assert!(exported.contains("[system]"));
    assert!(exported.contains("[user]"));
    assert!(exported.contains("[app]"));
    assert!(exported.contains("[locks]"));
    assert!(exported.contains("[unknown]"));
    assert!(exported.contains("\"audio.device\" = \"a\\\"b\\\\c\""));

    let mut imported = SettingsStore::new();
    let report = import_toml(&mut imported, exported, true).unwrap();
    assert_eq!(report.applied, 10);
    assert_eq!(
        imported.get_with_source("display.scale").unwrap().0,
        integer(150)
    );
    assert_eq!(
        imported.get_with_source("display.scale").unwrap().1,
        Layer::User
    );
    assert_eq!(
        imported
            .get_with_source("privacy.diagnostics_retention_days")
            .unwrap()
            .0,
        integer(7)
    );
    assert_eq!(imported.get("audio.device").unwrap(), text("a\"b\\c"));
    assert_eq!(
        imported.get("network.dns").unwrap(),
        list(&["1.1.1.1", "8.8.8.8"])
    );
    assert_eq!(
        imported.get("privacy.diagnostics_enabled").unwrap(),
        Value::Bool(true)
    );
    assert_eq!(
        imported.get("apps.org.example.network").unwrap(),
        Value::Bool(true)
    );
    assert_eq!(
        imported
            .lock_reason("audio.volume")
            .unwrap()
            .unwrap()
            .as_str(),
        "Keep quiet in lab"
    );
    assert_eq!(
        imported.get("system.unknown_missing").unwrap_err(),
        SettingsError::UnknownKey
    );
    assert_eq!(
        imported.preserved_unknown("future.option").unwrap(),
        Some(Value::Bool(true))
    );
    assert_eq!(
        imported.preserved_unknown("future.list").unwrap(),
        Some(list(&["x", "y"]))
    );
}

#[test]
fn toml_empty_export_is_zero_bytes_and_small_buffers_are_reported() {
    let store = SettingsStore::new();
    let mut empty = [];
    assert_eq!(export_toml(&store, &mut empty).unwrap(), 0);

    let mut store = store;
    store
        .set(Layer::User, "display.scale", integer(120), false)
        .unwrap();
    let mut tiny = [0u8; 8];
    assert_eq!(
        export_toml(&store, &mut tiny).unwrap_err(),
        SettingsError::BufferTooSmall
    );
    let mut exact = [0u8; 128];
    let len = export_toml(&store, &mut exact).unwrap();
    let exact_slice = &mut exact[..len];
    let exported = core::str::from_utf8(exact_slice).unwrap();
    let mut copy = SettingsStore::new();
    import_toml(&mut copy, exported, true).unwrap();
    assert_eq!(copy.get("display.scale").unwrap(), integer(120));
}

#[test]
fn toml_rejects_malformed_and_dangerous_input_without_changes() {
    let bad_documents = [
        "display.scale = 125\n",
        "[bogus]\ndisplay.scale = 125\n",
        "[user]\ndisplay.scale\n",
        "[user]\ndisplay.scale = \n",
        "[user]\ndisplay.scale = 125.5\n",
        "[user]\naudio.device = unquoted\n",
        "[user]\ndisplay.scale = 125 extra\n",
        "[user]\nnetwork.dns = [\"1.1.1.1\",]\n",
        "[user]\naudio.device = \"unterminated\n",
        "[user]\naudio.device = \"bad\\qescape\"\n",
        "[user]\ndisplay.scale = 125\ndisplay.scale = 130\n",
        "[user]\naccounts.password = \"secret\"\n",
        "[user]\napps.org.example.api_key = true\n",
        "[locks]\nstartup.mode = unquoted\n",
        "[unknown]\ndisplay.scale = 1\n",
        "[user]\nunknown.key = true\n",
    ];
    for document in bad_documents {
        let mut store = SettingsStore::new();
        store
            .set(Layer::User, "display.scale", integer(110), false)
            .unwrap();
        let before = store.snapshot();
        let result = import_toml(&mut store, document, true);
        assert!(result.is_err(), "document should fail: {document}");
        assert_eq!(store.snapshot(), before, "store changed for: {document}");
    }

    // Permission failures are transactional too.
    let mut store = SettingsStore::new();
    let before = store.snapshot();
    assert_eq!(
        import_toml(&mut store, "[system]\ndisplay.scale = 130\n", false).unwrap_err(),
        SettingsError::Permission
    );
    assert_eq!(
        import_toml(
            &mut store,
            "[locks]\n\"audio.volume\" = \"policy\"\n",
            false
        )
        .unwrap_err(),
        SettingsError::Permission
    );
    assert_eq!(store.snapshot(), before);

    // A valid line followed by a bad line leaves the store unchanged.
    let mut store = SettingsStore::new();
    let before = store.snapshot();
    assert_eq!(
        import_toml(
            &mut store,
            "[user]\ndisplay.scale = 120\n[user]\ndisplay.scale = 130\n",
            false
        )
        .unwrap_err(),
        SettingsError::DuplicateKey
    );
    assert_eq!(store.snapshot(), before);

    // Validation failures after syntax parsing also roll back.
    assert!(import_toml(&mut store, "[user]\ndisplay.scale = 500\n", false).is_err());
    assert!(store.is_empty());
    assert_eq!(store.get("display.scale").unwrap(), integer(100));
}

#[test]
fn toml_enforces_size_and_entry_limits() {
    let mut store = SettingsStore::new();
    let oversized = " ".repeat(MAX_TOML_BYTES + 1);
    assert_eq!(
        import_toml(&mut store, &oversized, false).unwrap_err(),
        SettingsError::Capacity
    );
    assert_eq!(
        import_toml(&mut store, "[user]\ndisplay.scale = 120\n\0", false).unwrap_err(),
        SettingsError::ParseError
    );

    // Build distinct valid dynamic app keys until the entry cap is hit.
    let mut many = String::new();
    many.push_str("[user]\n");
    let mut index = 0u16;
    while many.len() + 40 < MAX_TOML_BYTES && index <= MAX_IMPORT_ENTRIES as u16 + 2 {
        // Use unique app ids with bounded numeric suffixes.
        let line = format!("apps.app{index}.example.network = true\n");
        if many.len() + line.len() > MAX_TOML_BYTES {
            break;
        }
        many.push_str(&line);
        index += 1;
    }
    assert!(index as usize > MAX_IMPORT_ENTRIES);
    assert_eq!(
        import_toml(&mut store, &many, false).unwrap_err(),
        SettingsError::Capacity
    );
}

#[test]
fn toml_export_buffer_capacity_is_enforced() {
    let mut store = SettingsStore::new();
    let long = "a".repeat(64);
    store
        .set(Layer::User, "audio.device", text(&long), false)
        .unwrap();
    let mut exact = [0u8; 256];
    let length = export_toml(&store, &mut exact).unwrap();
    let exported = core::str::from_utf8(&exact[..length]).unwrap();
    let mut copy = SettingsStore::new();
    import_toml(&mut copy, exported, true).unwrap();
    assert_eq!(copy.get("audio.device").unwrap(), text(&long));
    let mut too_small = [0u8; 4];
    assert_eq!(
        export_toml(&store, &mut too_small).unwrap_err(),
        SettingsError::BufferTooSmall
    );
}

#[test]
fn migration_runner_is_idempotent_and_preserves_unknowns() {
    fn v1_to_v2(store: &mut SettingsStore) -> Result<(), SettingsError> {
        store.set(Layer::User, "startup.motion", text("reduced"), false)?;
        Ok(())
    }
    fn v2_to_v3(store: &mut SettingsStore) -> Result<(), SettingsError> {
        store.set(Layer::User, "display.scale", integer(125), false)?;
        Ok(())
    }
    let steps = [
        MigrationStep::new(1, 2, v1_to_v2),
        MigrationStep::new(2, 3, v2_to_v3),
    ];
    let runner = MigrationRunner::new(&steps);
    let mut store = SettingsStore::new();
    store
        .set(
            Layer::User,
            "privacy.diagnostics_retention_days",
            integer(14),
            false,
        )
        .unwrap();
    store
        .preserve_unknown_key("future.option", Value::Bool(true))
        .unwrap();
    assert_eq!(runner.pending_steps(&store, 3).unwrap(), 2);
    let revision_before = store.revision();
    let report = runner.run(&mut store, true, 3).unwrap();
    assert_eq!(report.from_version, 1);
    assert_eq!(report.to_version, 3);
    assert_eq!(report.steps_applied, 2);
    assert!(!report.already_current);
    assert_eq!(report.snapshot.schema_version(), 1);
    assert_eq!(report.snapshot.unknown_count(), 1);
    assert_eq!(store.schema_version(), 3);
    assert_eq!(store.get("startup.motion").unwrap(), text("reduced"));
    assert_eq!(store.get("display.scale").unwrap(), integer(125));
    assert_eq!(
        store.get("privacy.diagnostics_retention_days").unwrap(),
        integer(14)
    );
    assert_eq!(
        store.preserved_unknown("future.option").unwrap(),
        Some(Value::Bool(true))
    );
    assert!(store.revision() > revision_before);

    // Second run is an idempotent no-op.
    let revision_after = store.revision();
    let second = runner.run(&mut store, true, 3).unwrap();
    assert!(second.already_current);
    assert_eq!(second.steps_applied, 0);
    assert_eq!(second.from_version, 3);
    assert_eq!(second.to_version, 3);
    assert_eq!(store.revision(), revision_after);
    assert_eq!(runner.pending_steps(&store, 3).unwrap(), 0);
    assert_eq!(
        runner.run(&mut store, true, 2).unwrap_err(),
        SettingsError::MigrationPath
    );
    assert_eq!(
        runner.run(&mut store, false, 3).unwrap_err(),
        SettingsError::Permission
    );

    let mut current = SettingsStore::new();
    let current_report = runner.run_to_current(&mut current, true).unwrap();
    assert!(current_report.already_current);
    assert_eq!(current.schema_version(), SCHEMA_VERSION);
}

#[test]
fn migration_failure_restores_snapshot_and_enters_read_only() {
    fn v1_to_v2(store: &mut SettingsStore) -> Result<(), SettingsError> {
        store.set(Layer::User, "startup.motion", text("reduced"), false)?;
        Ok(())
    }
    fn v2_to_v3_fail(store: &mut SettingsStore) -> Result<(), SettingsError> {
        store.set(Layer::User, "display.scale", integer(130), false)?;
        Err(SettingsError::MigrationFailed)
    }
    let steps = [
        MigrationStep::new(1, 2, v1_to_v2),
        MigrationStep::new(2, 3, v2_to_v3_fail),
    ];
    let runner = MigrationRunner::new(&steps);
    let mut store = SettingsStore::new();
    store
        .set(Layer::User, "audio.volume", integer(55), false)
        .unwrap();
    let before = store.snapshot();
    assert_eq!(
        runner.run(&mut store, true, 3).unwrap_err(),
        SettingsError::MigrationFailed
    );
    assert!(store.is_read_only());
    assert_eq!(store.schema_version(), 1);
    assert_eq!(store.get("startup.motion").unwrap(), text("full"));
    assert_eq!(store.get("display.scale").unwrap(), integer(100));
    assert_eq!(store.get("audio.volume").unwrap(), integer(55));
    assert_eq!(store.snapshot().unknown_count(), before.unknown_count());
    assert_eq!(
        store
            .set(Layer::User, "display.scale", integer(110), false)
            .unwrap_err(),
        SettingsError::ReadOnly
    );
    assert_eq!(
        runner.run(&mut store, true, 3).unwrap_err(),
        SettingsError::ReadOnly
    );
    assert_eq!(
        store.clear_read_only(false, None).unwrap_err(),
        SettingsError::Permission
    );
    store.clear_read_only(true, None).unwrap();
    assert!(!store.is_read_only());
    assert_eq!(store.get("display.scale").unwrap(), integer(100));
}

#[test]
fn migration_path_errors_do_not_mark_store_read_only() {
    fn noop(_store: &mut SettingsStore) -> Result<(), SettingsError> {
        Ok(())
    }
    let steps = [MigrationStep::new(1, 3, noop)];
    let runner = MigrationRunner::new(&steps);
    let mut store = SettingsStore::new();
    assert_eq!(
        runner.run(&mut store, true, 3).unwrap_err(),
        SettingsError::MigrationPath
    );
    assert!(!store.is_read_only());
    assert_eq!(store.schema_version(), 1);

    let empty = MigrationRunner::new(&[]);
    assert_eq!(
        empty.run(&mut store, true, 2).unwrap_err(),
        SettingsError::MigrationPath
    );
    assert!(!store.is_read_only());
}

#[test]
fn migration_snapshot_restore_after_failure_uses_clear_snapshot() {
    fn fail(store: &mut SettingsStore) -> Result<(), SettingsError> {
        store.set(Layer::User, "display.scale", integer(140), false)?;
        Err(SettingsError::MigrationFailed)
    }
    let steps = [MigrationStep::new(1, 2, fail)];
    let runner = MigrationRunner::new(&steps);
    let mut store = SettingsStore::new();
    store
        .set(Layer::User, "display.scale", integer(120), false)
        .unwrap();
    let snapshot = store.snapshot();
    assert_eq!(
        runner.run(&mut store, true, 2).unwrap_err(),
        SettingsError::MigrationFailed
    );
    assert!(store.is_read_only());
    store.clear_read_only(true, Some(&snapshot)).unwrap();
    assert_eq!(store.get("display.scale").unwrap(), integer(120));
    assert_eq!(store.schema_version(), 1);
}

#[test]
fn capacity_limits_are_bounded() {
    let mut store = SettingsStore::new();
    let mut set_count = 0usize;
    // Fill user layer with distinct dynamic keys; each is a valid app key.
    let mut index = 0usize;
    while set_count < MAX_ENTRIES && index < 1000 {
        let line = format!("apps.app{index}.example.network");
        if validate_key_registered(&line).is_ok()
            && store
                .set(Layer::User, &line, Value::Bool(true), false)
                .is_ok()
        {
            set_count += 1;
        }
        index += 1;
    }
    assert_eq!(set_count, MAX_ENTRIES);
    let next = format!("apps.app{index}.example.internet");
    assert_eq!(
        store
            .set(Layer::User, &next, Value::Bool(true), false)
            .unwrap_err(),
        SettingsError::Capacity
    );
    assert_eq!(
        Text::new(&"x".repeat(crate::model::MAX_TEXT_BYTES + 1)).unwrap_err(),
        SettingsError::Capacity
    );
    assert_eq!(
        KeyName::new(&"a".repeat(crate::model::MAX_KEY_BYTES + 1)).unwrap_err(),
        SettingsError::InvalidKey
    );
}

#[test]
fn text_and_key_bounds_are_checked() {
    let key = KeyName::new("display.scale").unwrap();
    assert_eq!(key.len(), 13);
    assert_eq!(key.as_str(), "display.scale");
    assert!(!key.is_empty());
    assert_eq!(KeyName::new("").unwrap_err(), SettingsError::InvalidKey);
    assert_eq!(
        KeyName::new("Display.scale").unwrap_err(),
        SettingsError::InvalidKey
    );
    assert_eq!(
        KeyName::new("display..scale").unwrap_err(),
        SettingsError::InvalidKey
    );
    assert_eq!(
        KeyName::new(".display").unwrap_err(),
        SettingsError::InvalidKey
    );
    assert_eq!(
        KeyName::new("display.").unwrap_err(),
        SettingsError::InvalidKey
    );
    assert_eq!(
        Text::new("line\nbreak").unwrap_err(),
        SettingsError::InvalidValue
    );
    assert_eq!(
        Text::from_bytes(&[0xff, 0xfe]).unwrap_err(),
        SettingsError::InvalidValue
    );
    let empty = Text::new("").unwrap();
    assert!(empty.is_empty());
    assert_eq!(Text::new("abc").unwrap().len(), 3);
    let list_value = List::from_slice(&[Scalar::Text(Text::new("a").unwrap()), Scalar::Integer(1)]);
    assert_eq!(list_value.unwrap_err(), SettingsError::InvalidValue);
}
