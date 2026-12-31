//! Evaluate worksheet formulas when the cached `<v>` is missing or empty.
//!
//! Library-generated workbooks (openpyxl and similar) often omit cached
//! results. Layout asks this engine for those cells only; cells that already
//! carry a cached value keep it. TODAY/NOW read the system clock and are
//! therefore volatile.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::time::{SystemTime, UNIX_EPOCH};

use xlsx_model::{Cell, CellValue, SharedString, Worksheet};

use crate::numfmt::format_number;

/// Computed result for a formula cell whose cache was empty.
#[derive(Clone, Debug, PartialEq)]
pub enum FormulaValue {
    Empty,
    Number(f64),
    Text(String),
    Bool(bool),
    Error(String),
}

impl FormulaValue {
    pub fn error(code: &str) -> Self {
        FormulaValue::Error(code.to_string())
    }

    fn is_error(&self) -> bool {
        matches!(self, FormulaValue::Error(_))
    }
}

/// Values filled in for formula cells that had no usable cache.
#[derive(Clone, Debug, Default)]
pub struct FormulaCache {
    pub values: BTreeMap<(u32, u32), FormulaValue>,
    pub notes: Vec<String>,
}

impl FormulaCache {
    pub fn get(&self, row: u32, col: u32) -> Option<&FormulaValue> {
        self.values.get(&(row, col))
    }
}

/// Evaluate every formula on `ws` whose cached value is missing or empty.
///
/// `others` supplies sibling sheets for `Sheet1!A1` references. Shared-formula
/// followers are evaluated from the expanded `Cell::formula` text the parser
/// already stores.
pub fn evaluate_missing(
    ws: &Worksheet,
    others: &[&Worksheet],
    shared: &[SharedString],
) -> FormulaCache {
    let mut engine = Engine::new(ws, others, shared);
    engine.run();
    FormulaCache {
        values: engine
            .cache
            .into_iter()
            .filter_map(|((sheet, row, col), value)| {
                if sheet == ws.name {
                    Some(((row, col), value))
                } else {
                    None
                }
            })
            .collect(),
        notes: engine.notes,
    }
}

/// Evaluate a single formula against `ws` (unit tests and ad-hoc checks).
pub fn evaluate_formula(
    formula: &str,
    ws: &Worksheet,
    others: &[&Worksheet],
    shared: &[SharedString],
    row: u32,
    col: u32,
) -> FormulaValue {
    let mut engine = Engine::new(ws, others, shared);
    engine.eval_formula_at(formula, &ws.name, row, col)
}

struct Engine<'a> {
    current: &'a Worksheet,
    others: &'a [&'a Worksheet],
    shared: &'a [SharedString],
    date1904: bool,
    cache: BTreeMap<(String, u32, u32), FormulaValue>,
    visiting: BTreeSet<(String, u32, u32)>,
    notes: Vec<String>,
    cycles: BTreeSet<(String, u32, u32)>,
    /// Stored cells by (sheet, row, col). Looking a cell up by scanning
    /// every row made a range like SUM(A1:A1048576) quadratic in the
    /// sheet's row count and froze the preview.
    cells: HashMap<(String, u32, u32), &'a Cell>,
    /// Last stored row/col per sheet, to clamp range materialisation:
    /// cells past the stored extent are empty by definition.
    extent: HashMap<String, (u32, u32)>,
}

impl<'a> Engine<'a> {
    fn new(
        current: &'a Worksheet,
        others: &'a [&'a Worksheet],
        shared: &'a [SharedString],
    ) -> Self {
        let mut cells = HashMap::new();
        let mut extent: HashMap<String, (u32, u32)> = HashMap::new();
        for ws in std::iter::once(current).chain(others.iter().copied()) {
            let key = ws.name.to_ascii_lowercase();
            let entry = extent.entry(key.clone()).or_insert((0, 0));
            for row in &ws.rows {
                for cell in &row.cells {
                    entry.0 = entry.0.max(cell.row);
                    entry.1 = entry.1.max(cell.col);
                    cells.insert((key.clone(), cell.row, cell.col), cell);
                }
            }
        }
        Self {
            current,
            others,
            shared,
            date1904: current.date1904,
            cache: BTreeMap::new(),
            visiting: BTreeSet::new(),
            notes: Vec::new(),
            cycles: BTreeSet::new(),
            cells,
            extent,
        }
    }

    fn run(&mut self) {
        // Only the shown sheet's formulas are jobs; sibling formulas are
        // evaluated on demand through cell_value when referenced.
        // Dependencies recurse, so one pass settles forward references.
        let mut jobs: Vec<(String, u32, u32, String)> = Vec::new();
        self.collect_jobs(self.current, &mut jobs);
        for (sheet, row, col, formula) in &jobs {
            self.eval_formula_at(formula, sheet, *row, *col);
        }
        if !self.cycles.is_empty() {
            for key in self.cycles.clone() {
                self.cache.insert(key.clone(), FormulaValue::Number(0.0));
                self.notes.push(format!(
                    "cycle at {}!{}{} -> 0",
                    key.0,
                    col_letters(key.2),
                    key.1
                ));
            }
        }
    }

    fn collect_jobs(&self, ws: &Worksheet, jobs: &mut Vec<(String, u32, u32, String)>) {
        for row in &ws.rows {
            for cell in &row.cells {
                if needs_eval(cell)
                    && let Some(formula) = cell.formula.as_deref()
                {
                    jobs.push((ws.name.clone(), cell.row, cell.col, formula.to_string()));
                }
            }
        }
    }

    fn sheet_by_name(&self, name: &str) -> Option<&'a Worksheet> {
        if self.current.name.eq_ignore_ascii_case(name) {
            return Some(self.current);
        }
        self.others
            .iter()
            .copied()
            .find(|s| s.name.eq_ignore_ascii_case(name))
    }

    fn eval_formula_at(&mut self, formula: &str, sheet: &str, row: u32, col: u32) -> FormulaValue {
        let key = (sheet.to_string(), row, col);
        if let Some(value) = self.cache.get(&key) {
            return value.clone();
        }
        if !self.visiting.insert(key.clone()) {
            self.cycles.insert(key.clone());
            return FormulaValue::Number(0.0);
        }
        let value = match parse_formula(formula) {
            Ok(expr) => self.eval_expr(&expr, sheet, row, col),
            Err(_) => FormulaValue::error("#VALUE!"),
        };
        self.visiting.remove(&key);
        self.cache.insert(key, value.clone());
        value
    }

    fn cell_value(&mut self, sheet: &str, row: u32, col: u32) -> FormulaValue {
        let Some(ws) = self.sheet_by_name(sheet) else {
            return FormulaValue::error("#REF!");
        };
        if row == 0 || col == 0 || row > 1_048_576 || col > 16_384 {
            return FormulaValue::error("#REF!");
        }
        let _ = ws;
        let Some(cell) = self
            .cells
            .get(&(sheet.to_ascii_lowercase(), row, col))
            .copied()
        else {
            return FormulaValue::Empty;
        };
        if needs_eval(cell)
            && let Some(formula) = cell.formula.as_deref()
        {
            return self.eval_formula_at(formula, sheet, row, col);
        }
        cell_to_value(cell, self.shared)
    }

    fn eval_expr(&mut self, expr: &Expr, sheet: &str, row: u32, col: u32) -> FormulaValue {
        match expr {
            Expr::Number(n) => FormulaValue::Number(*n),
            Expr::Text(s) => FormulaValue::Text(s.clone()),
            Expr::Bool(b) => FormulaValue::Bool(*b),
            Expr::Error(e) => FormulaValue::Error(e.clone()),
            Expr::Name(name) => match name.to_ascii_uppercase().as_str() {
                "TRUE" => FormulaValue::Bool(true),
                "FALSE" => FormulaValue::Bool(false),
                _ => FormulaValue::error("#NAME?"),
            },
            Expr::Ref(r) => {
                let target = r.sheet.as_deref().unwrap_or(sheet);
                self.cell_value(target, r.row, r.col)
            }
            Expr::Range(_) => FormulaValue::error("#VALUE!"),
            Expr::Array(rows) => rows
                .first()
                .and_then(|r| r.first())
                .map(|e| self.eval_expr(e, sheet, row, col))
                .unwrap_or(FormulaValue::Empty),
            Expr::Unary { op, expr } => {
                let v = self.eval_expr(expr, sheet, row, col);
                if v.is_error() {
                    return v;
                }
                match op {
                    UnaryOp::Neg => match to_number(&v) {
                        Ok(n) => FormulaValue::Number(-n),
                        Err(e) => e,
                    },
                    UnaryOp::Pos => match to_number(&v) {
                        Ok(n) => FormulaValue::Number(n),
                        Err(e) => e,
                    },
                    UnaryOp::Percent => match to_number(&v) {
                        Ok(n) => FormulaValue::Number(n / 100.0),
                        Err(e) => e,
                    },
                }
            }
            Expr::Binary { op, left, right } => self.eval_binary(*op, left, right, sheet, row, col),
            Expr::Call { name, args } => self.eval_call(name, args, sheet, row, col),
        }
    }

    fn eval_binary(
        &mut self,
        op: BinOp,
        left: &Expr,
        right: &Expr,
        sheet: &str,
        row: u32,
        col: u32,
    ) -> FormulaValue {
        let lv = self.eval_expr(left, sheet, row, col);
        if lv.is_error() {
            return lv;
        }
        let rv = self.eval_expr(right, sheet, row, col);
        if rv.is_error() {
            return rv;
        }
        match op {
            BinOp::Concat => FormulaValue::Text(format!("{}{}", to_text(&lv), to_text(&rv))),
            BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                compare(op, &lv, &rv)
            }
            _ => {
                let a = match to_number(&lv) {
                    Ok(n) => n,
                    Err(e) => return e,
                };
                let b = match to_number(&rv) {
                    Ok(n) => n,
                    Err(e) => return e,
                };
                match op {
                    BinOp::Add => FormulaValue::Number(a + b),
                    BinOp::Sub => FormulaValue::Number(a - b),
                    BinOp::Mul => FormulaValue::Number(a * b),
                    BinOp::Div => {
                        if b == 0.0 {
                            FormulaValue::error("#DIV/0!")
                        } else {
                            FormulaValue::Number(a / b)
                        }
                    }
                    BinOp::Pow => FormulaValue::Number(a.powf(b)),
                    _ => FormulaValue::error("#VALUE!"),
                }
            }
        }
    }

    fn eval_call(
        &mut self,
        name: &str,
        args: &[Expr],
        sheet: &str,
        row: u32,
        col: u32,
    ) -> FormulaValue {
        let mut fname = name.to_ascii_uppercase();
        if let Some(rest) = fname.strip_prefix("_XLFN.") {
            fname = rest.to_string();
        }
        match fname.as_str() {
            "TRUE" => FormulaValue::Bool(true),
            "FALSE" => FormulaValue::Bool(false),
            "IF" => self.fn_if(args, sheet, row, col),
            "IFERROR" => self.fn_iferror(args, sheet, row, col),
            "AND" => self.fn_and_or(args, sheet, row, col, true),
            "OR" => self.fn_and_or(args, sheet, row, col, false),
            "NOT" => {
                let Some(arg) = args.first() else {
                    return FormulaValue::error("#VALUE!");
                };
                match to_bool(&self.eval_expr(arg, sheet, row, col)) {
                    Ok(b) => FormulaValue::Bool(!b),
                    Err(e) => e,
                }
            }
            "SUM" | "AVERAGE" | "MIN" | "MAX" | "COUNT" | "COUNTA" => {
                self.fn_agg(&fname, args, sheet, row, col)
            }
            "COUNTIF" | "SUMIF" | "AVERAGEIF" => self.fn_ifs(&fname, args, sheet, row, col),
            "COUNTIFS" | "SUMIFS" | "AVERAGEIFS" | "MAXIFS" | "MINIFS" => {
                self.fn_ifs_multi(&fname, args, sheet, row, col)
            }
            "IFS" => self.fn_ifs_chain(args, sheet, row, col),
            "VLOOKUP" => self.fn_vlookup(args, sheet, row, col, false),
            "HLOOKUP" => self.fn_vlookup(args, sheet, row, col, true),
            "INDEX" => self.fn_index(args, sheet, row, col),
            "MATCH" => self.fn_match(args, sheet, row, col),
            "ROUND" | "ROUNDUP" | "ROUNDDOWN" => self.fn_round(&fname, args, sheet, row, col),
            "ABS" | "INT" | "SQRT" => self.fn_unary_num(&fname, args, sheet, row, col),
            "MOD" | "POWER" => self.fn_binary_num(&fname, args, sheet, row, col),
            "CONCAT" => {
                let mut out = String::new();
                for arg in args {
                    for v in self.flatten_arg(arg, sheet, row, col) {
                        if v.is_error() {
                            return v;
                        }
                        out.push_str(&to_text(&v));
                    }
                }
                FormulaValue::Text(out)
            }
            "TEXT" => {
                if args.len() < 2 {
                    return FormulaValue::error("#VALUE!");
                }
                let v = self.eval_expr(&args[0], sheet, row, col);
                if v.is_error() {
                    return v;
                }
                let fmt = self.eval_expr(&args[1], sheet, row, col);
                if fmt.is_error() {
                    return fmt;
                }
                match to_number(&v) {
                    Ok(n) => FormulaValue::Text(format_number(n, &to_text(&fmt), self.date1904)),
                    Err(_) => FormulaValue::Text(to_text(&v)),
                }
            }
            "LEFT" | "RIGHT" | "MID" => self.fn_text_slice(&fname, args, sheet, row, col),
            "LEN" => {
                let Some(arg) = args.first() else {
                    return FormulaValue::error("#VALUE!");
                };
                let v = self.eval_expr(arg, sheet, row, col);
                if v.is_error() {
                    return v;
                }
                FormulaValue::Number(to_text(&v).chars().count() as f64)
            }
            "UPPER" | "LOWER" | "TRIM" => {
                let Some(arg) = args.first() else {
                    return FormulaValue::error("#VALUE!");
                };
                let v = self.eval_expr(arg, sheet, row, col);
                if v.is_error() {
                    return v;
                }
                let text = to_text(&v);
                FormulaValue::Text(match fname.as_str() {
                    "UPPER" => text.to_uppercase(),
                    "LOWER" => text.to_lowercase(),
                    _ => text.split_whitespace().collect::<Vec<_>>().join(" "),
                })
            }
            "TODAY" => FormulaValue::Number(excel_now(self.date1904).floor()),
            "NOW" => FormulaValue::Number(excel_now(self.date1904)),
            "DATE" => self.fn_date(args, sheet, row, col),
            "YEAR" | "MONTH" | "DAY" => self.fn_ymd(&fname, args, sheet, row, col),
            "ISBLANK" | "ISNUMBER" | "ISTEXT" => {
                let Some(arg) = args.first() else {
                    return FormulaValue::error("#VALUE!");
                };
                let v = self.eval_expr(arg, sheet, row, col);
                FormulaValue::Bool(match fname.as_str() {
                    "ISBLANK" => matches!(v, FormulaValue::Empty),
                    "ISNUMBER" => matches!(v, FormulaValue::Number(_)),
                    _ => matches!(v, FormulaValue::Text(_)),
                })
            }
            _ => FormulaValue::error("#NAME?"),
        }
    }

    fn fn_if(&mut self, args: &[Expr], sheet: &str, row: u32, col: u32) -> FormulaValue {
        if args.len() < 2 {
            return FormulaValue::error("#VALUE!");
        }
        let cond = self.eval_expr(&args[0], sheet, row, col);
        match to_bool(&cond) {
            Ok(true) => self.eval_expr(&args[1], sheet, row, col),
            Ok(false) => args
                .get(2)
                .map(|e| self.eval_expr(e, sheet, row, col))
                .unwrap_or(FormulaValue::Bool(false)),
            Err(e) => e,
        }
    }

    fn fn_iferror(&mut self, args: &[Expr], sheet: &str, row: u32, col: u32) -> FormulaValue {
        if args.len() < 2 {
            return FormulaValue::error("#VALUE!");
        }
        let v = self.eval_expr(&args[0], sheet, row, col);
        if v.is_error() {
            self.eval_expr(&args[1], sheet, row, col)
        } else {
            v
        }
    }

    fn fn_and_or(
        &mut self,
        args: &[Expr],
        sheet: &str,
        row: u32,
        col: u32,
        is_and: bool,
    ) -> FormulaValue {
        if args.is_empty() {
            return FormulaValue::error("#VALUE!");
        }
        let mut seen = false;
        for arg in args {
            for v in self.flatten_arg(arg, sheet, row, col) {
                if v.is_error() {
                    return v;
                }
                if matches!(v, FormulaValue::Empty) {
                    continue;
                }
                match to_bool(&v) {
                    Ok(b) => {
                        seen = true;
                        if is_and && !b {
                            return FormulaValue::Bool(false);
                        }
                        if !is_and && b {
                            return FormulaValue::Bool(true);
                        }
                    }
                    Err(e) => return e,
                }
            }
        }
        if !seen {
            FormulaValue::error("#VALUE!")
        } else {
            FormulaValue::Bool(is_and)
        }
    }

    fn fn_agg(
        &mut self,
        name: &str,
        args: &[Expr],
        sheet: &str,
        row: u32,
        col: u32,
    ) -> FormulaValue {
        let mut nums = Vec::new();
        let mut count_a = 0usize;
        for arg in args {
            for v in self.flatten_arg(arg, sheet, row, col) {
                if v.is_error() {
                    return v;
                }
                match &v {
                    FormulaValue::Empty => {}
                    FormulaValue::Number(n) => {
                        nums.push(*n);
                        count_a += 1;
                    }
                    FormulaValue::Bool(_) | FormulaValue::Text(_) => {
                        count_a += 1;
                        if name == "COUNT" {
                            if let Ok(n) = to_number(&v)
                                && matches!(v, FormulaValue::Bool(_))
                            {
                                nums.push(n);
                            }
                        } else if name != "COUNTA"
                            && let Ok(n) = to_number(&v)
                        {
                            nums.push(n);
                        }
                    }
                    FormulaValue::Error(_) => {}
                }
            }
        }
        match name {
            "COUNTA" => FormulaValue::Number(count_a as f64),
            "COUNT" => FormulaValue::Number(nums.len() as f64),
            "SUM" => FormulaValue::Number(nums.iter().sum()),
            "AVERAGE" => {
                if nums.is_empty() {
                    FormulaValue::error("#DIV/0!")
                } else {
                    FormulaValue::Number(nums.iter().sum::<f64>() / nums.len() as f64)
                }
            }
            "MIN" => FormulaValue::Number(
                nums.iter()
                    .copied()
                    .fold(0.0, |a, b| if nums.is_empty() { 0.0 } else { a.min(b) }),
            ),
            "MAX" => FormulaValue::Number(
                nums.iter()
                    .copied()
                    .fold(0.0, |a, b| if nums.is_empty() { 0.0 } else { a.max(b) }),
            ),
            _ => FormulaValue::error("#NAME?"),
        }
        .pipe_min_max(name, &nums)
    }

    fn fn_ifs(
        &mut self,
        name: &str,
        args: &[Expr],
        sheet: &str,
        row: u32,
        col: u32,
    ) -> FormulaValue {
        if args.len() < 2 {
            return FormulaValue::error("#VALUE!");
        }
        let range = match self.range_values(&args[0], sheet, row, col) {
            Ok(v) => v,
            Err(e) => return e,
        };
        let criteria = self.eval_expr(&args[1], sheet, row, col);
        if criteria.is_error() {
            return criteria;
        }
        let sum_range = if name == "COUNTIF" {
            range.clone()
        } else if let Some(extra) = args.get(2) {
            match self.range_values(extra, sheet, row, col) {
                Ok(v) => v,
                Err(e) => return e,
            }
        } else {
            range.clone()
        };
        let mut matched = Vec::new();
        let mut count = 0usize;
        for (i, cell) in range.iter().enumerate() {
            if criteria_match(cell, &criteria) {
                count += 1;
                if let Some(v) = sum_range.get(i)
                    && let Ok(n) = to_number(v)
                {
                    matched.push(n);
                }
            }
        }
        match name {
            "COUNTIF" => FormulaValue::Number(count as f64),
            "SUMIF" => FormulaValue::Number(matched.iter().sum()),
            "AVERAGEIF" => {
                if matched.is_empty() {
                    FormulaValue::error("#DIV/0!")
                } else {
                    FormulaValue::Number(matched.iter().sum::<f64>() / matched.len() as f64)
                }
            }
            _ => FormulaValue::error("#NAME?"),
        }
    }

    fn fn_ifs_multi(
        &mut self,
        name: &str,
        args: &[Expr],
        sheet: &str,
        row: u32,
        col: u32,
    ) -> FormulaValue {
        let (value_range, criteria_args) = if name == "COUNTIFS" {
            (None, args)
        } else {
            if args.len() < 3 {
                return FormulaValue::error("#VALUE!");
            }
            (Some(&args[0]), &args[1..])
        };
        if criteria_args.len() < 2 || criteria_args.len() % 2 != 0 {
            return FormulaValue::error("#VALUE!");
        }
        let mut pairs = Vec::new();
        for chunk in criteria_args.chunks(2) {
            let range = match self.range_values(&chunk[0], sheet, row, col) {
                Ok(v) => v,
                Err(e) => return e,
            };
            let criteria = self.eval_expr(&chunk[1], sheet, row, col);
            if criteria.is_error() {
                return criteria;
            }
            pairs.push((range, criteria));
        }
        let len = pairs[0].0.len();
        if pairs.iter().any(|(range, _)| range.len() != len) {
            return FormulaValue::error("#VALUE!");
        }
        let values = if let Some(range_expr) = value_range {
            match self.range_values(range_expr, sheet, row, col) {
                Ok(v) => v,
                Err(e) => return e,
            }
        } else {
            Vec::new()
        };
        if name != "COUNTIFS" && values.len() != len {
            return FormulaValue::error("#VALUE!");
        }
        let mut matched_idx = Vec::new();
        for i in 0..len {
            if pairs
                .iter()
                .all(|(range, criteria)| criteria_match(&range[i], criteria))
            {
                matched_idx.push(i);
            }
        }
        match name {
            "COUNTIFS" => FormulaValue::Number(matched_idx.len() as f64),
            "SUMIFS" => FormulaValue::Number(
                matched_idx
                    .iter()
                    .filter_map(|i| values.get(*i).and_then(|v| to_number(v).ok()))
                    .sum(),
            ),
            "AVERAGEIFS" => {
                let nums: Vec<f64> = matched_idx
                    .iter()
                    .filter_map(|i| values.get(*i).and_then(|v| to_number(v).ok()))
                    .collect();
                if nums.is_empty() {
                    FormulaValue::error("#DIV/0!")
                } else {
                    FormulaValue::Number(nums.iter().sum::<f64>() / nums.len() as f64)
                }
            }
            "MAXIFS" => matched_idx
                .iter()
                .filter_map(|i| values.get(*i).and_then(|v| to_number(v).ok()))
                .fold(None, |acc: Option<f64>, n| {
                    Some(acc.map(|a| a.max(n)).unwrap_or(n))
                })
                .map(FormulaValue::Number)
                .unwrap_or(FormulaValue::Number(0.0)),
            "MINIFS" => matched_idx
                .iter()
                .filter_map(|i| values.get(*i).and_then(|v| to_number(v).ok()))
                .fold(None, |acc: Option<f64>, n| {
                    Some(acc.map(|a| a.min(n)).unwrap_or(n))
                })
                .map(FormulaValue::Number)
                .unwrap_or(FormulaValue::Number(0.0)),
            _ => FormulaValue::error("#NAME?"),
        }
    }

    fn fn_ifs_chain(&mut self, args: &[Expr], sheet: &str, row: u32, col: u32) -> FormulaValue {
        if args.len() < 2 || args.len() % 2 != 0 {
            return FormulaValue::error("#VALUE!");
        }
        for chunk in args.chunks(2) {
            let cond = self.eval_expr(&chunk[0], sheet, row, col);
            match to_bool(&cond) {
                Ok(true) => return self.eval_expr(&chunk[1], sheet, row, col),
                Ok(false) => {}
                Err(e) => return e,
            }
        }
        FormulaValue::error("#N/A")
    }

    fn fn_vlookup(
        &mut self,
        args: &[Expr],
        sheet: &str,
        row: u32,
        col: u32,
        horizontal: bool,
    ) -> FormulaValue {
        if args.len() < 3 {
            return FormulaValue::error("#VALUE!");
        }
        let lookup = self.eval_expr(&args[0], sheet, row, col);
        if lookup.is_error() {
            return lookup;
        }
        let table = match self.range_grid(&args[1], sheet, row, col) {
            Ok(g) => g,
            Err(e) => return e,
        };
        let index = match to_number(&self.eval_expr(&args[2], sheet, row, col)) {
            Ok(n) => n as i32,
            Err(e) => return e,
        };
        if index < 1 {
            return FormulaValue::error("#VALUE!");
        }
        let approx = args
            .get(3)
            .map(|e| to_bool(&self.eval_expr(e, sheet, row, col)).unwrap_or(true))
            .unwrap_or(true);
        if horizontal {
            let Some(first) = table.first() else {
                return FormulaValue::error("#N/A");
            };
            if index as usize > table.len() {
                return FormulaValue::error("#REF!");
            }
            if let Some(col_i) = find_lookup(first, &lookup, approx) {
                return table[index as usize - 1]
                    .get(col_i)
                    .cloned()
                    .unwrap_or(FormulaValue::Empty);
            }
        } else {
            if table.is_empty() {
                return FormulaValue::error("#N/A");
            }
            if index as usize > table[0].len() {
                return FormulaValue::error("#REF!");
            }
            let keys: Vec<FormulaValue> = table.iter().map(|r| r[0].clone()).collect();
            if let Some(row_i) = find_lookup(&keys, &lookup, approx) {
                return table[row_i]
                    .get(index as usize - 1)
                    .cloned()
                    .unwrap_or(FormulaValue::Empty);
            }
        }
        FormulaValue::error("#N/A")
    }

    fn fn_index(&mut self, args: &[Expr], sheet: &str, row: u32, col: u32) -> FormulaValue {
        if args.len() < 2 {
            return FormulaValue::error("#VALUE!");
        }
        let grid = match self.range_grid(&args[0], sheet, row, col) {
            Ok(g) => g,
            Err(e) => return e,
        };
        let r = match to_number(&self.eval_expr(&args[1], sheet, row, col)) {
            Ok(n) => n as i32,
            Err(e) => return e,
        };
        let c = if let Some(arg) = args.get(2) {
            match to_number(&self.eval_expr(arg, sheet, row, col)) {
                Ok(n) => n as i32,
                Err(e) => return e,
            }
        } else {
            1
        };
        if r < 1 || c < 1 {
            return FormulaValue::error("#VALUE!");
        }
        grid.get(r as usize - 1)
            .and_then(|rowv| rowv.get(c as usize - 1))
            .cloned()
            .unwrap_or_else(|| FormulaValue::error("#REF!"))
    }

    fn fn_match(&mut self, args: &[Expr], sheet: &str, row: u32, col: u32) -> FormulaValue {
        if args.len() < 2 {
            return FormulaValue::error("#VALUE!");
        }
        let lookup = self.eval_expr(&args[0], sheet, row, col);
        if lookup.is_error() {
            return lookup;
        }
        let values = match self.range_values(&args[1], sheet, row, col) {
            Ok(v) => v,
            Err(e) => return e,
        };
        let match_type = args
            .get(2)
            .map(|e| to_number(&self.eval_expr(e, sheet, row, col)).unwrap_or(1.0) as i32)
            .unwrap_or(1);
        if match_type == 0 {
            for (i, v) in values.iter().enumerate() {
                if values_equal(v, &lookup) {
                    return FormulaValue::Number((i + 1) as f64);
                }
            }
            return FormulaValue::error("#N/A");
        }
        let approx = true;
        if let Some(i) = find_lookup(&values, &lookup, approx) {
            FormulaValue::Number((i + 1) as f64)
        } else {
            FormulaValue::error("#N/A")
        }
    }

    fn fn_round(
        &mut self,
        name: &str,
        args: &[Expr],
        sheet: &str,
        row: u32,
        col: u32,
    ) -> FormulaValue {
        if args.len() < 2 {
            return FormulaValue::error("#VALUE!");
        }
        let n = match to_number(&self.eval_expr(&args[0], sheet, row, col)) {
            Ok(v) => v,
            Err(e) => return e,
        };
        let digits = match to_number(&self.eval_expr(&args[1], sheet, row, col)) {
            Ok(v) => v as i32,
            Err(e) => return e,
        };
        let factor = 10f64.powi(digits);
        let scaled = n * factor;
        let rounded = match name {
            "ROUNDUP" => {
                if scaled >= 0.0 {
                    scaled.ceil()
                } else {
                    scaled.floor()
                }
            }
            "ROUNDDOWN" => {
                if scaled >= 0.0 {
                    scaled.floor()
                } else {
                    scaled.ceil()
                }
            }
            _ => scaled.round(),
        };
        FormulaValue::Number(rounded / factor)
    }

    fn fn_unary_num(
        &mut self,
        name: &str,
        args: &[Expr],
        sheet: &str,
        row: u32,
        col: u32,
    ) -> FormulaValue {
        let Some(arg) = args.first() else {
            return FormulaValue::error("#VALUE!");
        };
        let n = match to_number(&self.eval_expr(arg, sheet, row, col)) {
            Ok(v) => v,
            Err(e) => return e,
        };
        match name {
            "ABS" => FormulaValue::Number(n.abs()),
            "INT" => FormulaValue::Number(n.floor()),
            "SQRT" => {
                if n < 0.0 {
                    FormulaValue::error("#NUM!")
                } else {
                    FormulaValue::Number(n.sqrt())
                }
            }
            _ => FormulaValue::error("#NAME?"),
        }
    }

    fn fn_binary_num(
        &mut self,
        name: &str,
        args: &[Expr],
        sheet: &str,
        row: u32,
        col: u32,
    ) -> FormulaValue {
        if args.len() < 2 {
            return FormulaValue::error("#VALUE!");
        }
        let a = match to_number(&self.eval_expr(&args[0], sheet, row, col)) {
            Ok(v) => v,
            Err(e) => return e,
        };
        let b = match to_number(&self.eval_expr(&args[1], sheet, row, col)) {
            Ok(v) => v,
            Err(e) => return e,
        };
        match name {
            "MOD" => {
                if b == 0.0 {
                    FormulaValue::error("#DIV/0!")
                } else {
                    FormulaValue::Number(a - b * (a / b).floor())
                }
            }
            "POWER" => FormulaValue::Number(a.powf(b)),
            _ => FormulaValue::error("#NAME?"),
        }
    }

    fn fn_text_slice(
        &mut self,
        name: &str,
        args: &[Expr],
        sheet: &str,
        row: u32,
        col: u32,
    ) -> FormulaValue {
        if args.is_empty() {
            return FormulaValue::error("#VALUE!");
        }
        let text = {
            let v = self.eval_expr(&args[0], sheet, row, col);
            if v.is_error() {
                return v;
            }
            to_text(&v)
        };
        let chars: Vec<char> = text.chars().collect();
        match name {
            "LEFT" => {
                let n = args
                    .get(1)
                    .map(|e| to_number(&self.eval_expr(e, sheet, row, col)).unwrap_or(1.0))
                    .unwrap_or(1.0)
                    .max(0.0) as usize;
                FormulaValue::Text(chars.iter().take(n).collect())
            }
            "RIGHT" => {
                let n = args
                    .get(1)
                    .map(|e| to_number(&self.eval_expr(e, sheet, row, col)).unwrap_or(1.0))
                    .unwrap_or(1.0)
                    .max(0.0) as usize;
                let start = chars.len().saturating_sub(n);
                FormulaValue::Text(chars[start..].iter().collect())
            }
            _ => {
                if args.len() < 3 {
                    return FormulaValue::error("#VALUE!");
                }
                let start = match to_number(&self.eval_expr(&args[1], sheet, row, col)) {
                    Ok(n) => n as i32,
                    Err(e) => return e,
                };
                let len = match to_number(&self.eval_expr(&args[2], sheet, row, col)) {
                    Ok(n) => n as i32,
                    Err(e) => return e,
                };
                if start < 1 || len < 0 {
                    return FormulaValue::error("#VALUE!");
                }
                let s = (start as usize - 1).min(chars.len());
                let e = (s + len as usize).min(chars.len());
                FormulaValue::Text(chars[s..e].iter().collect())
            }
        }
    }

    fn fn_date(&mut self, args: &[Expr], sheet: &str, row: u32, col: u32) -> FormulaValue {
        if args.len() < 3 {
            return FormulaValue::error("#VALUE!");
        }
        let y = match to_number(&self.eval_expr(&args[0], sheet, row, col)) {
            Ok(n) => n as i32,
            Err(e) => return e,
        };
        let m = match to_number(&self.eval_expr(&args[1], sheet, row, col)) {
            Ok(n) => n as i32,
            Err(e) => return e,
        };
        let d = match to_number(&self.eval_expr(&args[2], sheet, row, col)) {
            Ok(n) => n as i32,
            Err(e) => return e,
        };
        match ymd_to_serial(y, m, d, self.date1904) {
            Some(n) => FormulaValue::Number(n),
            None => FormulaValue::error("#NUM!"),
        }
    }

    fn fn_ymd(
        &mut self,
        name: &str,
        args: &[Expr],
        sheet: &str,
        row: u32,
        col: u32,
    ) -> FormulaValue {
        let Some(arg) = args.first() else {
            return FormulaValue::error("#VALUE!");
        };
        let n = match to_number(&self.eval_expr(arg, sheet, row, col)) {
            Ok(v) => v,
            Err(e) => return e,
        };
        let Some((y, m, d)) = serial_to_ymd(n, self.date1904) else {
            return FormulaValue::error("#NUM!");
        };
        FormulaValue::Number(match name {
            "YEAR" => y as f64,
            "MONTH" => m as f64,
            _ => d as f64,
        })
    }

    fn flatten_arg(&mut self, arg: &Expr, sheet: &str, row: u32, col: u32) -> Vec<FormulaValue> {
        match arg {
            Expr::Range(range) => self.range_values_of(range, sheet),
            Expr::Array(rows) => {
                let mut out = Vec::new();
                for r in rows {
                    for e in r {
                        out.push(self.eval_expr(e, sheet, row, col));
                    }
                }
                out
            }
            other => vec![self.eval_expr(other, sheet, row, col)],
        }
    }

    fn range_values(
        &mut self,
        arg: &Expr,
        sheet: &str,
        row: u32,
        col: u32,
    ) -> Result<Vec<FormulaValue>, FormulaValue> {
        match arg {
            Expr::Range(range) => Ok(self.range_values_of(range, sheet)),
            Expr::Array(_) => Ok(self.flatten_arg(arg, sheet, row, col)),
            other => {
                let v = self.eval_expr(other, sheet, row, col);
                if v.is_error() { Err(v) } else { Ok(vec![v]) }
            }
        }
    }

    fn range_grid(
        &mut self,
        arg: &Expr,
        sheet: &str,
        row: u32,
        col: u32,
    ) -> Result<Vec<Vec<FormulaValue>>, FormulaValue> {
        match arg {
            Expr::Range(range) => Ok(self.range_grid_of(range, sheet)),
            Expr::Array(rows) => {
                let mut grid = Vec::new();
                for r in rows {
                    let mut line = Vec::new();
                    for e in r {
                        line.push(self.eval_expr(e, sheet, row, col));
                    }
                    grid.push(line);
                }
                Ok(grid)
            }
            other => {
                let v = self.eval_expr(other, sheet, row, col);
                if v.is_error() {
                    Err(v)
                } else {
                    Ok(vec![vec![v]])
                }
            }
        }
    }

    fn range_values_of(&mut self, range: &RangeRef, sheet: &str) -> Vec<FormulaValue> {
        self.range_grid_of(range, sheet)
            .into_iter()
            .flatten()
            .collect()
    }

    fn range_grid_of(&mut self, range: &RangeRef, sheet: &str) -> Vec<Vec<FormulaValue>> {
        let target = range.sheet.as_deref().unwrap_or(sheet);
        // Clamp to the stored extent: past it every cell is empty, and
        // materialising e.g. A1:A1048576 cell by cell froze the preview.
        // Positions inside the extent keep their indices, so VLOOKUP /
        // INDEX / MATCH results are unchanged.
        let (max_row, max_col) = self
            .extent
            .get(&target.to_ascii_lowercase())
            .copied()
            .unwrap_or((0, 0));
        let bottom = range.bottom.min(max_row.max(range.top));
        let right = range.right.min(max_col.max(range.left));
        let mut grid = Vec::new();
        for r in range.top..=bottom {
            let mut line = Vec::new();
            for c in range.left..=right {
                line.push(self.cell_value(target, r, c));
            }
            grid.push(line);
        }
        grid
    }
}

trait PipeMinMax {
    fn pipe_min_max(self, name: &str, nums: &[f64]) -> FormulaValue;
}

impl PipeMinMax for FormulaValue {
    fn pipe_min_max(self, name: &str, nums: &[f64]) -> FormulaValue {
        match name {
            "MIN" => FormulaValue::Number(nums.iter().copied().reduce(f64::min).unwrap_or(0.0)),
            "MAX" => FormulaValue::Number(nums.iter().copied().reduce(f64::max).unwrap_or(0.0)),
            _ => self,
        }
    }
}

fn needs_eval(cell: &Cell) -> bool {
    cell.formula.as_ref().is_some_and(|f| !f.is_empty()) && matches!(cell.value, CellValue::Empty)
}

fn cell_to_value(cell: &Cell, shared: &[SharedString]) -> FormulaValue {
    match &cell.value {
        CellValue::Empty => FormulaValue::Empty,
        CellValue::Number { number } => FormulaValue::Number(*number),
        CellValue::Bool { bool } => FormulaValue::Bool(*bool),
        CellValue::Error { error } => FormulaValue::Error(error.clone()),
        CellValue::Text { text, .. } => FormulaValue::Text(text.clone()),
        CellValue::Shared { si } => shared
            .get(*si)
            .map(|s| FormulaValue::Text(s.text.clone()))
            .unwrap_or(FormulaValue::Empty),
    }
}

fn to_number(v: &FormulaValue) -> Result<f64, FormulaValue> {
    match v {
        FormulaValue::Number(n) => Ok(*n),
        FormulaValue::Bool(true) => Ok(1.0),
        FormulaValue::Bool(false) => Ok(0.0),
        FormulaValue::Empty => Ok(0.0),
        FormulaValue::Text(s) => s
            .trim()
            .parse::<f64>()
            .map_err(|_| FormulaValue::error("#VALUE!")),
        FormulaValue::Error(e) => Err(FormulaValue::Error(e.clone())),
    }
}

fn to_text(v: &FormulaValue) -> String {
    match v {
        FormulaValue::Empty => String::new(),
        FormulaValue::Number(n) => crate::text::format_general(*n),
        FormulaValue::Bool(true) => "TRUE".into(),
        FormulaValue::Bool(false) => "FALSE".into(),
        FormulaValue::Text(s) => s.clone(),
        FormulaValue::Error(e) => e.clone(),
    }
}

fn to_bool(v: &FormulaValue) -> Result<bool, FormulaValue> {
    match v {
        FormulaValue::Bool(b) => Ok(*b),
        FormulaValue::Number(n) => Ok(*n != 0.0),
        FormulaValue::Empty => Ok(false),
        FormulaValue::Text(s) => {
            if s.eq_ignore_ascii_case("TRUE") {
                Ok(true)
            } else if s.eq_ignore_ascii_case("FALSE") {
                Ok(false)
            } else {
                Err(FormulaValue::error("#VALUE!"))
            }
        }
        FormulaValue::Error(e) => Err(FormulaValue::Error(e.clone())),
    }
}

fn compare(op: BinOp, left: &FormulaValue, right: &FormulaValue) -> FormulaValue {
    let ord = cmp_values(left, right);
    let yes = match op {
        BinOp::Eq => ord == 0,
        BinOp::Ne => ord != 0,
        BinOp::Lt => ord < 0,
        BinOp::Le => ord <= 0,
        BinOp::Gt => ord > 0,
        BinOp::Ge => ord >= 0,
        _ => false,
    };
    FormulaValue::Bool(yes)
}

fn cmp_values(left: &FormulaValue, right: &FormulaValue) -> i32 {
    match (to_number(left), to_number(right)) {
        (Ok(a), Ok(b))
            if !matches!(left, FormulaValue::Text(_))
                || !matches!(right, FormulaValue::Text(_)) =>
        {
            if a < b {
                -1
            } else if a > b {
                1
            } else {
                0
            }
        }
        _ => {
            let a = to_text(left).to_ascii_lowercase();
            let b = to_text(right).to_ascii_lowercase();
            a.cmp(&b) as i32
        }
    }
}

fn values_equal(a: &FormulaValue, b: &FormulaValue) -> bool {
    cmp_values(a, b) == 0
}

fn criteria_match(cell: &FormulaValue, criteria: &FormulaValue) -> bool {
    let raw = to_text(criteria);
    let raw = raw.trim();
    for (prefix, op) in [
        (">=", BinOp::Ge),
        ("<=", BinOp::Le),
        ("<>", BinOp::Ne),
        (">", BinOp::Gt),
        ("<", BinOp::Lt),
        ("=", BinOp::Eq),
    ] {
        if let Some(rest) = raw.strip_prefix(prefix) {
            let rhs = parse_criteria_rhs(rest);
            return match compare(op, cell, &rhs) {
                FormulaValue::Bool(b) => b,
                _ => false,
            };
        }
    }
    if raw.contains('*') || raw.contains('?') {
        return wildcard_match(&to_text(cell), raw);
    }
    values_equal(cell, criteria)
}

fn parse_criteria_rhs(rest: &str) -> FormulaValue {
    let rest = rest.trim();
    if let Ok(n) = rest.parse::<f64>() {
        FormulaValue::Number(n)
    } else if rest.eq_ignore_ascii_case("TRUE") {
        FormulaValue::Bool(true)
    } else if rest.eq_ignore_ascii_case("FALSE") {
        FormulaValue::Bool(false)
    } else {
        FormulaValue::Text(rest.to_string())
    }
}

fn wildcard_match(text: &str, pattern: &str) -> bool {
    fn rec(t: &[char], p: &[char]) -> bool {
        match (t.first(), p.first()) {
            (_, Some('~')) if p.len() >= 2 => match t.first() {
                Some(a) if a.eq_ignore_ascii_case(&p[1]) => rec(&t[1..], &p[2..]),
                _ => false,
            },
            (_, Some('*')) => rec(t, &p[1..]) || (!t.is_empty() && rec(&t[1..], p)),
            (Some(_), Some('?')) => rec(&t[1..], &p[1..]),
            (Some(a), Some(b)) if a.eq_ignore_ascii_case(b) => rec(&t[1..], &p[1..]),
            (None, None) => true,
            _ => false,
        }
    }
    rec(
        &text.chars().collect::<Vec<_>>(),
        &pattern.chars().collect::<Vec<_>>(),
    )
}

fn find_lookup(keys: &[FormulaValue], lookup: &FormulaValue, approx: bool) -> Option<usize> {
    if !approx {
        return keys.iter().position(|k| values_equal(k, lookup));
    }
    let mut best = None;
    for (i, key) in keys.iter().enumerate() {
        if cmp_values(key, lookup) <= 0 {
            best = Some(i);
        } else {
            break;
        }
    }
    best
}

fn excel_now(date1904: bool) -> f64 {
    let dur = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let secs = dur.as_secs_f64();
    let unix_days = secs / 86_400.0;
    let serial_1900 = unix_days + 25_569.0;
    if date1904 {
        serial_1900 - 1_462.0
    } else {
        serial_1900
    }
}

fn ymd_to_serial(year: i32, month: i32, day: i32, date1904: bool) -> Option<f64> {
    let mut y = year;
    let mut m = month;
    while m > 12 {
        m -= 12;
        y += 1;
    }
    while m < 1 {
        m += 12;
        y -= 1;
    }
    if !(1..=12).contains(&m) || day == 0 {
        return None;
    }
    let unix = days_from_civil(y, m as u32, 1) + i64::from(day) - 1;
    // Excel 1900 serial 1 is 1900-01-01; Unix epoch 1970-01-01 is serial 25569.
    let mut serial = unix + 25_569;
    if date1904 {
        serial -= 1_462;
    }
    if serial < 0 {
        None
    } else {
        Some(serial as f64)
    }
}

fn serial_to_ymd(serial: f64, date1904: bool) -> Option<(i32, u32, u32)> {
    if !serial.is_finite() || serial < 0.0 {
        return None;
    }
    let mut days = serial.floor() as i64;
    if date1904 {
        days += 1_462;
    } else if days == 60 {
        return Some((1900, 2, 29));
    }
    Some(civil_from_days(days - 25_569))
}

fn days_from_civil(mut y: i32, m: u32, d: u32) -> i64 {
    y -= i32::from(m <= 2);
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u32;
    let mp = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    i64::from(era) * 146_097 + i64::from(doe) - 719_468
}

fn civil_from_days(z: i64) -> (i32, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u32;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i32 + era as i32 * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (y + i32::from(m <= 2), m, d)
}

fn col_letters(mut col: u32) -> String {
    let mut s = String::new();
    while col > 0 {
        col -= 1;
        s.insert(0, (b'A' + (col % 26) as u8) as char);
        col /= 26;
    }
    s
}

// --- parser ---

#[derive(Clone, Debug)]
enum Expr {
    Number(f64),
    Text(String),
    Bool(bool),
    Error(String),
    Name(String),
    Ref(CellRef),
    Range(RangeRef),
    Array(Vec<Vec<Expr>>),
    Unary {
        op: UnaryOp,
        expr: Box<Expr>,
    },
    Binary {
        op: BinOp,
        left: Box<Expr>,
        right: Box<Expr>,
    },
    Call {
        name: String,
        args: Vec<Expr>,
    },
}

#[derive(Clone, Debug)]
struct CellRef {
    sheet: Option<String>,
    row: u32,
    col: u32,
}

#[derive(Clone, Debug)]
struct RangeRef {
    sheet: Option<String>,
    top: u32,
    left: u32,
    bottom: u32,
    right: u32,
}

#[derive(Clone, Copy, Debug)]
enum UnaryOp {
    Neg,
    Pos,
    Percent,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Pow,
    Concat,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

#[derive(Clone, Debug, PartialEq)]
enum Token {
    Number(f64),
    Text(String),
    Ident(String),
    Error(String),
    Plus,
    Minus,
    Star,
    Slash,
    Caret,
    Amp,
    Percent,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    LParen,
    RParen,
    Comma,
    Colon,
    Bang,
    LBrace,
    RBrace,
    Semi,
}

fn parse_formula(src: &str) -> Result<Expr, String> {
    let src = src.trim().trim_start_matches('=');
    let tokens = tokenize(src)?;
    let mut p = Parser { tokens, i: 0 };
    let expr = p.parse_cmp()?;
    if p.i != p.tokens.len() {
        return Err("trailing tokens".into());
    }
    Ok(expr)
}

fn tokenize(src: &str) -> Result<Vec<Token>, String> {
    let chars: Vec<char> = src.chars().collect();
    let mut i = 0;
    let mut out = Vec::new();
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        match c {
            '+' => {
                out.push(Token::Plus);
                i += 1;
            }
            '-' => {
                out.push(Token::Minus);
                i += 1;
            }
            '*' => {
                out.push(Token::Star);
                i += 1;
            }
            '/' => {
                out.push(Token::Slash);
                i += 1;
            }
            '^' => {
                out.push(Token::Caret);
                i += 1;
            }
            '&' => {
                out.push(Token::Amp);
                i += 1;
            }
            '%' => {
                out.push(Token::Percent);
                i += 1;
            }
            '=' => {
                out.push(Token::Eq);
                i += 1;
            }
            '<' => {
                if chars.get(i + 1) == Some(&'>') {
                    out.push(Token::Ne);
                    i += 2;
                } else if chars.get(i + 1) == Some(&'=') {
                    out.push(Token::Le);
                    i += 2;
                } else {
                    out.push(Token::Lt);
                    i += 1;
                }
            }
            '>' => {
                if chars.get(i + 1) == Some(&'=') {
                    out.push(Token::Ge);
                    i += 2;
                } else {
                    out.push(Token::Gt);
                    i += 1;
                }
            }
            '(' => {
                out.push(Token::LParen);
                i += 1;
            }
            ')' => {
                out.push(Token::RParen);
                i += 1;
            }
            ',' => {
                out.push(Token::Comma);
                i += 1;
            }
            ':' => {
                out.push(Token::Colon);
                i += 1;
            }
            '!' => {
                out.push(Token::Bang);
                i += 1;
            }
            '{' => {
                out.push(Token::LBrace);
                i += 1;
            }
            '}' => {
                out.push(Token::RBrace);
                i += 1;
            }
            ';' => {
                out.push(Token::Semi);
                i += 1;
            }
            '"' => {
                i += 1;
                let mut s = String::new();
                while i < chars.len() {
                    if chars[i] == '"' {
                        if chars.get(i + 1) == Some(&'"') {
                            s.push('"');
                            i += 2;
                            continue;
                        }
                        i += 1;
                        break;
                    }
                    s.push(chars[i]);
                    i += 1;
                }
                out.push(Token::Text(s));
            }
            '\'' => {
                i += 1;
                let mut s = String::new();
                while i < chars.len() {
                    if chars[i] == '\'' {
                        if chars.get(i + 1) == Some(&'\'') {
                            s.push('\'');
                            i += 2;
                            continue;
                        }
                        i += 1;
                        break;
                    }
                    s.push(chars[i]);
                    i += 1;
                }
                out.push(Token::Ident(s));
            }
            '#' => {
                let start = i;
                i += 1;
                while i < chars.len()
                    && (chars[i].is_ascii_alphanumeric()
                        || chars[i] == '/'
                        || chars[i] == '?'
                        || chars[i] == '!')
                {
                    i += 1;
                }
                out.push(Token::Error(chars[start..i].iter().collect()));
            }
            '$' | 'A'..='Z' | 'a'..='z' | '_' => {
                let start = i;
                i += 1;
                while i < chars.len()
                    && (chars[i].is_ascii_alphanumeric()
                        || chars[i] == '_'
                        || chars[i] == '$'
                        || chars[i] == '.')
                {
                    i += 1;
                }
                out.push(Token::Ident(chars[start..i].iter().collect()));
            }
            '0'..='9' | '.' => {
                let start = i;
                i += 1;
                while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.') {
                    i += 1;
                }
                if i < chars.len() && (chars[i] == 'e' || chars[i] == 'E') {
                    i += 1;
                    if i < chars.len() && (chars[i] == '+' || chars[i] == '-') {
                        i += 1;
                    }
                    while i < chars.len() && chars[i].is_ascii_digit() {
                        i += 1;
                    }
                }
                let text: String = chars[start..i].iter().collect();
                let n = text.parse::<f64>().map_err(|_| "bad number")?;
                out.push(Token::Number(n));
            }
            _ => return Err(format!("unexpected {c}")),
        }
    }
    Ok(out)
}

struct Parser {
    tokens: Vec<Token>,
    i: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.i)
    }

    fn bump(&mut self) -> Option<Token> {
        let t = self.tokens.get(self.i).cloned();
        if t.is_some() {
            self.i += 1;
        }
        t
    }

    fn parse_cmp(&mut self) -> Result<Expr, String> {
        let mut left = self.parse_concat()?;
        loop {
            let op = match self.peek() {
                Some(Token::Eq) => BinOp::Eq,
                Some(Token::Ne) => BinOp::Ne,
                Some(Token::Lt) => BinOp::Lt,
                Some(Token::Le) => BinOp::Le,
                Some(Token::Gt) => BinOp::Gt,
                Some(Token::Ge) => BinOp::Ge,
                _ => break,
            };
            self.bump();
            let right = self.parse_concat()?;
            left = Expr::Binary {
                op,
                left: Box::new(left),
                right: Box::new(right),
            };
        }
        Ok(left)
    }

    fn parse_concat(&mut self) -> Result<Expr, String> {
        let mut left = self.parse_add()?;
        while matches!(self.peek(), Some(Token::Amp)) {
            self.bump();
            let right = self.parse_add()?;
            left = Expr::Binary {
                op: BinOp::Concat,
                left: Box::new(left),
                right: Box::new(right),
            };
        }
        Ok(left)
    }

    fn parse_add(&mut self) -> Result<Expr, String> {
        let mut left = self.parse_mul()?;
        loop {
            let op = match self.peek() {
                Some(Token::Plus) => BinOp::Add,
                Some(Token::Minus) => BinOp::Sub,
                _ => break,
            };
            self.bump();
            let right = self.parse_mul()?;
            left = Expr::Binary {
                op,
                left: Box::new(left),
                right: Box::new(right),
            };
        }
        Ok(left)
    }

    fn parse_mul(&mut self) -> Result<Expr, String> {
        let mut left = self.parse_pow()?;
        loop {
            let op = match self.peek() {
                Some(Token::Star) => BinOp::Mul,
                Some(Token::Slash) => BinOp::Div,
                _ => break,
            };
            self.bump();
            let right = self.parse_pow()?;
            left = Expr::Binary {
                op,
                left: Box::new(left),
                right: Box::new(right),
            };
        }
        Ok(left)
    }

    fn parse_pow(&mut self) -> Result<Expr, String> {
        let left = self.parse_unary()?;
        if matches!(self.peek(), Some(Token::Caret)) {
            self.bump();
            let right = self.parse_pow()?;
            Ok(Expr::Binary {
                op: BinOp::Pow,
                left: Box::new(left),
                right: Box::new(right),
            })
        } else {
            Ok(left)
        }
    }

    fn parse_unary(&mut self) -> Result<Expr, String> {
        match self.peek() {
            Some(Token::Minus) => {
                self.bump();
                Ok(Expr::Unary {
                    op: UnaryOp::Neg,
                    expr: Box::new(self.parse_unary()?),
                })
            }
            Some(Token::Plus) => {
                self.bump();
                Ok(Expr::Unary {
                    op: UnaryOp::Pos,
                    expr: Box::new(self.parse_unary()?),
                })
            }
            _ => self.parse_postfix(),
        }
    }

    fn parse_postfix(&mut self) -> Result<Expr, String> {
        let mut expr = self.parse_primary()?;
        while matches!(self.peek(), Some(Token::Percent)) {
            self.bump();
            expr = Expr::Unary {
                op: UnaryOp::Percent,
                expr: Box::new(expr),
            };
        }
        Ok(expr)
    }

    fn parse_primary(&mut self) -> Result<Expr, String> {
        match self.bump() {
            Some(Token::Number(n)) => Ok(Expr::Number(n)),
            Some(Token::Text(s)) => Ok(Expr::Text(s)),
            Some(Token::Error(e)) => Ok(Expr::Error(e)),
            Some(Token::LParen) => {
                let expr = self.parse_cmp()?;
                if !matches!(self.bump(), Some(Token::RParen)) {
                    return Err("expected )".into());
                }
                Ok(expr)
            }
            Some(Token::LBrace) => self.parse_array(),
            Some(Token::Ident(name)) => self.parse_ident(name),
            _ => Err("expected primary".into()),
        }
    }

    fn parse_array(&mut self) -> Result<Expr, String> {
        let mut rows = Vec::new();
        let mut row = Vec::new();
        loop {
            if matches!(self.peek(), Some(Token::RBrace)) {
                self.bump();
                rows.push(row);
                break;
            }
            row.push(self.parse_cmp()?);
            match self.peek() {
                Some(Token::Comma) => {
                    self.bump();
                }
                Some(Token::Semi) => {
                    self.bump();
                    rows.push(std::mem::take(&mut row));
                }
                Some(Token::RBrace) => {}
                _ => return Err("bad array".into()),
            }
        }
        Ok(Expr::Array(rows))
    }

    fn parse_ident(&mut self, name: String) -> Result<Expr, String> {
        if matches!(self.peek(), Some(Token::Bang)) {
            self.bump();
            let Some(Token::Ident(cell)) = self.bump() else {
                return Err("expected ref after sheet".into());
            };
            return self.parse_ref_or_range(Some(name), &cell);
        }
        if matches!(self.peek(), Some(Token::LParen)) {
            self.bump();
            let mut args = Vec::new();
            if !matches!(self.peek(), Some(Token::RParen)) {
                loop {
                    args.push(self.parse_cmp()?);
                    match self.peek() {
                        Some(Token::Comma) => {
                            self.bump();
                        }
                        Some(Token::RParen) => break,
                        _ => return Err("expected , or )".into()),
                    }
                }
            }
            if !matches!(self.bump(), Some(Token::RParen)) {
                return Err("expected )".into());
            }
            return Ok(Expr::Call { name, args });
        }
        if parse_a1(&name).is_some() {
            return self.parse_ref_or_range(None, &name);
        }
        match name.to_ascii_uppercase().as_str() {
            "TRUE" => Ok(Expr::Bool(true)),
            "FALSE" => Ok(Expr::Bool(false)),
            _ => Ok(Expr::Name(name)),
        }
    }

    fn parse_ref_or_range(&mut self, sheet: Option<String>, first: &str) -> Result<Expr, String> {
        let (r1, c1) = parse_a1(first).ok_or_else(|| "bad ref".to_string())?;
        if matches!(self.peek(), Some(Token::Colon)) {
            self.bump();
            let Some(Token::Ident(second)) = self.bump() else {
                return Err("expected range end".into());
            };
            let (r2, c2) = parse_a1(&second).ok_or_else(|| "bad ref".to_string())?;
            return Ok(Expr::Range(RangeRef {
                sheet,
                top: r1.min(r2),
                left: c1.min(c2),
                bottom: r1.max(r2),
                right: c1.max(c2),
            }));
        }
        Ok(Expr::Ref(CellRef {
            sheet,
            row: r1,
            col: c1,
        }))
    }
}

fn parse_a1(cref: &str) -> Option<(u32, u32)> {
    let bytes = cref.as_bytes();
    let mut i = 0;
    if i < bytes.len() && bytes[i] == b'$' {
        i += 1;
    }
    let col_start = i;
    while i < bytes.len() && bytes[i].is_ascii_alphabetic() {
        i += 1;
    }
    if i == col_start {
        return None;
    }
    if i - col_start > 3 {
        return None;
    }
    let mut col = 0u32;
    for b in &bytes[col_start..i] {
        col = col
            .checked_mul(26)?
            .checked_add(u32::from(b.to_ascii_uppercase() - b'A' + 1))?;
    }
    if col > 16_384 {
        return None;
    }
    if i < bytes.len() && bytes[i] == b'$' {
        i += 1;
    }
    if i >= bytes.len() {
        return None;
    }
    let row: u32 = cref[i..].parse().ok()?;
    if col == 0 || row == 0 {
        None
    } else {
        Some((row, col))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use xlsx_model::{Cell, CellValue, Row, Worksheet};

    fn blank(name: &str) -> Worksheet {
        Worksheet {
            name: name.into(),
            is_chart_sheet: false,
            is_dialog_sheet: false,
            rows: Vec::new(),
            col_widths: BTreeMap::new(),
            col_width_ranges: Vec::new(),
            col_style_ranges: Vec::new(),
            row_heights: BTreeMap::new(),
            col_outline_levels: BTreeMap::new(),
            col_collapsed: BTreeMap::new(),
            col_hidden: BTreeMap::new(),
            default_col_width: 8.43,
            base_col_width: None,
            default_col_width_is_ui: false,
            default_row_height: 15.0,
            default_row_height_custom: false,
            merge_cells: Vec::new(),
            freeze_rows: 0,
            freeze_cols: 0,
            conditional_formats: Vec::new(),
            images: Vec::new(),
            charts: Vec::new(),
            shape_groups: Vec::new(),
            show_zeros: true,
            show_gridlines: true,
            right_to_left: false,
            outline_pr: None,
            tab_color: None,
            auto_filter: None,
            hyperlinks: Vec::new(),
            comment_refs: Vec::new(),
            comments: Vec::new(),
            data_validations: Vec::new(),
            defined_names: Vec::new(),
            tables: Vec::new(),
            slicers: Vec::new(),
            pivot_tables: Vec::new(),
            pivot_diagnostics: Vec::new(),
            sparkline_groups: Vec::new(),
            default_font_family: Some("Calibri".into()),
            default_font_size: Some(11.0),
            default_font_bold: None,
            default_font_italic: None,
            default_font_family_class: None,
            default_font_charset: None,
            default_font_scheme: None,
            normal_font_size: None,
            theme_japanese_major_font: None,
            theme_japanese_minor_font: None,
            date1904: false,
            parse_error: None,
        }
    }

    fn num(row: u32, col: u32, n: f64) -> Cell {
        Cell {
            col,
            row,
            value: CellValue::Number { number: n },
            style_index: None,
            formula: None,
            show_phonetic: false,
        }
    }

    fn text(row: u32, col: u32, t: &str) -> Cell {
        Cell {
            col,
            row,
            value: CellValue::Text {
                text: t.into(),
                runs: None,
                phonetic_runs: Vec::new(),
                phonetic_pr: None,
                explicit_breaks: false,
            },
            style_index: None,
            formula: None,
            show_phonetic: false,
        }
    }

    fn formula(row: u32, col: u32, f: &str) -> Cell {
        Cell {
            col,
            row,
            value: CellValue::Empty,
            style_index: None,
            formula: Some(f.into()),
            show_phonetic: false,
        }
    }

    fn row_with(index: u32, cells: Vec<Cell>) -> Row {
        Row {
            index,
            height: None,
            custom_height: false,
            cells,
            outline_level: 0,
            collapsed: false,
            hidden: false,
        }
    }

    fn eval(ws: &Worksheet, f: &str) -> FormulaValue {
        evaluate_formula(f, ws, &[], &[], 1, 1)
    }

    fn sample() -> Worksheet {
        let mut ws = blank("Sheet1");
        ws.rows.push(row_with(
            1,
            vec![num(1, 1, 2.0), num(1, 2, 4.0), text(1, 3, "apple")],
        ));
        ws.rows.push(row_with(
            2,
            vec![num(2, 1, 3.0), num(2, 2, 5.0), text(2, 3, "apricot")],
        ));
        ws.rows
            .push(row_with(3, vec![num(3, 1, 10.0), text(3, 3, "banana")]));
        ws
    }

    #[test]
    fn arithmetic_and_refs() {
        let ws = sample();
        assert_eq!(eval(&ws, "A1+A2"), FormulaValue::Number(5.0));
        assert_eq!(eval(&ws, "$A$1*2"), FormulaValue::Number(4.0));
        assert_eq!(eval(&ws, "2^3"), FormulaValue::Number(8.0));
        assert_eq!(eval(&ws, "50%"), FormulaValue::Number(0.5));
        assert_eq!(eval(&ws, "\"a\"&\"b\""), FormulaValue::Text("ab".into()));
        assert_eq!(eval(&ws, "A1>A2"), FormulaValue::Bool(false));
    }

    #[test]
    fn aggregate_functions() {
        let ws = sample();
        assert_eq!(eval(&ws, "SUM(A1:A3)"), FormulaValue::Number(15.0));
        assert_eq!(eval(&ws, "AVERAGE(A1:A2)"), FormulaValue::Number(2.5));
        assert_eq!(eval(&ws, "MIN(A1:B2)"), FormulaValue::Number(2.0));
        assert_eq!(eval(&ws, "MAX(A1:B2)"), FormulaValue::Number(5.0));
        assert_eq!(eval(&ws, "COUNT(A1:C2)"), FormulaValue::Number(4.0));
        assert_eq!(eval(&ws, "COUNTA(A1:C2)"), FormulaValue::Number(6.0));
        assert_eq!(eval(&ws, "SUM({1,2,3})"), FormulaValue::Number(6.0));
    }

    #[test]
    fn if_functions() {
        let ws = sample();
        assert_eq!(
            eval(&ws, "COUNTIF(C1:C3,\"a*\")"),
            FormulaValue::Number(2.0)
        );
        assert_eq!(eval(&ws, "SUMIF(A1:A3,\">2\")"), FormulaValue::Number(13.0));
        assert_eq!(
            eval(&ws, "AVERAGEIF(A1:A3,\">2\")"),
            FormulaValue::Number(6.5)
        );
        assert_eq!(
            eval(&ws, "IF(A1>1,\"yes\",\"no\")"),
            FormulaValue::Text("yes".into())
        );
        assert_eq!(eval(&ws, "IFERROR(1/0,9)"), FormulaValue::Number(9.0));
        assert_eq!(eval(&ws, "AND(TRUE,1)"), FormulaValue::Bool(true));
        assert_eq!(eval(&ws, "OR(FALSE,0)"), FormulaValue::Bool(false));
        assert_eq!(eval(&ws, "NOT(FALSE)"), FormulaValue::Bool(true));
    }

    #[test]
    fn lookup_functions() {
        let ws = sample();
        assert_eq!(
            eval(&ws, "VLOOKUP(3,A1:B2,2,FALSE)"),
            FormulaValue::Number(5.0)
        );
        assert_eq!(
            eval(&ws, "HLOOKUP(4,A1:B2,2,FALSE)"),
            FormulaValue::Number(5.0)
        );
        assert_eq!(eval(&ws, "INDEX(A1:B2,2,2)"), FormulaValue::Number(5.0));
        assert_eq!(eval(&ws, "MATCH(3,A1:A3,0)"), FormulaValue::Number(2.0));
    }

    #[test]
    fn math_and_text_functions() {
        let ws = sample();
        assert_eq!(eval(&ws, "ROUND(1.25,1)"), FormulaValue::Number(1.3));
        assert_eq!(eval(&ws, "ROUNDUP(1.21,1)"), FormulaValue::Number(1.3));
        assert_eq!(eval(&ws, "ROUNDDOWN(1.29,1)"), FormulaValue::Number(1.2));
        assert_eq!(eval(&ws, "ABS(-3)"), FormulaValue::Number(3.0));
        assert_eq!(eval(&ws, "INT(3.9)"), FormulaValue::Number(3.0));
        assert_eq!(eval(&ws, "MOD(10,3)"), FormulaValue::Number(1.0));
        assert_eq!(eval(&ws, "POWER(2,3)"), FormulaValue::Number(8.0));
        assert_eq!(eval(&ws, "SQRT(9)"), FormulaValue::Number(3.0));
        assert_eq!(
            eval(&ws, "CONCAT(\"a\",A1)"),
            FormulaValue::Text("a2".into())
        );
        assert_eq!(
            eval(&ws, "TEXT(12.3,\"0.00\")"),
            FormulaValue::Text("12.30".into())
        );
        assert_eq!(
            eval(&ws, "LEFT(\"abcd\",2)"),
            FormulaValue::Text("ab".into())
        );
        assert_eq!(
            eval(&ws, "RIGHT(\"abcd\",2)"),
            FormulaValue::Text("cd".into())
        );
        assert_eq!(
            eval(&ws, "MID(\"abcd\",2,2)"),
            FormulaValue::Text("bc".into())
        );
        assert_eq!(eval(&ws, "LEN(\"abcd\")"), FormulaValue::Number(4.0));
        assert_eq!(eval(&ws, "UPPER(\"ab\")"), FormulaValue::Text("AB".into()));
        assert_eq!(eval(&ws, "LOWER(\"AB\")"), FormulaValue::Text("ab".into()));
        assert_eq!(
            eval(&ws, "TRIM(\"  a  b \")"),
            FormulaValue::Text("a b".into())
        );
    }

    #[test]
    fn countifs_sumifs_maxifs_ifs() {
        let mut ws = blank("Sheet1");
        ws.rows.push(row_with(
            1,
            vec![text(1, 1, "pear"), text(1, 2, "north"), num(1, 3, 10.0)],
        ));
        ws.rows.push(row_with(
            2,
            vec![text(2, 1, "plum"), text(2, 2, "south"), num(2, 3, 4.0)],
        ));
        ws.rows.push(row_with(
            3,
            vec![text(3, 1, "pear"), text(3, 2, "north"), num(3, 3, 8.0)],
        ));
        assert_eq!(
            eval(&ws, "COUNTIFS(A1:A3,\"pear\",C1:C3,\"<=10\")"),
            FormulaValue::Number(2.0)
        );
        assert_eq!(
            eval(&ws, "SUMIFS(C1:C3,B1:B3,\"north\")"),
            FormulaValue::Number(18.0)
        );
        assert_eq!(
            eval(&ws, "_xlfn.MAXIFS(C1:C3,B1:B3,\"north\")"),
            FormulaValue::Number(10.0)
        );
        assert_eq!(
            eval(&ws, "_xlfn.IFS(B1=\"north\",C1=10,B1=\"south\",C1<20)"),
            FormulaValue::Bool(true)
        );
        assert_eq!(eval(&ws, "COUNTIF(A1,\"p?a*\")"), FormulaValue::Number(1.0));
        assert_eq!(eval(&ws, "COUNTIF(A2,\"p~*m\")"), FormulaValue::Number(0.0));
    }

    #[test]
    fn date_and_info_functions() {
        let ws = sample();
        assert_eq!(eval(&ws, "DATE(2024,1,15)"), FormulaValue::Number(45306.0));
        assert_eq!(eval(&ws, "YEAR(45306)"), FormulaValue::Number(2024.0));
        assert_eq!(eval(&ws, "MONTH(45306)"), FormulaValue::Number(1.0));
        assert_eq!(eval(&ws, "DAY(45306)"), FormulaValue::Number(15.0));
        match eval(&ws, "TODAY()") {
            FormulaValue::Number(n) => assert!(n > 40_000.0),
            other => panic!("TODAY {other:?}"),
        }
        match eval(&ws, "NOW()") {
            FormulaValue::Number(n) => assert!(n > 40_000.0),
            other => panic!("NOW {other:?}"),
        }
        assert_eq!(eval(&ws, "TRUE()"), FormulaValue::Bool(true));
        assert_eq!(eval(&ws, "FALSE()"), FormulaValue::Bool(false));
        assert_eq!(eval(&ws, "ISBLANK(Z9)"), FormulaValue::Bool(true));
        assert_eq!(eval(&ws, "ISNUMBER(A1)"), FormulaValue::Bool(true));
        assert_eq!(eval(&ws, "ISTEXT(C1)"), FormulaValue::Bool(true));
    }

    #[test]
    fn error_cases() {
        let ws = sample();
        assert_eq!(eval(&ws, "1/0"), FormulaValue::error("#DIV/0!"));
        assert_eq!(eval(&ws, "\"x\"+1"), FormulaValue::error("#VALUE!"));
        assert_eq!(eval(&ws, "NOSUCH(1)"), FormulaValue::error("#NAME?"));
        assert_eq!(
            eval(&ws, "VLOOKUP(99,A1:B2,2,FALSE)"),
            FormulaValue::error("#N/A")
        );
        assert_eq!(eval(&ws, "Missing!A1"), FormulaValue::error("#REF!"));
    }

    #[test]
    fn cross_sheet_and_cycle() {
        let mut data = blank("Data");
        data.rows.push(row_with(1, vec![num(1, 1, 7.0)]));
        let mut ws = blank("Sheet1");
        ws.rows.push(row_with(1, vec![formula(1, 1, "Data!A1+1")]));
        ws.rows
            .push(row_with(2, vec![formula(2, 1, "A3"), formula(2, 2, "A2")]));
        ws.rows.push(row_with(3, vec![formula(3, 1, "A2")]));
        let cache = evaluate_missing(&ws, &[&data], &[]);
        assert_eq!(cache.get(1, 1), Some(&FormulaValue::Number(8.0)));
        assert_eq!(cache.get(2, 1), Some(&FormulaValue::Number(0.0)));
        assert_eq!(cache.get(3, 1), Some(&FormulaValue::Number(0.0)));
        assert!(cache.notes.iter().any(|n| n.contains("cycle")));
    }

    #[test]
    fn cached_values_are_left_alone() {
        let mut ws = blank("Sheet1");
        ws.rows.push(row_with(
            1,
            vec![Cell {
                col: 1,
                row: 1,
                value: CellValue::Number { number: 42.0 },
                style_index: None,
                formula: Some("1+1".into()),
                show_phonetic: false,
            }],
        ));
        let cache = evaluate_missing(&ws, &[], &[]);
        assert!(cache.get(1, 1).is_none());
    }
}
