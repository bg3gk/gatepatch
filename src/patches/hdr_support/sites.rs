use gatekit_sdk::bindings::*;
use gatekit_sdk::{READY, SHUTDOWN};
use std::sync::atomic::{AtomicU8, AtomicU32, Ordering};
use std::{
    collections::BTreeMap,
    ptr,
    sync::{Arc, Mutex},
};
use windows_sys::Win32::System::{
    Diagnostics::Debug::{FlushInstructionCache, ReadProcessMemory},
    Memory::*,
    Threading::GetCurrentProcess,
};

const STAGED: u8 = 0;
const ACTIVE: u8 = 1;
const STOPPED: u8 = 2;

pub struct Phase(AtomicU8);
impl Phase {
    pub const fn new() -> Self {
        Self(AtomicU8::new(STAGED))
    }
    fn ready(&self) -> bool {
        self.0
            .compare_exchange(STAGED, ACTIVE, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    }
    pub fn accepting(&self) -> bool {
        self.0.load(Ordering::Acquire) == ACTIVE
    }
    // A terminal SDL event is not a render-thread barrier. After activation
    // close admission once for the entire group. Keep every downstream entry
    // resident so a request already using ten-bit targets can finish.
    fn cancel_or_close(&self) -> bool {
        self.0.fetch_or(STOPPED, Ordering::AcqRel) & ACTIVE == 0
    }

    pub fn status(&self, kind: u32) -> Option<&'static str> {
        match kind {
            READY if self.ready() => {
                Some("HDR Support active (Host READY). SDR captures pass through unchanged.")
            }
            SHUTDOWN if self.cancel_or_close() => {
                Some("HDR Support startup cancelled before READY. Check Host errors.")
            }
            SHUTDOWN => Some("HDR Support stopped accepting new corrections."),
            _ => None,
        }
    }

    pub fn apply(&self, site: &Site, image: usize, action: u32) -> i32 {
        if action == ATTACH && self.0.load(Ordering::Acquire) != STAGED {
            return REJECTED;
        }
        // Only rollback may restore code. A refused live replacement
        // must leave admission and the rest of the group unchanged.
        if action == DETACH
            && let Err(previous) =
                self.0
                    .compare_exchange(STAGED, STOPPED, Ordering::AcqRel, Ordering::Acquire)
            && previous != STOPPED
        {
            return site.confirm_attached(image, REJECTED);
        }
        if action == CLOSE_ON_EXIT {
            if self.cancel_or_close() {
                // Host may already have published this provider before READY.
                return site.apply(image, DETACH);
            }
            return site.confirm_attached(image, RETAINED);
        }
        site.apply(image, action)
    }
}

pub struct Site {
    pub rva: u32,
    old: [u8; 5],
    new: [u8; 5],
    entry: usize,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    attached: bool,
    // One page can contain several claims. If a later claim cannot
    // restore RX, rollback of an earlier one still owns the same change.
    restore: Arc<AtomicU32>,
    dirty: bool,
}

// A five-byte claim must fit on one x64 Windows page. VirtualProtect
// reports only the first page's original protection.
fn page_info(at: usize) -> Option<MEMORY_BASIC_INFORMATION> {
    let mut info = MEMORY_BASIC_INFORMATION::default();
    let len = size_of::<MEMORY_BASIC_INFORMATION>();
    (at % 4096 <= 4096 - 5
        && unsafe { VirtualQuery(at as _, &mut info, len) } == len
        && info.State == MEM_COMMIT)
        .then_some(info)
}
fn protection(at: usize) -> Option<u32> {
    page_info(at).map(|info| info.Protect)
}
fn writable(at: usize) -> bool {
    // An image page can report executable copy-on-write until the
    // first store creates a private copy of the page.
    page_info(at).is_some_and(|info| {
        info.Protect == PAGE_EXECUTE_READWRITE
            || (info.Type == MEM_IMAGE && info.Protect == PAGE_EXECUTE_WRITECOPY)
    })
}

fn restore(at: usize, original: u32, recovery: bool) {
    #[cfg(test)]
    if tests::refuse_restore() {
        return;
    }
    let mut unused = 0;
    unsafe {
        if recovery {
            VirtualProtectEx(GetCurrentProcess(), at as _, 5, original, &mut unused);
        } else {
            VirtualProtect(at as _, 5, original, &mut unused);
        }
    }
}

fn flush(at: usize) -> bool {
    #[cfg(test)]
    if tests::refuse_flush() {
        return false;
    }
    unsafe { FlushInstructionCache(GetCurrentProcess(), at as _, 5) != 0 }
}

impl State {
    fn finish(&mut self, at: usize) {
        // Never adopt temporary RWX as a baseline on Host rollback.
        let original = self.restore.load(Ordering::Acquire);
        if original != 0 {
            for recovery in [false, true] {
                if writable(at) {
                    restore(at, original, recovery);
                }
                if protection(at) == Some(original) {
                    self.restore.store(0, Ordering::Release);
                    break;
                }
            }
        }
        // Cache coherency is independent of the page restoration result.
        if self.dirty {
            self.dirty = !flush(at);
        }
    }

    fn verify(&self, at: usize, expected: [u8; 5], attached: bool) -> i32 {
        if self.attached == attached
            && !self.dirty
            && self.restore.load(Ordering::Acquire) == 0
            && protection(at) == Some(PAGE_EXECUTE_READ)
            && read(at) == Some(expected)
        {
            OK
        } else {
            UNCERTAIN
        }
    }
}
fn call(at: usize, to: usize) -> Option<[u8; 5]> {
    let mut bytes = [0xe8; 5];
    bytes[1..].copy_from_slice(&i32::try_from(to as i64 - at as i64 - 5).ok()?.to_le_bytes());
    Some(bytes)
}
fn read(at: usize) -> Option<[u8; 5]> {
    read_bytes(at)
}
fn read_bytes<const N: usize>(at: usize) -> Option<[u8; N]> {
    let mut bytes = [0; N];
    let ok = unsafe {
        ReadProcessMemory(
            GetCurrentProcess(),
            at as _,
            bytes.as_mut_ptr().cast(),
            N,
            ptr::null_mut(),
        )
    };
    (ok != 0).then_some(bytes)
}
fn relay(entry: usize) -> [u8; 14] {
    let mut bytes = [0; 14];
    bytes[..2].copy_from_slice(&[0xff, 0x25]);
    bytes[6..].copy_from_slice(&entry.to_le_bytes());
    bytes
}
impl Site {
    fn confirm_attached(&self, image: usize, outcome: i32) -> i32 {
        if self.apply(image, VERIFY) == OK {
            outcome
        } else {
            UNCERTAIN
        }
    }

    fn apply(&self, image: usize, action: u32) -> i32 {
        let at = image + self.rva as usize;
        let Ok(mut state) = self.state.try_lock() else {
            return UNCERTAIN;
        };
        let (expect, value) = match action {
            ATTACH => (self.old, self.new),
            DETACH => (self.new, self.old),
            VERIFY => {
                let offset = i32::from_le_bytes(self.new[1..].try_into().unwrap());
                let stub = (at + 5).wrapping_add_signed(offset as isize);
                return if protection(stub) == Some(PAGE_EXECUTE_READ)
                    && read_bytes(stub) == Some(relay(self.entry))
                {
                    state.verify(at, self.new, true)
                } else {
                    UNCERTAIN
                };
            }
            VERIFY_GONE => return state.verify(at, self.old, false),
            _ => return REJECTED,
        };
        if state.attached != (action == DETACH) || read(at) != Some(expect) {
            state.finish(at);
            return if action == ATTACH {
                REJECTED
            } else {
                UNCERTAIN
            };
        }
        if state.restore.load(Ordering::Acquire) == 0 {
            if protection(at) != Some(PAGE_EXECUTE_READ) {
                return if action == ATTACH {
                    REJECTED
                } else {
                    UNCERTAIN
                };
            }
            let mut prot = 0;
            if unsafe { VirtualProtect(at as _, 5, PAGE_EXECUTE_READWRITE, &mut prot) } == 0 {
                return REJECTED;
            }
            state.restore.store(prot, Ordering::Release);
        }
        // Serialized startup transaction only. Only touch an owned operand,
        // including during rollback after a failed protection change.
        if state.restore.load(Ordering::Acquire) == PAGE_EXECUTE_READ
            && writable(at)
            && read(at) == Some(expect)
        {
            unsafe {
                ptr::copy_nonoverlapping(value.as_ptr().add(1), (at + 1) as *mut u8, 4);
            }
            state.attached = action == ATTACH;
            state.dirty = true;
        }
        state.finish(at);
        if action == ATTACH && state.verify(at, self.old, false) == OK {
            return REJECTED;
        }
        state.verify(at, value, action == ATTACH)
    }
}
pub fn prepare(image: usize, hooks: &[(usize, usize, usize)]) -> Option<Vec<Site>> {
    if hooks.len() > 256 {
        return None;
    }
    for &(rva, target, _) in hooks {
        if protection(image + rva)? != PAGE_EXECUTE_READ || read(image + rva)? != call(rva, target)?
        {
            return None;
        }
    }
    // A single page of register-preserving RIP-relative tail jumps remains
    // resident with the native entry until process shutdown.
    unsafe {
        let page = (0x1000..0x7000).find_map(|offset| {
            let p = VirtualAlloc(
                (image + offset * 65536) as _,
                4096,
                MEM_RESERVE | MEM_COMMIT,
                PAGE_READWRITE,
            );
            (!p.is_null()).then_some(p.cast::<u8>())
        })?;
        let mut sites = Vec::new();
        let mut pages = BTreeMap::<usize, Arc<AtomicU32>>::new();
        for (i, &(rva, target, entry)) in hooks.iter().enumerate() {
            let stub = page.add(i * 16);
            let bytes = relay(entry);
            ptr::copy_nonoverlapping(bytes.as_ptr(), stub, bytes.len());
            sites.push(Site {
                state: Mutex::new(State {
                    restore: pages.entry((image + rva) / 4096).or_default().clone(),
                    ..State::default()
                }),
                rva: rva as u32,
                entry,
                old: call(rva, target)?,
                new: call(image + rva, stub as usize)?,
            });
        }
        let mut old = 0;
        let sealed = VirtualProtect(page.cast(), 4096, PAGE_EXECUTE_READ, &mut old) != 0;
        let flushed = FlushInstructionCache(GetCurrentProcess(), page.cast(), 4096) != 0;
        if !sealed || !flushed || protection(page as usize) != Some(PAGE_EXECUTE_READ) {
            VirtualFree(page.cast(), 0, MEM_RELEASE);
            return None;
        }
        Some(sites)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn staged_claims_can_be_cancelled_without_activation() {
        let phase = Phase::new();
        assert!(!phase.accepting());
        let page = Page::new();
        let sites = [page.site(16), page.site(32)];
        for site in &sites {
            assert_eq!(phase.apply(site, page.0, ATTACH), OK);
        }
        for site in &sites {
            assert_eq!(phase.apply(site, page.0, CLOSE_ON_EXIT), OK);
            assert_eq!(phase.apply(site, page.0, VERIFY_GONE), OK);
            assert_eq!(phase.status(READY), None);
        }
        assert_eq!(FLUSHES.get(), 4);
        assert!(
            phase
                .status(SHUTDOWN)
                .unwrap()
                .contains("startup cancelled")
        );
        assert_eq!(phase.status(READY), None);
        assert!(!phase.accepting());
    }

    #[test]
    fn shutdown_preserves_the_whole_group_for_an_admitted_request() {
        exercise_exit(true);
    }

    #[test]
    fn shutdown_between_calls_preserves_the_admitted_request() {
        exercise_exit(false);
    }

    fn exercise_exit(inside_first: bool) {
        use std::sync::Barrier;
        type Begin = extern "C" fn(&Phase, &Barrier) -> bool;
        type Finish = extern "C" fn(bool) -> u32;
        extern "C" fn begin(phase: &Phase, checkpoint: &Barrier) -> bool {
            let admitted = phase.accepting();
            checkpoint.wait();
            checkpoint.wait();
            admitted
        }
        extern "C" fn finish(admitted: bool) -> u32 {
            if admitted { 10 } else { 8 }
        }
        fn target(at: usize) -> usize {
            let bytes = read(at).unwrap();
            let offset = i32::from_le_bytes(bytes[1..].try_into().unwrap());
            (at + 5).wrapping_add_signed(offset as isize)
        }
        let phase = Phase::new();
        let page = Page::new();
        let hooks = [
            (16, 512, begin as *const () as usize),
            (61, 512, finish as *const () as usize),
        ];
        for (rva, original, _) in hooks {
            page.write(rva, call(rva, original).unwrap());
        }
        let calls: [Site; 2] = prepare(page.0, &hooks).unwrap().try_into().ok().unwrap();
        for call in &calls {
            assert_eq!(phase.apply(call, page.0, ATTACH), OK);
        }
        let relays = Page(target(page.0 + 16));
        // Execute the two production relays on an isolated page. Only the
        // test owns them and both Rust targets outlive the scoped thread.
        let first = unsafe { std::mem::transmute::<usize, Begin>(relays.0) };
        assert!(phase.status(READY).unwrap().contains("active (Host READY)"));
        assert_eq!(phase.status(READY), None);
        for site in &calls {
            assert_eq!(phase.apply(site, page.0, DETACH), REJECTED);
            assert!(phase.accepting());
        }
        let checkpoint = Barrier::new(2);
        let solo = Barrier::new(1);
        std::thread::scope(|threads| {
            threads.spawn(|| {
                let admitted = if inside_first {
                    first(&phase, &checkpoint)
                } else {
                    // No callback is active when the owner closes admission.
                    let accepted = first(&phase, &solo);
                    checkpoint.wait();
                    checkpoint.wait();
                    accepted
                };
                let next = target(page.0 + 61);
                assert_eq!(next, relays.0 + 16);
                let last = unsafe { std::mem::transmute::<usize, Finish>(next) };
                assert!(!phase.accepting());
                // A new request arrives before the earlier continuation.
                assert_eq!(last(first(&phase, &solo)), 8);
                assert_eq!(last(admitted), 10);
            });
            checkpoint.wait();
            let closed = calls
                .each_ref()
                .map(|site| phase.apply(site, page.0, CLOSE_ON_EXIT));
            checkpoint.wait();
            assert_eq!(closed, [RETAINED; 2]);
            for call in &calls {
                assert_eq!(phase.apply(call, page.0, CLOSE_ON_EXIT), RETAINED);
                assert_eq!(phase.apply(call, page.0, ATTACH), REJECTED);
                assert_eq!(phase.apply(call, page.0, DETACH), REJECTED);
                assert_eq!(call.apply(page.0, VERIFY), OK);
                assert_eq!(call.apply(page.0, VERIFY_GONE), UNCERTAIN);
            }
            assert_eq!(FLUSHES.get(), 2);
        });
        assert!(
            phase
                .status(SHUTDOWN)
                .unwrap()
                .contains("stopped accepting")
        );
        assert_eq!(phase.status(READY), None);
        assert!(!phase.accepting());
    }

    #[test]
    fn exit_closes_admission_but_cannot_confirm_a_changed_dependency() {
        for changed in [16, 0x300] {
            let page = Page::new();
            let site = page.site(16);
            let phase = Phase::new();
            assert_eq!(phase.apply(&site, page.0, ATTACH), OK);
            assert!(phase.status(READY).is_some());
            page.write(changed, [0; 5]);
            assert_eq!(phase.apply(&site, page.0, DETACH), UNCERTAIN);
            assert!(phase.accepting());
            assert_eq!(phase.apply(&site, page.0, CLOSE_ON_EXIT), UNCERTAIN);
            assert!(!phase.accepting());
            assert_eq!(phase.apply(&site, page.0, VERIFY), UNCERTAIN);
            assert_eq!(read(page.0 + changed), Some([0; 5]));
            assert_eq!(FLUSHES.get(), 1);
        }
    }

    thread_local! {
        pub(super) static RESTORE_FAILURES: Cell<usize> = const { Cell::new(0) };
        static FLUSH_FAILURE: Cell<bool> = const { Cell::new(false) };
        pub(super) static FLUSHES: Cell<usize> = const { Cell::new(0) };
    }

    pub(super) fn refuse_restore() -> bool {
        let n = RESTORE_FAILURES.get();
        RESTORE_FAILURES.set(n.saturating_sub(1));
        n > 0
    }

    pub(super) fn refuse_flush() -> bool {
        FLUSHES.set(FLUSHES.get() + 1);
        FLUSH_FAILURE.get()
    }

    struct Page(usize);
    impl Page {
        fn new() -> Self {
            RESTORE_FAILURES.set(0);
            FLUSH_FAILURE.set(false);
            FLUSHES.set(0);
            let p = unsafe {
                VirtualAlloc(ptr::null(), 4096, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE)
            };
            assert!(!p.is_null());
            Self(p as usize)
        }
        fn write<const N: usize>(&self, rva: usize, bytes: [u8; N]) {
            let mut was = 0;
            unsafe {
                assert_ne!(
                    VirtualProtect(self.0 as _, 4096, PAGE_READWRITE, &mut was),
                    0
                );
                ptr::copy_nonoverlapping(bytes.as_ptr(), (self.0 + rva) as _, N);
                assert_ne!(
                    VirtualProtect(self.0 as _, 4096, PAGE_EXECUTE_READ, &mut was),
                    0
                );
                assert_ne!(
                    FlushInstructionCache(GetCurrentProcess(), self.0 as _, 4096),
                    0
                );
            }
        }
        fn site(&self, rva: u32) -> Site {
            let old = call(rva as usize, 0x200).unwrap();
            self.write(rva as usize, old);
            self.write(0x300, relay(512));
            Site {
                rva,
                old,
                new: call(rva as usize, 0x300).unwrap(),
                entry: 512,
                state: Mutex::default(),
            }
        }
    }
    impl Drop for Page {
        fn drop(&mut self) {
            assert_ne!(unsafe { VirtualFree(self.0 as _, 0, MEM_RELEASE) }, 0);
        }
    }

    #[test]
    fn restoration_failures_at_both_boundaries() {
        for action in [ATTACH, DETACH] {
            for failures in [0, 1, 2, usize::MAX] {
                let page = Page::new();
                let site = page.site(0);
                if action == DETACH {
                    assert_eq!(site.apply(page.0, ATTACH), OK);
                    assert_eq!(site.apply(page.0, VERIFY), OK);
                }
                FLUSHES.set(0);
                RESTORE_FAILURES.set(failures);
                let expected = if failures < 2 { OK } else { UNCERTAIN };
                assert_eq!(site.apply(page.0, action), expected);
                assert_eq!(FLUSHES.get(), 1);
                assert_eq!(
                    protection(page.0),
                    Some(if failures < 2 {
                        PAGE_EXECUTE_READ
                    } else {
                        PAGE_EXECUTE_READWRITE
                    })
                );
                assert_eq!(
                    read(page.0),
                    Some(if action == ATTACH { site.new } else { site.old })
                );
                let verify = if action == ATTACH {
                    VERIFY
                } else {
                    VERIFY_GONE
                };
                assert_eq!(site.apply(page.0, verify), expected);
                if action == ATTACH {
                    // Host asks for removal when initial attachment is uncertain.
                    let result = site.apply(page.0, DETACH);
                    assert_eq!(
                        result,
                        if failures == usize::MAX {
                            UNCERTAIN
                        } else {
                            OK
                        }
                    );
                    assert_eq!(read(page.0), Some(site.old));
                    assert_eq!(FLUSHES.get(), 2);
                }
                let pending = failures == usize::MAX || (action == DETACH && failures == 2);
                assert_eq!(
                    site.state.lock().unwrap().restore.load(Ordering::Acquire),
                    if pending { PAGE_EXECUTE_READ } else { 0 }
                );
                assert_eq!(
                    protection(page.0),
                    Some(if pending {
                        PAGE_EXECUTE_READWRITE
                    } else {
                        PAGE_EXECUTE_READ
                    })
                );
                assert_eq!(
                    site.apply(page.0, VERIFY_GONE),
                    if pending { UNCERTAIN } else { OK }
                );
            }
        }
    }
    #[test]
    fn rollback_covers_earlier_calls_on_a_page_with_failed_restoration() {
        let page = Page::new();
        let first = page.site(16);
        let second = page.site(32);
        second.state.lock().unwrap().restore = first.state.lock().unwrap().restore.clone();
        assert_eq!(first.apply(page.0, ATTACH), OK);
        RESTORE_FAILURES.set(usize::MAX);
        assert_eq!(second.apply(page.0, ATTACH), UNCERTAIN);
        assert_eq!(second.apply(page.0, DETACH), UNCERTAIN);
        assert_eq!(first.apply(page.0, DETACH), UNCERTAIN);
        assert_eq!(read(page.0 + 16), Some(first.old));
        assert_eq!(read(page.0 + 32), Some(second.old));
        assert_eq!(protection(page.0), Some(PAGE_EXECUTE_READWRITE));
        assert_eq!(FLUSHES.get(), 4);
    }

    #[test]
    fn stale_cache_never_passes_verification() {
        for action in [ATTACH, DETACH] {
            let page = Page::new();
            let site = page.site(0);
            if action == DETACH {
                assert_eq!(site.apply(page.0, ATTACH), OK);
            }
            FLUSH_FAILURE.set(true);
            assert_eq!(site.apply(page.0, action), UNCERTAIN);
            assert_eq!(protection(page.0), Some(PAGE_EXECUTE_READ));
            assert_eq!(
                site.apply(
                    page.0,
                    if action == ATTACH {
                        VERIFY
                    } else {
                        VERIFY_GONE
                    }
                ),
                UNCERTAIN
            );
            if action == ATTACH {
                FLUSH_FAILURE.set(false);
                assert_eq!(site.apply(page.0, DETACH), OK);
                assert_eq!(site.apply(page.0, VERIFY_GONE), OK);
            }
        }
    }

    #[test]
    fn signature_conflict_leaves_successor_intact() {
        let other = call(0, 0x100).unwrap();
        let page = Page::new();
        let entry = page.site(0);
        let next = page.site(16);
        assert_eq!(entry.apply(page.0, ATTACH), OK);
        page.write(16, other);
        assert!(prepare(page.0, &[(16, 0x200, 1)]).is_none());
        assert_eq!(next.apply(page.0, ATTACH), REJECTED);
        assert_eq!(entry.apply(page.0, DETACH), OK);
        assert_eq!(entry.apply(page.0, VERIFY_GONE), OK);
        assert_eq!(read(page.0 + 16), Some(other));
        assert_eq!(entry.apply(page.0, ATTACH), OK);
        page.write(0, other);
        assert_eq!(entry.apply(page.0, VERIFY), UNCERTAIN);
        assert_eq!(entry.apply(page.0, DETACH), UNCERTAIN);
        assert_eq!(read(page.0), Some(other));
        assert_eq!(protection(page.0), Some(PAGE_EXECUTE_READ));
    }

    #[test]
    fn image_backed_call_restores_execute_read() {
        #[repr(align(4096))]
        struct Block([u8; 4096]);
        // Keep the fixture on its own image page. No code executes here.
        #[unsafe(link_section = ".hdrtest")]
        static mut IMAGE: Block = Block({
            let mut page = [0; 4096];
            page[0] = 0xe8;
            page[512] = 0xff;
            page[513] = 0x25;
            page
        });
        let at = unsafe { (&raw mut IMAGE.0) as usize };
        let mut prior = 0;
        assert_ne!(
            unsafe { VirtualProtect(at as _, 5, PAGE_EXECUTE_READ, &mut prior) },
            0
        );
        assert_eq!(protection(at), Some(PAGE_EXECUTE_READ));
        let entry = Site {
            rva: 0,
            old: call(0, 5).unwrap(),
            new: call(0, 512).unwrap(),
            entry: 0,
            state: Mutex::default(),
        };
        let result = entry.apply(at, ATTACH);
        println!(
            "image attach={result} protection={:?} bytes={:?}",
            protection(at),
            read(at)
        );
        assert_eq!(result, OK);
        assert_eq!(entry.apply(at, VERIFY), OK);
        assert_eq!(entry.apply(at, DETACH), OK);
        assert_eq!(entry.apply(at, VERIFY_GONE), OK);
        assert_ne!(unsafe { VirtualProtect(at as _, 5, prior, &mut prior) }, 0);
    }

    #[test]
    fn only_one_rx_page_can_be_claimed() {
        let page = Page::new();
        assert_eq!(protection(page.0 + 4092), None);
        let site = page.site(4091);
        assert_eq!(site.apply(page.0, ATTACH), OK);
        let mut prot = 0;
        assert_ne!(
            unsafe { VirtualProtect(page.0 as _, 4096, PAGE_EXECUTE_READWRITE, &mut prot) },
            0
        );
        assert_eq!(site.apply(page.0, VERIFY), UNCERTAIN);
        assert_eq!(site.apply(page.0, DETACH), UNCERTAIN);
        assert_eq!(read(page.0 + 4091), Some(site.new));
        assert_eq!(protection(page.0), Some(PAGE_EXECUTE_READWRITE));
    }

    #[test]
    fn only_reachable_calls() {
        assert!(call(0, 0x90000000).is_none());
        assert_eq!(call(8, 5), Some([0xe8, 248, 255, 255, 255]));
    }
}
