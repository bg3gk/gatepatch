//! CPU model of a synchronous PNG writer. Substitute native COM results,
//! readback and the encoder, retaining the real admission and delivery gates.
use super::*;
use crate::patches::hdr_support::Loss;
use crate::patches::hdr_support::dx::{Native, admit, verify};

#[test]
fn early_skip_late_loss_and_next_capture() {
    for memory in [false, true] {
        let mut entry = [0usize; 12];
        let mut stream = Vec::new();
        let mut renderer = [0usize; 0x4400 / 8];
        let mut stack = [0usize; 24];
        let frame = stack.as_mut_ptr() as usize + 0xb8;
        let mut header = Header([0; 56]);
        let texture = 0x10000usize;
        header.0[..8].copy_from_slice(&texture.to_le_bytes());
        let staging = header.0.as_mut_ptr();
        let mut request = fixture(staging as usize).request;
        request.entry = entry.as_mut_ptr() as usize;
        request.destination = if memory {
            (&raw mut stream) as usize
        } else {
            0
        };
        request.size = [1, 1];
        let mut back = [0x20000usize, 0, 0, 3840 | (2160 << 32)];
        let s = &mut request.surface;
        s.chain = 0x50000;
        s.renderer = renderer.as_mut_ptr() as usize;
        s.back = back.as_mut_ptr() as usize;
        renderer[0x43a8 / 8] = s.chain;
        renderer[0x40 / 8] = 0x0101 << 40;
        let native = Native {
            buffer: back[0],
            device: 5,
            width: 3840,
            height: 2160,
        };
        let mut callbacks = Vec::new();
        for (fault, reason) in [
            (Err(Loss::DxBuffer), Loss::DxBuffer),
            (Err(Loss::DxDevice), Loss::DxDevice),
            (
                Ok(Native {
                    buffer: 0x30000,
                    ..native
                }),
                Loss::DxMismatch,
            ),
        ] {
            for (early, late) in [(true, false), (false, true), (false, true), (false, false)] {
                request.id += 1;
                request.token += 1 << 32;
                entry[11] = request.token;
                stream.clear();
                renderer[0x42d8 / 8] = 0;
                let format = (frame - 0x37) as *mut u8;
                unsafe {
                    format.write(RGBA8);
                    admit(
                        frame,
                        verify(request, if early { fault } else { Ok(native) }),
                    );
                }
                let target = unsafe { format.read() };
                assert_eq!(target, if early { RGBA8 } else { RGB10A2 });
                assert_eq!(ACTIVE.get().is_some(), !early);
                // Model BG3's render/staging allocations and temporary override.
                header.0[0x31] = target;
                stack[0] = staging as usize;
                stack[22] = 0x40000;
                renderer[0x42d8 / 8] = stack[22];
                renderer[0x4390 / 8] = (target as usize) << 16;
                if let Some(mut c) = ACTIVE.get() {
                    c.staging = stack[0];
                    c.render = stack[22];
                    ACTIVE.set(Some(c));
                }
                #[repr(align(8))]
                struct Pixel(u32);
                let mut pixel = Pixel(if early {
                    0xff123456u32
                } else if late {
                    0xffffffff
                } else {
                    0xc0000000
                });
                let address = (&raw mut pixel.0) as usize;
                let code = if early { 28 } else { 24 };
                let mut image = [1usize, 1, code, 4, 4, address];
                let mut scratch = [
                    1usize,
                    4,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    code,
                    image.as_mut_ptr() as usize,
                    address,
                ];
                let mut file = None;
                let result = write(
                    staging.cast(),
                    |c| c.request == request,
                    |local| {
                        assert_eq!(unsafe { local.cast::<u8>().add(0x31).read() }, RGBA8);
                        let hr = finish(0, texture, |c| {
                            assert!(!early);
                            let mut current = request;
                            current.token = entry[11];
                            let now = verify(current, if late { fault } else { Ok(native) });
                            let outcome = unsafe {
                                c.deliver(5, memory, texture, scratch.as_mut_ptr() as usize, now)
                            };
                            assert_eq!(outcome.err(), late.then_some(reason));
                            outcome
                        });
                        if hr < 0 {
                            return 0;
                        }
                        assert_eq!((image[2], scratch[8]), (28, 28));
                        if memory {
                            stream.extend_from_slice(&pixel.0.to_le_bytes());
                        } else {
                            file = Some(pixel.0.to_le_bytes());
                        }
                        1
                    },
                );
                // The queue ignores AL. Its callback cannot prove delivery.
                callbacks.push(entry[11]);
                assert!(ACTIVE.get().is_none());
                assert_eq!(result, u8::from(!late));
                assert_eq!(header.0[0x31], target);
                assert_eq!(entry[11], request.token);
                if late {
                    assert_eq!((image[2], scratch[8], pixel.0), (24, 24, 0xffffffff));
                }
                let expected = (!late)
                    .then_some(if early { 0xff123456u32 } else { 0xff000000 })
                    .map(u32::to_le_bytes);
                assert_eq!(file, if memory { None } else { expected });
                assert_eq!(
                    stream,
                    if memory {
                        expected.as_slice().as_flattened()
                    } else {
                        &[]
                    }
                );
            }
        }
        assert_eq!(callbacks.len(), 12);
        assert!(callbacks.windows(2).all(|w| w[1] == w[0] + (1 << 32)));
    }
}
