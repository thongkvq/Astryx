//! Test bo ma hoa JPEG cua man LCD (`astryx_device::jpeg`).
//!
//! Kiem: baseline SOF0, 4:2:0 (Y 2x2, Cb/Cr 1x1), component ID 1,2,3,
//! bang luong tu chuan libjpeg/Pillow theo cong thuc chat luong, khong
//! progressive, va `patch_jfif_component_ids` dung tung byte.

use astryx_device::jpeg::{encode, encode_luma, encode_rotated90_rgb, patch_jfif_component_ids};

/// Thu tu zigzag chuan JPEG (vi tri byte trong DQT -> chi so bang tu nhien).
const ZIGZAG: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27,
    20, 13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51,
    58, 59, 52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

/// Bang luong tu sang (Annex K, thu tu tu nhien).
const LUMA_BASE: [u16; 64] = [
    16, 11, 10, 16, 24, 40, 51, 61, 12, 12, 14, 19, 26, 58, 60, 55, 14, 13, 16, 24, 40, 57, 69,
    56, 14, 17, 22, 29, 51, 87, 80, 62, 18, 22, 37, 56, 68, 109, 103, 77, 24, 35, 55, 64, 81,
    104, 113, 92, 49, 64, 78, 87, 103, 121, 120, 101, 72, 92, 95, 98, 112, 100, 103, 99,
];

/// Bang luong tu mau (Annex K, thu tu tu nhien).
const CHROMA_BASE: [u16; 64] = [
    17, 18, 24, 47, 99, 99, 99, 99, 18, 21, 26, 66, 99, 99, 99, 99, 24, 26, 56, 99, 99, 99, 99,
    99, 47, 66, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
    99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
];

fn expected_table(base: &[u16; 64], quality: u8) -> Vec<u8> {
    let q = quality.clamp(1, 100) as u32;
    let scale = if q < 50 { 5000 / q } else { 200 - q * 2 };
    ZIGZAG
        .iter()
        .map(|&i| {
            let v = (base[i] as u32 * scale + 50) / 100;
            v.clamp(1, 255) as u8
        })
        .collect()
}

fn parse_dqt(data: &[u8]) -> Vec<(u8, Vec<u8>)> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i + 3 < data.len() {
        if data[i] != 0xFF {
            i += 1;
            continue;
        }
        let mut j = i + 1;
        while j < data.len() && data[j] == 0xFF {
            j += 1;
        }
        if j + 2 >= data.len() {
            break;
        }
        let m = data[j];
        if m == 0xD8 || m == 0xD9 || m == 0x01 || (0xD0..=0xD7).contains(&m) {
            i = j + 1;
            continue;
        }
        if m == 0x00 {
            i = j + 1;
            continue;
        }
        let seg = ((data[j + 1] as usize) << 8) | data[j + 2] as usize;
        if m == 0xDA {
            break;
        }
        if m == 0xDB {
            let mut p = j + 3;
            let end = (j + 1 + seg).min(data.len());
            while p + 65 <= end {
                let tq = data[p] & 15;
                out.push((tq, data[p + 1..p + 65].to_vec()));
                p += 65;
            }
        }
        i = j + 1 + seg;
    }
    out
}

struct Markers {
    sof0: Option<(u8, u16, u16, Vec<(u8, u8, u8)>)>,
    sos_ids: Vec<u8>,
    progressive: bool,
}

fn parse_markers(data: &[u8]) -> Markers {
    let mut m = Markers {
        sof0: None,
        sos_ids: Vec::new(),
        progressive: false,
    };
    let mut i = 0usize;
    while i + 3 < data.len() {
        if data[i] != 0xFF {
            i += 1;
            continue;
        }
        let mut j = i + 1;
        while j < data.len() && data[j] == 0xFF {
            j += 1;
        }
        if j + 2 >= data.len() {
            break;
        }
        let code = data[j];
        if code == 0xD8 || code == 0xD9 || code == 0x01 || (0xD0..=0xD7).contains(&code) {
            i = j + 1;
            continue;
        }
        if code == 0x00 {
            i = j + 1;
            continue;
        }
        let seg = ((data[j + 1] as usize) << 8) | data[j + 2] as usize;
        if code == 0xC2 {
            m.progressive = true;
        }
        if code == 0xC0 && j + 10 < data.len() {
            let prec = data[j + 3];
            let h = ((data[j + 4] as u16) << 8) | data[j + 5] as u16;
            let w = ((data[j + 6] as u16) << 8) | data[j + 7] as u16;
            let nc = data[j + 8] as usize;
            let mut comps = Vec::new();
            for c in 0..nc {
                let o = j + 9 + c * 3;
                if o + 3 <= data.len() {
                    comps.push((data[o], data[o + 1], data[o + 2]));
                }
            }
            m.sof0 = Some((prec, h, w, comps));
        }
        if code == 0xDA && j + 4 < data.len() {
            let nc = data[j + 3] as usize;
            for c in 0..nc {
                let o = j + 4 + c * 2;
                if o < data.len() {
                    m.sos_ids.push(data[o]);
                }
            }
        }
        i = j + 1 + seg;
    }
    m
}

fn test_rgb(w: u32, h: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity((w * h * 3) as usize);
    for y in 0..h {
        for x in 0..w {
            out.push(((x * 3 + y * 5) & 255) as u8);
            out.push(((x * 7 + y * 11) & 255) as u8);
            out.push(((x * 13 + y * 17) & 255) as u8);
        }
    }
    out
}

#[test]
fn jpeg_baseline_420_component_id_123() {
    let (w, h) = (48u32, 32u32);
    let rgb = test_rgb(w, h);
    let jpg = encode(&rgb, w, h, 85).expect("encode");
    assert_eq!(&jpg[..2], &[0xFF, 0xD8], "phai bat dau bang SOI");
    assert_eq!(&jpg[jpg.len() - 2..], &[0xFF, 0xD9], "phai ket thuc bang EOI");
    let m = parse_markers(&jpg);
    assert!(!m.progressive, "khong duoc progressive");
    let (prec, hh, ww, comps) = m.sof0.expect("co SOF0");
    assert_eq!(prec, 8);
    assert_eq!((ww, hh), (w as u16, h as u16));
    assert_eq!(comps.len(), 3);
    // 4:2:0: Y 2x2, Cb 1x1, Cr 1x1; luong tu 0,1,1; ID 1,2,3 (sau patch).
    assert_eq!(comps[0], (1, 0x22, 0));
    assert_eq!(comps[1], (2, 0x11, 1));
    assert_eq!(comps[2], (3, 0x11, 1));
    assert_eq!(m.sos_ids, vec![1, 2, 3]);
    // Giai ma duoc, kich thuoc khong doi.
    let img = image::load_from_memory(&jpg).expect("decode");
    assert_eq!((img.width(), img.height()), (w, h));
}

#[test]
fn jpeg_quality_80_van_4420() {
    // Crate mac dinh 4:4:4 khi quality >= 90; phai giu 4:2:0 o moi muc.
    for q in [10u8, 50, 75, 89, 90, 95, 100] {
        let rgb = test_rgb(32, 24);
        let jpg = encode(&rgb, 32, 24, q).expect("encode");
        let m = parse_markers(&jpg);
        let (_, _, _, comps) = m.sof0.expect("SOF0");
        assert_eq!(comps[0].1, 0x22, "q={q}");
        assert_eq!(comps[1].1, 0x11, "q={q}");
        assert_eq!(comps[2].1, 0x11, "q={q}");
    }
}

#[test]
fn jpeg_dqt_theo_chuan_pillow_libjpeg() {
    let rgb = test_rgb(16, 16);
    for q in [1u8, 10, 25, 50, 75, 85, 90, 95, 100] {
        let jpg = encode(&rgb, 16, 16, q).expect("encode");
        let dqt = parse_dqt(&jpg);
        assert_eq!(dqt.len(), 2, "phai co 2 bang luong tu (q={q})");
        let luma = dqt.iter().find(|(id, _)| *id == 0).expect("luma").1.clone();
        let chroma = dqt.iter().find(|(id, _)| *id == 1).expect("chroma").1.clone();
        assert_eq!(luma, expected_table(&LUMA_BASE, q), "luma q={q}");
        assert_eq!(chroma, expected_table(&CHROMA_BASE, q), "chroma q={q}");
    }
}

#[test]
fn jpeg_quality_kep_1_100() {
    let rgb = test_rgb(16, 16);
    let q0 = encode(&rgb, 16, 16, 0).expect("q0");
    let q1 = encode(&rgb, 16, 16, 1).expect("q1");
    let q200 = encode(&rgb, 16, 16, 200).expect("q200");
    let q100 = encode(&rgb, 16, 16, 100).expect("q100");
    assert_eq!(q0, q1);
    assert_eq!(q200, q100);
}

#[test]
fn jpeg_anh_xam_1_component_id_1() {
    let gray: Vec<u8> = (0..32 * 16).map(|i| (i * 7) as u8).collect();
    let jpg = encode_luma(&gray, 32, 16, 70).expect("encode luma");
    let m = parse_markers(&jpg);
    let (_, _, _, comps) = m.sof0.expect("SOF0");
    assert_eq!(comps.len(), 1);
    assert_eq!(comps[0].0, 1, "ID component xam cung phai la 1");
    assert_eq!(m.sos_ids, vec![1]);
    let dqt = parse_dqt(&jpg);
    // jpeg-encoder luon ghi ca 2 DQT; anh xam chi dung bang 0 (giong Pillow).
    let luma = dqt
        .iter()
        .find(|(id, _)| *id == 0)
        .expect("luma")
        .1
        .clone();
    assert_eq!(luma, expected_table(&LUMA_BASE, 70));
}

#[test]
fn jpeg_tham_so_sai_tra_loi_khong_panic() {
    let rgb = test_rgb(8, 8);
    assert!(encode(&rgb, 0, 8, 50).is_err());
    assert!(encode(&rgb, 8, 0, 50).is_err());
    assert!(encode(&rgb, 8, 9, 50).is_err());
    assert!(encode(&rgb[..rgb.len() - 1], 8, 8, 50).is_err());
    assert!(encode(&rgb, 65501, 1, 50).is_err());
    assert!(encode_luma(&[0u8; 4], 3, 2, 50).is_err());
}

#[test]
fn patch_jfif_component_ids_doi_0_1_2_thanh_1_2_3() {
    // SOF0: FF C0 len(2) prec=8 h=16 w=16 n=3, 3 component (id, hv, tq)
    let mut sof = vec![
        0xFF, 0xC0, 0x00, 0x11, 0x08, 0x00, 0x10, 0x00, 0x10, 0x03, 0x00, 0x22, 0x00, 0x01,
        0x11, 0x01, 0x02, 0x11, 0x01,
    ];
    let mut sos = vec![
        0xFF, 0xDA, 0x00, 0x0C, 0x03, 0x00, 0x00, 0x01, 0x00, 0x02, 0x00, 0x00, 0x3F, 0x00,
    ];
    let mut data = vec![0xFF, 0xD8];
    data.append(&mut sof);
    data.append(&mut sos);
    data.extend_from_slice(&[0x12, 0x34, 0xFF, 0xD9]);
    patch_jfif_component_ids(&mut data);
    assert_eq!(
        &data[12..21],
        &[0x01, 0x22, 0x00, 0x02, 0x11, 0x01, 0x03, 0x11, 0x01]
    );
    assert_eq!(&data[25..31], &[0x03, 0x01, 0x00, 0x02, 0x00, 0x03]);
    // Goi lai khong doi gi (id 1,2,3 khong bi cong nua).
    let again = data.clone();
    patch_jfif_component_ids(&mut data);
    assert_eq!(data, again);
}

#[test]
fn patch_jfif_bo_marker_nhieu_ff_va_rst() {
    let mut data = vec![0xFF, 0xD8];
    data.extend_from_slice(&[0xFF, 0xE0, 0x00, 0x04, 0xAA, 0xBB]); // APP0
    data.extend_from_slice(&[0xFF, 0xD0, 0xFF, 0xD7]); // RST0..RST7 bo qua
    data.extend_from_slice(&[0xFF, 0xFF, 0xC0, 0x00, 0x0B, 0x08, 0x00, 0x08, 0x00, 0x08, 0x01]);
    data.extend_from_slice(&[0x00, 0x11, 0x00]);
    data.extend_from_slice(&[0xFF, 0xDA, 0x00, 0x08, 0x01, 0x00, 0x00, 0x3F, 0x00]);
    patch_jfif_component_ids(&mut data);
    // offset sau FF FF C0: marker 2 byte + len 2 + [8, h2, w2, n=1, id=...]
    let soff_start = 2 + 6 + 4; // SOI + APP0(6) + 4 byte RST
    let id_off = soff_start + 2 + 2 + 7;
    assert_eq!(data[id_off], 1, "id 0 trong SOF0 sau nhieu FF -> 1");
    let sos_start = data
        .windows(2)
        .position(|w| w == [0xFF, 0xDA])
        .expect("SOS");
    assert_eq!(data[sos_start + 5], 1, "id 0 trong SOS -> 1");
}

#[test]
fn patch_jfif_du_lieu_hong_khong_panic() {
    for mut v in [
        vec![],
        vec![0xFF],
        vec![0xFF, 0xD8, 0xFF],
        vec![0xFF, 0xC0],
        vec![0xFF, 0xC0, 0x00],
        vec![0xFF, 0xC0, 0x00, 0x10],
        vec![0xFF, 0xDA, 0x00, 0x04],
        vec![0xFF, 0xDA, 0x00, 0x04, 0x03],
        vec![0x00, 0xFF, 0xFF, 0xC0, 0xFF, 0xFF],
        vec![0xFF, 0xE0, 0x00, 0x00],
    ] {
        let before = v.clone();
        patch_jfif_component_ids(&mut v);
        if before.is_empty() {
            assert!(v.is_empty());
        }
    }
}

/// Xoay 90 do thuan chieu (ngang w x h -> doc h x w) nhu
/// `image::imageops::rotate90`.
fn rotate90_rgb(src: &[u8], w: usize, h: usize) -> Vec<u8> {
    let mut out = vec![0u8; w * h * 3];
    for y in 0..h {
        for x in 0..w {
            let di = ((x * h + (h - 1 - y)) * 3) as usize;
            let si = (y * w + x) * 3;
            out[di..di + 3].copy_from_slice(&src[si..si + 3]);
        }
    }
    out
}

/// Anh xoay trong luc RGB -> YCbCr phai cho byte y het `encode` tren anh da
/// xoay (giu 4:2:0, chat luong, JFIF nhu cu) voi ca kich thuoc le.
#[test]
fn jpeg_xoay_90_trong_luot_giong_encode_anh_da_xoay() {
    for (w, h) in [(16usize, 16usize), (37, 19), (64, 32), (80, 48)] {
        let mut src = vec![0u8; w * h * 3];
        let mut seed: u32 = 0x1234_5678;
        for b in src.iter_mut() {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            *b = (seed >> 24) as u8;
        }
        let rot = rotate90_rgb(&src, w, h);
        for q in [90u8, 60, 10, 1, 100] {
            let a = encode_rotated90_rgb(&src, w as u32, h as u32, q).unwrap();
            let b = encode(&rot, h as u32, w as u32, q).unwrap();
            assert_eq!(a, b, "khac byte voi {w}x{h} q={q}");
        }
    }
    assert!(encode_rotated90_rgb(&[0u8; 4], 3, 2, 90).is_err());
}
