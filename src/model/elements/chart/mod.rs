mod layout;
mod render;
mod tabular;
#[cfg(test)]
mod tests;

pub use layout::ChartSceneGraph;

use crate::model::elements::text::{FONT_STACK, TEXT_ASCENT_RATIO};
use crate::model::elements::utils::{rect_from_drag, resize_box, rotate_bbox};
use crate::model::resize::ResizeContext;
use crate::model::*;
use leptos::{view, IntoView};
use std::f64::consts::{FRAC_PI_2, TAU};

/// Minimum width or height of a chart element.
pub const MIN_CHART_SIZE: f64 = 40.0;

/// Default dimensions when inserting a chart from the menu.
pub const DEFAULT_CHART_WIDTH: f64 = 320.0;
pub const DEFAULT_CHART_HEIGHT: f64 = 220.0;

/// Supported visual chart archetypes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[repr(u8)]
pub enum ChartKind {
    #[default]
    Bar,
    Line,
    Area,
    Donut,
    Sparkline,
}

impl ChartKind {
    #[allow(dead_code)]
    pub const ALL: [ChartKind; 5] = [
        ChartKind::Bar,
        ChartKind::Line,
        ChartKind::Area,
        ChartKind::Donut,
        ChartKind::Sparkline,
    ];

    #[allow(dead_code)]
    pub fn label(&self) -> &'static str {
        match self {
            ChartKind::Bar => "Bar",
            ChartKind::Line => "Line",
            ChartKind::Area => "Area",
            ChartKind::Donut => "Donut",
            ChartKind::Sparkline => "Sparkline",
        }
    }

    pub fn default_dimensions(&self) -> (f64, f64) {
        match self {
            ChartKind::Bar | ChartKind::Line | ChartKind::Area => {
                (DEFAULT_CHART_WIDTH, DEFAULT_CHART_HEIGHT)
            }
            ChartKind::Donut => (260.0, 240.0),
            ChartKind::Sparkline => (220.0, 90.0),
        }
    }
}

/// Curated multi-series color palettes that harmonize with Inskea themes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[repr(u8)]
pub enum ChartPalette {
    #[default]
    Ocean,
    Sunset,
    Forest,
    Pastel,
    Neon,
    Monochrome,
}

impl ChartPalette {
    pub const ALL: [ChartPalette; 6] = [
        ChartPalette::Ocean,
        ChartPalette::Sunset,
        ChartPalette::Forest,
        ChartPalette::Pastel,
        ChartPalette::Neon,
        ChartPalette::Monochrome,
    ];

    pub fn label(&self) -> &'static str {
        match self {
            ChartPalette::Ocean => "Ocean",
            ChartPalette::Sunset => "Sunset",
            ChartPalette::Forest => "Forest",
            ChartPalette::Pastel => "Pastel",
            ChartPalette::Neon => "Neon",
            ChartPalette::Monochrome => "Mono",
        }
    }

    pub fn swatches(&self) -> [&'static str; 6] {
        match self {
            ChartPalette::Ocean => [
                "#38bdf8", "#818cf8", "#34d399", "#f472b6", "#fbbf24", "#a78bfa",
            ],
            ChartPalette::Sunset => [
                "#f87171", "#fb923c", "#facc15", "#4ade80", "#38bdf8", "#c084fc",
            ],
            ChartPalette::Forest => [
                "#34d399", "#10b981", "#a3e635", "#2dd4bf", "#60a5fa", "#fbbf24",
            ],
            ChartPalette::Pastel => [
                "#93c5fd", "#fdba74", "#86efac", "#f9a8d4", "#fde047", "#c4b5fd",
            ],
            ChartPalette::Neon => [
                "#22d3ee", "#a855f7", "#ec4899", "#eab308", "#10b981", "#3b82f6",
            ],
            ChartPalette::Monochrome => [
                "#ffffff", "#cbd5e1", "#94a3b8", "#64748b", "#475569", "#334155",
            ],
        }
    }

    pub fn color_at(&self, index: usize, stroke_color: &Color) -> std::borrow::Cow<'static, str> {
        if *self == ChartPalette::Monochrome {
            return std::borrow::Cow::Owned(stroke_color.to_hex());
        }
        let palette = self.swatches();
        std::borrow::Cow::Borrowed(palette[index % palette.len()])
    }
}

/// One labeled data entry in a chart.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ChartItem {
    pub label: String,
    pub value: f64,
}

impl ChartItem {
    pub fn new(label: impl Into<String>, value: f64) -> Self {
        Self {
            label: label.into(),
            value: if value.is_finite() { value } else { 0.0 },
        }
    }
}

pub fn default_chart_items() -> Vec<ChartItem> {
    vec![
        ChartItem::new("Q1", 42.0),
        ChartItem::new("Q2", 78.0),
        ChartItem::new("Q3", 56.0),
        ChartItem::new("Q4", 94.0),
    ]
}

fn default_true() -> bool {
    true
}

/// Shared chart configuration used for draw-mode defaults and panel state.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct ChartStyle {
    pub kind: ChartKind,
    pub palette: ChartPalette,
    pub show_grid: bool,
    pub show_labels: bool,
    pub show_values: bool,
    pub show_legend: bool,
}

impl Default for ChartStyle {
    fn default() -> Self {
        Self {
            kind: ChartKind::Bar,
            palette: ChartPalette::Ocean,
            show_grid: true,
            show_labels: true,
            show_values: true,
            show_legend: false,
        }
    }
}

/// A first-class vector chart element on the canvas.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Chart {
    pub data: ElementData,
    #[serde(default)]
    pub kind: ChartKind,
    #[serde(default)]
    pub palette: ChartPalette,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    #[serde(default = "default_chart_items")]
    pub items: Vec<ChartItem>,
    #[serde(default = "default_true")]
    pub show_grid: bool,
    #[serde(default = "default_true")]
    pub show_labels: bool,
    #[serde(default = "default_true")]
    pub show_values: bool,
    #[serde(default)]
    pub show_legend: bool,
}

impl Chart {
    /// Create a new chart centered at `centre` with default sample data.
    pub fn new_at(centre: Point, kind: ChartKind, color: Color) -> Self {
        let (w, h) = kind.default_dimensions();
        let mut data = ElementData::new(0);
        data.world_point = Point::new(centre.x - w / 2.0, centre.y - h / 2.0);
        data.width = w;
        data.height = h;
        data.style.stroke_color = color;
        data.style.edge_style = EdgeStyle::Rounded;
        data.style.roundness = 6.0;
        Self {
            data,
            kind,
            palette: ChartPalette::Ocean,
            title: String::new(),
            items: default_chart_items(),
            show_grid: true,
            show_labels: true,
            show_values: true,
            show_legend: false,
        }
    }

    pub fn chart_style(&self) -> ChartStyle {
        ChartStyle {
            kind: self.kind,
            palette: self.palette,
            show_grid: self.show_grid,
            show_labels: self.show_labels,
            show_values: self.show_values,
            show_legend: self.show_legend,
        }
    }

    pub fn apply_chart_style(&mut self, style: &ChartStyle) {
        self.kind = style.kind;
        self.palette = style.palette;
        self.show_grid = style.show_grid;
        self.show_labels = style.show_labels;
        self.show_values = style.show_values;
        self.show_legend = style.show_legend;
    }

    /// Maximum positive value across all items, clamped to at least 1.0 so
    /// division never produces NaN/Inf.
    pub fn scale_max(&self) -> f64 {
        let max = self
            .items
            .iter()
            .map(|item| item.value.max(0.0))
            .fold(0.0_f64, f64::max);
        if max <= 1e-6 {
            100.0
        } else {
            max
        }
    }

    /// Format a numeric value concisely (e.g. `42`, `12.5`, `1.2k`).
    pub fn format_value(val: f64) -> String {
        let abs = val.abs();
        if abs >= 1_000_000.0 {
            format!("{:.1}M", val / 1_000_000.0)
        } else if abs >= 10_000.0 {
            format!("{:.1}k", val / 1_000.0)
        } else if (val - val.round()).abs() < 0.05 {
            format!("{:.0}", val.round())
        } else {
            format!("{:.1}", val)
        }
    }
}

impl FromDrag for Chart {
    fn from_drag(anchor: Point, current: Point, color: Color, shift: bool) -> Self {
        let (pt, w, h) = rect_from_drag(anchor, current, shift);
        Self {
            data: ElementData {
                world_point: pt,
                width: w.max(MIN_CHART_SIZE),
                height: h.max(MIN_CHART_SIZE),
                style: super::ElementStyle {
                    stroke_color: color,
                    edge_style: EdgeStyle::Rounded,
                    roundness: 6.0,
                    ..Default::default()
                },
                ..ElementData::new(0)
            },
            kind: ChartKind::Bar,
            palette: ChartPalette::Ocean,
            title: String::new(),
            items: default_chart_items(),
            show_grid: true,
            show_labels: true,
            show_values: true,
            show_legend: false,
        }
    }
}

impl UpdateDrag for Chart {
    fn update_drag(&mut self, current: Point, anchor: Point, shift: bool, _zoom: f64) {
        let (pt, w, h) = rect_from_drag(anchor, current, shift);
        self.data.world_point.set(pt.x, pt.y);
        self.data.width = w.max(MIN_CHART_SIZE);
        self.data.height = h.max(MIN_CHART_SIZE);
    }
}

impl HitTest for Chart {
    fn hit_test(&self, point: Point, margin: f64) -> bool {
        let cx = self.data.world_point.x + self.data.width / 2.0;
        let cy = self.data.world_point.y + self.data.height / 2.0;
        let pt = Point::unrotate(point, cx, cy, self.data.rotation);
        pt.x >= self.data.world_point.x - margin
            && pt.x <= self.data.world_point.x + self.data.width + margin
            && pt.y >= self.data.world_point.y - margin
            && pt.y <= self.data.world_point.y + self.data.height + margin
    }
}

impl Bounds for Chart {
    fn bounds(&self) -> Rect {
        Rect::new(
            self.data.world_point.x,
            self.data.world_point.y,
            self.data.width,
            self.data.height,
        )
    }
}

impl Offset for Chart {
    fn offset(&mut self, dx: f64, dy: f64) {
        self.data.world_point.offset(dx, dy);
    }
}

impl Rotate for Chart {
    fn rotate_around(&mut self, point: Point, delta: f64) {
        rotate_bbox(&mut self.data, point, delta);
    }
}

impl Resize for Chart {
    fn resize(&mut self, ctx: &ResizeContext) {
        resize_box(&mut self.data, ctx);
        self.data.width = self.data.width.max(MIN_CHART_SIZE);
        self.data.height = self.data.height.max(MIN_CHART_SIZE);
    }
}
