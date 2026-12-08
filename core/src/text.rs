use chrono::NaiveDate;

pub fn norm_digits(s: &str) -> String {
    s.trim()
        .chars()
        .map(|c| match c {
            '٠'..='٩' => char::from_digit(c as u32 - '٠' as u32, 10).unwrap(),
            '۰'..='۹' => char::from_digit(c as u32 - '۰' as u32, 10).unwrap(),
            _ => c,
        })
        .collect()
}

pub fn parse_date(s: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(&norm_digits(s), "%Y-%m-%d").ok()
}

pub fn group_int(digits: &str) -> String {
    let n = digits.chars().count();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (n - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

// الكمية: حتى 3 أرقام عشرية بدون أصفار زائدة، مع فواصل الآلاف
pub fn fmt_qty(x: f64) -> String {
    let s = format!("{:.3}", x.abs());
    let (i, f) = s.split_once('.').unwrap();
    let f = f.trim_end_matches('0');
    let sign = if x < -0.0005 { "-" } else { "" };
    if f.is_empty() {
        format!("{}{}", sign, group_int(i))
    } else {
        format!("{}{}.{}", sign, group_int(i), f)
    }
}

// المبالغ: بنخفي ".00" (الصفرين) لو الرقم صحيح، ونفضّل الكسور لو موجودة
pub fn fmt_money(x: f64) -> String {
    let s = format!("{:.2}", x.abs());
    let (i, f) = s.split_once('.').unwrap();
    let sign = if x < -0.005 { "-" } else { "" };
    if f == "00" {
        format!("{}{}", sign, group_int(i))
    } else {
        format!("{}{}.{}", sign, group_int(i), f)
    }
}

// حقول الأرقام: مفيش حروف. 1 = أرقام صحيحة فقط (الأكواد)، 2 = تاريخ (أرقام و -)
pub fn digits_only(s: &str) -> String {
    norm_digits(s).chars().filter(|c| c.is_ascii_digit()).collect()
}

// يقبل الأرقام العربية، وفواصل الآلاف (1,000,000)، والفاصلة العشرية (. أو ٫)
pub fn parse_num(s: &str) -> Option<f64> {
    let t: String = norm_digits(s)
        .chars()
        .filter(|c| !matches!(c, ',' | '\u{066c}' | '\u{060c}'))
        .map(|c| if c == '\u{066b}' { '.' } else { c })
        .collect();
    t.parse::<f64>().ok().filter(|v| v.is_finite())
}
