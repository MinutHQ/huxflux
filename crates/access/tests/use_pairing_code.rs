#![expect(clippy::unwrap_used, reason = "a failed test should stop here")]

mod support;

use huxflux_access::{Attempts, Device, use_pairing_code};
use huxflux_kernel::{Error, Result};
use support::{Hub, hub};

async fn try_code(hub: &Hub, code: &str, device: Device) -> Result<()> {
    let code = code.to_owned();
    hub.write(move |tx| use_pairing_code(tx, &code, device)).await
}

#[tokio::test]
async fn a_code_works_once_and_only_for_its_kind_of_device() {
    let hub = hub();
    let code = hub.code(Device::Client).await;
    assert_eq!(try_code(&hub, &code, Device::Machine).await.unwrap_err().code(), "invalid_code");
    try_code(&hub, &code.to_lowercase().replace('-', " "), Device::Client).await.unwrap();
    assert_eq!(try_code(&hub, &code, Device::Client).await.unwrap_err().code(), "invalid_code");
}

#[tokio::test]
async fn a_failure_does_not_use_up_the_code_but_time_does() {
    let hub = hub();
    let code = hub.code(Device::Client).await;
    let first = code.clone();
    let failed: Result<()> = hub
        .write(move |tx| {
            use_pairing_code(tx, &first, Device::Client)?;
            Err(Error::invalid("invalid_name", ""))
        })
        .await;
    assert_eq!(failed.unwrap_err().code(), "invalid_name");

    for (minutes, code, works) in [(9, code, true), (10, hub.code(Device::Client).await, false)] {
        let age = "UPDATE access_pairing_codes SET expires_at_ms = expires_at_ms - ?1";
        hub.write(move |tx| Ok(tx.connection().execute(age, [minutes * 60 * 1000])?)).await.unwrap();
        assert_eq!(try_code(&hub, &code, Device::Client).await.is_ok(), works, "after {minutes} minutes");
    }
}

#[tokio::test]
async fn guessing_is_stopped_even_when_the_last_guess_is_right() {
    let hub = hub();
    let (attempts, code) = (Attempts::default(), hub.code(Device::Client).await);
    for _ in 0..30 {
        // A right code and other mistakes don't count.
        attempts.limit(async { Err::<(), _>(Error::invalid("invalid_name", "")) }).await.unwrap_err();
        attempts.limit(async { Ok(()) }).await.unwrap();
    }
    for _ in 0..20 {
        let wrong = attempts.limit(try_code(&hub, "AAAA-AAAA", Device::Client)).await;
        assert_eq!(wrong.unwrap_err().code(), "invalid_code");
    }
    let refused = attempts.limit(try_code(&hub, &code, Device::Client)).await;
    assert_eq!(refused.unwrap_err().code(), "too_many_attempts");
}
