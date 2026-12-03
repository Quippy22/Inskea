use super::{longest_word_width, Text, FONT_FAMILY, MIN_FONT_SIZE};
use crate::model::resize::{
    resize_bbox, resize_scale_element, rotate_point_around, ResizeContext, ResizeHandle,
    ResizeScale, MIN_ELEMENT_SIZE,
};
use crate::model::{ElementData, Point, Rect, Resize};

impl Resize for Text {
    fn resize(&mut self, ctx: &ResizeContext) {
        let orig = ctx.orig.data();
        if ctx.multi {
            self.resize_multi(ctx, orig);
            return;
        }
        match ctx.handle {
            // Side handles: only width is free, so wrap words to the new width.
            ResizeHandle::E | ResizeHandle::W => self.resize_side(ctx, orig),
            // Corner and top/bottom handles scale the whole box as one thing —
            // the font size changes and the text keeps its shape.
            _ => self.resize_scale(ctx, orig),
        }
    }
}

impl Text {
    /// E/W drag: recompute `data.width`, soft-wrap the words into it, clamp
    /// the width at the longest word, and derive the height from the lines.
    fn resize_side(&mut self, ctx: &ResizeContext, orig: &ElementData) {
        let rotation = orig.rotation;
        let center = Point::new(
            orig.world_point.x + orig.width / 2.0,
            orig.world_point.y + orig.height / 2.0,
        );
        let local_pointer = rotate_point_around(ctx.pointer_world, center, -rotation);
        let anchor = ctx.handle.opposite_anchor(orig);
        let fs = orig.style.font_size.max(MIN_FONT_SIZE);
        let min_w = longest_word_width(&self.wrapped.raw, fs, FONT_FAMILY).max(MIN_ELEMENT_SIZE);

        let mut new_w = if ctx.alt {
            (2.0 * (local_pointer.x - center.x).abs()).max(MIN_ELEMENT_SIZE)
        } else {
            (local_pointer.x - anchor.x).abs().max(MIN_ELEMENT_SIZE)
        };
        // The box never narrows below the widest single word.
        new_w = new_w.max(min_w);

        let new_local_x = if ctx.alt {
            center.x - new_w / 2.0
        } else {
            // E keeps the left edge at the anchor; W keeps the right edge there.
            match ctx.handle {
                ResizeHandle::E => anchor.x,
                ResizeHandle::W => anchor.x - new_w,
                _ => unreachable!(),
            }
        };

        let new_center = Point::new(new_local_x + new_w / 2.0, center.y);
        let c = rotate_point_around(new_center, center, rotation);
        self.data.world_point = Point::new(c.x - new_w / 2.0, c.y - orig.height / 2.0);
        self.data.width = new_w;
        self.recalc();
    }

    /// Corner/down drag: scale width, height, and font size uniformly around
    /// the anchor (or, with Alt, around the center). The width-to-font ratio
    /// is preserved, so re-wrapping yields the same line breaks and the text
    /// keeps its shape.
    fn resize_scale(&mut self, ctx: &ResizeContext, orig: &ElementData) {
        let rotation = orig.rotation;
        let center = Point::new(
            orig.world_point.x + orig.width / 2.0,
            orig.world_point.y + orig.height / 2.0,
        );
        let (free_x, free_y) = ctx.handle.free_axes();
        if orig.width <= 0.0 || orig.height <= 0.0 {
            return;
        }
        let anchor = ctx.handle.opposite_anchor(orig);
        let local_pointer = rotate_point_around(ctx.pointer_world, center, -rotation);
        let scale = if ctx.alt {
            let distance = if free_x {
                2.0 * (local_pointer.x - center.x).abs()
            } else {
                2.0 * (local_pointer.y - center.y).abs()
            };
            distance / if free_x { orig.width } else { orig.height }
        } else if free_x && free_y {
            // Corner: measure both axes against the grab point. The scale
            // starts at exactly 1 (the handle sits outside the layout box, so
            // an absolute measure would jump on pointer-down) and a drag that
            // leans vertical still scales, instead of only hearing the
            // horizontal travel and appearing to lock.
            let start = rotate_point_around(ctx.start_world, center, -rotation);
            let sx = 1.0
                + ((local_pointer.x - anchor.x).abs() - (start.x - anchor.x).abs()) / orig.width;
            let sy = 1.0
                + ((local_pointer.y - anchor.y).abs() - (start.y - anchor.y).abs()) / orig.height;
            // Follow whichever axis the pointer actually moved along; taking
            // the larger factor would block shrinking drags on the other axis.
            if (sx - 1.0).abs() >= (sy - 1.0).abs() {
                sx
            } else {
                sy
            }
        } else {
            (local_pointer.y - anchor.y).abs() / orig.height
        };
        // Never shrink below the minimum font size.
        let min_scale = MIN_FONT_SIZE / orig.style.font_size.max(MIN_FONT_SIZE);
        let scale = scale.max(min_scale);

        let new_w = orig.width * scale;
        let new_h = orig.height * scale;
        let new_fs = orig.style.font_size * scale;

        let new_local_x = if ctx.alt {
            center.x - new_w / 2.0
        } else if (anchor.x - orig.world_point.x).abs() < 0.001 {
            orig.world_point.x
        } else {
            anchor.x - new_w
        };
        let new_local_y = if ctx.alt {
            center.y - new_h / 2.0
        } else if (anchor.y - orig.world_point.y).abs() < 0.001 {
            orig.world_point.y
        } else {
            anchor.y - new_h
        };

        let new_center = Point::new(new_local_x + new_w / 2.0, new_local_y + new_h / 2.0);
        let c = rotate_point_around(new_center, center, rotation);
        self.data.world_point = Point::new(c.x - new_w / 2.0, c.y - new_h / 2.0);
        self.data.width = new_w;
        self.data.style.font_size = new_fs.max(MIN_FONT_SIZE);
        // Keep the existing line breaks: width and font scaled by the same
        // factor, so the same words still fit each line.
        self.recalc_height();
    }

    /// Multi-select resize: scale the box and the font together.
    fn resize_multi(&mut self, ctx: &ResizeContext, orig: &ElementData) {
        if let Some((pos, size)) = resize_bbox(
            Point::new(ctx.bx, ctx.by),
            Point::new(ctx.bw, ctx.bh),
            ctx.pointer_world,
            ctx.handle,
            ctx.shift,
            ctx.alt,
        ) {
            let obw = ctx.bw.max(MIN_ELEMENT_SIZE);
            let sx = size.x / obw;
            resize_scale_element(
                &mut self.data,
                orig,
                ResizeScale {
                    position: pos,
                    size,
                    original_bounds: Rect::new(ctx.bx, ctx.by, ctx.bw, ctx.bh),
                    scale_height: false,
                },
            );
            self.data.style.font_size = (orig.style.font_size * sx).max(MIN_FONT_SIZE);
            // Same line breaks, scaled: group scaling keeps the text's shape.
            self.recalc_height();
        }
    }
}

// Under wasm the app measures with the real font; natively (tests) it falls
// back to a deterministic heuristic of `0.55 * chars * font_size`.
