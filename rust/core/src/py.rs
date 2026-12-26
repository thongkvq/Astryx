//! Cac phep tinh phai giong Python.

/// `round(x)` cua Python: nua ve so chan.
pub fn round(x: f64) -> f64 {
    x.round_ties_even()
}

/// `round(x, nd)` cua Python: lam tron tren gia tri thap phan dung cua so.
pub fn round_nd(x: f64, nd: usize) -> f64 {
    if !x.is_finite() {
        return x;
    }
    format!("{x:.nd$}").parse().unwrap_or(x)
}

/// `a % b` cua Python voi so thuc: cung dau voi `b`.
pub fn fmod(a: f64, b: f64) -> f64 {
    let r = a % b;
    if r == 0.0 {
        0.0_f64.copysign(b)
    } else if (r < 0.0) != (b < 0.0) {
        r + b
    } else {
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn giong_python() {
        assert_eq!((round(0.5), round(1.5), round(-2.5)), (0.0, 2.0, -2.0));
        assert_eq!((round_nd(2.675, 2), round_nd(0.125, 2), round_nd(1.005, 1)), (2.67, 0.12, 1.0));
        assert_eq!((fmod(-1.5, 1.0), fmod(5.5, -2.0), fmod(-4.0, 2.0)), (0.5, -0.5, 0.0));
    }
}
