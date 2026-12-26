//! Thu vien vo app Astryx ban Rust: cau noi JS, may chu HTTP, backend gia va cua so Windows.

pub mod api;
pub mod app;
pub mod autostart;
pub mod backend;
pub mod bridge;
pub mod cli;
pub mod http;
pub mod mode;
pub mod ota;
pub mod sensors;
pub mod single;
pub mod tray;
pub mod window_scale;
pub mod window_state;

#[cfg(windows)]
pub mod win;
#[cfg(windows)]
pub mod window;

/// Tinh mau nen ban dau (RGBA) khop `--bg-base` cua tung phong cach (`astryx.py` dong 347).
pub fn initial_bg_rgba(skin: &str, theme: &str, sys_theme: &str) -> (u8, u8, u8, u8) {
    let eff = if theme == "system" { sys_theme } else { theme };
    let light = eff == "light";
    match skin {
        "glacial" => {
            if light {
                (0xEE, 0xF3, 0xF7, 0xFF)
            } else {
                (0x0C, 0x12, 0x18, 0xFF)
            }
        }
        "astral" => {
            if light {
                (0xE9, 0xEA, 0xEE, 0xFF)
            } else {
                (0x0D, 0x0E, 0x11, 0xFF)
            }
        }
        "classic" => {
            if light {
                (0xEC, 0xEE, 0xF2, 0xFF)
            } else {
                (0x11, 0x14, 0x1C, 0xFF)
            }
        }
        // "rog" hoac gia tri la -> mac dinh ROG
        _ => {
            if light {
                (0xF2, 0xF2, 0xF4, 0xFF)
            } else {
                (0x0A, 0x0A, 0x0D, 0xFF)
            }
        }
    }
}

/// Chi cho phep dieu huong trong may chu noi bo `http://127.0.0.1:<port>/...` (chan moi host ngoai).
pub fn is_allowed_local_url(url: &str, port: u16) -> bool {
    let prefix = format!("http://127.0.0.1:{port}");
    if let Some(rest) = url.strip_prefix(&prefix) {
        return rest.is_empty() || rest.starts_with('/') || rest.starts_with('?') || rest.starts_with('#');
    }
    false
}
