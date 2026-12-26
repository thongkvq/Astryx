//! Hoi quy mui gio cho man TURZX that: `Devices::ensure_turzx` phai dung gio
//! dia phuong (o day UTC+7) khi ve khung va ghi moc thoi gian vao goi gui man.
//!
//! Kich ban: `Controller` voi `DeviceSet` gia (bus bulk TURZX gia), dong ho co
//! dinh 03:41 UTC ngay 2026-12-26, nguon bao `tz_offset_secs = 25200`, bo cuc
//! chi co widget dong ho `%H:%M`. Chay runner THAT cua `ensure_turzx` (khong
//! thay `RunnerHost`/`Renderer` bang ban gia) qua `turzx_apply` +
//! `step_runners`, bat goi ghi len bus, roi so voi khung ve tham chieu cung
//! cau hinh/dong ho voi lech +25200 va lech 0. Bo `.with_tz(...)` trong
//! `ensure_turzx` thi khung runner ve/gui la gio UTC nen test nay do.

use astryx::api::Backend;
use astryx::backend::devices::DeviceSet;
use astryx::backend::files::NoPicker;
use astryx::backend::sensor_merge::SensorConfig;
use astryx::backend::source::LiveSource;
use astryx::backend::{Controller, ControllerOptions};
use astryx_device::clock::FakeClock;
use astryx_device::fake::{
    FakeBulkBus, FakeBulkDevice, FakeHidBus, FakeOp, FakeReply, FakeScript,
};
use astryx_device::io::{DeviceKind, WriteGate};
use astryx_render::pil::Mode;
use astryx_render::turzx::Renderer;
use serde_json::{json, Map, Value};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const TZ_VN: i64 = 25200;
// 2026-12-26 03:41:00 UTC = 10:41:00 UTC+7 (cung khung gio bao loi 03:41/10:41).
const WALL: f64 = 1_798_256_460.0;

static SEQ: AtomicUsize = AtomicUsize::new(1);

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."))
}

fn temp_dir(tag: &str) -> PathBuf {
    let base = repo_root()
        .join("rust")
        .join("target")
        .join("turzx-timezone-tests");
    let _ = fs::create_dir_all(&base);
    let p = base.join(format!(
        "{}_{}_{}",
        tag,
        std::process::id(),
        SEQ.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = fs::remove_dir_all(&p);
    let _ = fs::create_dir_all(&p);
    p
}

/// Nguon gia co dinh: chi can gio + mui gio (bo cuc chi co widget dong ho).
struct TzsSource;

impl LiveSource for TzsSource {
    fn read_sensor_parts(&self, _cfg: &SensorConfig) -> Value {
        Value::Object(Map::new())
    }
    fn now(&self) -> f64 {
        WALL
    }
    fn mono(&self) -> f64 {
        0.0
    }
    fn tz_offset_secs(&self) -> i64 {
        TZ_VN
    }
    fn aquasuite_running(&self) -> bool {
        false
    }
}

fn cfg_json() -> Value {
    json!({
        "turzx": {
            "enabled": true,
            "brightness": 80,
            "rotate": 0,
            "fps": 2,
            "quota_state": "",
            "active": "l1",
            "layouts": {
                "l1": {
                    "name": "TZ test",
                    "orient": "landscape",
                    "background": {"type": "color", "value": "#101820", "fit": "cover"},
                    "widgets": [
                        {
                            "id": "clk",
                            "type": "clock",
                            "x": 40,
                            "y": 240,
                            "w": 1200,
                            "h": 240,
                            "z": 1,
                            "props": {
                                "format": "%H:%M",
                                "size": 180,
                                "font": "ChakraPetch-Bold",
                                "color": "#f4f7fc"
                            }
                        }
                    ]
                }
            }
        }
    })
}

/// Phan hoi gia cho moi lenh ghi: truoc het la reply sync (byte 0 = 10,
/// byte 1 = 0xC8, firmware o byte 8..), may lenh khac chi can reply[1] = 0xC8.
fn ok_reply() -> Vec<u8> {
    let mut r = vec![0u8; 512];
    r[0] = 10; // CMD_SYNC
    r[1] = 0xC8; // REPLY_OK
    r[8..8 + 15].copy_from_slice(b"turzx_0001_0015");
    r
}

/// Khung + goi ma runner that se gui cho man voi cung cau hinh, dong ho, mui
/// gio va layout; tra ve byte ghi USB day du (512 header + JPEG).
fn expected_frame_write(root: &PathBuf, layout: &Value, tz: i64) -> Vec<u8> {
    let font_dir = root.join("turzx").join("fonts");
    let mut renderer = Renderer::new(root, &font_dir).with_tz(tz);
    // Runner truyen data that tu feed_build, nhung widget dong ho khong doc
    // nguon nao; labels cung khong dung. Giu rong de tai lap dung anh.
    let labels = Value::Object(Map::new());
    let img = renderer
        .render(
            layout,
            &Value::Object(Map::new()),
            None,
            Some((1280, 720)),
            false,
            WALL,
            Some(&labels),
        )
        .expect("ve khung tham chieu");
    let send = astryx_render::turzx::transport_image_cow(&img, 0).expect("transport anh");
    assert_eq!(send.mode(), Mode::Rgb);
    assert_eq!((send.width(), send.height()), (1280, 720));
    // Runner goi show_landscape(..., "jpeg", STREAM_QUALITY = 90); man that ma
    // hoa xoay 90 do thuan chieu bang `astryx_device::jpeg`.
    let blob = astryx_device::jpeg::encode_rotated90_rgb(
        send.data(),
        send.width(),
        send.height(),
        90,
    )
    .expect("ma hoa JPEG");
    assert!(
        blob.len() <= astryx_core::turzx_proto::MAX_PAYLOAD,
        "JPEG vuot MAX_PAYLOAD ({} byte), khung tham chieu khong con la lan ma hoa dau",
        blob.len()
    );
    let ts = astryx_core::turzx_proto::ms_since_midnight(WALL, tz);
    astryx_core::turzx_proto::show_landscape(
        &blob,
        astryx_core::turzx_proto::CMD_JPEG as i64,
        ts,
    )
    .expect("dong goi man TURZX")
}

/// Cac lan ghi man that (bo goi 512 byte command).
fn bulk_writes(bus: &FakeBulkBus) -> Vec<Vec<u8>> {
    bus.ops()
        .into_iter()
        .filter_map(|o| match o {
            FakeOp::Write { data, .. } => Some(data),
            _ => None,
        })
        .collect()
}

#[test]
fn khung_turzx_that_dung_gio_dia_phuong_utc7() {
    let root = repo_root();
    let dir = temp_dir("utc7");
    // Ghi cau hinh vao data_dir de `Controller::with_devices` doc dung layout.
    fs::write(
        dir.join("config.json"),
        serde_json::to_string_pretty(&cfg_json()).expect("json cfg"),
    )
    .expect("ghi config.json");

    let gate = WriteGate::closed();
    gate.allow(DeviceKind::Turzx);
    let mut script = FakeScript::new();
    script.on_write(&[], FakeReply::Ok(ok_reply()));
    let bulk = Arc::new(FakeBulkBus::with_devices(
        gate.clone(),
        vec![FakeBulkDevice::new(0x1CBE, 0x0050, 0)
            .with_endpoints(Some(1), Some(0x81))
            .with_script(script)],
    ));
    let clock = Arc::new(FakeClock::new(WALL, 0.0));
    let set = DeviceSet::attached(
        Arc::new(FakeHidBus::new(gate.clone())),
        bulk.clone(),
        clock,
        gate,
        false,
    )
    .with_manual_runners();
    let mut opts = ControllerOptions::new(&root, &dir);
    opts.legacy_config = None;
    opts.log_file = None;
    opts.version = "1.2.3".to_string();
    let ctrl = Controller::with_devices(opts, Arc::new(TzsSource), set)
        .expect("tao controller co thiet bi gia");
    ctrl.set_picker(Arc::new(NoPicker));

    // Bat runner that cua `ensure_turzx` qua API (che do manual: khong mo luong).
    let applied_res = ctrl.call("turzx_apply", &[]).expect("goi turzx_apply");
    assert_eq!(
        applied_res.get("ok").and_then(Value::as_bool),
        Some(true),
        "turzx_apply: {applied_res}"
    );

    // Layout da ap dung, giong cai runner that doc tu `applied["turzx"]`.
    let applied = ctrl.applied_snapshot();
    let section = applied
        .get("turzx")
        .expect("applied co turzx");
    let mut wrapper = json!({"turzx": section});
    astryx_core::turzx_cfg::fill_cfg(&mut wrapper).expect("fill_cfg");
    let t = &wrapper["turzx"];
    let active = t["active"].as_str().expect("active").to_string();
    let layout = t["layouts"][active].clone();

    let expected7 = expected_frame_write(&root, &layout, TZ_VN);
    let expected0 = expected_frame_write(&root, &layout, 0);
    assert_ne!(
        expected7, expected0,
        "khung UTC+7 va UTC phai khac nhau (dong ho 10:41 khac 03:41)"
    );

    // Buoc runner that theo dieu kien, co han (khong ngu co dinh).
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut found: Option<Vec<u8>> = None;
    while Instant::now() < deadline {
        ctrl.step_runners(1);
        if let Some(hit) = bulk_writes(&bulk)
            .into_iter()
            .find(|d| {
                d.len() > astryx_core::turzx_proto::REPLY_SIZE
                    && d[512] == 0xFF
                    && d[513] == 0xD8
            })
        {
            found = Some(hit);
            break;
        }
        std::thread::yield_now();
    }
    let actual = found.expect("runner that khong gui khung JPEG nao trong han");
    let info = ctrl.call("turzx_info", &[]).expect("goi turzx_info");
    assert_eq!(
        info.get("connected").and_then(Value::as_bool),
        Some(true),
        "runner chua mo duoc man: {info}"
    );
    assert_eq!(
        actual, expected7,
        "khung/goi runner that ghi ra phai ung voi gio dia phuong UTC+7 (10:41)"
    );
    assert_ne!(
        actual, expected0,
        "khung runner that khong duoc la khung UTC (03:41)"
    );

    // Don dep: dung runner + xoa thu muc tam.
    ctrl.shutdown();
    let _ = fs::remove_dir_all(&dir);
}
