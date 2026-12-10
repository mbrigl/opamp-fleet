//! The `[proxy]` password is held in the locked buffer: locked while the configuration holds it,
//! and its page unlocked once it is dropped (CLT-proxy-tunnel-in-fleet-transport §7,
//! SEC-secrets-wiped-client-copies-locked §5).
//!
//! A test of its own process, as `locked_pages` is: no other locked buffer shares a page with the
//! one under test. Linux only, where `/proc/self/smaps` tells it.
#![cfg(target_os = "linux")]

use fleet_agent::config::ClientConfig;
use fleet_agent::platform::locked::SecretKind;

/// Whether the kernel holds the page at `address` locked: the `lo` flag of the mapping that holds
/// it in `/proc/self/smaps`. A lock splits a mapping, so the flag is the page's own.
fn locked_in_kernel(address: usize) -> bool {
    let smaps = std::fs::read_to_string("/proc/self/smaps").expect("smaps");
    let mut inside = false;
    for line in smaps.lines() {
        let head = line.split_whitespace().next().unwrap_or_default();
        if let Some((start, end)) = head.split_once('-') {
            if let (Ok(start), Ok(end)) = (
                usize::from_str_radix(start, 16),
                usize::from_str_radix(end, 16),
            ) {
                inside = (start..end).contains(&address);
                continue;
            }
        }
        if inside {
            if let Some(flags) = line.strip_prefix("VmFlags:") {
                return flags.split_whitespace().any(|flag| flag == "lo");
            }
        }
    }
    panic!("no mapping holds {address:#x}");
}

/// The password `[proxy] password_file` holds is read by the running Client into a locked buffer of its own
/// kind, and a drop of the configuration unlocks its page.
/// Verifies: CLT-proxy-tunnel-in-fleet-transport, SEC-secrets-wiped-client-copies-locked
#[test]
fn the_proxy_password_is_locked_while_held_and_its_page_unlocked_on_drop() {
    let dir = tempfile::tempdir().expect("tempdir");
    let password = dir.path().join("proxy-password");
    std::fs::write(&password, "locked-proxy-pw\n").expect("write");
    let path = dir.path().join("supervisor.toml");
    std::fs::write(
        &path,
        format!(
            "[proxy]\nurl = \"http://127.0.0.1:3128\"\nusername = \"fleet\"\n\
             password_file = {:?}\n",
            password.display().to_string()
        ),
    )
    .expect("write");
    let mut config = ClientConfig::load(&path).expect("Basic loads");
    config
        .read_proxy_password()
        .expect("the running Client reads the password");
    let held = config
        .proxy
        .as_ref()
        .and_then(|proxy| proxy.password.as_ref())
        .expect("the password is held");
    assert_eq!(held.as_str(), "locked-proxy-pw");
    assert!(
        format!("{held:?}").contains(&format!("{:?}", SecretKind::ProxyPassword)),
        "{held:?}"
    );
    let start = held.as_ptr() as usize;
    assert!(held.is_locked(), "the lock failed");
    assert!(locked_in_kernel(start), "the page is not locked");
    drop(config);
    assert!(!locked_in_kernel(start), "a drop left the page locked");
}
