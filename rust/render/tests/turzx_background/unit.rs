use std::cell::RefCell;
use std::fs;
use std::path::PathBuf;

use image::{codecs::gif::GifEncoder, Delay, Frame, Rgba, RgbaImage};
use serde_json::json;

use super::Renderer;

thread_local! {
    static REPLACE_AFTER_LOAD: RefCell<Option<(PathBuf, Vec<u8>)>> = const { RefCell::new(None) };
}

pub(super) fn after_load(path: &str) {
    REPLACE_AFTER_LOAD.with_borrow_mut(|pending| {
        if pending
            .as_ref()
            .is_some_and(|(file, _)| file.as_os_str() == path)
        {
            let (file, bytes) = pending.take().unwrap();
            fs::write(file, bytes).unwrap();
        }
    });
}

fn gif(colors: &[[u8; 4]]) -> Vec<u8> {
    let mut bytes = Vec::new();
    let frames = colors.iter().map(|&color| {
        Frame::from_parts(
            RgbaImage::from_pixel(1, 1, Rgba(color)),
            0,
            0,
            Delay::from_numer_denom_ms(100, 1),
        )
    });
    GifEncoder::new(&mut bytes).encode_frames(frames).unwrap();
    bytes
}

#[test]
fn background_keeps_selected_frame_when_file_is_replaced_after_load() {
    struct TempFile(PathBuf);
    impl Drop for TempFile {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.0);
        }
    }

    let file = TempFile(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../target")
            .join(format!("turzx-bg-{}.gif", std::process::id())),
    );
    let original = gif(&[[255, 0, 0, 255], [0, 255, 0, 255]]);
    let replaced = gif(&[[0, 0, 255, 255]]);
    assert_ne!(original.len(), replaced.len());
    fs::write(&file.0, original).unwrap();
    let path = file.0.canonicalize().unwrap();
    // Chuan hoa cung cach voi resolve_path, ke ca tren Windows.
    let path = crate::turzx::media::normalize_lexical(&path);
    REPLACE_AFTER_LOAD.set(Some((path.clone(), replaced)));
    let mut renderer = Renderer::new(path.parent().unwrap(), ".");
    let layout = json!({"background": {"type": "gif", "value": path, "fit": "stretch"}});

    let before = renderer.make_background(&layout, 1, 1, 0.15).unwrap();
    assert_eq!(before.data(), &[0, 255, 0, 255]);
    let after = renderer.make_background(&layout, 1, 1, 0.15).unwrap();
    assert_eq!(after.data(), &[0, 0, 255, 255]);
}
