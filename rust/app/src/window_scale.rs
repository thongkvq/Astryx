//! Tinh khung cua so theo "Co giao dien" 100/125/150 % va DPI (thuan, test tren Linux).
//! Chuyen tu `win_guard.lock` (Python): doi co theo ti le moi/cu giu tam, kep trong
//! [toi thieu, toi da] va nam tron trong vung lam viec cua man hien tai.
//! Moi hinh chu nhat la [x, y, w, h] (pixel vat ly); `work` cung vay.
//! Moi ham deu nhan gia tri rac: co la -> 100, DPI 0 -> 96, vung lam viec rong -> bo qua kep.

/// Cac muc phong hop le.
pub const UI_SCALES: [i32; 3] = [100, 125, 150];
/// Co toi thieu o 100 %, DPI 96 (pixel vat ly).
pub const BASE_MIN: [i32; 2] = [1060, 700];
/// Co toi da o 100 %, DPI 96.
pub const BASE_MAX: [i32; 2] = [1760, 1100];
/// Co mac dinh khi mo cua so (100 %, DPI 96).
pub const BASE_SIZE: [i32; 2] = [1360, 880];

/// Ket qua tinh khung: hinh chu nhat moi, min [w, h], max [w, h].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScaleResult {
    pub rect: [i32; 4],
    pub min: [i32; 2],
    pub max: [i32; 2],
}

/// Ke hoach mo cua so: DPI/vung lam viec cua man dich + khung/min/max tinh theo do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OpenPlan {
    pub dpi: u32,
    pub work: [i32; 4],
    pub frame: ScaleResult,
}

/// Ket qua xu ly `ScaleFactorChanged`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DpiChange {
    pub min: [i32; 2],
    pub max: [i32; 2],
    /// Kich thuoc inner moi (vat ly) sau khi kep; chi khac khi vuot [min, max].
    pub inner: [u32; 2],
}

/// Chuan hoa co giao dien: chi 100/125/150, khac -> 100 (nhu `win_guard.norm_scale`).
pub fn norm_scale(pct: i32) -> i32 {
    if UI_SCALES.contains(&pct) {
        pct
    } else {
        100
    }
}

fn dpi_or_96(dpi: u32) -> i64 {
    if dpi == 0 {
        96
    } else {
        dpi as i64
    }
}

/// base * pct/100 * dpi/96, cat phan du (giong `int()` cua Python).
fn scaled(base: i32, pct: i32, dpi: u32) -> i32 {
    let v = base as i64 * norm_scale(pct) as i64 * dpi_or_96(dpi) / (100 * 96);
    v.clamp(i32::MIN as i64, i32::MAX as i64) as i32
}

fn work_ok(work: [i32; 4]) -> bool {
    work[2] > 0 && work[3] > 0
}

/// Min/max cua co `pct` tren vung lam viec `work`:
/// - min = 1060x700 x co x DPI/96, khong lon hon vung lam viec
/// - max = 1760x1100 x co x DPI/96, khong lon hon vung lam viec, khong nho hon min
pub fn limits(pct: i32, dpi: u32, work: [i32; 4]) -> ([i32; 2], [i32; 2]) {
    let pct = norm_scale(pct);
    let mut min = [
        scaled(BASE_MIN[0], pct, dpi),
        scaled(BASE_MIN[1], pct, dpi),
    ];
    let mut max = [
        scaled(BASE_MAX[0], pct, dpi),
        scaled(BASE_MAX[1], pct, dpi),
    ];
    if work_ok(work) {
        min[0] = min[0].min(work[2]);
        min[1] = min[1].min(work[3]);
        max[0] = max[0].min(work[2]);
        max[1] = max[1].min(work[3]);
    }
    max[0] = max[0].max(min[0]);
    max[1] = max[1].max(min[1]);
    (min, max)
}

/// Kep vi tri de ca khung nam tron trong vung lam viec (neu vung lam viec hop le).
fn clamp_pos(x: i32, y: i32, w: i32, h: i32, work: [i32; 4]) -> [i32; 4] {
    if !work_ok(work) {
        return [x, y, w, h];
    }
    let right = work[0].saturating_add(work[2]);
    let bottom = work[1].saturating_add(work[3]);
    let max_x = right.saturating_sub(w).max(work[0]);
    let max_y = bottom.saturating_sub(h).max(work[1]);
    [
        x.clamp(work[0], max_x),
        y.clamp(work[1], max_y),
        w,
        h,
    ]
}

/// Kep kich thuoc vao [min, max] nhung giu nguyen x, y; chi doi x/y khi
/// khung da kep thuc su loi ra ngoai vung lam viec (giong `win_guard.lock`).
fn clamp_rect_keep_xy(
    rect: [i32; 4],
    min: [i32; 2],
    max: [i32; 2],
    work: [i32; 4],
) -> [i32; 4] {
    let [x, y, w, h] = rect;
    let nw = w.clamp(min[0], max[0]);
    let nh = h.clamp(min[1], max[1]);
    clamp_pos(x, y, nw, nh, work)
}

/// Doi co giao dien khi dang chay.
/// - Cung co: tra nguyen `rect`, khong doi khung.
/// - Khac co: doi ti le `new/old` (cat phan du) giu tam nhu `win_guard.lock(resize_ratio)`,
///   kep kich thuoc vao [min, max], roi kep vi tri vao vung lam viec.
pub fn resize_for_scale(
    old_pct: i32,
    new_pct: i32,
    dpi: u32,
    rect: [i32; 4],
    work: [i32; 4],
) -> ScaleResult {
    let old_pct = norm_scale(old_pct);
    let new_pct = norm_scale(new_pct);
    let (min, max) = limits(new_pct, dpi, work);
    if old_pct == new_pct {
        return ScaleResult { rect, min, max };
    }
    let [x, y, w, h] = rect;
    let cx = x.saturating_add(w / 2);
    let cy = y.saturating_add(h / 2);
    let nw = ((w as i64 * new_pct as i64) / old_pct as i64) as i32;
    let nh = ((h as i64 * new_pct as i64) / old_pct as i64) as i32;
    let nw = nw.clamp(min[0], max[0]);
    let nh = nh.clamp(min[1], max[1]);
    let nx = cx.saturating_sub(nw / 2);
    let ny = cy.saturating_sub(nh / 2);
    ScaleResult {
        rect: clamp_pos(nx, ny, nw, nh, work),
        min,
        max,
    }
}

/// Khung khi mo app / mo lai tu khay.
/// - Co `geom` [x, y, w, h] da luu: khoi phuc roi kep kich thuoc vao [min, max]
///   (giu tam; nho hon min thi noi ra) va kep vi tri vao vung lam viec.
/// - Khong co `geom`: 1360x880 x co x DPI/96, dat giua vung lam viec.
pub fn open_rect(
    pct: i32,
    dpi: u32,
    geom: Option<[i32; 4]>,
    work: [i32; 4],
) -> ScaleResult {
    let pct = norm_scale(pct);
    let (min, max) = limits(pct, dpi, work);
    match geom {
        Some(g) if g[2] > 0 && g[3] > 0 => {
            let [x, y, w, h] = g;
            let cx = x.saturating_add(w / 2);
            let cy = y.saturating_add(h / 2);
            let nw = w.clamp(min[0], max[0]);
            let nh = h.clamp(min[1], max[1]);
            let nx = cx.saturating_sub(nw / 2);
            let ny = cy.saturating_sub(nh / 2);
            ScaleResult {
                rect: clamp_pos(nx, ny, nw, nh, work),
                min,
                max,
            }
        }
        _ => {
            let nw = scaled(BASE_SIZE[0], pct, dpi).clamp(min[0], max[0]);
            let nh = scaled(BASE_SIZE[1], pct, dpi).clamp(min[1], max[1]);
            let (nx, ny) = if work_ok(work) {
                (
                    work[0].saturating_add((work[2] - nw) / 2),
                    work[1].saturating_add((work[3] - nh) / 2),
                )
            } else {
                (0, 0)
            };
            ScaleResult {
                rect: clamp_pos(nx, ny, nw, nh, work),
                min,
                max,
            }
        }
    }
}

/// Ke hoach mo cua so tren man dich: co `geom` hop le va `target` (DPI + vung lam viec
/// cua man ma `MonitorFromRect` tra ve cho geom) thi tinh theo man dich, ke ca khi geom
/// chi nam tren thanh tac vu (open_rect se kep vao vung lam viec, giong win_guard);
/// khong co man nao chua geom thi bo qua `geom`, dung man hien tai voi vi tri/co mac dinh.
pub fn plan_open(
    pct: i32,
    geom: Option<[i32; 4]>,
    current_dpi: u32,
    current_work: [i32; 4],
    target: Option<(u32, [i32; 4])>,
) -> OpenPlan {
    let geom_ok = match geom {
        Some(g) if g[2] > 0 && g[3] > 0 => Some(g),
        _ => None,
    };
    let target_ok = match (geom_ok, target) {
        (Some(_), Some(t)) => Some(t),
        _ => None,
    };
    let (dpi, work, use_geom) = match target_ok {
        Some((tdpi, twork)) => (dpi_or_96(tdpi) as u32, twork, true),
        None => (dpi_or_96(current_dpi) as u32, current_work, false),
    };
    OpenPlan {
        dpi,
        work,
        frame: open_rect(pct, dpi, if use_geom { geom_ok } else { None }, work),
    }
}

/// Sau khi dat khung (`set_rect`) tren man dich, doc lai rect/DPI mot lan:
/// neu khac thi dat lai mot lan nua (khong lap vo han).
pub fn needs_reapply(
    expected_rect: [i32; 4],
    expected_dpi: u32,
    actual_rect: Option<[i32; 4]>,
    actual_dpi: u32,
    retried: bool,
) -> bool {
    if retried {
        return false;
    }
    match actual_rect {
        Some(r) => r != expected_rect || actual_dpi != expected_dpi,
        None => actual_dpi != expected_dpi,
    }
}

/// DPI tu `scale_factor` cua tao (dpi/96), lam tron; rac/khong hop le -> 96.
pub fn dpi_from_scale_factor(sf: f64) -> u32 {
    if sf.is_finite() && sf > 0.0 {
        let d = (sf * 96.0).round();
        if d >= 1.0 && d <= u32::MAX as f64 {
            return d as u32;
        }
    }
    96
}

/// Xu ly `ScaleFactorChanged`: cap nhat min/max theo DPI moi + vung lam viec, chi kep
/// kich thuoc khi thuc su vuot [min, max]; khong doi vi tri, khong ep ve vung lam viec.
pub fn on_scale_factor_changed(
    pct: i32,
    new_dpi: u32,
    inner: [u32; 2],
    work: [i32; 4],
) -> DpiChange {
    let (min, max) = limits(pct, new_dpi, work);
    let lo_w = min[0].max(1) as u64;
    let lo_h = min[1].max(1) as u64;
    let hi_w = max[0].max(min[0]).max(1) as u64;
    let hi_h = max[1].max(min[1]).max(1) as u64;
    let w = (inner[0] as u64).clamp(lo_w, hi_w) as u32;
    let h = (inner[1] as u64).clamp(lo_h, hi_h) as u32;
    DpiChange {
        min,
        max,
        inner: [w, h],
    }
}

/// Hien lai cua so: cung co thi luon kep vi tri/kich thuoc vao gioi han + vung lam viec
/// hien tai; doi co thi theo ti le nhu `resize_for_scale`.
pub fn on_show(
    old_pct: i32,
    new_pct: i32,
    dpi: u32,
    rect: [i32; 4],
    work: [i32; 4],
) -> ScaleResult {
    if norm_scale(old_pct) == norm_scale(new_pct) {
        let (min, max) = limits(new_pct, dpi, work);
        ScaleResult {
            rect: clamp_rect_keep_xy(rect, min, max, work),
            min,
            max,
        }
    } else {
        resize_for_scale(old_pct, new_pct, dpi, rect, work)
    }
}

/// Dong goi toa do con tro thanh lParam cho `WM_NCLBUTTONDOWN` (giong `win_guard.py`
/// `begin_drag`): hai truong 16 bit, theo gia tri (toa do am van giu bit 16 dung).
pub fn drag_lparam(x: i32, y: i32) -> isize {
    let x16 = (x as u32 & 0xFFFF) as usize;
    let y16 = (y as u32 & 0xFFFF) as usize;
    ((y16 << 16) | x16) as isize
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Man 2560x1440, thanh tac vu doc ben trai rong 160 px.
    const WORK_2560: [i32; 4] = [160, 0, 2400, 1440];

    #[test]
    fn norm_scale_rac_ve_100() {
        assert_eq!(norm_scale(100), 100);
        assert_eq!(norm_scale(125), 125);
        assert_eq!(norm_scale(150), 150);
        for bad in [0, 50, 99, 101, 124, 126, 149, 151, 200, -100, i32::MIN, i32::MAX] {
            assert_eq!(norm_scale(bad), 100, "co rac {bad}");
        }
    }

    #[test]
    fn gioi_han_theo_co_va_dpi() {
        assert_eq!(limits(100, 96, WORK_2560), ([1060, 700], [1760, 1100]));
        assert_eq!(limits(125, 96, WORK_2560), ([1325, 875], [2200, 1375]));
        assert_eq!(limits(150, 96, WORK_2560), ([1590, 1050], [2400, 1440]));
        // DPI 144 = 1.5x; 100 %: 1060*1.5=1590, 700*1.5=1050, 1760*1.5=2640 -> 2400, 1100*1.5=1650 -> 1440.
        assert_eq!(limits(100, 144, WORK_2560), ([1590, 1050], [2400, 1440]));
        // Man 1920x1080: max bi kep theo man; min cung khong vuot man.
        assert_eq!(limits(150, 96, [0, 0, 1920, 1080]), ([1590, 1050], [1920, 1080]));
        // Man nho hon min: min = vung lam viec, max = min.
        assert_eq!(limits(150, 96, [0, 0, 800, 500]), ([800, 500], [800, 500]));
        // DPI 0 -> 96; co rac -> 100.
        assert_eq!(limits(999, 0, WORK_2560), ([1060, 700], [1760, 1100]));
        // Vung lam viec rong/am -> khong kep.
        assert_eq!(limits(100, 96, [0, 0, 0, 0]), ([1060, 700], [1760, 1100]));
        assert_eq!(limits(100, 96, [0, 0, -5, 100]), ([1060, 700], [1760, 1100]));
    }

    #[test]
    fn man_2560_thanh_tac_vu_trai_125_sang_100_va_150() {
        let start = [674, 341, 1465, 900];
        // 125 -> 100: 1465*100/125=1172, 900*100/125=720; tam (1406, 791).
        let r = resize_for_scale(125, 100, 96, start, WORK_2560);
        assert_eq!(r.rect, [820, 431, 1172, 720]);
        assert_eq!(r.min, [1060, 700]);
        assert_eq!(r.max, [1760, 1100]);
        // 125 -> 150: 1465*150/125=1758, 900*150/125=1080; tam (1406, 791).
        let r = resize_for_scale(125, 150, 96, start, WORK_2560);
        assert_eq!(r.rect, [527, 251, 1758, 1080]);
        assert_eq!(r.min, [1590, 1050]);
        assert_eq!(r.max, [2400, 1440]);
        // Ket qua nam tron trong vung lam viec (x >= 160).
        for res in [
            resize_for_scale(125, 100, 96, start, WORK_2560),
            resize_for_scale(125, 150, 96, start, WORK_2560),
        ] {
            let [x, y, w, h] = res.rect;
            assert!(x >= WORK_2560[0] && y >= WORK_2560[1]);
            assert!(x + w <= WORK_2560[0] + WORK_2560[2]);
            assert!(y + h <= WORK_2560[1] + WORK_2560[3]);
        }
    }

    #[test]
    fn man_1920_1080_o_150_bi_kep() {
        let work = [0, 0, 1920, 1080];
        let r = resize_for_scale(100, 150, 96, [280, 100, 1360, 880], work);
        assert_eq!(r.rect, [0, 0, 1920, 1080]);
        assert_eq!(r.min, [1590, 1050]);
        assert_eq!(r.max, [1920, 1080]);
        // Man co thanh tac vu duoi (cao 1040): min/max cung bi kep theo chieu cao.
        let work2 = [0, 0, 1920, 1040];
        let r = resize_for_scale(100, 150, 96, [280, 100, 1360, 880], work2);
        assert_eq!(r.rect, [0, 0, 1920, 1040]);
        assert_eq!(r.min, [1590, 1040]);
        assert_eq!(r.max, [1920, 1040]);
    }

    #[test]
    fn dpi_144_phong_dung_ti_le() {
        let work = [0, 0, 3840, 2160];
        // Mo mac dinh o 100 %, DPI 144: 1360*1.5=2040, 880*1.5=1320, giua man.
        let r = open_rect(100, 144, None, work);
        assert_eq!(r.rect, [900, 420, 2040, 1320]);
        assert_eq!(r.min, [1590, 1050]);
        assert_eq!(r.max, [2640, 1650]);
        // Doi 100 -> 125 o DPI 144: ti le 1.25; min 1325*1.5=1987 (cat du), 875*1.5=1312.
        let r = resize_for_scale(100, 125, 144, [900, 420, 2040, 1320], work);
        assert_eq!(r.rect, [645, 255, 2550, 1650]);
        assert_eq!(r.min, [1987, 1312]);
        assert_eq!(r.max, [3300, 2062]);
        // DPI 0 duoc coi nhu 96.
        assert_eq!(
            resize_for_scale(100, 125, 0, [280, 100, 1360, 880], WORK_2560).rect,
            resize_for_scale(100, 125, 96, [280, 100, 1360, 880], WORK_2560).rect
        );
    }

    #[test]
    fn toa_do_am_man_phu_ben_trai() {
        let work = [-1920, 0, 1920, 1040];
        // 100 -> 150 tren man phu am: 1360x880 -> 2040x1320 -> kep 1920x1040, ve goc vung lam viec.
        let r = resize_for_scale(100, 150, 96, [-1500, 100, 1360, 880], work);
        assert_eq!(r.rect, [-1920, 0, 1920, 1040]);
        assert_eq!(r.min, [1590, 1040]);
        assert_eq!(r.max, [1920, 1040]);
        // 125 -> 100 tren man phu: giu tam, khong duoc vuot qua mep phai.
        let r = resize_for_scale(125, 100, 96, [-1500, 100, 1700, 1100], work);
        assert_eq!(r.rect, [-1360, 160, 1360, 880]);
    }

    #[test]
    fn di_vong_100_150_100_va_125_khong_lech() {
        let work = [0, 0, 3840, 2160];
        let start = open_rect(100, 96, None, work).rect;
        let mut cur = start;
        for (old, new) in [(100, 150), (150, 125), (125, 100)] {
            cur = resize_for_scale(old, new, 96, cur, work).rect;
        }
        assert_eq!(cur, start);
        // Vong khac: 100 -> 125 -> 150 -> 125 -> 100.
        let mut cur = start;
        for (old, new) in [(100, 125), (125, 150), (150, 125), (125, 100)] {
            cur = resize_for_scale(old, new, 96, cur, work).rect;
        }
        assert_eq!(cur, start);
        // Bat ke co nao cung khong lech qua 2 px so voi co ban.
        for (x, y, w, h) in [(cur[0], cur[1], cur[2], cur[3])] {
            assert!((x - start[0]).abs() <= 2);
            assert!((y - start[1]).abs() <= 2);
            assert!((w - start[2]).abs() <= 2);
            assert!((h - start[3]).abs() <= 2);
        }
    }

    #[test]
    fn bam_lai_dung_co_cu_khong_doi_khung() {
        let work = WORK_2560;
        let rect = [674, 341, 1465, 900];
        for pct in [100, 125, 150] {
            let r = resize_for_scale(pct, pct, 96, rect, work);
            assert_eq!(r.rect, rect, "co {pct}");
            let (min, max) = limits(pct, 96, work);
            assert_eq!(r.min, min);
            assert_eq!(r.max, max);
        }
        // Co rac: ca hai chuan hoa ve 100 -> khong doi khung.
        assert_eq!(resize_for_scale(999, 0, 96, rect, work).rect, rect);
    }

    #[test]
    fn mo_cua_so_khoi_phuc_geom_va_noi_len_min() {
        let work = WORK_2560;
        // Khong co geom: 100 % -> 1360x880 giua vung lam viec [160,0,2400,1440].
        let r = open_rect(100, 96, None, work);
        assert_eq!(r.rect, [680, 280, 1360, 880]);
        // Geom nho hon min cua 150 % (1590x1050): noi len giu tam.
        let r = open_rect(150, 96, Some([1000, 500, 1000, 700]), work);
        assert_eq!(r.rect, [705, 325, 1590, 1050]);
        // Geom lon hon max cua 100 %: kep lai giu tam.
        let r = open_rect(100, 96, Some([300, 200, 2000, 1200]), work);
        assert_eq!(r.rect, [420, 250, 1760, 1100]);
        // Geom nam ngoai vung lam viec: keo vao trong.
        let r = open_rect(100, 96, Some([-500, -300, 1300, 800]), work);
        assert_eq!(r.rect, [160, 0, 1300, 800]);
        // Geom rac (rong/am) -> co mac dinh.
        let r = open_rect(100, 96, Some([10, 10, 0, -5]), work);
        assert_eq!(r.rect, [680, 280, 1360, 880]);
        // Mo o 150 % khong co geom tren man 1920x1080: mac dinh 2040x1320 -> kep 1920x1080.
        let r = open_rect(150, 96, None, [0, 0, 1920, 1080]);
        assert_eq!(r.rect, [0, 0, 1920, 1080]);
        // Mo lai 150 % voi geom cu 1360x880 -> noi len 1590x1050.
        let r = open_rect(150, 96, Some([280, 100, 1360, 880]), work);
        assert_eq!(r.rect, [165, 15, 1590, 1050]);
    }

    #[test]
    fn ui_scale_rac_khi_mo_ve_100() {
        let r = open_rect(777, 96, None, [0, 0, 1920, 1080]);
        assert_eq!(r.rect, [280, 100, 1360, 880]);
        assert_eq!(r.min, [1060, 700]);
        assert_eq!(r.max, [1760, 1080]);
    }
}
