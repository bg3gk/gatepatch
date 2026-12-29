mod destination;
mod diagnostics;
mod dx;
mod sites;
mod vk;

use diagnostics::{Loss, loss};
use gatekit_capture::{convert, scene as signal};
use gatekit_sdk::{Client, Event, READY, SHUTDOWN, bindings::*};
use std::sync::OnceLock;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;

// Restore BG3's original temporary target format before codec handoff.
const RGBA8: u8 = 5;

struct Provider {
    host: Client,
    image: usize,
    sites: Vec<sites::Site>,
}
static PROVIDER: OnceLock<Provider> = OnceLock::new();
static PHASE: sites::Phase = sites::Phase::new();
fn accepting() -> bool {
    PHASE.accepting()
}

unsafe extern "C" fn lifecycle(event: *const Event) {
    let (Some(p), Some(event)) = (PROVIDER.get(), unsafe { event.as_ref() }) else {
        return;
    };
    if let Some(message) = PHASE.status(event.kind) {
        p.host.log(message);
    }
    diagnostics::report(|message| p.host.log(message));
}
fn base() -> usize {
    PROVIDER.get().unwrap().image
}
fn supported(build: u32, image: usize) -> bool {
    image != 0 && build == 27290467
}

unsafe extern "C" fn adapter(key: u64, generation: u64, action: u32) -> i32 {
    let Some(p) = PROVIDER.get() else {
        return REJECTED;
    };
    if generation != 0 {
        return REJECTED;
    }
    let Some(site) = p.sites.iter().find(|s| s.rva as u64 == key) else {
        return REJECTED;
    };
    PHASE.apply(site, p.image, action)
}

const DX: &str = "96C77045BD06ACF4821A0E3C7A44938B51ADBA19B41D696289693878177C2791";
const VK: &str = "0DF32923E017924500FFB0CF7434075FB0DBC9BEC8D17C24E08147674E5990D8";

pub(crate) fn init(host: Client) -> i32 {
    let image = unsafe { GetModuleHandleW(std::ptr::null()) } as usize;
    if !supported(host.build(), image) {
        host.log("Unsupported game build");
        return 1;
    }
    let main = |name: &str| unsafe {
        GetModuleHandleW(name.encode_utf16().chain([0]).collect::<Vec<_>>().as_ptr()) as usize
            == image
    };
    let (hash, hooks) = if main("bg3_dx11.exe") {
        (DX, dx::hooks())
    } else if main("bg3.exe") {
        (VK, vk::hooks())
    } else {
        host.log("Unknown renderer");
        return 1;
    };
    if hooks.is_empty() {
        host.log("No qualified capture backend. HDR Support inactive.");
        return 1;
    }
    let digest = std::array::from_fn(|n| u8::from_str_radix(&hash[n * 2..n * 2 + 2], 16).unwrap());
    let Some(sites) = sites::prepare(image, &hooks) else {
        host.log("Capture call signature or relay unavailable");
        return 1;
    };
    if PROVIDER.set(Provider { host, image, sites }).is_err() {
        return 1;
    }
    if !host.subscribe(READY, lifecycle) || !host.subscribe(SHUTDOWN, lifecycle) {
        host.log("HDR Support lifecycle subscription refused");
        return 1;
    }
    // Without input events the mandatory SHUTDOWN callback drains diagnostics.
    let _ = host.subscribe(gatekit_sdk::KEY_DOWN, lifecycle);
    let claims: Vec<_> = PROVIDER
        .get()
        .unwrap()
        .sites
        .iter()
        .map(|site| {
            Binding::module(
                site.rva as u64,
                "hdr_support",
                digest,
                site.rva,
                5,
                "x64 call rel32",
                adapter,
            )
            .retain_on_exit()
        })
        .collect();
    if host.replace_bindings(0, &claims).is_none() {
        host.log("Capture bindings refused");
        return 1;
    }
    host.log("HDR Support claims staged. Awaiting Host READY.");
    0
}

#[cfg(test)]
mod reference;

#[test]
fn unsupported_build_skips_registration() {
    assert!(!supported(27290466, 1));
    assert!(!supported(27290467, 0));
    assert!(supported(27290467, 1));
}
