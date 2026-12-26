//! `ImageDraw`: line, point, rectangle, rounded_rectangle, ellipse, arc, polygon.
//!
//! Mo phong sat ban C cua Pillow (`_imaging.c` / `draw.c`) va lop Python
//! `PIL/ImageDraw.py`: toa do float -> int bang cach cat ve 0, ve line bang
//! Bresenham, ve line day bang polygon, ellipse/arc dung thuat toan
//! quarter-ellipse cua Pillow, polygon fill dung scanline voi tinh toan f32.
//! Cac ham cong khai nhan toa do f64; toa do khong huu han hoac qua lon tra
//! ve loi thay vi vong lap vo han.
use super::{Color, Error, Image, Mode, Result};

/// Che do nap mau khi ve: "Plain" (giong mode anh) hay "RGBA" (tron alpha).
///
/// Luu y: Pillow chi tron khi `ImageDraw.Draw(anh_RGB, "RGBA")`. Voi anh
/// RGBA, mode "RGBA" trung voi mode anh nen ghi de (khong tron). Voi anh L,
/// Pillow bao `ValueError("mode mismatch")`; o day cac ham ve tra
/// `Err(Error::Invalid("mode mismatch"))`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ink {
    Plain,
    Rgba,
}

/// Kieu noi cac doan cua `line` (giong `joint="curve"`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Joint {
    Curve,
}

/// Doi tuong ve (giu tham chieu den anh dich).
pub struct Draw<'a> {
    pub image: &'a mut Image,
    pub ink: Ink,
}

impl Image {
    /// Nhu `ImageDraw.Draw(im, mode)`: mode "RGBA" -> `Ink::Rgba`, con lai Plain.
    pub fn draw(&mut self, ink: Ink) -> Draw<'_> {
        Draw { image: self, ink }
    }
}

// Gioi han an toan: toa do ngoai ±2e9 bi cat, cac vong lap tuyen tinh bi chan.
const MAX_ABS_COORD: f64 = 2.0e9;
const MAX_LINE_SPAN: i64 = 4_000_000;
const MAX_ELLIPSE_SPAN: i64 = 2_000_000;

/// Gia tri ink da ma hoa giong `getink` cua Pillow (4 byte r,g,b,a).
/// Voi anh L chi byte r duoc dung/dung de so sanh.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Ink32 {
    r: u8,
    g: u8,
    b: u8,
    a: u8,
}

impl Ink32 {
    fn gray(v: u8) -> Ink32 {
        Ink32 {
            r: v,
            g: 0,
            b: 0,
            a: 0,
        }
    }
}

fn div255(v: u32) -> u8 {
    // DIV255: SHIFTFORDIV255(a + 128)
    let t = v + 128;
    (((t >> 8) + t) >> 8) as u8
}

fn blend_channel(dst: u8, src: u8, mask: u8) -> u8 {
    let v = dst as u32 * (255 - mask as u32) + src as u32 * mask as u32;
    div255(v)
}

/// Canvas ve pixel: hoac vao anh dich, hoac vao anh mask 1 kenh.
struct Canvas<'a> {
    data: &'a mut [u8],
    w: u32,
    h: u32,
    mode: Mode,
    /// true = anh RGB dang ve bang Ink::Rgba (tron RGB).
    blend: bool,
}

impl<'a> Canvas<'a> {
    #[inline]
    fn put_unchecked(&mut self, ink: Ink32, x: i64, y: i64) {
        let off = ((y as usize) * (self.w as usize) + (x as usize)) * self.mode.channels();
        match self.mode {
            Mode::L => {
                let v = if self.blend {
                    blend_channel(self.data[off], ink.r, ink.a)
                } else {
                    ink.r
                };
                self.data[off] = v;
            }
            Mode::Rgb => {
                if self.blend {
                    let o = off;
                    let d0 = self.data[o];
                    let d1 = self.data[o + 1];
                    let d2 = self.data[o + 2];
                    self.data[o] = blend_channel(d0, ink.r, ink.a);
                    self.data[o + 1] = blend_channel(d1, ink.g, ink.a);
                    self.data[o + 2] = blend_channel(d2, ink.b, ink.a);
                } else {
                    self.data[off] = ink.r;
                    self.data[off + 1] = ink.g;
                    self.data[off + 2] = ink.b;
                }
            }
            Mode::Rgba => {
                if self.blend {
                    let o = off;
                    let d0 = self.data[o];
                    let d1 = self.data[o + 1];
                    let d2 = self.data[o + 2];
                    let d3 = self.data[o + 3];
                    self.data[o] = blend_channel(d0, ink.r, ink.a);
                    self.data[o + 1] = blend_channel(d1, ink.g, ink.a);
                    self.data[o + 2] = blend_channel(d2, ink.b, ink.a);
                    self.data[o + 3] = blend_channel(d3, ink.a, ink.a);
                } else {
                    self.data[off] = ink.r;
                    self.data[off + 1] = ink.g;
                    self.data[off + 2] = ink.b;
                    self.data[off + 3] = ink.a;
                }
            }
        }
    }

    #[inline]
    fn put(&mut self, ink: Ink32, x: i64, y: i64) {
        if x < 0 || y < 0 || x >= self.w as i64 || y >= self.h as i64 {
            return;
        }
        self.put_unchecked(ink, x, y);
    }

    /// `hline8/32/32rgba`: cat x theo bien roi to ca doan.
    fn hline(&mut self, ink: Ink32, mut x0: i64, y: i64, mut x1: i64) {
        if y < 0 || y >= self.h as i64 {
            return;
        }
        if x0 < 0 {
            x0 = 0;
        } else if x0 >= self.w as i64 {
            return;
        }
        if x1 < 0 {
            return;
        } else if x1 >= self.w as i64 {
            x1 = self.w as i64 - 1;
        }
        if x0 <= x1 {
            for x in x0..=x1 {
                self.put_unchecked(ink, x, y);
            }
        }
    }

    /// `line8/32`: Bresenham goc (khong ve diem cuoi) + cat doan ngang/doc.
    fn line1(&mut self, ink: Ink32, x0: i64, y0: i64, x1: i64, y1: i64) {
        let mut dx = x1 - x0;
        let mut dy = y1 - y0;
        let xs = if dx < 0 {
            dx = -dx;
            -1
        } else {
            1
        };
        let ys = if dy < 0 {
            dy = -dy;
            -1
        } else {
            1
        };
        let x = x0;
        let y = y0;
        if dx == 0 {
            // thang dung: cac diem y0 + ys*i, i < dy; cat theo anh
            if x < 0 || x >= self.w as i64 || dy == 0 {
                return;
            }
            let last = y1 - ys;
            let (lo, hi) = if y <= last { (y, last) } else { (last, y) };
            let lo = lo.max(0);
            let hi = hi.min(self.h as i64 - 1);
            if lo <= hi {
                for yy in lo..=hi {
                    self.put_unchecked(ink, x, yy);
                }
            }
        } else if dy == 0 {
            // nam ngang: cac diem x0 + xs*i, i < dx; cat theo anh
            if y < 0 || y >= self.h as i64 {
                return;
            }
            let last = x1 - xs;
            let (lo, hi) = if x <= last { (x, last) } else { (last, x) };
            let lo = lo.max(0);
            let hi = hi.min(self.w as i64 - 1);
            if lo <= hi {
                for xx in lo..=hi {
                    self.put_unchecked(ink, xx, y);
                }
            }
        } else if dx > dy {
            let n = dx;
            let mut e = dy * 2 - dx;
            let dx2 = dx * 2;
            let dy2 = dy * 2;
            let mut xx = x;
            let mut yy = y;
            for _ in 0..n {
                self.put(ink, xx, yy);
                if e >= 0 {
                    yy += ys;
                    e -= dx2;
                }
                e += dy2;
                xx += xs;
            }
        } else {
            let n = dy;
            let mut e = dx * 2 - dy;
            let dx2 = dx * 2;
            let dy2 = dy * 2;
            let mut xx = x;
            let mut yy = y;
            for _ in 0..n {
                self.put(ink, xx, yy);
                if e >= 0 {
                    xx += xs;
                    e -= dy2;
                }
                e += dx2;
                yy += ys;
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Polygon fill (Edge + scanline f32 giong Pillow)

#[derive(Clone, Copy)]
struct Edge {
    x0: i64,
    y0: i64,
    xmin: i64,
    ymin: i64,
    xmax: i64,
    ymax: i64,
    dx: f32,
}

fn add_edge(e: &mut Edge, x0: i64, y0: i64, x1: i64, y1: i64) {
    if x0 <= x1 {
        e.xmin = x0;
        e.xmax = x1;
    } else {
        e.xmin = x1;
        e.xmax = x0;
    }
    if y0 <= y1 {
        e.ymin = y0;
        e.ymax = y1;
    } else {
        e.ymin = y1;
        e.ymax = y0;
    }
    if y0 == y1 {
        e.dx = 0.0;
    } else {
        e.dx = ((x1 - x0) as f32) / ((y1 - y0) as f32);
    }
    e.x0 = x0;
    e.y0 = y0;
}

fn round_up(f: f64) -> i64 {
    // ROUND_UP cua Pillow: lam tron ra xa 0
    if f >= 0.0 {
        (f + 0.5).floor() as i64
    } else {
        -((-f + 0.5).floor() as i64)
    }
}

fn round_down(f: f64) -> i64 {
    // ROUND_DOWN cua Pillow: lam tron ve 0
    if f >= 0.0 {
        (f - 0.5).ceil() as i64
    } else {
        -((-f - 0.5).ceil() as i64)
    }
}

fn draw_horizontal_lines(cv: &mut Canvas, edges: &[Edge], ink: Ink32, x_pos: &mut i64, y: i64) {
    let n = edges.len();
    for i in 0..n {
        let e = &edges[i];
        if e.ymin == y && e.ymin == e.ymax {
            let mut xmin = e.xmin;
            if *x_pos != -1 && *x_pos < xmin {
                continue;
            }
            let xmax = e.xmax;
            if *x_pos > xmin {
                xmin = *x_pos;
                if xmax < xmin {
                    continue;
                }
            }
            cv.hline(ink, xmin, e.ymin, xmax);
            *x_pos = xmax + 1;
        }
    }
}

/// `polygon_generic`: `has_alpha` = 1 khi anh RGB ve bang Ink::Rgba.
fn polygon_generic(cv: &mut Canvas, edges: &[Edge], ink: Ink32, has_alpha: bool) {
    let n = edges.len();
    if n == 0 {
        return;
    }
    let mut ymin: i64 = cv.h as i64 - 1;
    let mut ymax: i64 = 0;
    let mut table: Vec<usize> = Vec::with_capacity(n);
    for (i, e) in edges.iter().enumerate() {
        if ymin > e.ymin {
            ymin = e.ymin;
        }
        if ymax < e.ymax {
            ymax = e.ymax;
        }
        if e.ymin == e.ymax {
            if !has_alpha {
                cv.hline(ink, e.xmin, e.ymin, e.xmax);
            }
            continue;
        }
        table.push(i);
    }
    let edge_count = table.len();
    if ymin < 0 {
        ymin = 0;
    }
    if ymax > cv.h as i64 {
        ymax = cv.h as i64;
    }
    let mut xx = vec![0f32; edge_count * 2 + 2];
    let mut y = ymin;
    while y <= ymax {
        let mut j: usize = 0;
        for i in 0..edge_count {
            let current = edges[table[i]];
            if y >= current.ymin && y <= current.ymax {
                let v = ((y - current.y0) as f32) * current.dx + (current.x0 as f32);
                xx[j] = v;
                j += 1;
                if y == current.ymax && y < ymax {
                    // can them mot diem cho on dinh
                    xx[j] = xx[j - 1];
                    j += 1;
                } else if current.dx != 0.0 && j % 2 == 1 && xx[j - 1].round() == xx[j - 1] {
                    // noi cac goc roi nhau
                    for k in 0..i {
                        let other = edges[table[k]];
                        if (current.dx > 0.0 && other.dx <= 0.0)
                            || (current.dx < 0.0 && other.dx >= 0.0)
                        {
                            continue;
                        }
                        let ox = ((y - other.y0) as f32) * other.dx + (other.x0 as f32);
                        if xx[j - 1] == ox {
                            let offset: i64 = if y == ymax { -1 } else { 1 };
                            let adjacent_line_x = ((y + offset - current.y0) as f32) * current.dx
                                + (current.x0 as f32);
                            let adjacent_other = ((y + offset - other.y0) as f32) * other.dx
                                + (other.x0 as f32);
                            if y == current.ymax {
                                if current.dx > 0.0 {
                                    xx[k] = ((adjacent_line_x as f64)
                                        .max(adjacent_other as f64)
                                        + 1.0) as f32;
                                } else {
                                    xx[k] = ((adjacent_line_x as f64)
                                        .min(adjacent_other as f64)
                                        - 1.0) as f32;
                                }
                            } else if current.dx > 0.0 {
                                xx[k] = (adjacent_line_x as f64)
                                    .min(adjacent_other as f64) as f32;
                            } else {
                                xx[k] = ((adjacent_line_x as f64)
                                    .max(adjacent_other as f64)
                                    + 1.0) as f32;
                            }
                            break;
                        }
                    }
                }
            }
        }
        // qsort xx[0..j] theo hieu f32
        let slice = &mut xx[..j];
        slice.sort_by(|a, b| {
            let diff = *a - *b;
            if diff < 0.0 {
                std::cmp::Ordering::Less
            } else if diff > 0.0 {
                std::cmp::Ordering::Greater
            } else {
                std::cmp::Ordering::Equal
            }
        });
        if has_alpha {
            let mut x_pos: i64 = if j == 0 { -1 } else { 0 };
            let mut i = 1;
            while i < j {
                let x_end = round_down(xx[i] as f64);
                if x_end < x_pos {
                    i += 2;
                    continue;
                }
                draw_horizontal_lines(cv, edges, ink, &mut x_pos, y);
                if x_end < x_pos {
                    i += 2;
                    continue;
                }
                let mut x_start = round_up(xx[i - 1] as f64);
                if x_pos > x_start {
                    x_start = x_pos;
                    if x_end < x_start {
                        i += 2;
                        continue;
                    }
                }
                cv.hline(ink, x_start, y, x_end);
                x_pos = x_end + 1;
                i += 2;
            }
            draw_horizontal_lines(cv, edges, ink, &mut x_pos, y);
        } else {
            let mut i = 1;
            while i < j {
                cv.hline(
                    ink,
                    round_up(xx[i - 1] as f64),
                    y,
                    round_down(xx[i] as f64),
                );
                i += 2;
            }
        }
        y += 1;
    }
}

fn wide_line(cv: &mut Canvas, ink: Ink32, x0: i64, y0: i64, x1: i64, y1: i64, width: i64) {
    let dx = x1 - x0;
    let dy = y1 - y0;
    if dx == 0 && dy == 0 {
        cv.put(ink, x0, y0);
        return;
    }
    let big = (dx as f64).hypot(dy as f64);
    let small = (width - 1) as f64 / 2.0;
    let ratio_max = if big == 0.0 { 0.0 } else { round_up(small) as f64 / big };
    let ratio_min = if big == 0.0 { 0.0 } else { round_down(small) as f64 / big };
    let dxmin = round_down(ratio_min * dy as f64);
    let dxmax = round_down(ratio_max * dy as f64);
    let dymin = round_down(ratio_min * dx as f64);
    let dymax = round_down(ratio_max * dx as f64);
    let verts = [
        (x0 - dxmin, y0 + dymax),
        (x1 - dxmin, y1 + dymax),
        (x1 + dxmax, y1 - dymin),
        (x0 + dxmax, y0 - dymin),
    ];
    let mut e = [Edge {
        x0: 0,
        y0: 0,
        xmin: 0,
        ymin: 0,
        xmax: 0,
        ymax: 0,
        dx: 0.0,
    }; 4];
    for i in 0..4 {
        let a = verts[i];
        let b = verts[(i + 1) % 4];
        add_edge(&mut e[i], a.0, a.1, b.0, b.1);
    }
    let has_alpha = cv.blend;
    polygon_generic(cv, &e, ink, has_alpha);
}

fn build_polygon_edges(pts: &[(i64, i64)]) -> Vec<Edge> {
    let count = pts.len();
    let mut edges: Vec<Edge> = Vec::with_capacity(count);
    let mut e = Edge {
        x0: 0,
        y0: 0,
        xmin: 0,
        ymin: 0,
        xmax: 0,
        ymax: 0,
        dx: 0.0,
    };
    let mut i = 0usize;
    while i + 1 < count {
        let (x0, y0) = pts[i];
        let (x1, y1) = pts[i + 1];
        if y0 == y1 && i != 0 && y0 == pts[i - 1].1 {
            // hai doan ngang lien tiep cung huong: gop lai
            if let Some(last) = edges.last_mut() {
                let prev_x = pts[i - 1].0;
                if x1 > x0 && x0 > prev_x {
                    last.xmax = x1;
                    i += 1;
                    continue;
                } else if x1 < x0 && x0 < prev_x {
                    last.xmin = x1;
                    i += 1;
                    continue;
                }
            }
        }
        add_edge(&mut e, x0, y0, x1, y1);
        edges.push(e);
        i += 1;
    }
    if count > 0 {
        let (lx, ly) = pts[count - 1];
        let (fx, fy) = pts[0];
        if lx != fx || ly != fy {
            add_edge(&mut e, lx, ly, fx, fy);
            edges.push(e);
        }
    }
    edges
}

// ---------------------------------------------------------------------------
// Ellipse / arc / pieslice: thuat toan quarter-ellipse + clip tree cua Pillow

#[derive(Clone, Copy, Default)]
struct Quarter {
    a: i64,
    b: i64,
    cx: i64,
    cy: i64,
    ex: i64,
    ey: i64,
    a2: i128,
    b2: i128,
    finished: bool,
}

impl Quarter {
    fn new(a: i64, b: i64) -> Quarter {
        let mut q = Quarter::default();
        if a < 0 || b < 0 {
            q.finished = true;
        } else {
            q.a = a;
            q.b = b;
            q.cx = a;
            q.cy = b % 2;
            q.ex = a % 2;
            q.ey = b;
            q.a2 = a as i128 * a as i128;
            q.b2 = b as i128 * b as i128;
            q.finished = false;
        }
        q
    }
    fn delta(&self, x: i64, y: i64) -> i128 {
        let x = x as i128;
        let y = y as i128;
        let v = self.a2 * y * y + self.b2 * x * x - self.a2 * self.b2;
        v.abs()
    }
    fn next(&mut self) -> Option<(i64, i64)> {
        if self.finished {
            return None;
        }
        let rx = self.cx;
        let ry = self.cy;
        if self.cx == self.ex && self.cy == self.ey {
            self.finished = true;
        } else {
            let mut nx = self.cx;
            let mut ny = self.cy + 2;
            let mut nd = self.delta(nx, ny);
            if nx > 1 {
                let mut newdelta = self.delta(self.cx - 2, self.cy + 2);
                if nd > newdelta {
                    nx = self.cx - 2;
                    ny = self.cy + 2;
                    nd = newdelta;
                }
                newdelta = self.delta(self.cx - 2, self.cy);
                if nd > newdelta {
                    nx = self.cx - 2;
                    ny = self.cy;
                }
            }
            self.cx = nx;
            self.cy = ny;
        }
        Some((rx, ry))
    }
}

struct EllipseState {
    st_o: Quarter,
    st_i: Quarter,
    py: i64,
    pl: i64,
    pr: i64,
    leftmost: i64,
    buf: Vec<(i64, i64, i64)>,
    finished: bool,
}

impl EllipseState {
    fn new(a: i64, b: i64, w: i64) -> EllipseState {
        let mut s = EllipseState {
            st_o: Quarter::default(),
            st_i: Quarter::default(),
            py: 0,
            pl: 0,
            pr: 0,
            leftmost: a % 2,
            buf: Vec::with_capacity(4),
            finished: false,
        };
        s.st_o = Quarter::new(a, b);
        if w < 1 {
            s.finished = true;
        } else if let Some((pr, py)) = s.st_o.next() {
            s.pr = pr;
            s.py = py;
            s.finished = false;
            s.st_i = Quarter::new(a - 2 * (w - 1), b - 2 * (w - 1));
            s.pl = s.leftmost;
        } else {
            s.finished = true;
        }
        s
    }

    fn next(&mut self) -> Option<(i64, i64, i64)> {
        if self.buf.is_empty() {
            if self.finished {
                return None;
            }
            let y = self.py;
            let mut l = self.pl;
            let r = self.pr;
            let mut next_ret = self.st_o.next();
            while let Some((cx, cy)) = next_ret {
                if cy <= y {
                    next_ret = self.st_o.next();
                } else {
                    self.pr = cx;
                    self.py = cy;
                    break;
                }
            }
            if next_ret.is_none() {
                self.finished = true;
            }
            let mut inner = self.st_i.next();
            while let Some((cx, cy)) = inner {
                if cy <= y {
                    l = cx;
                    inner = self.st_i.next();
                } else {
                    break;
                }
            }
            self.pl = match inner {
                None => self.leftmost,
                Some((cx, _)) => cx,
            };
            let cl = if l == 0 { 2 } else { l };
            if (l > 0 || l < r) && y > 0 {
                self.buf.push((cl, y, r));
            }
            if y > 0 {
                self.buf.push((-r, y, -l));
            }
            if l > 0 || l < r {
                self.buf.push((cl, -y, r));
            }
            self.buf.push((-r, -y, -l));
        }
        self.buf.pop()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ClipKind {
    And,
    Or,
    Clip,
}

#[derive(Clone, Copy)]
struct ClipNode {
    kind: ClipKind,
    a: f64,
    b: f64,
    c: f64,
    l: Option<usize>,
    r: Option<usize>,
}

#[derive(Clone, Copy)]
struct Event {
    x: i64,
    t: i8,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ClipInit {
    Arc,
    Pie,
}

struct ClipEllipse {
    st: EllipseState,
    nodes: Vec<ClipNode>,
    root: Option<usize>,
    head: Vec<Event>,
    y: i64,
}

fn normalize_angles(al: &mut f32, ar: &mut f32) {
    let d = *ar - *al;
    if d >= 360.0 {
        *al = 0.0;
        *ar = 360.0;
        return;
    }
    let a = *al;
    // C: fmod(a < 0 ? 360 - fmod(-a, 360) : a, 360)
    let v = if a < 0.0 {
        360.0 - ((-(a as f64)) % 360.0)
    } else {
        a as f64
    };
    let al_f = (v % 360.0) as f32;
    *al = al_f;
    let b = *ar;
    // C: fmod(b < al ? 360 - fmod(al - b, 360) : b - al, 360)
    let diff = if b < al_f {
        let sub = al_f - b; // tru float truoc khi vao fmod
        360.0 - ((sub as f64) % 360.0)
    } else {
        let sub = b - al_f;
        (sub as f64) % 360.0
    };
    *ar = (al_f as f64 + diff % 360.0) as f32;
}

impl ClipEllipse {
    fn new(a: i64, b: i64, w: i64, al: f32, ar: f32, kind: ClipInit) -> ClipEllipse {
        let mut s = ClipEllipse {
            st: EllipseState::new(a, b, w),
            nodes: Vec::with_capacity(8),
            root: None,
            head: Vec::new(),
            y: 0,
        };
        match kind {
            ClipInit::Arc => s.arc_init(a, b, w, al, ar),
            ClipInit::Pie => s.pie_init(a, b, w, al, ar),
        }
        s
    }

    fn add_node(&mut self, kind: ClipKind, a: f64, b: f64, c: f64, l: Option<usize>, r: Option<usize>) -> usize {
        self.nodes.push(ClipNode { kind, a, b, c, l, r });
        self.nodes.len() - 1
    }

    fn clip_node(&mut self, a: f64, b: f64, c: f64) -> usize {
        self.add_node(ClipKind::Clip, a, b, c, None, None)
    }

    fn transpose_node(&mut self, root: Option<usize>) {
        if let Some(i) = root {
            let kind = self.nodes[i].kind;
            let l = self.nodes[i].l;
            let r = self.nodes[i].r;
            if kind == ClipKind::Clip {
                let a = self.nodes[i].a;
                self.nodes[i].a = self.nodes[i].b;
                self.nodes[i].b = a;
            }
            self.transpose_node(l);
            self.transpose_node(r);
        }
    }

    fn arc_init(&mut self, a: i64, b: i64, w: i64, mut al: f32, mut ar: f32) {
        if a < b {
            // doi he truc
            let al2 = 90.0 - ar;
            let ar2 = 90.0 - al;
            self.arc_init(b, a, w, al2, ar2);
            self.st = EllipseState::new(a, b, w);
            let root = self.root;
            self.transpose_node(root);
        } else {
            self.st = EllipseState::new(a, b, w);
            self.head.clear();
            self.nodes.clear();
            self.root = None;
            normalize_angles(&mut al, &mut ar);
            let al = al;
            let ar = ar;
            if ar == al + 360.0 {
                self.root = None;
            } else {
                let af = a as f64;
                let bf = b as f64;
                let pi = std::f64::consts::PI;
                let a_rad = al as f64 * pi / 180.0;
                let ar_rad = ar as f64 * pi / 180.0;
                let lc = self.clip_node(
                    -af * a_rad.sin(),
                    bf * a_rad.cos(),
                    (af * af - bf * bf) * (al as f64 * pi / 90.0).sin() / 2.0,
                );
                let rc = self.clip_node(
                    af * ar_rad.sin(),
                    -bf * ar_rad.cos(),
                    (bf * bf - af * af) * (ar as f64 * pi / 90.0).sin() / 2.0,
                );
                let al180 = (al as f64 % 180.0) == 0.0;
                let ar180 = (ar as f64 % 180.0) == 0.0;
                if al180 || ar180 {
                    let root = self.add_node(
                        if ar - al < 180.0 { ClipKind::And } else { ClipKind::Or },
                        0.0,
                        0.0,
                        0.0,
                        Some(lc),
                        Some(rc),
                    );
                    self.root = Some(root);
                } else if (((al as i64 / 180) + (ar as i64 / 180)) % 2) == 1 {
                    let b_l = if (al as i64 / 180) % 2 == 0 { 1.0 } else { -1.0 };
                    let b_r = if (ar as i64 / 180) % 2 == 0 { 1.0 } else { -1.0 };
                    let left_clip = self.clip_node(0.0, b_l, 0.0);
                    let left = self.add_node(ClipKind::And, 0.0, 0.0, 0.0, Some(left_clip), Some(lc));
                    let right_clip = self.clip_node(0.0, b_r, 0.0);
                    let right = self.add_node(ClipKind::And, 0.0, 0.0, 0.0, Some(right_clip), Some(rc));
                    let root = self.add_node(ClipKind::Or, 0.0, 0.0, 0.0, Some(left), Some(right));
                    self.root = Some(root);
                } else {
                    let child_kind = if ar - al < 180.0 { ClipKind::And } else { ClipKind::Or };
                    let mid = self.add_node(child_kind, 0.0, 0.0, 0.0, Some(lc), Some(rc));
                    let b_r = if ar < 180.0 || ar > 540.0 { 1.0 } else { -1.0 };
                    let rc2 = self.clip_node(0.0, b_r, 0.0);
                    let root = self.add_node(child_kind, 0.0, 0.0, 0.0, Some(mid), Some(rc2));
                    self.root = Some(root);
                }
            }
        }
    }

    fn pie_init(&mut self, a: i64, b: i64, w: i64, al: f32, ar: f32) {
        self.st = EllipseState::new(a, b, w);
        self.head.clear();
        self.nodes.clear();
        let pi = std::f64::consts::PI;
        let af = a as f64;
        let bf = b as f64;
        let xl = af * (al as f64 * pi / 180.0).cos();
        let xr = af * (ar as f64 * pi / 180.0).cos();
        let yl = bf * (al as f64 * pi / 180.0).sin();
        let yr = bf * (ar as f64 * pi / 180.0).sin();
        let lc = self.clip_node(-yl, xl, 0.0);
        let rc = self.clip_node(yr, -xr, 0.0);
        let root = self.add_node(
            if ar - al < 180.0 { ClipKind::And } else { ClipKind::Or },
            0.0,
            0.0,
            0.0,
            Some(lc),
            Some(rc),
        );
        self.root = Some(root);
        if ar - al < 90.0 {
            let old_root = self.root;
            let spike = self.clip_node((xl + xr) / 2.0, (yl + yr) / 2.0, 0.0);
            let new_root = self.add_node(ClipKind::And, 0.0, 0.0, 0.0, old_root, Some(spike));
            self.root = Some(new_root);
        }
    }

    fn clip_do(&self, node: Option<usize>, mut x0: i64, y: i64, mut x1: i64) -> Vec<Event> {
        let idx = match node {
            None => {
                return vec![
                    Event { x: x0, t: 1 },
                    Event { x: x1, t: -1 },
                ]
            }
            Some(i) => i,
        };
        let n = self.nodes[idx];
        match n.kind {
            ClipKind::Clip => {
                let eps = 1e-9;
                let (a, b, c) = (n.a, n.b, n.c);
                if a.abs() < eps {
                    if b * y as f64 + c < -eps {
                        x0 = 1;
                        x1 = 0;
                    }
                } else {
                    let ix = -(b * y as f64 + c) / a;
                    if a * x0 as f64 + b * y as f64 + c < eps {
                        x0 = (x0 as f64).max(ix).round() as i64;
                    }
                    if a * x1 as f64 + b * y as f64 + c < eps {
                        x1 = (x1 as f64).min(ix).round() as i64;
                    }
                }
                if x0 <= x1 {
                    vec![
                        Event { x: x0, t: 1 },
                        Event { x: x1, t: -1 },
                    ]
                } else {
                    Vec::new()
                }
            }
            ClipKind::And | ClipKind::Or => {
                let l1 = self.clip_do(n.l, x0, y, x1);
                let l2 = self.clip_do(n.r, x0, y, x1);
                let mut out: Vec<Event> = Vec::with_capacity(l1.len() + l2.len());
                let mut i = 0usize;
                let mut j = 0usize;
                let mut k1: i32 = 0;
                let mut k2: i32 = 0;
                let mut tail: i8 = 0; // 0 = chua co
                while i < l1.len() || j < l2.len() {
                    let pick1 = j >= l2.len()
                        || (i < l1.len()
                            && (l1[i].x < l2[j].x || (l1[i].x == l2[j].x && l1[i].t > l2[j].t)));
                    let t;
                    if pick1 {
                        t = l1[i];
                        k1 += t.t as i32;
                        i += 1;
                    } else {
                        t = l2[j];
                        k2 += t.t as i32;
                        j += 1;
                    }
                    let keep = match n.kind {
                        ClipKind::Or => {
                            (t.t == 1 && (tail == 0 || tail == -1))
                                || (t.t == -1 && k1 == 0 && k2 == 0)
                        }
                        _ => {
                            (t.t == 1
                                && (tail == 0 || tail == -1)
                                && k1 > 0
                                && k2 > 0)
                                || (t.t == -1 && tail == 1 && (k1 == 0 || k2 == 0))
                        }
                    };
                    if keep {
                        out.push(t);
                        tail = t.t;
                    }
                }
                out
            }
        }
    }

    fn next(&mut self) -> Option<(i64, i64, i64)> {
        while self.head.is_empty() {
            match self.st.next() {
                None => return None,
                Some((x0, y, x1)) => {
                    self.head = self.clip_do(self.root, x0, y, x1);
                    self.y = y;
                }
            }
        }
        if self.head.len() < 2 {
            self.head.clear();
            return None;
        }
        let e0 = self.head.remove(0);
        let e1 = self.head.remove(0);
        Some((e0.x, self.y, e1.x))
    }
}

impl<'a> Draw<'a> {
    fn check_ink(&self) -> Result<()> {
        if self.ink == Ink::Rgba && self.image.mode() == Mode::L {
            return Err(Error::Invalid("mode mismatch"));
        }
        Ok(())
    }

    fn enc(&self, c: Color) -> Ink32 {
        match self.image.mode() {
            Mode::L => Ink32 {
                r: c.r,
                g: 0,
                b: 0,
                a: 0,
            },
            _ => Ink32 {
                r: c.r,
                g: c.g,
                b: c.b,
                a: c.a,
            },
        }
    }

    fn canvas(&mut self) -> Canvas<'_> {
        let mode = self.image.mode();
        let blend = self.ink == Ink::Rgba && mode == Mode::Rgb;
        let w = self.image.width;
        let h = self.image.height;
        Canvas {
            data: &mut self.image.data,
            w,
            h,
            mode,
            blend,
        }
    }

    /// `ellipseNew`
    fn draw_ellipse_c(&mut self, x0: i64, y0: i64, x1: i64, y1: i64, ink: Ink32, fill: bool, width: i64) -> Result<()> {
        let a = x1 - x0;
        let b = y1 - y0;
        if a < 0 || b < 0 {
            return Ok(());
        }
        if a > MAX_ELLIPSE_SPAN || b > MAX_ELLIPSE_SPAN {
            return Err(Error::Invalid("ellipse too large"));
        }
        let width = if fill { a + b } else { width };
        let mut st = EllipseState::new(a, b, width);
        let mut cv = self.canvas();
        while let Some((xx0, yy, xx1)) = st.next() {
            cv.hline(
                ink,
                x0 + (xx0 + a) / 2,
                y0 + (yy + b) / 2,
                x0 + (xx1 + a) / 2,
            );
        }
        Ok(())
    }

    /// `clipEllipseNew`
    fn draw_clip_ellipse(
        &mut self,
        x0: i64,
        y0: i64,
        x1: i64,
        y1: i64,
        al: f32,
        ar: f32,
        ink: Ink32,
        width: i64,
        kind: ClipInit,
    ) -> Result<()> {
        let a = x1 - x0;
        let b = y1 - y0;
        if a < 0 || b < 0 {
            return Ok(());
        }
        if a > MAX_ELLIPSE_SPAN || b > MAX_ELLIPSE_SPAN {
            return Err(Error::Invalid("ellipse too large"));
        }
        let mut st = ClipEllipse::new(a, b, width, al, ar, kind);
        let mut cv = self.canvas();
        while let Some((xx0, yy, xx1)) = st.next() {
            cv.hline(
                ink,
                x0 + (xx0 + a) / 2,
                y0 + (yy + b) / 2,
                x0 + (xx1 + a) / 2,
            );
        }
        Ok(())
    }

    /// `ImagingDrawArc` (bbox da doi thanh int, da kiem tra thu tu)
    fn draw_arc_c(&mut self, x0: i64, y0: i64, x1: i64, y1: i64, start: f32, end: f32, ink: Ink32, width: i64) -> Result<()> {
        let mut al = start;
        let mut ar = end;
        normalize_angles(&mut al, &mut ar);
        if al + 360.0 == ar {
            return self.draw_ellipse_c(x0, y0, x1, y1, ink, false, width);
        }
        if al == ar {
            return Ok(());
        }
        self.draw_clip_ellipse(x0, y0, x1, y1, al, ar, ink, width, ClipInit::Arc)
    }

    /// `ImagingDrawPieslice` chi nhanh fill=1
    fn draw_pieslice_fill_c(&mut self, x0: i64, y0: i64, x1: i64, y1: i64, start: f32, end: f32, ink: Ink32) -> Result<()> {
        let mut al = start;
        let mut ar = end;
        normalize_angles(&mut al, &mut ar);
        if al + 360.0 == ar {
            return self.draw_ellipse_c(x0, y0, x1, y1, ink, true, 0);
        }
        if al == ar {
            return Ok(());
        }
        let w = (x1 - x0) + (y1 - y0);
        self.draw_clip_ellipse(x0, y0, x1, y1, al, ar, ink, w, ClipInit::Pie)
    }

    fn c_rectangle(&mut self, x0: f64, y0: f64, x1: f64, y1: f64, ink: Ink32, fill: bool, width: i64) -> Result<()> {
        if x1 < x0 || y1 < y0 {
            return Err(Error::Invalid("incorrectly ordered coordinate"));
        }
        let x0 = to_i64(x0)?;
        let mut y0 = to_i64(y0)?;
        let x1 = to_i64(x1)?;
        let mut y1 = to_i64(y1)?;
        let mut cv = self.canvas();
        if fill {
            if y0 > y1 {
                std::mem::swap(&mut y0, &mut y1);
            }
            if y0 < 0 {
                y0 = 0;
            } else if y0 >= cv.h as i64 {
                return Ok(());
            }
            if y1 < 0 {
                return Ok(());
            } else if y1 > cv.h as i64 {
                y1 = cv.h as i64;
            }
            let mut y = y0;
            while y <= y1 {
                cv.hline(ink, x0, y, x1);
                y += 1;
            }
        } else {
            let width = if width == 0 { 1 } else { width };
            if width < 0 {
                return Ok(());
            }
            let w = cv.w as i64;
            let h = cv.h as i64;
            if w == 0 || h == 0 {
                return Ok(());
            }
            // C ve tung i trong [0,width): 2 hline + 2 line doc.
            // Chi giu cac khoang i co the cham vao anh de tranh vong lap lon
            // (width co the rat lon); thu tu ve theo i tang dan giong C.
            let ya = y0 + width;
            let yb = y1 - width + 1;
            let vert_hits = |a: i64, b: i64| -> bool {
                if a == b {
                    return false;
                }
                if a < b {
                    a <= h - 1 && b - 1 >= 0
                } else {
                    b + 1 <= h - 1 && a >= 0
                }
            };
            let mut ranges: Vec<(i64, i64)> = Vec::new();
            let mut add = |lo: i64, hi: i64| {
                let lo = lo.max(0);
                let hi = hi.min(width - 1);
                if lo <= hi {
                    ranges.push((lo, hi));
                }
            };
            add(-y0, h - 1 - y0);
            add(y1 - (h - 1), y1);
            if vert_hits(ya, yb) {
                add(-x0, w - 1 - x0);
                add(x1 - (w - 1), x1);
            }
            ranges.sort_unstable();
            let mut merged: Vec<(i64, i64)> = Vec::new();
            for (lo, hi) in ranges {
                if let Some(last) = merged.last_mut() {
                    if lo <= last.1 + 1 {
                        if hi > last.1 {
                            last.1 = hi;
                        }
                        continue;
                    }
                }
                merged.push((lo, hi));
            }
            for (lo, hi) in merged {
                for i in lo..=hi {
                    cv.hline(ink, x0, y0 + i, x1);
                    cv.hline(ink, x0, y1 - i, x1);
                    cv.line1(ink, x1 - i, ya, x1 - i, yb);
                    cv.line1(ink, x0 + i, ya, x0 + i, yb);
                }
            }
        }
        Ok(())
    }

    pub fn line(
        &mut self,
        points: &[(f64, f64)],
        fill: Color,
        width: u32,
        joint: Option<Joint>,
    ) -> Result<()> {
        self.check_ink()?;
        let ink = self.enc(fill);
        let mut pts: Vec<(i64, i64)> = Vec::with_capacity(points.len());
        for &(x, y) in points {
            pts.push((to_i64(x)?, to_i64(y)?));
        }
        let w = width as i64;
        // kiem tra span de khong lap vo han truoc khi ve
        for i in 0..pts.len().saturating_sub(1) {
            let dx = (pts[i + 1].0 - pts[i].0).abs();
            let dy = (pts[i + 1].1 - pts[i].1).abs();
            if dx.max(dy) > MAX_LINE_SPAN {
                return Err(Error::Invalid("line too large"));
            }
        }
        {
            let mut cv = self.canvas();
            if w <= 1 {
                for i in 0..pts.len().saturating_sub(1) {
                    cv.line1(ink, pts[i].0, pts[i].1, pts[i + 1].0, pts[i + 1].1);
                }
                if pts.len() >= 2 {
                    let p = pts[pts.len() - 1];
                    cv.put(ink, p.0, p.1);
                }
            } else {
                for i in 0..pts.len().saturating_sub(1) {
                    wide_line(&mut cv, ink, pts[i].0, pts[i].1, pts[i + 1].0, pts[i + 1].1, w);
                }
            }
        }
        if joint == Some(Joint::Curve) && width > 4 {
            // Giong ImageDraw.line: ve pieslice tai moi dinh trung gian
            let wf = width as f64;
            let distance = wf / 2.0 - 1.0;
            for i in 1..points.len().saturating_sub(1) {
                let prev = points[i - 1];
                let point = points[i];
                let next = points[i + 1];
                let a0 = (point.0 - prev.0).atan2(prev.1 - point.1) * 180.0 / std::f64::consts::PI;
                let a1 = (next.0 - point.0).atan2(point.1 - next.1) * 180.0 / std::f64::consts::PI;
                let a0 = a0.rem_euclid(360.0);
                let a1 = a1.rem_euclid(360.0);
                if a0 == a1 {
                    continue;
                }
                let flipped = (a1 > a0 && a1 - 180.0 > a0) || (a1 < a0 && a1 + 180.0 > a0);
                let coords = (
                    point.0 - wf / 2.0 + 1.0,
                    point.1 - wf / 2.0 + 1.0,
                    point.0 + wf / 2.0 - 1.0,
                    point.1 + wf / 2.0 - 1.0,
                );
                let (start, end) = if flipped {
                    (a1 + 90.0, a0 + 90.0)
                } else {
                    (a0 - 90.0, a1 - 90.0)
                };
                self.pieslice_fill_xy(coords, (start - 90.0) as f32, (end - 90.0) as f32, ink)?;
                if width > 8 {
                    let coord_at = |coord: (f64, f64), angle: f64| -> (f64, f64) {
                        let ang = (angle - 90.0).to_radians();
                        let dx = distance * ang.cos();
                        let dy = distance * ang.sin();
                        // Python: p + (floor(p_d) if p_d > 0 else ceil(p_d))
                        let pxd = if dx > 0.0 { dx.floor() } else { dx.ceil() };
                        let pyd = if dy > 0.0 { dy.floor() } else { dy.ceil() };
                        (coord.0 + pxd, coord.1 + pyd)
                    };
                    let gap = if flipped {
                        vec![coord_at(point, a0 + 90.0), point, coord_at(point, a1 + 90.0)]
                    } else {
                        vec![coord_at(point, a0 - 90.0), point, coord_at(point, a1 - 90.0)]
                    };
                    self.line(&gap, fill, 3, None)?;
                }
            }
        }
        Ok(())
    }

    fn pieslice_fill_xy(&mut self, bbox: (f64, f64, f64, f64), start: f32, end: f32, ink: Ink32) -> Result<()> {
        let (x0, y0, x1, y1) = bbox;
        if x1 < x0 || y1 < y0 {
            return Err(Error::Invalid("incorrectly ordered coordinate"));
        }
        let ix0 = to_i64(x0)?;
        let iy0 = to_i64(y0)?;
        let ix1 = to_i64(x1)?;
        let iy1 = to_i64(y1)?;
        self.draw_pieslice_fill_c(ix0, iy0, ix1, iy1, start, end, ink)
    }

    pub fn point(&mut self, points: &[(f64, f64)], fill: Color) -> Result<()> {
        self.check_ink()?;
        let ink = self.enc(fill);
        let mut pts: Vec<(i64, i64)> = Vec::with_capacity(points.len());
        for &(x, y) in points {
            pts.push((to_i64(x)?, to_i64(y)?));
        }
        let mut cv = self.canvas();
        for (x, y) in pts {
            cv.put(ink, x, y);
        }
        Ok(())
    }

    pub fn rectangle(
        &mut self,
        bbox: (f64, f64, f64, f64),
        fill: Option<Color>,
        mut outline: Option<Color>,
        width: u32,
    ) -> Result<()> {
        self.check_ink()?;
        // Pillow: _getink(None, None) tra ve ink mac dinh (L: den, RGB/RGBA: trang).
        if fill.is_none() && outline.is_none() {
            outline = Some(default_ink_color(self.image.mode()));
        }
        let (x0, y0, x1, y1) = bbox;
        check_finite_bbox(bbox)?;
        if x1 < x0 || y1 < y0 {
            return Err(Error::Invalid("incorrectly ordered coordinate"));
        }
        let fill_ink = fill.map(|c| self.enc(c));
        let outline_ink = outline.map(|c| self.enc(c));
        if let Some(fi) = fill_ink {
            self.c_rectangle(x0, y0, x1, y1, fi, true, 0)?;
        }
        if let Some(oi) = outline_ink {
            if Some(oi) != fill_ink && width != 0 {
                self.c_rectangle(x0, y0, x1, y1, oi, false, width as i64)?;
            }
        }
        Ok(())
    }

    pub fn rounded_rectangle(
        &mut self,
        bbox: (f64, f64, f64, f64),
        radius: f64,
        fill: Option<Color>,
        mut outline: Option<Color>,
        width: u32,
        corners: Option<(bool, bool, bool, bool)>,
    ) -> Result<()> {
        self.check_ink()?;
        if fill.is_none() && outline.is_none() {
            outline = Some(default_ink_color(self.image.mode()));
        }
        let (fx0, fy0, fx1, fy1) = bbox;
        check_finite_bbox(bbox)?;
        if !radius.is_finite() {
            return Err(Error::Invalid("radius"));
        }
        if fx1 < fx0 {
            return Err(Error::Invalid("x1 must be greater than or equal to x0"));
        }
        if fy1 < fy0 {
            return Err(Error::Invalid("y1 must be greater than or equal to y0"));
        }
        let corners = corners.unwrap_or((true, true, true, true));
        let mut d = radius * 2.0;
        let x0 = py_round(fx0)?;
        let y0 = py_round(fy0)?;
        let x1 = py_round(fx1)?;
        let y1 = py_round(fy1)?;
        let mut full_x = false;
        let mut full_y = false;
        if corners.0 && corners.1 && corners.2 && corners.3 {
            full_x = d >= (x1 - x0 - 1) as f64;
            if full_x {
                d = (x1 - x0) as f64;
            }
            full_y = d >= (y1 - y0 - 1) as f64;
            if full_y {
                d = (y1 - y0) as f64;
            }
            if full_x && full_y {
                return self.ellipse(bbox, fill, outline, width);
            }
        }
        if d == 0.0 || !(corners.0 || corners.1 || corners.2 || corners.3) {
            return self.rectangle(bbox, fill, outline, width);
        }
        let r = (d / 2.0).floor() as i64;
        let fill_ink = fill.map(|c| self.enc(c));
        let outline_ink = outline.map(|c| self.enc(c));
        let x0f = x0 as f64;
        let y0f = y0 as f64;
        let x1f = x1 as f64;
        let y1f = y1 as f64;
        let parts: Vec<((f64, f64, f64, f64), f32, f32)>;
        if full_x {
            parts = vec![
                ((x0f, y0f, x0f + d, y0f + d), 180.0, 360.0),
                ((x0f, y1f - d, x0f + d, y1f), 0.0, 180.0),
            ];
        } else if full_y {
            parts = vec![
                ((x0f, y0f, x0f + d, y0f + d), 90.0, 270.0),
                ((x1f - d, y0f, x1f, y0f + d), 270.0, 90.0),
            ];
        } else {
            let carr = [corners.0, corners.1, corners.2, corners.3];
            let all = [
                ((x0f, y0f, x0f + d, y0f + d), 180.0, 270.0),
                ((x1f - d, y0f, x1f, y0f + d), 270.0, 360.0),
                ((x1f - d, y1f - d, x1f, y1f), 0.0, 90.0),
                ((x0f, y1f - d, x0f + d, y1f), 90.0, 180.0),
            ];
            parts = all
                .iter()
                .enumerate()
                .filter(|(i, _)| carr[*i])
                .map(|(_, p)| *p)
                .collect();
        }
        let width_i = width as i64;
        let draw_corners = |this: &mut Self, pieslice: bool| -> Result<()> {
            for (bb, s, e) in &parts {
                if pieslice {
                    let fi = match fill_ink {
                        Some(v) => v,
                        None => continue,
                    };
                    if bb.2 < bb.0 || bb.3 < bb.1 {
                        return Err(Error::Invalid("incorrectly ordered coordinate"));
                    }
                    let a0 = to_i64(bb.0)?;
                    let b0 = to_i64(bb.1)?;
                    let a1 = to_i64(bb.2)?;
                    let b1 = to_i64(bb.3)?;
                    this.draw_pieslice_fill_c(a0, b0, a1, b1, *s, *e, fi)?;
                } else {
                    let oi = match outline_ink {
                        Some(v) => v,
                        None => continue,
                    };
                    if bb.2 < bb.0 || bb.3 < bb.1 {
                        return Err(Error::Invalid("incorrectly ordered coordinate"));
                    }
                    let a0 = to_i64(bb.0)?;
                    let b0 = to_i64(bb.1)?;
                    let a1 = to_i64(bb.2)?;
                    let b1 = to_i64(bb.3)?;
                    this.draw_arc_c(a0, b0, a1, b1, *s, *e, oi, width_i)?;
                }
            }
            Ok(())
        };
        if let Some(fi) = fill_ink {
            draw_corners(self, true)?;
            if full_x {
                self.c_rectangle(x0f, y0f + r as f64 + 1.0, x1f, y1f - r as f64 - 1.0, fi, true, 0)?;
            } else if x1 - r - 1 > x0 + r + 1 {
                self.c_rectangle(x0f + r as f64 + 1.0, y0f, x1f - r as f64 - 1.0, y1f, fi, true, 0)?;
            }
            if !full_x && !full_y {
                let mut left = [x0f, y0f, x0f + r as f64, y1f];
                if corners.0 {
                    left[1] += r as f64 + 1.0;
                }
                if corners.3 {
                    left[3] -= r as f64 + 1.0;
                }
                self.c_rectangle(left[0], left[1], left[2], left[3], fi, true, 0)?;
                let mut right = [x1f - r as f64, y0f, x1f, y1f];
                if corners.1 {
                    right[1] += r as f64 + 1.0;
                }
                if corners.2 {
                    right[3] -= r as f64 + 1.0;
                }
                self.c_rectangle(right[0], right[1], right[2], right[3], fi, true, 0)?;
            }
        }
        if let Some(oi) = outline_ink {
            if Some(oi) != fill_ink && width != 0 {
                draw_corners(self, false)?;
                let wf = width as f64;
                if !full_x {
                    let mut top = [x0f, y0f, x1f, y0f + wf - 1.0];
                    if corners.0 {
                        top[0] += r as f64 + 1.0;
                    }
                    if corners.1 {
                        top[2] -= r as f64 + 1.0;
                    }
                    self.c_rectangle(top[0], top[1], top[2], top[3], oi, true, 0)?;
                    let mut bottom = [x0f, y1f - wf + 1.0, x1f, y1f];
                    if corners.3 {
                        bottom[0] += r as f64 + 1.0;
                    }
                    if corners.2 {
                        bottom[2] -= r as f64 + 1.0;
                    }
                    self.c_rectangle(bottom[0], bottom[1], bottom[2], bottom[3], oi, true, 0)?;
                }
                if !full_y {
                    let mut left = [x0f, y0f, x0f + wf - 1.0, y1f];
                    if corners.0 {
                        left[1] += r as f64 + 1.0;
                    }
                    if corners.3 {
                        left[3] -= r as f64 + 1.0;
                    }
                    self.c_rectangle(left[0], left[1], left[2], left[3], oi, true, 0)?;
                    let mut right = [x1f - wf + 1.0, y0f, x1f, y1f];
                    if corners.1 {
                        right[1] += r as f64 + 1.0;
                    }
                    if corners.2 {
                        right[3] -= r as f64 + 1.0;
                    }
                    self.c_rectangle(right[0], right[1], right[2], right[3], oi, true, 0)?;
                }
            }
        }
        Ok(())
    }

    pub fn ellipse(
        &mut self,
        bbox: (f64, f64, f64, f64),
        fill: Option<Color>,
        mut outline: Option<Color>,
        width: u32,
    ) -> Result<()> {
        self.check_ink()?;
        if fill.is_none() && outline.is_none() {
            outline = Some(default_ink_color(self.image.mode()));
        }
        let (x0, y0, x1, y1) = bbox;
        check_finite_bbox(bbox)?;
        if x1 < x0 || y1 < y0 {
            return Err(Error::Invalid("incorrectly ordered coordinate"));
        }
        let ix0 = to_i64(x0)?;
        let iy0 = to_i64(y0)?;
        let ix1 = to_i64(x1)?;
        let iy1 = to_i64(y1)?;
        let fill_ink = fill.map(|c| self.enc(c));
        let outline_ink = outline.map(|c| self.enc(c));
        if let Some(fi) = fill_ink {
            self.draw_ellipse_c(ix0, iy0, ix1, iy1, fi, true, 0)?;
        }
        if let Some(oi) = outline_ink {
            if Some(oi) != fill_ink && width != 0 {
                self.draw_ellipse_c(ix0, iy0, ix1, iy1, oi, false, width as i64)?;
            }
        }
        Ok(())
    }

    pub fn arc(
        &mut self,
        bbox: (f64, f64, f64, f64),
        start: f64,
        end: f64,
        fill: Color,
        width: u32,
    ) -> Result<()> {
        self.check_ink()?;
        let (x0, y0, x1, y1) = bbox;
        check_finite_bbox(bbox)?;
        if x1 < x0 || y1 < y0 {
            return Err(Error::Invalid("incorrectly ordered coordinate"));
        }
        if !start.is_finite() || !end.is_finite() {
            return Err(Error::Invalid("angle"));
        }
        let s = start as f32;
        let e = end as f32;
        if !s.is_finite() || !e.is_finite() {
            return Err(Error::Invalid("angle"));
        }
        let ix0 = to_i64(x0)?;
        let iy0 = to_i64(y0)?;
        let ix1 = to_i64(x1)?;
        let iy1 = to_i64(y1)?;
        let ink = self.enc(fill);
        self.draw_arc_c(ix0, iy0, ix1, iy1, s, e, ink, width as i64)
    }

    pub fn polygon(
        &mut self,
        points: &[(f64, f64)],
        fill: Option<Color>,
        mut outline: Option<Color>,
        width: u32,
    ) -> Result<()> {
        self.check_ink()?;
        if fill.is_none() && outline.is_none() {
            outline = Some(default_ink_color(self.image.mode()));
        }
        if points.len() < 2 {
            return Err(Error::Invalid("coordinate list must contain at least 2 coordinates"));
        }
        let mut pts: Vec<(i64, i64)> = Vec::with_capacity(points.len());
        for &(x, y) in points {
            pts.push((to_i64(x)?, to_i64(y)?));
        }
        let fill_ink = fill.map(|c| self.enc(c));
        let outline_ink = outline.map(|c| self.enc(c));
        if let Some(fi) = fill_ink {
            let edges = build_polygon_edges(&pts);
            let mut cv = self.canvas();
            let has_alpha = cv.blend;
            polygon_generic(&mut cv, &edges, fi, has_alpha);
        }
        if let Some(oi) = outline_ink {
            if Some(oi) != fill_ink && width != 0 {
                let count = pts.len();
                if width == 1 {
                    // kiem tra span truoc de tranh vong lap vo han
                    for i in 0..count - 1 {
                        let dx = (pts[i + 1].0 - pts[i].0).abs();
                        let dy = (pts[i + 1].1 - pts[i].1).abs();
                        if dx.max(dy) > MAX_LINE_SPAN {
                            return Err(Error::Invalid("line too large"));
                        }
                    }
                    let dx = (pts[0].0 - pts[count - 1].0).abs();
                    let dy = (pts[0].1 - pts[count - 1].1).abs();
                    if dx.max(dy) > MAX_LINE_SPAN {
                        return Err(Error::Invalid("line too large"));
                    }
                    let mut cv = self.canvas();
                    for i in 0..count - 1 {
                        cv.line1(oi, pts[i].0, pts[i].1, pts[i + 1].0, pts[i + 1].1);
                    }
                    cv.line1(oi, pts[count - 1].0, pts[count - 1].1, pts[0].0, pts[0].1);
                } else {
                    // Giong ImageDraw.polygon: mask = fill_polygon & outline(2w-1),
                    // roi paste mau tho (khong tron) vao vung mask.
                    let w = self.image.width;
                    let h = self.image.height;
                    let mask_ink = Ink32::gray(1);
                    let edges = build_polygon_edges(&pts);
                    let mut fill_mask = vec![0u8; (w as usize) * (h as usize)];
                    {
                        let mut mcv = Canvas {
                            data: &mut fill_mask,
                            w,
                            h,
                            mode: Mode::L,
                            blend: false,
                        };
                        polygon_generic(&mut mcv, &edges, mask_ink, false);
                    }
                    let mut outline_mask = vec![0u8; (w as usize) * (h as usize)];
                    {
                        let mut mcv = Canvas {
                            data: &mut outline_mask,
                            w,
                            h,
                            mode: Mode::L,
                            blend: false,
                        };
                        let w2 = (width as i64) * 2 - 1;
                        for i in 0..count - 1 {
                            wide_line(&mut mcv, mask_ink, pts[i].0, pts[i].1, pts[i + 1].0, pts[i + 1].1, w2);
                        }
                        wide_line(&mut mcv, mask_ink, pts[count - 1].0, pts[count - 1].1, pts[0].0, pts[0].1, w2);
                    }
                    let mode = self.image.mode();
                    let ch = mode.channels();
                    for i in 0..(w as usize * h as usize) {
                        if fill_mask[i] != 0 && outline_mask[i] != 0 {
                            let off = i * ch;
                            match mode {
                                Mode::L => self.image.data[off] = oi.r,
                                Mode::Rgb => {
                                    self.image.data[off] = oi.r;
                                    self.image.data[off + 1] = oi.g;
                                    self.image.data[off + 2] = oi.b;
                                }
                                Mode::Rgba => {
                                    self.image.data[off] = oi.r;
                                    self.image.data[off + 1] = oi.g;
                                    self.image.data[off + 2] = oi.b;
                                    self.image.data[off + 3] = oi.a;
                                }
                            }
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

fn to_i64(v: f64) -> Result<i64> {
    if !v.is_finite() {
        return Err(Error::Invalid("coord"));
    }
    let c = v.clamp(-MAX_ABS_COORD, MAX_ABS_COORD);
    Ok(c as i64)
}

fn check_finite_bbox(bbox: (f64, f64, f64, f64)) -> Result<()> {
    if !bbox.0.is_finite() || !bbox.1.is_finite() || !bbox.2.is_finite() || !bbox.3.is_finite() {
        return Err(Error::Invalid("coord"));
    }
    Ok(())
}

/// `_getink(None, None)` cua Pillow: draw_ink(-1). Anh L: CLIP8(-1)=0 (den);
/// anh RGB/RGBA: 4 byte 0xFF (trang, alpha 255).
fn default_ink_color(mode: Mode) -> Color {
    match mode {
        Mode::L => Color::gray(0),
        _ => Color::rgba(255, 255, 255, 255),
    }
}

/// `round()` cua Python (lam tron chan, .5 ve so chan gan nhat).
fn py_round(v: f64) -> Result<i64> {
    if !v.is_finite() {
        return Err(Error::Invalid("coord"));
    }
    let r = v.round_ties_even();
    Ok(r.clamp(-MAX_ABS_COORD, MAX_ABS_COORD) as i64)
}
