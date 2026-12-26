//! Test cho mo hinh khay thuan (`tray.rs`). Khong cham Win32.

use astryx::tray::{
    action_for_command, icon_filename_for, menu_items, theme_from_str, TrayAction, TrayItem,
    TrayItemKind, TrayState, TrayTheme, CMD_CHECK_UPDATE, CMD_OPEN, CMD_QUIT, CMD_TOGGLE_TEMP,
};

fn item(kind: TrayItemKind, label: &'static str, checked: bool, default: bool) -> TrayItem {
    TrayItem {
        kind,
        label,
        checked,
        default,
    }
}

#[test]
fn menu_day_du_thu_tu_checked_default() {
    let items = menu_items(true, true, true);
    assert_eq!(items.len(), 5);
    assert_eq!(
        items[0],
        item(
            TrayItemKind::Action(TrayAction::Open),
            "Mở Astryx",
            false,
            true
        )
    );
    assert_eq!(
        items[1],
        item(
            TrayItemKind::Action(TrayAction::ToggleTempLed),
            "LED VGA theo nhiệt độ",
            true,
            false
        )
    );
    assert_eq!(
        items[2],
        item(
            TrayItemKind::Action(TrayAction::CheckUpdate),
            "Kiểm tra cập nhật",
            false,
            false
        )
    );
    assert_eq!(
        items[3],
        item(TrayItemKind::Separator, "", false, false)
    );
    assert_eq!(
        items[4],
        item(TrayItemKind::Action(TrayAction::Quit), "Thoát", false, false)
    );
    // Chi Open la default; vach ngan khong co nhan/hanh dong.
    assert_eq!(items.iter().filter(|i| i.default).count(), 1);
    assert_eq!(items.iter().filter(|i| i.checked).count(), 1);
    assert_eq!(
        items
            .iter()
            .filter(|i| i.kind == TrayItemKind::Separator)
            .count(),
        1
    );
}

#[test]
fn menu_toggle_khong_chay_thi_khong_checked() {
    let items = menu_items(true, false, false);
    assert_eq!(items.len(), 4);
    assert_eq!(items[0].kind, TrayItemKind::Action(TrayAction::Open));
    assert_eq!(
        items[1],
        item(
            TrayItemKind::Action(TrayAction::ToggleTempLed),
            "LED VGA theo nhiệt độ",
            false,
            false
        )
    );
    assert_eq!(items[2].kind, TrayItemKind::Separator);
    assert_eq!(
        items[3],
        item(TrayItemKind::Action(TrayAction::Quit), "Thoát", false, false)
    );
    assert!(items.iter().all(|i| !i.checked));
}

#[test]
fn menu_thieu_toggle_va_update() {
    let items = menu_items(false, true, false);
    assert_eq!(items.len(), 3);
    assert_eq!(
        items[0],
        item(
            TrayItemKind::Action(TrayAction::Open),
            "Mở Astryx",
            false,
            true
        )
    );
    assert_eq!(items[1].kind, TrayItemKind::Separator);
    assert_eq!(
        items[2],
        item(TrayItemKind::Action(TrayAction::Quit), "Thoát", false, false)
    );
    // temp_running bi bo qua khi khong co toggle.
    assert!(items.iter().all(|i| !i.checked));
}

#[test]
fn menu_chi_co_update() {
    let items = menu_items(false, false, true);
    assert_eq!(items.len(), 4);
    let labels: Vec<&str> = items.iter().map(|i| i.label).collect();
    assert_eq!(labels, vec!["Mở Astryx", "Kiểm tra cập nhật", "", "Thoát"]);
    assert_eq!(
        items[1].kind,
        TrayItemKind::Action(TrayAction::CheckUpdate)
    );
    assert!(items[0].default);
    assert!(items.iter().skip(1).all(|i| !i.default));
    assert_eq!(
        items
            .iter()
            .filter(|i| i.kind == TrayItemKind::Separator)
            .count(),
        1
    );
    assert_eq!(items[2].kind, TrayItemKind::Separator);
    assert_eq!(
        items[3],
        item(TrayItemKind::Action(TrayAction::Quit), "Thoát", false, false)
    );
}

#[test]
fn notify_hidden_chi_true_lan_dau() {
    let mut state = TrayState::new(TrayTheme::Dark);
    assert!(!state.notified_hidden);
    assert!(state.notify_hidden());
    assert!(state.notified_hidden);
    assert!(!state.notify_hidden());
    assert!(!state.notify_hidden());
    assert!(state.notified_hidden);
}

#[test]
fn set_theme_tra_ve_dung_khi_doi() {
    let mut state = TrayState::new(TrayTheme::Dark);
    assert_eq!(state.theme, TrayTheme::Dark);
    assert!(!state.set_theme(TrayTheme::Dark));
    assert_eq!(state.theme, TrayTheme::Dark);
    assert!(state.set_theme(TrayTheme::Light));
    assert_eq!(state.theme, TrayTheme::Light);
    assert!(!state.set_theme(TrayTheme::Light));
    assert!(state.set_theme(TrayTheme::Dark));
    assert_eq!(state.theme, TrayTheme::Dark);
}

#[test]
fn icon_filename_theo_theme_va_su_ton_tai() {
    let dark = TrayState::new(TrayTheme::Dark);
    let light = TrayState::new(TrayTheme::Light);
    assert_eq!(dark.icon_filename(true), "app_icon.ico");
    assert_eq!(dark.icon_filename(false), "app_icon.ico");
    assert_eq!(light.icon_filename(true), "app_icon_light.ico");
    assert_eq!(light.icon_filename(false), "app_icon.ico");
    // Helper dung chung logic.
    assert_eq!(
        icon_filename_for(TrayTheme::Light, true),
        "app_icon_light.ico"
    );
    assert_eq!(icon_filename_for(TrayTheme::Light, false), "app_icon.ico");
    assert_eq!(icon_filename_for(TrayTheme::Dark, true), "app_icon.ico");
    assert_eq!(icon_filename_for(TrayTheme::Dark, false), "app_icon.ico");
}

#[test]
fn icon_filename_doi_theo_state_sau_set_theme() {
    let mut state = TrayState::new(TrayTheme::Dark);
    assert_eq!(state.icon_filename(true), "app_icon.ico");
    state.set_theme(TrayTheme::Light);
    assert_eq!(state.icon_filename(true), "app_icon_light.ico");
    state.set_theme(TrayTheme::Dark);
    assert_eq!(state.icon_filename(true), "app_icon.ico");
}

#[test]
fn theme_from_str_light_con_lai_dark() {
    assert_eq!(theme_from_str("light"), TrayTheme::Light);
    assert_eq!(theme_from_str("dark"), TrayTheme::Dark);
    assert_eq!(theme_from_str(""), TrayTheme::Dark);
    assert_eq!(theme_from_str("Light"), TrayTheme::Dark);
    assert_eq!(theme_from_str(" light "), TrayTheme::Dark);
    assert_eq!(theme_from_str("garnet"), TrayTheme::Dark);
}

#[test]
fn action_for_command_dung_id_co_dinh() {
    assert_eq!(CMD_OPEN, 1);
    assert_eq!(CMD_TOGGLE_TEMP, 2);
    assert_eq!(CMD_CHECK_UPDATE, 3);
    assert_eq!(CMD_QUIT, 4);
    assert_eq!(action_for_command(CMD_OPEN), Some(TrayAction::Open));
    assert_eq!(
        action_for_command(CMD_TOGGLE_TEMP),
        Some(TrayAction::ToggleTempLed)
    );
    assert_eq!(
        action_for_command(CMD_CHECK_UPDATE),
        Some(TrayAction::CheckUpdate)
    );
    assert_eq!(action_for_command(CMD_QUIT), Some(TrayAction::Quit));
    assert_eq!(action_for_command(0), None);
    assert_eq!(action_for_command(5), None);
    assert_eq!(action_for_command(usize::MAX), None);
}

#[test]
fn command_id_khop_action_for_command() {
    let actions = [
        TrayAction::Open,
        TrayAction::ToggleTempLed,
        TrayAction::CheckUpdate,
        TrayAction::Quit,
    ];
    for action in actions {
        let id = action.command_id();
        assert_eq!(action_for_command(id), Some(action));
    }
    assert_eq!(TrayAction::Open.command_id(), CMD_OPEN);
    assert_eq!(TrayAction::ToggleTempLed.command_id(), CMD_TOGGLE_TEMP);
    assert_eq!(TrayAction::CheckUpdate.command_id(), CMD_CHECK_UPDATE);
    assert_eq!(TrayAction::Quit.command_id(), CMD_QUIT);
}

#[test]
fn taskbar_created_dat_lai_icon_added() {
    let mut state = TrayState::new(TrayTheme::Dark);
    assert!(!state.icon_added);
    state.mark_icon_added(true);
    assert!(state.icon_added);
    state.mark_icon_added(false);
    assert!(!state.icon_added);
    state.mark_icon_added(true);
    state.taskbar_created();
    assert!(!state.icon_added);
    // taskbar_created khong dong den theme / notified_hidden.
    assert_eq!(state.theme, TrayTheme::Dark);
    assert!(!state.notified_hidden);
}

#[test]
fn doi_theme_khong_lam_mat_co_notified() {
    let mut state = TrayState::new(TrayTheme::Light);
    assert!(state.notify_hidden());
    state.mark_icon_added(true);
    state.taskbar_created();
    state.set_theme(TrayTheme::Dark);
    assert!(state.notified_hidden);
    assert!(!state.icon_added);
    assert_eq!(state.theme, TrayTheme::Dark);
}
