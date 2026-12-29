//! Select a proven SDR encoder independently of the queue producer.
//! The path writer dispatches by suffix, the memory writer by interned ID.
//! DDS and unobserved destinations do not carry this SDR contract.
use windows_sys::Win32::System::{
    Diagnostics::Debug::ReadProcessMemory, Threading::GetCurrentProcess,
};

fn bytes<const N: usize>(address: usize) -> Option<[u8; N]> {
    let mut out = [0; N];
    let mut read = 0;
    let ok = unsafe {
        ReadProcessMemory(
            GetCurrentProcess(),
            address as _,
            out.as_mut_ptr().cast(),
            N,
            &mut read,
        )
    };
    (ok != 0 && read == N).then_some(out)
}

pub fn portable(request: usize, destination: usize, format: u32, png: u32, webp: u32) -> bool {
    if destination != 0 {
        return png != webp && !matches!(format, 0 | u32::MAX) && (format == png || format == webp);
    }
    let Some(slot) = request.checked_add(0x18) else {
        return false;
    };
    let Some(string) = bytes::<24>(slot) else {
        return false;
    };
    let len = u32::from_le_bytes(string[16..20].try_into().unwrap()) as usize;
    let capacity = u32::from_le_bytes(string[20..24].try_into().unwrap()) as usize;
    if len < 5 || len > capacity {
        return false;
    }
    let pointer = if capacity < 16 {
        slot
    } else {
        usize::from_le_bytes(string[..8].try_into().unwrap())
    };
    pointer
        .checked_add(len - 5)
        .and_then(bytes::<5>)
        .is_some_and(|tail| {
            tail[1..].eq_ignore_ascii_case(b".png") || tail.eq_ignore_ascii_case(b".webp")
        })
}

#[test]
fn dispatch_uses_the_active_destination() {
    let mut request = [0u8; 48];
    let path = b"arbitrary-long-path.WeBp";
    request[24..32].copy_from_slice(&(path.as_ptr() as usize).to_le_bytes());
    request[40] = path.len() as u8;
    request[44] = 31;
    let addr = request.as_ptr() as usize;
    assert!(portable(addr, 0, u32::MAX, 7, 8));
    assert!(!portable(addr, 1, 99, 7, 8));
    assert!(!portable(addr, 1, 0, 0, 8));
    assert!(!portable(addr, 1, 8, 8, 8));
    assert!(portable(addr, 1, 8, 7, 8));
    request[24..29].copy_from_slice(b"x.PnG");
    request[40] = 5;
    request[44] = 15;
    assert!(portable(addr, 0, 99, 7, 8));
    request[24..29].copy_from_slice(b"x.dds");
    assert!(!portable(addr, 0, 7, 7, 8));
    assert!(portable(addr, 1, 7, 7, 8));
    request[40] = 250;
    assert!(!portable(addr, 0, 7, 7, 8));
    std::hint::black_box(request);
}
