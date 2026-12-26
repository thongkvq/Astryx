use std::fs::{self, File};
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use astryx_render::pil::{io, Mode};
use astryx_render::turzx::media::{load_media_data, Media};
use image::{DynamicImage, ImageFormat};

struct TestFile(PathBuf);

impl TestFile {
    fn new(name: &str) -> Self {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../target")
            .join(format!("media-limit-{}-{name}", std::process::id()));
        Self(path)
    }

    fn load(&self) -> Option<Media> {
        load_media_data(self.0.to_str().unwrap())
    }
}

impl Drop for TestFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

// Mot o 1x1 moi khung; kich thuoc canvas quyet dinh bo nho RGBA.
fn gif(width: u16, height: u16, count: usize, corrupt: Option<usize>) -> Vec<u8> {
    let mut data = b"GIF89a".to_vec();
    data.extend_from_slice(&width.to_le_bytes());
    data.extend_from_slice(&height.to_le_bytes());
    data.extend_from_slice(&[0x80, 0, 0, 0, 0, 0, 255, 32, 16]);
    for frame in 0..count {
        let delay = (frame % 30) as u8;
        let flags = (((frame % 3 + 1) as u8) << 2) | (frame % 2) as u8;
        data.extend_from_slice(&[0x21, 0xF9, 4, flags, delay, 0, 0, 0]);
        data.push(0x2C);
        data.extend_from_slice(&((frame as u16) % width).to_le_bytes());
        data.extend_from_slice(&[0, 0, 1, 0, 1, 0, 0]);
        let min_code = if corrupt == Some(frame) { 1 } else { 2 };
        // LZW gom clear, chi so mau va end.
        let color = ((frame + frame / 3) % 2) as u8;
        data.extend_from_slice(&[min_code, 2, 0x44 | (color << 3), 1, 0]);
    }
    data.push(0x3B);
    data
}

fn check_prefix(file: &TestFile, data: &[u8], expected: &[io::GifFrame]) {
    let limited = io::decode_gif_limited(data, 120).unwrap();
    fs::write(&file.0, data).unwrap();
    let media = file.load().unwrap();
    assert_eq!(limited.len(), expected.len());
    assert_eq!(media.frames.len(), expected.len());
    assert_eq!(media.durations.len(), expected.len());
    for (index, (actual, reference)) in limited.iter().zip(expected).enumerate() {
        assert_eq!(actual.image.size(), reference.image.size());
        assert_eq!(actual.image.mode(), Mode::Rgba);
        assert_eq!(actual.image.data(), reference.image.data());
        assert_eq!(actual.duration_ms, reference.duration_ms);
        assert_eq!(media.frames[index].data(), reference.image.data());
        let duration = match reference.duration_ms {
            0 => 100,
            ms => i64::from(ms).max(20),
        };
        assert_eq!(media.durations[index], duration);
    }
}

#[test]
fn media_limit_gif_long_and_short_match_full_decoder() {
    let file = TestFile::new("frames.gif");
    for count in [1, 12, 120, 200] {
        let data = gif(17, 5, count, None);
        let expected = io::decode_gif(&data).unwrap();
        assert_eq!(expected.len(), count);
        check_prefix(&file, &data, &expected[..count.min(120)]);
    }
}

#[test]
fn media_limit_gif_corrupt_frame_keeps_prefix() {
    let file = TestFile::new("corrupt.gif");
    let data = gif(17, 5, 12, Some(5));
    let expected = io::decode_gif(&gif(17, 5, 5, None)).unwrap();
    assert!(io::decode_gif(&data).is_err());
    check_prefix(&file, &data, &expected);

    let data = gif(17, 5, 12, Some(0));
    assert!(io::decode_gif_limited(&data, 120).is_err());
    fs::write(&file.0, &data).unwrap();
    assert!(file.load().is_none());
}

#[test]
fn media_limit_gif_prefix_fits_when_all_frames_would_exceed_one_gib() {
    let (width, height, count) = (800, 600, 600usize);
    let rgba_bytes = usize::from(width) * usize::from(height) * 4;
    assert!(rgba_bytes * count > 1024 * 1024 * 1024);
    let file = TestFile::new("large.gif");
    fs::write(&file.0, gif(width, height, count, None)).unwrap();
    let media = file.load().unwrap();
    assert_eq!(media.frames.len(), 120);
    assert_eq!(media.frames.last().unwrap().data().len(), rgba_bytes);
    assert_eq!(media.durations[119], 290);
}

#[test]
fn media_limit_sparse_non_image_is_rejected_quickly() {
    let file = TestFile::new("sparse");
    let mut handle = File::create(&file.0).unwrap();
    handle.write_all(b"not an image").unwrap();
    handle.set_len(3 * 1024 * 1024 * 1024).unwrap();
    drop(handle);
    let start = Instant::now();
    assert!(file.load().is_none());
    assert!(start.elapsed() < Duration::from_secs(2));
}

#[test]
fn media_limit_supported_still_images_and_oversized_png() {
    // Duoi tep khac dinh dang de kiem tra nhan dang theo byte dau.
    let file = TestFile::new("still.bin");
    for format in [
        ImageFormat::Jpeg,
        ImageFormat::Bmp,
        ImageFormat::WebP,
        ImageFormat::Png,
    ] {
        let mut data = Cursor::new(Vec::new());
        DynamicImage::new_rgb8(2, 3).write_to(&mut data, format).unwrap();
        let expected = io::decode(data.get_ref()).unwrap().convert(Mode::Rgba);
        fs::write(&file.0, data.get_ref()).unwrap();
        let media = file.load().unwrap();
        assert_eq!(media.frames.len(), 1);
        assert_eq!(media.frames[0].size(), expected.size());
        assert_eq!(media.frames[0].data(), expected.data());
        assert_eq!(media.durations, [100]);
    }
    File::options()
        .write(true)
        .open(&file.0)
        .unwrap()
        .set_len(256 * 1024 * 1024 + 1)
        .unwrap();
    assert!(file.load().is_none());
}
