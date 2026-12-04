//! Auth ports of the C++ auth test substance: PIN verification, lockout,
//! session lifecycle, pairing-ticket single-use / cap / rate limits, and
//! the fail-closed CSPRNG seam.

use aegislan_rs::auth::{AuthError, AuthManager, PairError};
use aegislan_rs::config::SecurityMode;

fn manager() -> AuthManager {
    AuthManager::new(SecurityMode::Balanced, Some("123456".to_string()))
}

#[test]
fn pin_authenticate_and_validate() {
    let auth = manager();
    let token = auth.authenticate("10.0.0.1", "123456").expect("token");
    assert_eq!(token.len(), 64);
    assert!(token.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()));
    assert!(auth.validate_token(&token));
    // Wrong token / wrong shapes never validate.
    assert!(!auth.validate_token(&"0".repeat(64)));
    assert!(!auth.validate_token("short"));
    assert!(!auth.validate_token(""));
}

#[test]
fn wrong_pin_rejected() {
    let auth = manager();
    assert_eq!(
        auth.authenticate("10.0.0.2", "000000"),
        Err(AuthError::InvalidCredentials)
    );
}

#[test]
fn lockout_after_five_failures() {
    let auth = manager();
    for _ in 0..4 {
        assert_eq!(
            auth.authenticate("10.0.0.3", "999999"),
            Err(AuthError::InvalidCredentials)
        );
    }
    // The 5th failure trips the lockout with retry_after = 60.
    assert_eq!(
        auth.authenticate("10.0.0.3", "999999"),
        Err(AuthError::RateLimited { retry_after_sec: 60 })
    );
    // Even the correct PIN is refused while blocked.
    match auth.authenticate("10.0.0.3", "123456") {
        Err(AuthError::RateLimited { retry_after_sec }) => {
            assert!(retry_after_sec >= 1 && retry_after_sec <= 60);
        }
        other => panic!("expected rate limited, got {other:?}"),
    }
    // A different IP is unaffected.
    assert!(auth.authenticate("10.0.0.4", "123456").is_ok());
}

#[test]
fn success_resets_failure_count() {
    let auth = manager();
    for _ in 0..4 {
        let _ = auth.authenticate("10.0.0.5", "999999");
    }
    assert!(auth.authenticate("10.0.0.5", "123456").is_ok());
    // Counter was reset: four more failures are plain rejections.
    for _ in 0..4 {
        assert_eq!(
            auth.authenticate("10.0.0.5", "999999"),
            Err(AuthError::InvalidCredentials)
        );
    }
}

#[test]
fn revoke_token() {
    let auth = manager();
    let token = auth.authenticate("10.0.0.6", "123456").unwrap();
    assert!(auth.validate_token(&token));
    auth.revoke_token(&token);
    assert!(!auth.validate_token(&token));
    // Revoking garbage is a no-op.
    auth.revoke_token("");
    auth.revoke_token("not-a-token");
}

#[test]
fn generated_pin_is_six_digits() {
    let auth = AuthManager::new(SecurityMode::Balanced, None);
    let pin = auth.pin();
    assert_eq!(pin.len(), 6);
    assert!(pin.bytes().all(|b| b.is_ascii_digit()));
    assert!(auth.authenticate("10.0.0.7", pin).is_ok());
}

#[test]
fn mode_predicates() {
    let balanced = AuthManager::new(SecurityMode::Balanced, Some("123456".into()));
    assert!(!balanced.requires_read_auth());
    assert!(balanced.requires_write_auth());
    assert!(balanced.write_allowed_by_mode());
    let locked = AuthManager::new(SecurityMode::Locked, Some("123456".into()));
    assert!(locked.requires_read_auth());
    assert!(locked.requires_write_auth());
    let ro = AuthManager::new(SecurityMode::ReadOnly, Some("123456".into()));
    assert!(!ro.requires_write_auth());
    assert!(!ro.write_allowed_by_mode());
    let open = AuthManager::new(SecurityMode::OpenRW, Some("123456".into()));
    assert!(!open.requires_read_auth());
    assert!(!open.requires_write_auth());
    assert!(open.write_allowed_by_mode());
}

#[test]
fn ticket_mint_shape_and_single_use() {
    let auth = manager();
    let ticket = auth.mint_pairing_ticket().expect("ticket");
    assert_eq!(ticket.len(), 22);
    assert!(ticket
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'));
    let token = auth
        .redeem_pairing_ticket("10.0.1.1", &ticket)
        .expect("redeem");
    assert!(auth.validate_token(&token));
    // Replay: the same ticket is gone.
    assert_eq!(
        auth.redeem_pairing_ticket("10.0.1.1", &ticket),
        Err(PairError::InvalidTicket)
    );
}

#[test]
fn ticket_unknown_rejected() {
    let auth = manager();
    assert_eq!(
        auth.redeem_pairing_ticket("10.0.1.2", "AAAAAAAAAAAAAAAAAAAAAA"),
        Err(PairError::InvalidTicket)
    );
}

#[test]
fn ticket_cap_evicts_oldest() {
    let auth = manager();
    let mut tickets = Vec::new();
    for _ in 0..5 {
        tickets.push(auth.mint_pairing_ticket().unwrap());
    }
    // Max 4 live: the first minted was evicted by the fifth.
    assert_eq!(
        auth.redeem_pairing_ticket("10.0.1.3", &tickets[0]),
        Err(PairError::InvalidTicket)
    );
    // The newest still redeems.
    assert!(auth.redeem_pairing_ticket("10.0.1.3", &tickets[4]).is_ok());
}

#[test]
fn ticket_rate_limit_is_independent() {
    let auth = manager();
    for _ in 0..4 {
        assert_eq!(
            auth.redeem_pairing_ticket("10.0.1.4", "BBBBBBBBBBBBBBBBBBBBBB"),
            Err(PairError::InvalidTicket)
        );
    }
    assert_eq!(
        auth.redeem_pairing_ticket("10.0.1.4", "BBBBBBBBBBBBBBBBBBBBBB"),
        Err(PairError::RateLimited { retry_after_sec: 60 })
    );
    // PIN limiter untouched by ticket failures.
    assert!(auth.authenticate("10.0.1.4", "123456").is_ok());
    // A valid ticket presented while ticket-blocked is NOT consumed.
    let ticket = auth.mint_pairing_ticket().unwrap();
    match auth.redeem_pairing_ticket("10.0.1.4", &ticket) {
        Err(PairError::RateLimited { .. }) => {}
        other => panic!("expected rate limited, got {other:?}"),
    }
    assert!(auth.redeem_pairing_ticket("10.0.1.5", &ticket).is_ok());
}

fn failing_csprng(_out: &mut [u8]) -> bool {
    false
}

#[test]
fn csprng_failure_is_fail_closed() {
    let auth = manager();
    auth.set_csprng_for_test(Some(failing_csprng));
    // Correct PIN but no entropy for the session token -> internal error.
    assert_eq!(
        auth.authenticate("10.0.2.1", "123456"),
        Err(AuthError::InternalError)
    );
    // Minting fails closed too.
    assert!(auth.mint_pairing_ticket().is_none());
    auth.set_csprng_for_test(None);
}
