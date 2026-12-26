//! Mo rong net chu (stroke) giong FreeType FT_Stroker voi round cap/join.
//!
//! Nhan danh sach PathOp (26.6, da hint) va ban kinh (26.6). Moi contour
//! duoc xuat thanh hai bien: bien ngoai (CW, duong) va bien trong (CCW, am)
//! giong FT_Stroker_Export; to bang luat nonzero nen cac contour cong huong
//! thanh hop.
//!
//! Cac canh thang giu nguyen; conic duoc offset thanh conic (diem dieu khien
//! chon sao cho duong offset di qua trung diem). Chom tron (round join/cap)
//! la cung tron xap xi bang cubic Bezier nhu ftstroke.c; khuc queo phia trong
//! lay giao diem hai duong offset neu giao diem nam trong hai canh ke.

use super::raster::PathOp;

/// Sai so lam phang / xap xi cung, tinh bang don vi 26.6 (1/64 px).
const FLAT_TOL: f64 = 0.25;
const MAX_DEPTH: u32 = 18;
const MAX_POINTS: usize = 200_000;
const MAX_COORD: f64 = 100_000_000.0;
const MAX_OPS: usize = 400_000;

#[derive(Clone, Copy, Debug)]
struct Pt {
    x: f64,
    y: f64,
}

impl Pt {
    #[inline]
    fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }
    #[inline]
    fn add(self, o: Pt) -> Pt {
        Pt::new(self.x + o.x, self.y + o.y)
    }
    #[inline]
    fn sub(self, o: Pt) -> Pt {
        Pt::new(self.x - o.x, self.y - o.y)
    }
    #[inline]
    fn mul(self, k: f64) -> Pt {
        Pt::new(self.x * k, self.y * k)
    }
    #[inline]
    fn len(self) -> f64 {
        (self.x * self.x + self.y * self.y).sqrt()
    }
}

#[inline]
fn cross(a: Pt, b: Pt) -> f64 {
    a.x * b.y - a.y * b.x
}

#[inline]
fn dot(a: Pt, b: Pt) -> f64 {
    a.x * b.x + a.y * b.y
}

#[inline]
fn norm(d: Pt) -> Option<Pt> {
    let l = d.len();
    if l > 1e-9 && l.is_finite() {
        Some(d.mul(1.0 / l))
    } else {
        None
    }
}

#[inline]
fn left(d: Pt) -> Pt {
    Pt::new(-d.y, d.x)
}

#[inline]
fn rot90(v: Pt) -> Pt {
    Pt::new(-v.y, v.x)
}

fn to_i32(v: f64) -> Option<i32> {
    if !v.is_finite() || v.abs() > MAX_COORD {
        return None;
    }
    let r = v.round();
    if r < i32::MIN as f64 || r > i32::MAX as f64 {
        return None;
    }
    Some(r as i32)
}

fn to_pair(p: Pt) -> Option<(i32, i32)> {
    Some((to_i32(p.x)?, to_i32(p.y)?))
}

fn push_line(p: Pt, out: &mut Vec<PathOp>) -> bool {
    let Some((x, y)) = to_pair(p) else {
        return false;
    };
    out.push(PathOp::Line(x, y));
    true
}

fn push_move(p: Pt, out: &mut Vec<PathOp>) -> bool {
    let Some((x, y)) = to_pair(p) else {
        return false;
    };
    out.push(PathOp::Move(x, y));
    true
}

fn push_quad(ctrl: Pt, to: Pt, out: &mut Vec<PathOp>) -> bool {
    let (Some((cx, cy)), Some((x, y))) = (to_pair(ctrl), to_pair(to)) else {
        return false;
    };
    out.push(PathOp::Quad(cx, cy, x, y));
    true
}

#[inline]
fn rotate(v: Pt, angle: f64) -> Pt {
    let (s, c) = angle.sin_cos();
    Pt::new(v.x * c - v.y * s, v.x * s + v.y * c)
}

/// Xuat cung tron tam `center` tu vector `from` den `to` (quay goc `delta`),
/// moi manh <= 90 do la mot cubic Bezier.
fn arc_ops(center: Pt, from: Pt, to: Pt, delta: f64, out: &mut Vec<PathOp>) -> bool {
    if !delta.is_finite() {
        return false;
    }
    let pieces = ((delta.abs() / std::f64::consts::FRAC_PI_2).ceil() as i64).max(1);
    for k in 0..pieces {
        let a = delta * (k as f64) / (pieces as f64);
        let b = delta * ((k + 1) as f64) / (pieces as f64);
        let th = b - a;
        let u1 = if k + 1 == pieces {
            to
        } else {
            rotate(from, b)
        };
        if th.abs() < 1e-9 {
            if !push_line(center.add(u1), out) {
                return false;
            }
            continue;
        }
        let u0 = rotate(from, a);
        let kf = (4.0 / 3.0) * (th / 4.0).tan();
        let c1 = center.add(u0).add(rot90(u0).mul(kf));
        let c2 = center.add(u1).sub(rot90(u1).mul(kf));
        let p3 = center.add(u1);
        let (Some(p1), Some(p2), Some(p3)) = (to_pair(c1), to_pair(c2), to_pair(p3)) else {
            return false;
        };
        out.push(PathOp::Cubic(p1.0, p1.1, p2.0, p2.1, p3.0, p3.1));
    }
    true
}

#[derive(Clone, Copy)]
enum SegKind {
    Line,
    Quad(Pt),
}

#[derive(Clone, Copy)]
struct Seg {
    from: Pt,
    kind: SegKind,
    to: Pt,
}

impl Seg {
    fn reverse(self) -> Seg {
        Seg {
            from: self.to,
            kind: self.kind,
            to: self.from,
        }
    }
    /// Huong tiep tuyen (chua chuan hoa) tai diem bat dau.
    fn dir_start(&self) -> Pt {
        match self.kind {
            SegKind::Line => self.to.sub(self.from),
            SegKind::Quad(c) => c.sub(self.from),
        }
    }
    /// Huong tiep tuyen (chua chuan hoa) tai diem ket thuc.
    fn dir_end(&self) -> Pt {
        match self.kind {
            SegKind::Line => self.to.sub(self.from),
            SegKind::Quad(c) => self.to.sub(c),
        }
    }
    fn length_hint(&self) -> f64 {
        match self.kind {
            SegKind::Line => self.to.sub(self.from).len(),
            // Trung binh hai canh cua da giac dieu khien.
            SegKind::Quad(c) => {
                (c.sub(self.from).len() + self.to.sub(c).len()) * 0.5
            }
        }
    }
}

struct Contour {
    segs: Vec<Seg>,
    closed: bool,
}

fn dist_to_line(p: Pt, a: Pt, b: Pt) -> f64 {
    let ab = b.sub(a);
    let l = ab.len();
    if l <= 1e-9 {
        return p.sub(a).len();
    }
    cross(ab, p.sub(a)).abs() / l
}

fn flatten_quad(p0: Pt, p1: Pt, p2: Pt, depth: u32, out: &mut Vec<Pt>) {
    let dev = dist_to_line(p1, p0, p2);
    if dev <= FLAT_TOL || depth >= MAX_DEPTH {
        if p2.sub(*out.last().unwrap_or(&p0)).len() > 1e-9 {
            out.push(p2);
        }
        return;
    }
    let p01 = p0.add(p1).mul(0.5);
    let p12 = p1.add(p2).mul(0.5);
    let mid = p01.add(p12).mul(0.5);
    flatten_quad(p0, p01, mid, depth + 1, out);
    flatten_quad(mid, p12, p2, depth + 1, out);
}

fn flatten_cubic(p0: Pt, p1: Pt, p2: Pt, p3: Pt, depth: u32, out: &mut Vec<Pt>) {
    let d1 = dist_to_line(p1, p0, p3);
    let d2 = dist_to_line(p2, p0, p3);
    if (d1 <= FLAT_TOL && d2 <= FLAT_TOL) || depth >= MAX_DEPTH {
        if p3.sub(*out.last().unwrap_or(&p0)).len() > 1e-9 {
            out.push(p3);
        }
        return;
    }
    let p01 = p0.add(p1).mul(0.5);
    let p12 = p1.add(p2).mul(0.5);
    let p23 = p2.add(p3).mul(0.5);
    let a = p01.add(p12).mul(0.5);
    let b = p12.add(p23).mul(0.5);
    let mid = a.add(b).mul(0.5);
    flatten_cubic(p0, p01, a, mid, depth + 1, out);
    flatten_cubic(mid, b, p23, p3, depth + 1, out);
}

fn parse_contours(ops: &[PathOp]) -> Option<Vec<Contour>> {
    let mut out: Vec<Contour> = Vec::new();
    let mut segs: Vec<Seg> = Vec::new();
    let mut cur = Pt::new(0.0, 0.0);
    let mut start = cur;
    let mut active = false;
    let mut closed = false;
    for op in ops {
        match *op {
            PathOp::Move(x, y) => {
                if active && !segs.is_empty() {
                    out.push(Contour {
                        segs: std::mem::take(&mut segs),
                        closed,
                    });
                    if out.len() > MAX_POINTS {
                        return None;
                    }
                }
                segs.clear();
                cur = Pt::new(x as f64, y as f64);
                start = cur;
                active = true;
                closed = false;
            }
            PathOp::Line(x, y) => {
                if !active {
                    continue;
                }
                let p = Pt::new(x as f64, y as f64);
                if p.sub(cur).len() > 1e-9 {
                    segs.push(Seg {
                        from: cur,
                        kind: SegKind::Line,
                        to: p,
                    });
                    cur = p;
                }
            }
            PathOp::Quad(cx, cy, x, y) => {
                if !active {
                    continue;
                }
                let p = Pt::new(x as f64, y as f64);
                let c = Pt::new(cx as f64, cy as f64);
                segs.push(Seg {
                    from: cur,
                    kind: SegKind::Quad(c),
                    to: p,
                });
                cur = p;
            }
            PathOp::Cubic(c1x, c1y, c2x, c2y, x, y) => {
                if !active {
                    continue;
                }
                // CFF cubic: lam phang thanh cac doan thang nho.
                let p0 = cur;
                let p1 = Pt::new(c1x as f64, c1y as f64);
                let p2 = Pt::new(c2x as f64, c2y as f64);
                let p3 = Pt::new(x as f64, y as f64);
                let mut pts = vec![p0];
                flatten_cubic(p0, p1, p2, p3, 0, &mut pts);
                for p in pts.iter().skip(1) {
                    segs.push(Seg {
                        from: cur,
                        kind: SegKind::Line,
                        to: *p,
                    });
                    cur = *p;
                }
                if segs.len() > MAX_POINTS {
                    return None;
                }
            }
            PathOp::Close => {
                if active {
                    closed = true;
                    if !segs.is_empty() {
                        let last = segs[segs.len() - 1].to;
                        if last.sub(start).len() > 1e-9 {
                            segs.push(Seg {
                                from: last,
                                kind: SegKind::Line,
                                to: start,
                            });
                            cur = start;
                        }
                    }
                }
            }
        }
    }
    if active && !segs.is_empty() {
        out.push(Contour { segs, closed });
    }
    Some(out)
}

fn contour_area(segs: &[Seg]) -> f64 {
    let mut pts: Vec<Pt> = Vec::new();
    for s in segs {
        pts.push(s.from);
        match s.kind {
            SegKind::Line => {}
            SegKind::Quad(c) => {
                let mid = s.from.add(c.mul(2.0)).add(s.to).mul(0.25);
                pts.push(mid);
            }
        }
    }
    if pts.len() < 3 {
        return 0.0;
    }
    let n = pts.len();
    let mut a = 0.0;
    for i in 0..n {
        let p = pts[i];
        let q = pts[(i + 1) % n];
        a += p.x * q.y - q.x * p.y;
    }
    a
}

/// Mot canh da offset ve ben trai (side = +1).
struct OffSeg {
    q0: Pt,
    qend: Pt,
    ctrl: Option<Pt>,
    d0: Pt,
    d1: Pt,
    len: f64,
}

fn offset_seg(s: &Seg, r: f64) -> Option<OffSeg> {
    let chord = norm(s.to.sub(s.from));
    match s.kind {
        SegKind::Line => {
            let d = chord?;
            let n = left(d).mul(r);
            Some(OffSeg {
                q0: s.from.add(n),
                qend: s.to.add(n),
                ctrl: None,
                d0: d,
                d1: d,
                len: s.to.sub(s.from).len(),
            })
        }
        SegKind::Quad(c) => {
            let d0 = norm(s.dir_start()).or(chord)?;
            let d1 = norm(s.dir_end()).or(chord)?;
            let q0 = s.from.add(left(d0).mul(r));
            let qend = s.to.add(left(d1).mul(r));
            let dmid = norm(s.to.sub(s.from)).or(Some(d0))?;
            let mid = s
                .from
                .add(c.mul(2.0))
                .add(s.to)
                .mul(0.25)
                .add(left(dmid).mul(r));
            // Conic offset di qua trung diem da offset.
            let qc = mid.mul(2.0).sub(q0.add(qend).mul(0.5));
            Some(OffSeg {
                q0,
                qend,
                ctrl: Some(qc),
                d0,
                d1,
                len: s.length_hint(),
            })
        }
    }
}

fn emit_vertex_join(
    cur: Pt,
    a: Pt,
    b: Pt,
    dp: Pt,
    dn: Pt,
    lp: f64,
    ln: f64,
    r: f64,
    out: &mut Vec<PathOp>,
) -> bool {
    let turn = cross(dp, dn);
    let dt = dot(dp, dn);
    if turn.abs() < 1e-12 {
        if dt < 0.0 {
            // Dao chieu dot ngot: nua tron quanh dinh.
            if !push_line(a, out) {
                return false;
            }
            return arc_ops(cur, a.sub(cur), b.sub(cur), -std::f64::consts::PI, out);
        }
        return true;
    }
    if turn < 0.0 {
        // Bien ngoai (CW): cung tron.
        let delta = turn.atan2(dt);
        return arc_ops(cur, a.sub(cur), b.sub(cur), delta, out);
    }
    // Bien trong: giao diem hai duong offset neu nam trong ca hai canh ke.
    let ab = b.sub(a);
    let t = cross(ab, dn) / turn;
    let u = cross(ab, dp) / turn;
    let p = a.add(dp.mul(t));
    let within = t.abs() <= lp && u.abs() <= ln;
    if p.x.is_finite()
        && p.y.is_finite()
        && within
        && p.sub(cur).len() <= r * 64.0
    {
        if !push_line(p, out) {
            return false;
        }
        if p.sub(b).len() > 1e-9 {
            if !push_line(b, out) {
                return false;
            }
        }
        return true;
    }
    // Bevel: noi thang a -> b.
    push_line(b, out)
}

/// Xuat mot bien (CW hoac CCW) cua contour theo huong `segs` voi side +1.
fn emit_border(segs: &[Seg], r: f64, out: &mut Vec<PathOp>) -> bool {
    let n = segs.len();
    if n == 0 {
        return true;
    }
    let mut off: Vec<OffSeg> = Vec::with_capacity(n);
    for s in segs {
        match offset_seg(s, r) {
            Some(o) => off.push(o),
            None => return false,
        }
    }
    if !push_move(off[0].q0, out) {
        return false;
    }
    for i in 0..n {
        let cur_off = &off[i];
        if let Some(c) = cur_off.ctrl {
            if !push_quad(c, cur_off.qend, out) {
                return false;
            }
        } else if !push_line(cur_off.qend, out) {
            return false;
        }
        let j = (i + 1) % n;
        let nxt = &off[j];
        let vertex = segs[i].to;
        if !emit_vertex_join(
            vertex,
            cur_off.qend,
            nxt.q0,
            cur_off.d1,
            nxt.d0,
            cur_off.len,
            nxt.len,
            r,
            out,
        ) {
            return false;
        }
        // Neu diem hien tai khac q0 cua canh sau (sau giao diem trong), noi toi q0.
    }
    out.push(PathOp::Close);
    true
}

fn arc_steps(angle: f64, r: f64) -> usize {
    if !angle.is_finite() || angle <= 0.0 || r <= FLAT_TOL {
        return 1;
    }
    let c = 1.0 - FLAT_TOL / r;
    let max_step = if c <= -1.0 {
        std::f64::consts::PI
    } else if c >= 1.0 {
        std::f64::consts::PI * 0.5
    } else {
        2.0 * c.acos()
    };
    let n = (angle / max_step.max(1e-3)).ceil();
    if !n.is_finite() || n <= 1.0 {
        1
    } else if n > 256.0 {
        256
    } else {
        n as usize
    }
}

fn signed_area(pts: &[Pt]) -> f64 {
    let n = pts.len();
    let mut a = 0.0;
    for i in 0..n {
        let p = pts[i];
        let q = pts[(i + 1) % n];
        a += p.x * q.y - q.x * p.y;
    }
    a
}

fn emit_poly(pts: &[Pt], out: &mut Vec<PathOp>) -> bool {
    if pts.len() < 3 {
        return true;
    }
    let poly: Vec<Pt> = if signed_area(pts) > 0.0 {
        pts.iter().rev().copied().collect()
    } else {
        pts.to_vec()
    };
    let mut conv: Vec<(i32, i32)> = Vec::with_capacity(poly.len());
    for p in &poly {
        let (Some(x), Some(y)) = (to_i32(p.x), to_i32(p.y)) else {
            return false;
        };
        if let Some(last) = conv.last() {
            if *last == (x, y) {
                continue;
            }
        }
        conv.push((x, y));
    }
    if conv.len() >= 2 && conv[0] == conv[conv.len() - 1] {
        conv.pop();
    }
    if conv.len() < 3 {
        return true;
    }
    out.push(PathOp::Move(conv[0].0, conv[0].1));
    for p in &conv[1..] {
        out.push(PathOp::Line(p.0, p.1));
    }
    out.push(PathOp::Close);
    true
}

fn emit_open_contour(segs: &[Seg], r: f64, out: &mut Vec<PathOp>) -> bool {
    // Duong mo (hiem): dung hop cac hop va cung tron (tat ca CW).
    let mut pts: Vec<Pt> = Vec::new();
    for s in segs {
        if pts.is_empty() {
            pts.push(s.from);
        }
        match s.kind {
            SegKind::Line => pts.push(s.to),
            SegKind::Quad(c) => {
                let mut q = Vec::new();
                flatten_quad(s.from, c, s.to, 0, &mut q);
                pts.extend(q.into_iter());
            }
        }
    }
    let n = pts.len();
    if n < 2 {
        return true;
    }
    for i in 0..n - 1 {
        let Some(d) = norm(pts[i + 1].sub(pts[i])) else {
            continue;
        };
        let nn = left(d).mul(r);
        let a = pts[i];
        let b = pts[i + 1];
        if !emit_poly(&[a.add(nn), b.add(nn), b.sub(nn), a.sub(nn)], out) {
            return false;
        }
    }
    for p in &pts {
        let steps = arc_steps(std::f64::consts::TAU, r);
        let mut poly = Vec::with_capacity(steps);
        for k in 0..steps {
            let t = -std::f64::consts::TAU * (k as f64) / (steps as f64);
            poly.push(p.add(Pt::new(r * t.cos(), r * t.sin())));
        }
        if !emit_poly(&poly, out) {
            return false;
        }
    }
    true
}


fn split_quad(p0: Pt, c: Pt, p2: Pt) -> (Seg, Seg) {
    let p01 = p0.add(c).mul(0.5);
    let p12 = c.add(p2).mul(0.5);
    let mid = p01.add(p12).mul(0.5);
    (
        Seg { from: p0, kind: SegKind::Quad(p01), to: mid },
        Seg { from: mid, kind: SegKind::Quad(p12), to: p2 },
    )
}

fn quad_offset_err(s: &Seg, r: f64) -> f64 {
    let (SegKind::Quad(c), ) = (s.kind,) else {
        return 0.0;
    };
    let Some(chord) = norm(s.to.sub(s.from)) else { return 0.0 };
    let d0 = norm(s.dir_start()).unwrap_or(chord);
    let d1 = norm(s.dir_end()).unwrap_or(chord);
    let q0 = s.from.add(left(d0).mul(r));
    let q2 = s.to.add(left(d1).mul(r));
    let dmid = norm(s.to.sub(s.from)).unwrap_or(d0);
    let nmid = left(dmid).mul(r);
    let mid = s.from.add(c.mul(2.0)).add(s.to).mul(0.25).add(nmid);
    let q1 = mid.mul(2.0).sub(q0.add(q2).mul(0.5));
    let mut err = 0.0_f64;
    for &t in &[0.25_f64, 0.75_f64] {
        let mt = 1.0 - t;
        let b = s.from.mul(mt * mt).add(c.mul(2.0 * mt * t)).add(s.to.mul(t * t));
        let dd = s.from.mul(-2.0 * mt).add(c.mul(2.0 * (mt - t))).add(s.to.mul(2.0 * t));
        let n = norm(dd).map(|d| left(d).mul(r)).unwrap_or(nmid);
        let exact = b.add(n);
        let qb = q0.mul(mt * mt).add(q1.mul(2.0 * mt * t)).add(q2.mul(t * t));
        let e = exact.sub(qb).len();
        if e > err { err = e; }
    }
    err
}

fn subdivide_adaptive(segs: &[Seg], r: f64, tol: f64, depth: u32, out: &mut Vec<Seg>) {
    for s in segs {
        match s.kind {
            SegKind::Line => out.push(*s),
            SegKind::Quad(c) => {
                if depth >= 10 || quad_offset_err(s, r) <= tol {
                    out.push(*s);
                } else {
                    let (a, b) = split_quad(s.from, c, s.to);
                    subdivide_adaptive(&[a], r, tol, depth + 1, out);
                    subdivide_adaptive(&[b], r, tol, depth + 1, out);
                }
            }
        }
    }
}

fn emit_closed_contour(segs: &[Seg], r: f64, out: &mut Vec<PathOp>) -> bool {
    // Chia conic nho dan cho toi khi conic offset lech duong offset that <= 0.6 (26.6).
    let adaptive;
    let segs = {
        let mut v = Vec::new();
        subdivide_adaptive(segs, r, 0.6, 0, &mut v);
        adaptive = v;
        adaptive.as_slice()
    };
    let a = contour_area(segs);
    if a.abs() <= 1e-6 {
        return emit_open_contour(segs, r, out);
    }
    let rev: Vec<Seg> = segs.iter().rev().map(|s| s.reverse()).collect();
    if a > 0.0 {
        // a>0: contour CCW; E = rev (CW), S = segs (CCW)
        if !emit_border(&rev, r, out) {
            return false;
        }
        emit_border(segs, r, out)
    } else {
        // a<0: contour CW; E = segs (CW), S = rev (CCW)
        if !emit_border(segs, r, out) {
            return false;
        }
        emit_border(&rev, r, out)
    }
}

/// Mo rong `ops` thanh net vien ban kinh `radius` (26.6), noi vao `out`.
/// Tra false neu du lieu khong hop le hoac qua gioi han.
pub(crate) fn stroke_outline(ops: &[PathOp], radius: f64, out: &mut Vec<PathOp>) -> bool {
    if !radius.is_finite() || radius <= 0.0 || radius > MAX_COORD {
        return false;
    }
    let Some(contours) = parse_contours(ops) else {
        return false;
    };
    for c in &contours {
        if c.segs.is_empty() {
            continue;
        }
        let ok = if c.closed {
            emit_closed_contour(&c.segs, radius, out)
        } else {
            emit_open_contour(&c.segs, radius, out)
        };
        if !ok {
            return false;
        }
        if out.len() > MAX_OPS {
            return false;
        }
    }
    true
}
