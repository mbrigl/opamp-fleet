//! The pages of a locked buffer are unlocked when it is dropped
//! (SEC-secrets-wiped-client-copies-locked).
//!
//! A test of its own process: no other locked buffer shares a page with the one under test, so
//! the page's lock is the buffer's alone. Linux only, where `/proc/self/smaps` tells it.
#![cfg(target_os = "linux")]

use fleet_agent::platform::locked::{Locked, SecretKind};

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

/// A buffer is locked while it is held, and a drop unlocks its page.
/// Verifies: SEC-secrets-wiped-client-copies-locked
#[test]
fn a_dropped_buffer_leaves_its_page_unlocked() {
    let buffer = Locked::new(SecretKind::ArchiveKey, vec![0x5A_u8; 100]);
    let start = buffer.as_ptr() as usize;
    assert!(buffer.is_locked(), "the lock failed");
    assert!(locked_in_kernel(start), "the page is not locked");
    drop(buffer);
    assert!(!locked_in_kernel(start), "a drop left the page locked");
}
