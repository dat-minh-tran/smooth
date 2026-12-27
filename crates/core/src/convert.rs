//! Fast unit and currency conversions for Start search:
//! `100 usd`, `50 km sang dặm`, `30c sang f`, `180 cm to ft`, `5 lb ra kg`.
use crate::i18n::{decimal_comma, locale, Locale};
use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq)]
pub struct Answer {
    /// Formatted result shown as the title (e.g. "2 540 000 ₫" or "31,07 dặm").
    pub display: String,
    /// Clean copyable text (e.g. "2540000" or "31.07").
    pub copy: String,
    /// Subtitle showing the conversion expression.
    pub detail: String,
    pub is_currency: bool,
}

/// Default offline exchange rates relative to 1 USD (updated at runtime if live rates are fetched).
pub const DEFAULT_RATES: &[(&str, f64)] = &[
    ("USD", 1.0),
    ("VND", 25_400.0),
    ("EUR", 0.92),
    ("GBP", 0.79),
    ("JPY", 155.0),
    ("KRW", 1_430.0),
    ("CNY", 7.25),
    ("AUD", 1.56),
    ("CAD", 1.43),
    ("SGD", 1.35),
    ("THB", 34.2),
    ("TWD", 32.5),
    ("PLN", 4.05),
    ("CHF", 0.89),
    ("HKD", 7.78),
    ("MYR", 4.46),
];

pub fn default_rates() -> HashMap<String, f64> {
    DEFAULT_RATES.iter().map(|&(k, v)| (k.to_string(), v)).collect()
}

/// Parse `https://open.er-api.com/v6/latest/USD` JSON into USD-based rates.
pub fn parse_rates(json: &str) -> Option<HashMap<String, f64>> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let obj = v.get("rates")?.as_object()?;
    let mut out = HashMap::new();
    for (k, val) in obj {
        if let Some(n) = val.as_f64().filter(|n| n.is_finite() && *n > 0.0) {
            out.insert(k.to_uppercase(), n);
        }
    }
    (out.contains_key("VND") && out.contains_key("USD")).then_some(out)
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Length,
    Mass,
    Temp,
    Volume,
    Data,
    Speed,
}

struct Unit {
    kind: Kind,
    /// Factor to base unit (m, g, L, B, m/s); unused for Temp.
    factor: f64,
    en: &'static str,
    vi: &'static str,
    code: &'static str,
}

fn parse_unit(tok: &str) -> Option<Unit> {
    let t = tok.trim_matches(['.', ',', ';']).to_lowercase();
    let u = |kind, factor, code, en, vi| Unit { kind, factor, en, vi, code };
    Some(match t.as_str() {
        // Length (base: meter)
        "mm" | "milimet" | "milimét" => u(Kind::Length, 0.001, "mm", "mm", "mm"),
        "cm" | "centimet" | "xentimet" => u(Kind::Length, 0.01, "cm", "cm", "cm"),
        "m" | "met" | "mét" | "meter" | "meters" | "metre" => u(Kind::Length, 1.0, "m", "m", "m"),
        "km" | "kilomet" | "kilômét" | "kilometer" | "kilometers" => u(Kind::Length, 1000.0, "km", "km", "km"),
        "in" | "inch" | "inches" => u(Kind::Length, 0.0254, "in", "in", "inch"),
        "ft" | "foot" | "feet" => u(Kind::Length, 0.3048, "ft", "ft", "ft"),
        "yd" | "yard" | "yards" => u(Kind::Length, 0.9144, "yd", "yd", "yd"),
        "mi" | "mile" | "miles" | "dặm" | "dam" => u(Kind::Length, 1609.344, "mi", "mi", "dặm"),
        // Mass (base: gram)
        "mg" => u(Kind::Mass, 0.001, "mg", "mg", "mg"),
        "g" | "gram" | "grams" | "gam" => u(Kind::Mass, 1.0, "g", "g", "g"),
        "kg" | "kilo" | "kilogram" | "kilograms" | "cân" => u(Kind::Mass, 1000.0, "kg", "kg", "kg"),
        "t" | "ton" | "tons" | "tấn" | "tan" => u(Kind::Mass, 1_000_000.0, "t", "t", "tấn"),
        "oz" | "ounce" | "ounces" => u(Kind::Mass, 28.349523125, "oz", "oz", "oz"),
        "lb" | "lbs" | "pound" | "pounds" => u(Kind::Mass, 453.59237, "lb", "lb", "lb"),
        // Temperature
        "c" | "°c" | "celsius" | "doc" => u(Kind::Temp, 0.0, "c", "°C", "°C"),
        "f" | "°f" | "fahrenheit" | "dof" => u(Kind::Temp, 0.0, "f", "°F", "°F"),
        "k" | "kelvin" => u(Kind::Temp, 0.0, "k", "K", "K"),
        // Volume (base: liter)
        "ml" | "mililit" => u(Kind::Volume, 0.001, "ml", "ml", "ml"),
        "l" | "lit" | "lít" | "liter" | "liters" | "litre" => u(Kind::Volume, 1.0, "L", "L", "lít"),
        "gal" | "gallon" | "gallons" => u(Kind::Volume, 3.785411784, "gal", "gal", "gal"),
        // Data (base: byte, binary 1024)
        "b" | "byte" | "bytes" => u(Kind::Data, 1.0, "B", "B", "B"),
        "kb" => u(Kind::Data, 1024.0, "KB", "KB", "KB"),
        "mb" => u(Kind::Data, 1048576.0, "MB", "MB", "MB"),
        "gb" => u(Kind::Data, 1073741824.0, "GB", "GB", "GB"),
        "tb" => u(Kind::Data, 1099511627776.0, "TB", "TB", "TB"),
        // Speed (base: m/s)
        "m/s" | "mps" => u(Kind::Speed, 1.0, "m/s", "m/s", "m/s"),
        "km/h" | "kmh" | "kph" => u(Kind::Speed, 1.0 / 3.6, "km/h", "km/h", "km/h"),
        "mph" => u(Kind::Speed, 0.44704, "mph", "mph", "mph"),
        _ => return None,
    })
}

fn parse_currency(tok: &str) -> Option<&'static str> {
    let t = tok.trim_matches(['.', ',', ';']).to_lowercase();
    Some(match t.as_str() {
        "usd" | "$" | "đô" | "do" | "dollar" | "dollars" => "USD",
        "vnd" | "vnđ" | "đ" | "d" | "đồng" | "dong" => "VND",
        "eur" | "€" | "euro" => "EUR",
        "gbp" | "£" | "bảng" => "GBP",
        "jpy" | "¥" | "yên" | "yen" => "JPY",
        "krw" | "₩" | "won" => "KRW",
        "cny" | "rmb" | "tệ" | "ndt" => "CNY",
        "aud" => "AUD",
        "cad" => "CAD",
        "sgd" => "SGD",
        "thb" | "baht" => "THB",
        "twd" => "TWD",
        "pln" | "zł" | "zl" => "PLN",
        "chf" => "CHF",
        "hkd" => "HKD",
        "myr" => "MYR",
        _ => return None,
    })
}

fn currency_symbol(code: &str) -> &'static str {
    match code {
        "VND" => "₫",
        "USD" => "USD",
        "EUR" => "EUR",
        "GBP" => "GBP",
        "JPY" => "JPY",
        "KRW" => "KRW",
        "CNY" => "CNY",
        "PLN" => "zł",
        _ => "",
    }
}

fn default_currency_target(from: &str) -> &'static str {
    match locale() {
        Locale::Vi => {
            if from == "VND" {
                "USD"
            } else {
                "VND"
            }
        }
        Locale::Pl => {
            if from == "PLN" {
                "EUR"
            } else {
                "PLN"
            }
        }
        Locale::En => {
            if from == "USD" {
                "EUR"
            } else {
                "USD"
            }
        }
    }
}

fn split_num_unit(tok: &str) -> Option<(f64, String)> {
    let t = tok.trim();
    // Handle leading currency symbol like `$100` or `€50`
    if let Some(rest) = t.strip_prefix('$') {
        return parse_num(rest).map(|n| (n, "usd".into()));
    }
    if let Some(rest) = t.strip_prefix('€') {
        return parse_num(rest).map(|n| (n, "eur".into()));
    }
    if let Some(rest) = t.strip_prefix('£') {
        return parse_num(rest).map(|n| (n, "gbp".into()));
    }
    // Split leading number from attached suffix like `30c`, `50km`, `100usd`, `2.5kg`
    let mut split = 0;
    for (idx, c) in t.char_indices() {
        if c.is_ascii_digit() || matches!(c, '.' | ',' | '+' | '-') && (idx == 0 || split > 0) {
            split = idx + c.len_utf8();
        } else {
            break;
        }
    }
    if split == 0 {
        return None;
    }
    let num = parse_num(&t[..split])?;
    let suffix = t[split..].trim().to_string();
    Some((num, suffix))
}

fn parse_num(s: &str) -> Option<f64> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    // Support thousand separators like `1,000,000` or `1.000.000` and decimal commas `2,5`
    let clean = if s.matches('.').count() > 1 {
        s.replace('.', "")
    } else if s.matches(',').count() > 1 {
        s.replace(',', "")
    } else if let Some((_, tail)) = s.split_once(',') {
        if tail.len() == 3 && !s.contains('.') && s.len() > 4 {
            s.replace(',', "")
        } else {
            s.replace(',', ".")
        }
    } else {
        s.to_string()
    };
    clean.parse::<f64>().ok().filter(|v| v.is_finite())
}

fn format_num(v: f64, decimals: usize) -> (String, String) {
    let rounded = if decimals == 0 {
        format!("{:.0}", v)
    } else {
        let s = format!("{:.*}", decimals, v);
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    };
    let copy = rounded.clone();
    let (neg, body) = match rounded.strip_prefix('-') {
        Some(b) => ("-", b),
        None => ("", rounded.as_str()),
    };
    let (int_p, frac_p) = body.split_once('.').map_or((body, None), |(a, b)| (a, Some(b)));
    let mut grouped = String::new();
    for (i, ch) in int_p.chars().rev().enumerate() {
        if i > 0 && i % 3 == 0 {
            grouped.push(' ');
        }
        grouped.push(ch);
    }
    let int_fmt: String = grouped.chars().rev().collect();
    let display = match frac_p {
        Some(f) => format!("{neg}{int_fmt}{}{f}", if decimal_comma() { ',' } else { '.' }),
        None => format!("{neg}{int_fmt}"),
    };
    (display, copy)
}

fn is_joiner(s: &str) -> bool {
    matches!(s.to_lowercase().as_str(), "to" | "in" | "into" | "as" | "->" | "=" | "sang" | "ra" | "thành" | "thanh" | "đổi" | "doi" | "na")
}

/// Evaluate a unit or currency conversion query.
pub fn eval(query: &str, rates: &HashMap<String, f64>) -> Option<Answer> {
    let raw: Vec<&str> = query.split_whitespace().collect();
    if raw.is_empty() || raw.len() > 6 {
        return None;
    }
    // Strip optional leading verb ("đổi 100 usd sang vnd", "convert 50 km to mi")
    let toks = if raw.len() >= 2 && matches!(raw[0].to_lowercase().as_str(), "đổi" | "doi" | "chuyển" | "chuyen" | "convert") { &raw[1..] } else { &raw[..] };
    if toks.is_empty() {
        return None;
    }
    let (val, attached) = split_num_unit(toks[0])?;
    let (from_tok, rest_start) = if !attached.is_empty() {
        (attached, 1usize)
    } else if toks.len() >= 2 {
        // Handle "độ c" / "độ f"
        if matches!(toks[1].to_lowercase().as_str(), "độ" | "do") && toks.len() >= 3 {
            (format!("do{}", toks[2].to_lowercase()), 3)
        } else {
            (toks[1].to_string(), 2)
        }
    } else {
        return None;
    };
    let rest = &toks[rest_start..];
    let to_tok: Option<String> = match rest {
        [] => None,
        [j, a, b] if is_joiner(j) && matches!(a.to_lowercase().as_str(), "độ" | "do") => Some(format!("do{}", b.to_lowercase())),
        [j, u] if is_joiner(j) => Some((*u).to_string()),
        [a, b] if matches!(a.to_lowercase().as_str(), "độ" | "do") => Some(format!("do{}", b.to_lowercase())),
        [u] => Some((*u).to_string()),
        _ => return None,
    };

    // 1. Try currency conversion (works with explicit target OR shorthand `100 usd` -> VND)
    if let Some(from_c) = parse_currency(&from_tok) {
        let to_c = match to_tok.as_deref() {
            Some(t) => parse_currency(t)?,
            None => default_currency_target(from_c),
        };
        if from_c == to_c {
            return None;
        }
        let r_from = rates.get(from_c).copied()?;
        let r_to = rates.get(to_c).copied()?;
        let out = val / r_from * r_to;
        let dec = if matches!(to_c, "VND" | "JPY" | "KRW") && out.abs() >= 10.0 { 0 } else { 2 };
        let (num_s, copy) = format_num(out, dec);
        let sym = currency_symbol(to_c);
        let display = if sym.is_empty() { format!("{num_s} {to_c}") } else { format!("{num_s} {sym}") };
        let (in_s, _) = format_num(val, 2);
        let detail = format!("{in_s} {from_c} → {to_c}");
        return Some(Answer { display, copy, detail, is_currency: true });
    }

    // 2. Try physical unit conversion (requires explicit target unit, e.g. `50 km sang dặm`, `30c sang f`)
    let from_u = parse_unit(&from_tok)?;
    let to_u = parse_unit(to_tok.as_deref()?)?;
    if from_u.kind != to_u.kind || from_u.code == to_u.code {
        return None;
    }
    let out = if from_u.kind == Kind::Temp {
        let c = match from_u.code {
            "c" => val,
            "f" => (val - 32.0) * 5.0 / 9.0,
            "k" => val - 273.15,
            _ => return None,
        };
        match to_u.code {
            "c" => c,
            "f" => c * 9.0 / 5.0 + 32.0,
            "k" => c + 273.15,
            _ => return None,
        }
    } else {
        val * from_u.factor / to_u.factor
    };
    let dec = if out.abs() >= 1000.0 {
        1
    } else if out.abs() >= 1.0 {
        2
    } else {
        4
    };
    let (num_s, copy) = format_num(out, dec);
    let unit_label = |u: &Unit| if locale() == Locale::Vi { u.vi } else { u.en };
    let display = if to_u.kind == Kind::Temp && to_u.code != "k" { format!("{num_s}{}", unit_label(&to_u)) } else { format!("{num_s} {}", unit_label(&to_u)) };
    let (in_s, _) = format_num(val, 2);
    let detail = format!("{in_s} {} → {}", unit_label(&from_u), unit_label(&to_u));
    Some(Answer { display, copy, detail, is_currency: false })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{set, Locale};

    #[test]
    fn converts_units_and_currency() {
        let r = default_rates();
        set(Locale::Vi);
        let a = eval("100 usd", &r).unwrap();
        assert_eq!(a.display, "2 540 000 ₫");
        assert_eq!(a.copy, "2540000");
        assert!(a.is_currency);

        let a = eval("50 km sang dặm", &r).unwrap();
        assert_eq!(a.display, "31,07 dặm");
        assert!(!a.is_currency);

        let a = eval("30c sang f", &r).unwrap();
        assert_eq!(a.display, "86°F");

        let a = eval("100 f to c", &r).unwrap();
        assert_eq!(a.display, "37,78°C");

        let a = eval("2 gb ra mb", &r).unwrap();
        assert_eq!(a.display, "2 048 MB");

        let a = eval("$10", &r).unwrap();
        assert_eq!(a.display, "254 000 ₫");

        assert!(eval("50 km sang kg", &r).is_none());
        assert!(eval("hello world", &r).is_none());
        set(Locale::En);
    }
}
