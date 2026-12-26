//! Test thuan cho 5 loi cua so muc vua (task 90): tinh toan tach vao
//! `window_scale`/`window_state` de chay tren Linux.

use astryx::window_scale::{self, open_rect};
use astryx::window_state::{Phase, UiCfg, UiCommand, WindowMachine};

#[test]
fn window_mo_lai_man_khac_dpi_dung_dpi_va_vung_lam_viec_man_dich() {
    let work96 = [0, 0, 1920, 1040];
    let work144 = [1920, 0, 2560, 1400];
    let geom = Some([2000, 100, 2400, 1300]);
    let plan = window_scale::plan_open(100, geom, 96, work96, Some((144, work144)));
    assert_eq!(plan.dpi, 144);
    assert_eq!(plan.work, work144);
    // Khung nho tren man 144 DPI giu dung vi tri/kich thuoc da nho.
    assert_eq!(plan.frame.rect, [2000, 100, 2400, 1300]);
    assert_eq!(plan.frame.min, [1590, 1050]);
    assert_eq!(plan.frame.max, [2560, 1400]);
    // Cach cu (tinh DPI man hien tai 96) se cat khung nho sai.
    let old = open_rect(100, 96, geom, work144);
    assert_ne!(old.rect, [2000, 100, 2400, 1300]);
    // Khong tim thay man dich (toa do ngoai moi man hinh) -> bo qua geom,
    // dung man hien tai voi vi tri/co mac dinh.
    let plan_none = window_scale::plan_open(100, geom, 96, work96, None);
    assert_eq!(plan_none.dpi, 96);
    assert_eq!(plan_none.frame, open_rect(100, 96, None, work96));
    assert_ne!(plan_none.frame.rect, open_rect(100, 96, geom, work96).rect);
    // Khung chi giao phan thanh tac vu (ben trai): van giu co da nho, chi kep vi tri.
    let work_trai = [60, 0, 1860, 1080];
    let geom_tb = Some([-1180, 100, 1200, 800]);
    let plan_tb = window_scale::plan_open(100, geom_tb, 96, work_trai, Some((96, work_trai)));
    assert_eq!(plan_tb.frame.rect, [60, 100, 1200, 800]);
    // Mot man DPI 96: khung giong het cach cu tung pixel.
    let geom96 = Some([100, 100, 1200, 800]);
    let plan96 = window_scale::plan_open(100, geom96, 96, work96, Some((96, work96)));
    assert_eq!(plan96.frame, open_rect(100, 96, geom96, work96));
    let geom_none = window_scale::plan_open(125, None, 96, work96, Some((144, work144)));
    assert_eq!(geom_none.dpi, 96);
    assert_eq!(geom_none.frame, open_rect(125, 96, None, work96));
}

#[test]
fn window_scale_factor_changed_cap_nhat_gioi_han_khong_giut_khung() {
    assert_eq!(window_scale::dpi_from_scale_factor(1.0), 96);
    assert_eq!(window_scale::dpi_from_scale_factor(1.25), 120);
    assert_eq!(window_scale::dpi_from_scale_factor(1.5), 144);
    assert_eq!(window_scale::dpi_from_scale_factor(0.0), 96);
    assert_eq!(window_scale::dpi_from_scale_factor(f64::NAN), 96);

    let work = [0, 0, 2560, 1440];
    // 96 -> 144: gioi han theo DPI moi; kich thuoc 2040x1320 nam trong
    // [1590x1050, 2560x1440] nen khong bi doi (khong giut khi keo).
    let r = window_scale::on_scale_factor_changed(100, 144, [2040, 1320], work);
    assert_eq!(r.min, [1590, 1050]);
    assert_eq!(r.max, [2560, 1440]);
    assert_eq!(r.inner, [2040, 1320]);
    // Vuot gioi han moi: chi kep kich thuoc (khong ep vi tri vao vung lam viec).
    let r2 = window_scale::on_scale_factor_changed(100, 144, [2700, 900], work);
    assert_eq!(r2.inner, [2560, 1050]);
    assert_eq!(r2.min, [1590, 1050]);
    assert_eq!(r2.max, [2560, 1440]);
    // Vung lam viec nho hon min: min/max bi kep theo vung lam viec.
    let tiny = window_scale::on_scale_factor_changed(100, 144, [100, 100], [0, 0, 800, 500]);
    assert_eq!(tiny.min, [800, 500]);
    assert_eq!(tiny.max, [800, 500]);
    assert_eq!(tiny.inner, [800, 500]);
}

#[test]
fn window_keo_tieu_de_dong_goi_lparam_theo_gia_tri_toa_do_am() {
    // Toa do am (man ben trai/tren): tung truong 16 bit giu dung gia tri.
    let v = window_scale::drag_lparam(-100, -200);
    let u = v as u64;
    assert_eq!(u >> 32, 0, "lparam chi dung 32 bit thap");
    let x = (u & 0xFFFF) as u16 as i16;
    let y = ((u >> 16) & 0xFFFF) as u16 as i16;
    assert_eq!((x, y), (-100, -200));
    // Toa do duong.
    let vp = window_scale::drag_lparam(300, 500);
    let up = vp as u64;
    assert_eq!((up & 0xFFFF) as i32, 300);
    assert_eq!(((up >> 16) & 0xFFFF) as i32, 500);
}

#[test]
fn window_hien_lai_luon_kep_vao_vung_lam_viec_hien_tai() {
    let work = [0, 0, 1920, 1040];
    let rect = [280, 100, 1360, 880];
    // Khung da hop le: khong doi pixel nao.
    let same = window_scale::on_show(100, 100, 96, rect, work);
    assert_eq!(same.rect, rect);
    assert_eq!(same.min, [1060, 700]);
    assert_eq!(same.max, [1760, 1040]);
    // Giu nguyen x, y; chi doi khi co da kep thuc su loi ra ngoai vung lam viec.
    // Vi du bat buoc: khung [0,50,1800,900] -> x = 0 (khong phai 20).
    let keep = window_scale::on_show(100, 100, 96, [0, 50, 1800, 900], work);
    assert_eq!(keep.rect, [0, 50, 1760, 900]);
    assert_eq!(keep.rect[0], 0);
    // x/y chi bi doi khi w/h da kep van loi ra ngoai vung lam viec.
    let edge = window_scale::on_show(100, 100, 96, [200, 300, 1800, 900], work);
    assert_eq!(edge.rect, [160, 140, 1760, 900]);
    // Do phan giai giam: cua so 1600x900 bi kep vao vung lam viec 1280x680.
    let small = [0, 0, 1280, 680];
    let clamped = window_scale::on_show(100, 100, 96, [100, 50, 1600, 900], small);
    assert_eq!(clamped.rect, [0, 0, 1280, 680]);
    assert_eq!(clamped.min, [1060, 680]);
    assert_eq!(clamped.max, [1280, 680]);
    // Doi co: theo dung ti le nhu resize_for_scale.
    assert_eq!(
        window_scale::on_show(100, 150, 96, rect, work).rect,
        window_scale::resize_for_scale(100, 150, 96, rect, work).rect
    );
}

#[test]
fn window_gioi_han_hoan_khi_phong_to_thu_nho() {
    let cfg = UiCfg {
        close_to_tray: true,
        tray_release_ui: false,
    };
    let mut m = WindowMachine::new(cfg);
    m.show(1.0);
    // Sau WM_DPICHANGED: dat co cho, chua ap dung ngay trong callback.
    m.request_limits();
    assert!(m.limits_pending());
    // Dang phong to / thu nho: giu nguyen cho, khong xoa co MAXIMIZED.
    assert!(!m.take_limits_if_normal(false));
    assert!(m.limits_pending());
    // Ve binh thuong: nha co de cap nhat gioi han mot lan.
    assert!(m.take_limits_if_normal(true));
    assert!(!m.limits_pending());
    assert!(!m.take_limits_if_normal(true));
    // Huy cua so thi bo cho.
    m.request_limits();
    m.window_destroyed(2.0);
    assert!(!m.limits_pending());
}

#[test]
fn window_dat_lai_khung_sau_set_rect_mot_lan() {
    let want = [200, 100, 1360, 880];
    // Dung khung/DPI: khong dat lai.
    assert!(!window_scale::needs_reapply(
        want,
        144,
        Some(want),
        144,
        false
    ));
    // Bi WM_DPICHANGED ghi de rect hoac DPI khac: dat lai mot lan.
    assert!(window_scale::needs_reapply(
        want,
        144,
        Some([0, 0, 2040, 1320]),
        144,
        false
    ));
    assert!(window_scale::needs_reapply(
        want,
        144,
        Some(want),
        96,
        false
    ));
    assert!(!window_scale::needs_reapply(want, 96, None, 96, false));
    assert!(window_scale::needs_reapply(want, 96, None, 144, false));
    // Da dat lai lan nua (retried=true): khong lap vo han.
    assert!(!window_scale::needs_reapply(
        want,
        144,
        Some([0, 0, 2040, 1320]),
        144,
        true
    ));
}

#[test]
fn window_trang_nap_xong_khi_dang_an_moi_gui_lai_hidden() {
    let cfg = UiCfg {
        close_to_tray: true,
        tray_release_ui: false,
    };
    // Khoi dong an (--tray, giu WebView): trang nap xong -> phai gui hidden.
    let mut m = WindowMachine::new(cfg);
    m.initial(true);
    assert_eq!(m.phase(), Phase::Hidden);
    assert!(m.loaded_hidden());
    assert_eq!(m.window_loaded(), vec![UiCommand::SendHidden]);
    assert!(m.loaded_hidden());
    // An truoc khi trang nap xong cung phai gui hidden khi nap xong.
    let mut m2 = WindowMachine::new(cfg);
    m2.initial(false);
    assert_eq!(m2.phase(), Phase::Visible);
    assert!(!m2.loaded_hidden());
    m2.hide(1.0);
    assert_eq!(m2.phase(), Phase::Hidden);
    assert!(m2.loaded_hidden());
    assert_eq!(m2.window_loaded(), vec![UiCommand::SendHidden]);
    assert!(m2.loaded_hidden());
    // Da hien lai truoc khi trang nap xong: khong gui hidden.
    let mut m3 = WindowMachine::new(cfg);
    m3.initial(true);
    m3.show(1.0);
    assert_eq!(m3.phase(), Phase::Visible);
    assert!(!m3.loaded_hidden());
    assert!(m3.window_loaded().is_empty());
    assert!(!m3.loaded_hidden());
}
