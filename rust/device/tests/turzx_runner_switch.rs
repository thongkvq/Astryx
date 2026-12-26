//! Doi giao dien / huong / anh tinh <-> video khi dang chay: man cu phai duoc
//! dong, man moi mo lai sach (xoa lop phu cu), khong de hai giao dien chong nhau.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use astryx_device::clock::FakeClock;
use astryx_device::io::Clock;
use astryx_device::turzx::ScreenError;
use astryx_device::turzx_runner::{RunnerHost, StopSignal, TurzxRunner, TurzxScreen};
use astryx_render::pil::Image;
use astryx_render::turzx::Renderer;
use serde_json::{json, Value};

struct NeverStop {
    clock: Arc<FakeClock>,
}

impl StopSignal for NeverStop {
    fn is_set(&self) -> bool {
        false
    }

    fn wait(&self, seconds: f64) {
        self.clock.sleep(seconds);
    }
}

struct LogScreen {
    id: usize,
    log: Arc<Mutex<Vec<String>>>,
}

impl LogScreen {
    fn push(&self, what: &str) {
        self.log
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(format!("{id}:{what}", id = self.id));
    }
}

impl TurzxScreen for LogScreen {
    fn open(&mut self) -> Result<String, ScreenError> {
        self.push("open");
        Ok(format!("fw{}", self.id))
    }

    fn close(&mut self) {
        self.push("close");
    }

    fn brightness(&mut self, level: i64) -> Result<Vec<u8>, ScreenError> {
        self.push(&format!("brightness:{level}"));
        Ok(Vec::new())
    }

    fn show_landscape(
        &mut self,
        img: &Image,
        fmt: &str,
        quality: i64,
    ) -> Result<Vec<u8>, ScreenError> {
        self.push(&format!("show:{fmt}:{quality}:{}x{}", img.width(), img.height()));
        Ok(Vec::new())
    }

    fn start_stream(
        &mut self,
        fps: i64,
        brightness: Option<i64>,
    ) -> Result<i64, ScreenError> {
        self.push(&format!(
            "start_stream:{fps}:{}:{}",
            brightness.map(|b| b.to_string()).unwrap_or_else(|| "None".to_string()),
            4096
        ));
        Ok(4096)
    }

    fn feed(&mut self, chunk: &[u8], last: bool) -> Result<i64, ScreenError> {
        self.push(&format!("feed:{}:{}", chunk.len(), last));
        Ok(0)
    }

    fn stream_status(&mut self) -> Result<i64, ScreenError> {
        Ok(0)
    }

    fn clear_overlay(&mut self) -> Result<(), ScreenError> {
        self.push("clear_overlay");
        Ok(())
    }
}

fn project_root() -> std::path::PathBuf {
    let mut p = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    p.push("..");
    p.push("..");
    p
}

fn layout(name: &str, orient: &str) -> Value {
    json!({
        "name": name,
        "orient": orient,
        "background": {"type": "color", "value": "#102030"},
        "widgets": []
    })
}

fn video_layout(name: &str, path: &str) -> Value {
    json!({
        "name": name,
        "orient": "landscape",
        "background": {"type": "video", "value": path, "fit": "cover"},
        "widgets": []
    })
}

fn cfg(active: &str, layouts: Value) -> Value {
    json!({
        "turzx": {
            "enabled": true,
            "brightness": 70,
            "rotate": 0,
            "fps": 2,
            "quota_state": "",
            "active": active,
            "layouts": layouts
        }
    })
}

#[test]
fn doi_giao_dien_nhieu_lan_doi_huong_va_anh_tinh_video() {
    let root = project_root();
    let target = root.join("rust").join("target");
    let _ = std::fs::create_dir_all(&target);
    let video = target.join(format!(
        "parity-dev-runner-switch-{}.h264",
        std::process::id()
    ));
    std::fs::write(&video, vec![7u8; 9000]).expect("tao video gia");

    let config = Arc::new(Mutex::new(cfg(
        "a",
        json!({
            "a": layout("Giao diện A", "landscape"),
            "b": layout("Giao diện B", "landscape"),
            "p": layout("Giao diện dọc", "portrait"),
            "v": video_layout("Video", &video.to_string_lossy()),
        }),
    )));
    let screen_log = Arc::new(Mutex::new(Vec::<String>::new()));
    let screen_count = Arc::new(AtomicUsize::new(0));
    let clock = Arc::new(FakeClock::at(0.0));

    let host = RunnerHost {
        cfg_applied: {
            let config = Arc::clone(&config);
            Box::new(move || config.lock().unwrap_or_else(|e| e.into_inner()).clone())
        },
        cfg_draft: {
            let config = Arc::clone(&config);
            Box::new(move || config.lock().unwrap_or_else(|e| e.into_inner()).clone())
        },
        cfg_version: None,
        feed: Box::new(|_| Ok((json!({"cpu_temp": 50.0}), json!({})))),
        screen_factory: {
            let screen_log = Arc::clone(&screen_log);
            let screen_count = Arc::clone(&screen_count);
            Box::new(move || {
                let id = screen_count.fetch_add(1, Ordering::SeqCst);
                Ok(Box::new(LogScreen {
                    id,
                    log: Arc::clone(&screen_log),
                }) as Box<dyn TurzxScreen>)
            })
        },
        log: Box::new(|_| {}),
    };
    let renderer = Renderer::new(&root, root.join("turzx").join("fonts"));
    let runner = TurzxRunner::new(host, renderer, clock.clone());
    let stop = NeverStop {
        clock: Arc::clone(&clock),
    };
    let set_cfg = |v: Value| {
        *config.lock().unwrap_or_else(|e| e.into_inner()) = v;
    };
    let lines = || {
        screen_log
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    };

    // 1) Giao dien A: man 0, frames.
    runner.step(&stop);
    assert_eq!(screen_count.load(Ordering::SeqCst), 1);
    assert_eq!(runner.info()["active"], "a");
    let log1 = lines();
    assert!(log1.contains(&"0:open".to_string()), "{log1:?}");
    assert!(log1.contains(&"0:clear_overlay".to_string()), "xoa lop cu: {log1:?}");
    assert!(log1.contains(&"0:brightness:70".to_string()), "{log1:?}");
    assert!(log1.iter().any(|l| l.starts_with("0:show:jpeg:90:1280x720")), "{log1:?}");

    // 2) Doi sang giao dien B: man 0 phai dong, man 1 mo lai va xoa lop cu.
    set_cfg(cfg("b", {
        let cur = config.lock().unwrap_or_else(|e| e.into_inner()).clone();
        cur["turzx"]["layouts"].clone()
    }));
    runner.step(&stop);
    assert_eq!(screen_count.load(Ordering::SeqCst), 2);
    assert_eq!(runner.info()["active"], "b");
    let log2 = lines();
    assert!(log2.contains(&"0:close".to_string()), "dong man cu: {log2:?}");
    assert!(log2.contains(&"1:clear_overlay".to_string()), "xoa khung cu: {log2:?}");
    assert!(log2.iter().any(|l| l.starts_with("1:show:jpeg:90:1280x720")), "{log2:?}");

    // 3) Doi huong doc: man 2 mo lai sach, anh gui van 1280x720 (transport xoay).
    set_cfg(cfg("p", {
        let cur = config.lock().unwrap_or_else(|e| e.into_inner()).clone();
        cur["turzx"]["layouts"].clone()
    }));
    runner.step(&stop);
    assert_eq!(screen_count.load(Ordering::SeqCst), 3);
    let log3 = lines();
    assert!(log3.contains(&"1:close".to_string()), "{log3:?}");
    assert!(log3.contains(&"2:clear_overlay".to_string()), "{log3:?}");
    assert!(log3.iter().any(|l| l.starts_with("2:show:jpeg:90:1280x720")), "{log3:?}");

    // 4) Chuyen sang video: man 3 stream, man 2 dong; khong con lop PNG cu.
    set_cfg(cfg("v", {
        let cur = config.lock().unwrap_or_else(|e| e.into_inner()).clone();
        cur["turzx"]["layouts"].clone()
    }));
    runner.step(&stop);
    assert_eq!(screen_count.load(Ordering::SeqCst), 4);
    let log4 = lines();
    assert!(log4.contains(&"2:close".to_string()), "{log4:?}");
    assert!(log4.iter().any(|l| l.starts_with("3:start_stream:25:70:")), "{log4:?}");
    assert!(log4.iter().any(|l| l.starts_with("3:show:png:90:1280x720")), "{log4:?}");
    assert!(log4.iter().any(|l| l.starts_with("3:feed:")), "{log4:?}");
    assert_eq!(runner.info()["mode"], "stream");

    // 5) Quay lai anh tinh: man 4 frames, man 3 dong, xoa lop phu cua stream.
    set_cfg(cfg("a", {
        let cur = config.lock().unwrap_or_else(|e| e.into_inner()).clone();
        cur["turzx"]["layouts"].clone()
    }));
    runner.step(&stop);
    assert_eq!(screen_count.load(Ordering::SeqCst), 5);
    let log5 = lines();
    assert!(log5.contains(&"3:close".to_string()), "{log5:?}");
    assert!(log5.contains(&"4:clear_overlay".to_string()), "{log5:?}");
    assert!(log5.iter().any(|l| l.starts_with("4:show:jpeg:90:1280x720")), "{log5:?}");
    assert_eq!(runner.info()["mode"], "frames");
    assert_eq!(runner.info()["active"], "a");

    runner.close_screen();
    let _ = std::fs::remove_file(&video);
}
