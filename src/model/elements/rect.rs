use crate::model::elements::utils::{
    rect_from_drag, render_box_with_label, resize_box, rotate_bbox, StrokePaint, SvgTransform,
};
use crate::model::resize::ResizeContext;
use crate::model::*;
use leptos::IntoView;

pub(crate) const MIN_DIMENSION: f64 = 1.0;

/// A rectangle shape defined by its top-left corner, width, and height.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Rectangle {
    /// Position, size, and appearance (stroke/fill/rotation).
    pub data: ElementData,
}

impl FromDrag for Rectangle {
    fn from_drag(anchor: Point, current: Point, color: Color, shift: bool) -> Self {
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

impl UpdateDrag for Rectangle {
    fn update_drag(&mut self, current: Point, anchor: Point, shift: bool, _zoom: f64) {
        let (pt, w, h) = rect_from_drag(anchor, current, shift);
        self.data.world_point.set(pt.x, pt.y);
        self.data.width = w;
        self.data.height = h;
    }
}

impl Render for Rectangle {
    fn render(&self, zoom: f64) -> leptos::View {
        self.render_inner(true, zoom)
    }

    fn render_label_mask(&self) -> leptos::View {
        self.render_inner(false, 1.0)
    }
}

impl Rectangle {
    fn render_inner(&self, show_label: bool, zoom: f64) -> leptos::View {
        let x = self.data.world_point.x;
        let y = self.data.world_point.y;
        let w = self.data.width;
        let h = self.data.height;
        let paint = StrokePaint::from_style(&self.data.style);
        let (rx, ry) = match self.data.style.edge_style {
            super::EdgeStyle::Rounded => (self.data.style.roundness, self.data.style.roundness),
            super::EdgeStyle::Sharp => (0.0, 0.0),
        };
        let shape = SvgTransform::for_data(&self.data).wrap_view(
            leptos::view! {
                <rect
                    x=x
                    y=y
                    width=w
                    height=h
                    fill=paint.fill
                    stroke=paint.stroke
                    stroke-width=paint.width
                    stroke-dasharray=paint.dash
                    stroke-linejoin=paint.linejoin
                    rx=rx
                    ry=ry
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
            super::embedded_text::layout_rectangle,
        )
    }
}

impl HitTest for Rectangle {
    fn hit_test(&self, point: Point, margin: f64) -> bool {
        let pt = self.data.unrotate_point(point);
        if !self.data.bounds().padded(margin).contains_point(pt) {
            return false;
        }
        if self.data.style.fill_color.is_some() {
            return true;
        }
        let dl = (pt.x - self.data.world_point.x).abs();
        let dr = (pt.x - (self.data.world_point.x + self.data.width)).abs();
        let dt = (pt.y - self.data.world_point.y).abs();
        let db = (pt.y - (self.data.world_point.y + self.data.height)).abs();
        dl.min(dr).min(dt).min(db) <= margin + self.data.style.stroke_width
    }
}

impl Bounds for Rectangle {
    fn bounds(&self) -> Rect {
        self.data.bounds()
    }
}

impl Offset for Rectangle {
    fn offset(&mut self, dx: f64, dy: f64) {
        self.data.world_point.offset(dx, dy);
    }
}

impl Rotate for Rectangle {
    fn rotate_around(&mut self, point: Point, delta: f64) {
        rotate_bbox(&mut self.data, point, delta);
    }
}

impl Resize for Rectangle {
    fn resize(&mut self, ctx: &ResizeContext) {
        resize_box(&mut self.data, ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::resize::{ResizeContext, ResizeHandle};

    fn ctx<'a>(orig: &'a Element, pointer: Point) -> ResizeContext<'a> {
        ResizeContext {
            orig,
            handle: ResizeHandle::W,
            pointer_world: pointer,
            start_world: Point::new(0.0, 50.0),
            shift: false,
            alt: false,
            multi: false,
            bx: 0.0,
            by: 0.0,
            bw: 100.0,
            bh: 100.0,
        }
    }

    #[test]
    fn west_resize_uses_the_original_anchor_after_crossing() {
        let mut rect = Rectangle {
            data: ElementData::new(1),
        };
        let orig = Element::Rectangle(rect.clone());

        rect.resize(&ctx(&orig, Point::new(98.0, 50.0)));
        assert!((rect.data.world_point.x - 95.0).abs() < 0.01);
        assert!((rect.data.width - 5.0).abs() < 0.01);

        rect.resize(&ctx(&orig, Point::new(130.0, 50.0)));
        assert!((rect.data.world_point.x - 100.0).abs() < 0.01);
        assert!((rect.data.width - 30.0).abs() < 0.01);
    }
}
