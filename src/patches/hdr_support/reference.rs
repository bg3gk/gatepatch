use super::convert;

// ST 2084 in double precision, followed by a separate matrix and
// equal-luminance gamut reduction. No production table or filter calls.
fn reference(code: [u32; 3]) -> [u8; 3] {
    let [r, g, b] = code.map(|c| {
        let e = (f64::from(c) / 1023.).powf(1. / 78.84375);
        let p = (e - 0.8359375).max(0.) / (18.8515625 - 18.6875 * e);
        10_000. * p.powf(1. / 0.1593017578125) / 203.
    });
    let linear = [
        1.660491 * r - 0.587641 * g - 0.072850 * b,
        -0.124550 * r + 1.132900 * g - 0.008349 * b,
        -0.018151 * r - 0.100579 * g + 1.118730 * b,
    ];
    let y = linear[0] * 0.2126 + linear[1] * 0.7152 + linear[2] * 0.0722;
    if y <= 0. {
        return [0; 3];
    }
    let bias = -linear.into_iter().fold(0., f64::min);
    let gamut = linear.map(|v| (v + bias) * y / (y + bias));
    let peak = gamut.into_iter().fold(0., f64::max);
    let exposure = if peak <= 0.65 {
        1.
    } else {
        (1. - 0.35 * 0.35 / (peak - 0.30)) / peak
    };
    gamut.map(|v| {
        let x = v * exposure;
        let encoded = if x <= 0.0031308 {
            12.92 * x
        } else {
            1.055 * x.powf(1. / 2.4) - 0.055
        };
        (encoded * 255.).round() as u8
    })
}

#[test]
fn reference_ramp() {
    for n in 0u32..1024 {
        for rgb @ [r, g, b] in [
            [n, n, n],
            [n, 0, 0],
            [0, n, 0],
            [0, 0, n],
            [n, 1023 - n, n / 2],
        ] {
            let mut got = (r | g << 10 | b << 20 | (n % 4) << 30).to_le_bytes();
            assert!(convert(&mut got, 1, 1, 4));
            for (a, b) in reference(rgb).into_iter().zip(got) {
                assert!(a.abs_diff(b) <= 1)
            }
            assert_eq!(got[3], (n % 4 * 85) as u8);
        }
    }
}
#[test]
fn row_padding_and_invalid_extents() {
    let mut rows = [0x33; 24];
    let input = rows;
    assert!(!convert(&mut rows, 3, 2, 11));
    assert!(!convert(&mut rows, usize::MAX, 2, 12));
    assert!(!convert(&mut rows, 2, 3, 12));
    assert_eq!(rows, input);
    assert!(convert(&mut rows, 2, 2, 12));
    for offset in [8, 20] {
        assert_eq!(rows[offset..offset + 4], [0x33; 4])
    }
}
