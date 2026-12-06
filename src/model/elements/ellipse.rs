use crate::model::elements::utils::{
    rect_from_drag, render_box_with_label, resize_box, rotate_bbox, StrokePaint, SvgTransform,
};
use crate::model::resize::ResizeContext;
use crate::model::*;
use leptos::IntoView;

/// An ellipse (oval) shape defined by its bounding-box top-left, width, and height.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Ellipse {
    /// Position, size, and appearance (stroke/fill/rotation).
    pub data: ElementData,
}

impl FromDrag for Ellipse {
    fn from_drag(anchor: Point, current: Point, color: super::Color, shift: bool) -> Self {
        let (pt, w, h) = rect_from_drag(anchor, current, shift);
        Self {
            data: ElementData {
                world_point: pt,
                width: w,
                height: h,
                style: super::ElementStyle {
                    stroke_color: color,
                    ..Default::default()
                },
                ..ElementData::new(0)
            },
        }
    }
}

impl UpdateDrag for Ellipse {
    fn update_drag(&mut self, current: Point, anchor: Point, shift: bool, _zoom: f64) {
        let (pt, w, h) = rect_from_drag(anchor, current, shift);
        self.data.world_point.set(pt.x, pt.y);
        self.data.width = w;
        self.data.height = h;
    }
}

impl Render for Ellipse {
    fn render(&self, zoom: f64) -> leptos::View {
        self.render_inner(true, zoom)
    }

    fn render_label_mask(&self) -> leptos::View {
        self.render_inner(false, 1.0)
    }
}

impl Ellipse {
    fn render_inner(&self, show_label: bool, zoom: f64) -> leptos::View {
        let cx = self.data.world_point.x + self.data.width / 2.0;
        let cy = self.data.world_point.y + self.data.height / 2.0;
        let rx = self.data.width / 2.0;
        let ry = self.data.height / 2.0;
        let paint = StrokePaint::from_style(&self.data.style);
        let shape = SvgTransform::new(self.data.rotation, Point::new(cx, cy)).wrap_view(
            leptos::view! {
                <ellipse
                    cx=cx
                    cy=cy
                    rx=rx
                    ry=ry
                    fill=paint.fill
                    stroke=paint.stroke
                    stroke-width=paint.width
                    stroke-dasharray=paint.dash
                    stroke-linejoin=paint.linejoin
                    opacity=paint.opacity
                />
            }
            .into_view(),
        );
        render_box_with_label(
            &self.data,
            shape,
            show_label,
            zoom,
            super::embedded_text::layout_ellipse,
        )
    }
}

impl HitTest for Ellipse {
    fn hit_test(&self, point: Point, margin: f64) -> bool {
        let center = self.data.center();
        let pt = Point::unrotate(point, center.x, center.y, self.data.rotation);
        let hw = (self.data.width / 2.0).max(0.0);
        let hh = (self.data.height / 2.0).max(0.0);
        if self.data.style.fill_color.is_some() {
            let pad = margin + self.data.style.stroke_width.max(0.0) / 2.0;
            let rx = hw + pad;
            let ry = hh + pad;
            if rx <= 0.0 || ry <= 0.0 {
                return false;
            }
            let dx = (pt.x - center.x) / rx;
            let dy = (pt.y - center.y) / ry;
            return dx.hypot(dy) <= 1.0;
        }
        let dx = (pt.x - center.x) / hw.max(1.0);
        let dy = (pt.y - center.y) / hh.max(1.0);
        let dist = dx.hypot(dy);
        let edge_dist = (dist - 1.0).abs() * hw.min(hh).max(1.0);
        edge_dist <= margin + self.data.style.stroke_width
    }
}

impl Bounds for Ellipse {
    fn bounds(&self) -> Rect {
        self.data.bounds()
    }
}

impl Offset for Ellipse {
    fn offset(&mut self, dx: f64, dy: f64) {
        self.data.world_point.offset(dx, dy);
    }
}

impl Rotate for Ellipse {
    fn rotate_around(&mut self, point: Point, delta: f64) {
        rotate_bbox(&mut self.data, point, delta);
    }
}

impl Resize for Ellipse {
    fn resize(&mut self, ctx: &ResizeContext) {
        resize_box(&mut self.data, ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ellipse(filled: bool, rotation: f64) -> Ellipse {
        let mut data = ElementData::new(1);
        data.world_point = Point::new(0.0, 0.0);
        data.width = 200.0;
        data.height = 100.0;
        data.rotation = rotation;
        data.style.stroke_width = 2.0;
        data.style.fill_color = filled.then(|| Color::new(Color::BLUE));
        Ellipse { data }
    }

    #[test]
    fn filled_ellipse_rejects_bbox_corner_and_hits_interior() {
        let e = ellipse(true, 0.0);
        // Center and points along axes are inside.
        assert!(e.hit_test(Point::new(100.0, 50.0), 4.0));
        assert!(e.hit_test(Point::new(199.0, 50.0), 4.0));
        // Bounding-box corner (0, 0) lies well outside the ellipse interior.
        assert!(!e.hit_test(Point::new(0.0, 0.0), 4.0));
        assert!(!e.hit_test(Point::new(10.0, 5.0), 4.0));
    }

    #[test]
    fn rotated_filled_and_unfilled_ellipse_hit_test() {
        // 90-degree rotation swaps visual major/minor axes around center (100, 50):
        // visual semi-axes become rx=50 (horizontal), ry=100 (vertical).
        let filled = ellipse(true, std::f64::consts::FRAC_PI_2);
        assert!(filled.hit_test(Point::new(100.0, 50.0), 4.0));
        // Along rotated vertical major axis (y = 50 + 95 = 145): inside.
        assert!(filled.hit_test(Point::new(100.0, 145.0), 4.0));
        // Along unrotated horizontal major axis (x = 195, y = 50): outside rotated ellipse.
        assert!(!filled.hit_test(Point::new(195.0, 50.0), 4.0));
        // Corner of rotated bbox (150, 150): outside ellipse.
        assert!(!filled.hit_test(Point::new(150.0, 150.0), 4.0));

        let unfilled = ellipse(false, std::f64::consts::FRAC_PI_2);
        // Center is empty on an unfilled ellipse.
        assert!(!unfilled.hit_test(Point::new(100.0, 50.0), 4.0));
        // Perimeter along rotated vertical axis (y = 50 + 100 = 150) hits.
        assert!(unfilled.hit_test(Point::new(100.0, 150.0), 4.0));
        // Perimeter along rotated horizontal axis (x = 100 + 50 = 150) hits.
        assert!(unfilled.hit_test(Point::new(150.0, 50.0), 4.0));
        // Unrotated right edge (200, 50) misses.
        assert!(!unfilled.hit_test(Point::new(200.0, 50.0), 4.0));
    }
}
