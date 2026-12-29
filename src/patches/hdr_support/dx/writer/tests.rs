use super::super::{finish, tests::fixture};
use super::*;
use std::cell::Cell;
mod recovery;

#[derive(Clone, Copy, Debug)]
struct Seen {
    context: usize,
    staging: usize,
    target: usize,
    token: usize,
    format: usize,
    options: [u8; 3],
    header: [u8; 56],
}
thread_local! {
    static SEEN: Cell<Option<Seen>> = const {Cell::new(None)};
}

pub(super) unsafe extern "system" fn file_writer(
    context: Object,
    staging: Object,
    path: Object,
    first: u8,
    second: u8,
    _: Unused,
    _: Unused,
    last: u8,
) -> u8 {
    observe(context, staging, path, 0, 0, [first, second, last])
}
pub(super) unsafe extern "system" fn memory_writer(
    context: Object,
    staging: Object,
    stream: Object,
    first: u8,
    token: *mut u64,
    second: u8,
    format: *const *const u8,
    last: u8,
) -> u8 {
    observe(
        context,
        staging,
        stream,
        token as usize,
        format as usize,
        [first, second, last],
    )
}
fn observe(
    context: Object,
    staging: Object,
    target: Object,
    token: usize,
    format: usize,
    options: [u8; 3],
) -> u8 {
    let Some(header) = bytes::<56>(staging as usize) else {
        return 0;
    };
    SEEN.set(Some(Seen {
        context: context as usize,
        staging: staging as usize,
        target: target as usize,
        token,
        format,
        options,
        header,
    }));
    if finish(0, 0x10000, |_| Ok(())) < 0 {
        return 0;
    }
    0xa5
}

// Use the Windows automation dispatcher as a native x64 caller. It pushes
// full UI8 slots and observes UI1 on return. Calling a Rust fn pointer
// transmuted to a different signature would invalidate the test.
#[link(name = "oleaut32")]
unsafe extern "system" {
    fn DispCallFunc(
        instance: Object,
        offset: usize,
        conv: i32,
        result: u16,
        count: u32,
        types: *mut u16,
        values: *mut *mut [usize; 3],
        out: *mut [usize; 3],
    ) -> i32;
}
fn invoke(memory_output: bool, args: [usize; 7]) -> (usize, u8) {
    const UI8: u16 = 21;
    const UI1: u16 = 17;
    let table = [if memory_output {
        memory as *const ()
    } else {
        file as *const ()
    }];
    let mut instance = table.as_ptr();
    let context = (&raw mut instance).cast();
    let mut types = [UI8; 7];
    let mut values = args.map(|value| [UI8 as usize, value, 0]);
    let mut pointers = values.each_mut().map(|v| v as *mut _);
    let mut out = [0; 3];
    let hr = unsafe {
        DispCallFunc(
            context,
            0,
            4,
            UI1,
            7,
            types.as_mut_ptr(),
            pointers.as_mut_ptr(),
            &mut out,
        )
    };
    assert_eq!(hr, 0);
    assert_eq!(out[0] as u16, UI1);
    (context as usize, out[1] as u8)
}

#[test]
fn native_writers_forward_bytes_pointers_and_result() {
    for mem in [false, true] {
        for process in [false, true] {
            for high in [0, 0xabba_cdef_dead_be00, usize::MAX << 8] {
                let mut entry = [0usize; 12];
                let mut name = [0usize; 6];
                let stream = (&raw mut entry) as usize;
                let format = (&raw mut name) as usize;
                let mut header = Header([0x11; 56]);
                header.0[..8].copy_from_slice(&0x10000usize.to_le_bytes());
                header.0[0x31] = RGB10A2;
                let original = (&raw mut header) as usize;
                let mut capture = fixture(original);
                capture.request.entry = stream;
                capture.request.destination = if mem { stream } else { 0 };
                capture.frame = format + 0x30;
                if process {
                    ACTIVE.set(Some(capture));
                }
                let target = if mem { stream } else { stream + 0x18 };
                let args = if mem {
                    [
                        original,
                        target,
                        high | 0x81,
                        stream + 0x58,
                        high | 0x23,
                        format,
                        high | 0x45,
                    ]
                } else {
                    [
                        original,
                        target,
                        high | 0x81,
                        high | 0x23,
                        0xdead,
                        0xbeef,
                        high | 0x45,
                    ]
                };
                let (context, result) = invoke(mem, args);
                assert_eq!(result, 0xa5);
                let seen = SEEN.take().unwrap();
                assert_eq!(seen.context, context);
                assert_eq!(seen.target, target);
                assert_eq!(seen.options, [0x81, 0x23, 0x45]);
                assert_eq!(seen.token, if mem { stream + 0x58 } else { 0 });
                assert_eq!(seen.format, if mem { format } else { 0 });
                assert_eq!(seen.staging != original, process);
                assert_eq!(header.0[0x31], RGB10A2);
                let mut expected = header.0;
                if process {
                    expected[0x31] = RGBA8;
                }
                assert_eq!(seen.header, expected);
                assert!(ACTIVE.get().is_none());
            }
        }
    }
}

#[test]
fn no_encoder_or_conversion_with_missing_header_or_incompatible_arguments() {
    for mem in [false, true] {
        let mut header = Header([0x11; 56]);
        header.0[..8].copy_from_slice(&0x10000usize.to_le_bytes());
        header.0[0x31] = RGB10A2;
        let address = (&raw mut header) as usize;
        let mut capture = fixture(address);
        capture.frame = 0x12348;
        capture.request.destination = if mem { 0x5555 } else { 0 };
        let entry = capture.request.entry;
        let args = if mem {
            [address, 0x5555, 0, entry + 0x58, 0, capture.frame - 0x30, 0]
        } else {
            [address, entry + 0x18, 0, 0, 0, 0, 0]
        };
        for slot in if mem { &[0, 1, 3, 5][..] } else { &[0, 1][..] } {
            let mut wrong = args;
            wrong[*slot] ^= 8;
            ACTIVE.set(Some(capture));
            assert_eq!(invoke(mem, wrong).1, 0);
            assert!(ACTIVE.get().is_none() && SEEN.get().is_none());
        }
        for staging in [0, 1] {
            let mut missing = args;
            missing[0] = staging;
            ACTIVE.set(Some(super::super::Capture { staging, ..capture }));
            assert_eq!(invoke(mem, missing).1, 0);
            assert!(ACTIVE.get().is_none() && SEEN.get().is_none());
        }
        header.0[0x31] = RGBA8;
        ACTIVE.set(Some(capture));
        assert_eq!(invoke(mem, args).1, 0);
        assert!(ACTIVE.get().is_none() && SEEN.get().is_none());
        header.0[0x31] = RGB10A2;
        ACTIVE.set(Some(capture));
        assert_eq!(invoke(mem, args).1, 0xa5);
        assert_eq!(header.0[0x31], RGB10A2);
        assert!(ACTIVE.get().is_none() && SEEN.take().is_some());
    }
}
