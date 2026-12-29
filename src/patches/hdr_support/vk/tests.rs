use super::*;

#[test]
fn signal_and_image_bounds() {
    assert!(compatible(64, 1_000_104_008));
    assert!(!compatible(64, 0));
    assert!(!compatible(58, 1_000_104_008));
    assert!(!compatible(44, 1_000_104_008));
    let mut view = vec![0u8; 0x43d0];
    let mut texture = [0u8; 0x48];
    texture[0x10] = 2;
    texture[0x14] = 1;
    texture[0x29] = RGB10A2;
    texture[0x40] = 7;
    let table = [texture.as_ptr() as usize];
    view[0x42c8..0x42d0].copy_from_slice(&(table.as_ptr() as usize).to_le_bytes());
    view[0x42d0] = 1;
    view[0x42d4] = 1;
    view[0x45] = 1;
    view[0x4390] = RGB10A2;
    view[0x43c0] = 12;
    view[0x43c8] = 13;
    let renderer = view.as_ptr() as usize;
    let receipt = Swapchain {
        renderer,
        generation: EPOCH.load(Ordering::Acquire),
        surface: 12,
        handle: 13,
        extent: [2, 1],
        images: [7; 16],
        count: 1,
    };
    unsafe {
        assert_eq!(receipt.selected_image(renderer), None);
        view[0x46] = 1;
        assert_eq!(receipt.selected_image(renderer), Some(7));
        // An identical handle and image do not revive an older receipt.
        let previous = Swapchain {
            generation: receipt.generation.wrapping_sub(1),
            ..receipt
        };
        assert_eq!(previous.selected_image(renderer), None);
        view[0x45] = 0;
        assert_eq!(receipt.selected_image(renderer), None);
        view[0x45] = 1;
        view[0x43c8] = 0;
        view[0x42d4] = 0;
        assert_eq!(receipt.selected_image(renderer), None);
        view[0x43c8] = 13;
        view[0x42d4] = 1;
        texture[0x40] = 8;
        assert_eq!(receipt.selected_image(renderer), None);
        texture[0x40] = 7;
        assert_eq!(receipt.selected_image(renderer), Some(7));
        view[0x42c0] = 1;
        assert_eq!(receipt.selected_image(renderer), None);
        view[0x42c0] = 0;
        view[0x42d0] = 0;
        assert_eq!(receipt.selected_image(renderer), None);
        view[0x42d0] = 1;
        view[0x42d8] = 1;
        assert_eq!(receipt.selected_image(renderer), None);
    }
    std::hint::black_box((view, table, texture));
}

fn request() -> Request {
    Request {
        owner: 1,
        entry: 2,
        id: 3,
        token: 17,
        selector: 0,
        destination: 0,
        format: u32::MAX,
        generation: EPOCH.load(Ordering::Acquire),
        image: 6,
        signal: super::super::signal::fixture(),
    }
}

#[test]
fn recycled_entry_or_cancelled_token_cannot_match() {
    let r = request();
    for other in [
        Request {
            id: r.id + (1 << 32),
            ..r
        },
        Request {
            token: 0xffc0000000000000,
            ..r
        },
        Request { owner: 7, ..r },
    ] {
        assert!(r != other);
    }
    let mut capture = Capture::reserve(0x1000, r, [2, 1]).unwrap();
    capture.phase = Phase::Rendered(1);
    ACTIVE.set(Some(capture));
    unsafe {
        assert!(match_render(0, 0x1000).is_none());
        assert!(match_render(0, 0x1170).is_none());
    }
    assert!(ACTIVE.take().is_none());
}

const WIDTH: usize = 16;
const HEIGHT: usize = 16;
const ROW: usize = WIDTH * 4;
const PITCH: usize = ROW + 8;
const LEN: usize = PITCH * HEIGHT;

fn put(bytes: &mut [u8], offset: usize, value: usize) {
    bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

fn fixture(
    input: &[u8; LEN],
    frame: &mut [u8; 0x120],
    dest: usize,
    texture: usize,
    stale: bool,
) -> Capture {
    let pair = frame.as_ptr() as usize + 0x110;
    put(frame, 0x110, input.as_ptr() as usize);
    put(frame, 0x118, LEN);
    put(frame, 0xe8, LEN);
    put(frame, 0xf0, PITCH);
    frame[0xd8] = PITCH as u8;
    let r = Request {
        destination: dest,
        ..request()
    };
    let mut cap = Capture::reserve(
        pair + if dest == 0 { 0x1b00 } else { 0x1970 },
        r,
        [WIDTH as u32, HEIGHT as u32],
    )
    .unwrap();
    cap.phase = Phase::Staged(texture);
    if stale {
        cap.request.generation = cap.request.generation.wrapping_sub(1);
    }
    cap
}

fn desc() -> [u8; 0x30] {
    let mut d = [0u8; 0x30];
    d[0x10] = WIDTH as u8;
    d[0x14] = HEIGHT as u8;
    d[0x29] = RGB10A2;
    d
}

fn expected(word: u32, stale: bool) -> Vec<u8> {
    let mut row = word.to_le_bytes().repeat(WIDTH * HEIGHT);
    if stale {
        let rgba = [0, 10, 20, 30].map(|shift| {
            let max = if shift == 30 { 3 } else { 1023 };
            (((word >> shift) & max) as f64 * 255.0 / max as f64).round() as u8
        });
        row = rgba.repeat(WIDTH * HEIGHT);
    } else {
        assert!(super::super::convert(&mut row, WIDTH, HEIGHT, ROW));
    }
    row
}

#[test]
fn reservation_failure_leaves_native_8_bit_route_and_next_request_available() {
    let r = request();
    let mut reserved = false;
    assert!(
        Capture::reserve_with(1, r, [1280, 720], |buf, n| {
            assert_eq!(n, 1280 * 720 * 4);
            reserved = true;
            buf.try_reserve_exact(usize::MAX)
        })
        .is_none()
    );
    assert!(reserved);
    assert!(Capture::reserve(1, r, [0, 1]).is_none());
    assert!(Capture::reserve(1, r, [u32::MAX, u32::MAX]).is_none());
    let mut d = desc();
    d[0x29] = RGBA8;
    let texture = d.as_ptr() as usize;
    unsafe {
        assert_eq!(
            encode(texture, 17, 12, |a, b, c| {
                assert_eq!((a, b, c), (texture, 17, 12));
                1
            }),
            1
        );
    }
    assert!(Capture::reserve(1, r, [1280, 720]).is_some());
}

#[test]
fn skipped_handoff_releases_4k_before_same_or_different_frame() {
    let d = desc();
    let texture = d.as_ptr() as usize;
    let mut frame = [0u8; 0x120];
    let pair = frame.as_ptr() as usize + 0x110;
    for offset in [0, 0x10000] {
        for destination in [0, 1] {
            let src = [0x71; LEN];
            let owner = pair + if destination == 0 { 0x1b00 } else { 0x1970 } + offset;
            for id in [1, 2] {
                assert!(available());
                let mut cap = Capture::reserve(
                    owner,
                    Request {
                        id,
                        destination,
                        ..request()
                    },
                    [3840, 2160],
                )
                .unwrap();
                cap.phase = Phase::Staged(texture);
                assert_eq!(cap.pixels.len(), 33_177_600);
                cap.pixels.fill(0xff);
                ACTIVE.set(Some(cap));
                // Encoder exits without publishing either direct or deferred data.
                assert!(retire(owner + 0x200));
                assert!(available());
                assert!(!retire(owner + 0x200));
                unsafe {
                    assert_eq!(encode(texture, pair, PITCH as u32, |_, _, _| panic!()), 0);
                }
            }
            let next = fixture(&src, &mut frame, destination, texture, false);
            assert_eq!(next.frame + offset, owner);
            let context = next.frame + 0x200;
            ACTIVE.set(Some(next));
            unsafe {
                assert_eq!(
                    encode(texture, pair, PITCH as u32, |_, data, _| {
                        let [rows, len] = read::<[usize; 2]>(data);
                        assert_eq!(
                            std::slice::from_raw_parts(rows as *const u8, len),
                            expected(0x71717171, false)
                        );
                        1
                    }),
                    1
                );
            }
            assert!(!retire(context));
            assert!(available());
        }
    }
}

#[test]
fn nested_queue_cannot_retire_outer_request() {
    fn nested(context: usize) {
        assert!(!available());
        let mut d = desc();
        d[0x29] = RGBA8;
        let texture = d.as_ptr() as usize;
        unsafe {
            assert_eq!(
                encode(texture, 0x10, 64, |t, p, stride| {
                    assert_eq!((t, p, stride), (texture, 0x10, 64));
                    1
                }),
                1
            );
        }
        assert!(!retire(context));
    }
    let d = desc();
    let texture = d.as_ptr() as usize;
    let mut frame = [0u8; 0x120];
    let src = [0x62; LEN];
    let outer = fixture(&src, &mut frame, 0, texture, false);
    let pair = outer.pair().unwrap();
    let context = outer.frame + 0x200;
    ACTIVE.set(Some(outer));
    nested(context - 0x10000);
    assert!(!available());
    unsafe {
        assert_eq!(
            encode(texture, pair, PITCH as u32, |_, data, _| {
                let [rows, len] = read::<[usize; 2]>(data);
                assert_eq!(
                    std::slice::from_raw_parts(rows as *const u8, len),
                    expected(0x62626262, false)
                );
                1
            }),
            1
        );
    }
    assert!(!retire(context));
    assert!(available());
}

#[test]
fn invalid_rows_and_aliased_job_release_without_publishing_rgba8() {
    let d = desc();
    let texture = d.as_ptr() as usize;
    let mut frame = [0u8; 0x120];
    let pair = frame.as_ptr() as usize + 0x110;
    let src = [0x23; LEN];
    ACTIVE.set(Some(fixture(&src, &mut frame, 0, texture, false)));
    unsafe {
        assert_eq!(encode(texture, pair, 1, |_, _, _| panic!()), 0);
    }
    assert!(available());
    let mut job = [0u8; 0x58];
    put(&mut job, 8, 17);
    put(&mut job, 0x10, src.as_ptr() as usize);
    put(&mut job, 0x18, LEN);
    job[0x20..0x50].copy_from_slice(&d);
    let original = job;
    put(&mut frame, 0x98, src.as_ptr() as usize);
    ACTIVE.set(Some(fixture(&src, &mut frame, 1, texture, false)));
    unsafe {
        convert_job(job.as_mut_ptr() as usize + 0x20, pair - 0x68);
    }
    assert!(available());
    assert_eq!(job, original);
    assert_eq!(src, [0x23; LEN]);
}

#[test]
fn direct_current_pair_only_with_padding_and_generation_change() {
    let d = desc();
    let texture = d.as_ptr() as usize;
    let mut frame = [0u8; 0x120];
    let pair = frame.as_ptr() as usize + 0x110;
    let mut calls = 0;
    for (dest, stale, word) in [
        (0, true, 0x81828183u32),
        (1, false, 0xfedcba98),
        (0, false, 0x89abcdef),
    ] {
        let src: [u8; LEN] = word.to_le_bytes().repeat(LEN / 4).try_into().unwrap();
        let cap = fixture(&src, &mut frame, dest, texture, stale);
        ACTIVE.set(Some(cap));
        unsafe {
            assert_eq!(
                encode(texture, pair - 16, PITCH as u32, |_, _, _| panic!(
                    "wrong pair"
                )),
                0
            );
            assert_eq!(
                encode(texture, pair, PITCH as u32, |local, rows, pitch| {
                    calls += 1;
                    assert_ne!(local, texture);
                    assert_eq!(read::<u8>(local + 0x29), RGBA8);
                    assert_eq!(pitch, ROW as u32);
                    let [data, len] = read::<[usize; 2]>(rows);
                    assert_ne!(data, src.as_ptr() as usize);
                    assert_eq!(len, ROW * HEIGHT);
                    assert_eq!(
                        std::slice::from_raw_parts(data as *const u8, len),
                        expected(word, stale)
                    );
                    0
                }),
                0
            );
            assert_eq!(
                encode(texture, pair, PITCH as u32, |_, _, _| panic!("duplicate")),
                0
            );
        }
        assert_eq!(src.as_slice(), word.to_le_bytes().repeat(LEN / 4));
        assert_eq!(d[0x29], RGB10A2);
    }
    assert_eq!(calls, 3);
}

#[test]
fn deferred_job_uses_its_own_rows_and_preserves_padding() {
    for (stale, token, word) in [
        (true, 17, 0x12345678u32),
        (false, 17, 0x81234567),
        (false, 18, 0xfedcba98),
    ] {
        let src: [u8; LEN] = word.to_le_bytes().repeat(LEN / 4).try_into().unwrap();
        let mut copy = src;
        let mut frame = [0u8; 0x120];
        let mut job = [0u8; 0x58];
        let source = frame.as_ptr() as usize + 0xa8;
        let dest = job.as_mut_ptr() as usize + 0x20;
        let owned = copy.as_mut_ptr() as usize;
        put(&mut frame, 0x98, owned);
        put(&mut job, 8, token);
        put(&mut job, 0x10, owned);
        put(&mut job, 0x18, LEN);
        job[0x20..0x50].copy_from_slice(&desc());
        let capture = fixture(&src, &mut frame, 1, 1, stale);
        let context = capture.frame + 0x200;
        ACTIVE.set(Some(capture));
        unsafe {
            convert_job(dest, source - 8);
            assert_eq!(job[0x49], RGB10A2);
            assert_eq!(copy, src);
            convert_job(dest, source);
            assert_eq!(job[0x49], RGBA8);
            convert_job(dest, source);
        }
        let packed = expected(word, stale || token != 17);
        for (y, line) in copy.as_chunks::<PITCH>().0.iter().enumerate() {
            assert_eq!(&line[..ROW], &packed[y * ROW..][..ROW]);
            assert_eq!(&line[ROW..], &src[y * PITCH + ROW..][..PITCH - ROW]);
        }
        assert_eq!(job[8] as usize, token);
        assert!(!retire(context));
        assert!(ACTIVE.take().is_none());
    }
}
