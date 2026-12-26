//! Duong anh `Screen::show_pil_landscape` (runner truyen thang
//! `astryx_render::pil::Image`) phai gui y byte voi `show_landscape` RGBA.
use astryx_device::clock::FakeClock;
use astryx_device::fake::{FakeBulkBus, FakeBulkDevice, FakeOp, FakeReply, FakeScript};
use astryx_device::io::{DeviceKind, WriteGate};
use astryx_device::turzx::Screen;
use astryx_render::pil::{Image as PilImage, Mode};

const W: u32 = 1280;
const H: u32 = 720;

fn open_screen() -> (Screen, FakeBulkBus) {
    let gate = WriteGate::default();
    gate.allow(DeviceKind::Turzx);
    let mut reply = vec![0u8; 512];
    reply[0] = 10; // CMD_SYNC
    reply[1] = 0xC8; // REPLY_OK
    reply[8..8 + 15].copy_from_slice(b"turzx_0001_0015");
    let mut script = FakeScript::new();
    script.on_write(&[], FakeReply::Ok(reply));
    let bus = FakeBulkBus::with_devices(
        gate,
        vec![FakeBulkDevice::new(0x1CBE, 0x0050, 0)
            .with_endpoints(Some(1), Some(0x81))
            .with_script(script)],
    );
    let mut screen = Screen::new(Box::new(bus.clone()), std::sync::Arc::new(FakeClock::at(0.0)), 0);
    screen.open().expect("open");
    (screen, bus)
}

fn last_write(bus: &FakeBulkBus) -> Vec<u8> {
    bus.ops()
        .into_iter()
        .rev()
        .find_map(|o| match o {
            FakeOp::Write { data, .. } => Some(data),
            _ => None,
        })
        .expect("co lenh ghi")
}

fn rgb_pattern() -> Vec<u8> {
    let mut v = vec![0u8; (W * H * 3) as usize];
    for y in 0..H as usize {
        for x in 0..W as usize {
            let o = (y * W as usize + x) * 3;
            v[o] = (x % 256) as u8;
            v[o + 1] = (y % 256) as u8;
            v[o + 2] = ((x + y) % 256) as u8;
        }
    }
    v
}

fn to_rgba(rgb: &[u8], alpha: u8) -> Vec<u8> {
    let mut out = vec![0u8; (W * H * 4) as usize];
    for (i, px) in rgb.chunks_exact(3).enumerate() {
        out[i * 4] = px[0];
        out[i * 4 + 1] = px[1];
        out[i * 4 + 2] = px[2];
        out[i * 4 + 3] = alpha;
    }
    out
}

#[test]
fn show_pil_landscape_giong_show_landscape_jpeg_va_png() {
    let rgb = rgb_pattern();
    let rgba_img = image::RgbaImage::from_raw(W, H, to_rgba(&rgb, 255)).unwrap();
    let pil_rgb = PilImage::from_raw(Mode::Rgb, W, H, rgb.clone()).unwrap();
    let pil_rgba = PilImage::from_raw(Mode::Rgba, W, H, to_rgba(&rgb, 255)).unwrap();
    let gray: Vec<u8> = rgb.chunks_exact(3).map(|p| p[1]).collect();
    let pil_l = PilImage::from_raw(Mode::L, W, H, gray.clone()).unwrap();
    let mut gray_rgba = vec![0u8; (W * H * 4) as usize];
    for (i, g) in gray.iter().enumerate() {
        gray_rgba[i * 4] = *g;
        gray_rgba[i * 4 + 1] = *g;
        gray_rgba[i * 4 + 2] = *g;
        gray_rgba[i * 4 + 3] = 255;
    }
    let gray_img = image::RgbaImage::from_raw(W, H, gray_rgba).unwrap();

    for fmt in ["jpeg", "png"] {
        for q in [90i64, 50] {
            if fmt == "png" && q == 50 {
                continue;
            }
            // RGBA: hai duong phai ra cung byte tren man.
            let (mut s1, b1) = open_screen();
            s1.show_landscape(&rgba_img, fmt, q).expect("show rgba");
            let (mut s2, b2) = open_screen();
            s2.show_pil_landscape(&pil_rgba, fmt, q).expect("show pil rgba");
            assert_eq!(last_write(&b1), last_write(&b2), "RGBA {fmt} q{q}");

            // RGB: chi duong pil co (duong show_landscape nhan RgbaImage).
            let (mut s3, b3) = open_screen();
            s3.show_pil_landscape(&pil_rgb, fmt, q).expect("show pil rgb");
            assert_eq!(last_write(&b1), last_write(&b3), "RGB {fmt} q{q}");

            // L: show_landscape voi RGBA xam lap phai khop pil L.
            let (mut s4, b4) = open_screen();
            s4.show_landscape(&gray_img, fmt, q).expect("show gray rgba");
            let (mut s5, b5) = open_screen();
            s5.show_pil_landscape(&pil_l, fmt, q).expect("show pil l");
            assert_eq!(last_write(&b4), last_write(&b5), "L {fmt} q{q}");
        }
    }
}
