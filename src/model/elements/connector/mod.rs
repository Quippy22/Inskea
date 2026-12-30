mod attachment;
mod routing;
#[cfg(test)]
mod tests;

#[cfg(test)]
pub use attachment::nearest_connection_point;
pub use attachment::{all_connection_points, binding_point, connection_points};

use crate::model::elements::path::{
    bounds_of_points, eval_cubic_bezier, hit_test_path, path_d, scale_points, segment_cubic_bezier,
    CurveMode,
};
use crate::model::elements::utils::{arrowhead_polyline, line_endpoints, write_coord};
use crate::model::resize::ResizeContext;
use crate::model::*;
use leptos::IntoView;

/// How far (in screen pixels) an endpoint is attracted to a connection point.
pub const SNAP_SCREEN_PX: f64 = 14.0;

/// How many connection points a shape exposes: a 3×3 grid of corners, edge
/// midpoints, and the centre.
pub const CONNECTION_POINT_COUNT: usize = 9;

/// How close (in world units) a dragged elbow run must come to another run
/// before it snaps onto it. Aligned runs then collapse into one.
pub const ELBOW_MERGE_MARGIN: f64 = 8.0;

/// A point on a shape an endpoint can be attached to.
///
/// The index is stable for the shape's lifetime: it always addresses the same
/// position in the 3×3 grid, even when the shape is moved or resized.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ConnectionEnd {
    pub element: ElementId,
    pub point: u8,
}

impl ConnectionEnd {
    pub fn new(element: ElementId, point: usize) -> Self {
        Self {
            element,
            point: point as u8,
        }
    }

    pub fn index(self) -> usize {
        self.point as usize
    }
}

/// Routing style for a connector.
///
/// The names read backwards on purpose: files and the panel call the plain
/// line "Direct" and the elbow "Straight". Keep the serde names pinned so old
/// `.skea` files still resolve to the route they were drawn with.
#[derive(Clone, Copy, Debug, PartialEq, Default, serde::Serialize, serde::Deserialize)]
#[repr(u8)]
pub enum ConnectorVariant {
    /// A direct line between the two endpoints; shown as "Direct".
    #[default]
    #[serde(rename = "Straight")]
    Direct,
    /// A smoothly bowed curve between the two endpoints.
    Curved,
    /// An orthogonal elbow that runs around the shapes; shown as "Straight".
    #[serde(rename = "Direct")]
    Straight,
}

/// A line or arrow that can stay attached to connection points on two shapes.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Connector {
    pub data: ElementData,
    /// Endpoints (and optional interior bends) in world space.
    pub points: Box<[Point]>,
    /// Stroke/arrowhead appearance, shared with lines.
    pub line_style: LineStyle,
    /// Routing style.
    #[serde(default)]
    pub variant: ConnectorVariant,
    /// Shape point held by the first endpoint.
    #[serde(default)]
    pub start_binding: Option<ConnectionEnd>,
    /// Shape point held by the last endpoint.
    #[serde(default)]
    pub end_binding: Option<ConnectionEnd>,
    /// Manual curvature, as a signed fraction of the chord. Positive bows to
    /// the left of the start → end direction. `None` uses the route's default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub curve_bend: Option<f64>,
    /// Where the elbow's middle section sits between the endpoints, as a
    /// fraction of the dominant axis. `None` centres it. Only used while no
    /// hand-shaped bends are stored.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub elbow_split: Option<f64>,
    /// Interior vertices of a hand-shaped elbow route, stored as fractions of
    /// the endpoint span. Empty keeps the default two-bend route.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub elbow_bends: Vec<Point>,
    /// Orientation of the elbow coordinate frame in radians. `0.0` keeps runs
    /// aligned with the world axes; rotating the connector advances this angle
    /// so orthogonal bends spin rigidly with the selection.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub elbow_angle: f64,
    /// Position of an attached text label along the route (`0.1..=0.9`, default `0.5`).
    #[serde(
        default = "default_label_position",
        skip_serializing_if = "is_default_label_position"
    )]
    pub label_position: f64,
}

fn is_zero(value: &f64) -> bool {
    *value == 0.0
}

pub(crate) fn default_label_position() -> f64 {
    0.5
}

pub(crate) fn is_default_label_position(value: &f64) -> bool {
    (*value - 0.5).abs() < 1e-6
}

/// Which route handle the pointer grabbed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RouteHandle {
    /// The point that changes a curved connector's bow.
    Curve,
    /// A section midpoint that reshapes an elbow connector, by section index.
    Elbow(usize),
}

impl Connector {
    pub fn new(a: Point, b: Point, color: Color, variant: ConnectorVariant) -> Self {
        Self {
            data: ElementData {
                style: super::ElementStyle {
                    stroke_color: color,
                    ..Default::default()
                },
                ..ElementData::new(0)
            },
            points: vec![a, b].into_boxed_slice(),
            line_style: LineStyle::default(),
            variant,
            start_binding: None,
            end_binding: None,
            curve_bend: None,
            elbow_split: None,
            elbow_bends: Vec::new(),
            elbow_angle: 0.0,
            label_position: 0.5,
        }
    }

    pub fn from_line(
        line: Line,
        variant: ConnectorVariant,
        start_binding: Option<ConnectionEnd>,
        end_binding: Option<ConnectionEnd>,
    ) -> Self {
        Self {
            data: line.data,
            points: line.points,
            line_style: line.line_style,
            variant,
            start_binding,
            end_binding,
            curve_bend: None,
            elbow_split: None,
            elbow_bends: Vec::new(),
            elbow_angle: 0.0,
            label_position: 0.5,
        }
    }

    /// The point an endpoint is attached to, if it is still bound.
    pub fn binding(&self, start: bool) -> Option<ConnectionEnd> {
        if start {
            self.start_binding
        } else {
            self.end_binding
        }
    }

    pub fn set_binding(&mut self, start: bool, binding: Option<ConnectionEnd>) {
        if start {
            self.start_binding = binding;
        } else {
            self.end_binding = binding;
        }
    }

    /// Update the endpoint at `index`, detaching it unless a binding is given.
    pub fn set_endpoint(&mut self, index: usize, point: Point, binding: Option<ConnectionEnd>) {
        if index < self.points.len() {
            self.points[index] = point;
        }
        if index == 0 {
            self.start_binding = binding;
        } else if index + 1 == self.points.len() {
            self.end_binding = binding;
        }
    }

    fn first(&self) -> Option<Point> {
        self.points.first().copied()
    }

    fn last(&self) -> Option<Point> {
        self.points.last().copied()
    }

    /// Move every point, bound or not. Only used for chunk storage; see
    /// [`Element::translate_storage`].
    pub fn translate_all(&mut self, dx: f64, dy: f64) {
        self.data.world_point.offset(dx, dy);
        for point in self.points.iter_mut() {
            point.offset(dx, dy);
        }
    }
}

impl FromDrag for Connector {
    fn from_drag(anchor: Point, current: Point, color: Color, shift: bool) -> Self {
        let (a, b) = line_endpoints(anchor, current, shift);
        Connector::new(a, b, color, ConnectorVariant::default())
    }
}

impl UpdateDrag for Connector {
    fn update_drag(&mut self, current: Point, anchor: Point, shift: bool, _zoom: f64) {
        let (a, b) = line_endpoints(anchor, current, shift);
        if self.points.len() >= 2 {
            self.points[0] = a;
            self.points[1] = b;
        }
    }
}

impl Render for Connector {
    fn render(&self, zoom: f64) -> leptos::View {
        self.render_inner(true, zoom)
    }

    fn render_label_mask(&self) -> leptos::View {
        self.render_inner(false, 1.0)
    }

    fn render_with_label_layout(
        &self,
        layout: &super::embedded_text::EmbeddedTextLayout,
    ) -> leptos::View {
        let route = self.needs_route_for_shape().then(|| self.route_cow());
        self.render_masked_with_route(route.as_deref(), layout, None)
    }
}

impl Connector {
    fn needs_route_for_shape(&self) -> bool {
        self.variant == ConnectorVariant::Straight
            || self.line_style.has_start_arrowhead
            || self.line_style.has_end_arrowhead
    }

    fn render_inner(&self, show_label: bool, zoom: f64) -> leptos::View {
        let label = self
            .data
            .embedded_text
            .as_ref()
            .filter(|label| !label.wrapped.raw.is_empty());
        if label.is_none() && !self.needs_route_for_shape() {
            return self.shape_with_route(None);
        }
        let route = self.route_cow();
        if let Some(label) = label {
            if let Some(layout) = super::embedded_text::layout_connector_for_zoom_at(
                &self.data,
                &route,
                zoom,
                self.label_position,
            ) {
                return self.render_masked_with_route(
                    Some(&route),
                    &layout,
                    show_label.then_some(label),
                );
            }
        }
        self.shape_with_route(Some(&route))
    }

    /// The bare route and arrowheads, with no label gap.
    fn shape_with_route(&self, route: Option<&[Point]>) -> leptos::View {
        let sw = self.data.style.stroke_width;
        let stroke = self.data.style.stroke_color.to_hex();
        let dash = self.data.style.stroke_style.stroke_dasharray();
        let linejoin = self.data.style.edge_style.stroke_linejoin();
        let linecap = self.data.style.edge_style.stroke_linecap();
        let d = self.path_d_for_route(route);
        let opacity = self.data.style.opacity;
        let (start_arrow, end_arrow) =
            if self.line_style.has_start_arrowhead || self.line_style.has_end_arrowhead {
                match route {
                    Some(route) => self.arrowheads_for_route(route, sw),
                    None => self.arrowheads(sw),
                }
            } else {
                (None, None)
            };

        leptos::view! {
            <g
                stroke=stroke
                stroke-width=sw
                fill="none"
                stroke-linejoin=linejoin
                stroke-linecap=linecap
                stroke-dasharray=dash
                opacity=opacity
                shape-rendering="geometricPrecision"
            >
                <path d=d />
                {start_arrow.map(|p| leptos::view! { <polyline points=p /> })}
                {end_arrow.map(|p| leptos::view! { <polyline points=p /> })}
            </g>
        }
        .into_view()
    }

    /// The route with `layout`'s gap cut out, plus the glyphs when `label` is
    /// given.
    fn render_masked_with_route(
        &self,
        route: Option<&[Point]>,
        layout: &super::embedded_text::EmbeddedTextLayout,
        label: Option<&super::text::EmbeddedText>,
    ) -> leptos::View {
        let mask_id = super::embedded_text::mask_id(&self.data);
        let masked = super::embedded_text::mask_path(self.shape_with_route(route), layout, mask_id);
        let text = label.map(|label| {
            super::embedded_text::render_label(label, layout, self.data.style.opacity)
        });
        leptos::view! { <g>{masked}{text}</g> }.into_view()
    }
}

impl HitTest for Connector {
    fn hit_test(&self, point: Point, margin: f64) -> bool {
        let route = self.route_points();
        if hit_test_path(
            &route,
            CurveMode::Straight,
            (point.x, point.y),
            margin + self.data.style.stroke_width,
        ) {
            return true;
        }
        if let Some(layout) =
            super::embedded_text::layout_connector_at(&self.data, &route, self.label_position)
        {
            let half_w = layout.mask_width / 2.0 + margin;
            let half_h = layout.height / 2.0 + margin;
            return (point.x - layout.center.x).abs() <= half_w
                && (point.y - layout.center.y).abs() <= half_h;
        }
        false
    }
}

impl Bounds for Connector {
    fn bounds(&self) -> Rect {
        let route = self.route_points();
        let mut rect = bounds_of_points(&route);
        if self
            .data
            .embedded_text
            .as_ref()
            .is_some_and(|l| !l.wrapped.raw.is_empty())
        {
            if let Some(layout) =
                super::embedded_text::layout_connector_at(&self.data, &route, self.label_position)
            {
                let label_rect = Rect::new(
                    layout.center.x - layout.mask_width / 2.0,
                    layout.center.y - layout.height / 2.0,
                    layout.mask_width,
                    layout.height,
                );
                rect = rect.union(&label_rect);
            }
        }
        rect
    }
}

impl Offset for Connector {
    fn offset(&mut self, dx: f64, dy: f64) {
        self.data.world_point.offset(dx, dy);
        let last = self.points.len().saturating_sub(1);
        for (index, point) in self.points.iter_mut().enumerate() {
            let bound = (index == 0 && self.start_binding.is_some())
                || (index == last && self.end_binding.is_some());
            if !bound {
                point.offset(dx, dy);
            }
        }
    }
}

impl Rotate for Connector {
    fn rotate_around(&mut self, pivot: Point, delta: f64) {
        if delta != 0.0 {
            let rot = crate::model::Rotation2D::from_radians(delta);
            let last = self.points.len().saturating_sub(1);
            for (index, point) in self.points.iter_mut().enumerate() {
                let bound = (index == 0 && self.start_binding.is_some())
                    || (index == last && self.end_binding.is_some());
                if !bound {
                    rot.rotate_in_place(point, pivot);
                }
            }
        }
        if self.variant == ConnectorVariant::Straight {
            self.elbow_angle += delta;
        }
    }
}

impl Resize for Connector {
    fn resize(&mut self, ctx: &ResizeContext) {
        let orig: std::borrow::Cow<'_, [Point]> = match ctx.orig {
            Element::Connector(connector) => std::borrow::Cow::Borrowed(&connector.points),
            _ => std::borrow::Cow::Owned(self.points.to_vec()),
        };
        scale_points(&mut self.points, ctx, &orig);
        let last = self.points.len().saturating_sub(1);
        if self.start_binding.is_some() && !orig.is_empty() {
            self.points[0] = orig[0];
        }
        if self.end_binding.is_some() && last < orig.len() {
            self.points[last] = orig[last];
        }
    }
}

impl PathPoints for Connector {
    fn path_points(&self) -> Option<&[Point]> {
        Some(self.points.as_ref())
    }
    fn path_points_mut(&mut self) -> Option<&mut dyn EditablePathPoints> {
        Some(&mut self.points)
    }
    fn curve_mode(&self) -> CurveMode {
        CurveMode::Straight
    }
    fn editable_midpoints(&self) -> bool {
        false
    }
}
