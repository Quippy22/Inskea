use crate::model::elements::path::{bounds_of_points, eval_cubic_bezier, segment_cubic_bezier};
use crate::model::elements::text::{
    measure_text_width, EmbeddedText, FONT_FAMILY, FONT_STACK, TEXT_ASCENT_RATIO,
};
use crate::model::elements::{CurveMode, Element, ElementData};
use crate::model::{Point, Rect};
use leptos::{view, IntoView};

const SHAPE_WIDTH_RATIO: f64 = 0.8;
const SHAPE_HEIGHT_RATIO: f64 = 0.8;
const ELLIPSE_WIDTH_RATIO: f64 = 0.68;
const ELLIPSE_HEIGHT_RATIO: f64 = 0.68;
const MIN_EMBEDDED_FONT_SIZE: f64 = 6.0;
const MIN_READABLE_TEXT_PX: f64 = 8.5;

/// False when zoomed out far enough that an embedded label's glyphs are too
/// small on screen to read, allowing renderers to skip text & label masks.
pub fn should_render_label(font_size: f64, zoom: f64) -> bool {
    zoom >= super::LodTier::FULL_DETAIL_ZOOM || font_size * zoom >= MIN_READABLE_TEXT_PX
}

/// Resolved position and wrapping for a label in the host element's current
/// geometry. Box labels rotate with their host; path labels remain horizontal.
#[derive(Clone, Debug)]
pub struct EmbeddedTextLayout {
    pub center: Point,
    pub width: f64,
    pub height: f64,
    pub font_size: f64,
    pub rotation: f64,
    pub lines: Vec<String>,
    pub path_bounds: Option<Rect>,
    pub mask_width: f64,
}

pub fn layout_for_element(element: &Element) -> Option<EmbeddedTextLayout> {
    let data = element.data();
    if data
        .embedded_text
        .as_ref()
        .is_none_or(|label| label.wrapped.raw.is_empty())
    {
        return None;
    }
    match element {
        Element::Rectangle(_) | Element::Chart(_) | Element::Frame(_) => {
            layout_box(data, SHAPE_WIDTH_RATIO, SHAPE_HEIGHT_RATIO)
        }
        Element::Ellipse(_) => layout_box(data, ELLIPSE_WIDTH_RATIO, ELLIPSE_HEIGHT_RATIO),
        Element::Line(line) => layout_line(data, &line.points, line.line_style.curve_mode),
        Element::Connector(connector) => {
            layout_connector_at(data, &connector.route_points(), connector.label_position)
        }
        _ => None,
    }
}

pub fn reference_size_for_element(element: &Element) -> Option<(f64, f64)> {
    match element {
        Element::Rectangle(_) | Element::Ellipse(_) | Element::Chart(_) | Element::Frame(_) => {
            Some((
                element.data().width.abs().max(1.0),
                element.data().height.abs().max(1.0),
            ))
        }
        Element::Line(line) => {
            let route = line_route(&line.points, line.line_style.curve_mode);
            let length = polyline_length(&route).max(1.0);
            Some((length, length))
        }
        Element::Connector(connector) => {
            let length = polyline_length(&connector.route_points()).max(1.0);
            Some((length, length))
        }
        _ => None,
    }
}

pub fn layout_rectangle(data: &ElementData) -> Option<EmbeddedTextLayout> {
    layout_box(data, SHAPE_WIDTH_RATIO, SHAPE_HEIGHT_RATIO)
}

pub fn layout_ellipse(data: &ElementData) -> Option<EmbeddedTextLayout> {
    layout_box(data, ELLIPSE_WIDTH_RATIO, ELLIPSE_HEIGHT_RATIO)
}

pub fn layout_line(
    data: &ElementData,
    points: &[Point],
    mode: CurveMode,
) -> Option<EmbeddedTextLayout> {
    layout_path(data, &line_route(points, mode))
}

/// Lay out a line's embedded label only when its scaled font size is readable at `zoom`.
pub fn layout_line_for_zoom(
    data: &ElementData,
    points: &[Point],
    mode: CurveMode,
    zoom: f64,
) -> Option<EmbeddedTextLayout> {
    let label = data.embedded_text.as_ref()?;
    if label.wrapped.raw.is_empty() || !should_render_label(max_scaled_font_size(label), zoom) {
        return None;
    }
    layout_path_for_zoom(data, &line_route(points, mode), zoom)
}

/// The route a line's label is laid along: the raw points for a straight line,
/// a sampled polyline only when the curve mode needs one.
fn line_route<'a>(points: &'a [Point], mode: CurveMode) -> std::borrow::Cow<'a, [Point]> {
    if mode == CurveMode::Straight {
        std::borrow::Cow::Borrowed(points)
    } else {
        std::borrow::Cow::Owned(sample_path(points, mode))
    }
}

pub fn layout_box(
    data: &ElementData,
    width_ratio: f64,
    height_ratio: f64,
) -> Option<EmbeddedTextLayout> {
    let label = data.embedded_text.as_ref()?;
    Some(layout_box_raw(
        data,
        label,
        label.wrapped.raw.as_str(),
        width_ratio,
        height_ratio,
    ))
}

fn layout_box_raw(
    data: &ElementData,
    label: &EmbeddedText,
    raw: &str,
    width_ratio: f64,
    height_ratio: f64,
) -> EmbeddedTextLayout {
    let width = (data.width.abs() * width_ratio).max(1.0);
    let available_height = (data.height.abs() * height_ratio).max(1.0);
    let mut font_size = scaled_font_size(label, data.width, data.height);
    // Find the fitting font size using an allocation-free line count before
    // materializing the final wrapped `Vec<String>` once.
    let mut line_count = count_wrapped_lines(raw, width, font_size);
    for _ in 0..24 {
        let height = line_count.max(1) as f64 * font_size * 1.2;
        if height <= available_height || font_size <= MIN_EMBEDDED_FONT_SIZE {
            break;
        }
        font_size = (font_size * 0.9).max(MIN_EMBEDDED_FONT_SIZE);
        line_count = count_wrapped_lines(raw, width, font_size);
    }
    let lines = wrap_text(raw, width, font_size);
    let height = lines.len().max(1) as f64 * font_size * 1.2;
    EmbeddedTextLayout {
        center: Point::new(
            data.world_point.x + data.width / 2.0,
            data.world_point.y + data.height / 2.0,
        ),
        width,
        height,
        font_size,
        rotation: data.rotation,
        lines,
        path_bounds: None,
        mask_width: 0.0,
    }
}

pub fn layout_path(data: &ElementData, points: &[Point]) -> Option<EmbeddedTextLayout> {
    layout_path_at(data, points, 0.5)
}

pub fn layout_path_at(
    data: &ElementData,
    points: &[Point],
    position: f64,
) -> Option<EmbeddedTextLayout> {
    let label = data.embedded_text.as_ref()?;
    if label.wrapped.raw.is_empty() {
        return None;
    }
    layout_path_raw(
        label,
        label.wrapped.raw.as_str(),
        points,
        None,
        position,
        true,
    )
}

/// Lay out a connector's embedded label at `position` with a constant font size
/// that does not scale as connected shapes are moved.
pub fn layout_connector_at(
    data: &ElementData,
    points: &[Point],
    position: f64,
) -> Option<EmbeddedTextLayout> {
    let label = data.embedded_text.as_ref()?;
    if label.wrapped.raw.is_empty() {
        return None;
    }
    layout_path_raw(
        label,
        label.wrapped.raw.as_str(),
        points,
        None,
        position,
        false,
    )
}

/// Lay out a path's embedded label only when its scaled font size is readable at `zoom`.
pub fn layout_path_for_zoom(
    data: &ElementData,
    points: &[Point],
    zoom: f64,
) -> Option<EmbeddedTextLayout> {
    layout_path_for_zoom_at(data, points, zoom, 0.5)
}

pub fn layout_path_for_zoom_at(
    data: &ElementData,
    points: &[Point],
    zoom: f64,
    position: f64,
) -> Option<EmbeddedTextLayout> {
    let label = data.embedded_text.as_ref()?;
    if label.wrapped.raw.is_empty() {
        return None;
    }
    layout_path_raw(
        label,
        label.wrapped.raw.as_str(),
        points,
        Some(zoom),
        position,
        true,
    )
}

/// Lay out a connector's embedded label only when its constant font size is
/// readable at `zoom`.
pub fn layout_connector_for_zoom_at(
    data: &ElementData,
    points: &[Point],
    zoom: f64,
    position: f64,
) -> Option<EmbeddedTextLayout> {
    let label = data.embedded_text.as_ref()?;
    if label.wrapped.raw.is_empty() {
        return None;
    }
    layout_path_raw(
        label,
        label.wrapped.raw.as_str(),
        points,
        Some(zoom),
        position,
        false,
    )
}

fn layout_path_raw(
    label: &EmbeddedText,
    raw: &str,
    points: &[Point],
    lod_zoom: Option<f64>,
    position: f64,
    scale_with_length: bool,
) -> Option<EmbeddedTextLayout> {
    if points.is_empty() {
        return None;
    }
    let route_length = polyline_length(points);
    let font_size = if scale_with_length {
        scaled_font_size(label, route_length, route_length)
    } else {
        label.font_size.max(MIN_EMBEDDED_FONT_SIZE)
    };
    if lod_zoom.is_some_and(|zoom| !should_render_label(font_size, zoom)) {
        return None;
    }
    let width = if scale_with_length {
        (route_length * 0.5).max(font_size * 2.0)
    } else {
        (font_size * 18.0).max(180.0)
    };
    let lines = wrap_text(raw, width, font_size);
    let height = lines.len().max(1) as f64 * font_size * 1.2;
    let widest = lines
        .iter()
        .map(|line| measure_text_width(line, font_size, FONT_FAMILY))
        .fold(0.0, f64::max);
    let mask_width = (widest + font_size * 0.5).min(width).max(1.0);
    let frac = position.clamp(0.1, 0.9);
    let center = if route_length <= f64::EPSILON {
        points[0]
    } else {
        point_at_distance(points, route_length * frac)?
    };
    let path_bounds = bounds_of_points(points);
    Some(EmbeddedTextLayout {
        center,
        width,
        height,
        font_size,
        rotation: 0.0,
        lines,
        path_bounds: Some(path_bounds),
        mask_width,
    })
}

/// Lay out `element` as if its embedded label held `text`, without cloning the
/// host.
///
/// A host that has no label yet is laid out with a synthesized one, so the
/// live editing state matches what the label will look like once committed.
/// This is the cheap path for per-keystroke and per-frame layout.
pub fn layout_with_text(element: &Element, text: &str) -> Option<EmbeddedTextLayout> {
    let data = element.data();
    let synthesized;
    let label = match data.embedded_text.as_ref() {
        Some(label) => label,
        None => {
            let (width, height) = reference_size_for_element(element)?;
            synthesized =
                EmbeddedText::new(data.style.stroke_color, data.style.font_size, width, height);
            &synthesized
        }
    };
    match element {
        Element::Rectangle(_) | Element::Chart(_) | Element::Frame(_) => Some(layout_box_raw(
            data,
            label,
            text,
            SHAPE_WIDTH_RATIO,
            SHAPE_HEIGHT_RATIO,
        )),
        Element::Ellipse(_) => Some(layout_box_raw(
            data,
            label,
            text,
            ELLIPSE_WIDTH_RATIO,
            ELLIPSE_HEIGHT_RATIO,
        )),
        Element::Line(line) => layout_path_raw(
            label,
            text,
            &line_route(&line.points, line.line_style.curve_mode),
            None,
            0.5,
            true,
        ),
        Element::Connector(connector) => layout_path_raw(
            label,
            text,
            &connector.route_points(),
            None,
            connector.label_position,
            false,
        ),
        _ => None,
    }
}

fn count_wrapped_lines(raw: &str, max_width: f64, font_size: f64) -> usize {
    wrap_lines(raw, max_width, font_size, None)
}

fn wrap_text(raw: &str, max_width: f64, font_size: f64) -> Vec<String> {
    let mut out = Vec::new();
    wrap_lines(raw, max_width, font_size, Some(&mut out));
    out
}

/// Unified incremental line wrapper: counts lines with zero allocations when
/// `out` is `None`, or populates `out` with the exact same line breaks when `Some`.
fn wrap_lines(
    raw: &str,
    max_width: f64,
    font_size: f64,
    mut out: Option<&mut Vec<String>>,
) -> usize {
    let space_w = measure_text_width(" ", font_size, FONT_FAMILY);
    let mut total = 0usize;
    let mut utf8 = [0u8; 4];

    for line in raw.split('\n') {
        if line.is_empty() {
            if let Some(ref mut v) = out {
                v.push(String::new());
            }
            total += 1;
            continue;
        }
        let mut cur = String::new();
        let mut cur_w = 0.0;
        let mut has_cur = false;
        let mut emitted = 0usize;

        for word in line.split_whitespace() {
            let word_w = measure_text_width(word, font_size, FONT_FAMILY);
            if has_cur {
                if cur_w + space_w + word_w <= max_width {
                    if out.is_some() {
                        cur.push(' ');
                        cur.push_str(word);
                    }
                    cur_w += space_w + word_w;
                    continue;
                }
                if let Some(ref mut v) = out {
                    v.push(std::mem::take(&mut cur));
                }
                emitted += 1;
            }
            if word_w <= max_width {
                if out.is_some() {
                    cur.push_str(word);
                }
                cur_w = word_w;
                has_cur = true;
                continue;
            }
            let mut part_w = 0.0;
            let mut has_part = false;
            for ch in word.chars() {
                let ch_w = measure_text_width(ch.encode_utf8(&mut utf8), font_size, FONT_FAMILY);
                if has_part && part_w + ch_w > max_width {
                    if let Some(ref mut v) = out {
                        v.push(std::mem::take(&mut cur));
                    }
                    emitted += 1;
                    part_w = 0.0;
                }
                if out.is_some() {
                    cur.push(ch);
                }
                part_w += ch_w;
                has_part = true;
            }
            cur_w = part_w;
            has_cur = has_part;
        }
        if has_cur || emitted == 0 {
            if let Some(ref mut v) = out {
                v.push(cur);
            }
            emitted += 1;
        }
        total += emitted;
    }
    total
}

const MAX_FONT_SCALE: f64 = 4.0;

fn scaled_font_size(label: &EmbeddedText, width: f64, height: f64) -> f64 {
    let sx = width.abs() / label.reference_width.max(1.0);
    let sy = height.abs() / label.reference_height.max(1.0);
    (label.font_size * sx.min(sy).clamp(0.2, MAX_FONT_SCALE)).max(MIN_EMBEDDED_FONT_SIZE)
}

fn max_scaled_font_size(label: &EmbeddedText) -> f64 {
    (label.font_size * MAX_FONT_SCALE).max(MIN_EMBEDDED_FONT_SIZE)
}

fn sample_path(points: &[Point], mode: CurveMode) -> Vec<Point> {
    if points.len() <= 2 || mode == CurveMode::Straight {
        return points.to_vec();
    }
    let mut sampled = Vec::new();
    for i in 0..points.len() - 1 {
        if let Some((p0, p1, p2, p3)) = segment_cubic_bezier(points, i) {
            for step in 0..16 {
                sampled.push(eval_cubic_bezier(&p0, &p1, &p2, &p3, step as f64 / 16.0));
            }
        }
    }
    if let Some(last) = points.last() {
        sampled.push(*last);
    }
    sampled
}

fn polyline_length(points: &[Point]) -> f64 {
    points
        .windows(2)
        .map(|segment| (segment[1].x - segment[0].x).hypot(segment[1].y - segment[0].y))
        .sum()
}

fn point_at_distance(points: &[Point], distance: f64) -> Option<Point> {
    let mut remaining = distance;
    for segment in points.windows(2) {
        let a = segment[0];
        let b = segment[1];
        let length = (b.x - a.x).hypot(b.y - a.y);
        if remaining <= length {
            let t = if length <= f64::EPSILON {
                0.0
            } else {
                remaining / length
            };
            return Some(Point::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t));
        }
        remaining -= length;
    }
    points.last().copied()
}

pub fn mask_id(data: &ElementData) -> String {
    format!("embedded-text-mask-{}", data.id)
}

/// Cut the label's gap out of `base` for a path host, returning the mask
/// definition and the masked body together.
///
/// The caller passes the id it already built, so the mask id and its `url(...)`
/// reference are formatted once per render instead of twice.
pub fn mask_path(base: leptos::View, layout: &EmbeddedTextLayout, id: String) -> leptos::View {
    let Some(bounds) = layout.path_bounds else {
        return base;
    };
    let margin = 16.0;
    let x = bounds.x - margin;
    let y = bounds.y - margin;
    let width = bounds.w + margin * 2.0;
    let height = bounds.h + margin * 2.0;
    let label_x = layout.center.x - layout.mask_width / 2.0;
    let label_y = layout.center.y - layout.height / 2.0;
    let label_h = layout.height + layout.font_size * 0.35;
    let url = format!("url(#{id})");
    view! {
        <defs>
            <mask id=id maskUnits="userSpaceOnUse" x=x y=y width=width height=height>
                <rect x=x y=y width=width height=height fill="white" />
                <rect x=label_x y=label_y width=layout.mask_width height=label_h fill="black" />
            </mask>
        </defs>
        <g mask=url>{base}</g>
    }
    .into_view()
}

pub fn render_label(
    label: &EmbeddedText,
    layout: &EmbeddedTextLayout,
    opacity: f64,
) -> leptos::View {
    let x = layout.center.x;
    let baseline = layout.center.y - layout.height / 2.0 + layout.font_size * TEXT_ASCENT_RATIO;
    let font_size = layout.font_size;
    let fill = label.color.to_hex();
    let font_family = FONT_STACK;
    let text = view! {
        <text
            x=x
            y=baseline
            fill=fill
            font-size=font_size
            font-family=font_family
            text-anchor="middle"
            pointer-events="none"
            style="user-select: none; -webkit-user-select: none;"
            opacity=opacity
        >
            {layout
                .lines
                .iter()
                .enumerate()
                .map(|(index, line)| {
                    let dy = if index == 0 { "0" } else { "1.2em" };
                    view! {
                        <tspan x=x dy=dy>
                            {line.clone()}
                        </tspan>
                    }
                })
                .collect::<Vec<_>>()}
        </text>
    }
    .into_view();
    crate::model::elements::utils::SvgTransform::new(layout.rotation, layout.center).wrap_view(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::elements::rect::Rectangle;
    use crate::model::{Color, Line, LineStyle};

    fn path_data(raw: &str) -> ElementData {
        let mut data = ElementData::new(1);
        let mut label = EmbeddedText::new(Color::new(Color::RED), 18.0, 300.0, 300.0);
        label.set_content(raw);
        data.embedded_text = Some(Box::new(label));
        data
    }

    fn line_element() -> Element {
        Element::Line(Line {
            data: ElementData::new(1),
            points: vec![Point::new(0.0, 0.0), Point::new(300.0, 0.0)].into_boxed_slice(),
            line_style: LineStyle::default(),
        })
    }

    #[test]
    fn live_layout_works_for_a_host_without_a_label() {
        let mut data = ElementData::new(1);
        data.width = 200.0;
        data.height = 100.0;
        let element = Element::Rectangle(Rectangle { data });

        let layout = layout_with_text(&element, "typed").expect("rectangle supports labels");

        assert_eq!(layout.lines, vec!["typed".to_string()]);
        // Laying out the live text must not write a label to the host.
        assert!(element.data().embedded_text.is_none());
    }

    #[test]
    fn live_layout_resizes_a_path_mask_as_the_label_grows() {
        let element = line_element();
        let short_layout = layout_with_text(&element, "a").unwrap();
        let long_layout = layout_with_text(&element, "a much longer label").unwrap();

        assert!(long_layout.mask_width > short_layout.mask_width);
    }

    #[test]
    fn path_label_sits_halfway_along_a_multi_segment_route() {
        let data = path_data("route label");
        let points = [
            Point::new(0.0, 0.0),
            Point::new(100.0, 0.0),
            Point::new(100.0, 200.0),
        ];
        let layout = layout_path(&data, &points).unwrap();

        assert_eq!(layout.center, Point::new(100.0, 50.0));
        assert_eq!(layout.width, 150.0);
    }

    #[test]
    fn long_words_wrap_within_the_half_route_limit() {
        let data = path_data("averylongunbrokenword");
        let points = [Point::new(0.0, 0.0), Point::new(100.0, 0.0)];
        let layout = layout_path(&data, &points).unwrap();

        assert!(layout.lines.len() > 1);
        assert!(layout.lines.iter().all(|line| measure_text_width(
            line,
            layout.font_size,
            FONT_FAMILY
        ) <= layout.width));
    }

    #[test]
    fn path_label_lod_uses_scaled_font_size() {
        // Base font_size is 12px created on a 100px line, then stretched to 400px (4x => 48px).
        // At zoom = 0.5, base 12 * 0.5 = 6.0 (< 8.5), but scaled 48 * 0.5 = 24.0 (>= 8.5).
        let mut stretched = ElementData::new(1);
        let mut label = EmbeddedText::new(Color::new(Color::WHITE), 12.0, 100.0, 100.0);
        label.set_content("stretched");
        stretched.embedded_text = Some(Box::new(label));
        let long_pts = [Point::new(0.0, 0.0), Point::new(400.0, 0.0)];

        let layout = layout_line_for_zoom(&stretched, &long_pts, CurveMode::Straight, 0.5)
            .expect("scaled-up label should not be prematurely hidden by base font_size");
        assert!((layout.font_size - 48.0).abs() < 1e-6);

        // Conversely, a label shrunk down to 0.25x (24 -> 6px) must be hidden at zoom = 0.5
        // (6 * 0.5 = 3.0 < 8.5), even though base 24 * 0.5 = 12.0 >= 8.5.
        let mut shrunk = ElementData::new(2);
        let mut label = EmbeddedText::new(Color::new(Color::WHITE), 24.0, 400.0, 400.0);
        label.set_content("shrunk");
        shrunk.embedded_text = Some(Box::new(label));
        let short_pts = [Point::new(0.0, 0.0), Point::new(100.0, 0.0)];

        assert!(layout_line_for_zoom(&shrunk, &short_pts, CurveMode::Straight, 0.5).is_none());
    }

    #[test]
    fn count_wrapped_lines_matches_wrap_text() {
        let cases = [
            ("", 80.0, 16.0),
            ("   \n\n  ", 80.0, 16.0),
            ("short line", 200.0, 16.0),
            (
                "Distributed event pipeline service with supercalifragilisticexpialidocious word\nand a second paragraph",
                90.0,
                16.0,
            ),
            ("verylongwordwithoutspaces", 25.0, 14.0),
        ];
        for (raw, max_width, font_size) in cases {
            assert_eq!(
                count_wrapped_lines(raw, max_width, font_size),
                wrap_text(raw, max_width, font_size).len(),
                "mismatch for raw={raw:?}"
            );
        }
    }
}
