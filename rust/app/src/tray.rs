//! Mo hinh khay he thong (thuan, khong goi Win32).
//!
//! Mo phong lop `Tray` trong `tray.py`: menu, trang thai icon, thong bao an xuong khay.
//! Phan Win32 nam o `win::tray` va dung cac ham thuan o day.

/// Theme cua icon khay (bang / do garnet).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayTheme {
    Dark,
    Light,
}

/// Hanh dong khi nguoi dung chon mot muc menu khay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    Open,
    ToggleTempLed,
    CheckUpdate,
    Quit,
}

/// Loai muc menu: hanh dong hoac vach ngan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrayItemKind {
    Action(TrayAction),
    Separator,
}

/// Mot muc menu khay.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayItem {
    pub kind: TrayItemKind,
    pub label: &'static str,
    pub checked: bool,
    pub default: bool,
}

/// Id lenh Win32 co dinh cho tung hanh dong menu.
pub const CMD_OPEN: usize = 1;
pub const CMD_TOGGLE_TEMP: usize = 2;
pub const CMD_CHECK_UPDATE: usize = 3;
pub const CMD_QUIT: usize = 4;

impl TrayAction {
    /// Id menu Win32 tuong ung voi hanh dong nay.
    pub fn command_id(self) -> usize {
        match self {
            TrayAction::Open => CMD_OPEN,
            TrayAction::ToggleTempLed => CMD_TOGGLE_TEMP,
            TrayAction::CheckUpdate => CMD_CHECK_UPDATE,
            TrayAction::Quit => CMD_QUIT,
        }
    }
}

fn py_text_field(st: &serde_json::Value, key: &str) -> String {
    match st.get(key) {
        None | Some(serde_json::Value::Null) => "None".to_string(),
        Some(serde_json::Value::String(s)) => s.clone(),
        Some(serde_json::Value::Bool(b)) => {
            if *b {
                "True".to_string()
            } else {
                "False".to_string()
            }
        }
        Some(serde_json::Value::Number(n)) => n.to_string(),
        Some(other) => other.to_string(),
    }
}

/// Thong bao ket qua "Kiem tra cap nhat" o khay, giong `tray_update_check`
/// trong `astryx.py`: available/ready, none, error; trang thai khac -> None
/// (khong bao). Khong hien cua so, chi thong bao khay.
pub fn update_check_message(st: &serde_json::Value) -> Option<String> {
    let state = st.get("state").and_then(serde_json::Value::as_str)?;
    match state {
        "available" | "ready" => Some(format!(
            "Astryx {} đã có. Mở Cài đặt để cập nhật.",
            py_text_field(st, "latest")
        )),
        "none" => Some(format!(
            "Đang dùng bản mới nhất ({}).",
            py_text_field(st, "current")
        )),
        "error" => {
            let err = st
                .get("error")
                .and_then(serde_json::Value::as_str)
                .filter(|s| !s.is_empty())
                .unwrap_or("Kiểm tra cập nhật lỗi.");
            Some(err.to_string())
        }
        _ => None,
    }
}

/// Dung menu y nhu lop `Tray` Python:
/// - Luon co "Mo Astryx" (default=true)
/// - Neu has_temp_toggle: "LED VGA theo nhiet do", checked=temp_running, default=false
/// - Neu has_update_check: "Kiem tra cap nhat", default=false
/// - Vach ngan
/// - "Thoat", default=false
pub fn menu_items(
    has_temp_toggle: bool,
    temp_running: bool,
    has_update_check: bool,
) -> Vec<TrayItem> {
    let mut items = Vec::with_capacity(5);
    items.push(TrayItem {
        kind: TrayItemKind::Action(TrayAction::Open),
        label: "Mở Astryx",
        checked: false,
        default: true,
    });
    if has_temp_toggle {
        items.push(TrayItem {
            kind: TrayItemKind::Action(TrayAction::ToggleTempLed),
            label: "LED VGA theo nhiệt độ",
            checked: temp_running,
            default: false,
        });
    }
    if has_update_check {
        items.push(TrayItem {
            kind: TrayItemKind::Action(TrayAction::CheckUpdate),
            label: "Kiểm tra cập nhật",
            checked: false,
            default: false,
        });
    }
    items.push(TrayItem {
        kind: TrayItemKind::Separator,
        label: "",
        checked: false,
        default: false,
    });
    items.push(TrayItem {
        kind: TrayItemKind::Action(TrayAction::Quit),
        label: "Thoát",
        checked: false,
        default: false,
    });
    items
}

/// Trang thai icon khay (tuong duong cac truong `_notified`, `icon` cua lop Python).
#[derive(Debug, Clone)]
pub struct TrayState {
    pub theme: TrayTheme,
    pub icon_added: bool,
    pub notified_hidden: bool,
}

impl TrayState {
    pub fn new(theme: TrayTheme) -> Self {
        Self {
            theme,
            icon_added: false,
            notified_hidden: false,
        }
    }

    /// Doi theme; tra ve true neu theme thuc su doi.
    pub fn set_theme(&mut self, theme: TrayTheme) -> bool {
        if self.theme == theme {
            false
        } else {
            self.theme = theme;
            true
        }
    }

    /// Tra ve true o lan dau tien, false cac lan sau (giong `Tray._notified`).
    pub fn notify_hidden(&mut self) -> bool {
        if self.notified_hidden {
            false
        } else {
            self.notified_hidden = true;
            true
        }
    }

    /// Danh dau icon da/khong con nam tren khay.
    pub fn mark_icon_added(&mut self, added: bool) {
        self.icon_added = added;
    }

    /// Ten file icon theo theme; uu tien ban light neu ton tai.
    pub fn icon_filename(&self, light_exists: bool) -> &'static str {
        icon_filename_for(self.theme, light_exists)
    }

    /// Explorer vua khoi dong lai: icon da mat, phai them lai (icon_added=false).
    pub fn taskbar_created(&mut self) {
        self.icon_added = false;
    }
}

/// Ten file icon cho mot theme bat ky (nhu `icon_path` cua Python).
pub fn icon_filename_for(theme: TrayTheme, light_exists: bool) -> &'static str {
    if theme == TrayTheme::Light && light_exists {
        "app_icon_light.ico"
    } else {
        "app_icon.ico"
    }
}

/// Doi chuoi theme cua app ("light"/"dark") thanh theme icon khay.
pub fn theme_from_str(s: &str) -> TrayTheme {
    if s == "light" {
        TrayTheme::Light
    } else {
        TrayTheme::Dark
    }
}

/// Giai ma id menu Win32 thanh hanh dong.
pub fn action_for_command(id: usize) -> Option<TrayAction> {
    match id {
        CMD_OPEN => Some(TrayAction::Open),
        CMD_TOGGLE_TEMP => Some(TrayAction::ToggleTempLed),
        CMD_CHECK_UPDATE => Some(TrayAction::CheckUpdate),
        CMD_QUIT => Some(TrayAction::Quit),
        _ => None,
    }
}
