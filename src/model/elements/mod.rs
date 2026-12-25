pub mod chart;
pub mod connector;
pub mod ellipse;
pub(crate) mod embedded_text;
pub mod frame;
pub mod freehand;
pub mod image;
pub(crate) mod line;
pub mod path;
pub mod rect;
pub(crate) mod text;
pub(crate) mod utils;
pub(crate) mod world_serialize;

pub use chart::{Chart, ChartItem, ChartKind, ChartPalette, ChartStyle};
pub use connector::{ConnectionEnd, Connector, ConnectorVariant};
pub use ellipse::Ellipse;
pub use frame::{Frame, FrameOrientation, FramePreset, FrameStyle};
pub use freehand::Freehand;
pub use image::Image;
pub use line::{Line, LineStyle};
pub use rect::Rectangle;
pub use text::{EmbeddedText, Text, TextAlign};

use crate::model::{Color, Point, Rect};
pub use path::CurveMode;

/// Stroke dash style.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize, Default)]
#[repr(u8)]
pub enum StrokeStyle {
    #[default]
    Solid,
    Dashed,
    Dotted,
}

impl StrokeStyle {
    pub fn stroke_dasharray(&self) -> &'static str {
        match self {
            StrokeStyle::Solid => "none",
            StrokeStyle::Dashed => "6 3",
            StrokeStyle::Dotted => "2 4",
        }
    }
}

/// Edge corner style for shapes.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize, Default)]
#[repr(u8)]
pub enum EdgeStyle {
    #[default]
    Sharp,
    Rounded,
}

impl EdgeStyle {
    pub fn stroke_linejoin(&self) -> &'static str {
        match self {
            EdgeStyle::Sharp => "miter",
            EdgeStyle::Rounded => "round",
        }
    }

    pub fn stroke_linecap(&self) -> &'static str {
        match self {
            EdgeStyle::Sharp => "butt",
            EdgeStyle::Rounded => "round",
        }
    }
}

/// Shared appearance properties for every element type.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct ElementStyle {
    pub stroke_color: Color,
    pub fill_color: Option<Color>,
    pub stroke_width: f64,
    pub font_size: f64,
    pub stroke_style: StrokeStyle,
    pub edge_style: EdgeStyle,
    #[serde(default)]
    pub roundness: f64,
    #[serde(default = "default_opacity")]
    pub opacity: f64,
}

fn default_opacity() -> f64 {
    1.0
}

impl Default for ElementStyle {
    fn default() -> Self {
        Self {
            stroke_color: Color::default(),
            fill_color: None,
            stroke_width: 2.0,
            font_size: 18.0,
            stroke_style: StrokeStyle::default(),
            edge_style: EdgeStyle::default(),
            roundness: 6.0,
            opacity: 1.0,
        }
    }
}

/// Categorisation of an element for the styling panel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum StylingKind {
    Rectangle,
    Ellipse,
    Line,
    Arrow,
    Connector,
    Text,
    Freehand,
    Image,
    Chart,
    Frame,
}

/// Unique identifier for an element in the scene.
pub type ElementId = u64;

/// Common data shared by every element type: position, size, and appearance.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ElementData {
    /// Unique identifier for this element, assigned when added to a Scene.
    pub id: ElementId,
    /// World-space position of the element's anchor (top-left for rect/ellipse/text).
    pub world_point: Point,
    /// Width of the element's bounding box in world-space.
    pub width: f64,
    /// Height of the element's bounding box in world-space.
    pub height: f64,
    /// Clockwise rotation in radians around the element's center.
    pub rotation: f64,
    /// Shared appearance properties (stroke, fill, etc.).
    pub style: ElementStyle,
    /// Optional text label attached to a shape, line, or connector.
    /// Boxed so elements without a label pay only 8 bytes instead of 64+.
    #[serde(default)]
    pub embedded_text: Option<Box<EmbeddedText>>,
    /// When `true`, marquee selection, dragging, resizing, erasing, and
    /// deletion skip this element until unlocked.
    #[serde(default, skip_serializing_if = "is_false")]
    pub locked: bool,
}

pub(crate) fn is_false(value: &bool) -> bool {
    !*value
}

impl ElementData {
    /// Creates an `ElementData` with defaults.
    pub fn new(id: ElementId) -> Self {
        Self {
            id,
            world_point: Point::default(),
            width: 100.0,
            height: 100.0,
            rotation: 0.0,
            style: ElementStyle::default(),
            embedded_text: None,
            locked: false,
        }
    }

    /// Axis-aligned layout box in world space (before rotation).
    pub fn bounds(&self) -> Rect {
        Rect::new(
            self.world_point.x,
            self.world_point.y,
            self.width,
            self.height,
        )
    }

    /// Center of the element's layout box.
    pub fn center(&self) -> Point {
        Point::new(
            self.world_point.x + self.width / 2.0,
            self.world_point.y + self.height / 2.0,
        )
    }

    /// Un-rotate `point` into this box's local coordinate frame.
    pub fn unrotate_point(&self, point: Point) -> Point {
        let c = self.center();
        Point::unrotate(point, c.x, c.y, self.rotation)
    }

    /// True if `point` lands inside this rotated box padded by `margin`.
    pub fn hit_test_box(&self, point: Point, margin: f64) -> bool {
        let local = self.unrotate_point(point);
        self.bounds().padded(margin).contains_point(local)
    }
}

/// Every drawable shape on the canvas.
///
/// Larger/compound variants (`Connector`, `Text`, `Chart`, `Frame`) are boxed
/// so common inline shapes (`Rectangle`, `Ellipse`, `Line`, `Freehand`, `Image`)
/// stay compact in spatial chunk vectors and CPU caches.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "type")]
pub enum Element {
    /// A [`Rectangle`] shape.
    Rectangle(Rectangle),
    /// An [`Ellipse`] (oval) shape.
    Ellipse(Ellipse),
    /// A [`Line`] segment (optionally with an arrowhead).
    Line(Line),
    /// A [`Connector`] that can stay attached to two shapes.
    Connector(Box<Connector>),
    /// A [`Text`] label with word-wrapping.
    Text(Box<Text>),
    /// A [`Freehand`] stroke made of sampled points.
    Freehand(Freehand),
    /// An [`Image`] imported from a file and embedded as a data URL.
    Image(Image),
    /// A vector [`Chart`] visualization (bar, line, area, donut, sparkline).
    Chart(Box<Chart>),
    /// A named, ordered [`Frame`] / artboard with optional paper size presets.
    Frame(Box<Frame>),
}

// ── Element dispatch methods ───────────────────────────────────────────

macro_rules! match_element {
    ($self:expr, $e:ident => $body:expr) => {
        match $self {
            Element::Rectangle($e) => $body,
            Element::Ellipse($e) => $body,
            Element::Line($e) => $body,
            Element::Connector($e) => $body,
            Element::Text($e) => $body,
            Element::Freehand($e) => $body,
            Element::Image($e) => $body,
            Element::Chart($e) => $body,
            Element::Frame($e) => $body,
        }
    };
}

impl Element {
    /// Returns the unique identifier of this element.
    pub fn id(&self) -> ElementId {
        self.data().id
    }

    /// Shared reference to the element's common data.
    pub fn data(&self) -> &ElementData {
        match_element!(self, e => &e.data)
    }

    /// Mutable reference to the element's common data.
    pub fn data_mut(&mut self) -> &mut ElementData {
        match_element!(self, e => &mut e.data)
    }

    /// Translate every coordinate, including connector endpoints held by a
    /// shape.
    ///
    /// `Offset::offset` deliberately leaves bound endpoints where they are
    /// (they follow their shape instead), which is wrong when an element moves
    /// between scene chunks: the chunk translation has to apply to the whole
    /// geometry or the stored copy drifts by one chunk.
    pub fn translate_storage(&mut self, dx: f64, dy: f64) {
        match self {
            Element::Connector(e) => e.translate_all(dx, dy),
            other => other.offset(dx, dy),
        }
    }

    /// The kind of styling panel to show for this element.
    pub fn styling_kind(&self) -> StylingKind {
        match self {
            Element::Rectangle(_) => StylingKind::Rectangle,
            Element::Ellipse(_) => StylingKind::Ellipse,
            Element::Line(l) => {
                if l.line_style.has_end_arrowhead || l.line_style.has_start_arrowhead {
                    StylingKind::Arrow
                } else {
                    StylingKind::Line
                }
            }
            Element::Connector(_) => StylingKind::Connector,
            Element::Text(_) => StylingKind::Text,
            Element::Freehand(_) => StylingKind::Freehand,
            Element::Image(_) => StylingKind::Image,
            Element::Chart(_) => StylingKind::Chart,
            Element::Frame(_) => StylingKind::Frame,
        }
    }

    /// Whether this element type can host an attached text label.
    pub fn supports_embedded_text(&self) -> bool {
        matches!(
            self,
            Element::Rectangle(_)
                | Element::Ellipse(_)
                | Element::Line(_)
                | Element::Connector(_)
                | Element::Chart(_)
                | Element::Frame(_)
        )
    }
}

// ── Into<Element> conversions ─────────────────────────────────────────

macro_rules! impl_into_element {
    ($variant:ident) => {
        impl From<$variant> for Element {
            fn from(e: $variant) -> Self {
                Element::$variant(e)
            }
        }
    };
    (boxed $variant:ident) => {
        impl From<$variant> for Element {
            fn from(e: $variant) -> Self {
                Element::$variant(Box::new(e))
            }
        }
    };
}

impl_into_element!(Rectangle);
impl_into_element!(Ellipse);
impl_into_element!(Line);
impl_into_element!(boxed Connector);
impl_into_element!(boxed Text);
impl_into_element!(Freehand);
impl_into_element!(Image);
impl_into_element!(boxed Chart);
impl_into_element!(boxed Frame);

// ── Trait definitions ──────────────────────────────────────────────────

/// SVG rendering for an element type.
pub trait Render {
    /// Produce an SVG view for this element, scaled by `zoom`.
    fn render(&self, zoom: f64) -> leptos::View;

    /// Render the element with its embedded label's glyphs hidden but its
    /// masking gap kept.
    ///
    /// While a label is being edited the textarea is the only visible copy of
    /// the text, so the SVG copy cannot lag behind it and appear doubled. The
    /// mask still has to follow the live text, so line and connector hosts keep
    /// the gap cut by the label's current layout.
    fn render_label_mask(&self) -> leptos::View {
        self.render(1.0)
    }

    /// Render the element with the gap for `layout` cut out and the label's
    /// glyphs hidden.
    ///
    /// While a label is being edited the textarea is the only visible copy of
    /// the text. A path host still has to cut its gap from the live layout, but
    /// its own geometry does not change, so the host is not cloned to render
    /// it.
    fn render_with_label_layout(
        &self,
        _layout: &embedded_text::EmbeddedTextLayout,
    ) -> leptos::View {
        self.render_label_mask()
    }
}

/// Discrete render-detail tiers derived from viewport zoom.
///
/// Keeping a small number of tiers means panning and minor zoom ticks never
/// re-render DOM nodes while zoomed-out views simplify tiny elements, text,
/// and dense freehand strokes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum LodTier {
    /// Zoom >= 0.85: full SVG detail.
    Full = 0,
    /// 0.45 <= zoom < 0.85: simplify small text, hide small labels, light freehand decimation.
    Medium = 1,
    /// 0.20 <= zoom < 0.45: placeholder text blocks, polyline freehand & simplified charts/frames.
    Low = 2,
    /// zoom < 0.20: aggressive culling and minimal detail.
    Minimal = 3,
}

impl LodTier {
    /// Zoom below which LOD simplifications and sub-pixel culling become active.
    pub const FULL_DETAIL_ZOOM: f64 = 0.85;
    /// Minimum screen-space extent (in pixels) for an element to remain visible
    /// when zoomed out below full detail.
    pub const MIN_VISIBLE_PX: f64 = 2.0;

    pub fn from_zoom(zoom: f64) -> Self {
        let zoom = if zoom.is_finite() && zoom > 0.0 {
            zoom
        } else {
            1.0
        };
        if zoom >= Self::FULL_DETAIL_ZOOM {
            Self::Full
        } else if zoom >= 0.45 {
            Self::Medium
        } else if zoom >= 0.20 {
            Self::Low
        } else {
            Self::Minimal
        }
    }

    pub fn from_u8(value: u8) -> Self {
        match value {
            1 => Self::Medium,
            2 => Self::Low,
            3 => Self::Minimal,
            _ => Self::Full,
        }
    }

    /// Representative zoom passed to `Render::render` so elements simplify
    /// deterministically per tier without re-rendering on intermediate ticks.
    pub fn render_zoom(self) -> f64 {
        match self {
            Self::Full => 1.0,
            Self::Medium => 0.50,
            Self::Low => 0.25,
            Self::Minimal => 0.12,
        }
    }

    pub fn as_u8(self) -> u8 {
        self as u8
    }

    /// Inline CSS custom property setting world-space SVG repaint padding so
    /// zoomed-out sub-pixel strokes (`stroke_width * zoom < 1px`) stay inside
    /// WebKitGTK/Skia tile invalidation bounds (`>= 2.4` CSS px at every zoom).
    pub fn repaint_pad_style(self) -> &'static str {
        match self {
            Self::Full => "--canvas-repaint-pad: 3px;",
            Self::Medium => "--canvas-repaint-pad: 6px;",
            Self::Low => "--canvas-repaint-pad: 12px;",
            Self::Minimal => "--canvas-repaint-pad: 24px;",
        }
    }

    /// True when `bounds` shrinks below `MIN_VISIBLE_PX` in both dimensions at
    /// a zoomed-out `zoom`.
    pub fn is_subpixel(bounds: Rect, zoom: f64) -> bool {
        zoom < Self::FULL_DETAIL_ZOOM && bounds.w.max(bounds.h) * zoom < Self::MIN_VISIBLE_PX
    }
}

/// Hit-testing: check if a world-space point intersects the element within a margin.
pub trait HitTest {
    /// Returns `true` if `point` lies on/near this element within `margin` world-space units.
    fn hit_test(&self, point: Point, margin: f64) -> bool;
}

/// Bounding box computation in world-space: (x, y, width, height).
pub trait Bounds {
    fn bounds(&self) -> Rect;
}

/// Offset (translate) the element by a delta.
pub trait Offset {
    /// Move the element by `dx` world-space units horizontally and `dy` vertically.
    fn offset(&mut self, dx: f64, dy: f64);
}

/// Rotate the element around a pivot point.
///
/// # Conventions
///
/// There are two coexisting rotation strategies in this codebase,
/// and every implementor of this trait follows exactly one of them:
///
/// **In-place rotation** (used by `Rectangle`, `Ellipse`, `Text`):
/// Accumulate `delta` into `data.rotation` and never transform the
/// element's position/size fields. The render method wraps the shape
/// in an SVG `transform="rotate(…)"` centred on the element's own
/// bounding-box centre. `data.rotation` is the single source of truth
/// and is non-zero after any rotation drag.
///
/// **Point-based rotation** (used by `Line`, `Arrow`, `Freehand`):
/// Apply the rotation matrix directly to every positional point
/// (endpoints for Line/Arrow, sample points for Freehand) around the
/// given pivot `(cx, cy)`. `data.rotation` is **never** touched and
/// stays at `0.0` — there is no single "shape transform" to accumulate
/// into, because the geometry is not a centred bounding box.
///
/// Both strategies produce the correct visual result. Code that reads
/// `data.rotation` to decide whether a selection box should be rotated
/// (e.g. `selection.rs`) must be aware of this split: it will correctly
/// detect rotation for in-place types but will always see `0.0` for
/// point-based types.
pub trait Rotate {
    /// Rotate by `delta` radians around the point (`cx`, `cy`).
    fn rotate_around(&mut self, point: Point, delta: f64);
}

/// Trait for element types that expose an editable path of points.
///
/// Used by the selection overlay to render draggable point handles and
/// ghost midpoint inserters for `Line` and `Arrow`.
///
/// **Note:** `Freehand` does **not** implement this trait — a freehand
/// stroke can have hundreds of sampled points and would be unusable with
/// per-dot handles. Freehand keeps its current render-only behavior.
pub trait PathPoints {
    /// Shared reference to this element's path points, if it has them.
    fn path_points(&self) -> Option<&[Point]> {
        None
    }
    /// Mutable reference to this element's path points, if it has them.
    fn path_points_mut(&mut self) -> Option<&mut dyn EditablePathPoints> {
        None
    }
    /// How the path is rendered (curve mode).
    fn curve_mode(&self) -> CurveMode {
        CurveMode::Straight
    }
    /// Whether the overlay may offer ghost handles for inserting new bends.
    fn editable_midpoints(&self) -> bool {
        true
    }
}

/// Path storage operations used by node editing. A line is normally just two
/// points, so it stores them as an exact boxed slice and rebuilds it on the
/// rare insert/remove.
pub trait EditablePathPoints {
    fn len(&self) -> usize;
    fn get_mut(&mut self, index: usize) -> Option<&mut Point>;
    fn insert(&mut self, index: usize, point: Point);
    fn remove(&mut self, index: usize) -> Option<Point>;
}

impl EditablePathPoints for Box<[Point]> {
    fn len(&self) -> usize {
        self.as_ref().len()
    }
    fn get_mut(&mut self, index: usize) -> Option<&mut Point> {
        self.as_mut().get_mut(index)
    }
    fn insert(&mut self, index: usize, point: Point) {
        if index <= self.len() {
            let mut points = self.to_vec();
            points.insert(index, point);
            *self = points.into_boxed_slice();
        }
    }
    fn remove(&mut self, index: usize) -> Option<Point> {
        if index >= self.len() {
            return None;
        }
        let mut points = self.to_vec();
        let removed = points.remove(index);
        *self = points.into_boxed_slice();
        Some(removed)
    }
}

impl PathPoints for Line {
    fn path_points(&self) -> Option<&[Point]> {
        Some(self.points.as_ref())
    }
    fn path_points_mut(&mut self) -> Option<&mut dyn EditablePathPoints> {
        Some(&mut self.points)
    }
    fn curve_mode(&self) -> CurveMode {
        self.line_style.curve_mode
    }
}

impl PathPoints for Element {
    fn path_points(&self) -> Option<&[Point]> {
        match self {
            Element::Line(e) => Some(e.points.as_ref()),
            Element::Connector(e) => Some(e.points.as_ref()),
            _ => None,
        }
    }
    fn path_points_mut(&mut self) -> Option<&mut dyn EditablePathPoints> {
        match self {
            Element::Line(e) => Some(&mut e.points),
            Element::Connector(e) => Some(&mut e.points),
            _ => None,
        }
    }
    fn curve_mode(&self) -> CurveMode {
        match self {
            Element::Line(e) => e.line_style.curve_mode,
            _ => CurveMode::Straight,
        }
    }
    fn editable_midpoints(&self) -> bool {
        !matches!(self, Element::Connector(_))
    }
}

use crate::model::resize::ResizeContext;

/// Resize the element using the given context.
pub trait Resize {
    /// Mutate this element's geometry based on `ctx` (drag deltas, handle index, etc.).
    fn resize(&mut self, ctx: &ResizeContext);
}

/// Construct an element from a mouse-drag operation (anchor → current position).
pub trait FromDrag: Sized {
    /// Create a new element of this type given the drag start and current world-space points.
    fn from_drag(anchor: Point, current: Point, color: Color, shift: bool) -> Self;
}

/// Update an element while it is being drawn (e.g. freehand adding points).
pub trait UpdateDrag {
    /// Adjust the element in response to a mouse move during the drag that
    /// created it. `zoom` is the viewport zoom, so screen-space sampling
    /// density (freehand) stays constant at every zoom level.
    fn update_drag(&mut self, current: Point, anchor: Point, shift: bool, zoom: f64);
}

// ── Blanket trait implementations on Element ───────────────────────────

macro_rules! dispatch_element {
    ($trait:ident, $method:ident(&self $(, $arg:ident: $ty:ty)*) -> $ret:ty) => {
        impl $trait for Element {
            fn $method(&self, $($arg: $ty),*) -> $ret {
                match_element!(self, e => e.$method($($arg),*))
            }
        }
    };
    ($trait:ident, $method:ident(&mut self $(, $arg:ident: $ty:ty)*)) => {
        impl $trait for Element {
            fn $method(&mut self, $($arg: $ty),*) {
                match_element!(self, e => e.$method($($arg),*))
            }
        }
    };
}

impl Render for Element {
    fn render(&self, zoom: f64) -> leptos::View {
        match_element!(self, e => e.render(zoom))
    }

    fn render_label_mask(&self) -> leptos::View {
        match self {
            Element::Rectangle(e) => e.render_label_mask(),
            Element::Ellipse(e) => e.render_label_mask(),
            Element::Line(e) => e.render_label_mask(),
            Element::Connector(e) => e.render_label_mask(),
            Element::Chart(e) => e.render_label_mask(),
            Element::Frame(e) => e.render_label_mask(),
            other => other.render(1.0),
        }
    }

    fn render_with_label_layout(&self, layout: &embedded_text::EmbeddedTextLayout) -> leptos::View {
        match self {
            Element::Line(e) => e.render_with_label_layout(layout),
            Element::Connector(e) => e.render_with_label_layout(layout),
            other => other.render_label_mask(),
        }
    }
}

dispatch_element!(Offset, offset(&mut self, dx: f64, dy: f64));
dispatch_element!(Rotate, rotate_around(&mut self, point: Point, delta: f64));
dispatch_element!(Resize, resize(&mut self, ctx: &ResizeContext));
dispatch_element!(UpdateDrag, update_drag(&mut self, current: Point, anchor: Point, shift: bool, zoom: f64));

impl HitTest for Element {
    fn hit_test(&self, point: Point, margin: f64) -> bool {
        if let Some(layout) = embedded_text::layout_for_element(self) {
            let query = Point::unrotate(point, layout.center.x, layout.center.y, layout.rotation);
            if (query.x - layout.center.x).abs() <= layout.width / 2.0 + margin
                && (query.y - layout.center.y).abs() <= layout.height / 2.0 + margin
            {
                return true;
            }
        }
        match_element!(self, e => e.hit_test(point, margin))
    }
}

impl Bounds for Element {
    fn bounds(&self) -> Rect {
        let base = match_element!(self, e => e.bounds());
        // Only path hosts grow their bounds to fit the label; a box label is
        // laid out inside its host. Skip the wrap for boxes instead of
        // computing a layout whose only path-relevant field is `None`.
        if !matches!(self, Element::Line(_) | Element::Connector(_)) {
            return base;
        }
        let Some(layout) = embedded_text::layout_for_element(self) else {
            return base;
        };
        let x = layout.center.x - layout.width / 2.0;
        let y = layout.center.y - layout.height / 2.0;
        let left = base.x.min(x);
        let top = base.y.min(y);
        let right = (base.x + base.w).max(x + layout.width);
        let bottom = (base.y + base.h).max(y + layout.height);
        Rect::new(left, top, right - left, bottom - top)
    }
}

// ── Helpers ────────────────────────────────────────────────────────────

/// Snap an angle to the nearest `divisions`-th of a full turn.
pub(crate) fn snap_angle(angle: f64, divisions: f64) -> f64 {
    (angle / (std::f64::consts::TAU / divisions)).round() * (std::f64::consts::TAU / divisions)
}

#[cfg(test)]
mod tests {
    use super::{LodTier, StrokeStyle};

    #[test]
    fn dotted_strokes_leave_a_clear_gap() {
        assert_eq!(StrokeStyle::Dotted.stroke_dasharray(), "2 4");
    }

    #[test]
    fn repaint_pad_covers_at_least_two_screen_pixels_across_zoom_range() {
        for zoom in [
            0.1, 0.15, 0.199, 0.2, 0.24, 0.449, 0.45, 0.849, 0.85, 1.0, 4.0,
        ] {
            let tier = LodTier::from_zoom(zoom);
            let pad_world: f64 = tier
                .repaint_pad_style()
                .strip_prefix("--canvas-repaint-pad: ")
                .and_then(|s| s.strip_suffix("px;"))
                .and_then(|s| s.parse().ok())
                .expect("valid px value");
            let screen_pad = pad_world * zoom;
            assert!(
                screen_pad >= 2.0,
                "zoom {zoom} ({tier:?}) screen pad {screen_pad} < 2px"
            );
        }
    }
}
