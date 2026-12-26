//! Lop noi chuyen voi thiet bi that cua Astryx.
//! - `io`: trait HID / bulk USB / dong ho, khoa ghi. Driver chi duoc dung cac trait nay.
//! - `fake`: thiet bi gia ghi lai moi byte, dung cho test.
//! - `clock`: dong ho gia cho test.
//! - `jpeg`: nen JPEG 4:2:0 nhu ban Python (hai man deu can).
//! - `turzx`, `turzx_runner`: man TURZX 5.2" tren `BulkBus` + `Clock`.
//! - `mb_lcd`: man LCD 5" tren main. `mb_led`: LED Aura cua main.
//! - `aqua`: D5 NEXT va LEAKSHIELD.
//! - `fan`, `ram_led`: quat/bom va LED RAM, ghi qua sidecar C#.
//! - `win`: ban that tren Windows (hid.dll, setupapi, WinUSB) va cac ham thuan
//!   (phan tich duong dan, dem bao cao, doi ma loi) test duoc tren Linux.

pub mod aqua;
pub mod clock;
pub mod fake;
pub mod fan;
pub mod io;
pub mod jpeg;
pub mod mb_lcd;
pub mod mb_led;
pub mod ram_led;
pub mod turzx;
pub mod turzx_runner;
pub mod win;
