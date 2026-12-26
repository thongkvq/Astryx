//! Task 70: test vong doi cua so, hen don bo nho mot lan (khong dinh ky, khong trim
//! khi dang hien), giu hanh vi `tray_release_ui=false`, mo lai (reopen) va `next_deadline`.

use astryx::window_state::{
    Phase, UiCfg, UiCommand, WindowMachine, RELOAD_AFTER_SECS, TRIM_AFTER_BOOT_TRAY_SECS,
    TRIM_AFTER_HIDE_SECS,
};

fn cfg(close_to_tray: bool, tray_release_ui: bool) -> UiCfg {
    UiCfg {
        close_to_tray,
        tray_release_ui,
    }
}

#[test]
fn boot_an_tray_release_true_trim_mot_lan_roi_ngu_han_va_mo_lai_duoc() {
    let mut m = WindowMachine::new(cfg(true, true));
    assert!(m.initial_at(true, 1.0).is_empty());
    assert_eq!(m.phase(), Phase::Empty);
    assert!(m.trim_scheduled());
    assert_eq!(m.next_deadline(), Some(1.0 + TRIM_AFTER_BOOT_TRAY_SECS));

    // Truoc han (ke ca 12 s) khong trim.
    assert!(m.tick(1.0 + RELOAD_AFTER_SECS).is_empty());
    assert!(m.tick(1.0 + TRIM_AFTER_BOOT_TRAY_SECS - 0.01).is_empty());

    // Dung han: phat TrimMemory dung 1 lan.
    assert_eq!(
        m.tick(1.0 + TRIM_AFTER_BOOT_TRAY_SECS),
        vec![UiCommand::TrimMemory]
    );
    assert!(!m.trim_scheduled());
    assert_eq!(m.next_deadline(), None);

    // Khong bao gio trim dinh ky.
    for t in [20.0, 60.0, 300.0, 3600.0] {
        assert!(m.tick(t).is_empty(), "khong duoc trim lai o t={t}");
    }

    // Mo lai cua so sau khi da trim hoat dong binh thuong.
    assert_eq!(m.show(4000.0), vec![UiCommand::CreateWindow]);
    assert_eq!(m.phase(), Phase::Visible);
    assert!(m.active_window());
    assert_eq!(m.watchers(), 1);
    assert_eq!(m.next_deadline(), Some(4000.0 + RELOAD_AFTER_SECS));
    m.window_loaded();
    assert_eq!(m.next_deadline(), None);
}

#[test]
fn boot_an_tray_release_false_giu_cua_so_trim_mot_lan_va_mo_lai_nhanh() {
    let mut m = WindowMachine::new(cfg(true, false));
    assert_eq!(m.initial_at(true, 0.0), vec![UiCommand::CreateWindow]);
    assert_eq!(m.phase(), Phase::Hidden);
    assert!(m.active_window());
    assert!(m.trim_scheduled());

    assert!(m.tick(TRIM_AFTER_BOOT_TRAY_SECS - 0.1).is_empty());
    assert_eq!(
        m.tick(TRIM_AFTER_BOOT_TRAY_SECS),
        vec![UiCommand::TrimMemory]
    );
    assert!(!m.trim_scheduled());
    assert_eq!(m.next_deadline(), None);
    assert!(m.tick(120.0).is_empty());

    // Mo lai: dung ShowWindow, khong tao cua so moi.
    assert_eq!(m.show(125.0), vec![UiCommand::ShowWindow]);
    assert_eq!(m.phase(), Phase::Visible);
    assert!(m.active_window());
}

#[test]
fn boot_hien_khong_bao_gio_trim_khi_dang_hoat_dong() {
    let mut m = WindowMachine::new(cfg(true, true));
    assert_eq!(m.initial_at(false, 0.0), vec![UiCommand::CreateWindow]);
    assert!(!m.trim_scheduled());
    m.window_loaded();
    assert_eq!(m.next_deadline(), None);
    for t in [1.0, 10.0, 15.0, 60.0, 600.0] {
        assert!(m.tick(t).is_empty());
    }
}

#[test]
fn hide_release_true_trim_mot_lan_sau_khi_huy_va_reopen_nhieu_vong() {
    let mut m = WindowMachine::new(cfg(true, true));
    assert_eq!(m.initial_at(false, 0.0), vec![UiCommand::CreateWindow]);
    m.window_loaded();

    for round in 0..3 {
        let base = round as f64 * 100.0 + 10.0;
        let cmds = m.hide(base);
        assert!(cmds.contains(&UiCommand::DestroyWindow));
        assert_eq!(m.phase(), Phase::Releasing);
        // Dang Releasing chua hen trim (cho destroy xong).
        assert!(!m.trim_scheduled());

        let destroyed_at = base + 0.2;
        assert!(m.window_destroyed(destroyed_at).is_empty());
        assert_eq!(m.phase(), Phase::Empty);
        assert!(!m.active_window());
        assert!(m.trim_scheduled());
        assert_eq!(m.next_deadline(), Some(destroyed_at + TRIM_AFTER_HIDE_SECS));

        assert!(m.tick(destroyed_at + TRIM_AFTER_HIDE_SECS - 0.01).is_empty());
        assert_eq!(
            m.tick(destroyed_at + TRIM_AFTER_HIDE_SECS),
            vec![UiCommand::TrimMemory]
        );
        assert!(!m.trim_scheduled());
        assert_eq!(m.next_deadline(), None);
        assert!(m.tick(destroyed_at + 50.0).is_empty());

        // Reopen vong tiep theo.
        assert_eq!(m.show(base + 60.0), vec![UiCommand::CreateWindow]);
        assert_eq!(m.phase(), Phase::Visible);
        m.window_loaded();
    }
}

#[test]
fn hide_release_false_trim_mot_lan_giu_cua_so_va_reopen() {
    let mut m = WindowMachine::new(cfg(true, false));
    assert_eq!(m.initial_at(false, 0.0), vec![UiCommand::CreateWindow]);
    m.window_loaded();

    let cmds = m.hide(10.0);
    assert_eq!(
        cmds,
        vec![
            UiCommand::RememberWindow,
            UiCommand::HideWindow,
            UiCommand::NotifyHidden
        ]
    );
    assert_eq!(m.phase(), Phase::Hidden);
    assert!(m.active_window());
    assert!(m.trim_scheduled());
    assert_eq!(m.next_deadline(), Some(10.0 + TRIM_AFTER_HIDE_SECS));

    assert!(m.tick(10.0 + TRIM_AFTER_HIDE_SECS - 0.01).is_empty());
    assert_eq!(
        m.tick(10.0 + TRIM_AFTER_HIDE_SECS),
        vec![UiCommand::TrimMemory]
    );
    assert!(!m.trim_scheduled());
    assert_eq!(m.next_deadline(), None);
    assert!(m.tick(100.0).is_empty());

    assert_eq!(m.show(110.0), vec![UiCommand::ShowWindow]);
    assert_eq!(m.phase(), Phase::Visible);
    assert!(m.active_window());
}

#[test]
fn reopen_truoc_han_huy_trim_va_khong_trim_app_dang_hien() {
    // 1) Mo som trong luc cho trim boot an.
    let mut m = WindowMachine::new(cfg(true, true));
    m.initial_at(true, 0.0);
    assert!(m.trim_scheduled());
    assert_eq!(m.show(5.0), vec![UiCommand::CreateWindow]);
    assert!(!m.trim_scheduled());
    m.window_loaded();
    assert!(m.tick(TRIM_AFTER_BOOT_TRAY_SECS + 10.0).is_empty());

    // 2) Mo som sau khi huy cua so (tray_release_ui = true).
    m.hide(30.0);
    m.window_destroyed(30.1);
    assert!(m.trim_scheduled());
    assert_eq!(m.show(30.5), vec![UiCommand::CreateWindow]);
    assert!(!m.trim_scheduled());
    m.window_loaded();
    assert!(m.tick(40.0).is_empty());

    // 3) Mo trong luc dang Releasing (pending_show): destroy xong tao lai ngay, khong trim.
    m.hide(50.0);
    assert!(m.show(50.1).is_empty());
    assert_eq!(m.window_destroyed(50.2), vec![UiCommand::CreateWindow]);
    assert!(!m.trim_scheduled());
    m.window_loaded();
    assert!(m.tick(60.0).is_empty());

    // 4) Mo som sau khi an voi tray_release_ui = false.
    let mut m2 = WindowMachine::new(cfg(true, false));
    m2.initial_at(false, 0.0);
    m2.window_loaded();
    m2.hide(10.0);
    assert!(m2.trim_scheduled());
    assert_eq!(m2.show(10.5), vec![UiCommand::ShowWindow]);
    assert!(!m2.trim_scheduled());
    assert!(m2.tick(20.0).is_empty());
}

#[test]
fn quit_huy_hen_trim() {
    let mut m = WindowMachine::new(cfg(true, true));
    m.initial_at(true, 0.0);
    assert!(m.trim_scheduled());
    let cmds = m.quit(2.0);
    assert!(cmds.contains(&UiCommand::ShutdownBackend));
    assert!(!m.trim_scheduled());
    assert_eq!(m.next_deadline(), None);
    assert!(m.tick(100.0).is_empty());
}
