use miruoffice_core::Rect;
use ooxml_common::units::EMU_PER_PX_96DPI;
use xlsx_model::Worksheet;

use crate::measure::{TextMeasurer, max_digit_width_px};

/// 914400 EMU/inch ÷ 72 pt/inch. Derived from the shared 96 DPI EMU/px constant.
pub const EMU_PER_POINT: f64 = EMU_PER_PX_96DPI as f64 * 96.0 / 72.0;

/// Two-cell DrawingML anchor in 0-based cell indices and EMU offsets.
#[derive(Debug, Clone, Copy)]
pub struct AnchorBox {
    pub from_col: u32,
    pub from_col_off: i64,
    pub from_row: u32,
    pub from_row_off: i64,
    pub to_col: u32,
    pub to_col_off: i64,
    pub to_row: u32,
    pub to_row_off: i64,
}
pub const DEFAULT_ROW_HEIGHT_PT: f64 = 15.0;
pub const DEFAULT_COL_WIDTH_CHARS: f64 = 8.43;
pub const MAX_COL: u32 = 16_384;
pub const MAX_ROW: u32 = 1_048_576;

/// 1-based column/row grid in points. Index 0 is unused.
#[derive(Debug, Clone)]
pub struct SheetGrid {
    pub max_col: u32,
    pub max_row: u32,
    /// Default column width in points, used when text overflows past `max_col`.
    pub default_col_width_pt: f32,
    col_left: Vec<f32>,
    col_width: Vec<f32>,
    row_top: Vec<f32>,
    row_height: Vec<f32>,
}

impl SheetGrid {
    pub fn build(ws: &Worksheet, measurer: &dyn TextMeasurer) -> SheetGrid {
        let (max_col, max_row) = used_extent(ws);
        let family = ws.default_font_family.as_deref().unwrap_or("Calibri");
        let font_size = ws.default_font_size.unwrap_or(11.0) as f32;
        let mdw = max_digit_width_px(font_size, measurer, family);
        let default_chars = default_col_chars(ws);

        let mut col_width = vec![0.0; max_col as usize + 2];
        let mut col_left = vec![0.0; max_col as usize + 2];
        let mut x = 0.0;
        for col in 1..=max_col {
            col_left[col as usize] = x;
            let hidden = ws.col_hidden.get(&col).copied().unwrap_or(false);
            let width = if hidden {
                0.0
            } else {
                let chars = column_width_chars(ws, col).unwrap_or(default_chars);
                col_width_to_pt(chars, f64::from(mdw))
            };
            col_width[col as usize] = width;
            x += width;
        }
        col_left[max_col as usize + 1] = x;

        let default_row = if ws.default_row_height > 0.0 {
            ws.default_row_height
        } else {
            DEFAULT_ROW_HEIGHT_PT
        };
        let hidden_rows: std::collections::BTreeSet<u32> = ws
            .rows
            .iter()
            .filter(|row| row.hidden)
            .map(|row| row.index)
            .collect();
        let authored_heights: std::collections::BTreeMap<u32, f64> = ws
            .rows
            .iter()
            .filter_map(|row| row.height.map(|h| (row.index, h)))
            .collect();

        let mut row_height = vec![0.0; max_row as usize + 2];
        let mut row_top = vec![0.0; max_row as usize + 2];
        let mut y = 0.0;
        for row in 1..=max_row {
            row_top[row as usize] = y;
            let hidden = hidden_rows.contains(&row);
            let height = if hidden {
                0.0
            } else {
                let h = ws
                    .row_heights
                    .get(&row)
                    .copied()
                    .or_else(|| authored_heights.get(&row).copied())
                    .unwrap_or(default_row);
                if h > 0.0 { h as f32 } else { 0.0 }
            };
            row_height[row as usize] = height;
            y += height;
        }
        row_top[max_row as usize + 1] = y;

        SheetGrid {
            max_col,
            max_row,
            default_col_width_pt: col_width_to_pt(default_chars, f64::from(mdw)),
            col_left,
            col_width,
            row_top,
            row_height,
        }
    }

    pub fn col_left(&self, col: u32) -> f32 {
        let col = col.clamp(1, self.max_col.max(1));
        self.col_left
            .get(col as usize)
            .copied()
            .unwrap_or(*self.col_left.last().unwrap_or(&0.0))
    }

    pub fn col_width(&self, col: u32) -> f32 {
        self.col_width.get(col as usize).copied().unwrap_or(0.0)
    }

    /// Width of `col`, falling back to the sheet default past the used range.
    pub fn col_width_or_default(&self, col: u32) -> f32 {
        if col == 0 {
            0.0
        } else if col <= self.max_col {
            self.col_width(col)
        } else {
            self.default_col_width_pt
        }
    }

    /// Left edge of `col`, extending past the used range with default widths.
    pub fn col_left_or_default(&self, col: u32) -> f32 {
        if col <= self.max_col.max(1) {
            self.col_left(col)
        } else {
            let (sheet_w, _) = self.sheet_size();
            sheet_w + (col - self.max_col - 1) as f32 * self.default_col_width_pt
        }
    }

    pub fn row_top(&self, row: u32) -> f32 {
        let row = row.clamp(1, self.max_row.max(1));
        self.row_top
            .get(row as usize)
            .copied()
            .unwrap_or(*self.row_top.last().unwrap_or(&0.0))
    }

    pub fn row_height(&self, row: u32) -> f32 {
        self.row_height.get(row as usize).copied().unwrap_or(0.0)
    }

    pub fn cell_rect(&self, row: u32, col: u32) -> Rect {
        Rect::new(
            self.col_left(col),
            self.row_top(row),
            self.col_width(col),
            self.row_height(row),
        )
    }

    pub fn range_rect(&self, top: u32, left: u32, bottom: u32, right: u32) -> Rect {
        let x = self.col_left(left);
        let y = self.row_top(top);
        let right_edge = self.col_left(right) + self.col_width(right);
        let bottom_edge = self.row_top(bottom) + self.row_height(bottom);
        Rect::new(x, y, (right_edge - x).max(0.0), (bottom_edge - y).max(0.0))
    }

    pub fn sheet_size(&self) -> (f32, f32) {
        let w = self.col_left(self.max_col) + self.col_width(self.max_col);
        let h = self.row_top(self.max_row) + self.row_height(self.max_row);
        (w.max(1.0), h.max(1.0))
    }

    /// DrawingML anchors are 0-based. Offset is EMU from the left/top of that cell.
    pub fn anchor_point(&self, col0: u32, col_off: i64, row0: u32, row_off: i64) -> (f32, f32) {
        let col = col0.saturating_add(1).min(self.max_col.max(1));
        let row = row0.saturating_add(1).min(self.max_row.max(1));
        let x = self.col_left(col) + emu_to_pt(col_off);
        let y = self.row_top(row) + emu_to_pt(row_off);
        (x, y)
    }

    pub fn anchor_rect(&self, anchor: AnchorBox) -> Rect {
        let (x0, y0) = self.anchor_point(
            anchor.from_col,
            anchor.from_col_off,
            anchor.from_row,
            anchor.from_row_off,
        );
        let (x1, y1) = self.anchor_point(
            anchor.to_col,
            anchor.to_col_off,
            anchor.to_row,
            anchor.to_row_off,
        );
        Rect::new(x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0))
    }
}

pub fn emu_to_pt(emu: i64) -> f32 {
    (emu as f64 / EMU_PER_POINT) as f32
}

pub fn col_width_to_pt(width_chars: f64, mdw_px: f64) -> f32 {
    if width_chars <= 0.0 || mdw_px <= 0.0 {
        return 0.0;
    }
    let px = if width_chars < 1.0 {
        (width_chars * (mdw_px + 5.0)).trunc()
    } else {
        (((256.0 * width_chars + (128.0 / mdw_px).trunc()) / 256.0) * mdw_px).trunc()
    };
    (px * 72.0 / 96.0) as f32
}

fn default_col_chars(ws: &Worksheet) -> f64 {
    if ws.default_col_width > 0.0 {
        ws.default_col_width
    } else if let Some(base) = ws.base_col_width {
        f64::from(base)
    } else {
        DEFAULT_COL_WIDTH_CHARS
    }
}

fn column_width_chars(ws: &Worksheet, col: u32) -> Option<f64> {
    if let Some(width) = ws.col_widths.get(&col) {
        return Some(*width);
    }
    ws.col_width_ranges
        .iter()
        .rev()
        .find(|range| col >= range.min && col <= range.max)
        .map(|range| range.width)
}

fn used_extent(ws: &Worksheet) -> (u32, u32) {
    let mut max_col = 1u32;
    let mut max_row = 1u32;
    for row in &ws.rows {
        max_row = max_row.max(row.index);
        for cell in &row.cells {
            max_col = max_col.max(cell.col);
            max_row = max_row.max(cell.row.max(row.index));
        }
    }
    for merge in &ws.merge_cells {
        max_col = max_col.max(merge.right);
        max_row = max_row.max(merge.bottom);
    }
    if let Some((&col, _)) = ws.col_widths.iter().next_back() {
        max_col = max_col.max(col);
    }
    for range in &ws.col_width_ranges {
        max_col = max_col.max(range.max.min(MAX_COL));
    }
    if let Some((&row, _)) = ws.row_heights.iter().next_back() {
        max_row = max_row.max(row);
    }
    for image in &ws.images {
        max_col = max_col.max(image.to_col.saturating_add(1));
        max_row = max_row.max(image.to_row.saturating_add(1));
    }
    for chart in &ws.charts {
        max_col = max_col.max(chart.to_col.saturating_add(1));
        max_row = max_row.max(chart.to_row.saturating_add(1));
    }
    for group in &ws.shape_groups {
        max_col = max_col.max(group.to_col.saturating_add(1));
        max_row = max_row.max(group.to_row.saturating_add(1));
    }
    (max_col.clamp(1, MAX_COL), max_row.clamp(1, MAX_ROW))
}
