//! Call sites in ProcessCaptureRequests on Steam 27290467.
//! Only the low byte of each option is supplied. Both epilogues return
//! a zero-extended byte. The caller does not consume that result.
use super::{ACTIVE, RGB10A2, RGBA8, bytes};
use std::{ffi::c_void, mem::MaybeUninit};

type Object = *mut c_void;
// The path call sets slots 5 and 8 only. The intervening stack storage
// has no initialized value at this call site and the callee never reads it.
type Unused = MaybeUninit<usize>;
type FileWriter =
    unsafe extern "system" fn(Object, Object, Object, u8, u8, Unused, Unused, u8) -> u8;
type MemoryWriter =
    unsafe extern "system" fn(Object, Object, Object, u8, *mut u64, u8, *const *const u8, u8) -> u8;

pub(super) unsafe extern "system" fn file(
    context: Object,
    staging: Object,
    path: Object,
    first: u8,
    second: u8,
    _: Unused,
    _: Unused,
    last: u8,
) -> u8 {
    #[cfg(not(test))]
    let original: FileWriter = unsafe { std::mem::transmute(super::super::base() + super::FILE) };
    #[cfg(test)]
    let original: FileWriter = tests::file_writer;
    write(
        staging,
        |c| c.request.destination == 0 && path as usize == c.request.entry + 0x18,
        |header| unsafe {
            original(
                context,
                header,
                path,
                first,
                second,
                Unused::new(0),
                Unused::new(0),
                last,
            )
        },
    )
}

pub(super) unsafe extern "system" fn memory(
    context: Object,
    staging: Object,
    stream: Object,
    first: u8,
    token: *mut u64,
    second: u8,
    format: *const *const u8,
    last: u8,
) -> u8 {
    #[cfg(not(test))]
    let original: MemoryWriter =
        unsafe { std::mem::transmute(super::super::base() + super::MEMORY) };
    #[cfg(test)]
    let original: MemoryWriter = tests::memory_writer;
    write(
        staging,
        |c| {
            c.request.destination != 0
                && stream as usize == c.request.destination
                && token as usize == c.request.entry + 0x58
                && (format as usize).checked_add(0x30) == Some(c.frame)
        },
        |header| unsafe { original(context, header, stream, first, token, second, format, last) },
    )
}

#[repr(align(8))]
struct Header([u8; 56]);

fn write(
    staging: Object,
    compatible: impl FnOnce(&super::Capture) -> bool,
    call: impl FnOnce(Object) -> u8,
) -> u8 {
    let Some(capture) = ACTIVE.get().filter(|c| !c.writing) else {
        return call(staging);
    };
    // The original failure path returns zero without publishing or consuming
    // the token. The queue owns cleanup and notification even on failure.
    ACTIVE.set(None);
    if capture.staging != staging as usize || !compatible(&capture) {
        return 0;
    }
    let Some(mut header) = bytes(staging as usize).map(Header) else {
        return 0;
    };
    if header.0[0x31] != RGB10A2 {
        return 0;
    }
    // Deferred WebP makes its own descriptor and pixel copies. The header
    // and conversion are admitted together only for this synchronous writer.
    header.0[0x31] = RGBA8;
    capture.with_writer(|| call(header.0.as_mut_ptr().cast()))
}

#[cfg(test)]
mod tests;
