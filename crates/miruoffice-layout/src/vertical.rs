//! Vertical Japanese writing helpers (tbRl / eaVert).
//!
//! Glyph orientation follows UAX #50 at a practical subset: CJK stays upright,
//! Latin and digits rotate as a run, short digit groups can sit as tate-chu-yoko,
//! and punctuation uses vertical presentation forms where Unicode defines them.

use miruoffice_core::{Color, DrawCmd, FontSpec, Point, TextRun};

use crate::measure::TextMeasurer;

/// One laid-out vertical cluster.
#[derive(Clone, Debug)]
pub struct VertCluster {
    pub text: String,
    pub font: FontSpec,
    pub color: Color,
    pub underline: bool,
    pub kind: VertKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VertKind {
    /// CJK / kana, painted upright in the cell.
    Upright,
    /// Punctuation shifted toward the top-right of the cell.
    PunctTopRight,
    /// Small kana shifted toward the top-right.
    SmallKana,
    /// Vertical presentation form (brackets, prolonged mark, leaders).
    VerticalForm,
    /// Horizontal-in-vertical: the whole cluster occupies one cell.
    TateChuYoko,
    /// Latin / digits rotated along the column.
    RotatedLatin,
}

/// True for section directions that flow glyphs top-to-bottom.
pub fn is_vertical_direction(dir: Option<&str>) -> bool {
    matches!(
        dir,
        Some("tbRl" | "tbRlV" | "tbLrV" | "btLr" | "vert" | "eaVert")
    )
}

/// Columns advance right-to-left for Word `tbRl` and PowerPoint `eaVert`.
pub fn columns_rtl(dir: Option<&str>) -> bool {
    !matches!(dir, Some("tbLrV" | "btLr" | "wordArtVert"))
}

pub fn is_cjk(ch: char) -> bool {
    matches!(
        ch,
        '\u{2E80}'..='\u{9FFF}' | '\u{F900}'..='\u{FAFF}' | '\u{FF00}'..='\u{FFEF}'
    )
}

pub fn is_latin_or_digit(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || matches!(ch, ' ' | '.' | ',' | '-' | '_' | '/' | ':' | '\'')
}

fn is_small_kana(ch: char) -> bool {
    matches!(
        ch,
        'ぁ' | 'ぃ'
            | 'ぅ'
            | 'ぇ'
            | 'ぉ'
            | 'っ'
            | 'ゃ'
            | 'ゅ'
            | 'ょ'
            | 'ゎ'
            | 'ァ'
            | 'ィ'
            | 'ゥ'
            | 'ェ'
            | 'ォ'
            | 'ッ'
            | 'ャ'
            | 'ュ'
            | 'ョ'
            | 'ヮ'
            | 'ヵ'
            | 'ヶ'
    )
}

/// Vertical presentation form for a punctuation / prolonged-sound character.
pub fn vertical_form(ch: char) -> Option<char> {
    Some(match ch {
        '、' => '︑',
        '。' => '︒',
        '，' => '︐',
        '．' => '︒',
        '：' => '︓',
        '；' => '︔',
        '！' => '︕',
        '？' => '︖',
        '（' | '(' => '︵',
        '）' | ')' => '︶',
        '〔' => '︹',
        '〕' => '︺',
        '【' => '︻',
        '】' => '︼',
        '「' => '﹁',
        '」' => '﹂',
        '『' => '﹃',
        '』' => '﹄',
        '〈' => '︿',
        '〉' => '﹀',
        '《' => '︽',
        '》' => '︾',
        'ー' => '丨',
        '〜' | '～' => '︴',
        '…' => '⋮',
        '‥' => '︰',
        '｛' | '{' => '︷',
        '｝' | '}' => '︸',
        _ => return None,
    })
}

fn punct_top_right(ch: char) -> bool {
    matches!(ch, '、' | '。' | '，' | '．')
}

/// Split a run into vertical clusters. `tate_chu_yoko` forces the whole run
/// into one horizontal-in-vertical cell. `auto_tcy` groups 1–2 ASCII digits.
pub fn cluster_run(
    text: &str,
    font: &FontSpec,
    color: Color,
    underline: bool,
    tate_chu_yoko: bool,
    auto_tcy: bool,
) -> Vec<VertCluster> {
    if text.is_empty() {
        return Vec::new();
    }
    if tate_chu_yoko {
        return vec![VertCluster {
            text: text.to_string(),
            font: font.clone(),
            color,
            underline,
            kind: VertKind::TateChuYoko,
        }];
    }

    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        if ch == '\n' || ch == '\r' {
            i += 1;
            continue;
        }
        if auto_tcy && ch.is_ascii_digit() {
            let mut j = i + 1;
            while j < chars.len() && chars[j].is_ascii_digit() && j - i < 2 {
                j += 1;
            }
            if j - i <= 2 && (j == chars.len() || !chars[j].is_ascii_digit()) {
                out.push(VertCluster {
                    text: chars[i..j].iter().collect(),
                    font: font.clone(),
                    color,
                    underline,
                    kind: VertKind::TateChuYoko,
                });
                i = j;
                continue;
            }
        }
        if is_latin_or_digit(ch) && !is_cjk(ch) {
            let mut j = i + 1;
            while j < chars.len() && is_latin_or_digit(chars[j]) && !is_cjk(chars[j]) {
                j += 1;
            }
            let run: String = chars[i..j].iter().collect();
            if auto_tcy && run.chars().all(|c| c.is_ascii_digit()) && run.len() <= 2 {
                out.push(VertCluster {
                    text: run,
                    font: font.clone(),
                    color,
                    underline,
                    kind: VertKind::TateChuYoko,
                });
            } else {
                out.push(VertCluster {
                    text: run,
                    font: font.clone(),
                    color,
                    underline,
                    kind: VertKind::RotatedLatin,
                });
            }
            i = j;
            continue;
        }
        if let Some(form) = vertical_form(ch) {
            let kind = if punct_top_right(ch) {
                VertKind::PunctTopRight
            } else {
                VertKind::VerticalForm
            };
            out.push(VertCluster {
                text: form.to_string(),
                font: font.clone(),
                color,
                underline,
                kind,
            });
            i += 1;
            continue;
        }
        let kind = if is_small_kana(ch) {
            VertKind::SmallKana
        } else {
            VertKind::Upright
        };
        out.push(VertCluster {
            text: ch.to_string(),
            font: font.clone(),
            color,
            underline,
            kind,
        });
        i += 1;
    }
    out
}

/// Advance of one cluster down the column, in points.
pub fn cluster_advance(cluster: &VertCluster, _measurer: &dyn TextMeasurer) -> f32 {
    match cluster.kind {
        VertKind::RotatedLatin => {
            // GPUI cannot rotate glyphs, so the painter stacks them upright
            // at one em per character on quarter-turns.
            let n = cluster.text.chars().count().max(1) as f32;
            (n * cluster.font.size).max(cluster.font.size)
        }
        VertKind::TateChuYoko => cluster.font.size,
        _ => cluster.font.size,
    }
}

/// Paint one cluster whose cell top is `y` and whose column is `[x, x+col_w]`.
pub fn paint_cluster(
    cmds: &mut Vec<DrawCmd>,
    cluster: &VertCluster,
    x: f32,
    y: f32,
    col_w: f32,
    measurer: &dyn TextMeasurer,
) {
    let size = cluster.font.size;
    match cluster.kind {
        VertKind::TateChuYoko => {
            let tw = measurer.measure(&cluster.text, &cluster.font);
            let scale = if tw > col_w * 0.95 && tw > 0.0 {
                (col_w * 0.95 / tw).clamp(0.4, 1.0)
            } else {
                1.0
            };
            let mut font = cluster.font.clone();
            font.size *= scale;
            let tw = measurer.measure(&cluster.text, &font);
            cmds.push(DrawCmd::Text(TextRun {
                text: cluster.text.clone(),
                origin: Point {
                    x: x + (col_w - tw) * 0.5,
                    y: y + size * 0.85,
                },
                font_family: font.family,
                font_size: font.size,
                bold: font.bold,
                italic: font.italic,
                color: cluster.color,
                underline: cluster.underline,
                rotation_deg: 0.0,
            }));
        }
        VertKind::RotatedLatin => {
            // Baseline starts at the top of the run and proceeds downward
            // after a +90° rotation around the origin.
            let tw = measurer.measure(&cluster.text, &cluster.font);
            cmds.push(DrawCmd::Text(TextRun {
                text: cluster.text.clone(),
                origin: Point {
                    x: x + col_w * 0.5 + size * 0.35,
                    y: y + (cluster_advance(cluster, measurer) - tw).max(0.0) * 0.0,
                },
                font_family: cluster.font.family.clone(),
                font_size: size,
                bold: cluster.font.bold,
                italic: cluster.font.italic,
                color: cluster.color,
                underline: cluster.underline,
                rotation_deg: 90.0,
            }));
        }
        VertKind::PunctTopRight | VertKind::SmallKana => {
            let tw = measurer.measure(&cluster.text, &cluster.font);
            let dx = if cluster.kind == VertKind::PunctTopRight {
                size * 0.28
            } else {
                size * 0.16
            };
            let dy = if cluster.kind == VertKind::PunctTopRight {
                size * 0.22
            } else {
                size * 0.12
            };
            cmds.push(DrawCmd::Text(TextRun {
                text: cluster.text.clone(),
                origin: Point {
                    x: x + (col_w - tw) * 0.5 + dx,
                    y: y + size - dy,
                },
                font_family: cluster.font.family.clone(),
                font_size: size,
                bold: cluster.font.bold,
                italic: cluster.font.italic,
                color: cluster.color,
                underline: cluster.underline,
                rotation_deg: 0.0,
            }));
        }
        VertKind::Upright | VertKind::VerticalForm => {
            let tw = measurer.measure(&cluster.text, &cluster.font);
            cmds.push(DrawCmd::Text(TextRun {
                text: cluster.text.clone(),
                origin: Point {
                    x: x + (col_w - tw) * 0.5,
                    y: y + size,
                },
                font_family: cluster.font.family.clone(),
                font_size: size,
                bold: cluster.font.bold,
                italic: cluster.font.italic,
                color: cluster.color,
                underline: cluster.underline,
                rotation_deg: 0.0,
            }));
        }
    }
}
