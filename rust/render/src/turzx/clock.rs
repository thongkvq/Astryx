//! Gio dia phuong va strftime cho widget dong ho TURZX (khong phu thuoc libc).

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalTime {
    pub year: i64,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
    pub micro: u32,
    /// 0 = Monday .. 6 = Sunday
    pub weekday: u32,
    /// 1..=366
    pub yearday: u32,
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (y, m as u32, d as u32)
}

fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = if m > 2 { m as i64 - 3 } else { m as i64 + 9 };
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Doi timestamp (giay) + do lech giay thanh ngay/gio dia phuong.
pub fn local_time(t: f64, tz_offset_secs: i64) -> Option<LocalTime> {
    if !t.is_finite() {
        return None;
    }
    let local = t + tz_offset_secs as f64;
    if !local.is_finite() {
        return None;
    }
    // Python datetime.fromtimestamp lam tron den microsecond.
    let us = (local * 1_000_000.0).round_ties_even();
    if !us.is_finite() || us.abs() > 9.0e18 {
        return None;
    }
    let us = us as i128;
    let secs = us.div_euclid(1_000_000) as i64;
    let micro = us.rem_euclid(1_000_000) as u32;
    let days = secs.div_euclid(86_400);
    let sod = secs.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    if !(1..=9999).contains(&year) {
        return None;
    }
    let weekday = (days + 3).rem_euclid(7) as u32;
    let jan1 = days_from_civil(year, 1, 1);
    let yearday = (days - jan1 + 1) as u32;
    Some(LocalTime {
        year,
        month,
        day,
        hour: (sod / 3600) as u32,
        minute: (sod % 3600 / 60) as u32,
        second: (sod % 60) as u32,
        micro,
        weekday,
        yearday,
    })
}

const WEEKDAYS: [&str; 7] = [
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
];
const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// strftime (locale C, giong Python tren Linux).
pub fn strftime(lt: &LocalTime, fmt: &str) -> String {
    let mut out = String::with_capacity(fmt.len() + 16);
    let mut it = fmt.chars().peekable();
    while let Some(c) = it.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        let Some(d) = it.next() else {
            out.push('%');
            break;
        };
        let wd = lt.weekday as usize;
        let mo = (lt.month.clamp(1, 12) - 1) as usize;
        let hour12 = {
            let h = lt.hour % 12;
            if h == 0 {
                12
            } else {
                h
            }
        };
        match d {
            '%' => out.push('%'),
            'Y' => out.push_str(&format!("{:04}", lt.year)),
            'y' => out.push_str(&format!("{:02}", lt.year.rem_euclid(100))),
            'C' => out.push_str(&format!("{:02}", lt.year / 100)),
            'm' => out.push_str(&format!("{:02}", lt.month)),
            'd' => out.push_str(&format!("{:02}", lt.day)),
            'e' => out.push_str(&format!("{:2}", lt.day)),
            'H' => out.push_str(&format!("{:02}", lt.hour)),
            'k' => out.push_str(&format!("{:2}", lt.hour)),
            'I' => out.push_str(&format!("{:02}", hour12)),
            'l' => out.push_str(&format!("{:2}", hour12)),
            'M' => out.push_str(&format!("{:02}", lt.minute)),
            'S' => out.push_str(&format!("{:02}", lt.second)),
            'f' => out.push_str(&format!("{:06}", lt.micro)),
            'j' => out.push_str(&format!("{:03}", lt.yearday)),
            'A' => out.push_str(WEEKDAYS[wd]),
            'a' => out.push_str(&WEEKDAYS[wd][..3]),
            'B' => out.push_str(MONTHS[mo]),
            'b' | 'h' => out.push_str(&MONTHS[mo][..3]),
            'p' => out.push_str(if lt.hour < 12 { "AM" } else { "PM" }),
            'P' => out.push_str(if lt.hour < 12 { "am" } else { "pm" }),
            'w' => out.push_str(&format!("{}", (lt.weekday + 1) % 7)),
            'u' => out.push_str(&format!("{}", lt.weekday + 1)),
            'z' | 'Z' => {}
            _ => {
                out.push('%');
                out.push(d);
            }
        }
    }
    out
}

/// isoformat(timespec="seconds") cua datetime.
pub fn isoformat_seconds(lt: &LocalTime) -> String {
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
        lt.year, lt.month, lt.day, lt.hour, lt.minute, lt.second
    )
}
