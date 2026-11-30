//! The locked buffer of the Client's long-lived secrets (SEC-secrets-wiped-and-locked): a
//! `Zeroizing` buffer whose pages are locked against swap while it holds the secret.
//!
//! [`Locked`] locks the pages of its buffer when the secret moves in: `mlock` on Unix,
//! `VirtualLock` on Windows. At drop it wipes the bytes first and unlocks the pages after. A lock
//! that fails leaves the secret in the buffer, unlocked, and the process logs one warning naming
//! the kind of the secret and, on Unix, `RLIMIT_MEMLOCK`.
//!
//! The pages under a buffer are shared with other allocations, and a lock does not nest: one
//! unlock frees a page however often it was locked. So the module counts the locked buffers on
//! each page and unlocks a page only when its last one is dropped.
//!
//! Only the Client holds a [`Locked`] buffer. The Server and the operator tool lock nothing.

use std::collections::BTreeMap;
use std::io;
use std::ops::Deref;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};

use zeroize::{Zeroize, Zeroizing};

/// Which of the Client's long-lived secrets a [`Locked`] buffer holds: what a failed lock names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecretKind {
    /// The private key of the bootstrap identity, held until the Client is enrolled.
    BootstrapKey,
    /// `[packages] archive_key`.
    ArchiveKey,
    /// The token of a Supervisor Endpoint, and the `Authorization` value made of it.
    EndpointToken,
}

impl std::fmt::Display for SecretKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            SecretKind::BootstrapKey => "the bootstrap identity's private key",
            SecretKind::ArchiveKey => "[packages] archive_key",
            SecretKind::EndpointToken => "a Supervisor Endpoint token",
        })
    }
}

/// A buffer a [`Locked`] can hold: its bytes lie in one heap allocation that does not move while
/// the buffer is not changed.
pub trait Buffer: Zeroize + Clone + Default + PartialEq {
    /// The start and the length of the allocation; a length of zero is no allocation.
    fn allocation(&self) -> (*const u8, usize);
}

impl Buffer for Vec<u8> {
    fn allocation(&self) -> (*const u8, usize) {
        (self.as_ptr(), self.capacity())
    }
}

impl Buffer for String {
    fn allocation(&self) -> (*const u8, usize) {
        (self.as_ptr(), self.capacity())
    }
}

/// A range of memory, by address, so a [`Locked`] stays `Send` and `Sync`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Region {
    start: usize,
    len: usize,
}

/// A secret of the Client in a `Zeroizing` buffer whose pages are locked against swap while it is
/// held. It hands the secret out by reference only, so the buffer never grows and moves.
pub struct Locked<T: Buffer> {
    secret: Zeroizing<T>,
    kind: SecretKind,
    region: Region,
    locked: bool,
}

/// Whether this process has logged its one warning of a failed lock.
static WARNED: AtomicBool = AtomicBool::new(false);

impl<T: Buffer> Locked<T> {
    /// `secret`, moved in and locked. A failed lock keeps it unlocked, and the first one of the
    /// process logs a warning.
    pub fn new(kind: SecretKind, secret: T) -> Self {
        Self::lock_with(kind, secret, os::lock, &WARNED)
    }

    /// The buffer of `secret`, moved in without a copy and locked, as [`Locked::new`] does.
    pub fn from_zeroizing(kind: SecretKind, mut secret: Zeroizing<T>) -> Self {
        Self::new(kind, std::mem::take(&mut *secret))
    }

    /// Whether the pages of the buffer are locked.
    pub fn is_locked(&self) -> bool {
        self.locked
    }

    fn lock_with(
        kind: SecretKind,
        secret: T,
        lock: fn(Region) -> io::Result<()>,
        warned: &AtomicBool,
    ) -> Self {
        let secret = Zeroizing::new(secret);
        let (start, len) = secret.allocation();
        let region = Region {
            start: start as usize,
            len,
        };
        let locked = len > 0
            && match pages::acquire(region, lock) {
                Ok(()) => true,
                Err(error) => {
                    warn_once(warned, kind, &error);
                    false
                }
            };
        Locked {
            secret,
            kind,
            region,
            locked,
        }
    }

    /// Wipes the bytes, then unlocks the pages no other locked buffer holds.
    fn wipe_then_unlock(&mut self, unlock: &mut dyn FnMut(Region)) {
        self.secret.zeroize();
        if std::mem::take(&mut self.locked) {
            pages::release(self.region, unlock);
        }
    }
}

impl<T: Buffer> Drop for Locked<T> {
    fn drop(&mut self) {
        let mut unlock = os::unlock;
        self.wipe_then_unlock(&mut unlock);
    }
}

impl<T: Buffer> Deref for Locked<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.secret
    }
}

/// A copy in a buffer of its own, locked as [`Locked::new`] locks.
impl<T: Buffer> Clone for Locked<T> {
    fn clone(&self) -> Self {
        Self::new(self.kind, T::clone(&self.secret))
    }
}

impl<T: Buffer> PartialEq for Locked<T> {
    fn eq(&self, other: &Self) -> bool {
        *self.secret == *other.secret
    }
}

impl<T: Buffer> Eq for Locked<T> {}

/// Names the kind, never the secret.
impl<T: Buffer> std::fmt::Debug for Locked<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Locked")
            .field("kind", &self.kind)
            .finish_non_exhaustive()
    }
}

/// Logs the warning of a failed lock unless `warned` says it was logged; says whether it logged.
fn warn_once(warned: &AtomicBool, kind: SecretKind, error: &io::Error) -> bool {
    if warned.swap(true, Ordering::SeqCst) {
        return false;
    }
    tracing::warn!("{}", warning(kind, error));
    true
}

/// What a failed lock of `kind` reports.
fn warning(kind: SecretKind, error: &io::Error) -> String {
    let base = format!(
        "cannot lock {kind} in memory against swap ({error}); the Client keeps it unlocked and runs \
         on, and reports no further failed lock"
    );
    match os::limit() {
        Some(limit) => format!("{base} — RLIMIT_MEMLOCK is {limit}"),
        None => base,
    }
}

/// The count of locked buffers on each locked page.
mod pages {
    use super::{io, os, BTreeMap, Mutex, PoisonError, Region};

    static HELD: Mutex<BTreeMap<usize, usize>> = Mutex::new(BTreeMap::new());

    /// The start of each page `region` touches.
    fn of(region: Region) -> impl Iterator<Item = usize> {
        let size = os::page_size();
        let first = region.start - region.start % size;
        (first..region.start + region.len).step_by(size)
    }

    /// Locks `region` with `lock` and counts it on each of its pages. The count is held across
    /// the call, so no release unlocks a page between the lock and the count.
    pub(super) fn acquire(region: Region, lock: fn(Region) -> io::Result<()>) -> io::Result<()> {
        let mut held = HELD.lock().unwrap_or_else(PoisonError::into_inner);
        lock(region)?;
        for page in of(region) {
            *held.entry(page).or_insert(0) += 1;
        }
        Ok(())
    }

    /// Takes `region` off the count of each of its pages, and unlocks with `unlock` each page no
    /// other locked buffer holds.
    pub(super) fn release(region: Region, unlock: &mut dyn FnMut(Region)) {
        let mut held = HELD.lock().unwrap_or_else(PoisonError::into_inner);
        for page in of(region) {
            match held.get_mut(&page) {
                Some(count) if *count > 1 => *count -= 1,
                _ => {
                    held.remove(&page);
                    unlock(Region {
                        start: page,
                        len: os::page_size(),
                    });
                }
            }
        }
    }
}

#[cfg(unix)]
mod os {
    use super::{io, Region};

    pub(super) fn lock(region: Region) -> io::Result<()> {
        // SAFETY: `mlock` reads no memory; it locks the pages of an allocation this process holds.
        if unsafe { libc::mlock(region.start as *const libc::c_void, region.len) } == 0 {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        }
    }

    pub(super) fn unlock(region: Region) {
        // SAFETY: `munlock` reads no memory; it unlocks pages this module locked. A failure
        // leaves a page locked, which costs the limit and nothing else.
        unsafe { libc::munlock(region.start as *const libc::c_void, region.len) };
    }

    pub(super) fn page_size() -> usize {
        // SAFETY: `sysconf` reads a value of the system.
        let size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
        usize::try_from(size)
            .ok()
            .filter(|&s| s > 0)
            .unwrap_or(4096)
    }

    /// The soft `RLIMIT_MEMLOCK` of this process.
    pub(super) fn limit() -> Option<String> {
        let mut limit = libc::rlimit {
            rlim_cur: 0,
            rlim_max: 0,
        };
        // SAFETY: `getrlimit` writes the `rlimit` it is handed.
        if unsafe { libc::getrlimit(libc::RLIMIT_MEMLOCK, &mut limit) } != 0 {
            return None;
        }
        Some(if limit.rlim_cur == libc::RLIM_INFINITY {
            "unlimited".to_string()
        } else {
            format!("{} bytes", limit.rlim_cur)
        })
    }
}

/// The calls are declared by hand, as `fleet-agent`'s `win32` declares its own: no `windows-sys`
/// feature is enabled in the build.
#[cfg(windows)]
mod os {
    use super::{io, Region};
    use std::ffi::c_void;

    /// `SYSTEM_INFO`, of which only the page size is read.
    #[repr(C)]
    struct SystemInfo {
        processor_architecture: u16,
        reserved: u16,
        page_size: u32,
        minimum_application_address: *mut c_void,
        maximum_application_address: *mut c_void,
        active_processor_mask: usize,
        number_of_processors: u32,
        processor_type: u32,
        allocation_granularity: u32,
        processor_level: u16,
        processor_revision: u16,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn VirtualLock(address: *const c_void, size: usize) -> i32;
        fn VirtualUnlock(address: *const c_void, size: usize) -> i32;
        fn GetSystemInfo(info: *mut SystemInfo);
    }

    pub(super) fn lock(region: Region) -> io::Result<()> {
        // SAFETY: `VirtualLock` reads no memory; it locks the pages of an allocation this process
        // holds.
        if unsafe { VirtualLock(region.start as *const c_void, region.len) } != 0 {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        }
    }

    pub(super) fn unlock(region: Region) {
        // SAFETY: `VirtualUnlock` reads no memory; it unlocks pages this module locked. A failure
        // leaves a page locked, which costs the working set and nothing else.
        unsafe { VirtualUnlock(region.start as *const c_void, region.len) };
    }

    pub(super) fn page_size() -> usize {
        let mut info = std::mem::MaybeUninit::<SystemInfo>::uninit();
        // SAFETY: `GetSystemInfo` fills the `SYSTEM_INFO` it is handed and cannot fail.
        let info = unsafe {
            GetSystemInfo(info.as_mut_ptr());
            info.assume_init()
        };
        usize::try_from(info.page_size)
            .ok()
            .filter(|&s| s > 0)
            .unwrap_or(4096)
    }

    /// Windows bounds what a process locks by its working set, not by a limit of its own.
    pub(super) fn limit() -> Option<String> {
        None
    }
}

#[cfg(not(any(unix, windows)))]
mod os {
    use super::{io, Region};

    pub(super) fn lock(_: Region) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    pub(super) fn unlock(_: Region) {}

    pub(super) fn page_size() -> usize {
        4096
    }

    pub(super) fn limit() -> Option<String> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Held by each test that locks real pages, so no other test's buffer shares a page with its
    /// own while it reads the page's state.
    static REAL_LOCKS: Mutex<()> = Mutex::new(());

    /// Whether the kernel holds the page at `address` locked: the `lo` flag of the mapping that
    /// holds it in `/proc/self/smaps`. A lock splits a mapping, so the flag is the page's own.
    #[cfg(target_os = "linux")]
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

    /// A secret moved into the buffer is locked where it lies. At drop its bytes are wiped while
    /// the page is still locked, and the page is unlocked after.
    /// Verifies: SEC-secrets-wiped-and-locked
    #[test]
    fn a_locked_buffer_is_locked_while_held_and_unlocked_after_the_wipe() {
        let _real = REAL_LOCKS.lock().unwrap_or_else(PoisonError::into_inner);
        let mut buffer = Locked::new(SecretKind::ArchiveKey, vec![0xA5_u8; 100]);
        let (start, len) = buffer.allocation();
        let start = start as usize;
        assert!(buffer.is_locked(), "the lock failed");
        assert_eq!(*buffer, vec![0xA5_u8; 100], "the secret moved in whole");
        #[cfg(target_os = "linux")]
        assert!(locked_in_kernel(start), "the page is not locked");

        let mut unlocked = Vec::new();
        buffer.wipe_then_unlock(&mut |page| {
            // SAFETY: the allocation is not freed until `buffer` drops, and the wipe wrote every
            // byte of its capacity.
            let bytes = unsafe { std::slice::from_raw_parts(start as *const u8, len) };
            assert!(bytes.iter().all(|&b| b == 0), "unlocked before the wipe");
            #[cfg(target_os = "linux")]
            assert!(
                locked_in_kernel(start),
                "the page was unlocked before the wipe"
            );
            os::unlock(page);
            unlocked.push(page);
        });
        assert!(!unlocked.is_empty(), "no page was unlocked");
        assert!(!buffer.is_locked());
        #[cfg(target_os = "linux")]
        assert!(!locked_in_kernel(start), "the page stayed locked");
        drop(buffer);

        let dropped = Locked::new(SecretKind::ArchiveKey, vec![0x5A_u8; 100]);
        assert!(dropped.is_locked(), "the lock failed");
        let start = dropped.as_ptr() as usize;
        drop(dropped);
        #[cfg(target_os = "linux")]
        assert!(!locked_in_kernel(start), "a drop left the page locked");
        let _ = start;
    }

    /// A lock that fails keeps the secret, unlocked, and reports it once per process, naming the
    /// kind and, on Unix, the memory-lock limit.
    /// Verifies: SEC-secrets-wiped-and-locked
    #[test]
    fn a_failed_lock_keeps_the_secret_and_reports_it() {
        fn refused(_: Region) -> io::Result<()> {
            Err(io::ErrorKind::OutOfMemory.into())
        }
        let warned = AtomicBool::new(false);
        let token = Locked::lock_with(
            SecretKind::EndpointToken,
            "a token".to_string(),
            refused,
            &warned,
        );
        assert_eq!(token.as_str(), "a token", "the secret was not kept");
        assert!(!token.is_locked());
        assert!(
            warned.load(Ordering::SeqCst),
            "the failed lock was not reported"
        );
        assert!(
            !warn_once(&warned, SecretKind::ArchiveKey, &io::Error::other("again")),
            "a second failed lock was reported"
        );

        let text = warning(SecretKind::EndpointToken, &io::Error::other("refused"));
        assert!(text.contains("a Supervisor Endpoint token"), "{text}");
        assert!(text.contains("refused"), "{text}");
        #[cfg(unix)]
        assert!(text.contains("RLIMIT_MEMLOCK is "), "{text}");
    }

    /// Two buffers on one page keep it locked until the second is dropped. The regions lie where
    /// this process maps nothing, so no real page is counted.
    #[test]
    fn a_shared_page_is_unlocked_with_its_last_buffer() {
        fn granted(_: Region) -> io::Result<()> {
            Ok(())
        }
        let size = os::page_size();
        let base = usize::MAX / 2 / size * size;
        let first = Region {
            start: base + 8,
            len: 16,
        };
        let second = Region {
            start: base + 64,
            len: size,
        };
        pages::acquire(first, granted).expect("granted");
        pages::acquire(second, granted).expect("granted");
        let mut unlocked = Vec::new();
        pages::release(first, &mut |page| unlocked.push(page.start));
        assert!(
            unlocked.is_empty(),
            "a page another buffer holds was unlocked"
        );
        pages::release(second, &mut |page| unlocked.push(page.start));
        assert_eq!(unlocked, [base, base + size]);
    }

    /// A copy is a buffer of its own, locked as well; an empty buffer locks nothing; `Debug`
    /// names the kind alone.
    #[test]
    fn a_copy_is_locked_on_its_own_and_debug_names_the_kind() {
        let _real = REAL_LOCKS.lock().unwrap_or_else(PoisonError::into_inner);
        let first = Locked::new(SecretKind::EndpointToken, "first".to_string());
        let second = first.clone();
        assert!(first.is_locked() && second.is_locked());
        assert_eq!(first, second);
        assert_ne!(first.as_ptr(), second.as_ptr());
        assert_eq!(format!("{first:?}"), "Locked { kind: EndpointToken, .. }");
        assert!(!Locked::new(SecretKind::ArchiveKey, String::new()).is_locked());
    }
}
