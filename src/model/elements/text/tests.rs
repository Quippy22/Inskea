use super::*;
use crate::model::resize::{ResizeContext, ResizeHandle};

fn text_elem(raw: &str, width: f64, font_size: f64) -> Text {
    let mut data = ElementData::new(1);
    data.world_point = Point::new(0.0, 0.0);
    data.width = width;
    data.height = font_size * 1.2;
    data.style.font_size = font_size;
    Text {
        data,
        wrapped: WrappedText::new(raw),
        align: TextAlign::Left,
    }
}

fn ctx<'a>(
    orig: &'a Element,
    handle: ResizeHandle,
    start: Point,
    pointer: Point,
    alt: bool,
) -> ResizeContext<'a> {
    ResizeContext {
        orig,
        handle,
        pointer_world: pointer,
        start_world: start,
        shift: false,
        alt,
        multi: false,
        bx: 0.0,
        by: 0.0,
        bw: 100.0,
        bh: 100.0,
    }
}

#[test]
fn soft_wrap_moves_whole_words_to_new_lines() {
    let mut t = text_elem("a b c d", 0.0, 20.0);
    t.wrapped.rebuild(1.8 * 20.0, 20.0, FONT_FAMILY);
    assert_eq!(
        t.wrapped
            .lines
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        vec!["a b", "c d"]
    );
}

#[test]
fn soft_wrap_respects_hard_newlines() {
    let mut t = text_elem("aa\nbb cc", 0.0, 20.0);
    t.wrapped.rebuild(1.5 * 20.0, 20.0, FONT_FAMILY);
    assert_eq!(
        t.wrapped
            .lines
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        vec!["aa", "bb", "cc"]
    );
}

#[test]
fn longest_word_width_ignores_soft_wrap() {
    let w = longest_word_width("x supercalifragilistic y", 20.0, FONT_FAMILY);
    // "supercalifragilistic" = 20 chars → 20 * 20 * 0.55
    assert!((w - 220.0).abs() < 0.001);
}

#[test]
fn side_resize_wraps_and_clamps_to_longest_word() {
    // "aa bb cc" at 20px: "aa"/"bb"/"cc" are 22 wide each, "aa bb" is 55,
    // "aa bb cc" is 88. A 56-wide box wraps as ["aa bb", "cc"].
    let mut t = text_elem("aa bb cc", 56.0, 20.0);
    t.recalc();
    assert_eq!(
        t.wrapped
            .lines
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        vec!["aa bb", "cc"]
    );
    let orig = Element::Text(t.clone());
    // W drag: pointer 6px from the right edge → 22-wide box clamped to the
    // longest word ("aa"/"bb"/"cc"). The right edge stays fixed at x=56.
    t.resize(&ctx(
        &orig,
        ResizeHandle::W,
        Point::new(56.0, 10.0),
        Point::new(50.0, 10.0),
        false,
    ));
    assert!((t.data.width - 22.0).abs() < 0.001);
    assert!((t.data.world_point.x - 34.0).abs() < 0.001);
    assert_eq!(
        t.wrapped
            .lines
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        vec!["aa", "bb", "cc"]
    );
    assert!((t.data.height - 20.0 * 1.2 * 3.0).abs() < 0.001);
}

#[test]
fn corner_resize_scales_font_and_preserves_breaks() {
    let mut t = text_elem("aa bb cc", 56.0, 20.0);
    t.recalc();
    assert_eq!(
        t.wrapped
            .lines
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        vec!["aa bb", "cc"]
    );
    let orig = Element::Text(t.clone());
    // SE drag from the box corner to 1.5× the size → font, width and
    // height all scale 1.5×.
    let fs_before = t.data.style.font_size;
    t.resize(&ctx(
        &orig,
        ResizeHandle::Se,
        Point::new(56.0, 48.0),
        Point::new(84.0, 72.0),
        false,
    ));
    assert_eq!(t.data.style.font_size, fs_before * 1.5);
    assert!((t.data.width - 84.0).abs() < 0.001);
    assert!((t.data.height - 72.0).abs() < 0.001);
    assert_eq!(
        t.wrapped
            .lines
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        vec!["aa bb", "cc"]
    );
}

#[test]
fn corner_resize_starts_at_one_and_follows_vertical_drags() {
    let mut t = text_elem("aa bb cc", 56.0, 20.0);
    t.recalc();
    let orig = Element::Text(t.clone());
    // The handle is drawn outside the layout box (tight glyph box + padding).
    let grab = Point::new(58.5, 29.0);
    // Grabbing the handle must not resize anything.
    t.resize(&ctx(&orig, ResizeHandle::Se, grab, grab, false));
    assert_eq!(t.data.style.font_size, 20.0);
    assert!((t.data.width - 56.0).abs() < 0.001);
    // Pulling straight down scales from the vertical travel alone.
    t.resize(&ctx(
        &orig,
        ResizeHandle::Se,
        grab,
        Point::new(58.5, 77.0),
        false,
    ));
    assert_eq!(t.data.style.font_size, 40.0);
    assert!((t.data.width - 112.0).abs() < 0.001);
    assert!((t.data.height - 96.0).abs() < 0.001);
}

#[test]
fn text_height_follows_wrapped_lines() {
    let mut t = text_elem("one two three four", 1000.0, 20.0);
    t.recalc();
    // Everything fits on one line at 1000 width.
    assert_eq!(t.wrapped.lines.len(), 1);
    assert!((t.data.height - 24.0).abs() < 0.001);
    t.data.width = 20.0;
    t.recalc();
    // At 20 width every word is its own line.
    assert_eq!(
        t.wrapped
            .lines
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        vec!["one", "two", "three", "four"]
    );
    assert!((t.data.height - 24.0 * 4.0).abs() < 0.001);
}

#[test]
fn font_change_grows_natural_box() {
    // Natural width of "aa bb cc" at 20px = 88 world units.
    let mut t = text_elem("aa bb cc", 88.0, 20.0);
    t.recalc();
    assert_eq!(
        t.wrapped
            .lines
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        vec!["aa bb cc"]
    );
    t.data.style.font_size = 40.0;
    t.font_changed();
    // Natural width grows with the font (176 world units at 40px).
    assert!((t.data.width - 176.0).abs() < 0.001);
    assert_eq!(
        t.wrapped
            .lines
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        vec!["aa bb cc"]
    );
    assert!((t.data.height - 48.0).abs() < 0.001);
}

#[test]
fn font_change_rewraps_wrapped_box() {
    let mut t = text_elem("aa bb cc", 56.0, 20.0);
    t.recalc();
    assert_eq!(
        t.wrapped
            .lines
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        vec!["aa bb", "cc"]
    );
    t.data.style.font_size = 40.0;
    t.font_changed();
    // Wrap width is kept, so the larger font breaks every word.
    assert!((t.data.width - 56.0).abs() < 0.001);
    assert_eq!(
        t.wrapped
            .lines
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        vec!["aa", "bb", "cc"]
    );
    assert!((t.data.height - 48.0 * 3.0).abs() < 0.001);
}

#[test]
fn alignment_preserves_visual_box_position() {
    // "aa bb cc" at 20px: "aa bb" = 55 wide, "aa bb cc" = 88 wide. A 70-wide
    // box wraps as ["aa bb", "cc"], so the widest line is 55 inside a
    // column wider than it — where alignment can move the outline.
    let mut t = text_elem("aa bb cc", 70.0, 20.0);
    t.recalc();
    assert_eq!(
        t.wrapped
            .lines
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        vec!["aa bb", "cc"]
    );
    let width = t.visual_bounds().w;
    assert!((width - 55.0).abs() < 0.001);

    let base = t.visual_bounds().x;
    t.set_alignment(TextAlign::Center);
    assert!((t.visual_bounds().x - base).abs() < 0.001);
    t.set_alignment(TextAlign::Right);
    assert!((t.visual_bounds().x - base).abs() < 0.001);
    t.set_alignment(TextAlign::Left);
    assert!((t.visual_bounds().x - base).abs() < 0.001);
}

#[test]
fn alignment_does_notmove_unsized_fresh_text() {
    // Fresh text sits at its natural width, so the column equals the line:
    // every alignment collapses to the same outline.
    let mut t = text_elem("hello", 55.0, 20.0);
    t.recalc();
    let left = t.visual_bounds().x;
    t.set_alignment(TextAlign::Center);
    assert!((t.visual_bounds().x - left).abs() < 0.001);
}

#[test]
fn hit_test_follows_the_rotation() {
    // A 100 × 24 box at the origin, rotated a quarter turn about its
    // centre (50, 12). (5, 2) lies inside the unrotated box but outside
    // the rotated one; (50, -30) is the other way round.
    let mut t = text_elem("hello", 100.0, 20.0);
    t.data.height = 24.0;
    assert!(t.hit_test(Point::new(5.0, 2.0), 0.0));
    t.data.rotation = std::f64::consts::FRAC_PI_2;
    assert!(!t.hit_test(Point::new(5.0, 2.0), 0.0));
    assert!(t.hit_test(Point::new(50.0, -30.0), 0.0));
}

#[test]
fn cached_metrics_match_a_fresh_measurement() {
    let first = measure_text_width("wrap me", 18.0, FONT_FAMILY);
    assert_eq!(first, measure_text_width("wrap me", 18.0, FONT_FAMILY));
    invalidate_metrics_cache();
    assert_eq!(first, measure_text_width("wrap me", 18.0, FONT_FAMILY));
    let extent = measure_text_extent("wrap me", 18.0, FONT_FAMILY);
    assert_eq!(extent.0, first);
}

#[test]
fn text_uses_simplified_lod_only_when_zoomed_out_below_readable_height() {
    assert!(!Text::is_simplified_lod(16.0, 1.0));
    assert!(!Text::is_simplified_lod(24.0, 0.50));
    assert!(Text::is_simplified_lod(16.0, 0.50));
    assert!(!Text::is_simplified_lod(3.0, 1.0));
    assert!(Text::is_simplified_lod(16.0, 0.25));
    assert!(!Text::is_culled_lod(16.0, 0.25));
    assert!(Text::is_culled_lod(16.0, 0.12));
}

#[test]
fn rotated_set_alignment_keeps_world_visual_corners_anchored() {
    use crate::model::interaction::guide_corners;
    use std::f64::consts::{FRAC_PI_2, FRAC_PI_4};

    for angle in [FRAC_PI_2, FRAC_PI_4, -FRAC_PI_4, std::f64::consts::PI] {
        let mut t = text_elem("aa bb cc", 70.0, 20.0);
        t.data.world_point = Point::new(120.0, 80.0);
        t.recalc();
        t.data.rotation = angle;

        let baseline = guide_corners(&Element::Text(t.clone()));

        for align in [
            TextAlign::Center,
            TextAlign::Right,
            TextAlign::Left,
            TextAlign::Right,
            TextAlign::Center,
        ] {
            t.set_alignment(align);
            let after = guide_corners(&Element::Text(t.clone()));
            for (expected, actual) in baseline.iter().zip(after.iter()) {
                assert!(
                    (expected.x - actual.x).abs() < 1e-9 && (expected.y - actual.y).abs() < 1e-9,
                    "angle={angle}, align={align:?}: expected {expected:?}, got {actual:?}"
                );
            }
        }
    }
}

#[test]
fn metrics_cache_caps_outer_size_buckets() {
    use super::metrics::{metrics_cache_bucket_count, METRICS_BUCKET_LIMIT};

    invalidate_metrics_cache();
    assert_eq!(metrics_cache_bucket_count(), 0);

    for i in 0..(METRICS_BUCKET_LIMIT + 40) {
        let fs = 12.0 + i as f64 * 0.137;
        let expected = 5.0 * fs * 0.55;
        let measured = measure_text_width("hello", fs, FONT_FAMILY);
        assert!((measured - expected).abs() < 1e-9);
        assert!(
            metrics_cache_bucket_count() <= METRICS_BUCKET_LIMIT,
            "bucket count exceeded limit at iteration {i}: {}",
            metrics_cache_bucket_count()
        );
    }
}
