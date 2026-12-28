//! Excel number-format rendering for worksheet cell text.
//!
//! Grammar pieces follow SpreadsheetML §18.8.30 as implemented by
//! `upstream-silurus/packages/core/src/excel-number-format.ts` (MIT,
//! Copyright (c) 2026 Yuki Yokotani) and the numeric section renderer in
//! silurus `packages/xlsx/src/number-format.ts`. Japanese era tokens
//! (`g`/`gg`/`ggg`, era-year `e`/`ee`) are skipped.

/// Format a numeric cell value with an Excel format code.
pub fn format_number(value: f64, format_code: &str, date1904: bool) -> String {
    if !value.is_finite() {
        return crate::text::format_general(value);
    }
    let code = format_code.trim();
    if code.is_empty() || code.eq_ignore_ascii_case("general") {
        return crate::text::format_general(value);
    }
    let sections = split_sections(code);
    let text_index = text_section_index(&sections);
    let numeric: Vec<&str> = sections
        .iter()
        .enumerate()
        .filter(|(i, _)| Some(*i) != text_index)
        .map(|(_, s)| s.as_str())
        .collect();
    if numeric.is_empty() {
        return crate::text::format_general(value);
    }

    let parsed: Vec<ParsedSection> = numeric.iter().map(|s| parse_section(s)).collect();
    let (section, use_magnitude) = match select_section(value, &parsed) {
        Some(sel) => sel,
        None => return "#".to_string(),
    };
    let serial = if use_magnitude { value.abs() } else { value };
    if is_general_section(&section.body) {
        return format_general_section(serial, &section.body);
    }
    if is_date_section(&section.body) {
        return format_datetime(serial, &section.body, date1904);
    }
    render_numeric(value, &section.body, use_magnitude)
}

/// Apply the text section of a format (`@`) to a text value.
pub fn format_text(text: &str, format_code: &str) -> String {
    let sections = split_sections(format_code);
    let Some(index) = text_section_index(&sections) else {
        return text.to_string();
    };
    let section = sections[index].as_str();
    if section.is_empty() {
        return String::new();
    }
    render_text_section(text, section)
}

/// Built-in `numFmtId` → format code when the workbook stores no custom code.
pub fn builtin_format_code(num_fmt_id: u32) -> Option<&'static str> {
    Some(match num_fmt_id {
        0 => "General",
        1 => "0",
        2 => "0.00",
        3 => "#,##0",
        4 => "#,##0.00",
        9 => "0%",
        10 => "0.00%",
        11 => "0.00E+00",
        12 => "# ?/?",
        13 => "# ??/??",
        14 => "yyyy/mm/dd",
        15 => "d-mmm-yy",
        16 => "d-mmm",
        17 => "mmm-yy",
        18 => "h:mm AM/PM",
        19 => "h:mm:ss AM/PM",
        20 => "h:mm",
        21 => "h:mm:ss",
        22 => "yyyy/mm/dd h:mm",
        37 => "#,##0 ;(#,##0)",
        38 => "#,##0 ;[Red](#,##0)",
        39 => "#,##0.00;(#,##0.00)",
        40 => "#,##0.00;[Red](#,##0.00)",
        45 => "mm:ss",
        46 => "[h]:mm:ss",
        47 => "mm:ss.0",
        48 => "##0.0E+0",
        49 => "@",
        _ => return None,
    })
}

/// Resolve the format code for a cell style.
pub fn resolve_format_code(num_fmt_id: u32, custom: Option<&str>) -> String {
    if let Some(code) = custom
        && !code.is_empty()
    {
        return code.to_string();
    }
    builtin_format_code(num_fmt_id)
        .unwrap_or("General")
        .to_string()
}

#[derive(Clone, Debug)]
struct ParsedSection {
    body: String,
    condition: Option<Condition>,
}

#[derive(Clone, Copy, Debug)]
struct Condition {
    op: Cmp,
    value: f64,
}

#[derive(Clone, Copy, Debug)]
enum Cmp {
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
    Ne,
}

fn split_sections(code: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let chars: Vec<char> = code.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        if ch == '"' {
            cur.push(ch);
            i += 1;
            while i < chars.len() && chars[i] != '"' {
                cur.push(chars[i]);
                i += 1;
            }
            if i < chars.len() {
                cur.push(chars[i]);
                i += 1;
            }
        } else if ch == '\\' || ch == '_' || ch == '*' {
            cur.push(ch);
            if i + 1 < chars.len() {
                cur.push(chars[i + 1]);
            }
            i += 2;
        } else if ch == '[' {
            cur.push(ch);
            i += 1;
            while i < chars.len() && chars[i] != ']' {
                cur.push(chars[i]);
                i += 1;
            }
            if i < chars.len() {
                cur.push(chars[i]);
                i += 1;
            }
        } else if ch == ';' {
            out.push(std::mem::take(&mut cur));
            i += 1;
        } else {
            cur.push(ch);
            i += 1;
        }
    }
    out.push(cur);
    out
}

fn text_section_index(sections: &[String]) -> Option<usize> {
    if sections.len() >= 4 {
        return Some(3);
    }
    let last = sections.last()?;
    if section_has_at(last) {
        Some(sections.len() - 1)
    } else {
        None
    }
}

fn section_has_at(section: &str) -> bool {
    let chars: Vec<char> = section.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '\\' | '_' | '*' => i += 2,
            '"' => {
                i += 1;
                while i < chars.len() && chars[i] != '"' {
                    i += 1;
                }
                i += 1;
            }
            '[' => {
                while i < chars.len() && chars[i] != ']' {
                    i += 1;
                }
                i += 1;
            }
            '@' => return true,
            _ => i += 1,
        }
    }
    false
}

fn parse_section(section: &str) -> ParsedSection {
    let mut body = String::new();
    let mut condition = None;
    let chars: Vec<char> = section.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        if ch == '"' {
            body.push(ch);
            i += 1;
            while i < chars.len() && chars[i] != '"' {
                body.push(chars[i]);
                i += 1;
            }
            if i < chars.len() {
                body.push(chars[i]);
                i += 1;
            }
        } else if ch == '\\' || ch == '_' || ch == '*' {
            body.push(ch);
            if i + 1 < chars.len() {
                body.push(chars[i + 1]);
            }
            i += 2;
        } else if ch == '[' {
            let start = i;
            i += 1;
            let mut inner = String::new();
            while i < chars.len() && chars[i] != ']' {
                inner.push(chars[i]);
                i += 1;
            }
            if i < chars.len() {
                i += 1;
            }
            if let Some(cond) = parse_condition(&inner) {
                condition = Some(cond);
            } else if is_color_token(&inner) {
                // Color sections are ignored for the display string.
            } else {
                body.push('[');
                body.push_str(&inner);
                body.push(']');
            }
            let _ = start;
        } else {
            body.push(ch);
            i += 1;
        }
    }
    ParsedSection { body, condition }
}

fn is_color_token(inner: &str) -> bool {
    let lower = inner.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "black" | "blue" | "cyan" | "green" | "magenta" | "red" | "white" | "yellow"
    ) || lower
        .strip_prefix("color")
        .is_some_and(|n| n.parse::<u32>().is_ok())
}

fn parse_condition(inner: &str) -> Option<Condition> {
    let inner = inner.trim();
    let (op, rest) = if let Some(rest) = inner.strip_prefix("<=") {
        (Cmp::Le, rest)
    } else if let Some(rest) = inner.strip_prefix(">=") {
        (Cmp::Ge, rest)
    } else if let Some(rest) = inner.strip_prefix("<>") {
        (Cmp::Ne, rest)
    } else if let Some(rest) = inner.strip_prefix('<') {
        (Cmp::Lt, rest)
    } else if let Some(rest) = inner.strip_prefix('>') {
        (Cmp::Gt, rest)
    } else {
        (Cmp::Eq, inner.strip_prefix('=')?)
    };
    let value = rest.trim().parse().ok()?;
    Some(Condition { op, value })
}

fn test_condition(cond: Condition, num: f64) -> bool {
    match cond.op {
        Cmp::Lt => num < cond.value,
        Cmp::Le => num <= cond.value,
        Cmp::Gt => num > cond.value,
        Cmp::Ge => num >= cond.value,
        Cmp::Eq => num == cond.value,
        Cmp::Ne => num != cond.value,
    }
}

fn select_section(value: f64, parsed: &[ParsedSection]) -> Option<(&ParsedSection, bool)> {
    if parsed.iter().any(|s| s.condition.is_some()) {
        for section in parsed {
            match section.condition {
                None => return Some((section, false)),
                Some(cond) if test_condition(cond, value) => {
                    return Some((section, value < 0.0));
                }
                Some(_) => {}
            }
        }
        return None;
    }
    if value > 0.0 {
        Some((&parsed[0], false))
    } else if value < 0.0 {
        if parsed.len() > 1 {
            Some((&parsed[1], true))
        } else {
            Some((&parsed[0], false))
        }
    } else {
        let index = if parsed.len() > 2 { 2 } else { 0 };
        Some((&parsed[index], false))
    }
}

fn is_general_section(body: &str) -> bool {
    body.to_ascii_lowercase().contains("general")
        && !body.chars().any(|c| matches!(c, '0' | '#' | '?'))
}

fn format_general_section(value: f64, body: &str) -> String {
    let mut prefix = String::new();
    let mut suffix = String::new();
    let mut seen = false;
    let chars: Vec<char> = body.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        if ch == '"' {
            i += 1;
            let mut lit = String::new();
            while i < chars.len() && chars[i] != '"' {
                lit.push(chars[i]);
                i += 1;
            }
            i += 1;
            if seen {
                suffix.push_str(&lit);
            } else {
                prefix.push_str(&lit);
            }
        } else if ch == '\\' {
            if let Some(esc) = chars.get(i + 1) {
                if seen {
                    suffix.push(*esc);
                } else {
                    prefix.push(*esc);
                }
            }
            i += 2;
        } else if i + 7 <= chars.len()
            && chars[i..i + 7]
                .iter()
                .collect::<String>()
                .eq_ignore_ascii_case("general")
        {
            seen = true;
            i += 7;
        } else {
            if seen {
                suffix.push(ch);
            } else {
                prefix.push(ch);
            }
            i += 1;
        }
    }
    format!("{prefix}{}{suffix}", crate::text::format_general(value))
}

fn is_date_section(body: &str) -> bool {
    let chars: Vec<char> = body.chars().collect();
    let mut i = 0;
    let mut after_placeholder = false;
    while i < chars.len() {
        match chars[i] {
            '\\' | '_' | '*' => i += 2,
            '"' => {
                i += 1;
                while i < chars.len() && chars[i] != '"' {
                    i += 1;
                }
                i += 1;
            }
            '[' => {
                let start = i + 1;
                while i < chars.len() && chars[i] != ']' {
                    i += 1;
                }
                let inner: String = chars[start..i.min(chars.len())].iter().collect();
                if inner
                    .chars()
                    .all(|c| matches!(c.to_ascii_lowercase(), 'h' | 'm' | 's'))
                    && !inner.is_empty()
                {
                    return true;
                }
                i += 1;
            }
            '0' | '#' | '?' => {
                after_placeholder = true;
                i += 1;
            }
            ch if matches!(ch.to_ascii_lowercase(), 'y' | 'm' | 'd' | 'h' | 's') => return true,
            'e' | 'E' => {
                let next = chars.get(i + 1).copied().unwrap_or('\0');
                if !after_placeholder && !matches!(next, '-' | '+' | '0' | '#' | '?') {
                    return true;
                }
                i += 1;
            }
            _ => i += 1,
        }
    }
    false
}

fn format_datetime(serial: f64, section: &str, date1904: bool) -> String {
    let (year, month, day, hour, minute, second, weekday) = serial_to_civil(serial, date1904);
    let has_ampm = section.to_ascii_uppercase().contains("AM/PM")
        || section.to_ascii_uppercase().contains("A/P");
    let mut result = String::new();
    let chars: Vec<char> = section.chars().collect();
    let mut i = 0;
    let mut prev_hour = false;
    while i < chars.len() {
        let ch = chars[i];
        if ch == '"' {
            i += 1;
            while i < chars.len() && chars[i] != '"' {
                result.push(chars[i]);
                i += 1;
            }
            i += 1;
            prev_hour = false;
        } else if ch == '[' {
            i += 1;
            let mut inner = String::new();
            while i < chars.len() && chars[i] != ']' {
                inner.push(chars[i]);
                i += 1;
            }
            i += 1;
            let lower = inner.to_ascii_lowercase();
            if !lower.is_empty() && lower.chars().all(|c| c == 'h') {
                let hours = (serial.abs() * 24.0).floor() as i64;
                result.push_str(&hours.to_string());
                prev_hour = true;
            } else if !lower.is_empty() && lower.chars().all(|c| c == 'm') {
                let mins = (serial.abs() * 24.0 * 60.0).floor() as i64;
                result.push_str(&mins.to_string());
                prev_hour = false;
            } else if !lower.is_empty() && lower.chars().all(|c| c == 's') {
                let secs = (serial.abs() * 86400.0).floor() as i64;
                result.push_str(&secs.to_string());
                prev_hour = false;
            }
        } else if ch == '_' || ch == '*' {
            i += 2;
        } else if ch == '\\' {
            if let Some(esc) = chars.get(i + 1) {
                result.push(*esc);
            }
            i += 2;
            prev_hour = false;
        } else if ch.eq_ignore_ascii_case(&'y') {
            let mut n = 0;
            while i < chars.len() && chars[i].eq_ignore_ascii_case(&'y') {
                n += 1;
                i += 1;
            }
            if n <= 2 {
                result.push_str(&format!("{:02}", year.rem_euclid(100)));
            } else {
                result.push_str(&format!("{year:04}"));
            }
            prev_hour = false;
        } else if ch.eq_ignore_ascii_case(&'m') {
            let mut n = 0;
            while i < chars.len() && chars[i].eq_ignore_ascii_case(&'m') {
                n += 1;
                i += 1;
            }
            let rest: String = chars[i..].iter().collect();
            let rest_stripped = strip_brackets(&rest);
            let minutes = prev_hour || rest_stripped.to_ascii_lowercase().starts_with(":s");
            if minutes {
                if n >= 2 {
                    result.push_str(&format!("{minute:02}"));
                } else {
                    result.push_str(&minute.to_string());
                }
            } else if n == 1 {
                result.push_str(&month.to_string());
            } else if n == 2 {
                result.push_str(&format!("{month:02}"));
            } else if n == 3 {
                result.push_str(short_month(month));
            } else {
                result.push_str(long_month(month));
            }
            prev_hour = false;
        } else if ch.eq_ignore_ascii_case(&'d') {
            let mut n = 0;
            while i < chars.len() && chars[i].eq_ignore_ascii_case(&'d') {
                n += 1;
                i += 1;
            }
            if n == 1 {
                result.push_str(&day.to_string());
            } else if n == 2 {
                result.push_str(&format!("{day:02}"));
            } else if n == 3 {
                result.push_str(short_weekday(weekday));
            } else {
                result.push_str(long_weekday(weekday));
            }
            prev_hour = false;
        } else if ch.eq_ignore_ascii_case(&'h') {
            let mut n = 0;
            while i < chars.len() && chars[i].eq_ignore_ascii_case(&'h') {
                n += 1;
                i += 1;
            }
            let h = if has_ampm {
                let h12 = hour % 12;
                if h12 == 0 { 12 } else { h12 }
            } else {
                hour
            };
            if n >= 2 {
                result.push_str(&format!("{h:02}"));
            } else {
                result.push_str(&h.to_string());
            }
            prev_hour = true;
        } else if ch.eq_ignore_ascii_case(&'s') {
            let mut n = 0;
            while i < chars.len() && chars[i].eq_ignore_ascii_case(&'s') {
                n += 1;
                i += 1;
            }
            if n >= 2 {
                result.push_str(&format!("{second:02}"));
            } else {
                result.push_str(&second.to_string());
            }
            prev_hour = false;
        } else if ch.eq_ignore_ascii_case(&'g') {
            // Japanese era skipped.
            while i < chars.len() && chars[i].eq_ignore_ascii_case(&'g') {
                i += 1;
            }
            prev_hour = false;
        } else if ch.eq_ignore_ascii_case(&'e') {
            // Era year skipped; emit Gregorian year.
            while i < chars.len() && chars[i].eq_ignore_ascii_case(&'e') {
                i += 1;
            }
            result.push_str(&format!("{year:04}"));
            prev_hour = false;
        } else if ch == 'A' || ch == 'a' {
            let rest: String = chars[i..].iter().collect::<String>().to_ascii_uppercase();
            if rest.starts_with("AM/PM") {
                result.push_str(if hour < 12 { "AM" } else { "PM" });
                i += 5;
            } else if rest.starts_with("A/P") {
                result.push_str(if hour < 12 { "A" } else { "P" });
                i += 3;
            } else {
                result.push(ch);
                i += 1;
            }
            prev_hour = false;
        } else {
            result.push(ch);
            i += 1;
            if !matches!(ch, ':' | '/' | '-' | '.' | ' ') {
                prev_hour = false;
            }
        }
    }
    result
}

fn strip_brackets(s: &str) -> String {
    let mut out = String::new();
    let mut skip = false;
    for ch in s.chars() {
        if ch == '[' {
            skip = true;
        } else if ch == ']' {
            skip = false;
        } else if !skip {
            out.push(ch);
        }
    }
    out
}

fn serial_to_civil(serial: f64, date1904: bool) -> (i32, u32, u32, u32, u32, u32, u32) {
    let mut days = serial.floor() as i64;
    let mut frac = serial - serial.floor();
    if frac < 0.0 {
        frac += 1.0;
        days -= 1;
    }
    let total_seconds = (frac * 86400.0).round() as i64;
    let hour = ((total_seconds / 3600) % 24) as u32;
    let minute = ((total_seconds / 60) % 60) as u32;
    let second = (total_seconds % 60) as u32;
    if !date1904 && days >= 60 {
        days -= 1;
    }
    let epoch = if date1904 {
        days_from_civil(1904, 1, 1)
    } else {
        days_from_civil(1899, 12, 31)
    };
    let (year, month, day) = civil_from_days(epoch + days);
    let weekday = weekday_sun0(year, month, day);
    (year, month, day, hour, minute, second, weekday)
}

/// Days since 1970-01-01 for a civil date (Howard Hinnant).
fn days_from_civil(year: i32, month: u32, day: u32) -> i64 {
    let mut y = i64::from(year);
    let m = i64::from(month);
    let d = i64::from(day);
    y -= i64::from(m <= 2);
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

fn civil_from_days(days: i64) -> (i32, u32, u32) {
    let z = days + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = mp + if mp < 10 { 3 } else { -9 };
    let year = y + i64::from(m <= 2);
    (year as i32, m as u32, d as u32)
}

fn weekday_sun0(year: i32, month: u32, day: u32) -> u32 {
    // Sakamoto: 0 = Sunday
    let t = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let mut y = year;
    if month < 3 {
        y -= 1;
    }
    ((y + y / 4 - y / 100 + y / 400 + t[(month - 1) as usize] + day as i32).rem_euclid(7)) as u32
}

fn short_month(month: u32) -> &'static str {
    match month {
        1 => "Jan",
        2 => "Feb",
        3 => "Mar",
        4 => "Apr",
        5 => "May",
        6 => "Jun",
        7 => "Jul",
        8 => "Aug",
        9 => "Sep",
        10 => "Oct",
        11 => "Nov",
        _ => "Dec",
    }
}

fn long_month(month: u32) -> &'static str {
    match month {
        1 => "January",
        2 => "February",
        3 => "March",
        4 => "April",
        5 => "May",
        6 => "June",
        7 => "July",
        8 => "August",
        9 => "September",
        10 => "October",
        11 => "November",
        _ => "December",
    }
}

fn short_weekday(wd: u32) -> &'static str {
    match wd {
        0 => "Sun",
        1 => "Mon",
        2 => "Tue",
        3 => "Wed",
        4 => "Thu",
        5 => "Fri",
        _ => "Sat",
    }
}

fn long_weekday(wd: u32) -> &'static str {
    match wd {
        0 => "Sunday",
        1 => "Monday",
        2 => "Tuesday",
        3 => "Wednesday",
        4 => "Thursday",
        5 => "Friday",
        _ => "Saturday",
    }
}

fn render_text_section(text: &str, section: &str) -> String {
    let mut out = String::new();
    let chars: Vec<char> = section.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '"' => {
                i += 1;
                while i < chars.len() && chars[i] != '"' {
                    out.push(chars[i]);
                    i += 1;
                }
                i += 1;
            }
            '\\' => {
                if let Some(esc) = chars.get(i + 1) {
                    out.push(*esc);
                }
                i += 2;
            }
            '[' => {
                while i < chars.len() && chars[i] != ']' {
                    i += 1;
                }
                i += 1;
            }
            '@' => {
                out.push_str(text);
                i += 1;
            }
            '_' => {
                out.push(' ');
                i += 2;
            }
            '*' => i += 2,
            ch => {
                out.push(ch);
                i += 1;
            }
        }
    }
    out
}

fn render_numeric(value: f64, body: &str, use_magnitude: bool) -> String {
    let lex = lex_section(body);
    let mut number = if use_magnitude { value.abs() } else { value };
    if lex.percent {
        number *= 100.0;
    }
    if lex.comma_scale > 0 {
        number /= 1000f64.powi(lex.comma_scale as i32);
    }
    let negative = number < 0.0;
    let sign = if negative { "-" } else { "" };
    let abs = number.abs();

    if let Some(frac) = &lex.fraction {
        return format_fraction(sign, abs, frac);
    }
    if let Some(exp) = &lex.exp {
        return format_scientific(sign, abs, &lex, exp);
    }

    let rounded = round_half_up(abs, lex.frac_spec.len());
    let (int_raw, frac_digits) = split_rounded(&rounded);
    let mut int_digits = int_raw.trim_start_matches('0').to_string();
    if int_digits.is_empty() && (lex.int_spec.contains('0') || lex.frac_spec.is_empty()) {
        int_digits = "0".to_string();
    }
    let int_text = fill_integer(&int_digits, &lex.int_spec, lex.grouping);
    let frac_text = fill_fraction(&frac_digits, &lex.frac_spec);
    format!("{sign}{}", assemble(&lex, &int_text, &frac_text, ""))
}

struct FractionSpec {
    whole: String,
    numer: String,
    denom: String,
    fixed_den: Option<u32>,
}

struct ExpSpec {
    plus: bool,
    width: usize,
}

struct Lexed {
    parts: Vec<Part>,
    int_spec: String,
    frac_spec: String,
    grouping: bool,
    percent: bool,
    comma_scale: usize,
    fraction: Option<FractionSpec>,
    exp: Option<ExpSpec>,
}

#[derive(Clone)]
enum Part {
    Lit(String),
    IntPh,
    FracPh,
    Dot,
    Percent,
    Exp,
}

fn lex_section(body: &str) -> Lexed {
    let chars: Vec<char> = body.chars().collect();
    let mut parts = Vec::new();
    let mut int_spec = String::new();
    let mut frac_spec = String::new();
    let mut grouping = false;
    let mut percent = false;
    let mut seen_dot = false;
    let mut seen_slash = false;
    let mut whole = String::new();
    let numer = String::new();
    let mut denom = String::new();
    let mut fixed_den = None;
    let mut after_slash_digits = String::new();
    let mut i = 0;
    let mut exp = None;
    while i < chars.len() {
        let ch = chars[i];
        if ch == '"' {
            i += 1;
            let mut lit = String::new();
            while i < chars.len() && chars[i] != '"' {
                lit.push(chars[i]);
                i += 1;
            }
            i += 1;
            parts.push(Part::Lit(lit));
        } else if ch == '\\' {
            if let Some(esc) = chars.get(i + 1) {
                parts.push(Part::Lit(esc.to_string()));
            }
            i += 2;
        } else if ch == '_' {
            parts.push(Part::Lit(" ".into()));
            i += 2;
        } else if ch == '*' {
            i += 2;
        } else if ch == '[' {
            i += 1;
            while i < chars.len() && chars[i] != ']' {
                i += 1;
            }
            i += 1;
        } else if matches!(ch, '0' | '#' | '?') {
            if seen_slash {
                denom.push(ch);
            } else if seen_dot {
                frac_spec.push(ch);
                parts.push(Part::FracPh);
            } else {
                int_spec.push(ch);
                whole.push(ch);
                parts.push(Part::IntPh);
            }
            i += 1;
        } else if ch == '.' && !seen_dot && !seen_slash {
            seen_dot = true;
            parts.push(Part::Dot);
            i += 1;
        } else if ch == '/' {
            seen_slash = true;
            i += 1;
            while i < chars.len() && chars[i].is_ascii_digit() {
                after_slash_digits.push(chars[i]);
                i += 1;
            }
            if !after_slash_digits.is_empty() {
                fixed_den = after_slash_digits.parse().ok();
            }
        } else if ch == ',' {
            grouping = true;
            i += 1;
            while i < chars.len() && chars[i] == ',' {
                // trailing commas after placeholders scale by 1000
                i += 1;
            }
        } else if ch == '%' {
            percent = true;
            parts.push(Part::Percent);
            i += 1;
        } else if (ch == 'E' || ch == 'e')
            && i + 1 < chars.len()
            && matches!(chars[i + 1], '+' | '-')
        {
            let plus = chars[i + 1] == '+';
            i += 2;
            let mut width = 0;
            while i < chars.len() && chars[i] == '0' {
                width += 1;
                i += 1;
            }
            exp = Some(ExpSpec {
                plus,
                width: width.max(1),
            });
            parts.push(Part::Exp);
        } else {
            parts.push(Part::Lit(ch.to_string()));
            i += 1;
        }
    }
    // Trailing commas after the last digit placeholder scale the value.
    let comma_scale = trailing_comma_scale(body);
    if seen_slash {
        // Integer placeholders before the space/slash belong to the whole part
        // when a space-separated fraction is present (`# ?/?`).
        let (whole_spec, numer_spec) = split_fraction_specs(&int_spec, body);
        let numer_fallback = if numer.is_empty() {
            int_spec.clone()
        } else {
            numer
        };
        return Lexed {
            parts,
            int_spec,
            frac_spec,
            grouping,
            percent,
            comma_scale,
            fraction: Some(FractionSpec {
                whole: whole_spec,
                numer: if numer_spec.is_empty() {
                    numer_fallback
                } else {
                    numer_spec
                },
                denom: if denom.is_empty() { "?".into() } else { denom },
                fixed_den,
            }),
            exp,
        };
    }
    let _ = (whole, numer);
    Lexed {
        parts,
        int_spec,
        frac_spec,
        grouping,
        percent,
        comma_scale,
        fraction: None,
        exp,
    }
}

fn trailing_comma_scale(body: &str) -> usize {
    let chars: Vec<char> = body.chars().collect();
    let mut i = chars.len();
    let mut scale = 0;
    while i > 0 {
        i -= 1;
        if chars[i] == ',' {
            scale += 1;
        } else {
            break;
        }
    }
    scale
}

fn split_fraction_specs(int_spec: &str, body: &str) -> (String, String) {
    // `# ?/?` → whole `#`, numerator `?`. `?/?` → no whole.
    if let Some(slash) = body.find('/') {
        let before = &body[..slash];
        if let Some(space) = before.rfind(' ') {
            let whole: String = before[..space]
                .chars()
                .filter(|c| matches!(c, '0' | '#' | '?'))
                .collect();
            let numer: String = before[space + 1..]
                .chars()
                .filter(|c| matches!(c, '0' | '#' | '?'))
                .collect();
            return (whole, numer);
        }
        let numer: String = before
            .chars()
            .filter(|c| matches!(c, '0' | '#' | '?'))
            .collect();
        return (String::new(), numer);
    }
    (String::new(), int_spec.to_string())
}

fn format_fraction(sign: &str, abs: f64, spec: &FractionSpec) -> String {
    let mut whole = abs.floor() as i64;
    let frac = abs - abs.floor();
    let max_den = if spec.denom.is_empty() {
        9
    } else {
        10u32.pow(spec.denom.len() as u32).saturating_sub(1).max(1)
    };
    let (mut numer, den) = if let Some(fixed) = spec.fixed_den {
        let n = (frac * f64::from(fixed)).round() as u32;
        (n, fixed)
    } else {
        approx_fraction(frac, max_den)
    };
    if !spec.whole.is_empty() && numer == den && den != 0 {
        whole += 1;
        numer = 0;
    }
    if spec.whole.is_empty() {
        let total = numer + (whole as u32) * den.max(1);
        return format!(
            "{sign}{}/{}",
            pad_num(total, &spec.numer),
            spec.fixed_den
                .map(|d| d.to_string())
                .unwrap_or_else(|| pad_den(den, &spec.denom))
        );
    }
    if numer == 0 {
        format!("{sign}{whole}")
    } else {
        format!(
            "{sign}{whole} {}/{}",
            pad_num(numer, &spec.numer),
            spec.fixed_den
                .map(|d| d.to_string())
                .unwrap_or_else(|| pad_den(den, &spec.denom))
        )
    }
}

fn pad_num(n: u32, spec: &str) -> String {
    let mut s = n.to_string();
    let pad = if spec.contains('0') { '0' } else { ' ' };
    while s.len() < spec.len() {
        s.insert(0, pad);
    }
    s
}

fn pad_den(n: u32, spec: &str) -> String {
    let mut s = n.to_string();
    let pad = if spec.contains('0') { '0' } else { ' ' };
    while s.len() < spec.len() {
        s.push(pad);
    }
    s
}

fn approx_fraction(frac: f64, max_den: u32) -> (u32, u32) {
    if frac <= 1e-12 {
        return (0, 1);
    }
    let mut best_n = 0u32;
    let mut best_d = 1u32;
    let mut best_err = frac;
    for d in 1..=max_den.max(1) {
        let n = (frac * f64::from(d)).round() as u32;
        let err = (frac - f64::from(n) / f64::from(d)).abs();
        if err < best_err {
            best_err = err;
            best_n = n;
            best_d = d;
        }
        if err < 1e-12 {
            break;
        }
    }
    (best_n, best_d)
}

fn format_scientific(sign: &str, abs: f64, lex: &Lexed, exp: &ExpSpec) -> String {
    let int_places = lex.int_spec.len().max(1);
    let dec = lex.frac_spec.len();
    let (mantissa, exponent) = if abs == 0.0 {
        (0.0, 0)
    } else {
        let mut e = abs.log10().floor() as i32;
        e = e.div_euclid(int_places as i32) * int_places as i32;
        let mut m = abs / 10f64.powi(e);
        if round_half_up(m, dec).parse::<f64>().unwrap_or(m) >= 10f64.powi(int_places as i32) {
            e += int_places as i32;
            m = abs / 10f64.powi(e);
        }
        (m, e)
    };
    let mant = round_half_up(mantissa, dec);
    let (m_int, m_frac) = split_rounded(&mant);
    let int_text = fill_integer(m_int.trim_start_matches('0'), &lex.int_spec, false);
    let int_text = if int_text.is_empty() {
        "0".to_string()
    } else {
        int_text
    };
    let frac_text = fill_fraction(&m_frac, &lex.frac_spec);
    let exp_sign = if exponent < 0 {
        "-"
    } else if exp.plus {
        "+"
    } else {
        ""
    };
    let exp_text = format!(
        "E{exp_sign}{:0width$}",
        exponent.unsigned_abs(),
        width = exp.width
    );
    format!("{sign}{}", assemble(lex, &int_text, &frac_text, &exp_text))
}

fn round_half_up(value: f64, decimals: usize) -> String {
    let factor = 10f64.powi(decimals as i32);
    let rounded = (value * factor + 0.5).floor() / factor;
    if decimals == 0 {
        format!("{:.0}", rounded)
    } else {
        format!("{rounded:.decimals$}")
    }
}

fn split_rounded(rounded: &str) -> (String, String) {
    match rounded.split_once('.') {
        Some((i, f)) => (i.to_string(), f.to_string()),
        None => (rounded.to_string(), String::new()),
    }
}

fn fill_integer(digits: &str, spec: &str, grouping: bool) -> String {
    if spec.is_empty() {
        return digits.to_string();
    }
    let mut chars: Vec<char> = digits.chars().collect();
    let mut out = Vec::new();
    for (i, ph) in spec.chars().rev().enumerate() {
        if let Some(d) = chars.pop() {
            out.push(d);
        } else if ph == '0' {
            out.push('0');
        } else if ph == '?' {
            out.push(' ');
        }
        let _ = i;
    }
    while let Some(d) = chars.pop() {
        out.push(d);
    }
    out.reverse();
    let mut text: String = out.into_iter().collect();
    if grouping {
        text = group_thousands(&text);
    }
    text
}

fn group_thousands(digits: &str) -> String {
    let trimmed = digits.trim();
    let (sign, rest) = if let Some(rest) = trimmed.strip_prefix('-') {
        ("-", rest)
    } else {
        ("", trimmed)
    };
    let chars: Vec<char> = rest.chars().filter(|c| c.is_ascii_digit()).collect();
    if chars.is_empty() {
        return digits.to_string();
    }
    let mut out = String::new();
    for (i, ch) in chars.iter().enumerate() {
        if i > 0 && (chars.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(*ch);
    }
    format!("{sign}{out}")
}

fn fill_fraction(digits: &str, spec: &str) -> String {
    let mut out = String::new();
    let chars: Vec<char> = digits.chars().collect();
    for (i, ph) in spec.chars().enumerate() {
        if let Some(d) = chars.get(i) {
            out.push(*d);
        } else if ph == '0' {
            out.push('0');
        } else if ph == '?' {
            out.push(' ');
        }
    }
    out
}

fn assemble(lex: &Lexed, int_text: &str, frac_text: &str, exp_text: &str) -> String {
    let int_chars: Vec<char> = int_text.chars().collect();
    let int_ph: Vec<usize> = lex
        .parts
        .iter()
        .enumerate()
        .filter(|(_, p)| matches!(p, Part::IntPh))
        .map(|(i, _)| i)
        .collect();
    let frac_ph: Vec<usize> = lex
        .parts
        .iter()
        .enumerate()
        .filter(|(_, p)| matches!(p, Part::FracPh))
        .map(|(i, _)| i)
        .collect();
    let mut int_assign = vec![String::new(); lex.parts.len()];
    let mut ci = int_chars.len() as isize - 1;
    for (k, idx) in int_ph.iter().enumerate().rev() {
        if k == 0 {
            let mut s = String::new();
            while ci >= 0 {
                s.insert(0, int_chars[ci as usize]);
                ci -= 1;
            }
            int_assign[*idx] = s;
        } else if ci >= 0 {
            int_assign[*idx] = int_chars[ci as usize].to_string();
            ci -= 1;
        }
    }
    let frac_chars: Vec<char> = frac_text.chars().collect();
    let mut out = String::new();
    let mut frac_i = 0;
    for (idx, part) in lex.parts.iter().enumerate() {
        match part {
            Part::Lit(t) => out.push_str(t),
            Part::IntPh => out.push_str(&int_assign[idx]),
            Part::FracPh => {
                if let Some(ch) = frac_chars.get(frac_i) {
                    out.push(*ch);
                }
                frac_i += 1;
                let _ = frac_ph;
            }
            Part::Dot => {
                if !frac_text.is_empty() {
                    out.push('.');
                }
            }
            Part::Percent => out.push('%'),
            Part::Exp => out.push_str(exp_text),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn general_keeps_simple_decimals() {
        assert_eq!(format_number(12.5, "General", false), "12.5");
    }

    #[test]
    fn fixed_zero_and_two_decimals() {
        assert_eq!(format_number(12.3, "0", false), "12");
        assert_eq!(format_number(12.3, "0.00", false), "12.30");
    }

    #[test]
    fn thousands_separators() {
        assert_eq!(format_number(1234.0, "#,##0", false), "1,234");
        assert_eq!(format_number(1234.5, "#,##0.00", false), "1,234.50");
    }

    #[test]
    fn percent_scales_by_hundred() {
        assert_eq!(format_number(0.25, "0%", false), "25%");
        assert_eq!(format_number(0.256, "0.00%", false), "25.60%");
    }

    #[test]
    fn scientific_notation() {
        assert_eq!(format_number(1234.0, "0.00E+00", false), "1.23E+03");
    }

    #[test]
    fn fraction_approx() {
        let text = format_number(1.5, "# ?/?", false);
        assert!(text.contains("1/2") || text.contains("1 /"), "{text}");
    }

    #[test]
    fn date_serial_yyyy_mm_dd() {
        // 2024-01-15 is Excel serial 45306 in the 1900 date system.
        assert_eq!(format_number(45306.0, "yyyy/mm/dd", false), "2024/01/15");
        assert_eq!(format_number(45306.0, "yyyy-mm-dd", false), "2024-01-15");
    }

    #[test]
    fn time_hh_mm_ss() {
        assert_eq!(format_number(0.5, "hh:mm:ss", false), "12:00:00");
    }

    #[test]
    fn negative_section_uses_magnitude() {
        assert_eq!(format_number(-5.0, "#,##0;(#,##0)", false), "(5)");
        assert_eq!(format_number(5.0, "#,##0;(#,##0)", false), "5");
    }

    #[test]
    fn quoted_literal_and_escape() {
        assert_eq!(format_number(12.0, "0\" kg\"", false), "12 kg");
        assert_eq!(format_number(12.0, "0\\%", false), "12%");
    }

    #[test]
    fn text_section_at_placeholder() {
        assert_eq!(format_text("Widget", "0;0;0;\"ID \"@"), "ID Widget");
        assert_eq!(format_text("Hello", "@"), "Hello");
    }

    #[test]
    fn color_section_ignored_in_text() {
        assert_eq!(format_number(12.3, "[Red]0.00", false), "12.30");
    }

    #[test]
    fn condition_section_basic() {
        assert_eq!(format_number(150.0, "[>100]0;0.00", false), "150");
        assert_eq!(format_number(50.0, "[>100]0;0.00", false), "50.00");
    }

    #[test]
    fn builtin_ids_resolve() {
        assert_eq!(resolve_format_code(4, None), "#,##0.00");
        assert_eq!(resolve_format_code(164, Some("0.000")), "0.000");
    }

    #[test]
    fn japanese_era_tokens_are_skipped() {
        let text = format_number(45306.0, "ggge\"年\"m\"月\"d\"日\"", false);
        assert!(!text.contains('令'), "{text}");
        assert!(text.contains('年') && text.contains("2024"), "{text}");
    }
}
