//! Kiem tra an toan FanController: pct huu han, dong/mo, touched, loi.

use std::sync::{Arc, Mutex};

use astryx_device::fan::{FanChannel, FanController, FanError, FanHardware};
use astryx_device::io::{DeviceKind, IoError};

#[derive(Default)]
struct HwState {
    open: bool,
    channels: Vec<FanChannel>,
    touched: Vec<i64>,
    calls: Vec<String>,
    fail_open: Option<String>,
    fail_set_pwm: bool,
    fail_set_bios: bool,
    fail_restore: bool,
    fail_close: bool,
    restore_only: Option<bool>,
}

struct FakeHw {
    st: Mutex<HwState>,
}

impl FakeHw {
    fn new(channels: Vec<FanChannel>) -> Arc<FakeHw> {
        Arc::new(FakeHw {
            st: Mutex::new(HwState {
                open: false,
                channels,
                ..Default::default()
            }),
        })
    }

    fn set_fail_open(&self, msg: Option<&str>) {
        if let Ok(mut g) = self.st.lock() {
            g.fail_open = msg.map(|s| s.to_string());
        }
    }

    fn set_open(&self, open: bool) {
        if let Ok(mut g) = self.st.lock() {
            g.open = open;
        }
    }

    fn calls(&self) -> Vec<String> {
        self.st.lock().map(|g| g.calls.clone()).unwrap_or_default()
    }
}

impl FanHardware for FakeHw {
    fn open(&self, _reprobe: bool) -> Result<(String, usize), FanError> {
        let mut g = self.st.lock().unwrap();
        g.calls.push("open".to_string());
        if let Some(msg) = &g.fail_open {
            return Err(FanError::Message(msg.clone()));
        }
        g.open = true;
        Ok(("NCT6701D".to_string(), g.channels.len()))
    }

    fn snapshot(&self) -> Result<Vec<FanChannel>, FanError> {
        let g = self.st.lock().unwrap();
        if !g.open {
            return Ok(Vec::new());
        }
        Ok(g.channels.clone())
    }

    fn set_pwm(&self, idx: i64, pct: f64) -> Result<bool, FanError> {
        let mut g = self.st.lock().unwrap();
        if !g.open || g.fail_set_pwm {
            if g.fail_set_pwm {
                g.calls.push(format!("set_pwm_err:{idx}"));
                return Err(FanError::Message("lỗi ghi pwm".to_string()));
            }
            return Ok(false);
        }
        let Some(ch) = g.channels.iter_mut().find(|c| c.idx == idx && c.has_ctrl) else {
            return Ok(false);
        };
        ch.pwm = pct;
        g.touched.push(idx);
        g.calls.push(format!("set_pwm:{idx}:{pct}"));
        Ok(true)
    }

    fn set_bios(&self, idx: i64) -> Result<bool, FanError> {
        let mut g = self.st.lock().unwrap();
        if !g.open || g.fail_set_bios {
            if g.fail_set_bios {
                g.calls.push(format!("set_bios_err:{idx}"));
                return Err(FanError::Message("lỗi ghi bios".to_string()));
            }
            return Ok(false);
        }
        if !g.channels.iter().any(|c| c.idx == idx && c.has_ctrl) {
            return Ok(false);
        }
        g.touched.retain(|x| *x != idx);
        g.calls.push(format!("set_bios:{idx}"));
        Ok(true)
    }

    fn restore_all_bios(&self, only_touched: bool) -> Result<(), FanError> {
        let mut g = self.st.lock().unwrap();
        g.restore_only = Some(only_touched);
        if g.fail_restore {
            return Err(FanError::Message("lỗi trả bios".to_string()));
        }
        let targets: Vec<i64> = if only_touched {
            g.touched.clone()
        } else {
            g.channels
                .iter()
                .filter(|c| c.has_ctrl)
                .map(|c| c.idx)
                .collect()
        };
        for idx in targets {
            g.calls.push(format!("set_bios:{idx}"));
        }
        g.touched.clear();
        Ok(())
    }

    fn close(&self, restore_bios: bool) -> Result<(), FanError> {
        let mut g = self.st.lock().unwrap();
        if g.fail_close {
            return Err(FanError::Message("lỗi đóng".to_string()));
        }
        if restore_bios && g.open && !g.touched.is_empty() {
            let targets = g.touched.clone();
            for idx in targets {
                g.calls.push(format!("set_bios:{idx}"));
            }
            g.touched.clear();
        }
        g.open = false;
        Ok(())
    }

    fn is_open(&self) -> bool {
        self.st.lock().map(|g| g.open).unwrap_or(false)
    }
}

fn channels() -> Vec<FanChannel> {
    (0..3)
        .map(|i| FanChannel {
            id: i.to_string(),
            idx: i,
            hw_name: format!("FAN{i}"),
            rpm: 800.0 + i as f64,
            pwm: 30.0,
            ctrl_mode: "Software".to_string(),
            has_ctrl: i != 2,
        })
        .collect()
}

fn ctrl(hw: &Arc<FakeHw>) -> FanController {
    FanController::new(hw.clone(), Box::new(|_| {}))
}

#[test]
fn dong_thi_khong_goi_phan_cung() {
    let hw = FakeHw::new(channels());
    let c = ctrl(&hw);
    assert!(!c.is_open());
    assert_eq!(c.chip_name(), "");
    assert_eq!(c.error(), None);
    assert_eq!(c.touched(), Vec::<i64>::new());
    assert!(c.snapshot().unwrap().is_empty());
    assert_eq!(c.set_pwm(0, 50.0), Ok(false));
    assert_eq!(c.set_bios(0), Ok(false));
    assert_eq!(c.restore_all_bios(true), Ok(()));
    assert_eq!(c.restore_all_bios(false), Ok(()));
    assert_eq!(c.close(false), Ok(()));
    assert_eq!(c.close(true), Ok(()));
    assert!(hw.calls().is_empty(), "calls: {:?}", hw.calls());
}

#[test]
fn pct_khong_huu_han_bi_chan_truoc_phan_cung() {
    let hw = FakeHw::new(channels());
    let c = ctrl(&hw);
    c.open(false).unwrap();
    let before = hw.calls();
    for v in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let e = c.set_pwm(0, v).unwrap_err();
        assert_eq!(e.kind(), "FanError");
        assert_eq!(e.message(), "Giá trị PWM không hợp lệ.");
    }
    assert_eq!(hw.calls(), before, "khong duoc goi phan cung");
    assert!(c.touched().is_empty());
}

#[test]
fn pct_duoc_kep_0_100_va_am_khong_thanh_0() {
    let hw = FakeHw::new(channels());
    let c = ctrl(&hw);
    c.open(false).unwrap();
    assert_eq!(c.set_pwm(0, -5.0), Ok(true));
    assert_eq!(c.set_pwm(0, 150.0), Ok(true));
    assert_eq!(c.set_pwm(0, 37.5), Ok(true));
    assert_eq!(c.set_pwm(1, -0.0), Ok(true));
    assert_eq!(
        hw.calls(),
        vec![
            "open".to_string(),
            "set_pwm:0:0".to_string(),
            "set_pwm:0:100".to_string(),
            "set_pwm:0:37.5".to_string(),
            "set_pwm:1:0".to_string(),
        ]
    );
    assert_eq!(c.touched(), vec![0, 1]);
}

#[test]
fn mo_thanh_cong_va_loi_luu_error() {
    let hw = FakeHw::new(channels());
    let c = ctrl(&hw);
    let (name, cnt) = c.open(true).unwrap();
    assert_eq!(name, "NCT6701D");
    assert_eq!(cnt, 3);
    assert!(c.is_open());
    assert_eq!(c.chip_name(), "NCT6701D");
    assert_eq!(c.error(), None);
    assert!(c.snapshot().unwrap().iter().any(|ch| ch.idx == 1));

    // dong roi mo loi: giu error, khong mo
    c.close(false).unwrap();
    hw.set_fail_open(Some("LHM chưa sẵn sàng"));
    let e = c.open(false).unwrap_err();
    assert_eq!(e.message(), "LHM chưa sẵn sàng");
    assert_eq!(c.error(), Some("LHM chưa sẵn sàng".to_string()));
    assert!(!c.is_open());
    assert_eq!(c.chip_name(), "NCT6701D");
    hw.set_fail_open(None);
    c.open(false).unwrap();
    assert_eq!(c.error(), None);
}

#[test]
fn set_bios_va_touched_quirk_khi_close() {
    let hw = FakeHw::new(channels());
    let c = ctrl(&hw);
    c.open(false).unwrap();
    c.set_pwm(0, 50.0).unwrap();
    c.set_pwm(1, 60.0).unwrap();
    assert_eq!(c.touched(), vec![0, 1]);
    assert_eq!(c.set_bios(0), Ok(true));
    assert_eq!(c.touched(), vec![1]);
    assert_eq!(c.set_pwm(2, 70.0), Ok(false), "kenh khong co ctrl");
    assert_eq!(c.touched(), vec![1]);

    // close(false) cua Python KHONG xoa touched
    c.close(false).unwrap();
    assert!(!c.is_open());
    assert_eq!(c.touched(), vec![1]);
    let before = hw.calls().len();
    // restore_all_bios khi da dong nhung hw_lock tung mo: khong goi hw, xoa touched
    c.restore_all_bios(true).unwrap();
    assert_eq!(hw.calls().len(), before);
    assert!(c.touched().is_empty());
}

#[test]
fn close_true_xoa_touched_con_close_false_giu() {
    let hw = FakeHw::new(channels());
    let c = ctrl(&hw);
    c.open(false).unwrap();
    c.set_pwm(0, 50.0).unwrap();
    c.set_pwm(1, 60.0).unwrap();
    c.close(true).unwrap();
    assert!(c.touched().is_empty());
    assert_eq!(
        hw.calls().iter().filter(|s| s.starts_with("set_bios")).count(),
        2
    );

    let hw2 = FakeHw::new(channels());
    let c2 = ctrl(&hw2);
    c2.open(false).unwrap();
    c2.set_pwm(0, 50.0).unwrap();
    c2.close(false).unwrap();
    assert_eq!(c2.touched(), vec![0]);
    c2.close(true).unwrap();
    assert_eq!(c2.touched(), vec![0], "close(true) khi da dong khong xoa");
}

#[test]
fn restore_all_bios_loi_giu_touched_va_khong_goi_sai_thu_tu() {
    let hw = FakeHw::new(channels());
    let c = ctrl(&hw);
    c.open(false).unwrap();
    c.set_pwm(0, 50.0).unwrap();
    c.set_pwm(1, 10.0).unwrap();
    if let Ok(mut g) = hw.st.lock() {
        g.fail_restore = true;
    }
    let e = c.restore_all_bios(true).unwrap_err();
    assert_eq!(e.message(), "lỗi trả bios");
    assert_eq!(c.touched(), vec![0, 1]);
    if let Ok(mut g) = hw.st.lock() {
        g.fail_restore = false;
    }
    c.restore_all_bios(true).unwrap();
    assert!(c.touched().is_empty());
    assert_eq!(
        hw.st.lock().unwrap().restore_only,
        Some(true),
        "phai chuyen only_touched"
    );
    let bios: Vec<String> = hw
        .calls()
        .into_iter()
        .filter(|s| s.starts_with("set_bios"))
        .collect();
    assert_eq!(bios, vec!["set_bios:0", "set_bios:1"]);
}

#[test]
fn close_loi_khong_xoa_trang_thai() {
    let hw = FakeHw::new(channels());
    let c = ctrl(&hw);
    c.open(false).unwrap();
    c.set_pwm(0, 50.0).unwrap();
    if let Ok(mut g) = hw.st.lock() {
        g.fail_close = true;
    }
    let e = c.close(true).unwrap_err();
    assert_eq!(e.message(), "lỗi đóng");
    assert!(c.is_open());
    assert_eq!(c.touched(), vec![0]);
}

#[test]
fn helper_restart_thi_is_open_va_close_khong_goi_hw_da_dong() {
    let hw = FakeHw::new(channels());
    let c = ctrl(&hw);
    c.open(false).unwrap();
    c.set_pwm(0, 50.0).unwrap();
    hw.set_open(false); // helper restart / mat ket noi
    assert!(!c.is_open());
    assert!(c.snapshot().unwrap().is_empty());
    let before = hw.calls().len();
    assert_eq!(c.set_pwm(0, 60.0), Ok(false));
    assert_eq!(c.set_bios(0), Ok(false));
    assert_eq!(hw.calls().len(), before);
    c.close(true).unwrap();
    assert!(!c.is_open());
    assert!(c.touched().is_empty());
}

#[test]
fn loi_fan_error_display_kind_from_io() {
    let m = FanError::Message("hỏng".to_string());
    assert_eq!(m.to_string(), "hỏng");
    assert_eq!(m.kind(), "FanError");
    let w: FanError = IoError::WriteLocked(DeviceKind::Fan).into();
    assert_eq!(w.kind(), "WriteLocked");
    assert!(w.message().contains("Đang khoá ghi"));
    assert_eq!(w.to_string(), w.message());
    let e: FanError = IoError::Timeout.into();
    assert_eq!(e.kind(), "OSError");
    assert_eq!(e.message(), "Hết thời gian chờ thiết bị");
}
