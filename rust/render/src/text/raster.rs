//! Bo raster hoa do phu kieu FreeType grayscale (ftgrays.c, nhanh FT_INT64).
//! Toa do vao la 26.6 (font units * 64), da duoc hint; ra anh L 0..255.

const ONE_PIXEL: i64 = 256;
const PIXEL_BITS: u32 = 8;

#[derive(Clone, Copy, Debug)]
pub(crate) enum PathOp {
    Move(i32, i32),
    Line(i32, i32),
    Quad(i32, i32, i32, i32),
    Cubic(i32, i32, i32, i32, i32, i32),
    Close,
}

#[derive(Clone, Copy, Default)]
struct Cell {
    x: i32,
    cover: i32,
    area: i32,
}

struct Raster {
    width: i32,
    height: i32,
    x_shift: i64,
    y_shift: i64,
    rows: Vec<Vec<Cell>>,
    cur: Option<(usize, usize)>,
    x: i64,
    y: i64,
    start_x: i64,
    start_y: i64,
}

#[inline]
fn trunc(x: i64) -> i32 {
    (x >> PIXEL_BITS) as i32
}

#[inline]
fn fract(x: i64) -> i32 {
    (x & (ONE_PIXEL - 1)) as i32
}

#[inline]
fn fill_rule(area: i32) -> u8 {
    let mut coverage = area >> (PIXEL_BITS * 2 + 1 - 8);
    if coverage & i32::MIN != 0 {
        coverage = !coverage;
    }
    if coverage > 255 {
        coverage = 255;
    }
    if coverage < 0 {
        0
    } else {
        coverage as u8
    }
}

impl Raster {
    fn new(width: usize, height: usize, left: i32, top: i32) -> Self {
        let rows = (0..height).map(|_| Vec::new()).collect();
        Self {
            width: width as i32,
            height: height as i32,
            x_shift: -(left as i64) * 64,
            y_shift: -(top as i64) * 64 + (height as i64) * 64,
            rows,
            cur: None,
            x: 0,
            y: 0,
            start_x: 0,
            start_y: 0,
        }
    }

    #[inline]
    fn up_x(&self, x26: i32) -> i64 {
        (x26 as i64 + self.x_shift).wrapping_mul(4)
    }

    #[inline]
    fn up_y(&self, y26: i32) -> i64 {
        (y26 as i64 + self.y_shift).wrapping_mul(4)
    }

    fn set_cell(&mut self, ex: i32, ey: i32) {
        if ey < 0 || ey >= self.height || ex >= self.width {
            self.cur = None;
            return;
        }
        let ex = ex.max(-1);
        let idx = {
            let row = &mut self.rows[ey as usize];
            match row.binary_search_by_key(&ex, |c| c.x) {
                Ok(i) => i,
                Err(i) => {
                    row.insert(i, Cell { x: ex, cover: 0, area: 0 });
                    i
                }
            }
        };
        self.cur = Some((ey as usize, idx));
    }

    #[inline]
    fn integrate(&mut self, a: i32, b: i32) {
        if let Some((r, i)) = self.cur {
            let c = &mut self.rows[r][i];
            c.cover = c.cover.wrapping_add(a);
            c.area = c.area.wrapping_add(a.wrapping_mul(b));
        }
    }

    fn move_to(&mut self, x26: i32, y26: i32) {
        let x = self.up_x(x26);
        let y = self.up_y(y26);
        self.set_cell(trunc(x), trunc(y));
        self.x = x;
        self.y = y;
        self.start_x = x;
        self.start_y = y;
    }

    fn line_to(&mut self, x26: i32, y26: i32) {
        let x = self.up_x(x26);
        let y = self.up_y(y26);
        self.render_line(x, y);
    }

    fn close(&mut self) {
        let (sx, sy) = (self.start_x, self.start_y);
        if self.x != sx || self.y != sy {
            self.render_line(sx, sy);
        }
    }

    fn quad_to(&mut self, cx26: i32, cy26: i32, x26: i32, y26: i32) {
        let p1x = self.up_x(cx26);
        let p1y = self.up_y(cy26);
        let p2x = self.up_x(x26);
        let p2y = self.up_y(y26);
        self.render_conic(p1x, p1y, p2x, p2y);
    }

    fn cubic_to(
        &mut self,
        c1x26: i32,
        c1y26: i32,
        c2x26: i32,
        c2y26: i32,
        x26: i32,
        y26: i32,
    ) {
        let c1x = self.up_x(c1x26);
        let c1y = self.up_y(c1y26);
        let c2x = self.up_x(c2x26);
        let c2y = self.up_y(c2y26);
        let x = self.up_x(x26);
        let y = self.up_y(y26);
        self.render_cubic(c1x, c1y, c2x, c2y, x, y);
    }

    fn render_line(&mut self, to_x: i64, to_y: i64) {
        let mut ey1 = trunc(self.y);
        let ey2 = trunc(to_y);
        if (ey1 >= self.height && ey2 >= self.height) || (ey1 < 0 && ey2 < 0) {
            self.x = to_x;
            self.y = to_y;
            return;
        }
        let mut ex1 = trunc(self.x);
        let ex2 = trunc(to_x);
        let mut fx1 = fract(self.x);
        let mut fy1 = fract(self.y);
        let fx2 = fract(to_x);
        let fy2 = fract(to_y);
        let dx = to_x.wrapping_sub(self.x);
        let dy = to_y.wrapping_sub(self.y);

        if !(ex1 == ex2 && ey1 == ey2) {
            if dy == 0 {
                self.set_cell(ex2, ey2);
                self.x = to_x;
                self.y = to_y;
                return;
            } else if dx == 0 {
                if dy > 0 {
                    loop {
                        self.integrate(ONE_PIXEL as i32 - fy1, fx1 * 2);
                        fy1 = 0;
                        ey1 += 1;
                        self.set_cell(ex1, ey1);
                        if ey1 == ey2 {
                            break;
                        }
                    }
                } else {
                    loop {
                        self.integrate(-fy1, fx1 * 2);
                        fy1 = ONE_PIXEL as i32;
                        ey1 -= 1;
                        self.set_cell(ex1, ey1);
                        if ey1 == ey2 {
                            break;
                        }
                    }
                }
            } else {
                let mut prod = dx
                    .wrapping_mul(fy1 as i64)
                    .wrapping_sub(dy.wrapping_mul(fx1 as i64));
                let dx_r = if ex1 != ex2 { 0xFFFF_FFFF_i64 / dx } else { 0 };
                let dy_r = if ey1 != ey2 { 0xFFFF_FFFF_i64 / dy } else { 0 };
                loop {
                    if prod.wrapping_sub(dx.wrapping_mul(ONE_PIXEL)) > 0 && prod <= 0 {
                        let fy2c = udiv(prod.wrapping_neg(), dx_r.wrapping_neg());
                        prod = prod.wrapping_sub(dy.wrapping_mul(ONE_PIXEL));
                        self.integrate(fy2c - fy1, fx1);
                        fx1 = ONE_PIXEL as i32;
                        fy1 = fy2c;
                        ex1 -= 1;
                    } else if prod
                        .wrapping_sub(dx.wrapping_mul(ONE_PIXEL))
                        .wrapping_add(dy.wrapping_mul(ONE_PIXEL))
                        > 0
                        && prod.wrapping_sub(dx.wrapping_mul(ONE_PIXEL)) <= 0
                    {
                        prod = prod.wrapping_sub(dx.wrapping_mul(ONE_PIXEL));
                        let fx2c = udiv(prod.wrapping_neg(), dy_r);
                        let fy2c = ONE_PIXEL as i32;
                        self.integrate(fy2c - fy1, fx1 + fx2c);
                        fx1 = fx2c;
                        fy1 = 0;
                        ey1 += 1;
                    } else if prod.wrapping_add(dy.wrapping_mul(ONE_PIXEL)) >= 0
                        && prod
                            .wrapping_sub(dx.wrapping_mul(ONE_PIXEL))
                            .wrapping_add(dy.wrapping_mul(ONE_PIXEL))
                            <= 0
                    {
                        prod = prod.wrapping_add(dy.wrapping_mul(ONE_PIXEL));
                        let fx2c = ONE_PIXEL as i32;
                        let fy2c = udiv(prod, dx_r);
                        self.integrate(fy2c - fy1, fx1 + fx2c);
                        fx1 = 0;
                        fy1 = fy2c;
                        ex1 += 1;
                    } else {
                        let fx2c = udiv(prod, dy_r.wrapping_neg());
                        let fy2c = 0;
                        prod = prod.wrapping_add(dx.wrapping_mul(ONE_PIXEL));
                        self.integrate(fy2c - fy1, fx1 + fx2c);
                        fx1 = fx2c;
                        fy1 = ONE_PIXEL as i32;
                        ey1 -= 1;
                    }
                    self.set_cell(ex1, ey1);
                    if ex1 == ex2 && ey1 == ey2 {
                        break;
                    }
                }
            }
        }
        self.integrate(fy2 - fy1, fx1 + fx2);
        self.x = to_x;
        self.y = to_y;
    }

    fn render_conic(&mut self, p1x: i64, p1y: i64, p2x: i64, p2y: i64) {
        let p0x = self.x;
        let p0y = self.y;
        if (trunc(p0y) >= self.height
            && trunc(p1y) >= self.height
            && trunc(p2y) >= self.height)
            || (trunc(p0y) < 0 && trunc(p1y) < 0 && trunc(p2y) < 0)
        {
            self.x = p2x;
            self.y = p2y;
            return;
        }
        let bx = p1x.wrapping_sub(p0x);
        let by = p1y.wrapping_sub(p0y);
        let ax = p2x.wrapping_sub(p1x).wrapping_sub(bx);
        let ay = p2y.wrapping_sub(p1y).wrapping_sub(by);
        let mut dx = ax.wrapping_abs();
        let dy = ay.wrapping_abs();
        if dx < dy {
            dx = dy;
        }
        if dx <= ONE_PIXEL / 4 {
            self.render_line(p2x, p2y);
            return;
        }
        let mut shift: u32 = 16;
        let mut width = dx;
        loop {
            width >>= 2;
            if shift == 0 {
                break;
            }
            shift -= 1;
            if width <= ONE_PIXEL / 4 {
                break;
            }
        }
        let count = 0x10000u32 >> shift;
        let mut rx = left_shift(ax, shift + shift);
        let mut ry = left_shift(ay, shift + shift);
        let mut qx = left_shift(bx, shift + 17).wrapping_add(rx);
        let mut qy = left_shift(by, shift + 17).wrapping_add(ry);
        rx = rx.wrapping_mul(2);
        ry = ry.wrapping_mul(2);
        let mut px = left_shift(p0x, 32);
        let mut py = left_shift(p0y, 32);
        let mut left = count;
        loop {
            px = px.wrapping_add(qx);
            py = py.wrapping_add(qy);
            qx = qx.wrapping_add(rx);
            qy = qy.wrapping_add(ry);
            self.render_line(px >> 32, py >> 32);
            left -= 1;
            if left == 0 {
                break;
            }
        }
    }

    fn render_cubic(
        &mut self,
        c1x: i64,
        c1y: i64,
        c2x: i64,
        c2y: i64,
        to_x: i64,
        to_y: i64,
    ) {
        let mut stack = [(0i64, 0i64); 49];
        let mut arc: usize = 0;
        stack[0] = (to_x, to_y);
        stack[1] = (c2x, c2y);
        stack[2] = (c1x, c1y);
        stack[3] = (self.x, self.y);
        if (trunc(stack[0].1) >= self.height
            && trunc(stack[1].1) >= self.height
            && trunc(stack[2].1) >= self.height
            && trunc(stack[3].1) >= self.height)
            || (trunc(stack[0].1) < 0
                && trunc(stack[1].1) < 0
                && trunc(stack[2].1) < 0
                && trunc(stack[3].1) < 0)
        {
            self.x = stack[0].0;
            self.y = stack[0].1;
            return;
        }
        let limit = ONE_PIXEL / 2;
        let mut guard = 0usize;
        loop {
            guard += 1;
            if guard > 100_000 {
                // Khong de du lieu loi lam treo; bo doan con lai.
                self.render_line(stack[arc].0, stack[arc].1);
                return;
            }
            let a0 = stack[arc];
            let a1 = stack[arc + 1];
            let a2 = stack[arc + 2];
            let a3 = stack[arc + 3];
            let split = (2 * a0.0 - 3 * a1.0 + a3.0).abs() > limit
                || (2 * a0.1 - 3 * a1.1 + a3.1).abs() > limit
                || (a0.0 - 3 * a2.0 + 2 * a3.0).abs() > limit
                || (a0.1 - 3 * a2.1 + 2 * a3.1).abs() > limit;
            if split {
                if arc + 7 > stack.len() {
                    self.render_line(a0.0, a0.1);
                    return;
                }
                let a = a0.0 + a1.0;
                let b = a1.0 + a2.0;
                let c = a2.0 + a3.0;
                stack[arc + 6].0 = a3.0;
                stack[arc + 5].0 = c >> 1;
                let c2 = c + b;
                stack[arc + 4].0 = c2 >> 2;
                stack[arc + 1].0 = a >> 1;
                let a2v = a + b;
                stack[arc + 2].0 = a2v >> 2;
                stack[arc + 3].0 = (a2v + c2) >> 3;
                let a = a0.1 + a1.1;
                let b = a1.1 + a2.1;
                let c = a2.1 + a3.1;
                stack[arc + 6].1 = a3.1;
                stack[arc + 5].1 = c >> 1;
                let c2 = c + b;
                stack[arc + 4].1 = c2 >> 2;
                stack[arc + 1].1 = a >> 1;
                let a2v = a + b;
                stack[arc + 2].1 = a2v >> 2;
                stack[arc + 3].1 = (a2v + c2) >> 3;
                arc += 3;
            } else {
                self.render_line(a0.0, a0.1);
                if arc == 0 {
                    return;
                }
                arc -= 3;
            }
        }
    }

    fn finish(self) -> Vec<u8> {
        let w = self.width as usize;
        let h = self.height as usize;
        let mut out = vec![0u8; w * h];
        for y in 0..h {
            let cells = &self.rows[y];
            let mut cover: i32 = 0;
            let mut x: i32 = 0;
            let base = (h - 1 - y) * w;
            for cell in cells.iter() {
                if cover != 0 && cell.x > x {
                    let c = fill_rule(cover);
                    let start = x.max(0) as usize;
                    let end = cell.x.min(w as i32).max(0) as usize;
                    if start < end {
                        for p in &mut out[base + start..base + end] {
                            *p = c;
                        }
                    }
                }
                cover = cover.wrapping_add(cell.cover.wrapping_mul(512));
                let area = cover.wrapping_sub(cell.area);
                if area != 0 && cell.x >= 0 && (cell.x as usize) < w {
                    out[base + cell.x as usize] = fill_rule(area);
                }
                x = cell.x + 1;
            }
            if cover != 0 {
                let c = fill_rule(cover);
                let start = x.max(0) as usize;
                if start < w {
                    for p in &mut out[base + start..base + w] {
                        *p = c;
                    }
                }
            }
        }
        out
    }
}

#[inline]
fn udiv(a: i64, r: i64) -> i32 {
    (((a as u64).wrapping_mul(r as u64)) >> 32) as u32 as i32
}

#[inline]
fn left_shift(a: i64, shift: u32) -> i64 {
    if shift >= 64 {
        0
    } else {
        ((a as u64) << shift) as i64
    }
}

pub(crate) fn rasterize(
    ops: &[PathOp],
    left: i32,
    top: i32,
    width: usize,
    height: usize,
) -> Vec<u8> {
    if width == 0 || height == 0 {
        return Vec::new();
    }
    let mut r = Raster::new(width, height, left, top);
    for op in ops {
        match *op {
            PathOp::Move(x, y) => r.move_to(x, y),
            PathOp::Line(x, y) => r.line_to(x, y),
            PathOp::Quad(cx, cy, x, y) => r.quad_to(cx, cy, x, y),
            PathOp::Cubic(c1x, c1y, c2x, c2y, x, y) => r.cubic_to(c1x, c1y, c2x, c2y, x, y),
            PathOp::Close => r.close(),
        }
    }
    r.finish()
}
