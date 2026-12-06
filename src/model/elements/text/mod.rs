mod metrics;
mod resize;
#[cfg(test)]
mod tests;
mod wrap;

pub(crate) use metrics::{invalidate_metrics_cache, measure_text_extent, measure_text_width};
pub(crate) use wrap::natural_line_width;
pub use wrap::{longest_word_width, WrappedText};

use crate::model::elements::utils::rotate_bbox;
use crate::model::*;
use leptos::IntoView;

pub(crate) const MIN_FONT_SIZE: f64 = 12.0;
pub(crate) const TEXT_ASCENT_RATIO: f64 = 0.85;
/// Font family used for all text rendering and editing.
pub(crate) const FONT_FAMILY: &str = "Cabin";

/// Font stack for rendered and exported text: the bundled font when it is
/// available, and the generic sans-serif fallback otherwise. `@font-face`
/// registration uses `FONT_FAMILY` alone.
pub(crate) const FONT_STACK: &str = "Cabin, sans-serif";

/// Horizontal alignment of the text within its box. Left is the default;
/// Center and Right only show a difference once the box is wider than a line
/// (i.e. after a side-resize wraps written text into a column).
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[repr(u8)]
#[serde(rename_all = "lowercase")]
pub enum TextAlign {
    #[default]
    Left,
    Center,
    Right,
}

impl TextAlign {
    /// SVG `text-anchor` value for this alignment.
    pub fn anchor(&self) -> &'static str {
        match self {
            TextAlign::Left => "start",
            TextAlign::Center => "middle",
            TextAlign::Right => "end",
        }
    }

    /// CSS `text-align` value for this alignment.
    pub fn css(&self) -> &'static str {
        match self {
            TextAlign::Left => "left",
            TextAlign::Center => "center",
            TextAlign::Right => "right",
        }
    }
}

/// Text attached to a shape or path. Its position and wrapping are derived
/// from the host element, so the label follows every transform automatically.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct EmbeddedText {
    pub wrapped: WrappedText,
    pub color: Color,
    /// Font size before scaling with the host element.
    pub font_size: f64,
    /// Host size when the label was first created, used as the scale baseline.
    #[serde(default = "default_reference_size")]
    pub reference_width: f64,
    #[serde(default = "default_reference_size")]
    pub reference_height: f64,
}

fn default_reference_size() -> f64 {
    1.0
}

impl EmbeddedText {
    pub fn new(color: Color, font_size: f64, width: f64, height: f64) -> Self {
        Self {
            wrapped: WrappedText::raw_only(""),
            color,
            font_size: font_size.max(MIN_FONT_SIZE),
            reference_width: width.abs().max(1.0),
            reference_height: height.abs().max(1.0),
        }
    }

    pub fn set_content(&mut self, text: &str) {
        self.wrapped.set_raw_only(text);
    }
}

// ── Text element ───────────────────────────────────────────────────────

/// A piece of text rendered as SVG.
///
/// `data.width` is the wrap width: side (E/W) resizing soft-wraps whole words
/// into it (never narrower than the longest word), while corner/down resizing
/// scales the whole box by changing the font size. `data.height` follows the
/// wrapped line count.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Text {
    /// Position, font size, and fill colour.
    pub data: ElementData,
    /// Text content split on hard line breaks.
    pub wrapped: WrappedText,
    /// Horizontal alignment of the lines within the box.
    #[serde(default)]
    pub align: TextAlign,
}

impl Text {
    /// The wrap column the text sits in: `data.width`, or the text's own
    /// width when it is a fresh, unwrapped (yet unsized) box. Alignment
    /// positions each line inside this column.
    pub fn column_width(&self) -> f64 {
        self.data.width.max(0.0)
    }
}

impl Text {
    /// Recompute the display lines (soft-wrapping whole words to fit
    /// `data.width`) and derive `data.height` from the line count.
    pub(crate) fn recalc(&mut self) {
        let fs = self.data.style.font_size.max(MIN_FONT_SIZE);
        let ff = FONT_FAMILY;
        self.wrapped.rebuild(self.data.width, fs, ff);
        self.recalc_height();
    }

    /// Derive `data.height` from the existing display lines. Used by the
    /// uniform-scale path, where width and font scale together so the line
    /// breaks must not be recomputed (re-measuring words each frame on the
    /// wrap threshold is what makes the text flicker).
    fn recalc_height(&mut self) {
        let fs = self.data.style.font_size.max(MIN_FONT_SIZE);
        let num_lines = self.wrapped.lines.len().max(1);
        self.data.height = num_lines as f64 * fs * 1.2;
    }

    pub fn set_content(&mut self, raw: &str) {
        self.wrapped.set_raw(raw);
        self.recalc();
    }

    /// Change horizontal alignment without moving the visible text block.
    ///
    /// Alignment changes the position of shorter wrapped lines inside the
    /// column, but the text element itself should remain anchored where the
    /// user placed it. Since `visual_bounds` is intentionally tight around
    /// the glyphs, changing alignment would otherwise move its left edge and
    /// make the selected element jump.
    pub fn set_alignment(&mut self, align: TextAlign) {
        if self.align == align {
            return;
        }

        let before_x = self.visual_bounds().x;
        self.align = align;
        let after_x = self.visual_bounds().x;
        let local_dx = before_x - after_x;

        // Keep the element's visual anchor stable in world space by rotating
        // the local horizontal shift into the text's rotated frame.
        let mut delta = Point::new(local_dx, 0.0);
        if self.data.rotation != 0.0 {
            delta.rotate_around(Point::new(0.0, 0.0), self.data.rotation);
        }
        self.data.world_point.offset(delta.x, delta.y);
    }

    /// Recompute the box after the font size changed externally (style panel).
    /// A box that was soft-wrapped keeps its wrap width and re-wraps against
    /// it; a box at its natural width grows with the new font so it never
    /// accidentally truncates.
    pub(crate) fn font_changed(&mut self) {
        let fs = self.data.style.font_size.max(MIN_FONT_SIZE);
        let ff = FONT_FAMILY;
        let hard_lines = self.wrapped.raw.split('\n').count();
        let wrapped = self.wrapped.lines.len() > hard_lines;
        if !wrapped {
            let natural = natural_line_width(&self.wrapped.raw, fs, ff);
            if self.data.width < natural {
                self.data.width = natural;
            }
        }
        self.recalc();
    }
}

impl FromDrag for Text {
    fn from_drag(anchor: Point, _current: Point, color: Color, _shift: bool) -> Self {
        let mut data = ElementData::new(0);
        data.world_point.set(anchor.x, anchor.y);
        data.width = 0.0;
        data.height = 0.0;
        data.style.stroke_color = color;
        Self {
            data,
            wrapped: WrappedText::new(""),
            align: TextAlign::Left,
        }
    }
}

impl UpdateDrag for Text {
    fn update_drag(&mut self, _current: Point, _anchor: Point, _shift: bool, _zoom: f64) {
        // Text elements are placed on click, not dragged to size.
    }
}

impl Text {
    /// True when zoomed out far enough that glyphs fall below readable pixel
    /// height and should render as a lightweight placeholder block instead.
    pub(crate) fn is_simplified_lod(font_size: f64, zoom: f64) -> bool {
        zoom < super::LodTier::FULL_DETAIL_ZOOM && font_size * zoom < 8.5
    }

    /// True when zoomed out so far that even a placeholder block is too tiny
    /// to contribute anything visible (< 2.5px tall on screen).
    pub(crate) fn is_culled_lod(font_size: f64, zoom: f64) -> bool {
        zoom < super::LodTier::FULL_DETAIL_ZOOM && font_size * zoom < 2.5
    }
}

impl Render for Text {
    fn render(&self, zoom: f64) -> leptos::View {
        let font_size = self.data.style.font_size.max(MIN_FONT_SIZE);
        if Self::is_culled_lod(font_size, zoom) {
            return ().into_view();
        }
        let font_family = FONT_STACK;
        let lines = &self.wrapped.lines;
        let x = self.data.world_point.x;
        let baseline = self.data.world_point.y + font_size * TEXT_ASCENT_RATIO;
        let opacity = self.data.style.opacity;
        // Text is always painted with the stroke colour: that is the colour
        // the panel's swatches edit. (A fill colour can be inherited from the
        // default style, but it is meaningless for glyphs and used to make
        // the swatches look dead.)
        let fill = self.data.style.stroke_color.to_hex();

        if Self::is_simplified_lod(font_size, zoom) {
            let vb = self.visual_bounds();
            let bw = vb.w.max(2.0);
            let bh = vb.h.max(2.0);
            let rect_view = leptos::view! {
                <rect
                    x=vb.x
                    y=vb.y
                    width=bw
                    height=bh
                    rx=2.0
                    fill=fill
                    opacity=opacity * 0.45
                    pointer-events="none"
                />
            }
            .into_view();
            return if self.data.rotation == 0.0 {
                rect_view
            } else {
                let cx = x + self.data.width / 2.0;
                let cy = self.data.world_point.y + self.data.height / 2.0;
                let deg = self.data.rotation.to_degrees();
                leptos::view! { <g transform=format!("rotate({} {} {})", deg, cx, cy)>{rect_view}</g> }
                    .into_view()
            };
        }

        // Alignment anchors each line inside the box column: lines of
        // different widths drift against `anchor_x` per `text-anchor`.
        let anchor = self.align.anchor();
        let anchor_x = match self.align {
            TextAlign::Left => x,
            TextAlign::Center => x + self.column_width() / 2.0,
            TextAlign::Right => x + self.column_width(),
        };

        let inner = if lines.len() <= 1 {
            leptos::view! {
                <text
                    x=anchor_x.to_string()
                    y=baseline.to_string()
                    fill=fill
                    font-size=font_size.to_string()
                    font-family=font_family
                    text-anchor=anchor
                    pointer-events="none"
                    style="user-select: none; -webkit-user-select: none;"
                    opacity=opacity
                >
                    {lines.first().map(|s| s.to_string()).unwrap_or_default()}
                </text>
            }
            .into_view()
        } else {
            leptos::view! {
                <text
                    x=anchor_x.to_string()
                    y=baseline.to_string()
                    fill=fill
                    font-size=font_size.to_string()
                    font-family=font_family
                    text-anchor=anchor
                    pointer-events="none"
                    style="user-select: none; -webkit-user-select: none;"
                    opacity=opacity
                >
                    {lines
                        .iter()
                        .enumerate()
                        .map(|(i, line)| {
                            let dy = if i == 0 { "0" } else { "1.2em" };
                            leptos::view! {
                                <tspan x=anchor_x.to_string() dy=dy>
                                    {line.to_string()}
                                </tspan>
                            }
                        })
                        .collect::<Vec<_>>()}
                </text>
            }
            .into_view()
        };

        if self.data.rotation == 0.0 {
            inner
        } else {
            let cx = x + self.data.width / 2.0;
            let cy = self.data.world_point.y + self.data.height / 2.0;
            let deg = self.data.rotation.to_degrees();
            leptos::view! { <g transform=format!("rotate({} {} {})", deg, cx, cy)>{inner}</g> }
                .into_view()
        }
    }
}

impl HitTest for Text {
    fn hit_test(&self, point: Point, margin: f64) -> bool {
        // Rotate the query into the text's own frame so a rotated box is
        // clicked where it is drawn, not at its unrotated envelope.
        let center = Point::new(
            self.data.world_point.x + self.data.width / 2.0,
            self.data.world_point.y + self.data.height / 2.0,
        );
        let pt = Point::unrotate(point, center.x, center.y, self.data.rotation);
        let (px, py) = (pt.x, pt.y);
        px >= self.data.world_point.x - margin
            && px <= self.data.world_point.x + self.data.width + margin
            && py >= self.data.world_point.y - margin
            && py <= self.data.world_point.y + self.data.height + margin
    }
}

impl Bounds for Text {
    fn bounds(&self) -> Rect {
        Rect::new(
            self.data.world_point.x,
            self.data.world_point.y,
            self.data.width,
            self.data.height,
        )
    }
}

impl Offset for Text {
    fn offset(&mut self, dx: f64, dy: f64) {
        self.data.world_point.offset(dx, dy);
    }
}

impl Text {
    /// Tight glyph box for the selection outline. The layout box
    /// (`data.width` × `data.height`) is a 1.2em line-height box, so it sits
    /// a lot taller and emptier than the visible glyphs; the outline should
    /// hug the text instead.
    pub fn visual_bounds(&self) -> Rect {
        let fs = self.data.style.font_size.max(MIN_FONT_SIZE);
        let ff = FONT_FAMILY;
        // The box hugs the actual glyphs, measured from the same canvas the
        // lines render against: the right edge matches the widest rendered
        // line (the wrap width `data.width` would leave a gap on every line
        // shorter than the column), and the vertical extent uses the glyphs'
        // own ascent/descent above and below the baseline instead of a fixed
        // fraction of the font size.
        let mut width = 0.0f64;
        let mut ascent = 0.0f64;
        let mut descent = 0.0f64;
        let mut num_lines = 0usize;
        for line in self.wrapped.lines.iter() {
            let (line_width, line_ascent, line_descent) = measure_text_extent(line, fs, ff);
            width = width.max(line_width);
            ascent = ascent.max(line_ascent);
            descent = descent.max(line_descent);
            num_lines += 1;
        }
        let baseline = self.data.world_point.y + fs * TEXT_ASCENT_RATIO;
        let num_lines = num_lines.max(1);
        let height = ascent + descent + (num_lines - 1) as f64 * fs * 1.2;
        // Alignment slides the widest line around inside the box column, so
        // the outline follows where the glyphs actually sit.
        let column = self.column_width();
        let overflow = column - width;
        let x = match self.align {
            TextAlign::Left => self.data.world_point.x,
            TextAlign::Center => self.data.world_point.x + (overflow / 2.0).max(0.0),
            TextAlign::Right => self.data.world_point.x + overflow.max(0.0),
        };
        Rect::new(x, baseline - ascent, width, height)
    }
}

impl Rotate for Text {
    fn rotate_around(&mut self, point: Point, delta: f64) {
        rotate_bbox(&mut self.data, point, delta);
    }
}
