//! Vietnamese Lunar Calendar (Âm lịch Việt Nam, UTC+7), based on Hồ Ngọc Đức's astronomical algorithm.
use crate::date::Date;
use std::f64::consts::PI;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lunar {
    pub day: u8,
    pub month: u8,
    pub year: i32,
    pub leap: bool,
}

const TZ: f64 = 7.0;

fn jd_from_date(d: Date) -> i64 {
    let a = (14 - d.m as i64) / 12;
    let y = d.y as i64 + 4800 - a;
    let m = d.m as i64 + 12 * a - 3;
    let mut jd = d.d as i64 + (153 * m + 2) / 5 + 365 * y + y / 4 - y / 100 + y / 400 - 32045;
    if jd < 2299161 {
        jd = d.d as i64 + (153 * m + 2) / 5 + 365 * y + y / 4 - 32083;
    }
    jd
}

fn new_moon(k: i64) -> f64 {
    let kf = k as f64;
    let t = kf / 1236.85;
    let t2 = t * t;
    let t3 = t2 * t;
    let dr = PI / 180.0;
    let mut jd1 = 2415020.75933 + 29.53058868 * kf + 0.0001178 * t2 - 0.000000155 * t3;
    jd1 += 0.00033 * ((166.56 + 132.87 * t - 0.009173 * t2) * dr).sin();
    let m = 359.2242 + 29.10535608 * kf - 0.0000333 * t2 - 0.00000347 * t3;
    let mpr = 306.0253 + 385.81691806 * kf + 0.0107306 * t2 + 0.00001236 * t3;
    let f = 21.2964 + 390.67050646 * kf - 0.0016528 * t2 - 0.00000239 * t3;
    let mut c1 = (0.1734 - 0.000393 * t) * (m * dr).sin() + 0.0021 * (2.0 * m * dr).sin();
    c1 = c1 - 0.4068 * (mpr * dr).sin() + 0.0161 * (2.0 * mpr * dr).sin();
    c1 -= 0.0004 * (3.0 * mpr * dr).sin();
    c1 = c1 + 0.0104 * (2.0 * f * dr).sin() - 0.0051 * ((m + mpr) * dr).sin();
    c1 = c1 - 0.0074 * ((m - mpr) * dr).sin() + 0.0004 * ((2.0 * f + m) * dr).sin();
    c1 = c1 - 0.0004 * ((2.0 * f - m) * dr).sin() - 0.0006 * ((2.0 * f + mpr) * dr).sin();
    c1 = c1 + 0.0010 * ((2.0 * f - mpr) * dr).sin() + 0.0005 * ((2.0 * mpr + m) * dr).sin();
    let delta_t = if t < -11.0 { 0.001 + 0.000839 * t + 0.0002261 * t2 - 0.00000845 * t3 - 0.000000081 * t * t3 } else { -0.000278 + 0.000265 * t + 0.000262 * t2 };
    jd1 + c1 - delta_t
}

fn new_moon_day(k: i64) -> i64 {
    (new_moon(k) + 0.5 + TZ / 24.0).floor() as i64
}

fn sun_longitude_sector(jdn: i64) -> i64 {
    let t = (jdn as f64 - 0.5 - TZ / 24.0 - 2451545.0) / 36525.0;
    let t2 = t * t;
    let dr = PI / 180.0;
    let m = 357.52910 + 35999.05030 * t - 0.0001559 * t2 - 0.00000048 * t * t2;
    let l0 = 280.46645 + 36000.76983 * t + 0.0003032 * t2;
    let mut dl = (1.914600 - 0.004817 * t - 0.000014 * t2) * (dr * m).sin();
    dl += (0.019993 - 0.000101 * t) * (dr * 2.0 * m).sin() + 0.000290 * (dr * 3.0 * m).sin();
    let mut l = (l0 + dl) * dr;
    l -= PI * 2.0 * (l / (PI * 2.0)).floor();
    (l / PI * 6.0).floor() as i64
}

fn lunar_month_11(yy: i32) -> i64 {
    let off = jd_from_date(Date::new(yy, 12, 31)) as f64 - 2415021.0;
    let k = (off / 29.530588853).floor() as i64;
    let mut nm = new_moon_day(k);
    if sun_longitude_sector(nm) >= 9 {
        nm = new_moon_day(k - 1);
    }
    nm
}

fn leap_month_offset(a11: i64) -> i64 {
    let k = ((a11 as f64 - 2415021.076998695) / 29.530588853 + 0.5).floor() as i64;
    let mut last;
    let mut i = 1;
    let mut arc = sun_longitude_sector(new_moon_day(k + i));
    loop {
        last = arc;
        i += 1;
        arc = sun_longitude_sector(new_moon_day(k + i));
        if arc == last || i >= 14 {
            break;
        }
    }
    i - 1
}

/// Convert a Gregorian date to its Vietnamese Lunar date (UTC+7).
pub fn of(d: Date) -> Lunar {
    let day_num = jd_from_date(d);
    let k = ((day_num as f64 - 2415021.076998695) / 29.530588853).floor() as i64;
    let mut month_start = new_moon_day(k + 1);
    if month_start > day_num {
        month_start = new_moon_day(k);
    }
    let mut a11 = lunar_month_11(d.y);
    let mut b11 = a11;
    let lunar_year = if a11 >= month_start {
        a11 = lunar_month_11(d.y - 1);
        d.y
    } else {
        b11 = lunar_month_11(d.y + 1);
        d.y + 1
    };
    let lunar_day = (day_num - month_start + 1) as u8;
    let diff = ((month_start - a11) as f64 / 29.0).floor() as i64;
    let mut leap = false;
    let mut lunar_month = diff + 11;
    if b11 - a11 > 365 {
        let leap_off = leap_month_offset(a11);
        if diff >= leap_off {
            lunar_month = diff + 10;
            if diff == leap_off {
                leap = true;
            }
        }
    }
    if lunar_month > 12 {
        lunar_month -= 12;
    }
    let lunar_year = if lunar_month >= 11 && diff < 4 { lunar_year - 1 } else { lunar_year };
    Lunar { day: lunar_day, month: lunar_month as u8, year: lunar_year, leap }
}

impl Lunar {
    /// Compact label for calendar grid cells: `1/1`, `15`, `24`.
    pub fn short(self) -> String {
        if self.day == 1 {
            if self.leap {
                format!("1/{}n", self.month)
            } else {
                format!("1/{}", self.month)
            }
        } else {
            self.day.to_string()
        }
    }
    /// Full Vietnamese lunar date text: `Mùng 1 tháng 1` / `15 tháng 1` / `1 tháng 6 (nhuận)`.
    pub fn long_vi(self) -> String {
        let day = if self.day <= 10 { format!("Mùng {}", self.day) } else { self.day.to_string() };
        let leap = if self.leap { " (nhuận)" } else { "" };
        format!("{day} tháng {}{leap}", self.month)
    }
    /// Special lunar days worth highlighting (Mùng 1 and Rằm 15).
    pub fn special(self) -> bool {
        self.day == 1 || self.day == 15
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn vietnamese_tet_and_leap_months() {
        let l = |y, m, d| of(Date::new(y, m, d));
        assert_eq!(l(2024, 2, 10), Lunar { day: 1, month: 1, year: 2024, leap: false });
        assert_eq!(l(2025, 1, 29), Lunar { day: 1, month: 1, year: 2025, leap: false });
        assert_eq!(l(2025, 7, 25), Lunar { day: 1, month: 6, year: 2025, leap: true });
        assert_eq!(l(2026, 2, 17), Lunar { day: 1, month: 1, year: 2026, leap: false });
        assert_eq!(l(2026, 3, 3), Lunar { day: 15, month: 1, year: 2026, leap: false });
        assert_eq!(l(2027, 2, 6), Lunar { day: 1, month: 1, year: 2027, leap: false });
        assert_eq!(l(2028, 1, 26), Lunar { day: 1, month: 1, year: 2028, leap: false });
        assert_eq!(l(2026, 2, 17).short(), "1/1");
        assert_eq!(l(2026, 2, 17).long_vi(), "Mùng 1 tháng 1");
        assert_eq!(l(2025, 7, 25).long_vi(), "Mùng 1 tháng 6 (nhuận)");
    }
}
