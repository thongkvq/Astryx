//! Test may trang thai cua so (thuan, khong can Windows): che do an/hien, huy WebView2,
//! nho cua so, nap lai sau 12 s, thu tu thoat, 20 lan an/hien khong ro ro.

use astryx::window_state::{Phase, UiCfg, UiCommand, WindowMachine, RELOAD_AFTER_SECS};

fn cfg(close_to_tray: bool, tray_release_ui: bool) -> UiCfg {
    UiCfg {
        close_to_tray,
        tray_release_ui,
    }
}

#[test]
fn initial_theo_tray_va_tray_release_ui() {
    let mut m = WindowMachine::new(cfg(true, true));
    assert!(m.initial(true).is_empty());
    assert_eq!(m.phase(), Phase::Empty);
    assert!(!m.active_window());

    let mut m = WindowMachine::new(cfg(true, true));
    assert_eq!(m.initial(false), vec![UiCommand::CreateWindow]);
    assert_eq!(m.phase(), Phase::Visible);
    assert!(m.active_window());

    let mut m = WindowMachine::new(cfg(true, false));
    assert_eq!(m.initial(true), vec![UiCommand::CreateWindow]);
    assert_eq!(m.phase(), Phase::Hidden);
    assert!(m.active_window());
    // Khong lap watcher ban dau (Python chi _reload_if_stuck khi show_window).
    assert_eq!(m.watchers(), 0);
}

#[test]
fn show_tu_empty_tao_cua_so_va_theo_doi_nap() {
    let mut m = WindowMachine::new(cfg(true, true));
    assert_eq!(m.show(10.0), vec![UiCommand::CreateWindow]);
    assert_eq!(m.phase(), Phase::Visible);
    assert!(m.active_window());
    assert_eq!(m.watchers(), 1);

    m.window_loaded();
    assert!(m.loaded());
    assert_eq!(m.watchers(), 0);
}

#[test]
fn hide_release_huy_webview_roi_mo_lai_tao_moi() {
    let mut m = WindowMachine::new(cfg(true, true));
    m.show(1.0);
    m.window_loaded();
    let cmds = m.hide(2.0);
    assert_eq!(
        cmds,
        vec![
            UiCommand::RememberWindow,
            UiCommand::DestroyWindow,
            UiCommand::NotifyHidden
        ]
    );
    assert_eq!(m.phase(), Phase::Releasing);
    assert!(m.active_window());
    assert_eq!(m.watchers(), 0);

    let cmds = m.window_destroyed(2.1);
    assert!(cmds.is_empty());
    assert_eq!(m.phase(), Phase::Empty);
    assert!(!m.active_window());

    let cmds = m.show(3.0);
    assert_eq!(cmds, vec![UiCommand::CreateWindow]);
    assert_eq!(m.phase(), Phase::Visible);
    assert_eq!(m.watchers(), 1);
}

#[test]
fn show_trong_luc_release_cho_destroy_roi_tao_moi() {
    let mut m = WindowMachine::new(cfg(true, true));
    m.show(1.0);
    m.window_loaded();
    m.hide(2.0);
    assert_eq!(m.phase(), Phase::Releasing);
    assert!(m.show(2.2).is_empty());
    assert!(m.pending_show());
    let cmds = m.window_destroyed(2.3);
    assert_eq!(cmds, vec![UiCommand::CreateWindow]);
    assert_eq!(m.phase(), Phase::Visible);
    assert!(!m.pending_show());
    assert_eq!(m.watchers(), 1);
}

#[test]
fn close_theo_close_to_tray() {
    // close_to_tray = true -> an xuong khay.
    let mut m = WindowMachine::new(cfg(true, true));
    m.show(1.0);
    m.window_loaded();
    let cmds = m.close(2.0);
    assert_eq!(cmds.first(), Some(&UiCommand::RememberWindow));
    assert!(cmds.contains(&UiCommand::DestroyWindow));
    assert_eq!(m.phase(), Phase::Releasing);

    // close_to_tray = false -> thoat.
    let mut m = WindowMachine::new(cfg(false, true));
    m.show(1.0);
    m.window_loaded();
    let cmds = m.close(2.0);
    assert_eq!(cmds, m_quit_order());
    assert_eq!(m.phase(), Phase::Quitting);
}

#[test]
fn hide_khong_release_an_cua_so_giu_webview() {
    let mut m = WindowMachine::new(cfg(true, false));
    m.show(1.0);
    m.window_loaded();
    let cmds = m.hide(2.0);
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
    assert_eq!(m.show(3.0), vec![UiCommand::ShowWindow]);
    assert_eq!(m.phase(), Phase::Visible);
    // Lan an thu 2 khong thong bao lai.
    let cmds = m.hide(4.0);
    assert_eq!(
        cmds,
        vec![UiCommand::RememberWindow, UiCommand::HideWindow]
    );
}

#[test]
fn thu_tu_thoat_dung_nhu_python() {
    let mut m = WindowMachine::new(cfg(true, true));
    m.show(1.0);
    m.window_loaded();
    let cmds = m.quit(5.0);
    assert_eq!(
        cmds,
        vec![
            UiCommand::RememberWindow,
            UiCommand::StopTray,
            UiCommand::ReleasePort,
            UiCommand::ShutdownBackend,
            UiCommand::StopServer,
            UiCommand::DestroyWindow,
        ]
    );
    assert!(m.is_quitting());
    // Goi quit lan 2 khong lam gi.
    assert!(m.quit(6.0).is_empty());
    // Cua so bi huy sau khi thoat -> khong tao lai gi.
    assert!(m.window_destroyed(6.1).is_empty());
    assert!(!m.active_window());
    assert_eq!(m.phase(), Phase::Quitting);
    // show/hide/close sau khi thoat deu khong lam gi.
    assert!(m.show(7.0).is_empty());
    assert!(m.hide(7.0).is_empty());
    assert!(m.close(7.0).is_empty());
}

fn m_quit_order() -> Vec<UiCommand> {
    vec![
        UiCommand::RememberWindow,
        UiCommand::StopTray,
        UiCommand::ReleasePort,
        UiCommand::ShutdownBackend,
        UiCommand::StopServer,
        UiCommand::DestroyWindow,
    ]
}

#[test]
fn reload_if_stuck_sau_12_giay_mot_lan() {
    let mut m = WindowMachine::new(cfg(true, true));
    m.show(100.0);
    assert!(m.tick(100.0 + RELOAD_AFTER_SECS - 0.01).is_empty());
    assert_eq!(
        m.tick(100.0 + RELOAD_AFTER_SECS),
        vec![UiCommand::ReloadWindow]
    );
    assert!(m.reloaded());
    assert!(m.tick(1000.0).is_empty());

    // Trang nap xong truoc han -> khong nap lai.
    let mut m = WindowMachine::new(cfg(true, true));
    m.show(100.0);
    m.window_loaded();
    assert!(m.tick(200.0).is_empty());

    // Nap lai chi mot lan ca doi (giong state["reloaded"] Python).
    let mut m = WindowMachine::new(cfg(true, true));
    m.show(0.0);
    assert_eq!(m.tick(12.0), vec![UiCommand::ReloadWindow]);
    m.window_loaded();
    m.hide(20.0);
    m.window_destroyed(21.0);
    m.show(30.0);
    assert!(m.tick(100.0).is_empty());
}

#[test]
fn hai_muoi_lan_an_hien_khong_ro_bo_xu_ly() {
    // tray_release_ui = true: moi lan an la huy, hien la tao moi.
    let mut m = WindowMachine::new(cfg(true, true));
    for i in 0..20 {
        let t = i as f64 * 10.0;
        if m.phase() == Phase::Empty {
            assert_eq!(m.show(t), vec![UiCommand::CreateWindow]);
        }
        assert!(m.watchers() <= 1);
        m.window_loaded();
        let cmds = m.hide(t + 1.0);
        assert!(cmds.contains(&UiCommand::DestroyWindow));
        let cmds = m.window_destroyed(t + 1.5);
        assert!(cmds.is_empty());
        assert_eq!(m.phase(), Phase::Empty);
        assert!(!m.active_window());
        assert_eq!(m.watchers(), 0);
    }
    assert!(m.hidden_notified());

    // tray_release_ui = false: an/hien cung mot cua so, khong tao lai.
    let mut m = WindowMachine::new(cfg(true, false));
    m.show(0.0);
    m.window_loaded();
    for i in 0..20 {
        let t = i as f64 * 2.0;
        let cmds = m.hide(t + 0.5);
        let base = vec![UiCommand::RememberWindow, UiCommand::HideWindow];
        if i == 0 {
            let mut with_notify = base.clone();
            with_notify.push(UiCommand::NotifyHidden);
            assert_eq!(cmds, with_notify);
        } else {
            assert_eq!(cmds, base);
        }
        assert_eq!(m.phase(), Phase::Hidden);
        assert_eq!(m.show(t + 1.0), vec![UiCommand::ShowWindow]);
        assert_eq!(m.phase(), Phase::Visible);
        assert!(m.active_window());
        assert_eq!(m.watchers(), 0);
    }
    assert!(m.active_window());
    assert_eq!(m.phase(), Phase::Visible);
}

#[test]
fn cua_so_bi_huy_ngoai_y_muon_thi_ve_empty() {
    let mut m = WindowMachine::new(cfg(true, true));
    assert_eq!(m.initial(false), vec![UiCommand::CreateWindow]);
    assert!(m.window_destroyed(1.0).is_empty());
    assert_eq!(m.phase(), Phase::Empty);
    assert!(!m.active_window());
}

#[test]
fn hide_khi_dang_release_khong_lap() {
    let mut m = WindowMachine::new(cfg(true, true));
    m.show(1.0);
    m.hide(2.0);
    assert_eq!(m.phase(), Phase::Releasing);
    assert!(m.hide(2.5).is_empty());
    assert!(m.close(2.5).is_empty());
}
