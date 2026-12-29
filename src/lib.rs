mod patches;

use gatekit_sdk::{Api, Client};

/// # Safety
/// The process-lifetime API belongs to GateKit Host. Host validates each
/// exclusive module claim against the executable digest before attachment.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn GateKitPluginInit(api: *const Api) -> i32 {
    let Some(host) = (unsafe { Client::new(api) }) else {
        return 1;
    };
    patches::hdr_support::init(host)
}
