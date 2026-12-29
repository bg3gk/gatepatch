use std::sync::atomic::{AtomicU32, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Loss {
    DxBuffer,
    DxDevice,
    DxMismatch,
    DxReadback,
    DxScratch,
    VulkanOwner,
    VulkanLayout,
}

// Host logging opens a file. Capture threads only set a bit. The Host event
// thread reports each reason once per process, even across concurrent losses.
static LOSSES: Diagnostics = Diagnostics::new();

pub(super) fn loss(reason: Loss) {
    LOSSES.record(reason);
}

pub(super) fn report(log: impl FnMut(&str)) {
    LOSSES.report(log);
}

struct Diagnostics {
    observed: AtomicU32,
    reported: AtomicU32,
}

impl Diagnostics {
    const fn new() -> Self {
        Self {
            observed: AtomicU32::new(0),
            reported: AtomicU32::new(0),
        }
    }

    fn record(&self, reason: Loss) {
        self.observed
            .fetch_or(1 << reason as u32, Ordering::Relaxed);
    }

    fn report(&self, mut log: impl FnMut(&str)) {
        let seen = self.observed.load(Ordering::Relaxed);
        if seen == self.reported.load(Ordering::Relaxed) {
            return;
        }
        let fresh = seen & !self.reported.fetch_or(seen, Ordering::Relaxed);
        for reason in [
            Loss::DxBuffer,
            Loss::DxDevice,
            Loss::DxMismatch,
            Loss::DxReadback,
            Loss::DxScratch,
            Loss::VulkanOwner,
            Loss::VulkanLayout,
        ] {
            if fresh & (1 << reason as u32) != 0 {
                log(match reason {
                    Loss::DxBuffer => {
                        "HDR Support DX11 capture lost. GetBuffer failed after readback."
                    }
                    Loss::DxDevice => {
                        "HDR Support DX11 capture lost. GetDevice failed after readback."
                    }
                    Loss::DxMismatch => {
                        "HDR Support DX11 capture lost. The resource no longer matched after readback."
                    }
                    Loss::DxReadback => {
                        "HDR Support DX11 capture lost. The game could not read the capture target."
                    }
                    Loss::DxScratch => {
                        "HDR Support DX11 capture lost. The readback layout was invalid."
                    }
                    Loss::VulkanOwner => {
                        "HDR Support Vulkan capture lost. The request ended without handing pixels to the encoder."
                    }
                    Loss::VulkanLayout => {
                        "HDR Support Vulkan capture may be missing. The mapped rows or job buffer failed validation."
                    }
                });
            }
        }
    }
}

#[test]
fn loss_reports_are_deferred_and_bounded_per_reason() {
    let queue = Diagnostics::new();
    let mut messages = Vec::new();
    queue.report(|_| panic!());
    for _ in 0..10 {
        queue.record(Loss::DxDevice);
        queue.record(Loss::DxBuffer);
        queue.report(|msg| messages.push(msg.to_owned()));
    }
    queue.record(Loss::VulkanOwner);
    queue.report(|msg| messages.push(msg.to_owned()));
    assert_eq!(messages.len(), 3);
    assert!(messages[0].contains("DX11 capture lost. GetBuffer"));
    assert!(messages[1].contains("GetDevice"));
    assert!(messages[2].contains("Vulkan capture lost"));
}
