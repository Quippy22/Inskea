use super::*;
use std::borrow::Cow;

// ── Layout & Scene Graph Primitives ────────────────────────────────────────

#[derive(Clone, Debug, PartialEq)]
pub struct ChartRectPrimitive {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub rx: f64,
    pub fill: Cow<'static, str>,
    pub fill_opacity: f64,
    pub stroke: Cow<'static, str>,
    pub stroke_width: f64,
    pub stroke_dasharray: &'static str,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ChartLinePrimitive {
    pub x1: f64,
    pub y1: f64,
    pub x2: f64,
    pub y2: f64,
    pub stroke: String,
    pub stroke_width: f64,
    pub stroke_dasharray: &'static str,
    pub opacity: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ChartPathPrimitive {
    pub d: String,
    pub fill: Cow<'static, str>,
    pub fill_opacity: f64,
    pub stroke: Cow<'static, str>,
    pub stroke_width: f64,
    pub stroke_dasharray: &'static str,
    pub linecap: &'static str,
    pub linejoin: &'static str,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ChartCirclePrimitive {
    pub cx: f64,
    pub cy: f64,
    pub r: f64,
    pub fill: Cow<'static, str>,
    pub stroke: Cow<'static, str>,
    pub stroke_width: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ChartTextPrimitive {
    pub x: f64,
    pub y: f64,
    pub text: String,
    pub font_size: f64,
    pub anchor: &'static str,
    pub fill: String,
    pub opacity: f64,
    pub bold: bool,
}

/// Complete vector geometry of a chart in local (unrotated) world coordinates,
/// shared by both the live Leptos canvas renderer and the SVG/PNG exporter.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChartSceneGraph {
    pub card: Option<ChartRectPrimitive>,
    pub lines: Vec<ChartLinePrimitive>,
    pub rects: Vec<ChartRectPrimitive>,
    pub paths: Vec<ChartPathPrimitive>,
    pub circles: Vec<ChartCirclePrimitive>,
    pub texts: Vec<ChartTextPrimitive>,
}

/// Computed plot-area metrics in unrotated coordinates.
#[derive(Clone, Copy, Debug)]
pub struct PlotMetrics {
    pub plot: Rect,
    pub max_val: f64,
}

impl Chart {
    /// Compute the inner plot rectangle and scale maximum in unrotated space.
    pub fn plot_metrics(&self) -> PlotMetrics {
        let x = self.data.world_point.x;
        let y = self.data.world_point.y;
        let w = self.data.width.max(MIN_CHART_SIZE);
        let h = self.data.height.max(MIN_CHART_SIZE);
        let max_val = self.scale_max();

        if self.kind == ChartKind::Sparkline {
            let pad_x = (w * 0.06).clamp(6.0, 16.0);
            let pad_y = (h * 0.16).clamp(6.0, 20.0);
            return PlotMetrics {
                plot: Rect::new(
                    x + pad_x,
                    y + pad_y,
                    (w - pad_x * 2.0).max(8.0),
                    (h - pad_y * 2.0).max(8.0),
                ),
                max_val,
            };
        }

        let base_fs = (self.data.style.font_size * 0.65).clamp(9.0, 14.0);
        let has_title = !self.title.trim().is_empty();
        let title_space = if has_title { base_fs * 2.0 + 6.0 } else { 0.0 };
        let value_headroom = if self.show_values && self.kind != ChartKind::Donut {
            base_fs * 1.4
        } else {
            6.0
        };
        let label_space = if self.show_labels && self.kind != ChartKind::Donut {
            base_fs * 1.7 + 4.0
        } else {
            8.0
        };
        let legend_space = if self.show_legend && !self.items.is_empty() {
            base_fs * 1.8 + 6.0
        } else {
            0.0
        };
        let left_space = if self.show_grid && self.kind != ChartKind::Donut && w >= 140.0 {
            (base_fs * 2.6).clamp(24.0, 42.0)
        } else {
            12.0
        };
        let right_space: f64 = 12.0;

        let top = (10.0 + title_space + value_headroom).min(h * 0.45);
        let bottom = (8.0 + label_space + legend_space).min(h * 0.45);
        let left = left_space.min(w * 0.35);
        let right = right_space.min(w * 0.2);

        let pw = (w - left - right).max(16.0);
        let ph = (h - top - bottom).max(16.0);

        PlotMetrics {
            plot: Rect::new(x + left, y + top, pw, ph),
            max_val,
        }
    }

    /// Unrotated positions of each data item's interactive value handle / anchor.
    pub fn unrotated_value_handles(&self) -> Vec<(usize, Point)> {
        let n = self.items.len();
        if n == 0 {
            return Vec::new();
        }
        let metrics = self.plot_metrics();
        let plot = metrics.plot;
        let max_val = metrics.max_val;

        match self.kind {
            ChartKind::Bar => {
                let slot_w = plot.w / n as f64;
                self.items
                    .iter()
                    .enumerate()
                    .map(|(i, item)| {
                        let ratio = (item.value.max(0.0) / max_val).clamp(0.0, 1.0);
                        let bh = (ratio * plot.h).max(2.0);
                        let cx = plot.x + (i as f64 + 0.5) * slot_w;
                        let cy = plot.y + plot.h - bh;
                        (i, Point::new(cx, cy))
                    })
                    .collect()
            }
            ChartKind::Line | ChartKind::Area | ChartKind::Sparkline => self
                .line_vertices(&plot, max_val)
                .into_iter()
                .enumerate()
                .collect(),
            ChartKind::Donut => {
                let (cx, cy, r_out, _) = self.donut_geometry(&plot);
                let total: f64 = self.items.iter().map(|i| i.value.max(0.0)).sum();
                let mut angle = -FRAC_PI_2;
                self.items
                    .iter()
                    .enumerate()
                    .map(|(i, item)| {
                        let sweep = if total <= 1e-6 {
                            TAU / n as f64
                        } else {
                            (item.value.max(0.0) / total) * TAU
                        };
                        let mid = angle + sweep / 2.0;
                        angle += sweep;
                        (
                            i,
                            Point::new(cx + r_out * mid.cos(), cy + r_out * mid.sin()),
                        )
                    })
                    .collect()
            }
        }
    }

    /// World-space positions of each data item's interactive handle and
    /// connector snap anchor, accounting for element rotation.
    pub fn value_handles(&self) -> Vec<(usize, Point)> {
        let mut handles = self.unrotated_value_handles();
        let rot_rad = self.data.rotation;
        if rot_rad != 0.0 {
            let pivot = self.bounds().center();
            let rot = crate::model::Rotation2D::from_radians(rot_rad);
            for (_, pt) in &mut handles {
                rot.rotate_in_place(pt, pivot);
            }
        }
        handles
    }

    /// Update the value of `items[index]` from a pointer drag at `world`.
    /// `base_max` is the `scale_max()` captured when the drag began so that
    /// dragging the tallest bar does not fight a shifting scale mid-drag.
    pub fn set_value_from_world(
        &mut self,
        index: usize,
        world: Point,
        base_max: f64,
        base_item_value: f64,
        anchor_world: Point,
    ) {
        if index >= self.items.len() {
            return;
        }
        let pivot = self.bounds().center();
        let local = Point::unrotate(world, pivot.x, pivot.y, self.data.rotation);
        let local_anchor = Point::unrotate(anchor_world, pivot.x, pivot.y, self.data.rotation);
        let metrics = self.plot_metrics();
        let plot = metrics.plot;
        let max_val = base_max.max(1.0);

        let raw_val = match self.kind {
            ChartKind::Bar | ChartKind::Line | ChartKind::Area | ChartKind::Sparkline => {
                let bottom = plot.y + plot.h;
                let ratio = ((bottom - local.y) / plot.h.max(1.0)).clamp(0.0, 2.5);
                ratio * max_val
            }
            ChartKind::Donut => {
                // Vertical drag upward increases slice value; downward decreases it.
                let dy = local_anchor.y - local.y;
                let delta = (dy / plot.h.max(40.0)) * max_val;
                (base_item_value + delta).max(0.0)
            }
        };

        let rounded = if max_val >= 10.0 {
            raw_val.round()
        } else {
            (raw_val * 10.0).round() / 10.0
        };
        self.items[index].value = rounded.max(0.0);
    }

    fn line_vertices(&self, plot: &Rect, max_val: f64) -> Vec<Point> {
        let n = self.items.len();
        if n == 0 {
            return Vec::new();
        }
        self.items
            .iter()
            .enumerate()
            .map(|(i, item)| {
                let fx = if n == 1 {
                    0.5
                } else {
                    i as f64 / (n - 1) as f64
                };
                let ratio = (item.value.max(0.0) / max_val).clamp(0.0, 1.0);
                let px = plot.x + fx * plot.w;
                let py = plot.y + plot.h * (1.0 - ratio);
                Point::new(px, py)
            })
            .collect()
    }

    fn donut_geometry(&self, plot: &Rect) -> (f64, f64, f64, f64) {
        let cx = plot.x + plot.w / 2.0;
        let cy = plot.y + plot.h / 2.0;
        let r_out = (plot.w.min(plot.h) / 2.0 * 0.86).max(8.0);
        let r_in = r_out * 0.56;
        (cx, cy, r_out, r_in)
    }

    /// Build the complete vector scene graph for this chart in unrotated world coordinates.
    pub fn scene_graph(&self) -> ChartSceneGraph {
        let mut graph = ChartSceneGraph::default();
        let x = self.data.world_point.x;
        let y = self.data.world_point.y;
        let w = self.data.width.max(MIN_CHART_SIZE);
        let h = self.data.height.max(MIN_CHART_SIZE);
        let sw = self.data.style.stroke_width;
        let stroke_hex = self.data.style.stroke_color.to_hex();
        let dash = self.data.style.stroke_style.stroke_dasharray();
        let rounded = self.data.style.edge_style == EdgeStyle::Rounded;
        let rx = if rounded {
            self.data.style.roundness
        } else {
            0.0
        };
        let base_fs = (self.data.style.font_size * 0.65).clamp(9.0, 14.0);

        // Optional background card if fill_color is set
        if let Some(fill) = &self.data.style.fill_color {
            graph.card = Some(ChartRectPrimitive {
                x,
                y,
                w,
                h,
                rx,
                fill: Cow::Owned(fill.to_hex()),
                fill_opacity: 0.18,
                stroke: Cow::Owned(stroke_hex.clone()),
                stroke_width: (sw * 0.6).max(1.0),
                stroke_dasharray: dash,
            });
        }

        // Optional chart title
        if !self.title.trim().is_empty() && self.kind != ChartKind::Sparkline {
            let title_fs = (base_fs * 1.25).clamp(11.0, 18.0);
            graph.texts.push(ChartTextPrimitive {
                x: x + w / 2.0,
                y: y + 10.0 + title_fs * TEXT_ASCENT_RATIO,
                text: self.title.clone(),
                font_size: title_fs,
                anchor: "middle",
                fill: stroke_hex.clone(),
                opacity: 0.95,
                bold: true,
            });
        }

        let metrics = self.plot_metrics();
        let plot = metrics.plot;
        let max_val = metrics.max_val;

        // Gridlines & Y-axis labels (for Bar, Line, Area)
        if self.show_grid
            && matches!(
                self.kind,
                ChartKind::Bar | ChartKind::Line | ChartKind::Area
            )
        {
            let steps = if plot.h >= 110.0 { 4 } else { 2 };
            for step in 0..=steps {
                let frac = step as f64 / steps as f64;
                let gy = plot.y + plot.h * (1.0 - frac);
                let is_baseline = step == 0;
                graph.lines.push(ChartLinePrimitive {
                    x1: plot.x,
                    y1: gy,
                    x2: plot.x + plot.w,
                    y2: gy,
                    stroke: stroke_hex.clone(),
                    stroke_width: if is_baseline {
                        (sw * 0.65).max(1.0)
                    } else {
                        1.0
                    },
                    stroke_dasharray: if is_baseline { "none" } else { "3 3" },
                    opacity: if is_baseline { 0.45 } else { 0.2 },
                });

                if w >= 140.0 {
                    let tick_val = max_val * frac;
                    let tick_fs = (base_fs * 0.85).clamp(8.0, 12.0);
                    graph.texts.push(ChartTextPrimitive {
                        x: plot.x - 6.0,
                        y: gy + tick_fs * 0.35,
                        text: Self::format_value(tick_val),
                        font_size: tick_fs,
                        anchor: "end",
                        fill: stroke_hex.clone(),
                        opacity: 0.55,
                        bold: false,
                    });
                }
            }
        }

        let n = self.items.len();
        if n == 0 {
            return graph;
        }

        match self.kind {
            ChartKind::Bar => {
                let slot_w = plot.w / n as f64;
                let bar_w = (slot_w * 0.64).clamp(4.0, 64.0);
                let bar_rx = if rounded {
                    self.data.style.roundness.min(bar_w / 2.0)
                } else {
                    0.0
                };
                for (i, item) in self.items.iter().enumerate() {
                    let ratio = (item.value.max(0.0) / max_val).clamp(0.0, 1.0);
                    let bh = (ratio * plot.h).max(2.0);
                    let cx = plot.x + (i as f64 + 0.5) * slot_w;
                    let bx = cx - bar_w / 2.0;
                    let by = plot.y + plot.h - bh;
                    let color = self.palette.color_at(i, &self.data.style.stroke_color);

                    let fill_opacity = if self.palette == ChartPalette::Monochrome {
                        let shade = 0.85 - (i % 4) as f64 * 0.15;
                        shade.clamp(0.35, 0.9)
                    } else {
                        0.85
                    };

                    graph.rects.push(ChartRectPrimitive {
                        x: bx,
                        y: by,
                        w: bar_w,
                        h: bh,
                        rx: bar_rx.min(bh / 2.0),
                        fill: color.clone(),
                        fill_opacity,
                        stroke: color,
                        stroke_width: (sw * 0.75).max(1.0),
                        stroke_dasharray: dash,
                    });

                    if self.show_values {
                        let val_fs = (base_fs * 0.9).clamp(8.5, 12.5);
                        graph.texts.push(ChartTextPrimitive {
                            x: cx,
                            y: (by - 5.0).max(y + val_fs),
                            text: Self::format_value(item.value),
                            font_size: val_fs,
                            anchor: "middle",
                            fill: stroke_hex.clone(),
                            opacity: 0.85,
                            bold: false,
                        });
                    }

                    if self.show_labels {
                        graph.texts.push(ChartTextPrimitive {
                            x: cx,
                            y: plot.y + plot.h + base_fs * 1.15 + 2.0,
                            text: item.label.clone(),
                            font_size: base_fs,
                            anchor: "middle",
                            fill: stroke_hex.clone(),
                            opacity: 0.75,
                            bold: false,
                        });
                    }
                }
            }
            ChartKind::Line | ChartKind::Area | ChartKind::Sparkline => {
                let pts = self.line_vertices(&plot, max_val);
                let primary_color = self.palette.color_at(0, &self.data.style.stroke_color);
                let curve_mode = if rounded {
                    CurveMode::Curved
                } else {
                    CurveMode::Straight
                };
                let line_d = crate::model::elements::path::path_d(&pts, curve_mode);

                // Area fill under the curve for Area and Sparkline
                if matches!(self.kind, ChartKind::Area | ChartKind::Sparkline) && pts.len() >= 2 {
                    let first = pts[0];
                    let last = pts[pts.len() - 1];
                    let baseline_y = plot.y + plot.h;
                    let area_d = format!(
                        "{} L{} {} L{} {} Z",
                        line_d, last.x, baseline_y, first.x, baseline_y
                    );
                    graph.paths.push(ChartPathPrimitive {
                        d: area_d,
                        fill: primary_color.clone(),
                        fill_opacity: if self.kind == ChartKind::Sparkline {
                            0.16
                        } else {
                            0.24
                        },
                        stroke: Cow::Borrowed("none"),
                        stroke_width: 0.0,
                        stroke_dasharray: "none",
                        linecap: "round",
                        linejoin: "round",
                    });
                }

                if !line_d.is_empty() {
                    graph.paths.push(ChartPathPrimitive {
                        d: line_d,
                        fill: Cow::Borrowed("none"),
                        fill_opacity: 0.0,
                        stroke: primary_color.clone(),
                        stroke_width: sw.max(1.5),
                        stroke_dasharray: dash,
                        linecap: "round",
                        linejoin: "round",
                    });
                }

                let dot_r = if self.kind == ChartKind::Sparkline {
                    (sw * 1.1).clamp(2.0, 3.5)
                } else {
                    (sw * 1.5).clamp(3.0, 5.5)
                };

                for (i, (pt, item)) in pts.iter().zip(self.items.iter()).enumerate() {
                    let node_color = if self.palette == ChartPalette::Monochrome {
                        primary_color.clone()
                    } else {
                        self.palette.color_at(i, &self.data.style.stroke_color)
                    };
                    graph.circles.push(ChartCirclePrimitive {
                        cx: pt.x,
                        cy: pt.y,
                        r: dot_r,
                        fill: node_color,
                        stroke: Cow::Owned(stroke_hex.clone()),
                        stroke_width: 1.2,
                    });

                    if self.kind != ChartKind::Sparkline {
                        if self.show_values {
                            let val_fs = (base_fs * 0.9).clamp(8.5, 12.5);
                            graph.texts.push(ChartTextPrimitive {
                                x: pt.x,
                                y: (pt.y - dot_r - 5.0).max(y + val_fs),
                                text: Self::format_value(item.value),
                                font_size: val_fs,
                                anchor: "middle",
                                fill: stroke_hex.clone(),
                                opacity: 0.85,
                                bold: false,
                            });
                        }
                        if self.show_labels {
                            graph.texts.push(ChartTextPrimitive {
                                x: pt.x,
                                y: plot.y + plot.h + base_fs * 1.15 + 2.0,
                                text: item.label.clone(),
                                font_size: base_fs,
                                anchor: "middle",
                                fill: stroke_hex.clone(),
                                opacity: 0.75,
                                bold: false,
                            });
                        }
                    }
                }
            }
            ChartKind::Donut => {
                let (cx, cy, r_out, r_in) = self.donut_geometry(&plot);
                let total: f64 = self.items.iter().map(|i| i.value.max(0.0)).sum();
                let mut start_angle = -FRAC_PI_2;

                for (i, item) in self.items.iter().enumerate() {
                    let sweep = if total <= 1e-6 {
                        TAU / n as f64
                    } else {
                        (item.value.max(0.0) / total) * TAU
                    };
                    if sweep <= 1e-5 {
                        continue;
                    }
                    let end_angle = start_angle + sweep;
                    let d = donut_slice_path(cx, cy, r_out, r_in, start_angle, end_angle);
                    let color = self.palette.color_at(i, &self.data.style.stroke_color);
                    let fill_opacity = if self.palette == ChartPalette::Monochrome {
                        (0.9 - (i % 5) as f64 * 0.14).clamp(0.3, 0.9)
                    } else {
                        0.88
                    };

                    graph.paths.push(ChartPathPrimitive {
                        d,
                        fill: color,
                        fill_opacity,
                        stroke: Cow::Owned(stroke_hex.clone()),
                        stroke_width: (sw * 0.6).max(1.0),
                        stroke_dasharray: dash,
                        linecap: "round",
                        linejoin: "round",
                    });

                    // Label / value on or near the slice
                    if self.show_labels || self.show_values {
                        let mid = start_angle + sweep / 2.0;
                        let label_r = (r_out + r_in) / 2.0;
                        let lx = cx + label_r * mid.cos();
                        let ly = cy + label_r * mid.sin();
                        let text = match (self.show_labels, self.show_values) {
                            (true, true) => {
                                format!("{} ({})", item.label, Self::format_value(item.value))
                            }
                            (true, false) => item.label.clone(),
                            (false, true) => Self::format_value(item.value),
                            (false, false) => String::new(),
                        };
                        if !text.is_empty() && sweep >= 0.22 {
                            let slice_fs = (base_fs * 0.85).clamp(8.0, 11.5);
                            graph.texts.push(ChartTextPrimitive {
                                x: lx,
                                y: ly + slice_fs * 0.35,
                                text,
                                font_size: slice_fs,
                                anchor: "middle",
                                fill: stroke_hex.clone(),
                                opacity: 0.95,
                                bold: true,
                            });
                        }
                    }

                    start_angle = end_angle;
                }

                // Center total label when no embedded text is set
                if self.data.embedded_text.is_none() && self.show_values && r_in >= 18.0 {
                    let center_fs = (base_fs * 1.1).clamp(9.0, 15.0);
                    graph.texts.push(ChartTextPrimitive {
                        x: cx,
                        y: cy + center_fs * 0.35,
                        text: Self::format_value(total),
                        font_size: center_fs,
                        anchor: "middle",
                        fill: stroke_hex.clone(),
                        opacity: 0.8,
                        bold: true,
                    });
                }
            }
        }

        // Optional Legend row at the bottom
        if self.show_legend && self.kind != ChartKind::Sparkline && !self.items.is_empty() {
            let legend_fs = (base_fs * 0.85).clamp(8.0, 11.5);
            let ly = y + h - 8.0;
            let item_spacing = (w - 20.0) / self.items.len() as f64;
            for (i, item) in self.items.iter().enumerate() {
                let lx = x + 12.0 + (i as f64 + 0.5) * item_spacing;
                let color = self.palette.color_at(i, &self.data.style.stroke_color);
                graph.circles.push(ChartCirclePrimitive {
                    cx: lx - legend_fs * 1.2,
                    cy: ly - legend_fs * 0.32,
                    r: 3.5,
                    fill: color,
                    stroke: Cow::Borrowed("none"),
                    stroke_width: 0.0,
                });
                graph.texts.push(ChartTextPrimitive {
                    x: lx - legend_fs * 0.5,
                    y: ly,
                    text: item.label.clone(),
                    font_size: legend_fs,
                    anchor: "start",
                    fill: stroke_hex.clone(),
                    opacity: 0.8,
                    bold: false,
                });
            }
        }

        graph
    }
}

/// Build an SVG path for a donut ring sector from `start_angle` to `end_angle` (in radians).
fn donut_slice_path(
    cx: f64,
    cy: f64,
    r_out: f64,
    r_in: f64,
    start_angle: f64,
    end_angle: f64,
) -> String {
    let sweep = (end_angle - start_angle).clamp(0.0, TAU);
    // Full circle (single slice or 100% share): split into two half-annuli so
    // the SVG arc command does not degenerate to a zero-length path.
    if sweep >= TAU - 1e-4 {
        let mid = start_angle + std::f64::consts::PI;
        return format!(
            "{} {}",
            donut_arc_segment(cx, cy, r_out, r_in, start_angle, mid),
            donut_arc_segment(cx, cy, r_out, r_in, mid, start_angle + TAU)
        );
    }
    donut_arc_segment(cx, cy, r_out, r_in, start_angle, end_angle)
}

fn donut_arc_segment(
    cx: f64,
    cy: f64,
    r_out: f64,
    r_in: f64,
    start_angle: f64,
    end_angle: f64,
) -> String {
    let (s_sin, s_cos) = start_angle.sin_cos();
    let (e_sin, e_cos) = end_angle.sin_cos();
    let x1 = cx + r_out * s_cos;
    let y1 = cy + r_out * s_sin;
    let x2 = cx + r_out * e_cos;
    let y2 = cy + r_out * e_sin;
    let x3 = cx + r_in * e_cos;
    let y3 = cy + r_in * e_sin;
    let x4 = cx + r_in * s_cos;
    let y4 = cy + r_in * s_sin;
    let large_arc = if end_angle - start_angle > std::f64::consts::PI {
        1
    } else {
        0
    };
    format!(
        "M{:.2} {:.2} A{:.2} {:.2} 0 {} 1 {:.2} {:.2} L{:.2} {:.2} A{:.2} {:.2} 0 {} 0 {:.2} {:.2} Z",
        x1, y1, r_out, r_out, large_arc, x2, y2, x3, y3, r_in, r_in, large_arc, x4, y4
    )
}
