use std::fs;
use std::path::Path;

use astryx_render::turzx::media::{gif_frame_index, load_media_data};
use astryx_render::turzx::Renderer;
use serde_json::{json, Value};

#[test]
fn animation_matches_pillow_frames_and_timing() {
    let expected: Value =
        serde_json::from_str(include_str!("fixtures/anim/expected.json")).unwrap();
    for (name, fixture) in expected.as_object().unwrap() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/anim")
            .join(name);
        let media = load_media_data(path.to_str().unwrap()).unwrap();
        let expected_frames = fixture["frames"].as_array().unwrap();
        let width = fixture["size"][0].as_u64().unwrap() as u32;
        let height = fixture["size"][1].as_u64().unwrap() as u32;
        let tolerance = if fixture["lossy"].as_bool().unwrap() {
            2
        } else {
            0
        };
        let mut renderer = Renderer::new(path.parent().unwrap(), ".");
        let layout = json!({"widgets": [{"id": "anim", "type": "image", "props": {"path": path}}]});
        assert_eq!(media.frames.len(), expected_frames.len(), "{name}");
        assert_eq!(media.durations.len(), expected_frames.len(), "{name}");

        let mut start_ms = 0;
        for (index, (frame, expected)) in media.frames.iter().zip(expected_frames).enumerate() {
            let duration = expected["duration_ms"].as_i64().unwrap();
            assert_eq!(media.durations[index], duration, "{name}: khung {index}");
            assert_eq!(frame.size(), (width, height), "{name}: khung {index}");
            let hex = expected["rgba"].as_str().unwrap();
            assert_eq!(frame.data().len() * 2, hex.len());
            for (offset, &got) in frame.data().iter().enumerate() {
                let want = u8::from_str_radix(&hex[offset * 2..offset * 2 + 2], 16).unwrap();
                assert!(
                    got.abs_diff(want) <= tolerance,
                    "{name}: khung {index}, byte {offset}: Rust {got}, Pillow {want}"
                );
            }
            let t = (start_ms as f64 + 0.5) / 1000.0;
            assert_eq!(gif_frame_index(&media, t).unwrap(), index, "{name}");
            assert_eq!(
                renderer.media_frame_key(&layout, t).unwrap()[0][3],
                index,
                "{name}"
            );
            start_ms += duration;
        }
        let next_loop = (start_ms as f64 + 0.5) / 1000.0;
        assert_eq!(gif_frame_index(&media, next_loop).unwrap(), 0, "{name}");
    }
}

fn apng_with_frames(count: u32) -> Vec<u8> {
    let mut data = Vec::new();
    let mut encoder = png::Encoder::new(&mut data, 1, 1);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_animated(count, 1).unwrap();
    encoder.set_frame_delay(1, 10).unwrap();
    let mut writer = encoder.write_header().unwrap();
    for n in 0..count as u8 {
        writer.write_image_data(&[n, 0, 0, 255]).unwrap();
    }
    writer.finish().unwrap();
    data
}

fn webp_with_frames(count: usize) -> Vec<u8> {
    let fixture = include_bytes!("fixtures/anim/anim_lossless.webp");
    // VP8X va ANIM cua fixture dung truoc ANMF dau.
    let first = fixture.windows(4).position(|tag| tag == b"ANMF").unwrap();
    let length = u32::from_le_bytes(fixture[first + 4..first + 8].try_into().unwrap()) as usize;
    let frame = &fixture[first..first + 8 + length + (length & 1)];
    let mut data = fixture[..first].to_vec();
    for _ in 0..count {
        data.extend_from_slice(frame);
    }
    let riff_size = (data.len() - 8) as u32;
    data[4..8].copy_from_slice(&riff_size.to_le_bytes());
    data
}

fn damage_frame(data: &mut [u8], webp: bool, index: usize) {
    let mut pos = if webp { 12 } else { 8 };
    let mut frame = 0;
    loop {
        let (length, tag) = if webp {
            (
                u32::from_le_bytes(data[pos + 4..pos + 8].try_into().unwrap()),
                &data[pos..pos + 4],
            )
        } else {
            (
                u32::from_be_bytes(data[pos..pos + 4].try_into().unwrap()),
                &data[pos + 4..pos + 8],
            )
        };
        let length = length as usize;
        if matches!(tag, b"ANMF" | b"IDAT" | b"fdAT") {
            if frame == index {
                // WebP: huy chu ky VP8L. APNG: huy header zlib, de nguyen CRC cu.
                let offset = if webp {
                    16 + 8
                } else if tag == b"fdAT" {
                    4
                } else {
                    0
                };
                data[pos + 8 + offset] ^= 0xff;
                return;
            }
            frame += 1;
        }
        pos += 8 + length + if webp { length & 1 } else { 4 };
    }
}

#[test]
fn animation_limits_frames_and_keeps_the_prefix_before_corruption() {
    for webp in [false, true] {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../target")
            .join(format!("turzx-anim-{}-{webp}", std::process::id()));
        struct TempFile(std::path::PathBuf);
        impl Drop for TempFile {
            fn drop(&mut self) {
                let _ = fs::remove_file(&self.0);
            }
        }
        let file = TempFile(path);
        let load = |data: &[u8]| {
            fs::write(&file.0, data).unwrap();
            load_media_data(file.0.to_str().unwrap()).unwrap()
        };
        let data = if webp {
            webp_with_frames(125)
        } else {
            apng_with_frames(125)
        };
        let expected = load(&data);
        assert_eq!(expected.frames.len(), 120);
        for (index, count) in [(3, 3), (120, 120)] {
            let mut damaged = data.clone();
            damage_frame(&mut damaged, webp, index);
            let actual = load(&damaged);
            assert_eq!(actual.frames.len(), count);
            assert_eq!(actual.durations, expected.durations[..count]);
            for (actual, expected) in actual.frames.iter().zip(&expected.frames) {
                assert_eq!(actual.data(), expected.data());
            }
        }
    }
}
