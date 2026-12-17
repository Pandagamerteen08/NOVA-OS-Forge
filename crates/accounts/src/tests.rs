//! Host tests for account policy, real Argon2id hashing, lockout, roles,
//! elevation, recovery keys, guest wiping and audit redaction.

use std::format;
use std::string::String;
use std::vec::Vec;

use crate::password::{
    DEFAULT_PASSWORD_PARAMS, MIN_SALT_LEN, PasswordParams, PhcString, TEST_ONLY_LOW_COST_PARAMS,
    hash_secret, needs_rehash, validate_password, validate_pin, verify_secret,
};
use crate::recovery::{MAX_RECOVERY_KEY_LEN, RecoveryKey, RecoveryKeyError};
use crate::store::{
    AccountAuditAction, AccountError, ElevationScope, MAX_ACCOUNTS, MAX_AUDIT_EVENTS, SignInError,
    SignInPolicy,
};
use crate::{AccountId, AccountStore, Role, SCOPE_ACCOUNT_ADMIN, SCOPE_SECURITY, SCOPE_SERVICES};

const SALT_A: [u8; 16] = [0x11; 16];
const SALT_B: [u8; 16] = [0x22; 16];
const SALT_C: [u8; 16] = [0x33; 16];
const PASSWORD: &str = "quiet harbor breeze 47";
const PASSWORD_2: &str = "silver mountain lake 83";
const PASSWORD_3: &str = "golden forest trail 29";

fn store() -> AccountStore {
    AccountStore::with_params(TEST_ONLY_LOW_COST_PARAMS).expect("low-cost params")
}

fn owner_store() -> (AccountStore, AccountId) {
    let mut accounts = store();
    let owner = accounts
        .bootstrap_owner("Alice", "copper canyon river 19", &SALT_A, 10)
        .expect("owner");
    (accounts, owner)
}

#[test]
fn bootstrap_owner_and_role_permissions() {
    let mut accounts = store();
    assert_eq!(accounts.account_count(), 0);
    let owner = accounts
        .bootstrap_owner("Alice.Owner", "copper canyon river 19", &SALT_A, 10)
        .expect("owner");
    assert_eq!(accounts.account_count(), 1);
    let info = accounts.account_info(owner).expect("info");
    assert_eq!(info.role, Role::Owner);
    assert_eq!(info.username.as_str(), "alice.owner");
    assert!(info.enabled);
    assert!(!info.has_pin);
    assert!(!info.has_recovery_key);
    assert!(
        accounts
            .bootstrap_owner("Second", "quiet harbor breeze 47", &SALT_B, 20)
            .is_err()
    );
    assert_eq!(
        accounts
            .account_by_username("alice.owner")
            .expect("by name")
            .id,
        owner
    );
    let second_owner = accounts
        .create_account(owner, "Zed", PASSWORD, Role::Owner, &SALT_B, 30)
        .expect("owner can create another owner");
    assert_eq!(
        accounts.account_info(second_owner).unwrap().role,
        Role::Owner
    );

    let admin = accounts
        .create_account(owner, "Carol", PASSWORD_2, Role::Admin, &SALT_B, 40)
        .expect("admin");
    let bob = accounts
        .create_account(
            admin,
            "Bob.Standard",
            PASSWORD_3,
            Role::Standard,
            &SALT_C,
            50,
        )
        .expect("standard by admin");
    assert_eq!(accounts.account_info(admin).unwrap().role, Role::Admin);
    assert_eq!(accounts.account_info(bob).unwrap().role, Role::Standard);

    assert_eq!(
        accounts.create_account(admin, "Dave", PASSWORD, Role::Admin, &SALT_A, 60),
        Err(AccountError::PermissionDenied)
    );
    assert_eq!(
        accounts.create_account(admin, "Eve", PASSWORD, Role::Owner, &SALT_A, 60),
        Err(AccountError::PermissionDenied)
    );
    let guest = accounts
        .create_account(admin, "Guest.01", PASSWORD, Role::Guest, &SALT_A, 70)
        .expect("guest by admin");
    assert_eq!(accounts.account_info(guest).unwrap().role, Role::Guest);

    assert_eq!(
        accounts.create_account(bob, "Frank", PASSWORD, Role::Standard, &SALT_A, 80),
        Err(AccountError::PermissionDenied)
    );
    assert_eq!(
        accounts.create_account(owner, "bob.standard", PASSWORD, Role::Standard, &SALT_A, 90),
        Err(AccountError::DuplicateUsername)
    );
    assert_eq!(
        accounts.create_account(owner, "Bad Name", PASSWORD, Role::Standard, &SALT_A, 90),
        Err(AccountError::InvalidUsername)
    );
    assert_eq!(
        accounts.create_account(owner, "Frank", "short", Role::Standard, &SALT_A, 90),
        Err(AccountError::PasswordPolicy(
            crate::PasswordPolicyError::TooShort
        ))
    );
    assert_eq!(
        accounts.create_account(
            owner,
            "Frank",
            "frank is my password",
            Role::Standard,
            &SALT_A,
            90
        ),
        Err(AccountError::PasswordPolicy(
            crate::PasswordPolicyError::ContainsUsername
        ))
    );
    assert!(accounts.account_by_username("frank").is_none());
    assert_eq!(accounts.account_count(), 5);
}

#[test]
fn password_policy_and_hash_round_trip() {
    assert!(validate_password("short", "alice").is_err());
    assert!(validate_password("        ", "alice").is_err());
    assert!(validate_password("alice is here!", "alice").is_err());
    assert!(validate_password("Password123!", "alice").is_err());
    assert!(validate_password("aaaaaaaa", "alice").is_err());
    assert!(validate_password("12345678", "alice").is_err());
    assert!(validate_password("abcdefgh", "alice").is_err());
    assert!(validate_password("hgfedcba", "alice").is_err());
    assert!(validate_password("quiet harbor breeze 47", "alice").is_ok());
    assert!(validate_password("aB3!xY9@ passphrase", "alice").is_ok());
    let long = "a".repeat(257);
    assert!(validate_password(&long, "alice").is_err());

    assert!(validate_pin("123").is_err());
    assert!(validate_pin("123456789").is_err());
    assert!(validate_pin("12a4").is_err());
    assert!(validate_pin("1111").is_err());
    assert!(validate_pin("1234").is_err());
    assert!(validate_pin("4321").is_err());
    assert!(validate_pin("2580").is_err());
    assert!(validate_pin("4829").is_ok());
    assert!(validate_pin("593817").is_ok());

    let hash = hash_secret(PASSWORD, &SALT_A, &TEST_ONLY_LOW_COST_PARAMS).expect("hash");
    assert!(hash.as_str().starts_with("$argon2id$v=19$"));
    assert!(verify_secret(PASSWORD, &hash).expect("verify"));
    assert!(!verify_secret("quiet harbor breeze 48", &hash).expect("verify wrong"));
    let other_salt = hash_secret(PASSWORD, &SALT_B, &TEST_ONLY_LOW_COST_PARAMS).expect("hash 2");
    assert_ne!(hash.as_str(), other_salt.as_str());
    assert!(verify_secret(PASSWORD, &other_salt).expect("verify 2"));

    assert!(
        hash_secret(
            PASSWORD,
            &[0u8; MIN_SALT_LEN - 1],
            &TEST_ONLY_LOW_COST_PARAMS
        )
        .is_err()
    );
    assert!(hash_secret(PASSWORD, &[0u8; 65], &TEST_ONLY_LOW_COST_PARAMS).is_err());
    let bad_params = PasswordParams {
        m_kib: 1,
        t_cost: 1,
        p_cost: 1,
        output_len: 32,
    };
    assert_eq!(
        hash_secret(PASSWORD, &SALT_A, &bad_params),
        Err(AccountError::InvalidParams)
    );

    assert!(needs_rehash(&hash, &DEFAULT_PASSWORD_PARAMS).expect("rehash check"));
    assert!(!needs_rehash(&hash, &TEST_ONLY_LOW_COST_PARAMS).expect("same params"));

    let malformed = PhcString::parse("$argon2id$v=19$m=64,t=1,p=1$bad$bad").expect("ascii");
    assert_eq!(
        verify_secret(PASSWORD, &malformed),
        Err(AccountError::MalformedHash)
    );
    let wrong_algorithm =
        PhcString::parse("$argon2i$v=19$m=64,t=1,p=1$c2FsdHNhbHQ$aGFzaGhhc2g").expect("ascii");
    assert_eq!(
        verify_secret(PASSWORD, &wrong_algorithm),
        Err(AccountError::MalformedHash)
    );
    assert!(PhcString::parse("").is_err());
    assert!(format!("{:?}", hash).contains("redacted"));
    assert!(!format!("{:?}", hash).contains("argon2"));

    let refused = AccountStore::with_params(bad_params);
    assert_eq!(refused.err(), Some(AccountError::InvalidParams));
    let bad_policy = SignInPolicy {
        max_failed_attempts: 0,
        ..SignInPolicy::default()
    };
    assert_eq!(
        AccountStore::with_params_and_policy(TEST_ONLY_LOW_COST_PARAMS, bad_policy).err(),
        Some(AccountError::InvalidPolicy)
    );
}

#[test]
fn sign_in_lockout_delay_and_generic_errors() {
    let policy = SignInPolicy {
        max_failed_attempts: 4,
        lockout_seconds: 120,
        progressive_delay_ms: 250,
        max_delay_ms: 1_000,
        ..SignInPolicy::default()
    };
    let mut accounts =
        AccountStore::with_params_and_policy(TEST_ONLY_LOW_COST_PARAMS, policy).expect("store");
    let owner = accounts
        .bootstrap_owner("Alice", "copper canyon river 19", &SALT_A, 0)
        .expect("owner");
    let standard = accounts
        .create_account(owner, "Bob", PASSWORD, Role::Standard, &SALT_B, 1)
        .expect("standard");

    assert!(matches!(
        accounts.sign_in("missing", PASSWORD, 5),
        Err(SignInError::InvalidCredentials { delay_ms: 250 })
    ));
    let now = 100;
    let mut delays = Vec::new();
    for attempt in 0..3 {
        let result = accounts.sign_in("bob", "wrong password value", now + attempt * 10);
        match result {
            Err(SignInError::InvalidCredentials { delay_ms }) => delays.push(delay_ms),
            other => panic!("unexpected {other:?}"),
        }
    }
    assert_eq!(delays, std::vec![0, 250, 500]);
    match accounts.sign_in("bob", "wrong password value", 200) {
        Err(SignInError::LockedOut {
            retry_after_seconds: 120,
        }) => {}
        other => panic!("expected lockout, got {other:?}"),
    }
    match accounts.sign_in("bob", PASSWORD, 250) {
        Err(SignInError::LockedOut {
            retry_after_seconds: 70,
        }) => {}
        other => panic!("expected locked, got {other:?}"),
    }
    assert!(accounts.is_locked(standard, 250));
    assert_eq!(
        accounts.sign_in("bob", PASSWORD, 319),
        Err(SignInError::LockedOut {
            retry_after_seconds: 1
        })
    );
    let session = accounts.sign_in("bob", PASSWORD, 320).expect("unlocked");
    assert_eq!(session.account, standard);
    assert_eq!(session.role, Role::Standard);
    assert!(!accounts.is_locked(standard, 320));
    let info = accounts.account_info(standard).expect("info");
    assert_eq!(info.failed_attempts, 0);
    assert_eq!(info.last_login, Some(320));

    let guest = accounts
        .create_account(owner, "Guest", PASSWORD_2, Role::Guest, &SALT_C, 330)
        .expect("guest");
    accounts
        .unlock_account(owner, standard, 331)
        .expect("unlock");
    assert!(matches!(
        accounts.sign_in("guest", PASSWORD_2, 332),
        Ok(session) if session.is_guest()
    ));
    accounts
        .set_enabled(owner, guest, false, 340)
        .expect("disable");
    match accounts.sign_in("guest", PASSWORD_2, 341) {
        Err(SignInError::InvalidCredentials { .. }) => {}
        other => panic!("disabled must fail generically, got {other:?}"),
    }
    assert!(accounts.account_info(guest).unwrap().last_login.is_some());
    // The owner's record is unaffected by failed sign-in attempts.
    assert_eq!(
        accounts
            .sign_in("alice", "wrong password value", 400)
            .unwrap_err(),
        SignInError::InvalidCredentials { delay_ms: 0 }
    );
}

#[test]
fn idle_lock_password_change_and_pin_policy() {
    let (mut accounts, owner) = owner_store();
    let mut session = accounts
        .sign_in("alice", "copper canyon river 19", 100)
        .expect("sign-in");
    let policy = SignInPolicy {
        idle_lock_seconds: 60,
        ..SignInPolicy::default()
    };
    assert!(!session.lock_if_idle(159, &policy));
    assert!(session.lock_if_idle(160, &policy));
    assert!(session.is_locked());
    session.touch(200);
    assert!(session.is_locked());
    assert!(!session.can_access_other_user_home());

    assert_eq!(
        accounts.set_pin(owner, owner, Some("1234"), &SALT_B, 210),
        Err(AccountError::PasswordPolicy(
            crate::PasswordPolicyError::WeakPin
        ))
    );
    accounts
        .set_pin(owner, owner, Some("4829"), &SALT_B, 211)
        .expect("pin");
    assert!(accounts.account_info(owner).unwrap().has_pin);
    assert!(matches!(
        accounts.sign_in_pin(owner, "4829", 212),
        Ok(owner_session) if owner_session.role == Role::Owner
    ));
    let wrong = accounts.sign_in_pin(owner, "593817", 213);
    assert!(matches!(wrong, Err(SignInError::InvalidCredentials { .. })));
    accounts
        .set_pin(owner, owner, None, &SALT_B, 214)
        .expect("clear pin");
    assert!(!accounts.account_info(owner).unwrap().has_pin);
    assert!(matches!(
        accounts.sign_in_pin(owner, "4829", 215),
        Err(SignInError::InvalidCredentials { .. })
    ));

    let standard = accounts
        .create_account(owner, "Bob", PASSWORD, Role::Standard, &SALT_C, 220)
        .expect("standard");
    accounts
        .change_password(owner, standard, PASSWORD_2, &SALT_A, 221)
        .expect("owner changes standard password");
    assert!(accounts.sign_in("bob", PASSWORD, 222).is_err());
    assert!(accounts.sign_in("bob", PASSWORD_2, 222).is_ok());
    assert_eq!(
        accounts.change_password(owner, standard, "short", &SALT_A, 223),
        Err(AccountError::PasswordPolicy(
            crate::PasswordPolicyError::TooShort
        ))
    );
    // A standard user cannot change another account's password.
    assert_eq!(
        accounts.change_password(standard, owner, PASSWORD_3, &SALT_A, 224),
        Err(AccountError::PermissionDenied)
    );
    accounts
        .change_password(standard, standard, PASSWORD_3, &SALT_B, 226)
        .expect("self password change");
    assert!(accounts.sign_in("bob", PASSWORD_3, 227).is_ok());
}

#[test]
fn roles_last_owner_and_guest_wipe() {
    let (mut accounts, owner) = owner_store();
    let bob = accounts
        .create_account(owner, "Bob", PASSWORD, Role::Standard, &SALT_C, 20)
        .expect("bob");
    let guest = accounts
        .create_account(owner, "Guest", PASSWORD_2, Role::Guest, &SALT_B, 21)
        .expect("guest");

    assert_eq!(
        accounts.change_role(owner, owner, Role::Standard, 22),
        Err(AccountError::LastOwner)
    );
    assert_eq!(
        accounts.set_enabled(owner, owner, false, 22),
        Err(AccountError::SelfModificationNotAllowed)
    );
    assert_eq!(
        accounts.remove_account(owner, owner, 22),
        Err(AccountError::SelfModificationNotAllowed)
    );
    let admin = accounts
        .create_account(owner, "Carol", PASSWORD_3, Role::Admin, &SALT_C, 23)
        .expect("admin");
    assert_eq!(
        accounts.change_role(admin, owner, Role::Standard, 24),
        Err(AccountError::PermissionDenied)
    );
    assert_eq!(
        accounts.set_enabled(admin, owner, false, 24),
        Err(AccountError::PermissionDenied)
    );
    assert_eq!(
        accounts.remove_account(admin, owner, 24),
        Err(AccountError::PermissionDenied)
    );
    assert_eq!(
        accounts.change_role(admin, bob, Role::Admin, 25),
        Err(AccountError::PermissionDenied)
    );
    assert_eq!(accounts.change_role(admin, bob, Role::Guest, 25), Ok(()));
    assert_eq!(
        accounts.change_role(owner, admin, Role::Standard, 26),
        Ok(())
    );
    let admin2 = accounts
        .create_account(owner, "Dave", PASSWORD, Role::Admin, &SALT_A, 27)
        .expect("admin2");
    let owner2 = accounts
        .create_account(owner, "Eve", PASSWORD_2, Role::Owner, &SALT_B, 28)
        .expect("owner2");
    let removed_owner = accounts
        .remove_account(owner, owner2, 29)
        .expect("remove second owner");
    assert!(!removed_owner.wipe.wipe_home);
    assert_eq!(accounts.change_role(owner, bob, Role::Standard, 30), Ok(()));
    let removed_standard = accounts
        .remove_account(admin2, bob, 31)
        .expect("remove standard");
    assert!(!removed_standard.wipe.wipe_home);
    assert!(!removed_standard.wipe.wipe_temp);
    let session = accounts
        .sign_in("guest", PASSWORD_2, 32)
        .expect("guest sign-in");
    let wipe = accounts.guest_logout_wipe(session, 33).expect("wipe");
    assert!(wipe.wipe_home);
    assert!(wipe.wipe_temp);
    assert!(wipe.preserve_shared);
    assert_eq!(wipe.account, guest);
    let standard_session = accounts.sign_in("carol", PASSWORD_3, 34).expect("carol");
    assert_eq!(
        accounts.guest_logout_wipe(standard_session, 35),
        Err(AccountError::PermissionDenied)
    );
    let removed_guest = accounts
        .remove_account(owner, guest, 36)
        .expect("remove guest");
    assert!(removed_guest.wipe.wipe_home);
    assert!(removed_guest.wipe.wipe_temp);
    assert_eq!(accounts.account_info(guest), None);
}

#[test]
fn recovery_key_round_trip_and_password_reset() {
    let (mut accounts, owner) = owner_store();
    let key = RecoveryKey::from_entropy([0x5A; 32]);
    let text = key.as_str();
    assert_eq!(text.len(), MAX_RECOVERY_KEY_LEN);
    assert!(text.starts_with("NOVA-RK1-"));
    let parsed = RecoveryKey::parse(text).expect("parse");
    assert_eq!(parsed, key);
    let lower = text.to_ascii_lowercase();
    assert_eq!(RecoveryKey::parse(&lower).expect("lower parse"), key);
    assert_eq!(
        RecoveryKey::parse("NOVA-RK1-0000").unwrap_err(),
        RecoveryKeyError::InvalidFormat
    );
    let mut corrupted = text.as_bytes().to_vec();
    let last = corrupted.len() - 1;
    corrupted[last] = if corrupted[last] == b'A' { b'B' } else { b'A' };
    let corrupted = String::from_utf8(corrupted).expect("utf8");
    assert_eq!(
        RecoveryKey::parse(&corrupted).unwrap_err(),
        RecoveryKeyError::InvalidChecksum
    );
    assert!(format!("{key:?}").contains("redacted"));
    assert!(!format!("{key:?}").contains("NOVA-RK1"));

    accounts
        .set_recovery_key(owner, owner, &key, &SALT_B, 20)
        .expect("set recovery key");
    assert!(accounts.account_info(owner).unwrap().has_recovery_key);
    let other_key = RecoveryKey::from_entropy([0x5B; 32]);
    assert_eq!(
        accounts.reset_password_with_recovery_key(
            owner,
            &other_key,
            "new pass phrase 94",
            &SALT_C,
            21
        ),
        Err(AccountError::InvalidRecoveryKey)
    );
    assert_eq!(
        accounts.reset_password_with_recovery_key(owner, &key, "short", &SALT_C, 22),
        Err(AccountError::PasswordPolicy(
            crate::PasswordPolicyError::TooShort
        ))
    );
    // A rejected new password does not consume the recovery key.
    assert!(accounts.account_info(owner).unwrap().has_recovery_key);
    accounts
        .reset_password_with_recovery_key(owner, &key, "new pass phrase 94", &SALT_C, 23)
        .expect("recovery reset");
    assert!(!accounts.account_info(owner).unwrap().has_recovery_key);
    assert!(accounts.sign_in("alice", "new pass phrase 94", 24).is_ok());
    assert!(
        accounts
            .sign_in("alice", "copper canyon river 19", 25)
            .is_err()
    );
    assert_eq!(
        accounts.reset_password_with_recovery_key(owner, &key, "another pass 47", &SALT_A, 26),
        Err(AccountError::InvalidRecoveryKey)
    );
    let standard = accounts
        .create_account(owner, "Bob", PASSWORD, Role::Standard, &SALT_A, 27)
        .expect("bob");
    assert_eq!(
        accounts.set_recovery_key(standard, owner, &key, &SALT_B, 28),
        Err(AccountError::PermissionDenied)
    );
    accounts
        .set_recovery_key(owner, standard, &key, &SALT_B, 29)
        .expect("owner sets bob key");
    assert!(accounts.account_info(standard).unwrap().has_recovery_key);
}

#[test]
fn passwordless_policy_and_single_account() {
    let mut accounts = store();
    let default_policy = accounts.policy();
    assert!(default_policy.sign_in_required);
    assert!(!default_policy.passwordless_single_account);
    assert_eq!(
        accounts.sign_in_passwordless(&default_policy, 1),
        Err(SignInError::PasswordlessNotAllowed)
    );
    let owner = accounts
        .bootstrap_owner("Alice", "copper canyon river 19", &SALT_A, 2)
        .expect("owner");
    let opt_in = SignInPolicy {
        passwordless_single_account: true,
        ..SignInPolicy::default()
    };
    let session = accounts
        .sign_in_passwordless(&opt_in, 3)
        .expect("single account opt-in");
    assert_eq!(session.account, owner);
    let guest = accounts
        .create_account(owner, "Guest", PASSWORD, Role::Guest, &SALT_B, 4)
        .expect("guest");
    assert!(accounts.sign_in_passwordless(&opt_in, 5).is_ok());
    let standard = accounts
        .create_account(owner, "Bob", PASSWORD_2, Role::Standard, &SALT_C, 6)
        .expect("bob");
    assert_eq!(
        accounts.sign_in_passwordless(&opt_in, 7),
        Err(SignInError::PasswordlessUnavailable)
    );
    assert_eq!(
        accounts.sign_in_passwordless(&default_policy, 8),
        Err(SignInError::PasswordlessNotAllowed)
    );
    // Remove the extra standard and ensure the guest still does not count.
    accounts
        .remove_account(owner, standard, 9)
        .expect("remove bob");
    assert!(accounts.sign_in_passwordless(&opt_in, 10).is_ok());
    assert!(accounts.account_info(guest).unwrap().role.is_guest());
}

#[test]
fn elevation_grants_expire_and_revoke() {
    let (mut accounts, owner) = owner_store();
    let standard = accounts
        .create_account(owner, "Bob", PASSWORD, Role::Standard, &SALT_B, 20)
        .expect("bob");
    let admin = accounts
        .create_account(owner, "Carol", PASSWORD_2, Role::Admin, &SALT_C, 21)
        .expect("carol");
    assert_eq!(
        accounts.grant_elevation(standard, standard, SCOPE_ACCOUNT_ADMIN, 60, 30),
        Err(AccountError::PermissionDenied)
    );
    assert_eq!(
        accounts.grant_elevation(admin, standard, SCOPE_SECURITY, 60, 30),
        Err(AccountError::PermissionDenied)
    );
    assert_eq!(
        accounts.grant_elevation(owner, standard, "", 60, 30),
        Err(AccountError::InvalidScope)
    );
    assert_eq!(
        accounts.grant_elevation(owner, standard, "bad scope", 60, 30),
        Err(AccountError::InvalidScope)
    );
    assert!(ElevationScope::parse(SCOPE_SERVICES).is_ok());
    assert_eq!(
        accounts.grant_elevation(owner, standard, SCOPE_SERVICES, 0, 30),
        Err(AccountError::InvalidDuration)
    );
    assert_eq!(
        accounts.grant_elevation(owner, standard, SCOPE_SERVICES, 3_601, 30),
        Err(AccountError::InvalidDuration)
    );
    let grant = accounts
        .grant_elevation(owner, standard, SCOPE_ACCOUNT_ADMIN, 60, 100)
        .expect("grant");
    assert!(accounts.has_elevation(standard, SCOPE_ACCOUNT_ADMIN, 100));
    assert!(!accounts.has_elevation(standard, SCOPE_ACCOUNT_ADMIN, 160));
    assert!(!accounts.has_elevation(standard, SCOPE_SERVICES, 100));
    assert!(!accounts.has_elevation(admin, SCOPE_ACCOUNT_ADMIN, 100));
    assert_eq!(
        accounts.check_elevation(grant, standard, SCOPE_ACCOUNT_ADMIN, 159),
        Ok(())
    );
    assert_eq!(
        accounts.check_elevation(grant, standard, SCOPE_ACCOUNT_ADMIN, 160),
        Err(AccountError::ElevationExpired)
    );
    assert_eq!(
        accounts.check_elevation(grant, admin, SCOPE_ACCOUNT_ADMIN, 120),
        Err(AccountError::PermissionDenied)
    );
    assert_eq!(
        accounts.check_elevation(grant, standard, SCOPE_SERVICES, 120),
        Err(AccountError::PermissionDenied)
    );
    assert_eq!(
        accounts.check_elevation(999, standard, SCOPE_ACCOUNT_ADMIN, 120),
        Err(AccountError::ElevationNotFound)
    );
    assert_eq!(
        accounts.revoke_elevation(admin, grant, 125),
        Err(AccountError::PermissionDenied)
    );
    accounts
        .revoke_elevation(owner, grant, 126)
        .expect("revoke by owner");
    assert_eq!(
        accounts.check_elevation(grant, standard, SCOPE_ACCOUNT_ADMIN, 127),
        Err(AccountError::ElevationExpired)
    );
    let grant2 = accounts
        .grant_elevation(owner, standard, SCOPE_SECURITY, 30, 200)
        .expect("grant 2");
    accounts
        .revoke_elevation(standard, grant2, 205)
        .expect("target revokes own");
    assert!(!accounts.has_elevation(standard, SCOPE_SECURITY, 206));
    // Expired or revoked slots are reusable.
    for round in 0..20u64 {
        let id = accounts
            .grant_elevation(owner, standard, SCOPE_SERVICES, 10, 1_000 + round * 100)
            .expect("reuse");
        accounts
            .revoke_elevation(owner, id, 1_001 + round * 100)
            .expect("revoke");
    }
}

#[test]
fn audit_log_is_bounded_and_redacted() {
    let policy = SignInPolicy {
        passwordless_single_account: true,
        idle_lock_seconds: 60,
        ..SignInPolicy::default()
    };
    let mut accounts = store();
    let owner = accounts
        .bootstrap_owner("Alice", "copper canyon river 19", &SALT_A, 10)
        .expect("owner");
    accounts
        .set_pin(owner, owner, Some("4829"), &SALT_B, 11)
        .expect("pin");
    let recovery = RecoveryKey::from_entropy([0x77; 32]);
    let recovery_text = recovery.as_str().to_ascii_lowercase();
    accounts
        .set_recovery_key(owner, owner, &recovery, &SALT_C, 12)
        .expect("recovery");
    let initial_actions: Vec<_> = accounts
        .audit_events()
        .iter()
        .map(|event| event.action)
        .collect();
    assert!(initial_actions.contains(&AccountAuditAction::OwnerCreated));
    assert!(initial_actions.contains(&AccountAuditAction::PinChanged));
    assert!(initial_actions.contains(&AccountAuditAction::RecoveryKeySet));
    for now in 20..(20 + MAX_AUDIT_EVENTS as u64 + 5) {
        accounts
            .sign_in_passwordless(&policy, now)
            .expect("passwordless");
    }
    let events = accounts.audit_events();
    assert_eq!(events.len(), MAX_AUDIT_EVENTS);
    assert!(events[0].sequence > 1);
    assert!(
        events
            .windows(2)
            .all(|pair| pair[0].sequence < pair[1].sequence)
    );
    assert_eq!(
        events.last().expect("last").action,
        AccountAuditAction::SignInSucceeded
    );
    let rendered = format!(
        "{:?} {:?} {:?}",
        events,
        accounts.account_info(owner),
        accounts.policy()
    );
    for secret in [
        "copper canyon river 19",
        "4829",
        recovery_text.as_str(),
        "$argon2id$",
    ] {
        assert!(!rendered.contains(secret), "audit leaked {secret}");
    }
    assert!(
        events
            .iter()
            .all(|event| event.action == AccountAuditAction::SignInSucceeded)
    );
}

#[test]
fn account_capacity_and_duplicates() {
    let (mut accounts, owner) = owner_store();
    let mut ids = Vec::new();
    let mut salts = [[0u8; 16]; MAX_ACCOUNTS];
    for (index, salt) in salts.iter_mut().enumerate().skip(1) {
        salt.fill((index as u8).wrapping_add(0x40));
        let name = format!("user{:02}", index);
        let id = accounts
            .create_account(
                owner,
                &name,
                "quiet harbor breeze 47",
                Role::Standard,
                salt,
                100 + index as u64,
            )
            .expect("create until full");
        ids.push(id);
    }
    assert_eq!(accounts.account_count(), MAX_ACCOUNTS);
    let overflow_salt = [0xEEu8; 16];
    assert_eq!(
        accounts.create_account(
            owner,
            "overflow",
            "quiet harbor breeze 47",
            Role::Standard,
            &overflow_salt,
            500,
        ),
        Err(AccountError::StoreFull)
    );
    assert_eq!(
        accounts.account_at(0).expect("first").username.as_str(),
        "alice"
    );
    assert!(accounts.account_at(MAX_ACCOUNTS).is_none());
    assert_eq!(
        accounts.account_info(ids[0]).unwrap().username.as_str(),
        "user01"
    );
    accounts
        .remove_account(owner, ids[3], 600)
        .expect("free one slot");
    assert_eq!(accounts.account_count(), MAX_ACCOUNTS - 1);
    assert_ne!(
        accounts
            .create_account(
                owner,
                "replacement",
                "quiet harbor breeze 47",
                Role::Standard,
                &overflow_salt,
                601,
            )
            .expect("replacement"),
        ids[3]
    );
    assert_eq!(accounts.account_count(), MAX_ACCOUNTS);
}
