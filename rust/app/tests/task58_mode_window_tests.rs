//! Task 58 (phần A): quyết định backend thật/mẫu, mốc đếm 12 s của cửa sổ đầu,
//! cờ chờ dọn xong (WM_ENDSESSION) và thông báo khay — thuần, chạy trên Linux.

use astryx::mode::{decide_mode, use_live_backend, AppMode};
use astryx::tray::update_check_message;
use astryx::window_state::{
    run_quit_and_wait, DoneLatch, Phase, UiCfg, UiCommand, WindowMachine, RELOAD_AFTER_SECS,
};
use serde_json::json;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

fn cfg() -> UiCfg {
    UiCfg {
        close_to_tray: true,
        tray_release_ui: true,
    }
}

#[test]
fn use_live_backend_du_to_hop_va_fixture_serve_full() {
    assert!(!use_live_backend(AppMode::Trial, false));
    assert!(use_live_backend(AppMode::Trial, true));
    assert!(use_live_backend(AppMode::Full, false));
    assert!(use_live_backend(AppMode::Full, true));

    // astryx.mode = full nhưng --fixture/--serve: quyết định là Trial rồi dùng mẫu.
    let fixture = decide_mode(Some("full"), true, false);
    assert_eq!(fixture, AppMode::Trial);
    assert!(!use_live_backend(fixture, false));
    let serve = decide_mode(Some("full"), false, true);
    assert_eq!(serve, AppMode::Trial);
    assert!(!use_live_backend(serve, false));
    // --serve --live vẫn dùng backend thật vì có --live.
    assert!(use_live_backend(serve, true));

    let full = decide_mode(Some("full"), false, false);
    assert_eq!(full, AppMode::Full);
    assert!(use_live_backend(full, false));
    let trial = decide_mode(None, false, false);
    assert_eq!(trial, AppMode::Trial);
    assert!(!use_live_backend(trial, false));
}

#[test]
fn cua_so_dau_hien_khong_bao_san_sang_thi_tai_lai_dung_mot_lan_sau_12_s() {
    let mut m = WindowMachine::new(cfg());
    assert_eq!(m.initial(false), vec![UiCommand::CreateWindow]);
    assert_eq!(m.phase(), Phase::Visible);
    assert_eq!(m.watchers(), 1);
    assert!(m.tick(RELOAD_AFTER_SECS - 0.01).is_empty());
    assert_eq!(m.tick(RELOAD_AFTER_SECS), vec![UiCommand::ReloadWindow]);
    assert!(m.reloaded());
    // Chỉ một lần, các tick sau không làm gì.
    assert!(m.tick(1000.0).is_empty());
    assert_eq!(m.phase(), Phase::Visible);
}

#[test]
fn cua_so_dau_bao_san_sang_truoc_12_s_thi_khong_tai_lai() {
    let mut m = WindowMachine::new(cfg());
    m.initial(false);
    m.window_loaded();
    assert_eq!(m.watchers(), 0);
    assert!(m.tick(RELOAD_AFTER_SECS).is_empty());
    assert!(!m.reloaded());
}

#[test]
fn cua_so_an_ban_dau_khong_bat_dau_dem_cho_toi_khi_hien() {
    let mut m = WindowMachine::new(cfg());
    m.initial(true);
    assert_eq!(m.watchers(), 0);
    assert!(m.tick(RELOAD_AFTER_SECS).is_empty());
    // Hiện sau: mốc hiện mới bắt đầu đếm.
    assert_eq!(m.show(50.0), vec![UiCommand::CreateWindow]);
    assert_eq!(m.watchers(), 1);
    assert!(m.tick(50.0 + RELOAD_AFTER_SECS - 0.1).is_empty());
    assert_eq!(
        m.tick(50.0 + RELOAD_AFTER_SECS),
        vec![UiCommand::ReloadWindow]
    );
}

#[test]
fn done_latch_xong_som_tra_ngay_khong_xong_tra_sau_han_goi_hai_lan_khong_treo() {
    // Xong sớm: trả ngay khi được đánh thức.
    let latch = Arc::new(DoneLatch::new());
    let l2 = Arc::clone(&latch);
    let h = thread::spawn(move || {
        thread::sleep(Duration::from_millis(40));
        l2.signal();
    });
    let t0 = Instant::now();
    assert!(latch.wait(Duration::from_secs(2)));
    assert!(t0.elapsed() < Duration::from_millis(1000));
    h.join().unwrap();
    assert!(latch.wait(Duration::ZERO));

    // Không xong: trả sau hạn (gần đúng hạn, không treo).
    let latch2 = DoneLatch::new();
    let t0 = Instant::now();
    assert!(!latch2.wait(Duration::from_millis(80)));
    let elapsed = t0.elapsed();
    assert!(elapsed >= Duration::from_millis(70), "{elapsed:?}");
    assert!(elapsed < Duration::from_secs(1), "{elapsed:?}");

    // run_quit_and_wait: chạy quit rồi chờ; gọi hai lần không treo.
    let calls = Arc::new(AtomicUsize::new(0));
    let latch3 = Arc::new(DoneLatch::new());
    let c = Arc::clone(&calls);
    assert!(!run_quit_and_wait(
        || {
            c.fetch_add(1, Ordering::SeqCst);
        },
        &latch3,
        Duration::from_millis(20)
    ));
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert!(!latch3.is_done());
    let l4 = Arc::clone(&latch3);
    let h = thread::spawn(move || {
        thread::sleep(Duration::from_millis(20));
        l4.signal();
    });
    assert!(latch3.wait(Duration::from_secs(1)));
    h.join().unwrap();
    let c2 = Arc::clone(&calls);
    assert!(run_quit_and_wait(
        || {
            c2.fetch_add(1, Ordering::SeqCst);
        },
        &latch3,
        Duration::from_secs(1)
    ));
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    // Đã xong: gọi lại vẫn trả ngay, không treo.
    assert!(run_quit_and_wait(
        || {
            calls.fetch_add(1, Ordering::SeqCst);
        },
        &latch3,
        Duration::from_secs(1)
    ));
}

#[test]
fn thong_bao_khay_kiem_tra_cap_nhat_giong_python() {
    assert_eq!(
        update_check_message(&json!({"state": "available", "latest": "1.2.3"})),
        Some("Astryx 1.2.3 đã có. Mở Cài đặt để cập nhật.".to_string())
    );
    assert_eq!(
        update_check_message(&json!({"state": "ready", "latest": "1.2.3"})),
        Some("Astryx 1.2.3 đã có. Mở Cài đặt để cập nhật.".to_string())
    );
    assert_eq!(
        update_check_message(&json!({"state": "none", "current": "1.2.3"})),
        Some("Đang dùng bản mới nhất (1.2.3).".to_string())
    );
    assert_eq!(
        update_check_message(&json!({"state": "error", "error": "Mất mạng"})),
        Some("Mất mạng".to_string())
    );
    assert_eq!(
        update_check_message(&json!({"state": "error", "error": ""})),
        Some("Kiểm tra cập nhật lỗi.".to_string())
    );
    // Đang checking / downloading / idle...: không báo gì (giống Python).
    for st in ["idle", "checking", "downloading", "installing"] {
        assert_eq!(
            update_check_message(&json!({"state": st, "latest": "1.2.3"})),
            None,
            "{st}"
        );
    }
    assert_eq!(update_check_message(&json!({})), None);
    // Giá trị None/missing trong f-string Python in "None".
    assert_eq!(
        update_check_message(&json!({"state": "available"})),
        Some("Astryx None đã có. Mở Cài đặt để cập nhật.".to_string())
    );
}
