use super::raster::{font_face_css, inject_styles};
use super::svg::{
    escape_xml_text, frame_crop_to_aspect, preview_crop_rect, scene_to_thumbnail_svg,
};
use super::*;
use crate::canvas::Viewport;
use crate::model::elements::rect::Rectangle;
use crate::model::elements::{EdgeStyle, StrokeStyle};
use crate::model::{ElementData, Point, Rect};

#[test]
fn full_export_uses_the_screen_pixel_size() {
    let scene = Scene::new();
    let svg = scene_to_svg(
        &scene,
        &Viewport::default(),
        Point::new(800.0, 600.0),
        None,
        Theme::Storm,
    );
    assert!(svg.contains(r#"width="800""#));
    assert!(svg.contains(r#"height="600""#));
    assert!(svg.contains("viewBox="));
    assert!(svg.contains(r##"fill="#1a1b26""##));
}

#[test]
fn selection_export_is_sized_to_the_selection_bounds() {
    let mut scene = Scene::new();
    let mut rect = Rectangle {
        data: ElementData::new(0),
    };
    rect.data.world_point = Point::new(10.0, 20.0);
    rect.data.width = 100.0;
    rect.data.height = 50.0;
    scene.add_element(Element::Rectangle(rect));

    let svg = scene_to_svg(
        &scene,
        &Viewport::default(),
        Point::new(800.0, 600.0),
        Some(&[1]),
        Theme::Paper,
    );
    assert!(svg.contains(r#"width="120""#));
    assert!(svg.contains(r#"height="70""#));
}

#[test]
fn rectangle_export_keeps_corners_and_dashes() {
    let mut scene = Scene::new();
    let mut rect = Rectangle {
        data: ElementData::new(0),
    };
    rect.data.style.edge_style = EdgeStyle::Rounded;
    rect.data.style.roundness = 12.0;
    rect.data.style.stroke_style = StrokeStyle::Dashed;
    scene.add_element(Element::Rectangle(rect));

    let svg = scene_to_svg_crop(&scene, Rect::new(0.0, 0.0, 200.0, 200.0), Theme::Storm);
    assert!(svg.contains(r#"rx="12""#));
    assert!(svg.contains(r#"stroke-dasharray="6 3""#));
}

#[test]
fn image_export_embeds_the_data_url_and_rotation() {
    use crate::model::elements::image::Image;

    let mut scene = Scene::new();
    let image = Image::new(
        "data:image/png;base64,AAAA".into(),
        100.0,
        50.0,
        Point::new(50.0, 25.0),
    );
    scene.add_element(Element::Image(image));

    let svg = scene_to_svg_crop(&scene, Rect::new(0.0, 0.0, 200.0, 200.0), Theme::Storm);
    assert!(svg.contains(r#"<image x="0" y="0" width="100" height="50""#));
    assert!(svg.contains(r#"href="data:image/png;base64,AAAA""#));
    assert!(svg.contains(r#"preserveAspectRatio="none""#));
}

#[test]
fn text_content_is_escaped() {
    assert_eq!(escape_xml_text("a & <b>"), "a &amp; &lt;b&gt;");
}

#[test]
fn font_data_is_embedded_in_the_svg_root() {
    let css = font_face_css(&["AAAA".to_string(), "BBBB".to_string()]);
    let svg = inject_styles(
        r#"<svg xmlns="http://www.w3.org/2000/svg"><rect/></svg>"#.to_string(),
        &css,
    );
    assert!(svg.starts_with(r#"<svg xmlns="http://www.w3.org/2000/svg"><style>@font-face"#));
    assert!(svg.contains("data:font/ttf;base64,AAAA"));
    assert!(svg.contains("data:font/ttf;base64,BBBB"));
    assert!(svg.contains("font-style: normal"));
    assert!(svg.contains("font-style: italic"));
    assert!(svg.contains(r#"<rect/></svg>"#));
}

#[test]
fn chart_export_includes_bars_and_labels() {
    use crate::model::elements::chart::{Chart, ChartKind};
    use crate::model::Color;

    let mut scene = Scene::new();
    let mut chart = Chart::new_at(
        Point::new(150.0, 120.0),
        ChartKind::Bar,
        Color::new(Color::WHITE),
    );
    chart.title = "Quarterly Sales".to_string();
    scene.add_element(chart.into());

    let svg = scene_to_svg_crop(&scene, Rect::new(0.0, 0.0, 400.0, 300.0), Theme::Storm);
    assert!(svg.contains("Quarterly Sales"));
    assert!(svg.contains("Q1"));
    assert!(svg.contains("<rect"));
}

#[test]
fn frame_export_renders_rect_with_preset_size() {
    use crate::model::elements::frame::{Frame, FrameOrientation, FramePreset};

    let mut scene = Scene::new();
    let mut frame = Frame {
        data: ElementData::new(0),
        name: "Frame 1".to_string(),
        preset: FramePreset::A4,
        orientation: FrameOrientation::Portrait,
        frame_order: 1,
    };
    frame.apply_preset(FramePreset::A4, FrameOrientation::Portrait);
    scene.add_element(frame.into());

    let svg = scene_to_svg_crop(&scene, Rect::new(0.0, 0.0, 1000.0, 1300.0), Theme::Paper);
    assert!(svg.contains(r#"<rect x="0" y="0" width="794" height="1123""#));
}

#[test]
fn frame_filename_stem_sanitizes_titles() {
    assert_eq!(frame_filename_stem("Frame 1", 1), "frame-1");
    assert_eq!(
        frame_filename_stem("  Cover Page / Intro! ", 2),
        "cover-page-intro"
    );
    assert_eq!(frame_filename_stem("", 3), "frame-3");
}

#[test]
fn document_stem_extracts_clean_filename_stem() {
    assert_eq!(
        document_stem(Some("/home/user/drawings/architecture.skea"), "canvas"),
        "architecture"
    );
    assert_eq!(
        document_stem(Some("C:\\drawings\\flowchart.SKEA"), "canvas"),
        "flowchart"
    );
    assert_eq!(document_stem(None, "canvas"), "canvas");
    assert_eq!(document_stem(Some(".skea"), "canvas"), "canvas");
}

#[test]
fn thumbnail_crop_returns_none_for_empty_scene() {
    let scene = Scene::new();
    assert!(preview_crop_rect(&scene).is_none());
    assert!(scene_to_thumbnail_svg(&scene, Theme::Storm, 480, 300).is_none());
}

#[test]
fn thumbnail_crop_prioritizes_named_cover_frame() {
    use crate::model::elements::frame::{Frame, FrameOrientation, FramePreset};

    let mut scene = Scene::new();
    let mut rect = Rectangle {
        data: ElementData::new(0),
    };
    rect.data.world_point = Point::new(500.0, 500.0);
    rect.data.width = 100.0;
    rect.data.height = 100.0;
    scene.add_element(Element::Rectangle(rect));

    let mut cover = Frame {
        data: ElementData::new(0),
        name: "Cover".to_string(),
        preset: FramePreset::Freehand,
        orientation: FrameOrientation::Landscape,
        frame_order: 1,
    };
    cover.data.world_point = Point::new(10.0, 20.0);
    cover.data.width = 400.0;
    cover.data.height = 200.0;
    scene.add_element(cover.into());

    let crop = preview_crop_rect(&scene).unwrap();
    assert_eq!(crop, Rect::new(10.0, 20.0, 400.0, 200.0));

    let svg = scene_to_thumbnail_svg(&scene, Theme::Storm, 200, 150).unwrap();
    assert!(svg.contains(r#"width="200""#));
    assert!(svg.contains(r#"height="150""#));
    assert!(svg.contains(r#"viewBox="10 -30 400 300""#));

    // Tall cover frame (100x400) centers horizontally to fill 16:10 (480x300).
    let tall = frame_crop_to_aspect(Rect::new(0.0, 0.0, 100.0, 400.0), 480.0 / 300.0);
    assert_eq!(tall, Rect::new(-270.0, 0.0, 640.0, 400.0));
}

#[test]
fn selection_svg_requires_non_empty_valid_selection() {
    let mut scene = Scene::new();
    let vp = Viewport::default();
    let screen = Point::new(800.0, 600.0);
    assert!(selection_svg(&scene, &vp, screen, &[], Theme::Storm).is_none());

    let mut rect = Rectangle {
        data: ElementData::new(0),
    };
    rect.data.world_point = Point::new(20.0, 30.0);
    rect.data.width = 120.0;
    rect.data.height = 80.0;
    let id = scene.add_element(Element::Rectangle(rect));

    assert!(selection_svg(&scene, &vp, screen, &[999], Theme::Storm).is_none());
    let svg = selection_svg(&scene, &vp, screen, &[id], Theme::Storm).unwrap();
    assert!(svg.starts_with("<svg "));
    assert!(svg.contains("<rect"));
}

#[test]
fn cropped_image_export_emits_clip_path_and_full_image_rect() {
    use crate::model::elements::image::{Image, ImageCrop};

    let mut scene = Scene::new();
    let mut image = Image::new(
        "data:image/png;base64,AA".into(),
        200.0,
        100.0,
        Point::new(100.0, 50.0),
    );
    image.crop = Some(ImageCrop {
        left: 0.25,
        top: 0.0,
        right: 0.25,
        bottom: 0.0,
    });
    let id = scene.add_element(Element::Image(image));

    let svg = selection_svg(
        &scene,
        &Viewport::default(),
        Point::new(800.0, 600.0),
        &[id],
        Theme::Storm,
    )
    .unwrap();
    assert!(svg.contains("clipPath"));
    assert!(svg.contains(r#"width="400""#));
}
