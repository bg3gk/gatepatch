//! BG3 renders its private screenshot targets in RGBA8 even for HDR10.
//! Preserve PQ precision on those two targets, then convert the writer's
//! private CPU copy once. Neither the back buffer nor Present is modified.

use super::signal::{self, RGB10A2, bytes, dword, ptr, word};
use super::{Loss, RGBA8};
use std::{cell::Cell, mem::transmute};
use windows::{
    Win32::Graphics::{
        Direct3D11::{D3D11_TEXTURE2D_DESC, ID3D11Texture2D},
        Dxgi::IDXGISwapChain,
    },
    core::Interface,
};
mod writer;

const CREATE: usize = 0x40ca2c0;
const READ: usize = 0x42aab40;
const COMMAND: usize = 0x40f9f00;
const FILE: usize = 0x40c53f0;
const MEMORY: usize = 0x40c49c0;

pub fn hooks() -> Vec<(usize, usize, usize)> {
    vec![
        (0x3bb27a2, COMMAND, begin as *const () as usize),
        (0x3bb2ee1, FILE, writer::file as *const () as usize),
        (0x3bb2eaf, MEMORY, writer::memory as *const () as usize),
        (0x3bb2920, CREATE, create::<true> as *const () as usize),
        (0x3bb2aa9, CREATE, create::<false> as *const () as usize),
        (0x40c54a3, READ, read::<false> as *const () as usize),
        (0x40c4a6d, READ, read::<true> as *const () as usize),
    ]
}

const E_FAIL: i32 = 0x80004005u32 as i32;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Surface {
    renderer: usize,
    chain: usize,
    back: usize,
    signal: signal::Signal,
}

fn surface(renderer: usize) -> Option<Surface> {
    let base = super::base();
    let table = ptr(renderer)?;
    let chain = ptr(renderer + 0x43a8)?;
    let index = dword(renderer + 0x42c0)?;
    // Host owns slot +48. Validate the two calls made by the capture loop.
    if table != base + 0x58ef4c8
        || ptr(table + 0x28)? != base + 0x4090c60
        || ptr(table + 0x30)? != base + 0x408bd30
        || index >= 16
    {
        return None;
    }
    let back = ptr(ptr(renderer + 0x42c8)? + 8 * index as usize)?;
    if bytes(back + 0x31)? != [RGB10A2] {
        return None;
    }
    Some(Surface {
        renderer,
        chain,
        back,
        signal: signal::current(renderer, base, signal::DX)?,
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Native {
    buffer: usize,
    device: usize,
    width: u32,
    height: u32,
}

fn native(chain: usize) -> Result<Native, Loss> {
    // The renderer owns the chain for this command. Release temporary COM
    // references immediately so that they cannot prevent a later resize.
    let raw = chain as *mut std::ffi::c_void;
    unsafe {
        let swap = IDXGISwapChain::from_raw_borrowed(&raw).ok_or(Loss::DxBuffer)?;
        let buffer: ID3D11Texture2D = swap.GetBuffer(0).map_err(|_| Loss::DxBuffer)?;
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        buffer.GetDesc(&mut desc);
        if desc.ArraySize != 1
            || desc.MipLevels != 1
            || desc.SampleDesc.Count != 1
            || desc.Format.0 != gatekit_capture::surface::DXGI_RGB10A2
            || desc.Width == 0
            || desc.Height == 0
        {
            return Err(Loss::DxMismatch);
        }
        Ok(Native {
            buffer: buffer.as_raw() as usize,
            device: buffer.GetDevice().map_err(|_| Loss::DxDevice)?.as_raw() as usize,
            width: desc.Width,
            height: desc.Height,
        })
    }
}

// The queue reuses the same slot for consecutive captures. Recheck the ID,
// callback token, destination and surface generation at readback.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Request {
    owner: usize,
    entry: usize,
    id: usize,
    selector: u32,
    destination: usize,
    format: u32,
    token: usize,
    size: [u32; 2],
    options: u32,
    surface: Surface,
}

type Probe = Result<(Request, Native), Loss>;

fn request(frame: usize) -> Probe {
    let r = pending(frame).ok_or(Loss::DxMismatch)?;
    verify(r, native(r.surface.chain))
}

fn verify(r: Request, probe: Result<Native, Loss>) -> Probe {
    let s = r.surface;
    let n = probe?;
    if ptr(s.back) != Some(n.buffer)
        || dword(s.back + 0x18) != Some(n.width)
        || dword(s.back + 0x1c) != Some(n.height)
        || ptr(s.renderer + 0x43a8) != Some(s.chain)
        || !signal::active(s.renderer)
    {
        return Err(Loss::DxMismatch);
    }
    Ok((r, n))
}

fn pending(frame: usize) -> Option<Request> {
    let base = super::base();
    let owner = ptr(frame + 0x90)?;
    let entry = ptr(frame + 0x50)?;
    let slot = entry.checked_sub(ptr(owner + 0x40)?)?;
    let count = dword(owner + 0x4c)?;
    let selector = dword(entry)?;
    if count > dword(owner + 0x48)?
        || !slot.is_multiple_of(0x60)
        || slot / 0x60 >= count as usize
        || selector > i32::MAX as u32
        || selector >= dword(owner + 0x24)?
        || selector != dword(ptr(base + 0x6047f98)? + 0x98)?
    {
        return None;
    }
    let renderer = ptr(ptr(owner + 0x18)? + 8 * selector as usize)?;
    let destination = word(entry + 0x10)?;
    let format = dword(entry + 0x40)?;
    let size = [dword(entry + 0x30)?, dword(entry + 0x34)?];
    if !size.iter().all(|v| (1..=16384).contains(v))
        || !super::destination::portable(
            entry,
            destination,
            format,
            dword(base + 0x5ef4ae8)?,
            dword(base + 0x5ef4aec)?,
        )
    {
        return None;
    }
    Some(Request {
        owner,
        entry,
        id: word(entry + 8)?,
        selector,
        destination,
        format,
        token: word(entry + 0x58)?,
        size,
        options: dword(entry + 0x38)?,
        surface: surface(renderer)?,
    })
}

#[derive(Clone, Copy)]
struct Capture {
    request: Request,
    native: Native,
    frame: usize,
    render: usize,
    staging: usize,
    writing: bool,
}

thread_local! {
    static ACTIVE: Cell<Option<Capture>> = const { Cell::new(None) };
}

unsafe extern "system" fn begin(cmd: usize, size: usize, alignment: usize) -> usize {
    let alloc: unsafe extern "system" fn(usize, usize, usize) -> usize =
        unsafe { transmute(super::base() + COMMAND) };
    let result = unsafe { alloc(cmd, size, alignment) };
    ACTIVE.set(None);
    let frame = cmd - 0x43e8;
    if super::accepting() && size == 1 && alignment == 1 && bytes(frame - 0x37) == Some([RGBA8]) {
        unsafe { admit(frame, request(frame)) };
    }
    result
}

unsafe fn admit(frame: usize, probe: Probe) {
    if let Ok((request, native)) = probe
        && word(request.surface.renderer + 0x42d8) == Some(0)
    {
        ACTIVE.set(Some(Capture {
            request,
            native,
            frame,
            render: 0,
            staging: 0,
            writing: false,
        }));
        // This stack byte feeds the temporary renderer override as well as
        // the first descriptor. The game caches it before the create call.
        unsafe { ((frame - 0x37) as *mut u8).write(RGB10A2) };
    }
}

type Create = unsafe extern "system" fn(usize, usize, usize, usize, usize) -> usize;

unsafe extern "system" fn create<const FIRST: bool>(
    cmd: usize,
    name: usize,
    desc: usize,
    data: usize,
    info: usize,
) -> usize {
    let original: Create = unsafe { transmute(super::base() + CREATE) };
    let frame = cmd - 0x43e0;
    let Some(mut c) = ACTIVE.get().filter(|c| c.frame == frame && !c.writing) else {
        return unsafe { original(cmd, name, desc, data, info) };
    };
    // The engine moves the descriptor's allocation. Replace only the format
    // byte on the command stack and keep all native ownership changes.
    let change = !FIRST
        && desc == frame + 0xb8
        && info == frame + 0x1a0
        && bytes(desc + 0x29) == Some([RGBA8]);
    if change {
        unsafe { ((desc + 0x29) as *mut u8).write(RGB10A2) };
    }
    let result = unsafe { original(cmd, name, desc, data, info) };
    if FIRST {
        c.render = result;
        unsafe { ((frame - 0x37) as *mut u8).write(RGBA8) };
    } else {
        c.staging = result;
        if change {
            unsafe { ((desc + 0x29) as *mut u8).write(RGBA8) };
        }
    }
    ACTIVE.set(Some(c));
    result
}

impl Capture {
    fn with_writer(mut self, call: impl FnOnce() -> u8) -> u8 {
        self.writing = true;
        ACTIVE.set(Some(self));
        let result = call();
        // A writer can return before readback. Retire the request either way.
        ACTIVE.set(None);
        result
    }

    fn current(&self, device: usize, memory: bool, now: (Request, Native)) -> bool {
        self.native.device == device
            && (self.request.destination != 0) == memory
            && now == (self.request, self.native)
    }
}

unsafe fn convert_scratch(scratch: usize, size: [u32; 2]) -> Option<()> {
    if word(scratch)? != 1 || dword(scratch + 0x40)? != 24 {
        return None;
    }
    let image = ptr(scratch + 0x48)?;
    let [width, height] = size.map(|v| v as usize);
    let pitch = word(image + 0x18)?;
    let len = word(image + 0x20)?;
    let pixels = ptr(image + 0x28)?;
    if dword(image + 0x10)? != 24
        || word(image)? != width
        || word(image + 8)? != height
        || pitch < width * 4
        || pitch > 0x20000
        || len != pitch * height
        || ptr(scratch + 0x50)? != pixels
        || word(scratch + 8)? != len
    {
        return None;
    }
    // Readback has unmapped the GPU resource. This single-image ScratchImage
    // is owned by the writer, with four bytes per pixel in both layouts.
    let data = unsafe { std::slice::from_raw_parts_mut(pixels as *mut u8, len) };
    if !super::convert(data, width, height, pitch) {
        return None;
    }
    unsafe {
        ((scratch + 0x40) as *mut u32).write(28);
        ((image + 0x10) as *mut u32).write(28);
    }
    Some(())
}

fn finish(hr: i32, texture: usize, convert: impl FnOnce(Capture) -> Result<(), Loss>) -> i32 {
    let Some(capture) = ACTIVE.get().filter(|c| c.writing) else {
        return hr;
    };
    ACTIVE.set(None);
    // A stale 10-bit capture must never reach an 8-bit encoder. Use the
    // existing failure route for cleanup and completion, once per request.
    if hr < 0 {
        super::loss(Loss::DxReadback);
        return hr;
    }
    let result = if ptr(capture.staging) == Some(texture) {
        convert(capture)
    } else {
        Err(Loss::DxMismatch)
    };
    if let Err(reason) = result {
        super::loss(reason);
        E_FAIL
    } else {
        hr
    }
}

unsafe extern "system" fn read<const MEMORY_OUTPUT: bool>(
    device: usize,
    context: usize,
    texture: usize,
    scratch: usize,
) -> i32 {
    let original: unsafe extern "system" fn(usize, usize, usize, usize) -> i32 =
        unsafe { transmute(super::base() + READ) };
    let hr = unsafe { original(device, context, texture, scratch) };
    finish(hr, texture, |c| unsafe {
        c.deliver(device, MEMORY_OUTPUT, texture, scratch, request(c.frame))
    })
}

impl Capture {
    unsafe fn deliver(
        self,
        device: usize,
        memory: bool,
        texture: usize,
        scratch: usize,
        probe: Probe,
    ) -> Result<(), Loss> {
        if !self.current(device, memory, probe?)
            || ptr(self.frame - 8) != Some(self.render)
            || ptr(self.frame - 0xb8) != Some(self.staging)
            || ptr(self.staging) != Some(texture)
            || ptr(self.request.surface.renderer + 0x42d8) != Some(self.render)
            || bytes(self.request.surface.renderer + 0x4392) != Some([RGB10A2])
            || bytes(self.staging + 0x31) != Some([RGB10A2])
        {
            return Err(Loss::DxMismatch);
        }
        unsafe { convert_scratch(scratch, self.request.size) }.ok_or(Loss::DxScratch)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) fn fixture(staging: usize) -> Capture {
        let surface = Surface {
            renderer: 1,
            chain: 2,
            back: 3,
            signal: signal::fixture(),
        };
        let request = Request {
            owner: 1,
            entry: 2,
            id: 1,
            selector: 0,
            destination: 3,
            format: 4,
            token: 5,
            size: [426, 240],
            options: 0,
            surface,
        };
        Capture {
            request,
            native: Native {
                buffer: 4,
                device: 5,
                width: 3840,
                height: 2160,
            },
            frame: 0,
            render: 1,
            staging,
            writing: false,
        }
    }

    #[test]
    fn reused_entry_and_replaced_surface_are_stale() {
        let c = fixture(0);
        let r = c.request;
        assert!(c.current(5, true, (r, c.native)));
        assert!(!c.current(6, true, (r, c.native)));
        assert!(!c.current(5, false, (r, c.native)));
        for changed in [
            Native {
                buffer: 99,
                ..c.native
            },
            Native {
                device: 99,
                ..c.native
            },
        ] {
            assert!(!c.current(5, true, (r, changed)));
        }
        for changed in [
            Request { id: 2, ..r },
            Request { token: 9, ..r },
            Request {
                surface: Surface {
                    chain: 99,
                    ..r.surface
                },
                ..r
            },
        ] {
            assert!(!c.current(5, true, (changed, c.native)));
        }
    }

    #[test]
    fn failure_cancellation_and_repeated_readbacks() {
        let texture = 0x10000usize;
        let capture = fixture((&texture as *const usize) as usize);
        assert_eq!(capture.with_writer(|| 0), 0);
        assert!(ACTIVE.get().is_none());
        capture.with_writer(|| {
            assert_eq!(finish(-9, texture, |_| panic!("failed readback")), -9);
            assert!(ACTIVE.get().is_none());
            0
        });
        capture.with_writer(|| {
            assert_eq!(finish(0, texture, |_| Err(Loss::DxMismatch)), E_FAIL);
            assert!(ACTIVE.get().is_none());
            0
        });
        for _ in 0..2 {
            capture.with_writer(|| {
                assert_eq!(finish(0, texture + 8, |_| panic!("wrong texture")), E_FAIL);
                assert!(ACTIVE.get().is_none());
                0
            });
            capture.with_writer(|| {
                assert_eq!(finish(0, texture, |_| Ok(())), 0);
                assert_eq!(finish(0, texture, |_| panic!("duplicate")), 0);
                1
            });
        }
    }

    #[test]
    fn only_private_packed_input_is_converted_once() {
        #[repr(align(8))]
        struct Pixels([u32; 4]);
        let mut pixels = Pixels([0xc0000000, 0x12345678, 0xc0000000, 0x87654321]);
        let address = pixels.0.as_mut_ptr() as usize;
        let mut image = [1usize, 2, 24, 8, 16, address];
        let mut scratch = [
            1usize,
            16,
            0,
            0,
            0,
            0,
            0,
            0,
            24,
            image.as_mut_ptr() as usize,
            address,
        ];
        let at = scratch.as_mut_ptr() as usize;
        unsafe {
            assert!(convert_scratch(at, [2, 2]).is_none());
            assert!(convert_scratch(at, [1, 2]).is_some());
            assert_eq!(image[2], 28);
            assert_eq!(scratch[8], 28);
            assert_eq!(pixels.0, [0xff000000, 0x12345678, 0xff000000, 0x87654321]);
            assert!(convert_scratch(at, [1, 2]).is_none());
        }
    }
}
