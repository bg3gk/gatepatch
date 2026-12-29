//! Steam 27290467. The stock capture pass renders PQ into RGBA8 before
//! readback. Keep ten bits in both temporary targets until the SDR encoder
//! owns a private copy. No swapchain or mapped image pixels are written.
use super::RGBA8;
use super::signal::{RGB10A2, compatible_vulkan as compatible};
use std::{
    cell::{Cell, RefCell},
    mem::{MaybeUninit, transmute},
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

pub fn hooks() -> Vec<(usize, usize, usize)> {
    vec![
        (0x40a673b, SELECT, select as *const () as usize),
        (0x40a70f4, IMAGES, images as *const () as usize),
        (0x3bb2b4e, PREPARE, prepare as *const () as usize),
        (0x3bb2cec, CREATE, render as *const () as usize),
        (0x3bb2e11, CREATE, staging as *const () as usize),
        (0x3bb356e, FLUSH, flush as *const () as usize),
        (0x40e72b1, WEBP, webp as *const () as usize),
        (0x40e732f, PNG, png as *const () as usize),
        (0x40e71bd, CLONE, deferred as *const () as usize),
    ]
}

const CREATE: usize = 0x40951c0;
const SELECT: usize = 0x40a7d70;
const IMAGES: usize = 0x40e4fa0;
const PREPARE: usize = 0x4094bb0;
const FLUSH: usize = 0x40ecd70;

const WEBP: usize = 0x4100e20;
const PNG: usize = 0x4101bf0;
const CLONE: usize = 0x12fe340;
type Create = unsafe extern "system" fn(usize, usize, usize, usize, usize) -> usize;

type Png = unsafe extern "system" fn(usize, usize, usize, u32) -> u8;
type Webp = unsafe extern "system" fn(usize, usize, usize, u32, u8) -> u8;
type CloneDesc = unsafe extern "system" fn(usize, usize) -> usize;
type Select = unsafe extern "system" fn(usize, u8) -> u8;
type Images = unsafe extern "system" fn(usize, usize, usize) -> usize;
type Prepare = unsafe extern "system" fn(usize, usize, usize, usize) -> usize;
type Flush = unsafe extern "system" fn(usize);

// A missed or failed creation invalidates the previous generation immediately.
static EPOCH: AtomicU64 = AtomicU64::new(0);
static RECEIPT: Mutex<Option<Swapchain>> = Mutex::new(None);

#[derive(Clone, Copy)]
struct Swapchain {
    renderer: usize,
    generation: u64,
    surface: usize,
    handle: usize,
    extent: [u32; 2],
    images: [usize; 16],
    count: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Request {
    owner: usize,
    entry: usize,
    id: u64,
    selector: u32,
    destination: usize,
    format: u32,
    token: u64,
    generation: u64,
    image: usize,
    signal: super::signal::Signal,
}

// The queue fills the dimensions at 3bb28cd..e3, before either creation.
// Reserve packed rows now. Vulkan row pitch and allocation size are unknown
// until mapping, and both codecs accept a separate packed pitch.
struct Capture {
    frame: usize,
    request: Request,
    extent: [u32; 2],
    pixels: Vec<u8>,
    phase: Phase,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Prepared,
    Rendered(usize),
    Staged(usize),
}

impl Capture {
    fn reserve(frame: usize, request: Request, extent: [u32; 2]) -> Option<Self> {
        Self::reserve_with(frame, request, extent, Vec::try_reserve_exact)
    }
    fn reserve_with(
        frame: usize,
        request: Request,
        extent: [u32; 2],
        reserve: impl FnOnce(&mut Vec<u8>, usize) -> Result<(), std::collections::TryReserveError>,
    ) -> Option<Self> {
        let [w, h] = extent.map(|n| n as usize);
        let size = (w * 4).checked_mul(h)?;
        // 4100e8b multiplies pitch by height as a signed 32-bit count.
        if size == 0 || size > i32::MAX as usize {
            return None;
        }
        let mut pixels = Vec::new();
        reserve(&mut pixels, size).ok()?;
        pixels.resize(size, 0);
        Some(Self {
            frame,
            request,
            extent,
            pixels,
            phase: Phase::Prepared,
        })
    }

    // These are identities only. No prior stack address supplies bytes.
    // Queue RSP = RBP-100h. The encoder saves seven registers, sets RBP
    // to RSP-1940h and builds the range at +110h. The file wrapper adds
    // another 190h (return address, seven saves, 150h locals).
    fn pair(&self) -> Option<usize> {
        self.frame.checked_sub(if self.request.destination == 0 {
            0x1b00
        } else {
            0x1970
        })
    }

    fn take_if(matched: impl FnOnce(&Self) -> bool) -> Option<Self> {
        ACTIVE.with_borrow_mut(|slot| slot.take_if(|cap| matched(cap)))
    }
    // Both handoffs occur before unmap. Read only visible pixels from the
    // live encoder, even if a new swapchain has superseded this request.
    unsafe fn fill(&mut self, desc: usize, pair: usize, pitch: u32, token: u64) -> bool {
        let [w, h] = self.extent;
        let row = w as usize * 4;
        let pitch = pitch as usize;
        unsafe {
            if self.pair() != Some(pair)
                || pair < 0x30
                || desc == 0
                || read::<u8>(desc + 0x29) != RGB10A2
                || read::<[u32; 2]>(desc + 0x10) != self.extent
                || read::<u64>(pair - 0x20) != pitch as u64
                || pitch < row
            {
                return false;
            }
            let [src, len] = read::<[usize; 2]>(pair);
            if src == 0
                || len != read::<usize>(pair - 0x28)
                || len > isize::MAX as usize
                || pitch.checked_mul(h as usize).is_none_or(|n| n > len)
            {
                return false;
            }
            let fresh = || {
                token == self.request.token
                    && self.request.generation == EPOCH.load(Ordering::Acquire)
            };
            if fresh() && self.request.signal.bound() {
                for (y, line) in self.pixels.chunks_exact_mut(row).enumerate() {
                    std::ptr::copy_nonoverlapping(
                        (src + y * pitch) as *const u8,
                        line.as_mut_ptr(),
                        row,
                    );
                }
                if super::convert(&mut self.pixels, w as usize, h as usize, row) && fresh() {
                    return true;
                }
            }
            // No valid transfer declaration remains. Reproduce UNORM
            // narrowing on this request's original rows, like an 8-bit
            // capture target. Never submit format 13 or a cached image.
            for (y, line) in self.pixels.chunks_exact_mut(row).enumerate() {
                for (x, px) in line.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                    *px = narrow(read(src + y * pitch + x * 4));
                }
            }
            true
        }
    }
}

fn narrow(word: u32) -> [u8; 4] {
    let [r, g, b] = [0, 10, 20].map(|n| ((((word >> n) & 1023) * 255 + 511) / 1023) as u8);
    [r, g, b, (word >> 30) as u8 * 85]
}
thread_local! {
    static ACTIVE: RefCell<Option<Capture>> = const { RefCell::new(None) };
    static OPEN: Cell<Option<(usize,u64)>> = const { Cell::new(None) };
}

unsafe fn read<T: Copy>(address: usize) -> T {
    unsafe { (address as *const T).read_unaligned() }
}

unsafe extern "system" fn select(renderer: usize, enable: u8) -> u8 {
    let generation = EPOCH.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
    OPEN.set(Some((renderer, generation)));
    unsafe {
        let original: Select = transmute(super::base() + SELECT);
        original(renderer, enable)
    }
}

unsafe extern "system" fn images(device: usize, result: usize, swapchain: usize) -> usize {
    unsafe {
        let original: Images = transmute(super::base() + IMAGES);
        let out = original(device, result, swapchain);
        let Some((renderer, generation)) = OPEN.take() else {
            return out;
        };
        // 40a6708 sets RBP = RSP + 100h. [RSP+68] still points at the
        // renderer's device slot. The successful create-info is at RBP+70.
        if result < 0x3c0 || renderer == 0 {
            return out;
        }
        let info = result - 0x2b8;
        if out != result
            || generation == 0
            || read::<u8>(out + 0x10) != 0
            || read::<usize>(result - 0x3c0) != renderer + 0x43b0
            || read::<u32>(info) != 1_000_001_000
            || !compatible(read(info + 36), read(info + 40))
            || swapchain == 0
            || read::<usize>(renderer + 0x43c8) != swapchain
        {
            return out;
        }
        let list = read::<usize>(out);
        let count = read::<u32>(out + 12) as usize;
        if list == 0 || !(1..=16).contains(&count) || count > read::<u32>(out + 8) as usize {
            return out;
        }
        let mut receipt = Swapchain {
            renderer,
            generation,
            handle: swapchain,
            surface: read(info + 24),
            extent: read(info + 44),
            images: [0; 16],
            count,
        };
        for (i, image) in receipt.images[..count].iter_mut().enumerate() {
            *image = read(list + i * 8);
        }
        if let Ok(mut slot) = RECEIPT.try_lock()
            && generation == EPOCH.load(Ordering::Acquire)
        {
            *slot = Some(receipt);
        }
        out
    }
}

impl Swapchain {
    unsafe fn selected_image(&self, renderer: usize) -> Option<usize> {
        if renderer == 0
            || renderer != self.renderer
            || self.generation != EPOCH.load(Ordering::Acquire)
        {
            return None;
        }
        unsafe {
            // The renderer's texture vector may be smaller than the previous
            // swapchain during a rebuild. Check both bounds before indexing.
            let i = read::<u32>(renderer + 0x42c0) as usize;
            let table = read::<usize>(renderer + 0x42c8);
            let count = read::<u32>(renderer + 0x42d4) as usize;
            if table == 0
                || count != self.count
                || i >= count
                || count > read::<u32>(renderer + 0x42d0) as usize
                || read::<usize>(renderer + 0x42d8) != 0
                || !super::signal::active(renderer)
                || read::<u8>(renderer + 0x4390) != RGB10A2
                || read::<usize>(renderer + 0x43c8) != self.handle
                || self.surface == 0
                || read::<usize>(renderer + 0x43c0) != self.surface
            {
                return None;
            }
            let image = *self.images.get(i)?;
            let chain = read::<usize>(table + 8 * i);
            (image != 0
                && chain != 0
                && read::<u8>(chain + 0x29) == RGB10A2
                && read::<usize>(chain + 0x40) == image
                && read::<[u32; 2]>(chain + 0x10) == self.extent)
                .then_some(image)
        }
    }
}

unsafe fn identify(frame: usize) -> Option<Request> {
    let receipt = RECEIPT.try_lock().ok().and_then(|s| *s)?;
    unsafe {
        let image = receipt.selected_image(read(frame + 0x80))?;
        let owner = read::<usize>(frame + 0x128);
        let entry = read::<usize>(frame + 0x70);
        if owner == 0 || entry == 0 {
            return None;
        }
        let first = read::<usize>(owner + 0x40);
        let offset = entry.checked_sub(first)?;
        let count = read::<u32>(owner + 0x4c);
        if first == 0
            || !offset.is_multiple_of(0x60)
            || offset / 0x60 >= count as usize
            || count > read::<u32>(owner + 0x48)
        {
            return None;
        }
        let selector = read::<u32>(entry);
        let base = super::base();
        let global = read::<usize>(base + 0x62d16f8);
        let destination = read(entry + 0x10);
        let format = read(entry + 0x40);
        if global == 0
            || selector == u32::MAX
            || selector != read::<u32>(global + 0x98)
            || !super::destination::portable(
                entry,
                destination,
                format,
                read(base + 0x617df58),
                read(base + 0x617df5c),
            )
        {
            return None;
        }
        Some(Request {
            image,
            owner,
            entry,
            id: read(entry + 8),
            selector,
            destination,
            format,
            token: read(entry + 0x58),
            generation: receipt.generation,
            signal: super::signal::current(receipt.renderer, base, super::signal::VK)?,
        })
    }
}

fn available() -> bool {
    ACTIVE.with_borrow(Option::is_none)
}

unsafe extern "system" fn prepare(a: usize, b: usize, c: usize, d: usize) -> usize {
    unsafe {
        let original: Prepare = transmute(super::base() + PREPARE);
        let out = original(a, b, c, d);
        if out == a && a >= 0x4454 {
            let frame = a - 0x4410;
            if super::accepting()
                && available()
                && read::<u32>(frame - 0x40) == 0x0c010501
                && read::<u32>(frame - 0x44) == 0x600a
                && let Some(request) = identify(frame)
                && let Some(capture) = Capture::reserve(frame, request, read(frame - 0x58))
            {
                *((frame - 0x3f) as *mut u8) = RGB10A2;
                ACTIVE.set(Some(capture));
            }
        }
        out
    }
}

// Both the memory (3bb339c) and file (3bb33c4) calls have returned.
// A failed map or zero pitch skips both the codec and job clone. The
// queue passes its own RBP+200h here, even on those paths. A nested
// queue must leave the outer reservation and its token alone.
fn retire(context: usize) -> bool {
    Capture::take_if(|cap| cap.frame.checked_add(0x200) == Some(context))
        .is_some_and(|cap| matches!(cap.phase, Phase::Staged(_)))
}

unsafe extern "system" fn flush(context: usize) {
    if retire(context) {
        super::loss(super::Loss::VulkanOwner);
    }
    unsafe {
        let original: Flush = transmute(super::base() + FLUSH);
        original(context);
    }
}

unsafe extern "system" fn render(a: usize, b: usize, c: usize, d: usize, e: usize) -> usize {
    unsafe {
        let original: Create = transmute(super::base() + CREATE);
        let out = original(a, b, c, d, e);
        if let Some(mut capture) = Capture::take_if(|cap| {
            cap.phase == Phase::Prepared
                && c == cap.frame + 0x88
                && a == cap.frame + 0x4410
                && d == cap.frame + 0x118
        }) {
            *((c - 0x88 - 0x3f) as *mut u8) = RGBA8;
            if out != 0 && read::<u8>(out + 0x29) == RGB10A2 {
                capture.phase = Phase::Rendered(out);
                ACTIVE.set(Some(capture));
            }
        }
        out
    }
}

unsafe fn match_render(a: usize, c: usize) -> Option<Capture> {
    let frame = c.checked_sub(0x170)?;
    let capture =
        Capture::take_if(|cap| cap.frame == frame && matches!(cap.phase, Phase::Rendered(_)))?;
    if a != frame + 0x4410 || capture.request.generation != EPOCH.load(Ordering::Acquire) {
        return None;
    }
    unsafe {
        (capture.phase == Phase::Rendered(read(frame + 0x118))
            && read::<[u32; 2]>(c + 0x10) == capture.extent
            && read::<u32>(c + 0x28) == 0x01010501
            && read::<u32>(c + 0x24) == 0xa000
            && identify(frame) == Some(capture.request))
        .then_some(capture)
    }
}

unsafe extern "system" fn staging(a: usize, b: usize, c: usize, d: usize, e: usize) -> usize {
    unsafe {
        let original: Create = transmute(super::base() + CREATE);
        let Some(mut capture) = match_render(a, c) else {
            return original(a, b, c, d, e);
        };
        *((c + 0x29) as *mut u8) = RGB10A2;
        let out = original(a, b, c, d, e);
        *((c + 0x29) as *mut u8) = RGBA8;
        if out != 0 && read::<u8>(out + 0x29) == RGB10A2 && read::<u8>(out + 0x2b) & 1 != 0 {
            capture.phase = Phase::Staged(out);
            ACTIVE.set(Some(capture));
        }
        out
    }
}

unsafe fn encode(
    texture: usize,
    range: usize,
    pitch: u32,
    run: impl FnOnce(usize, usize, u32) -> u8,
) -> u8 {
    unsafe {
        if read::<u8>(texture + 0x29) != RGB10A2 {
            return run(texture, range, pitch);
        }
        let Some(mut capture) = Capture::take_if(|cap| {
            cap.phase == Phase::Staged(texture) && cap.pair() == Some(range)
        }) else {
            return 0;
        };
        if !capture.fill(texture, range, pitch, capture.request.token) {
            super::loss(super::Loss::VulkanLayout);
            return 0;
        }
        let mut desc = MaybeUninit::<[usize; 6]>::uninit();
        let local = desc.as_mut_ptr().cast::<u8>();
        std::ptr::copy_nonoverlapping(texture as *const u8, local, 0x30);
        *local.add(0x29) = RGBA8;
        let pair = [capture.pixels.as_ptr() as usize, capture.pixels.len()];
        run(
            local as usize,
            pair.as_ptr() as usize,
            capture.extent[0] * 4,
        )
    }
}

unsafe extern "system" fn webp(a: usize, b: usize, c: usize, d: u32, e: u8) -> u8 {
    unsafe {
        let original: Webp = transmute(super::base() + WEBP);
        encode(b, c, d, |desc, pair, pitch| {
            original(a, desc, pair, pitch, e)
        })
    }
}

unsafe extern "system" fn png(a: usize, b: usize, c: usize, d: u32) -> u8 {
    unsafe {
        let original: Png = transmute(super::base() + PNG);
        encode(b, c, d, |desc, pair, pitch| original(a, desc, pair, pitch))
    }
}

// This is the last descriptor clone before the engine publishes the job.
// Only BG3 dispatches its callback and releases its allocation.
unsafe extern "system" fn deferred(dest: usize, source: usize) -> usize {
    unsafe {
        let original: CloneDesc = transmute(super::base() + CLONE);
        let out = original(dest, source);
        if out == dest {
            convert_job(dest, source);
        }
        out
    }
}

unsafe fn convert_job(dest: usize, source: usize) {
    unsafe {
        if dest < 0x20 || source < 0xa8 || read::<u8>(dest + 0x29) != RGB10A2 {
            return;
        }
        let pair = source + 0x68;
        let Some(mut capture) = Capture::take_if(|cap| {
            matches!(cap.phase, Phase::Staged(_)) && cap.pair() == Some(pair)
        }) else {
            return;
        };
        let job = dest - 0x20;
        let owned = read::<usize>(job + 0x10);
        let len = read::<usize>(job + 0x18);
        let pitch = read::<u32>(source + 0x30);
        if owned == 0
            || len != read::<usize>(pair + 8)
            || owned != read::<usize>(source - 0x10)
            || owned.abs_diff(read::<usize>(pair)) < len
            || !capture.fill(dest, pair, pitch, read(job + 8))
        {
            super::loss(super::Loss::VulkanLayout);
            return;
        }
        let row = capture.extent[0] as usize * 4;
        for (y, line) in capture.pixels.chunks_exact(row).enumerate() {
            std::ptr::copy_nonoverlapping(
                line.as_ptr(),
                (owned + y * pitch as usize) as *mut u8,
                row,
            );
        }
        *((dest + 0x29) as *mut u8) = RGBA8;
    }
}

#[cfg(test)]
mod tests;
