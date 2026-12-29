//! Shared chart layout for Excel, PowerPoint, and Word.
//!
//! Frame math, nice value-axis ticks, palette order, and family dispatch
//! follow the silurus TypeScript chart renderer
//! (`upstream-silurus/packages/core/src/chart/layout.ts`, `axis-scale.ts`,
//! `shared/palette.ts`, `families/*.ts`). MIT, Copyright (c) 2026 Yuki
//! Yokotani; already noticed in `THIRD_PARTY_NOTICES.md`.
//!
//! Error bars are parsed on the model and skipped here.

use miruoffice_core::{Color, DrawCmd, FontSpec, PathSeg, Point, Rect, TextRun};
use ooxml_common::chart::{ChartModel, ChartSeries, ChartTrendline};

use crate::color::{parse_color, parse_color_str};
use crate::measure::TextMeasurer;
use crate::numfmt::format_number;

const PALETTE: [&str; 12] = [
    "4472C4", "ED7D31", "A9D18E", "FF0000", "70AD47", "4BACC6", "FFC000", "9E480E", "843C0C",
    "636363", "255E91", "967300",
];
const GRID: Color = Color::rgb(0xD9, 0xD9, 0xD9);
const AXIS: Color = Color::rgb(0x59, 0x59, 0x59);
const EMU_PER_PT: f32 = 12700.0;

/// Paint `chart` into `rect` (page points, y down).
pub fn paint_chart(
    cmds: &mut Vec<DrawCmd>,
    chart: &ChartModel,
    rect: Rect,
    measurer: &dyn TextMeasurer,
) {
    if rect.width < 8.0 || rect.height < 8.0 {
        return;
    }
    let bg = if chart.chart_fill_hidden == Some(true) {
        None
    } else {
        Some(parse_color(chart.chart_bg.as_deref(), Color::WHITE))
    };
    if let Some(color) = bg {
        cmds.push(DrawCmd::FillRect { rect, color });
    }
    if chart.chart_border_hidden != Some(true) {
        let color = parse_color(
            chart.chart_border_color.as_deref(),
            Color::rgb(0xB0, 0xB0, 0xB0),
        );
        let width = chart
            .chart_border_width_emu
            .map(|e| (e as f32 / EMU_PER_PT).max(0.5))
            .unwrap_or(0.75);
        cmds.push(DrawCmd::StrokeRect { rect, color, width });
    }

    let family = chart_family(chart);
    match family {
        Family::Pie | Family::Doughnut => paint_pie(cmds, chart, rect, measurer, family),
        Family::Treemap => paint_treemap(cmds, chart, rect, measurer),
        Family::Sunburst => paint_sunburst(cmds, chart, rect, measurer),
        Family::Funnel => paint_funnel(cmds, chart, rect, measurer),
        Family::RegionMap => paint_region_fallback(cmds, chart, rect, measurer),
        Family::BoxWhisker => paint_box(cmds, chart, rect, measurer),
        _ => paint_cartesian(cmds, chart, rect, measurer, family),
    }
}

/// Translate every coordinate in `cmds` by `(dx, dy)`.
pub fn offset_cmds(cmds: &mut [DrawCmd], dx: f32, dy: f32) {
    for cmd in cmds {
        match cmd {
            DrawCmd::FillRect { rect, .. }
            | DrawCmd::StrokeRect { rect, .. }
            | DrawCmd::Image { rect, .. }
            | DrawCmd::ImagePath { rect, .. }
            | DrawCmd::PushClip { rect } => {
                rect.origin.x += dx;
                rect.origin.y += dy;
            }
            DrawCmd::Line { from, to, .. } => {
                from.x += dx;
                from.y += dy;
                to.x += dx;
                to.y += dy;
            }
            DrawCmd::Text(run) => {
                run.origin.x += dx;
                run.origin.y += dy;
            }
            DrawCmd::FillPath { segs, .. } | DrawCmd::StrokePath { segs, .. } => {
                for seg in segs {
                    match seg {
                        PathSeg::MoveTo(p) | PathSeg::LineTo(p) => {
                            p.x += dx;
                            p.y += dy;
                        }
                        PathSeg::CubicTo { c1, c2, to } => {
                            c1.x += dx;
                            c1.y += dy;
                            c2.x += dx;
                            c2.y += dy;
                            to.x += dx;
                            to.y += dy;
                        }
                        PathSeg::QuadTo { ctrl, to } => {
                            ctrl.x += dx;
                            ctrl.y += dy;
                            to.x += dx;
                            to.y += dy;
                        }
                        PathSeg::Close => {}
                    }
                }
            }
            DrawCmd::PopClip => {}
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Family {
    Column,
    Bar,
    StackedColumn,
    StackedBar,
    StackedColumnPct,
    StackedBarPct,
    Line,
    StackedLine,
    StackedLinePct,
    Area,
    StackedArea,
    StackedAreaPct,
    Scatter,
    Pie,
    Doughnut,
    Combo,
    Waterfall,
    Histogram,
    Funnel,
    Treemap,
    Sunburst,
    BoxWhisker,
    RegionMap,
}

fn chart_family(chart: &ChartModel) -> Family {
    let t = chart.chart_type.as_str();
    if mixed_combo(chart) {
        return Family::Combo;
    }
    match t {
        "clusteredBar" | "bar" | "column" | "clusteredColumn" | "pareto" => Family::Column,
        "clusteredBarH" => Family::Bar,
        "stackedBar" => Family::StackedColumn,
        "stackedBarH" => Family::StackedBar,
        "stackedBarPct" => Family::StackedColumnPct,
        "stackedBarHPct" => Family::StackedBarPct,
        "line" | "lineMarker" => Family::Line,
        "stackedLine" => Family::StackedLine,
        "stackedLinePct" => Family::StackedLinePct,
        "area" => Family::Area,
        "stackedArea" => Family::StackedArea,
        "stackedAreaPct" => Family::StackedAreaPct,
        "scatter" | "bubble" => Family::Scatter,
        "pie" | "ofPie" | "pie3D" => Family::Pie,
        "doughnut" => Family::Doughnut,
        "waterfall" => Family::Waterfall,
        "histogram" => Family::Histogram,
        "funnel" => Family::Funnel,
        "treemap" => Family::Treemap,
        "sunburst" => Family::Sunburst,
        "boxWhisker" => Family::BoxWhisker,
        "regionMap" => Family::RegionMap,
        other if other.to_ascii_lowercase().contains("bar") && other.contains('H') => Family::Bar,
        _ => Family::Column,
    }
}

fn mixed_combo(chart: &ChartModel) -> bool {
    if chart.chart_type == "pareto" {
        return true;
    }
    if chart
        .series
        .iter()
        .any(|s| s.use_secondary_axis == Some(true))
    {
        return true;
    }
    let Some(groups) = chart.plot_groups.as_ref() else {
        return chart
            .series
            .iter()
            .any(|s| matches!(s.series_type.as_deref(), Some("line" | "lineMarker")));
    };
    if groups
        .iter()
        .any(|g| g.value_axis == "secondary" || g.category_axis == "secondary")
    {
        return true;
    }
    let mut kinds = groups.iter().map(|g| g.kind.as_str()).collect::<Vec<_>>();
    kinds.sort_unstable();
    kinds.dedup();
    kinds.len() > 1
}

fn paint_cartesian(
    cmds: &mut Vec<DrawCmd>,
    chart: &ChartModel,
    rect: Rect,
    measurer: &dyn TextMeasurer,
    family: Family,
) {
    let title_h = title_band(chart);
    if title_h > 0.0 {
        paint_title(cmds, chart, rect, measurer);
    }
    let legend = legend_side(chart);
    let legend_h = if matches!(legend, LegendSide::Bottom | LegendSide::Top) {
        18.0
    } else {
        0.0
    };
    let legend_w = if matches!(legend, LegendSide::Left | LegendSide::Right) {
        (rect.width * 0.22).clamp(48.0, 110.0)
    } else {
        0.0
    };

    let pareto = chart.chart_type == "pareto";
    let cats = if family == Family::Histogram {
        histogram_plan(chart).labels
    } else if pareto {
        pareto_sorted_cats(chart)
    } else {
        categories(chart)
            .into_iter()
            .map(|c| format_category_label(chart, &c))
            .collect()
    };
    let n_cat = cats.len().max(series_len(chart)).max(1);
    let horizontal = matches!(
        family,
        Family::Bar | Family::StackedBar | Family::StackedBarPct
    );
    let secondary = chart.secondary_val_axis.as_ref().filter(|a| !a.hidden);

    let tick_font = axis_font(chart, false);
    let cat_font = axis_font(chart, true);
    let (vmin, vmax, _vstep, vticks) = value_scale(chart, family, false);
    let mut left_labels_w: f32 = 8.0;
    if !chart.val_axis_hidden && !horizontal {
        for t in &vticks {
            let label = format_axis(chart, *t, false);
            left_labels_w = left_labels_w.max(measurer.measure(&label, &tick_font) + 8.0);
        }
    }
    if chart
        .val_axis_title
        .as_deref()
        .is_some_and(|s| !s.is_empty())
        && !horizontal
    {
        left_labels_w += 12.0;
    }
    let mut right_w: f32 = 8.0;
    let sec_scale = if pareto {
        Some(nice_ticks(0.0, 100.0, Some(20.0)))
    } else {
        secondary.map(|ax| secondary_scale(chart, ax))
    };
    if let Some((_, _, _, ticks)) = sec_scale.as_ref() {
        let font = axis_font(chart, false);
        let cap = (rect.width * 0.42).max(36.0);
        for t in ticks {
            let label = if pareto {
                format!("{:.0}%", t)
            } else {
                format_secondary(chart, *t)
            };
            let natural = measurer.measure(&label, &font) + 8.0;
            right_w = right_w.max(natural.min(cap));
        }
    }
    if chart
        .secondary_val_axis
        .as_ref()
        .and_then(|a| a.title.as_deref())
        .is_some_and(|s| !s.is_empty())
        || pareto
    {
        right_w += 12.0;
    }
    if horizontal && !chart.cat_axis_hidden {
        for cat in &cats {
            left_labels_w = left_labels_w.max(measurer.measure(cat, &cat_font) + 8.0);
        }
        left_labels_w = left_labels_w.min(rect.width * 0.35);
    }

    let cat_rotate = !horizontal
        && (uses_date_axis(chart) || category_crowded(measurer, &cats, &cat_font, rect.width));
    let bottom_h = if chart.cat_axis_hidden {
        8.0
    } else if uses_date_axis(chart) {
        52.0
    } else if cat_rotate {
        36.0
    } else {
        16.0
    } + if chart
        .cat_axis_title
        .as_deref()
        .is_some_and(|s| !s.is_empty())
    {
        12.0
    } else {
        0.0
    };

    let mut plot = Rect::new(
        rect.origin.x + left_labels_w,
        rect.origin.y
            + title_h
            + if legend == LegendSide::Top {
                legend_h
            } else {
                4.0
            },
        (rect.width
            - left_labels_w
            - right_w
            - if matches!(legend, LegendSide::Left | LegendSide::Right) {
                legend_w
            } else {
                0.0
            })
        .max(12.0),
        (rect.height - title_h - bottom_h - legend_h - 6.0).max(12.0),
    );
    if legend == LegendSide::Left {
        plot.origin.x += legend_w;
    }
    if let Some(manual) = chart.plot_area_manual_layout.as_ref() {
        apply_manual(&mut plot, rect, manual);
    }
    let show_sec_cat = chart
        .secondary_cat_axis
        .as_ref()
        .is_some_and(|a| !a.hidden && a.paired_beside_primary != Some(true));
    if show_sec_cat {
        plot.origin.y += 14.0;
        plot.height = (plot.height - 14.0).max(12.0);
    }

    if let Some(bg) = chart.plot_area_bg.as_deref()
        && chart.plot_area_fill_hidden != Some(true)
    {
        cmds.push(DrawCmd::FillRect {
            rect: plot,
            color: parse_color(Some(bg), Color::WHITE),
        });
    }

    cmds.push(DrawCmd::PushClip { rect: plot });
    if !horizontal {
        paint_value_grid(cmds, chart, plot, vmin, vmax, &vticks, false);
    } else {
        paint_value_grid(cmds, chart, plot, vmin, vmax, &vticks, true);
    }
    cmds.push(DrawCmd::PopClip);

    match family {
        Family::Line | Family::StackedLine | Family::StackedLinePct => {
            paint_lines(cmds, chart, plot, vmin, vmax, family, false, measurer);
        }
        Family::Area | Family::StackedArea | Family::StackedAreaPct => {
            paint_areas(cmds, chart, plot, vmin, vmax, family);
        }
        Family::Scatter => paint_scatter(cmds, chart, plot, vmin, vmax, measurer),
        Family::Combo => {
            if pareto {
                paint_pareto(cmds, chart, plot, vmin, vmax, measurer);
            } else {
                paint_bars(
                    cmds, chart, plot, vmin, vmax, family, horizontal, n_cat, measurer, true,
                );
                if let Some((smin, smax, _, _)) = sec_scale {
                    paint_secondary_bars(cmds, chart, plot, smin, smax, n_cat);
                    paint_lines(cmds, chart, plot, smin, smax, Family::Line, true, measurer);
                } else {
                    paint_lines(cmds, chart, plot, vmin, vmax, Family::Line, true, measurer);
                }
            }
            paint_bar_trendlines(
                cmds,
                chart,
                plot,
                vmin,
                vmax,
                n_cat,
                sec_scale.as_ref().map(|s| (s.0, s.1)),
            );
        }
        Family::Waterfall => paint_waterfall(cmds, chart, plot, vmin, vmax, measurer),
        Family::Histogram => paint_histogram(cmds, chart, plot, vmin, vmax, measurer),
        _ => {
            paint_bars(
                cmds, chart, plot, vmin, vmax, family, horizontal, n_cat, measurer, false,
            );
            paint_bar_trendlines(cmds, chart, plot, vmin, vmax, n_cat, None);
        }
    }

    paint_axes(
        cmds, chart, plot, vmin, vmax, &vticks, &cats, horizontal, cat_rotate, measurer,
    );
    if let Some((smin, smax, _, ticks)) = sec_scale.as_ref() {
        if let Some(ax) = secondary {
            paint_secondary_axis(cmds, chart, ax, plot, *smin, *smax, ticks, measurer, rect);
        } else if pareto {
            paint_pareto_axis(cmds, plot, ticks, measurer);
        }
    }
    if show_sec_cat {
        paint_secondary_cats(cmds, chart, plot, measurer);
    }
    paint_axis_titles(cmds, chart, rect, plot, measurer, horizontal);
    if chart.show_legend {
        paint_legend(cmds, chart, rect, plot, legend, measurer);
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_bars(
    cmds: &mut Vec<DrawCmd>,
    chart: &ChartModel,
    plot: Rect,
    vmin: f64,
    vmax: f64,
    family: Family,
    horizontal: bool,
    n_cat: usize,
    measurer: &dyn TextMeasurer,
    combo_only_bars: bool,
) {
    let stacked = matches!(
        family,
        Family::StackedColumn
            | Family::StackedBar
            | Family::StackedColumnPct
            | Family::StackedBarPct
    );
    let pct = matches!(family, Family::StackedColumnPct | Family::StackedBarPct);
    let series: Vec<(usize, &ChartSeries)> = chart
        .series
        .iter()
        .enumerate()
        .filter(|(_, s)| {
            if combo_only_bars {
                !matches!(
                    s.series_type.as_deref(),
                    Some("line" | "lineMarker" | "paretoLine")
                ) && s.use_secondary_axis != Some(true)
            } else {
                true
            }
        })
        .collect();
    if series.is_empty() {
        return;
    }
    let gap = chart
        .bar_gap_width
        .or_else(|| series[0].1.bar_group_gap_width)
        .unwrap_or(150) as f32
        / 100.0;
    let overlap = chart
        .bar_overlap
        .or_else(|| series[0].1.bar_group_overlap)
        .unwrap_or(if stacked { 100 } else { 0 }) as f32
        / 100.0;
    let n_series = if stacked { 1.0 } else { series.len() as f32 };
    let slot = if horizontal {
        plot.height / n_cat as f32
    } else if uses_date_axis(chart) {
        date_bar_slot(chart, plot, n_cat)
    } else {
        plot.width / n_cat as f32
    };
    let bar_w = (slot / (n_series - overlap * (n_series - 1.0).max(0.0) + gap.max(0.0))).max(1.0);
    let cluster = n_series * bar_w - overlap * bar_w * (n_series - 1.0).max(0.0);

    let stacks = stacked_matrix(chart, &series, pct);
    for (si, (src_i, ser)) in series.iter().enumerate() {
        let row: Vec<(f64, f64)> = (0..n_cat)
            .map(|cat| {
                if stacked {
                    stacks
                        .get(si)
                        .and_then(|r| r.get(cat))
                        .copied()
                        .unwrap_or((0.0, 0.0))
                } else {
                    (0.0, ser.values.get(cat).copied().flatten().unwrap_or(0.0))
                }
            })
            .collect();
        for (cat, (base, val)) in row.into_iter().enumerate() {
            if !val.is_finite() {
                continue;
            }
            let color = series_fill(chart, ser, *src_i, cat);
            let rect = if horizontal {
                let y = plot.origin.y
                    + cat as f32 * slot
                    + (slot - cluster) * 0.5
                    + if stacked {
                        0.0
                    } else {
                        si as f32 * bar_w * (1.0 - overlap)
                    };
                let x0 = map_value(base, vmin, vmax, plot.origin.x, plot.right(), chart, false);
                let x1 = map_value(
                    base + val,
                    vmin,
                    vmax,
                    plot.origin.x,
                    plot.right(),
                    chart,
                    false,
                );
                Rect::new(x0.min(x1), y, (x1 - x0).abs().max(0.5), bar_w)
            } else {
                let x = if uses_date_axis(chart) {
                    cat_center_x(chart, plot, cat, n_cat) - cluster * 0.5
                        + if stacked {
                            0.0
                        } else {
                            si as f32 * bar_w * (1.0 - overlap)
                        }
                } else {
                    plot.origin.x
                        + cat as f32 * slot
                        + (slot - cluster) * 0.5
                        + if stacked {
                            0.0
                        } else {
                            si as f32 * bar_w * (1.0 - overlap)
                        }
                };
                let y0 = map_value(base, vmin, vmax, plot.bottom(), plot.origin.y, chart, false);
                let y1 = map_value(
                    base + val,
                    vmin,
                    vmax,
                    plot.bottom(),
                    plot.origin.y,
                    chart,
                    false,
                );
                Rect::new(x, y0.min(y1), bar_w, (y1 - y0).abs().max(0.5))
            };
            paint_bar_body(cmds, chart, rect, color, horizontal);
            if wants_label(chart, ser) {
                let text = label_text(chart, ser, cat, val, pct);
                paint_data_label(cmds, measurer, chart, &text, rect, horizontal);
            }
        }
    }
}

fn paint_bar_body(
    cmds: &mut Vec<DrawCmd>,
    chart: &ChartModel,
    rect: Rect,
    color: Color,
    horizontal: bool,
) {
    if chart.three_d.is_some() {
        paint_bar_extrusion(cmds, rect, color, horizontal);
    }
    cmds.push(DrawCmd::FillRect { rect, color });
}

fn paint_bar_extrusion(cmds: &mut Vec<DrawCmd>, rect: Rect, color: Color, horizontal: bool) {
    let depth = if horizontal {
        (rect.height * 0.35).clamp(3.0, 10.0)
    } else {
        (rect.width * 0.35).clamp(3.0, 10.0)
    };
    let dx = depth;
    let dy = depth * 0.55;
    let top = darken(color, 0.78);
    let side = darken(color, 0.62);
    let x = rect.origin.x;
    let y = rect.origin.y;
    let r = rect.right();
    let b = rect.bottom();
    cmds.push(DrawCmd::FillPath {
        segs: vec![
            PathSeg::MoveTo(Point { x: r, y }),
            PathSeg::LineTo(Point {
                x: r + dx,
                y: y - dy,
            }),
            PathSeg::LineTo(Point {
                x: r + dx,
                y: b - dy,
            }),
            PathSeg::LineTo(Point { x: r, y: b }),
            PathSeg::Close,
        ],
        color: side,
    });
    cmds.push(DrawCmd::FillPath {
        segs: vec![
            PathSeg::MoveTo(Point { x, y }),
            PathSeg::LineTo(Point {
                x: x + dx,
                y: y - dy,
            }),
            PathSeg::LineTo(Point {
                x: r + dx,
                y: y - dy,
            }),
            PathSeg::LineTo(Point { x: r, y }),
            PathSeg::Close,
        ],
        color: top,
    });
}

fn darken(color: Color, factor: f32) -> Color {
    Color::rgb(
        ((color.r as f32) * factor).round() as u8,
        ((color.g as f32) * factor).round() as u8,
        ((color.b as f32) * factor).round() as u8,
    )
}

fn paint_secondary_bars(
    cmds: &mut Vec<DrawCmd>,
    chart: &ChartModel,
    plot: Rect,
    vmin: f64,
    vmax: f64,
    n_cat: usize,
) {
    let series: Vec<(usize, &ChartSeries)> = chart
        .series
        .iter()
        .enumerate()
        .filter(|(_, s)| {
            s.use_secondary_axis == Some(true)
                && !matches!(
                    s.series_type.as_deref(),
                    Some("line" | "lineMarker" | "paretoLine")
                )
        })
        .collect();
    if series.is_empty() {
        return;
    }
    let primary_bars = chart
        .series
        .iter()
        .filter(|s| {
            s.use_secondary_axis != Some(true)
                && !matches!(
                    s.series_type.as_deref(),
                    Some("line" | "lineMarker" | "paretoLine")
                )
        })
        .count()
        .max(1);
    let gap = chart.bar_gap_width.unwrap_or(150) as f32 / 100.0;
    let n_series = (primary_bars + series.len()) as f32;
    let slot = plot.width / n_cat as f32;
    let bar_w = (slot / (n_series + gap.max(0.0))).max(1.0);
    let cluster = n_series * bar_w;
    for (si, (src_i, ser)) in series.iter().enumerate() {
        for cat in 0..n_cat {
            let val = ser.values.get(cat).copied().flatten().unwrap_or(0.0);
            let color = series_fill(chart, ser, *src_i, cat);
            let x = plot.origin.x
                + cat as f32 * slot
                + (slot - cluster) * 0.5
                + (primary_bars + si) as f32 * bar_w;
            let y0 = map_value(0.0, vmin, vmax, plot.bottom(), plot.origin.y, chart, false);
            let y1 = map_value(val, vmin, vmax, plot.bottom(), plot.origin.y, chart, false);
            cmds.push(DrawCmd::FillRect {
                rect: Rect::new(x, y0.min(y1), bar_w, (y1 - y0).abs().max(0.5)),
                color,
            });
        }
    }
}

fn paint_pareto(
    cmds: &mut Vec<DrawCmd>,
    chart: &ChartModel,
    plot: Rect,
    vmin: f64,
    vmax: f64,
    measurer: &dyn TextMeasurer,
) {
    let Some((src_i, ser)) = chart.series.iter().enumerate().find(|(_, s)| {
        !matches!(
            s.series_type.as_deref(),
            Some("line" | "lineMarker" | "paretoLine")
        )
    }) else {
        return;
    };
    let cats = categories(chart);
    let mut rows: Vec<(usize, f64, String)> = ser
        .values
        .iter()
        .enumerate()
        .map(|(i, v)| {
            (
                i,
                v.unwrap_or(0.0),
                cats.get(i).cloned().unwrap_or_else(|| (i + 1).to_string()),
            )
        })
        .collect();
    rows.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    let n = rows.len().max(1);
    let slot = plot.width / n as f32;
    let bar_w = slot * 0.72;
    let color = series_fill(chart, ser, src_i, 0);
    let total: f64 = rows.iter().map(|r| r.1.max(0.0)).sum::<f64>().max(1e-9);
    let mut run = 0.0;
    let mut pts = Vec::new();
    for (i, (_, val, _)) in rows.iter().enumerate() {
        let x = plot.origin.x + i as f32 * slot + (slot - bar_w) * 0.5;
        let y0 = map_value(0.0, vmin, vmax, plot.bottom(), plot.origin.y, chart, false);
        let y1 = map_value(*val, vmin, vmax, plot.bottom(), plot.origin.y, chart, false);
        let rect = Rect::new(x, y0.min(y1), bar_w, (y1 - y0).abs().max(0.5));
        cmds.push(DrawCmd::FillRect { rect, color });
        if wants_label(chart, ser) || chart.show_data_labels {
            let text = format_plain(*val);
            paint_data_label(cmds, measurer, chart, &text, rect, false);
        }
        run += val.max(0.0);
        let pct = run / total * 100.0;
        let px = plot.origin.x + (i as f32 + 0.5) * slot;
        let py = map_linear(pct, 0.0, 100.0, plot.bottom(), plot.origin.y);
        pts.push(Some(Point { x: px, y: py }));
    }
    let line_color = palette_color(chart, 1);
    stroke_series(cmds, &pts, line_color, 1.5, false);
    for p in pts.iter().flatten() {
        cmds.push(DrawCmd::FillPath {
            segs: circle_path(p.x, p.y, 2.5),
            color: line_color,
        });
    }
}

fn paint_pareto_axis(
    cmds: &mut Vec<DrawCmd>,
    plot: Rect,
    ticks: &[f64],
    measurer: &dyn TextMeasurer,
) {
    cmds.push(DrawCmd::Line {
        from: Point {
            x: plot.right(),
            y: plot.origin.y,
        },
        to: Point {
            x: plot.right(),
            y: plot.bottom(),
        },
        color: AXIS,
        width: 0.75,
    });
    let font = FontSpec::new("Calibri", 9.0, false, false);
    for t in ticks {
        let y = map_linear(*t, 0.0, 100.0, plot.bottom(), plot.origin.y);
        let label = format!("{:.0}%", t);
        cmds.push(DrawCmd::Text(TextRun {
            text: label,
            origin: Point {
                x: plot.right() + 4.0,
                y: y + 3.0,
            },
            font_family: font.family.clone(),
            font_size: font.size,
            bold: false,
            italic: false,
            color: AXIS,
            underline: false,
            rotation_deg: 0.0,
        }));
    }
    let _ = measurer;
}

fn paint_secondary_cats(
    cmds: &mut Vec<DrawCmd>,
    chart: &ChartModel,
    plot: Rect,
    measurer: &dyn TextMeasurer,
) {
    let cats = chart
        .series
        .iter()
        .find(|s| s.use_secondary_axis == Some(true))
        .and_then(|s| s.categories.clone())
        .unwrap_or_else(|| chart.categories.clone());
    if cats.is_empty() {
        return;
    }
    cmds.push(DrawCmd::Line {
        from: Point {
            x: plot.origin.x,
            y: plot.origin.y,
        },
        to: Point {
            x: plot.right(),
            y: plot.origin.y,
        },
        color: AXIS,
        width: 0.75,
    });
    let font = axis_font(chart, true);
    let n = cats.len().max(1);
    for (i, cat) in cats.iter().enumerate() {
        let tw = measurer.measure(cat, &font);
        let x = plot.origin.x + (i as f32 + 0.5) * plot.width / n as f32 - tw * 0.5;
        cmds.push(DrawCmd::Text(TextRun {
            text: cat.clone(),
            origin: Point {
                x,
                y: plot.origin.y - 3.0,
            },
            font_family: font.family.clone(),
            font_size: font.size,
            bold: font.bold,
            italic: font.italic,
            color: AXIS,
            underline: false,
            rotation_deg: 0.0,
        }));
    }
}

fn paint_bar_trendlines(
    cmds: &mut Vec<DrawCmd>,
    chart: &ChartModel,
    plot: Rect,
    vmin: f64,
    vmax: f64,
    n_cat: usize,
    secondary: Option<(f64, f64)>,
) {
    for ser in &chart.series {
        if matches!(
            ser.series_type.as_deref(),
            Some("line" | "lineMarker" | "paretoLine")
        ) {
            continue;
        }
        let Some(lines) = ser.trend_lines.as_ref() else {
            continue;
        };
        let (lo, hi) = if ser.use_secondary_axis == Some(true) {
            secondary.unwrap_or((vmin, vmax))
        } else {
            (vmin, vmax)
        };
        for trend in lines {
            paint_trendline(cmds, ser, trend, plot, lo, hi, n_cat, chart);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_lines(
    cmds: &mut Vec<DrawCmd>,
    chart: &ChartModel,
    plot: Rect,
    vmin: f64,
    vmax: f64,
    family: Family,
    secondary_only: bool,
    measurer: &dyn TextMeasurer,
) {
    let stacked = matches!(family, Family::StackedLine | Family::StackedLinePct);
    let pct = family == Family::StackedLinePct;
    let n_cat = categories(chart).len().max(series_len(chart)).max(1);
    let series: Vec<(usize, &ChartSeries)> = chart
        .series
        .iter()
        .enumerate()
        .filter(|(_, s)| {
            let is_line = matches!(
                s.series_type.as_deref(),
                Some("line" | "lineMarker" | "paretoLine")
            );
            if secondary_only {
                is_line || (s.use_secondary_axis == Some(true) && s.series_type.is_none())
            } else {
                true
            }
        })
        .collect();
    let stacks = stacked_matrix(chart, &series, pct);
    for (si, (src_i, ser)) in series.iter().enumerate() {
        if ser.line_hidden == Some(true) && ser.show_marker != Some(true) {
            continue;
        }
        let color = series_line(chart, ser, *src_i);
        let mut pts = Vec::new();
        for cat in 0..n_cat {
            let val = if stacked {
                stacks
                    .get(si)
                    .and_then(|r| r.get(cat))
                    .map(|(base, v)| base + v)
                    .unwrap_or(0.0)
            } else {
                match ser.values.get(cat).copied().flatten() {
                    Some(v) => v,
                    None => {
                        if chart.disp_blanks_as.as_deref() == Some("zero") {
                            0.0
                        } else {
                            pts.push(None);
                            continue;
                        }
                    }
                }
            };
            let x = cat_center_x(chart, plot, cat, n_cat);
            let y = map_value(val, vmin, vmax, plot.bottom(), plot.origin.y, chart, false);
            pts.push(Some(Point { x, y }));
            if wants_label(chart, ser) {
                let text = label_text(chart, ser, cat, val, pct);
                let rect = Rect::new(x - 8.0, y - 12.0, 16.0, 10.0);
                paint_data_label(cmds, measurer, chart, &text, rect, false);
            }
        }
        if ser.line_hidden != Some(true) {
            stroke_series(cmds, &pts, color, line_width(ser), ser.smooth == Some(true));
        }
        if ser
            .show_marker
            .unwrap_or(chart.chart_type.contains("Marker") || secondary_only)
            || ser.marker_symbol.is_some()
        {
            for p in pts.iter().flatten() {
                paint_marker(cmds, *p, color, ser);
            }
        }
        if let Some(lines) = ser.trend_lines.as_ref() {
            for trend in lines {
                paint_trendline(cmds, ser, trend, plot, vmin, vmax, n_cat, chart);
            }
        }
    }
}

fn paint_areas(
    cmds: &mut Vec<DrawCmd>,
    chart: &ChartModel,
    plot: Rect,
    vmin: f64,
    vmax: f64,
    family: Family,
) {
    let stacked = matches!(family, Family::StackedArea | Family::StackedAreaPct);
    let pct = family == Family::StackedAreaPct;
    let n_cat = categories(chart).len().max(series_len(chart)).max(1);
    let series: Vec<(usize, &ChartSeries)> = chart.series.iter().enumerate().collect();
    let stacks = stacked_matrix(chart, &series, pct);
    for (si, (src_i, ser)) in series.iter().enumerate() {
        let color = series_fill(chart, ser, *src_i, 0);
        let mut top = Vec::new();
        let mut bot = Vec::new();
        for cat in 0..n_cat {
            let (base, val) = if stacked {
                stacks
                    .get(si)
                    .and_then(|r| r.get(cat))
                    .copied()
                    .unwrap_or((0.0, 0.0))
            } else {
                (0.0, ser.values.get(cat).copied().flatten().unwrap_or(0.0))
            };
            let x = cat_center_x(chart, plot, cat, n_cat);
            let y_top = map_value(
                base + val,
                vmin,
                vmax,
                plot.bottom(),
                plot.origin.y,
                chart,
                false,
            );
            let y_bot = map_value(base, vmin, vmax, plot.bottom(), plot.origin.y, chart, false);
            top.push(Point { x, y: y_top });
            bot.push(Point { x, y: y_bot });
        }
        if top.len() >= 2 {
            let mut segs = vec![PathSeg::MoveTo(top[0])];
            for p in top.iter().skip(1) {
                segs.push(PathSeg::LineTo(*p));
            }
            for p in bot.iter().rev() {
                segs.push(PathSeg::LineTo(*p));
            }
            segs.push(PathSeg::Close);
            cmds.push(DrawCmd::FillPath { segs, color });
        }
    }
}

fn paint_scatter(
    cmds: &mut Vec<DrawCmd>,
    chart: &ChartModel,
    plot: Rect,
    vmin: f64,
    vmax: f64,
    measurer: &dyn TextMeasurer,
) {
    let (xmin, xmax, _, _) = scatter_x_scale(chart);
    for (si, ser) in chart.series.iter().enumerate() {
        let color = series_line(chart, ser, si);
        let mut pts = Vec::new();
        for (i, yv) in ser.values.iter().enumerate() {
            let Some(y) = *yv else { continue };
            let xval = ser
                .categories
                .as_ref()
                .and_then(|c| c.get(i))
                .or_else(|| chart.categories.get(i))
                .and_then(|s| s.parse::<f64>().ok())
                .unwrap_or(i as f64 + 1.0);
            let x = map_value(xval, xmin, xmax, plot.origin.x, plot.right(), chart, true);
            let yy = map_value(y, vmin, vmax, plot.bottom(), plot.origin.y, chart, false);
            pts.push(Some(Point { x, y: yy }));
            if wants_label(chart, ser) {
                let text = label_text(chart, ser, i, y, false);
                paint_data_label(
                    cmds,
                    measurer,
                    chart,
                    &text,
                    Rect::new(x - 8.0, yy - 12.0, 16.0, 10.0),
                    false,
                );
            }
        }
        let draw_line = ser.line_hidden != Some(true)
            && chart.scatter_style.as_deref() != Some("marker")
            && chart.scatter_style.as_deref() != Some("none");
        if draw_line {
            stroke_series(cmds, &pts, color, line_width(ser), ser.smooth == Some(true));
        }
        if ser.show_marker.unwrap_or(true) {
            for p in pts.iter().flatten() {
                paint_marker(cmds, *p, color, ser);
            }
        }
        if let Some(lines) = ser.trend_lines.as_ref() {
            let n = ser.values.len().max(1);
            for trend in lines {
                paint_trendline(cmds, ser, trend, plot, vmin, vmax, n, chart);
            }
        }
    }
}

fn paint_waterfall(
    cmds: &mut Vec<DrawCmd>,
    chart: &ChartModel,
    plot: Rect,
    vmin: f64,
    vmax: f64,
    measurer: &dyn TextMeasurer,
) {
    let Some(ser) = chart.series.first() else {
        return;
    };
    let n = ser.values.len().max(1);
    let slot = plot.width / n as f32;
    let bar_w = slot * 0.6;
    let mut run = 0.0;
    for (i, v) in ser.values.iter().enumerate() {
        let val = v.unwrap_or(0.0);
        let total = chart.subtotal_indices.contains(&(i as u32));
        let (base, top) = if total {
            (0.0, if val == 0.0 { run } else { val })
        } else if val >= 0.0 {
            (run, run + val)
        } else {
            (run + val, run)
        };
        if !total {
            run += val;
        } else {
            run = top;
        }
        let x = plot.origin.x + i as f32 * slot + (slot - bar_w) * 0.5;
        let y0 = map_value(base, vmin, vmax, plot.bottom(), plot.origin.y, chart, false);
        let y1 = map_value(top, vmin, vmax, plot.bottom(), plot.origin.y, chart, false);
        let color = if total {
            series_fill(chart, ser, 0, i)
        } else if val < 0.0 {
            Color::rgb(0x5B, 0x9B, 0xD5)
        } else {
            series_fill(chart, ser, 0, i)
        };
        let rect = Rect::new(x, y0.min(y1), bar_w, (y1 - y0).abs().max(0.5));
        cmds.push(DrawCmd::FillRect { rect, color });
        if wants_label(chart, ser) || chart.show_data_labels {
            let text = format_axis(chart, if total { top } else { val }, false);
            paint_data_label(cmds, measurer, chart, &text, rect, false);
        }
    }
}

fn paint_histogram(
    cmds: &mut Vec<DrawCmd>,
    chart: &ChartModel,
    plot: Rect,
    vmin: f64,
    vmax: f64,
    measurer: &dyn TextMeasurer,
) {
    let Some(ser) = chart.series.first() else {
        return;
    };
    let plan = histogram_plan(chart);
    if plan.counts.is_empty() {
        return;
    }
    let bins = plan.counts.len();
    let slot = plot.width / bins as f32;
    for (i, c) in plan.counts.iter().enumerate() {
        let x = plot.origin.x + i as f32 * slot;
        let y = map_value(*c, vmin, vmax, plot.bottom(), plot.origin.y, chart, false);
        let rect = Rect::new(x, y, slot.max(1.0), (plot.bottom() - y).max(0.5));
        cmds.push(DrawCmd::FillRect {
            rect,
            color: series_fill(chart, ser, 0, i),
        });
        if wants_label(chart, ser) || chart.show_data_labels {
            let text = format_plain(*c);
            paint_data_label(cmds, measurer, chart, &text, rect, false);
        }
    }
}

fn paint_pie(
    cmds: &mut Vec<DrawCmd>,
    chart: &ChartModel,
    rect: Rect,
    measurer: &dyn TextMeasurer,
    family: Family,
) {
    let title_h = title_band(chart);
    if title_h > 0.0 {
        paint_title(cmds, chart, rect, measurer);
    }
    let legend = legend_side(chart);
    let legend_h = if matches!(legend, LegendSide::Bottom | LegendSide::Top) {
        18.0
    } else {
        0.0
    };
    let plot = Rect::new(
        rect.origin.x + 8.0,
        rect.origin.y + title_h + 4.0,
        rect.width - 16.0,
        (rect.height - title_h - legend_h - 10.0).max(12.0),
    );
    let cx = plot.origin.x + plot.width * 0.5;
    let cy = plot.origin.y + plot.height * 0.5;
    let radius = (plot.width.min(plot.height) * 0.42).max(8.0);
    let hole = if family == Family::Doughnut {
        radius * (chart.hole_size.unwrap_or(50) as f32 / 100.0)
    } else {
        0.0
    };
    let series_list: Vec<&ChartSeries> = if family == Family::Doughnut {
        chart.series.iter().collect()
    } else {
        chart.series.iter().take(1).collect()
    };
    let rings = series_list.len().max(1) as f32;
    for (si, ser) in series_list.iter().enumerate() {
        let outer = radius - si as f32 * (radius - hole) / rings;
        let inner = if family == Family::Doughnut {
            (outer - (radius - hole) / rings).max(hole)
        } else {
            0.0
        };
        let values: Vec<f64> = ser
            .values
            .iter()
            .map(|v| v.unwrap_or(0.0).max(0.0))
            .collect();
        let slices = pie_slices(&values, chart.first_slice_angle.unwrap_or(0) as f32);
        let total: f64 = values.iter().sum();
        for (i, slice) in slices.iter().enumerate() {
            let color = pie_color(chart, ser, si, i);
            let segs = ring_slice(cx, cy, outer, inner, slice.0, slice.1);
            cmds.push(DrawCmd::FillPath { segs, color });
            if wants_label(chart, ser) || chart.show_data_labels {
                let mid = (slice.0 + slice.1) * 0.5;
                let (lx, ly) = polar(cx, cy, (outer + inner) * 0.55, mid);
                let pct = if total > 0.0 {
                    values[i] / total * 100.0
                } else {
                    0.0
                };
                let mut text = String::new();
                let labels = ser.series_data_labels.as_ref();
                if labels.map(|l| l.show_cat_name).unwrap_or(false) {
                    if let Some(cat) = chart.categories.get(i) {
                        text.push_str(cat);
                    }
                }
                if labels
                    .map(|l| l.show_percent)
                    .unwrap_or(chart.show_data_labels)
                    || text.is_empty()
                {
                    if !text.is_empty() {
                        text.push(' ');
                    }
                    text.push_str(&format!("{pct:.0}%"));
                }
                if labels.map(|l| l.show_val).unwrap_or(false) {
                    if !text.is_empty() {
                        text.push(' ');
                    }
                    text.push_str(&format_axis(chart, values[i], false));
                }
                let font = FontSpec::new(body_font(chart), 8.0, false, false);
                let tw = measurer.measure(&text, &font);
                cmds.push(DrawCmd::Text(TextRun {
                    text,
                    origin: Point {
                        x: lx - tw * 0.5,
                        y: ly + 3.0,
                    },
                    font_family: font.family,
                    font_size: font.size,
                    bold: false,
                    italic: false,
                    color: Color::BLACK,
                    underline: false,
                    rotation_deg: 0.0,
                }));
            }
        }
    }
    if chart.show_legend {
        paint_legend(cmds, chart, rect, plot, legend, measurer);
    }
}

fn paint_box(cmds: &mut Vec<DrawCmd>, chart: &ChartModel, rect: Rect, measurer: &dyn TextMeasurer) {
    paint_cartesian(cmds, chart, rect, measurer, Family::Column);
    let Some(boxw) = chart.chartex_box.as_ref() else {
        return;
    };
    // Overlay boxes on the already painted cartesian frame by re-deriving plot.
    let title_h = title_band(chart);
    let plot = Rect::new(
        rect.origin.x + 36.0,
        rect.origin.y + title_h + 8.0,
        (rect.width - 48.0).max(12.0),
        (rect.height - title_h - 28.0).max(12.0),
    );
    let (vmin, vmax, _, _) = value_scale(chart, Family::Column, false);
    let n_cat = boxw.categories.len().max(boxw.series.len()).max(1);
    let slot = plot.width / n_cat as f32;
    for (si, ser) in boxw.series.iter().enumerate() {
        let color = parse_color(ser.color.as_deref(), palette_color(chart, si));
        for (ci, samples) in ser.values_by_category.iter().enumerate() {
            if samples.is_empty() {
                continue;
            }
            let stats = quartiles(samples, ser.quartile_method == "inclusive");
            let cat = if boxw.one_box_per_series { si } else { ci };
            let x = plot.origin.x + cat as f32 * slot + slot * 0.25;
            let w = slot * 0.5 / boxw.series.len().max(1) as f32;
            let x = x + si as f32 * w;
            let y_q1 = map_value(
                stats.q1,
                vmin,
                vmax,
                plot.bottom(),
                plot.origin.y,
                chart,
                false,
            );
            let y_q3 = map_value(
                stats.q3,
                vmin,
                vmax,
                plot.bottom(),
                plot.origin.y,
                chart,
                false,
            );
            let y_med = map_value(
                stats.median,
                vmin,
                vmax,
                plot.bottom(),
                plot.origin.y,
                chart,
                false,
            );
            let y_lo = map_value(
                stats.whisker_lo,
                vmin,
                vmax,
                plot.bottom(),
                plot.origin.y,
                chart,
                false,
            );
            let y_hi = map_value(
                stats.whisker_hi,
                vmin,
                vmax,
                plot.bottom(),
                plot.origin.y,
                chart,
                false,
            );
            cmds.push(DrawCmd::FillRect {
                rect: Rect::new(x, y_q3.min(y_q1), w.max(4.0), (y_q1 - y_q3).abs().max(1.0)),
                color,
            });
            cmds.push(DrawCmd::StrokeRect {
                rect: Rect::new(x, y_q3.min(y_q1), w.max(4.0), (y_q1 - y_q3).abs().max(1.0)),
                color: Color::BLACK,
                width: 0.75,
            });
            cmds.push(DrawCmd::Line {
                from: Point { x, y: y_med },
                to: Point {
                    x: x + w.max(4.0),
                    y: y_med,
                },
                color: Color::BLACK,
                width: 1.0,
            });
            let mid = x + w.max(4.0) * 0.5;
            cmds.push(DrawCmd::Line {
                from: Point { x: mid, y: y_hi },
                to: Point {
                    x: mid,
                    y: y_q3.min(y_q1),
                },
                color: Color::BLACK,
                width: 0.75,
            });
            cmds.push(DrawCmd::Line {
                from: Point {
                    x: mid,
                    y: y_q3.max(y_q1),
                },
                to: Point { x: mid, y: y_lo },
                color: Color::BLACK,
                width: 0.75,
            });
            if ser.mean_marker {
                let y = map_value(
                    stats.mean,
                    vmin,
                    vmax,
                    plot.bottom(),
                    plot.origin.y,
                    chart,
                    false,
                );
                cmds.push(DrawCmd::Line {
                    from: Point {
                        x: mid - 3.0,
                        y: y - 3.0,
                    },
                    to: Point {
                        x: mid + 3.0,
                        y: y + 3.0,
                    },
                    color: Color::BLACK,
                    width: 0.9,
                });
                cmds.push(DrawCmd::Line {
                    from: Point {
                        x: mid - 3.0,
                        y: y + 3.0,
                    },
                    to: Point {
                        x: mid + 3.0,
                        y: y - 3.0,
                    },
                    color: Color::BLACK,
                    width: 0.9,
                });
            }
        }
    }
}

fn paint_treemap(
    cmds: &mut Vec<DrawCmd>,
    chart: &ChartModel,
    rect: Rect,
    measurer: &dyn TextMeasurer,
) {
    let title_h = title_band(chart);
    if title_h > 0.0 {
        paint_title(cmds, chart, rect, measurer);
    }
    let plot = Rect::new(
        rect.origin.x + 6.0,
        rect.origin.y + title_h + 4.0,
        rect.width - 12.0,
        (rect.height - title_h - 10.0).max(12.0),
    );
    let rows = chart
        .chartex_treemap
        .as_ref()
        .map(|t| t.rows.as_slice())
        .unwrap_or(&[]);
    if rows.is_empty() {
        return;
    }
    let total: f64 = rows.iter().map(|r| r.size.max(0.0)).sum::<f64>().max(1e-9);
    let mut x = plot.origin.x;
    for (i, row) in rows.iter().enumerate() {
        let w = plot.width * (row.size.max(0.0) / total) as f32;
        let color = palette_color(chart, i);
        cmds.push(DrawCmd::FillRect {
            rect: Rect::new(x, plot.origin.y, w.max(0.5), plot.height),
            color,
        });
        cmds.push(DrawCmd::StrokeRect {
            rect: Rect::new(x, plot.origin.y, w.max(0.5), plot.height),
            color: Color::WHITE,
            width: 0.75,
        });
        if w > 18.0 {
            let label = row.path.last().cloned().unwrap_or_default();
            let font = FontSpec::new(body_font(chart), 7.0, false, false);
            cmds.push(DrawCmd::Text(TextRun {
                text: label,
                origin: Point {
                    x: x + 2.0,
                    y: plot.origin.y + 10.0,
                },
                font_family: font.family,
                font_size: font.size,
                bold: false,
                italic: false,
                color: Color::WHITE,
                underline: false,
                rotation_deg: 0.0,
            }));
            let _ = measurer;
        }
        x += w;
    }
}

fn paint_sunburst(
    cmds: &mut Vec<DrawCmd>,
    chart: &ChartModel,
    rect: Rect,
    measurer: &dyn TextMeasurer,
) {
    let title_h = title_band(chart);
    if title_h > 0.0 {
        paint_title(cmds, chart, rect, measurer);
    }
    let rows = chart
        .chartex_sunburst
        .as_ref()
        .map(|s| s.rows.as_slice())
        .unwrap_or(&[]);
    if rows.is_empty() {
        return;
    }
    let cx = rect.origin.x + rect.width * 0.5;
    let cy = rect.origin.y + title_h + (rect.height - title_h) * 0.5;
    let radius = ((rect.width.min(rect.height - title_h)) * 0.42).max(10.0);
    let depth = rows.iter().map(|r| r.path.len()).max().unwrap_or(1).max(1);
    let total: f64 = rows.iter().map(|r| r.size.max(0.0)).sum::<f64>().max(1e-9);
    let ring = radius / depth as f32;
    // Paint outer leaves as slices; inner rings reuse parent labels.
    let mut angle = 0.0_f32;
    for (i, row) in rows.iter().enumerate() {
        let sweep = (row.size.max(0.0) / total) as f32 * 360.0;
        for level in 0..row.path.len() {
            let inner = level as f32 * ring;
            let outer = inner + ring - 1.0;
            let segs = ring_slice(cx, cy, outer, inner, angle, angle + sweep);
            cmds.push(DrawCmd::FillPath {
                segs,
                color: palette_color(chart, level * 3 + i),
            });
        }
        angle += sweep;
    }
    let _ = measurer;
}

fn paint_funnel(
    cmds: &mut Vec<DrawCmd>,
    chart: &ChartModel,
    rect: Rect,
    measurer: &dyn TextMeasurer,
) {
    let title_h = title_band(chart);
    if title_h > 0.0 {
        paint_title(cmds, chart, rect, measurer);
    }
    let Some(ser) = chart.series.first() else {
        return;
    };
    let n = ser.values.len().max(1);
    let plot = Rect::new(
        rect.origin.x + 16.0,
        rect.origin.y + title_h + 8.0,
        rect.width - 32.0,
        (rect.height - title_h - 16.0).max(12.0),
    );
    let max = ser
        .values
        .iter()
        .copied()
        .flatten()
        .fold(0.0_f64, f64::max)
        .max(1.0);
    let slot = plot.height / n as f32;
    for (i, v) in ser.values.iter().enumerate() {
        let val = v.unwrap_or(0.0);
        let w = plot.width * (val / max) as f32;
        let x = plot.origin.x + (plot.width - w) * 0.5;
        let y = plot.origin.y + i as f32 * slot + 1.0;
        let rect_bar = Rect::new(x, y, w.max(1.0), (slot - 2.0).max(1.0));
        cmds.push(DrawCmd::FillRect {
            rect: rect_bar,
            color: series_fill(chart, ser, 0, i),
        });
        let text = format_axis(chart, val, false);
        paint_data_label(cmds, measurer, chart, &text, rect_bar, true);
    }
}

fn paint_region_fallback(
    cmds: &mut Vec<DrawCmd>,
    chart: &ChartModel,
    rect: Rect,
    measurer: &dyn TextMeasurer,
) {
    // Geographic outlines are not in the model; shade a labelled list instead.
    let title_h = title_band(chart);
    if title_h > 0.0 {
        paint_title(cmds, chart, rect, measurer);
    }
    let rows = chart
        .chartex_region_map
        .as_ref()
        .map(|m| m.rows.as_slice())
        .unwrap_or(&[]);
    let max = rows.iter().filter_map(|r| r.value).fold(1.0_f64, f64::max);
    let font = FontSpec::new(body_font(chart), 8.0, false, false);
    for (i, row) in rows.iter().enumerate() {
        let y = rect.origin.y + title_h + 8.0 + i as f32 * 12.0;
        let t = row.value.unwrap_or(0.0) / max;
        let color = Color::rgb(
            (255.0 * (1.0 - t as f32 * 0.6)) as u8,
            (255.0 * (1.0 - t as f32 * 0.2)) as u8,
            255,
        );
        cmds.push(DrawCmd::FillRect {
            rect: Rect::new(rect.origin.x + 8.0, y, 10.0, 10.0),
            color,
        });
        cmds.push(DrawCmd::Text(TextRun {
            text: format!(
                "{} {}",
                row.label,
                row.value.map(|v| format!("{v:.0}")).unwrap_or_default()
            ),
            origin: Point {
                x: rect.origin.x + 22.0,
                y: y + 9.0,
            },
            font_family: font.family.clone(),
            font_size: font.size,
            bold: false,
            italic: false,
            color: Color::BLACK,
            underline: false,
            rotation_deg: 0.0,
        }));
        let _ = measurer;
    }
}

fn paint_title(
    cmds: &mut Vec<DrawCmd>,
    chart: &ChartModel,
    rect: Rect,
    measurer: &dyn TextMeasurer,
) {
    let Some(title) = chart.title.as_deref().filter(|t| !t.is_empty()) else {
        if chart.title_present {
            return;
        }
        return;
    };
    let size = chart
        .title_font_size_hpt
        .map(|h| h as f32 / 100.0)
        .unwrap_or(12.0);
    let font = FontSpec::new(
        chart
            .title_font_face
            .as_deref()
            .or(chart.theme_major_font_latin.as_deref())
            .unwrap_or("Calibri"),
        size,
        chart.title_font_bold.unwrap_or(true),
        chart.title_font_italic.unwrap_or(false),
    );
    let tw = measurer.measure(title, &font);
    cmds.push(DrawCmd::Text(TextRun {
        text: title.to_string(),
        origin: Point {
            x: rect.origin.x + (rect.width - tw) * 0.5,
            y: rect.origin.y + size + 4.0,
        },
        font_family: font.family,
        font_size: font.size,
        bold: font.bold,
        italic: font.italic,
        color: parse_color(chart.title_font_color.as_deref(), Color::BLACK),
        underline: false,
        rotation_deg: 0.0,
    }));
}

#[allow(clippy::too_many_arguments)]
fn paint_axes(
    cmds: &mut Vec<DrawCmd>,
    chart: &ChartModel,
    plot: Rect,
    vmin: f64,
    vmax: f64,
    ticks: &[f64],
    cats: &[String],
    horizontal: bool,
    cat_rotate: bool,
    measurer: &dyn TextMeasurer,
) {
    let axis_color = parse_color(chart.val_axis_line_color.as_deref(), AXIS);
    if !chart.val_axis_line_hidden {
        if horizontal {
            cmds.push(DrawCmd::Line {
                from: Point {
                    x: plot.origin.x,
                    y: plot.bottom(),
                },
                to: Point {
                    x: plot.right(),
                    y: plot.bottom(),
                },
                color: axis_color,
                width: 0.75,
            });
        } else {
            cmds.push(DrawCmd::Line {
                from: Point {
                    x: plot.origin.x,
                    y: plot.origin.y,
                },
                to: Point {
                    x: plot.origin.x,
                    y: plot.bottom(),
                },
                color: axis_color,
                width: 0.75,
            });
        }
    }
    if !chart.cat_axis_line_hidden {
        cmds.push(DrawCmd::Line {
            from: Point {
                x: plot.origin.x,
                y: plot.bottom(),
            },
            to: Point {
                x: plot.right(),
                y: plot.bottom(),
            },
            color: parse_color(chart.cat_axis_line_color.as_deref(), AXIS),
            width: 0.75,
        });
    }
    let tick_font = axis_font(chart, false);
    if !chart.val_axis_hidden && chart.val_axis_tick_label_pos.as_deref() != Some("none") {
        for t in ticks {
            let label = format_axis(chart, *t, false);
            let tw = measurer.measure(&label, &tick_font);
            if horizontal {
                let x = map_value(*t, vmin, vmax, plot.origin.x, plot.right(), chart, false);
                cmds.push(DrawCmd::Text(TextRun {
                    text: label,
                    origin: Point {
                        x: x - tw * 0.5,
                        y: plot.bottom() + 11.0,
                    },
                    font_family: tick_font.family.clone(),
                    font_size: tick_font.size,
                    bold: tick_font.bold,
                    italic: tick_font.italic,
                    color: parse_color(chart.val_axis_font_color.as_deref(), AXIS),
                    underline: false,
                    rotation_deg: 0.0,
                }));
            } else {
                let y = map_value(*t, vmin, vmax, plot.bottom(), plot.origin.y, chart, false);
                cmds.push(DrawCmd::Line {
                    from: Point {
                        x: plot.origin.x - 3.0,
                        y,
                    },
                    to: Point {
                        x: plot.origin.x,
                        y,
                    },
                    color: axis_color,
                    width: 0.75,
                });
                cmds.push(DrawCmd::Text(TextRun {
                    text: label,
                    origin: Point {
                        x: plot.origin.x - 5.0 - tw,
                        y: y + 3.0,
                    },
                    font_family: tick_font.family.clone(),
                    font_size: tick_font.size,
                    bold: tick_font.bold,
                    italic: tick_font.italic,
                    color: parse_color(chart.val_axis_font_color.as_deref(), AXIS),
                    underline: false,
                    rotation_deg: 0.0,
                }));
            }
        }
    }
    if chart.cat_axis_hidden || chart.cat_axis_tick_label_pos.as_deref() == Some("none") {
        return;
    }
    let cat_font = axis_font(chart, true);
    let date_ticks = if !horizontal && uses_date_axis(chart) {
        date_axis_ticks(chart)
    } else {
        Vec::new()
    };
    let date_axis_labels = !date_ticks.is_empty();
    let labels: Vec<(f32, String)> = if date_axis_labels {
        date_ticks
            .into_iter()
            .map(|(serial, label)| (date_serial_x(chart, plot, serial), label))
            .collect()
    } else {
        let n = cats.len().max(1);
        let skip = chart.cat_axis_tick_label_skip.unwrap_or(1).max(1) as usize;
        cats.iter()
            .enumerate()
            .filter(|(i, _)| i % skip == 0)
            .map(|(i, cat)| {
                let x = if horizontal {
                    0.0
                } else {
                    cat_center_x(chart, plot, i, n)
                };
                (x, cat.clone())
            })
            .collect()
    };
    let n = cats.len().max(1);
    for (i, (x, cat)) in labels.iter().enumerate() {
        if horizontal {
            let y = plot.origin.y + (i as f32 + 0.5) * plot.height / n as f32;
            let tw = measurer.measure(cat, &cat_font);
            cmds.push(DrawCmd::Text(TextRun {
                text: cat.clone(),
                origin: Point {
                    x: plot.origin.x - 5.0 - tw,
                    y: y + 3.0,
                },
                font_family: cat_font.family.clone(),
                font_size: cat_font.size,
                bold: cat_font.bold,
                italic: cat_font.italic,
                color: parse_color(chart.cat_axis_font_color.as_deref(), AXIS),
                underline: false,
                rotation_deg: 0.0,
            }));
        } else {
            let tw = measurer.measure(cat, &cat_font);
            let authored = chart
                .cat_axis_label_rotation
                .map(|r| r as f32 / 60000.0)
                .unwrap_or(0.0);
            let rot = if authored.abs() > 0.5 {
                authored
            } else if chart.chart_type == "histogram" {
                0.0
            } else if date_axis_labels {
                -90.0
            } else if cat_rotate {
                -45.0
            } else {
                0.0
            };
            let stagger = if chart.chart_type == "histogram" && i % 2 == 1 {
                12.0
            } else {
                0.0
            };
            cmds.push(DrawCmd::Text(TextRun {
                text: cat.clone(),
                origin: Point {
                    x: if rot.abs() > 1.0 { *x } else { *x - tw * 0.5 },
                    y: plot.bottom() + 12.0 + stagger,
                },
                font_family: cat_font.family.clone(),
                font_size: cat_font.size,
                bold: cat_font.bold,
                italic: cat_font.italic,
                color: parse_color(chart.cat_axis_font_color.as_deref(), AXIS),
                underline: false,
                rotation_deg: rot,
            }));
        }
    }
}

fn paint_value_grid(
    cmds: &mut Vec<DrawCmd>,
    chart: &ChartModel,
    plot: Rect,
    vmin: f64,
    vmax: f64,
    ticks: &[f64],
    horizontal: bool,
) {
    let major = chart.val_axis_major_gridlines.unwrap_or(true);
    let color = parse_color(chart.val_axis_gridline_color.as_deref(), GRID);
    let width = chart
        .val_axis_gridline_width_emu
        .map(|e| (e as f32 / EMU_PER_PT).max(0.4))
        .unwrap_or(0.6);
    if major {
        for t in ticks {
            if horizontal {
                let x = map_value(*t, vmin, vmax, plot.origin.x, plot.right(), chart, false);
                cmds.push(DrawCmd::Line {
                    from: Point {
                        x,
                        y: plot.origin.y,
                    },
                    to: Point {
                        x,
                        y: plot.bottom(),
                    },
                    color,
                    width,
                });
            } else {
                let y = map_value(*t, vmin, vmax, plot.bottom(), plot.origin.y, chart, false);
                cmds.push(DrawCmd::Line {
                    from: Point {
                        x: plot.origin.x,
                        y,
                    },
                    to: Point { x: plot.right(), y },
                    color,
                    width,
                });
            }
        }
    }
    if chart.val_axis_minor_gridlines == Some(true) {
        let minor = chart.val_axis_minor_unit.unwrap_or_else(|| {
            if ticks.len() >= 2 {
                (ticks[1] - ticks[0]).abs() / 2.0
            } else {
                1.0
            }
        });
        if minor > 0.0 {
            let mut v = vmin;
            let mut guard = 0;
            while v <= vmax + minor * 0.01 && guard < 80 {
                if !ticks.iter().any(|t| (t - v).abs() < minor * 0.1) {
                    let mcolor = parse_color(
                        chart.val_axis_minor_gridline_color.as_deref(),
                        Color::rgb(0xEE, 0xEE, 0xEE),
                    );
                    if horizontal {
                        let x = map_value(v, vmin, vmax, plot.origin.x, plot.right(), chart, false);
                        cmds.push(DrawCmd::Line {
                            from: Point {
                                x,
                                y: plot.origin.y,
                            },
                            to: Point {
                                x,
                                y: plot.bottom(),
                            },
                            color: mcolor,
                            width: 0.4,
                        });
                    } else {
                        let y =
                            map_value(v, vmin, vmax, plot.bottom(), plot.origin.y, chart, false);
                        cmds.push(DrawCmd::Line {
                            from: Point {
                                x: plot.origin.x,
                                y,
                            },
                            to: Point { x: plot.right(), y },
                            color: mcolor,
                            width: 0.4,
                        });
                    }
                }
                v += minor;
                guard += 1;
            }
        }
    }
    if chart.cat_axis_major_gridlines == Some(true) {
        let n = categories(chart).len().max(1);
        for i in 0..=n {
            if horizontal {
                let y = plot.origin.y + i as f32 * plot.height / n as f32;
                cmds.push(DrawCmd::Line {
                    from: Point {
                        x: plot.origin.x,
                        y,
                    },
                    to: Point { x: plot.right(), y },
                    color: GRID,
                    width: 0.5,
                });
            } else {
                let x = plot.origin.x + i as f32 * plot.width / n as f32;
                cmds.push(DrawCmd::Line {
                    from: Point {
                        x,
                        y: plot.origin.y,
                    },
                    to: Point {
                        x,
                        y: plot.bottom(),
                    },
                    color: GRID,
                    width: 0.5,
                });
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_secondary_axis(
    cmds: &mut Vec<DrawCmd>,
    chart: &ChartModel,
    ax: &ooxml_common::chart::SecondaryValueAxis,
    plot: Rect,
    vmin: f64,
    vmax: f64,
    ticks: &[f64],
    measurer: &dyn TextMeasurer,
    rect: Rect,
) {
    cmds.push(DrawCmd::Line {
        from: Point {
            x: plot.right(),
            y: plot.origin.y,
        },
        to: Point {
            x: plot.right(),
            y: plot.bottom(),
        },
        color: AXIS,
        width: 0.75,
    });
    let font = axis_font(chart, false);
    for t in ticks {
        let y = map_linear(*t, vmin, vmax, plot.bottom(), plot.origin.y);
        let label = if let Some(code) = ax.format_code.as_deref() {
            format_number(*t, code, chart.date1904)
        } else {
            format_plain(*t)
        };
        let max_w = (rect.right() - plot.right() - 8.0).max(24.0);
        let lines = wrap_label(&label, max_w, measurer, &font);
        for (li, line) in lines.iter().enumerate() {
            cmds.push(DrawCmd::Text(TextRun {
                text: line.clone(),
                origin: Point {
                    x: plot.right() + 4.0,
                    y: y + 3.0 + li as f32 * (font.size + 1.0),
                },
                font_family: font.family.clone(),
                font_size: font.size,
                bold: false,
                italic: false,
                color: AXIS,
                underline: false,
                rotation_deg: 0.0,
            }));
        }
    }
}

fn wrap_label(text: &str, max_w: f32, measurer: &dyn TextMeasurer, font: &FontSpec) -> Vec<String> {
    if measurer.measure(text, font) <= max_w {
        return vec![text.to_string()];
    }
    let mut lines = Vec::new();
    let mut cur = String::new();
    for word in text.split_whitespace() {
        let trial = if cur.is_empty() {
            word.to_string()
        } else {
            format!("{cur} {word}")
        };
        if measurer.measure(&trial, font) <= max_w || cur.is_empty() {
            cur = trial;
        } else {
            lines.push(cur);
            cur = word.to_string();
        }
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    if lines.is_empty() {
        vec![text.to_string()]
    } else {
        lines
    }
}

fn paint_axis_titles(
    cmds: &mut Vec<DrawCmd>,
    chart: &ChartModel,
    rect: Rect,
    plot: Rect,
    measurer: &dyn TextMeasurer,
    horizontal: bool,
) {
    if let Some(title) = chart.val_axis_title.as_deref().filter(|s| !s.is_empty()) {
        let size = chart
            .val_axis_title_font_size_hpt
            .map(|h| h as f32 / 100.0)
            .unwrap_or(10.0);
        let font = FontSpec::new(body_font(chart), size, true, false);
        let tw = measurer.measure(title, &font);
        if horizontal {
            cmds.push(DrawCmd::Text(TextRun {
                text: title.to_string(),
                origin: Point {
                    x: plot.origin.x + (plot.width - tw) * 0.5,
                    y: rect.bottom() - 4.0,
                },
                font_family: font.family,
                font_size: font.size,
                bold: true,
                italic: false,
                color: parse_color(chart.val_axis_title_font_color.as_deref(), Color::BLACK),
                underline: false,
                rotation_deg: 0.0,
            }));
        } else {
            cmds.push(DrawCmd::Text(TextRun {
                text: title.to_string(),
                origin: Point {
                    x: rect.origin.x + 10.0,
                    y: plot.origin.y + plot.height * 0.5 + tw * 0.5,
                },
                font_family: font.family,
                font_size: font.size,
                bold: true,
                italic: false,
                color: parse_color(chart.val_axis_title_font_color.as_deref(), Color::BLACK),
                underline: false,
                rotation_deg: -90.0,
            }));
        }
    }
    if let Some(title) = chart.cat_axis_title.as_deref().filter(|s| !s.is_empty()) {
        let size = chart
            .cat_axis_title_font_size_hpt
            .map(|h| h as f32 / 100.0)
            .unwrap_or(10.0);
        let font = FontSpec::new(body_font(chart), size, true, false);
        let tw = measurer.measure(title, &font);
        cmds.push(DrawCmd::Text(TextRun {
            text: title.to_string(),
            origin: Point {
                x: plot.origin.x + (plot.width - tw) * 0.5,
                y: rect.bottom() - 3.0,
            },
            font_family: font.family,
            font_size: font.size,
            bold: true,
            italic: false,
            color: parse_color(chart.cat_axis_title_font_color.as_deref(), Color::BLACK),
            underline: false,
            rotation_deg: 0.0,
        }));
    }
    if let Some(title) = chart
        .secondary_val_axis
        .as_ref()
        .and_then(|a| a.title.as_deref())
        .filter(|s| !s.is_empty())
    {
        let font = FontSpec::new(body_font(chart), 10.0, true, false);
        let tw = measurer.measure(title, &font);
        cmds.push(DrawCmd::Text(TextRun {
            text: title.to_string(),
            origin: Point {
                x: rect.right() - 10.0,
                y: plot.origin.y + plot.height * 0.5 + tw * 0.5,
            },
            font_family: font.family,
            font_size: font.size,
            bold: true,
            italic: false,
            color: Color::BLACK,
            underline: false,
            rotation_deg: 90.0,
        }));
    }
    if let Some(title) = chart
        .secondary_cat_axis
        .as_ref()
        .and_then(|a| a.title.as_deref())
        .filter(|s| !s.is_empty())
    {
        let font = FontSpec::new(body_font(chart), 10.0, true, false);
        let tw = measurer.measure(title, &font);
        cmds.push(DrawCmd::Text(TextRun {
            text: title.to_string(),
            origin: Point {
                x: plot.origin.x + (plot.width - tw) * 0.5,
                y: plot.origin.y - 14.0,
            },
            font_family: font.family,
            font_size: font.size,
            bold: true,
            italic: false,
            color: Color::BLACK,
            underline: false,
            rotation_deg: 0.0,
        }));
    }
}

fn paint_legend(
    cmds: &mut Vec<DrawCmd>,
    chart: &ChartModel,
    rect: Rect,
    plot: Rect,
    side: LegendSide,
    measurer: &dyn TextMeasurer,
) {
    let font = FontSpec::new(
        chart
            .legend_font_face
            .as_deref()
            .unwrap_or_else(|| body_font(chart)),
        chart
            .legend_font_size_hpt
            .map(|h| h as f32 / 100.0)
            .unwrap_or(9.0),
        chart.legend_font_bold.unwrap_or(false),
        false,
    );
    let items: Vec<(String, Color)> =
        if matches!(chart_family(chart), Family::Pie | Family::Doughnut) {
            chart
                .categories
                .iter()
                .enumerate()
                .map(|(i, c)| {
                    (
                        c.clone(),
                        pie_color(
                            chart,
                            chart.series.first().unwrap_or(&chart.series[0]),
                            0,
                            i,
                        ),
                    )
                })
                .collect()
        } else {
            chart
                .series
                .iter()
                .enumerate()
                .map(|(i, s)| {
                    (
                        if s.name.is_empty() {
                            format!("Series {}", i + 1)
                        } else {
                            s.name.clone()
                        },
                        series_fill(chart, s, i, 0),
                    )
                })
                .collect()
        };
    if items.is_empty() {
        return;
    }
    let mut x;
    let mut y;
    match side {
        LegendSide::Bottom => {
            x = plot.origin.x;
            y = rect.bottom() - 12.0;
        }
        LegendSide::Top => {
            x = plot.origin.x;
            y = rect.origin.y + title_band(chart) + 12.0;
        }
        LegendSide::Left => {
            x = rect.origin.x + 6.0;
            y = plot.origin.y + 10.0;
        }
        LegendSide::Right => {
            x = plot.right() + 8.0;
            y = plot.origin.y + 10.0;
        }
    }
    for (idx, (name, color)) in items.iter().enumerate() {
        let line_key = chart.series.get(idx).is_some_and(|s| {
            matches!(
                s.series_type.as_deref(),
                Some("line" | "lineMarker" | "paretoLine")
            )
        });
        if line_key {
            cmds.push(DrawCmd::Line {
                from: Point { x, y: y - 3.0 },
                to: Point {
                    x: x + 10.0,
                    y: y - 3.0,
                },
                color: *color,
                width: 1.5,
            });
            cmds.push(DrawCmd::FillPath {
                segs: circle_path(x + 5.0, y - 3.0, 2.2),
                color: *color,
            });
        } else {
            cmds.push(DrawCmd::FillRect {
                rect: Rect::new(x, y - 7.0, 8.0, 8.0),
                color: *color,
            });
        }
        cmds.push(DrawCmd::Text(TextRun {
            text: name.clone(),
            origin: Point { x: x + 11.0, y },
            font_family: font.family.clone(),
            font_size: font.size,
            bold: font.bold,
            italic: false,
            color: parse_color(chart.legend_font_color.as_deref(), Color::BLACK),
            underline: false,
            rotation_deg: 0.0,
        }));
        let w = 16.0 + measurer.measure(name, &font);
        if matches!(side, LegendSide::Bottom | LegendSide::Top) {
            x += w + 8.0;
            if x > rect.right() - 20.0 {
                x = plot.origin.x;
                y += 12.0;
            }
        } else {
            y += 12.0;
        }
    }
}

fn paint_data_label(
    cmds: &mut Vec<DrawCmd>,
    measurer: &dyn TextMeasurer,
    chart: &ChartModel,
    text: &str,
    rect: Rect,
    horizontal: bool,
) {
    if text.is_empty() {
        return;
    }
    let font = FontSpec::new(
        chart
            .data_label_font_face
            .as_deref()
            .unwrap_or_else(|| body_font(chart)),
        chart
            .data_label_font_size_hpt
            .map(|h| h as f32 / 100.0)
            .unwrap_or(8.0),
        chart.data_label_font_bold.unwrap_or(false),
        false,
    );
    let tw = measurer.measure(text, &font);
    let (x, y) = if horizontal {
        (rect.right() + 2.0, rect.origin.y + rect.height * 0.7)
    } else {
        (rect.origin.x + (rect.width - tw) * 0.5, rect.origin.y - 2.0)
    };
    cmds.push(DrawCmd::Text(TextRun {
        text: text.to_string(),
        origin: Point { x, y },
        font_family: font.family,
        font_size: font.size,
        bold: font.bold,
        italic: false,
        color: parse_color(chart.data_label_font_color.as_deref(), Color::BLACK),
        underline: false,
        rotation_deg: 0.0,
    }));
}

fn paint_marker(cmds: &mut Vec<DrawCmd>, p: Point, color: Color, ser: &ChartSeries) {
    let size = ser.marker_size.unwrap_or(5.0) as f32;
    let fill = parse_color(ser.marker_fill.as_deref(), color);
    let symbol = ser
        .marker_symbol
        .as_deref()
        .or(ser.automatic_marker_symbol.as_deref())
        .unwrap_or("circle");
    match symbol {
        "none" => {}
        "square" => cmds.push(DrawCmd::FillRect {
            rect: Rect::new(p.x - size * 0.5, p.y - size * 0.5, size, size),
            color: fill,
        }),
        "diamond" => {
            let segs = vec![
                PathSeg::MoveTo(Point {
                    x: p.x,
                    y: p.y - size * 0.6,
                }),
                PathSeg::LineTo(Point {
                    x: p.x + size * 0.6,
                    y: p.y,
                }),
                PathSeg::LineTo(Point {
                    x: p.x,
                    y: p.y + size * 0.6,
                }),
                PathSeg::LineTo(Point {
                    x: p.x - size * 0.6,
                    y: p.y,
                }),
                PathSeg::Close,
            ];
            cmds.push(DrawCmd::FillPath { segs, color: fill });
        }
        _ => {
            let segs = circle_path(p.x, p.y, size * 0.5);
            cmds.push(DrawCmd::FillPath { segs, color: fill });
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_trendline(
    cmds: &mut Vec<DrawCmd>,
    ser: &ChartSeries,
    trend: &ChartTrendline,
    plot: Rect,
    vmin: f64,
    vmax: f64,
    n_cat: usize,
    chart: &ChartModel,
) {
    let pts: Vec<(f64, f64)> = ser
        .values
        .iter()
        .enumerate()
        .filter_map(|(i, v)| v.map(|y| (i as f64, y)))
        .collect();
    if pts.len() < 2 {
        return;
    }
    let (slope, intercept) = linear_fit(&pts);
    let color = Color::rgb(0x80, 0x80, 0x80);
    let x0 = plot.origin.x + 0.5 * plot.width / n_cat as f32;
    let x1 = plot.origin.x + (n_cat as f32 - 0.5) * plot.width / n_cat as f32;
    let y0 = slope * pts[0].0 + intercept;
    let y1 = slope * pts[pts.len() - 1].0 + intercept;
    let _ = trend;
    cmds.push(DrawCmd::StrokePath {
        segs: vec![
            PathSeg::MoveTo(Point {
                x: x0,
                y: map_value(y0, vmin, vmax, plot.bottom(), plot.origin.y, chart, false),
            }),
            PathSeg::LineTo(Point {
                x: x1,
                y: map_value(y1, vmin, vmax, plot.bottom(), plot.origin.y, chart, false),
            }),
        ],
        color,
        width: 1.0,
        dash: vec![3.0, 2.0],
    });
}

fn stroke_series(
    cmds: &mut Vec<DrawCmd>,
    pts: &[Option<Point>],
    color: Color,
    width: f32,
    smooth: bool,
) {
    let mut run: Vec<Point> = Vec::new();
    let flush = |run: &mut Vec<Point>, cmds: &mut Vec<DrawCmd>| {
        if run.len() >= 2 {
            let segs = if smooth {
                smooth_path(run)
            } else {
                let mut segs = vec![PathSeg::MoveTo(run[0])];
                for p in run.iter().skip(1) {
                    segs.push(PathSeg::LineTo(*p));
                }
                segs
            };
            cmds.push(DrawCmd::StrokePath {
                segs,
                color,
                width,
                dash: Vec::new(),
            });
        }
        run.clear();
    };
    for p in pts {
        match p {
            Some(pt) => run.push(*pt),
            None => flush(&mut run, cmds),
        }
    }
    flush(&mut run, cmds);
}

fn smooth_path(pts: &[Point]) -> Vec<PathSeg> {
    let mut segs = vec![PathSeg::MoveTo(pts[0])];
    for i in 0..pts.len() - 1 {
        let p0 = pts[i.saturating_sub(1)];
        let p1 = pts[i];
        let p2 = pts[i + 1];
        let p3 = pts[(i + 2).min(pts.len() - 1)];
        segs.push(PathSeg::CubicTo {
            c1: Point {
                x: p1.x + (p2.x - p0.x) / 6.0,
                y: p1.y + (p2.y - p0.y) / 6.0,
            },
            c2: Point {
                x: p2.x - (p3.x - p1.x) / 6.0,
                y: p2.y - (p3.y - p1.y) / 6.0,
            },
            to: p2,
        });
    }
    segs
}

/// Excel-style 1/2/5 nice step. Ported from silurus `niceStep`.
pub(crate) fn nice_step(range: f64, target_steps: f64) -> f64 {
    if range == 0.0 || !range.is_finite() {
        return 1.0;
    }
    let raw = (range / target_steps).abs();
    let mag = 10f64.powf(raw.log10().floor());
    let normed = raw / mag;
    let nice = if normed < 1.5 {
        1.0
    } else if normed < 3.5 {
        2.0
    } else if normed < 7.5 {
        5.0
    } else {
        10.0
    };
    nice * mag
}

pub(crate) fn nice_ticks(min: f64, max: f64, major: Option<f64>) -> (f64, f64, f64, Vec<f64>) {
    let mut lo = min;
    let mut hi = max;
    if (hi - lo).abs() < 1e-12 {
        hi = lo + 1.0;
    }
    let step = major
        .filter(|s| *s > 0.0)
        .unwrap_or_else(|| nice_step(hi - lo, 5.0));
    if major.is_none() {
        lo = (lo / step).floor() * step;
        hi = (hi / step).ceil() * step;
    }
    let mut ticks = Vec::new();
    let mut v = lo;
    let mut guard = 0;
    while v <= hi + step * 0.01 && guard < 40 {
        ticks.push(v);
        v += step;
        guard += 1;
    }
    (lo, hi, step, ticks)
}

pub(crate) fn stacked_matrix(
    chart: &ChartModel,
    series: &[(usize, &ChartSeries)],
    pct: bool,
) -> Vec<Vec<(f64, f64)>> {
    let n = series_len(chart).max(1);
    let mut out = vec![vec![(0.0, 0.0); n]; series.len()];
    let totals: Vec<f64> = (0..n)
        .map(|cat| {
            series
                .iter()
                .map(|(_, s)| s.values.get(cat).copied().flatten().unwrap_or(0.0).abs())
                .sum()
        })
        .collect();
    let mut pos = vec![0.0; n];
    let mut neg = vec![0.0; n];
    for (si, (_, ser)) in series.iter().enumerate() {
        for (cat, cell) in out[si].iter_mut().enumerate() {
            let mut val = ser.values.get(cat).copied().flatten().unwrap_or(0.0);
            if pct && totals[cat] > 0.0 {
                val = val / totals[cat] * 100.0;
            }
            if val >= 0.0 {
                *cell = (pos[cat], val);
                pos[cat] += val;
            } else {
                *cell = (neg[cat], val);
                neg[cat] += val;
            }
        }
    }
    out
}

pub(crate) fn pie_slices(values: &[f64], first_deg: f32) -> Vec<(f32, f32)> {
    let total: f64 = values.iter().copied().filter(|v| *v > 0.0).sum();
    let mut angle = first_deg;
    let mut out = Vec::new();
    for v in values {
        let sweep = if total > 0.0 {
            (v.max(0.0) / total) as f32 * 360.0
        } else {
            0.0
        };
        out.push((angle, angle + sweep));
        angle += sweep;
    }
    out
}

fn value_scale(chart: &ChartModel, family: Family, _secondary: bool) -> (f64, f64, f64, Vec<f64>) {
    let pct = matches!(
        family,
        Family::StackedColumnPct
            | Family::StackedBarPct
            | Family::StackedLinePct
            | Family::StackedAreaPct
    );
    if pct {
        return nice_ticks(0.0, 100.0, chart.val_axis_major_unit);
    }
    let stacked = matches!(
        family,
        Family::StackedColumn
            | Family::StackedBar
            | Family::StackedLine
            | Family::StackedArea
            | Family::Waterfall
    );
    let (mut min, mut max) = data_extent(chart, stacked, family == Family::Waterfall);
    if let Some(v) = chart.val_min {
        min = v;
    } else if min > 0.0 && chart.val_axis_log_base.is_none() {
        min = 0.0;
    }
    if let Some(v) = chart.val_max {
        max = v;
    }
    if let Some(base) = chart.val_axis_log_base.filter(|b| *b >= 2.0) {
        min = min.max(base.powi(-2)).max(1e-6);
        max = max.max(min * base);
        let lo = base.powf(min.log(base).floor());
        let hi = base.powf(max.log(base).ceil());
        let mut ticks = Vec::new();
        let mut v = lo;
        let mut guard = 0;
        while v <= hi * 1.001 && guard < 20 {
            ticks.push(v);
            v *= base;
            guard += 1;
        }
        return (lo, hi, base, ticks);
    }
    nice_ticks(min, max, chart.val_axis_major_unit)
}

fn secondary_scale(
    chart: &ChartModel,
    ax: &ooxml_common::chart::SecondaryValueAxis,
) -> (f64, f64, f64, Vec<f64>) {
    let mut min = f64::INFINITY;
    let mut max = f64::NEG_INFINITY;
    for ser in &chart.series {
        if ser.use_secondary_axis == Some(true)
            || matches!(ser.series_type.as_deref(), Some("line" | "paretoLine"))
        {
            for v in ser.values.iter().flatten() {
                min = min.min(*v);
                max = max.max(*v);
            }
        }
    }
    if !min.is_finite() {
        min = 0.0;
        max = 1.0;
    }
    if let Some(v) = ax.min {
        min = v;
    } else if min > 0.0 {
        min = 0.0;
    }
    if let Some(v) = ax.max {
        max = v;
    }
    nice_ticks(min, max, ax.major_unit)
}

fn scatter_x_scale(chart: &ChartModel) -> (f64, f64, f64, Vec<f64>) {
    let mut min = f64::INFINITY;
    let mut max = f64::NEG_INFINITY;
    for ser in &chart.series {
        let cats = ser.categories.as_ref().unwrap_or(&chart.categories);
        for c in cats {
            if let Ok(v) = c.parse::<f64>() {
                min = min.min(v);
                max = max.max(v);
            }
        }
    }
    if !min.is_finite() {
        min = 0.0;
        max = series_len(chart) as f64;
    }
    if let Some(v) = chart.cat_axis_min {
        min = v;
    }
    if let Some(v) = chart.cat_axis_max {
        max = v;
    }
    nice_ticks(min, max, chart.cat_axis_major_unit)
}

fn data_extent(chart: &ChartModel, stacked: bool, waterfall: bool) -> (f64, f64) {
    let n = series_len(chart).max(1);
    let mut min: f64 = 0.0;
    let mut max: f64 = 0.0;
    if waterfall {
        let mut run = 0.0;
        if let Some(ser) = chart.series.first() {
            for (i, v) in ser.values.iter().enumerate() {
                let val = v.unwrap_or(0.0);
                if chart.subtotal_indices.contains(&(i as u32)) {
                    max = max.max(val.max(run));
                    run = if val == 0.0 { run } else { val };
                } else {
                    run += val;
                    min = min.min(run);
                    max = max.max(run);
                }
            }
        }
        return (min.min(0.0), max.max(1.0));
    }
    if stacked {
        for cat in 0..n {
            let mut pos = 0.0;
            let mut neg = 0.0;
            for ser in &chart.series {
                let v = ser.values.get(cat).copied().flatten().unwrap_or(0.0);
                if v >= 0.0 {
                    pos += v;
                } else {
                    neg += v;
                }
            }
            min = min.min(neg);
            max = max.max(pos);
        }
    } else {
        for ser in &chart.series {
            let skip_line = matches!(
                ser.series_type.as_deref(),
                Some("line" | "lineMarker" | "paretoLine")
            ) && chart.chart_type != "line"
                && chart.chart_type != "lineMarker";
            if ser.use_secondary_axis == Some(true) || skip_line {
                continue;
            }
            for v in ser.values.iter().flatten() {
                min = min.min(*v);
                max = max.max(*v);
            }
        }
    }
    if max <= min {
        max = min + 1.0;
    }
    (min, max)
}

fn map_value(v: f64, min: f64, max: f64, a: f32, b: f32, chart: &ChartModel, x_axis: bool) -> f32 {
    let log = if x_axis {
        chart.cat_axis_log_base
    } else {
        chart.val_axis_log_base
    };
    if let Some(base) = log.filter(|b| *b >= 2.0) {
        let lv = v.max(1e-9).log(base);
        let lmin = min.max(1e-9).log(base);
        let lmax = max.max(1e-9).log(base);
        map_linear(lv, lmin, lmax, a, b)
    } else {
        map_linear(v, min, max, a, b)
    }
}

fn map_linear(v: f64, min: f64, max: f64, a: f32, b: f32) -> f32 {
    let span = (max - min).abs().max(1e-12);
    let t = ((v - min) / span) as f32;
    a + (b - a) * t
}

fn pareto_sorted_cats(chart: &ChartModel) -> Vec<String> {
    let cats = categories(chart);
    let Some(ser) = chart.series.iter().find(|s| {
        !matches!(
            s.series_type.as_deref(),
            Some("line" | "lineMarker" | "paretoLine")
        )
    }) else {
        return cats;
    };
    let mut rows: Vec<(f64, String)> = ser
        .values
        .iter()
        .enumerate()
        .map(|(i, v)| {
            (
                v.unwrap_or(0.0),
                cats.get(i).cloned().unwrap_or_else(|| (i + 1).to_string()),
            )
        })
        .collect();
    rows.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    rows.into_iter().map(|(_, c)| c).collect()
}

fn categories(chart: &ChartModel) -> Vec<String> {
    if !chart.categories.is_empty() {
        return chart.categories.clone();
    }
    chart
        .series
        .first()
        .and_then(|s| s.categories.clone())
        .unwrap_or_else(|| (1..=series_len(chart)).map(|i| i.to_string()).collect())
}

fn format_looks_like_date(code: &str) -> bool {
    let lower = code.to_ascii_lowercase();
    if lower.is_empty() || lower == "general" {
        return false;
    }
    lower.contains('y')
        || lower.contains('d')
        || lower.contains("mmm")
        || (lower.contains('m') && !lower.contains('#'))
}

fn category_serials(chart: &ChartModel) -> Option<Vec<f64>> {
    let cats = categories(chart);
    if cats.is_empty() {
        return None;
    }
    let mut out = Vec::with_capacity(cats.len());
    for cat in &cats {
        let v: f64 = cat.parse().ok()?;
        if !v.is_finite() {
            return None;
        }
        out.push(v);
    }
    Some(out)
}

fn uses_date_axis(chart: &ChartModel) -> bool {
    if chart.chart_type == "histogram" {
        return false;
    }
    if chart.cat_axis_is_date == Some(true) {
        return category_serials(chart).is_some();
    }
    let Some(serials) = category_serials(chart) else {
        return false;
    };
    if serials.iter().any(|s| *s < 1.0 || *s > 80_000.0) {
        return false;
    }
    let date_fmt = chart
        .cat_axis_format_code
        .as_deref()
        .is_some_and(format_looks_like_date);
    date_fmt || (chart.cat_axis_auto_type == Some(true) && serials.iter().all(|s| *s >= 1_000.0))
}

fn format_category_label(chart: &ChartModel, raw: &str) -> String {
    let Ok(v) = raw.parse::<f64>() else {
        return raw.to_string();
    };
    if uses_date_axis(chart)
        && let Some(code) = date_axis_tick_format(chart)
    {
        return format_number(v, &code, chart.date1904);
    }
    if let Some(code) = chart.cat_axis_format_code.as_deref()
        && !code.eq_ignore_ascii_case("general")
        && !code.is_empty()
    {
        return format_number(v, code, chart.date1904);
    }
    if uses_date_axis(chart)
        && chart
            .cat_axis_format_code
            .as_deref()
            .is_some_and(format_looks_like_date)
    {
        return format_number(
            v,
            chart.cat_axis_format_code.as_deref().unwrap_or("m/d/yyyy"),
            chart.date1904,
        );
    }
    raw.to_string()
}

fn date_base_unit(chart: &ChartModel, serials: &[f64]) -> &'static str {
    if let Some(unit) = chart.cat_axis_base_time_unit.as_deref() {
        return match unit {
            "months" => "months",
            "years" => "years",
            _ => "days",
        };
    }
    let mut days: Vec<i64> = serials.iter().map(|s| s.floor() as i64).collect();
    days.sort_unstable();
    days.dedup();
    if days.len() < 2 {
        return "days";
    }
    let gap = days.windows(2).map(|w| w[1] - w[0]).min().unwrap_or(1);
    if gap >= 365 {
        "years"
    } else if gap >= 28 {
        "months"
    } else {
        "days"
    }
}

fn date_axis_format_code(chart: &ChartModel) -> Option<&str> {
    if let Some(fmt) = chart.cat_axis_number_format.as_ref() {
        let authored = fmt.authored_code.as_str();
        if format_looks_like_date(authored)
            && authored.to_ascii_lowercase().contains('y')
            && authored.to_ascii_lowercase().contains("yyyy")
        {
            return Some(authored);
        }
    }
    chart
        .cat_axis_format_code
        .as_deref()
        .filter(|c| !c.is_empty() && !c.eq_ignore_ascii_case("general"))
}

fn date_axis_tick_format(chart: &ChartModel) -> Option<String> {
    let code = date_axis_format_code(chart)?;
    let lower = code.to_ascii_lowercase();
    // The Win PDF locale draws short-date axes as 2000/1/1 rather than 1/1/2000.
    if lower.contains("m/d") {
        Some("yyyy/m/d".into())
    } else {
        Some(code.to_string())
    }
}

fn date_axis_bounds(chart: &ChartModel) -> Option<(f64, f64, Vec<f64>)> {
    let serials = category_serials(chart)?;
    let mut min = chart
        .cat_axis_min
        .unwrap_or_else(|| serials.iter().copied().fold(f64::INFINITY, f64::min));
    let mut max = chart
        .cat_axis_max
        .unwrap_or_else(|| serials.iter().copied().fold(f64::NEG_INFINITY, f64::max));
    let unit = date_base_unit(chart, &serials);
    if chart.cat_axis_min.is_none() {
        if unit == "years" {
            if let Some((year, _, _)) = excel_serial_to_ymd(min, chart.date1904) {
                min = ymd_to_excel_serial(year, 1, 1, chart.date1904);
            }
        } else if unit == "months" {
            if let Some((year, month, _)) = excel_serial_to_ymd(min, chart.date1904) {
                min = ymd_to_excel_serial(year, month, 1, chart.date1904);
            }
        } else if chart.cat_axis_is_date == Some(true) {
            min = min.floor();
        }
    }
    if chart.cat_axis_max.is_none() {
        if unit == "years" {
            if let Some((year, month, day)) = excel_serial_to_ymd(max, chart.date1904) {
                max = if month == 1 && day == 1 {
                    max
                } else {
                    ymd_to_excel_serial(year + 1, 1, 1, chart.date1904)
                };
            }
        } else if unit == "months" {
            if let Some((year, month, day)) = excel_serial_to_ymd(max, chart.date1904) {
                max = if day == 1 {
                    max
                } else {
                    add_calendar(
                        ymd_to_excel_serial(year, month, 1, chart.date1904),
                        1,
                        "months",
                        chart.date1904,
                    )
                };
            }
        } else if chart.cat_axis_is_date == Some(true) {
            max = max.ceil();
        }
    }
    if (max - min).abs() < 1e-9 {
        max = min + 1.0;
    }
    Some((min, max, serials))
}

fn date_serial_x(chart: &ChartModel, plot: Rect, serial: f64) -> f32 {
    let Some((min, max, _)) = date_axis_bounds(chart) else {
        return plot.origin.x;
    };
    let t = ((serial - min) / (max - min)).clamp(0.0, 1.0) as f32;
    plot.origin.x + t * plot.width
}

fn cat_center_x(chart: &ChartModel, plot: Rect, cat: usize, n_cat: usize) -> f32 {
    if uses_date_axis(chart)
        && let Some((_, _, serials)) = date_axis_bounds(chart)
        && let Some(serial) = serials.get(cat)
    {
        let coord =
            if date_base_unit(chart, &serials) == "days" && chart.cat_axis_is_date == Some(true) {
                serial.floor() + 0.5
            } else {
                *serial
            };
        return date_serial_x(chart, plot, coord);
    }
    plot.origin.x + (cat as f32 + 0.5) * plot.width / n_cat.max(1) as f32
}

fn date_bar_slot(chart: &ChartModel, plot: Rect, n_cat: usize) -> f32 {
    let Some((min, max, serials)) = date_axis_bounds(chart) else {
        return plot.width / n_cat.max(1) as f32;
    };
    let unit = match date_base_unit(chart, &serials) {
        "years" => 365.0,
        "months" => 30.0,
        _ => 1.0,
    };
    ((unit / (max - min)) as f32 * plot.width).max(2.0)
}

fn date_axis_ticks(chart: &ChartModel) -> Vec<(f64, String)> {
    let Some((min, max, serials)) = date_axis_bounds(chart) else {
        return Vec::new();
    };
    let base = date_base_unit(chart, &serials);
    let authored_unit = chart.cat_axis_major_time_unit.as_deref().unwrap_or(base);
    let mut unit = match authored_unit {
        "months" => "months",
        "years" => "years",
        _ => "days",
    };
    let mut step = chart.cat_axis_major_unit.unwrap_or(0.0);
    // MS-OE376: date-axis major interval is at least one. Excel draws daily
    // ticks for an authored half-day interval on a day-based axis.
    if unit == "days" && step > 0.0 && step < 1.0 {
        step = 1.0;
    }
    if step <= 0.0 {
        let span = (max - min).max(1.0);
        if span >= 800.0 {
            unit = "years";
            let years = span / 365.0;
            step = if years <= 24.0 {
                1.0
            } else {
                (years / 8.0).ceil().max(1.0)
            };
        } else if span >= 60.0 {
            unit = "months";
            step = (span / 30.0 / 8.0).ceil().max(1.0);
        } else {
            unit = "days";
            step = (span / 8.0).ceil().max(1.0);
        }
    }
    let format = date_axis_tick_format(chart);
    let label_of = |serial: f64| -> String {
        if let Some(code) = format.as_deref() {
            format_number(serial, code, chart.date1904)
        } else if (serial - serial.round()).abs() < 1e-6 {
            format!("{}", serial.round() as i64)
        } else {
            format_plain(serial)
        }
    };
    let mut ticks = Vec::new();
    match unit {
        "years" | "months" => {
            let mut serial = min.floor();
            // Align to the first of the month/year.
            if let Some((y, m, _)) = excel_serial_to_ymd(serial, chart.date1904) {
                serial =
                    ymd_to_excel_serial(y, if unit == "years" { 1 } else { m }, 1, chart.date1904);
                if serial < min - 0.5 {
                    serial = add_calendar(serial, step as i32, unit, chart.date1904);
                }
            }
            let mut guard = 0;
            while serial <= max + 0.01 && guard < 64 {
                if serial >= min - 0.01 {
                    ticks.push((serial, label_of(serial)));
                }
                serial = add_calendar(serial, step as i32, unit, chart.date1904);
                guard += 1;
            }
        }
        _ => {
            let mut serial = min.floor();
            let step = step.max(1.0);
            let mut guard = 0;
            while serial <= max + 0.01 && guard < 64 {
                ticks.push((serial, label_of(serial)));
                serial += step;
                guard += 1;
            }
        }
    }
    ticks
}

fn excel_serial_to_ymd(serial: f64, date1904: bool) -> Option<(i32, u32, u32)> {
    if !serial.is_finite() || serial < 0.0 {
        return None;
    }
    let mut days = serial.floor() as i64;
    if date1904 {
        days += 1_462;
    }
    // Serials after the fictitious 1900-02-29 already match civil dates when
    // day 0 is 1899-12-30 (unix day = serial - 25569).
    let unix = days - 25_569;
    civil_from_unix(unix)
}

fn ymd_to_excel_serial(year: i32, month: u32, day: u32, date1904: bool) -> f64 {
    let unix = unix_from_civil(year, month, day);
    let mut serial = unix + 25_569;
    if date1904 {
        serial -= 1_462;
    }
    serial as f64
}

fn add_calendar(serial: f64, step: i32, unit: &str, date1904: bool) -> f64 {
    let Some((mut y, mut m, d)) = excel_serial_to_ymd(serial, date1904) else {
        return serial + step as f64;
    };
    if unit == "years" {
        y += step;
    } else {
        let total = y * 12 + m as i32 - 1 + step;
        y = total.div_euclid(12);
        m = (total.rem_euclid(12) + 1) as u32;
    }
    let dim = days_in_month(y, m);
    ymd_to_excel_serial(y, m, d.min(dim), date1904)
}

fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) {
                29
            } else {
                28
            }
        }
        _ => 30,
    }
}

fn unix_from_civil(year: i32, month: u32, day: u32) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = (y - era * 400) as u32;
    let mp = if month > 2 { month - 3 } else { month + 9 };
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    (era as i64) * 146_097 + doe as i64 - 719_468
}

fn civil_from_unix(unix_days: i64) -> Option<(i32, u32, u32)> {
    let z = unix_days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = (z - era * 146_097) as u32;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i32 + era as i32 * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    Some((year, m, d))
}

struct HistogramPlan {
    labels: Vec<String>,
    counts: Vec<f64>,
}

fn histogram_plan(chart: &ChartModel) -> HistogramPlan {
    let Some(ser) = chart.series.first() else {
        return HistogramPlan {
            labels: Vec::new(),
            counts: Vec::new(),
        };
    };
    let vals: Vec<f64> = ser.values.iter().copied().flatten().collect();
    if vals.is_empty() {
        return HistogramPlan {
            labels: Vec::new(),
            counts: Vec::new(),
        };
    }
    let min = vals.iter().copied().fold(f64::INFINITY, f64::min);
    let max = vals.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let binning = chart.chartex_histogram_binning.as_ref();
    let closed_right = binning
        .and_then(|b| b.interval_closed.as_deref())
        .unwrap_or("r")
        == "r";
    let width = binning
        .and_then(|b| b.bin_size)
        .filter(|w| *w > 0.0)
        .unwrap_or_else(|| {
            let bins = ((vals.len() as f64).sqrt().ceil() as usize).clamp(3, 12);
            ((max - min) / bins as f64).max(1e-9)
        });
    let mut edges = vec![min];
    let mut edge = min;
    let mut guard = 0;
    while edge < max - 1e-9 && guard < 64 {
        edge += width;
        edges.push(edge);
        guard += 1;
    }
    if edges.len() < 2 {
        edges.push(min + width);
    }
    let bins = edges.len() - 1;
    let mut counts = vec![0.0; bins];
    for v in vals {
        let mut i = if closed_right {
            let mut idx = 0;
            while idx + 1 < bins && v > edges[idx + 1] {
                idx += 1;
            }
            idx
        } else {
            (((v - min) / width).floor() as usize).min(bins - 1)
        };
        if i >= bins {
            i = bins - 1;
        }
        counts[i] += 1.0;
    }
    let format = binning.and_then(|b| b.edge_format_code.as_deref());
    let edge_label = |v: f64| -> String {
        if let Some(code) = format {
            format_number(v, code, chart.date1904)
        } else if (v - v.round()).abs() < 1e-9 {
            format!("{}", v.round() as i64)
        } else {
            format!("{v}")
        }
    };
    let labels = (0..bins)
        .map(|i| {
            let left = if closed_right && i > 0 { "(" } else { "[" };
            let right = if closed_right { "]" } else { ")" };
            format!(
                "{left}{}, {}{right}",
                edge_label(edges[i]),
                edge_label(edges[i + 1])
            )
        })
        .collect();
    HistogramPlan { labels, counts }
}

fn series_len(chart: &ChartModel) -> usize {
    chart
        .series
        .iter()
        .map(|s| s.values.len())
        .max()
        .unwrap_or(chart.categories.len())
}

fn series_fill(chart: &ChartModel, ser: &ChartSeries, idx: usize, point: usize) -> Color {
    if let Some(c) = ser
        .data_point_colors
        .as_ref()
        .and_then(|v| v.get(point))
        .and_then(|c| c.as_deref())
    {
        return parse_color(Some(c), palette_color(chart, point));
    }
    parse_color(ser.color.as_deref(), palette_color(chart, idx))
}

fn series_line(chart: &ChartModel, ser: &ChartSeries, idx: usize) -> Color {
    parse_color(
        ser.line_color.as_deref().or(ser.color.as_deref()),
        palette_color(chart, idx),
    )
}

fn pie_color(chart: &ChartModel, ser: &ChartSeries, series_i: usize, point: usize) -> Color {
    if let Some(c) = ser
        .data_point_colors
        .as_ref()
        .and_then(|v| v.get(point))
        .and_then(|c| c.as_deref())
    {
        return parse_color(Some(c), palette_color(chart, point));
    }
    let vary = chart
        .plot_groups
        .as_ref()
        .and_then(|g| g.first())
        .and_then(|g| g.vary_colors)
        .unwrap_or(true);
    if vary {
        palette_color(chart, point)
    } else {
        series_fill(chart, ser, series_i, point)
    }
}

fn palette_color(chart: &ChartModel, idx: usize) -> Color {
    if let Some(theme) = chart.theme_accent_colors.as_ref()
        && !theme.is_empty()
    {
        return parse_color(
            Some(&theme[idx % theme.len()]),
            Color::rgb(0x44, 0x72, 0xC4),
        );
    }
    parse_color_str(PALETTE[idx % PALETTE.len()]).unwrap_or(Color::BLACK)
}

fn line_width(ser: &ChartSeries) -> f32 {
    ser.line_width_emu
        .map(|e| (e as f32 / EMU_PER_PT).max(0.75))
        .unwrap_or(1.5)
}

fn wants_label(chart: &ChartModel, ser: &ChartSeries) -> bool {
    if let Some(lbl) = ser.series_data_labels.as_ref() {
        if lbl.deleted == Some(true) {
            return false;
        }
        return lbl.show_val || lbl.show_cat_name || lbl.show_percent || lbl.show_ser_name;
    }
    chart.show_data_labels
}

fn label_text(chart: &ChartModel, ser: &ChartSeries, cat: usize, val: f64, pct: bool) -> String {
    let labels = ser.series_data_labels.as_ref();
    let mut parts = Vec::new();
    if labels.map(|l| l.show_ser_name).unwrap_or(false) {
        parts.push(ser.name.clone());
    }
    if labels.map(|l| l.show_cat_name).unwrap_or(false)
        && let Some(c) = categories(chart).get(cat)
    {
        parts.push(format_category_label(chart, c));
    }
    if labels.map(|l| l.show_val).unwrap_or(chart.show_data_labels) {
        let code = labels
            .and_then(|l| l.format_code.as_deref())
            .or(chart.data_label_format_code.as_deref())
            .or(ser.val_format_code.as_deref());
        parts.push(if let Some(code) = code {
            format_number(val, code, chart.date1904)
        } else if pct {
            format!("{val:.0}%")
        } else {
            format_plain(val)
        });
    }
    if labels.map(|l| l.show_percent).unwrap_or(false) {
        parts.push(format!("{val:.0}%"));
    }
    parts.join(" ")
}

fn format_axis(chart: &ChartModel, v: f64, cat: bool) -> String {
    let code = if cat {
        chart.cat_axis_format_code.as_deref()
    } else {
        chart.val_axis_format_code.as_deref()
    };
    if let Some(code) = code {
        format_number(v, code, chart.date1904)
    } else {
        format_plain(v)
    }
}

fn format_secondary(chart: &ChartModel, v: f64) -> String {
    if let Some(ax) = chart.secondary_val_axis.as_ref()
        && let Some(code) = ax.format_code.as_deref()
    {
        return format_number(v, code, chart.date1904);
    }
    format_plain(v)
}

fn format_plain(v: f64) -> String {
    if (v - v.round()).abs() < 1e-6 {
        format!("{}", v.round() as i64)
    } else if v.abs() >= 100.0 {
        format!("{v:.0}")
    } else {
        format!("{v:.1}")
    }
}

fn axis_font(chart: &ChartModel, cat: bool) -> FontSpec {
    let hpt = if cat {
        chart.cat_axis_font_size_hpt
    } else {
        chart.val_axis_font_size_hpt
    };
    FontSpec::new(
        if cat {
            chart
                .cat_axis_font_face
                .as_deref()
                .unwrap_or_else(|| body_font(chart))
        } else {
            chart
                .val_axis_font_face
                .as_deref()
                .unwrap_or_else(|| body_font(chart))
        },
        hpt.map(|h| h as f32 / 100.0).unwrap_or(9.0),
        if cat {
            chart.cat_axis_font_bold.unwrap_or(false)
        } else {
            chart.val_axis_font_bold.unwrap_or(false)
        },
        false,
    )
}

fn body_font(chart: &ChartModel) -> &str {
    chart.theme_minor_font_latin.as_deref().unwrap_or("Calibri")
}

fn title_band(chart: &ChartModel) -> f32 {
    if chart.title.as_deref().is_some_and(|t| !t.is_empty()) || chart.title_present {
        chart
            .title_font_size_hpt
            .map(|h| h as f32 / 100.0 + 8.0)
            .unwrap_or(20.0)
    } else {
        6.0
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LegendSide {
    Left,
    Right,
    Top,
    Bottom,
}

fn legend_side(chart: &ChartModel) -> LegendSide {
    match chart.legend_pos.as_deref() {
        Some("l") | Some("left") => LegendSide::Left,
        Some("t") | Some("top") => LegendSide::Top,
        Some("b") | Some("bottom") => LegendSide::Bottom,
        _ => LegendSide::Right,
    }
}

fn category_crowded(
    measurer: &dyn TextMeasurer,
    cats: &[String],
    font: &FontSpec,
    width: f32,
) -> bool {
    if cats.is_empty() {
        return false;
    }
    let slot = width / cats.len() as f32;
    cats.iter().any(|c| measurer.measure(c, font) > slot * 0.9)
}

fn apply_manual(plot: &mut Rect, chart: Rect, layout: &ooxml_common::chart::ChartManualLayout) {
    plot.origin.x = chart.origin.x + chart.width * layout.x as f32;
    plot.origin.y = chart.origin.y + chart.height * layout.y as f32;
    if let Some(w) = layout.w {
        plot.width = chart.width * w as f32;
    }
    if let Some(h) = layout.h {
        plot.height = chart.height * h as f32;
    }
}

fn polar(cx: f32, cy: f32, r: f32, deg_from_12_cw: f32) -> (f32, f32) {
    let rad = (deg_from_12_cw - 90.0).to_radians();
    (cx + r * rad.cos(), cy + r * rad.sin())
}

fn ring_slice(cx: f32, cy: f32, outer: f32, inner: f32, a0: f32, a1: f32) -> Vec<PathSeg> {
    let steps = ((a1 - a0).abs() / 6.0).ceil().max(2.0) as i32;
    let mut segs = Vec::new();
    let (x, y) = polar(cx, cy, outer, a0);
    segs.push(PathSeg::MoveTo(Point { x, y }));
    for i in 1..=steps {
        let a = a0 + (a1 - a0) * (i as f32 / steps as f32);
        let (x, y) = polar(cx, cy, outer, a);
        segs.push(PathSeg::LineTo(Point { x, y }));
    }
    if inner > 0.5 {
        let (x, y) = polar(cx, cy, inner, a1);
        segs.push(PathSeg::LineTo(Point { x, y }));
        for i in 1..=steps {
            let a = a1 - (a1 - a0) * (i as f32 / steps as f32);
            let (x, y) = polar(cx, cy, inner, a);
            segs.push(PathSeg::LineTo(Point { x, y }));
        }
    } else {
        segs.push(PathSeg::LineTo(Point { x: cx, y: cy }));
    }
    segs.push(PathSeg::Close);
    segs
}

fn circle_path(cx: f32, cy: f32, r: f32) -> Vec<PathSeg> {
    ring_slice(cx, cy, r, 0.0, 0.0, 360.0)
}

struct BoxStats {
    q1: f64,
    median: f64,
    q3: f64,
    whisker_lo: f64,
    whisker_hi: f64,
    mean: f64,
}

fn quartiles(samples: &[f64], inclusive: bool) -> BoxStats {
    let mut v = samples.to_vec();
    v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let n = v.len();
    let mean = v.iter().sum::<f64>() / n.max(1) as f64;
    let pct = |p: f64| -> f64 {
        if n == 1 {
            return v[0];
        }
        let idx = if inclusive {
            p * (n as f64 - 1.0)
        } else {
            p * (n as f64 + 1.0) - 1.0
        };
        let idx = idx.clamp(0.0, (n - 1) as f64);
        let lo = idx.floor() as usize;
        let hi = idx.ceil() as usize;
        let t = idx - lo as f64;
        v[lo] * (1.0 - t) + v[hi] * t
    };
    let q1 = pct(0.25);
    let median = pct(0.5);
    let q3 = pct(0.75);
    let iqr = (q3 - q1).max(0.0);
    let lo_fence = q1 - 1.5 * iqr;
    let hi_fence = q3 + 1.5 * iqr;
    let whisker_lo = v.iter().copied().find(|x| *x >= lo_fence).unwrap_or(v[0]);
    let whisker_hi = v
        .iter()
        .rev()
        .copied()
        .find(|x| *x <= hi_fence)
        .unwrap_or(*v.last().unwrap());
    BoxStats {
        q1,
        median,
        q3,
        whisker_lo,
        whisker_hi,
        mean,
    }
}

fn linear_fit(pts: &[(f64, f64)]) -> (f64, f64) {
    let n = pts.len() as f64;
    let sx: f64 = pts.iter().map(|p| p.0).sum();
    let sy: f64 = pts.iter().map(|p| p.1).sum();
    let sxx: f64 = pts.iter().map(|p| p.0 * p.0).sum();
    let sxy: f64 = pts.iter().map(|p| p.0 * p.1).sum();
    let den = n * sxx - sx * sx;
    if den.abs() < 1e-12 {
        return (0.0, sy / n);
    }
    let slope = (n * sxy - sx * sy) / den;
    let intercept = (sy - slope * sx) / n;
    (slope, intercept)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nice_ticks_use_125_ladder() {
        let (lo, hi, step, ticks) = nice_ticks(0.0, 900.0, None);
        assert_eq!(lo, 0.0);
        assert!(hi >= 900.0);
        assert!(step == 200.0 || step == 100.0 || step == 250.0 || step == 500.0);
        assert!(ticks.len() >= 3);
        let (_, _, authored, ticks) = nice_ticks(0.0, 900.0, Some(300.0));
        assert_eq!(authored, 300.0);
        assert_eq!(ticks, vec![0.0, 300.0, 600.0, 900.0]);
    }

    #[test]
    fn stacked_values_accumulate() {
        let a = dummy_series(&[10.0, 20.0]);
        let b = dummy_series(&[5.0, 7.0]);
        let chart = ChartModel {
            series: vec![a.clone(), b.clone()],
            categories: vec!["A".into(), "B".into()],
            ..ChartModel::default()
        };
        let series = vec![(0, &chart.series[0]), (1, &chart.series[1])];
        let stacked = stacked_matrix(&chart, &series, false);
        assert_eq!(stacked[0][0], (0.0, 10.0));
        assert_eq!(stacked[1][0], (10.0, 5.0));
        let pct = stacked_matrix(&chart, &series, true);
        assert!((pct[0][0].1 - 66.666).abs() < 0.1);
        assert!((pct[1][0].0 - pct[0][0].1).abs() < 0.01);
    }

    #[test]
    fn pie_slices_sum_to_full_turn() {
        let slices = pie_slices(&[1.0, 1.0, 2.0], 0.0);
        assert_eq!(slices.len(), 3);
        assert!((slices[0].1 - slices[0].0 - 90.0).abs() < 0.01);
        assert!((slices[2].1 - 360.0).abs() < 0.01);
        let rotated = pie_slices(&[1.0, 1.0], 90.0);
        assert!((rotated[0].0 - 90.0).abs() < 0.01);
    }

    #[test]
    fn three_d_column_paints_extrusion_faces() {
        let mut chart = ChartModel {
            chart_type: "clusteredBar".into(),
            categories: vec!["Q1".into(), "Q2".into()],
            series: vec![dummy_series(&[10.0, 20.0])],
            three_d: Some(ooxml_common::chart::ChartThreeD::default()),
            ..ChartModel::default()
        };
        let mut cmds = Vec::new();
        paint_chart(
            &mut cmds,
            &chart,
            Rect::new(0.0, 0.0, 240.0, 160.0),
            &crate::measure::ApproxMeasurer,
        );
        let faces = cmds
            .iter()
            .filter(|c| matches!(c, DrawCmd::FillPath { .. }))
            .count();
        assert!(
            faces >= 4,
            "3-D columns should paint top and side faces, got {faces}"
        );
        chart.three_d = None;
        let mut flat = Vec::new();
        paint_chart(
            &mut flat,
            &chart,
            Rect::new(0.0, 0.0, 240.0, 160.0),
            &crate::measure::ApproxMeasurer,
        );
        let flat_faces = flat
            .iter()
            .filter(|c| matches!(c, DrawCmd::FillPath { .. }))
            .count();
        assert!(
            faces > flat_faces,
            "2-D columns should not add extrusion faces, 3d={faces} 2d={flat_faces}"
        );
    }

    fn dummy_series(values: &[f64]) -> ChartSeries {
        ChartSeries {
            name: "S".into(),
            chartex_format_idx: None,
            color: None,
            fill_pattern: None,
            invert_if_negative: None,
            automatic_negative_style: None,
            inverted_fill: None,
            inverted_fill_hidden: None,
            inverted_fill_authored: None,
            inverted_line_color: None,
            inverted_line_width_emu: None,
            inverted_line_hidden: None,
            inverted_line_authored: None,
            chartex_style: None,
            line_color: None,
            line_width_emu: None,
            three_d_shape: None,
            values: values.iter().copied().map(Some).collect(),
            source_hidden: None,
            data_point_colors: None,
            explosion: None,
            data_label_colors: None,
            label_color: None,
            series_type: None,
            line_group_index: None,
            area_group_index: None,
            bar_group_index: None,
            bar_group_direction: None,
            bar_group_grouping: None,
            bar_group_gap_width: None,
            bar_group_overlap: None,
            use_secondary_axis: None,
            categories: None,
            category_outer_levels: None,
            categories_numeric: None,
            bubble_x_source_is_string: None,
            show_marker: None,
            val_format_code: None,
            cat_format_code: None,
            cat_format_builtin_id: None,
            cat_format_codes: None,
            marker_symbol: None,
            automatic_marker_symbol: None,
            marker_size: None,
            marker_fill: None,
            marker_fill_paint: None,
            marker_fill_paint_authored: None,
            marker_style: None,
            marker_line: None,
            marker_line_paint_authored: None,
            marker_line_width_emu: None,
            data_point_overrides: None,
            data_label_overrides: None,
            series_data_labels: None,
            err_bars: None,
            bubble_sizes: None,
            bubble_3d_group_default: None,
            bubble_3d: None,
            smooth: None,
            trend_lines: None,
            line_hidden: None,
        }
    }
}
