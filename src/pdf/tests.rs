use super::page_builder::{escape_pdf_text, jpeg_dimensions};
use super::svg_path::render_svg_path;
use super::*;
use crate::model::elements::chart::{Chart, ChartKind};
use crate::model::elements::connector::{Connector, ConnectorVariant};
use crate::model::elements::ellipse::Ellipse;
use crate::model::elements::frame::{Frame, FrameOrientation, FramePreset};
use crate::model::elements::freehand::Freehand;
use crate::model::elements::image::Image;
use crate::model::elements::line::{Line, LineStyle};
use crate::model::elements::rect::Rectangle;
use crate::model::elements::text::{EmbeddedText, Text, WrappedText};
use crate::model::elements::{CurveMode, StrokeStyle};
use crate::model::{ElementData, Point, TextAlign};
use std::sync::Arc;

#[test]
fn empty_pages_yields_empty_pdf() {
    assert!(build_pdf(&[], "Empty").is_empty());
}

#[test]
fn single_page_pdf_structure() {
    let page = PdfPage {
        width_pt: 595.28,
        height_pt: 841.89,
        contents: b"0 0 595.28 841.89 re f\n".to_vec(),
        images: Vec::new(),
        opacities: vec![1.0],
    };
    let pdf = build_pdf(&[page], "Test A4");
    let s = String::from_utf8_lossy(&pdf);

    assert!(s.starts_with("%PDF-1.4"));
    assert!(s.contains("/Type /Catalog"));
    assert!(s.contains("/Type /Pages"));
    assert!(s.contains("/MediaBox [0 0 595.28 841.89]"));
    assert!(s.contains("/BaseFont /Helvetica"));
    assert!(s.contains("/Type /ExtGState"));
    assert!(s.contains("startxref"));
    assert!(s.ends_with("%%EOF\n"));
}

#[test]
fn multi_page_pdf_contains_all_pages_and_correct_count() {
    let page1 = PdfPage {
        width_pt: 400.0,
        height_pt: 300.0,
        contents: b"1.0 0.0 0.0 RG 10 10 100 100 re S\n".to_vec(),
        images: Vec::new(),
        opacities: vec![1.0],
    };
    let page2 = PdfPage {
        width_pt: 500.0,
        height_pt: 600.0,
        contents: b"0.0 1.0 0.0 RG 20 20 200 200 re S\n".to_vec(),
        images: Vec::new(),
        opacities: vec![1.0, 0.5],
    };
    let pdf = build_pdf(&[page1, page2], "Gallery");
    let s = String::from_utf8_lossy(&pdf);

    assert!(s.contains("/Count 2"));
    assert!(s.contains("/MediaBox [0 0 400.00 300.00]"));
    assert!(s.contains("/MediaBox [0 0 500.00 600.00]"));
}

#[test]
fn px_to_pt_conversion_ratio() {
    assert_eq!(px_to_pt(96.0), 72.0);
    assert_eq!(px_to_pt(192.0), 144.0);
    assert_eq!(px_to_pt(0.0), 0.0);
}

#[test]
fn vector_pdf_renders_searchable_text_and_shapes() {
    let view = Rect::new(0.0, 0.0, 800.0, 600.0);
    let mut rect = Rectangle {
        data: ElementData::new(0),
    };
    rect.data.world_point = Point::new(50.0, 50.0);
    rect.data.width = 200.0;
    rect.data.height = 100.0;
    let mut text_data = ElementData::new(0);
    text_data.world_point = Point::new(50.0, 200.0);
    text_data.width = 200.0;
    text_data.height = 30.0;
    text_data.style.font_size = 16.0;
    text_data.style.stroke_color = Color::new("#ffffff");
    let text = Text {
        data: text_data,
        wrapped: WrappedText::new("Hello Inskea PDF"),
        align: TextAlign::Left,
    };

    let elements = vec![Element::Rectangle(rect), text.into()];
    let page = render_scene_to_pdf_page(&elements, view, Theme::Storm);
    let pdf = build_pdf(&[page], "Vector Test");
    let s = String::from_utf8_lossy(&pdf);

    assert!(s.contains("Hello Inskea PDF"));
    assert!(s.contains("/F1"));
    assert!(s.contains("BT"));
    assert!(s.contains("ET"));
    assert!(s.contains("re"));
}

#[test]
fn vector_pdf_renders_embedded_text_on_shapes() {
    let view = Rect::new(0.0, 0.0, 800.0, 600.0);
    let mut rect = Rectangle {
        data: ElementData::new(1),
    };
    rect.data.world_point = Point::new(40.0, 40.0);
    rect.data.width = 240.0;
    rect.data.height = 120.0;
    let mut label = EmbeddedText::new(Color::new("#ffffff"), 16.0, 240.0, 120.0);
    label.set_content("Shape Label");
    rect.data.embedded_text = Some(Box::new(label));

    let page = render_scene_to_pdf_page(&[Element::Rectangle(rect)], view, Theme::Storm);
    let content = String::from_utf8_lossy(&page.contents);
    assert!(content.contains("(Shape Label) Tj"));
}

#[test]
fn chart_gridlines_preserve_dash_patterns_in_pdf() {
    let view = Rect::new(0.0, 0.0, 800.0, 600.0);
    let chart = Chart::new_at(
        Point::new(220.0, 150.0),
        ChartKind::Bar,
        Color::new("#3b82f6"),
    );
    let page = render_scene_to_pdf_page(&[chart.into()], view, Theme::Storm);
    let content = String::from_utf8_lossy(&page.contents);
    // Chart gridlines use "3 3" -> 2.25 2.25 pt in PDF.
    assert!(content.contains("[2.25 2.25] 0 d"));
}

// ── svg_path tests ──────────────────────────────────────────────────────

#[test]
fn svg_path_renders_standard_commands() {
    let view = Rect::new(0.0, 0.0, 400.0, 400.0);
    let mut out = Vec::new();
    // Covers M, m, L, l, H, V, C, Q, A, a, Z
    let d = "M 10 20 L 50 20 l 10 10 m 5 5 C 70 40 80 50 90 60 Q 100 80 120 60 A 30 30 0 0 1 150 90 a 20 20 0 0 0 20 20 Z";
    render_svg_path(d, view, &mut out);
    let s = String::from_utf8_lossy(&out);

    assert!(s.contains("7.50 285.00 m\n"), "M 10 20 -> {s}");
    assert!(s.contains("37.50 285.00 l\n"), "L 50 20 -> {s}");
    assert!(s.contains("45.00 277.50 l\n"), "l 10 10 -> {s}");
    assert!(s.contains("48.75 273.75 m\n"), "m 5 5 -> {s}");
    // Cubic C, quadratic Q (converted to c), and arcs A/a (converted to c)
    assert!(
        s.matches(" c\n").count() >= 4,
        "expected >=4 cubic ops: {s}"
    );
    assert!(s.ends_with("h\n"), "Z should emit h: {s}");
}

#[test]
fn svg_path_handles_scientific_notation_and_compact_decimals() {
    let view = Rect::new(0.0, 0.0, 200.0, 200.0);
    let mut out = Vec::new();
    render_svg_path("M 1e2 2E+1 L 1.5e+2 5e-1 L 10.5.5", view, &mut out);
    let s = String::from_utf8_lossy(&out);

    // 100 px -> 75.00 pt; y=20 -> (200-20)*0.75 = 135.00 pt
    assert!(s.contains("75.00 135.00 m\n"), "{s}");
    // 150 px -> 112.50 pt; y=0.5 -> (200-0.5)*0.75 = 149.625 -> 149.62 or 149.63
    assert!(s.contains("112.50 149.6"), "{s}");
    // Compact decimals "10.5.5" -> (10.5, 0.5) -> x = 7.875 -> 7.88 pt
    assert!(s.contains("7.88 149.6"), "{s}");
}

#[test]
fn svg_path_terminates_cleanly_on_malformed_and_truncated_inputs() {
    let view = Rect::new(0.0, 0.0, 100.0, 100.0);
    let malformed_cases = [
        "",
        "M 10",
        "m 10",
        "L 10",
        "l 10",
        "C 1 2",
        "C 1 2 3 4 5",
        "Q 1 2",
        "A 1 2 3",
        "a 1 2 3 4 5 6",
        "M 10 20 30",
        "M 10 L 20 30",
        "M L 20 30",
        "Z 10 20",
        "X 10 20 M 4 8",
        "M ; @ # 10 20 L é 40 60",
        "M - + . e5 1e999 10 20",
        "10 20 30",
    ];
    for case in malformed_cases {
        let mut out = Vec::new();
        render_svg_path(case, view, &mut out);
    }

    // Verify valid commands after malformed fragments still render.
    let mut out = Vec::new();
    render_svg_path("M 10 L 20 40", view, &mut out);
    let s = String::from_utf8_lossy(&out);
    assert!(s.contains("15.00 45.00 l\n"), "{s}");
}

// ── WinAnsi text escaping tests ─────────────────────────────────────────

#[test]
fn escape_pdf_text_escapes_special_and_winansi_characters() {
    assert_eq!(escape_pdf_text(r"A (B) \ C"), r"A \(B\) \\ C");
    assert_eq!(escape_pdf_text("line1\r\nline2"), r"line1\r\nline2");

    // WinAnsi / Windows-1252 single-byte encodings (NOT UTF-8 byte pairs)
    assert_eq!(escape_pdf_text("é"), r"\351"); // 0xE9
    assert_eq!(escape_pdf_text("—"), r"\227"); // 0x97 em dash
    assert_eq!(escape_pdf_text("•"), r"\225"); // 0x95 bullet
    assert_eq!(escape_pdf_text("€"), r"\200"); // 0x80 Euro
    assert_eq!(escape_pdf_text("×"), r"\327"); // 0xD7 multiplication
    assert_eq!(escape_pdf_text("°"), r"\260"); // 0xB0 degree
    assert_eq!(escape_pdf_text("“hi”"), r"\223hi\224");
    assert_eq!(escape_pdf_text("…™"), r"\205\231");

    // Clean ASCII fallbacks for characters outside WinAnsi
    assert_eq!(escape_pdf_text("A → B ≤ C − D"), "A -> B <= C - D");
    assert_eq!(escape_pdf_text("șț ă"), "st a");
    assert_eq!(escape_pdf_text("日本語"), "???");
}

// ── PDF 1.4 trailer /Info compliance tests ──────────────────────────────

#[test]
fn pdf_trailer_uses_indirect_info_object_with_valid_xref() {
    let page = PdfPage {
        width_pt: 200.0,
        height_pt: 100.0,
        contents: b"0 0 200 100 re f\n".to_vec(),
        images: Vec::new(),
        opacities: vec![1.0],
    };
    let pdf = build_pdf(&[page], "Report (Q1) — 100€");
    let s = String::from_utf8_lossy(&pdf);

    // Trailer must reference /Info as an indirect object, never inline << ... >>.
    let trailer_pos = s.rfind("trailer\n").expect("trailer section");
    let trailer = &s[trailer_pos..];
    assert!(
        !trailer.contains("/Info <<"),
        "inline /Info in trailer: {trailer}"
    );
    assert!(
        trailer.contains("/Info 7 0 R"),
        "expected /Info 7 0 R: {trailer}"
    );
    assert!(trailer.contains("/Size 8"), "expected /Size 8: {trailer}");

    // Indirect object 7 must contain escaped /Title and /Producer at the exact byte offset in xref.
    let info_marker =
        b"7 0 obj\n<<\n  /Title (Report \\(Q1\\) \\227 100\\200)\n  /Producer (Inskea)\n>>\nendobj\n";
    let expected_offset = pdf
        .windows(info_marker.len())
        .position(|w| w == info_marker)
        .expect("info object 7");
    let xref_entry = format!("{expected_offset:010} 00000 n \n");
    assert!(
        s.contains(&xref_entry),
        "xref missing exact offset for info obj: {xref_entry}"
    );
}

// ── Chart opacity & dasharray isolation tests ───────────────────────────

#[test]
fn chart_multiplies_primitive_opacities_by_chart_opacity_and_resets_dashes() {
    let view = Rect::new(0.0, 0.0, 800.0, 600.0);
    let mut bar = Chart::new_at(
        Point::new(220.0, 150.0),
        ChartKind::Bar,
        Color::new("#3b82f6"),
    );
    bar.data.style.opacity = 0.5;
    bar.data.style.fill_color = Some(Color::new("#1e293b")); // enables card (fill_opacity = 0.18)

    let page = render_scene_to_pdf_page(&[bar.into()], view, Theme::Storm);
    let content = String::from_utf8_lossy(&page.contents);

    // Every opacity registered by the chart must be <= 0.5 (except default GS0 = 1.0).
    for &op in page.opacities.iter().skip(1) {
        assert!(
            op <= 0.5 + 1e-6,
            "chart primitive leaked unscaled opacity {op} into {:?}",
            page.opacities
        );
    }
    // Card fill opacity (0.18 * 0.5 = 0.09) must be present.
    assert!(
        page.opacities.iter().any(|&o| (o - 0.09).abs() < 1e-3),
        "expected scaled card opacity 0.09 in {:?}",
        page.opacities
    );
    // Dashed gridlines ([2.25 2.25] 0 d) must be followed by a dash reset ([] 0 d) before bars.
    let dash_pos = content.find("[2.25 2.25] 0 d").expect("dashed gridline");
    let after_grid = &content[dash_pos..];
    assert!(
        after_grid.contains("[] 0 d\n"),
        "bars must reset dasharray after dashed gridlines"
    );
}

#[test]
fn donut_chart_preserves_fill_opacity_without_stroke_clobber() {
    let view = Rect::new(0.0, 0.0, 800.0, 600.0);
    let mut donut = Chart::new_at(
        Point::new(220.0, 150.0),
        ChartKind::Donut,
        Color::new("#3b82f6"),
    );
    donut.data.style.opacity = 0.8;

    let page = render_scene_to_pdf_page(&[donut.into()], view, Theme::Storm);
    let content = String::from_utf8_lossy(&page.contents);

    // Donut slices have fill_opacity < 1.0 and stroke; fill and stroke must be emitted
    // separately with distinct gstates so stroke does not overwrite fill opacity.
    let chart_op_idx = page
        .opacities
        .iter()
        .position(|&o| (o - 0.8).abs() < 1e-3)
        .expect("chart stroke opacity 0.8");
    let fill_op_idx = page
        .opacities
        .iter()
        .position(|&o| o < 0.79 && o > 0.5)
        .expect("scaled donut slice fill opacity < 0.8");

    assert!(content.contains(&format!("/GS{fill_op_idx} gs\n")));
    assert!(content.contains(&format!("/GS{chart_op_idx} gs\n")));
    assert!(content.contains("f\n"));
    assert!(content.contains("S\n"));
}

#[test]
fn line_chart_resets_dasharray_and_opacity_for_circles() {
    let view = Rect::new(0.0, 0.0, 800.0, 600.0);
    let mut chart = Chart::new_at(
        Point::new(220.0, 150.0),
        ChartKind::Line,
        Color::new("#22c55e"),
    );
    chart.data.style.opacity = 0.6;
    chart.show_legend = true;

    let page = render_scene_to_pdf_page(&[chart.into()], view, Theme::Storm);
    let content = String::from_utf8_lossy(&page.contents);

    let circle_op_idx = page
        .opacities
        .iter()
        .position(|&o| (o - 0.6).abs() < 1e-3)
        .expect("chart opacity 0.6");
    let expected_reset = format!("/GS{circle_op_idx} gs\n[] 0 d\n");
    assert!(
        content.contains(&expected_reset),
        "circles must reset opacity and dasharray before drawing"
    );
}

// ── JPEG parsing & image rendering tests ────────────────────────────────

fn minimal_jpeg_bytes(width: u16, height: u16) -> Vec<u8> {
    let mut data = vec![
        0xFF, 0xD8, // SOI
        0xFF, 0xE0, 0x00, 0x04, 0x00, 0x00, // APP0 (len = 4)
        0xFF, 0xFF, 0xC0, // fill byte + SOF0
        0x00, 0x0B, // segment length = 11
        0x08, // 8-bit precision
    ];
    data.extend_from_slice(&height.to_be_bytes());
    data.extend_from_slice(&width.to_be_bytes());
    data.extend_from_slice(&[0x01, 0x01, 0x11, 0x00]); // 1 component
    data.extend_from_slice(&[0xFF, 0xD9]); // EOI
    data
}

#[test]
fn jpeg_dimensions_parses_valid_and_rejects_corrupt_data() {
    let valid = minimal_jpeg_bytes(320, 240);
    assert_eq!(jpeg_dimensions(&valid), Some((320, 240)));

    // Missing SOI
    assert_eq!(
        jpeg_dimensions(&[0x00, 0x00, 0xFF, 0xC0, 0x00, 0x0B, 0x08, 0, 10, 0, 10]),
        None
    );
    // Truncated / empty
    assert_eq!(jpeg_dimensions(&[]), None);
    assert_eq!(jpeg_dimensions(&[0xFF, 0xD8, 0xFF, 0xC0, 0x00, 0x0B]), None);
    // Zero-length segment (must not infinite-loop)
    assert_eq!(
        jpeg_dimensions(&[0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x00, 0xFF, 0xD9]),
        None
    );
    // Zero width/height
    assert_eq!(jpeg_dimensions(&minimal_jpeg_bytes(0, 100)), None);
    assert_eq!(jpeg_dimensions(&minimal_jpeg_bytes(100, 0)), None);
    // EOI before SOF
    assert_eq!(jpeg_dimensions(&[0xFF, 0xD8, 0xFF, 0xD9]), None);
}

#[test]
fn image_element_embeds_valid_jpeg_and_falls_back_on_corrupt_or_png() {
    let view = Rect::new(0.0, 0.0, 400.0, 400.0);

    // 1. Valid JPEG data URL embeds XObject /Im1
    let jpeg_b64 = base64::Engine::encode(
        &base64::engine::general_purpose::STANDARD,
        minimal_jpeg_bytes(64, 48),
    );
    let valid_img = Image::new(
        Arc::from(format!("data:image/jpeg;base64,{jpeg_b64}")),
        64.0,
        48.0,
        Point::new(100.0, 100.0),
    );
    let page_ok = render_scene_to_pdf_page(&[Element::Image(valid_img)], view, Theme::Storm);
    assert_eq!(page_ok.images.len(), 1);
    assert_eq!(
        (page_ok.images[0].width, page_ok.images[0].height),
        (64, 48)
    );
    let content_ok = String::from_utf8_lossy(&page_ok.contents);
    assert!(content_ok.contains("/Im1 Do\n"));
    let pdf_ok = build_pdf(&[page_ok], "Img");
    assert!(String::from_utf8_lossy(&pdf_ok).contains("/Filter /DCTDecode"));

    // 2. Corrupt JPEG bytes with valid JPEG prefix falls back cleanly to placeholder box
    let corrupt_b64 = base64::Engine::encode(
        &base64::engine::general_purpose::STANDARD,
        b"not a real jpeg",
    );
    let corrupt_img = Image::new(
        Arc::from(format!("data:image/jpeg;base64,{corrupt_b64}")),
        80.0,
        60.0,
        Point::new(100.0, 100.0),
    );
    let page_corrupt = render_scene_to_pdf_page(&[Element::Image(corrupt_img)], view, Theme::Storm);
    assert!(page_corrupt.images.is_empty());
    let content_corrupt = String::from_utf8_lossy(&page_corrupt.contents);
    assert!(!content_corrupt.contains("/Im1 Do"));
    assert!(content_corrupt.contains("0.8 0.8 0.8 RG\n1.0 w\n"));
    assert!(content_corrupt.contains(" re\nS\n"));

    // 3. Invalid base64 with JPEG prefix also falls back to placeholder box
    let bad_b64_img = Image::new(
        Arc::from("data:image/jpeg;base64,!!!invalid!!!"),
        80.0,
        60.0,
        Point::new(100.0, 100.0),
    );
    let page_bad_b64 = render_scene_to_pdf_page(&[Element::Image(bad_b64_img)], view, Theme::Storm);
    assert!(page_bad_b64.images.is_empty());
    assert!(String::from_utf8_lossy(&page_bad_b64.contents).contains("0.8 0.8 0.8 RG"));

    // 4. Non-JPEG (PNG) data URL falls back cleanly to placeholder box
    let png_img = Image::new(
        Arc::from("data:image/png;base64,iVBORw0KGgo="),
        80.0,
        60.0,
        Point::new(100.0, 100.0),
    );
    let page_png = render_scene_to_pdf_page(&[Element::Image(png_img)], view, Theme::Storm);
    assert!(page_png.images.is_empty());
    assert!(String::from_utf8_lossy(&page_png.contents).contains("0.8 0.8 0.8 RG"));
}

// ── Element rendering coverage (Ellipse, Line, Connector, Freehand, Frame) ──

#[test]
fn pdf_renders_ellipse_line_connector_freehand_and_frame() {
    let view = Rect::new(0.0, 0.0, 800.0, 600.0);

    // Ellipse (filled + stroked + rotated + dashed)
    let mut ellipse_data = ElementData::new(1);
    ellipse_data.world_point = Point::new(20.0, 20.0);
    ellipse_data.width = 120.0;
    ellipse_data.height = 80.0;
    ellipse_data.rotation = 0.25;
    ellipse_data.style.fill_color = Some(Color::new("#ef4444"));
    ellipse_data.style.stroke_style = StrokeStyle::Dashed;
    let ellipse = Element::Ellipse(Ellipse { data: ellipse_data });

    let page_e = render_scene_to_pdf_page(&[ellipse], view, Theme::Storm);
    let s_e = String::from_utf8_lossy(&page_e.contents);
    assert!(s_e.contains("cm\n"), "rotation matrix missing");
    assert!(s_e.contains(" c\n"), "ellipse cubic curves missing");
    assert!(s_e.contains("B\n"), "filled+stroked ellipse should emit B");
    assert!(s_e.contains("Q\n"), "rotation restore missing");

    // Line (curved with both arrowheads)
    let mut line_data = ElementData::new(2);
    line_data.style.stroke_width = 3.0;
    let line = Element::Line(Line {
        data: line_data,
        points: vec![
            Point::new(40.0, 150.0),
            Point::new(140.0, 120.0),
            Point::new(240.0, 180.0),
        ]
        .into_boxed_slice(),
        line_style: LineStyle {
            curve_mode: CurveMode::Curved,
            has_start_arrowhead: true,
            has_end_arrowhead: true,
        },
    });
    let page_l = render_scene_to_pdf_page(&[line], view, Theme::Storm);
    let s_l = String::from_utf8_lossy(&page_l.contents);
    assert!(
        s_l.contains(" c\n"),
        "curved line should emit cubic segments"
    );
    assert!(
        s_l.matches("S\n").count() >= 3,
        "line + 2 arrowheads: {s_l}"
    );

    // Connector (elbow with end arrowhead)
    let mut conn_data = ElementData::new(3);
    conn_data.style.stroke_width = 2.0;
    let connector: Element = Connector {
        data: conn_data,
        points: vec![Point::new(50.0, 250.0), Point::new(250.0, 320.0)].into_boxed_slice(),
        line_style: LineStyle {
            curve_mode: CurveMode::Straight,
            has_start_arrowhead: false,
            has_end_arrowhead: true,
        },
        variant: ConnectorVariant::Straight,
        start_binding: None,
        end_binding: None,
        curve_bend: None,
        elbow_split: None,
        elbow_bends: Vec::new(),
        elbow_angle: 0.0,
        label_position: 0.5,
    }
    .into();
    let page_c = render_scene_to_pdf_page(&[connector], view, Theme::Storm);
    let s_c = String::from_utf8_lossy(&page_c.contents);
    assert!(s_c.contains(" m\n"), "connector moveto missing");
    assert!(
        s_c.matches("S\n").count() >= 2,
        "connector path + arrowhead: {s_c}"
    );

    // Freehand stroke
    let mut fh_data = ElementData::new(4);
    fh_data.style.stroke_width = 2.5;
    let freehand = Element::Freehand(Freehand {
        data: fh_data,
        points: vec![
            Point::new(300.0, 100.0),
            Point::new(330.0, 115.0),
            Point::new(360.0, 105.0),
            Point::new(390.0, 130.0),
        ],
    });
    let page_fh = render_scene_to_pdf_page(&[freehand], view, Theme::Storm);
    let s_fh = String::from_utf8_lossy(&page_fh.contents);
    assert!(s_fh.contains(" m\n"));
    assert!(s_fh.contains(" c\n"));
    assert!(s_fh.contains("S\n"));

    // Frame with fill vs without fill
    let mut frame_filled_data = ElementData::new(5);
    frame_filled_data.world_point = Point::new(10.0, 10.0);
    frame_filled_data.width = 300.0;
    frame_filled_data.height = 200.0;
    frame_filled_data.style.fill_color = Some(Color::new("#ffffff"));
    frame_filled_data.style.opacity = 0.4;
    let frame_filled: Element = Frame {
        data: frame_filled_data,
        name: "Slide 1".to_string(),
        preset: FramePreset::A4,
        orientation: FrameOrientation::Landscape,
        frame_order: 1,
    }
    .into();
    let page_ff = render_scene_to_pdf_page(&[frame_filled], view, Theme::Storm);
    let s_ff = String::from_utf8_lossy(&page_ff.contents);
    assert!(s_ff.contains("1.000 1.000 1.000 rg\n"));
    assert!(s_ff.contains("225.00 150.00 re\nf\n"));

    let mut frame_empty_data = ElementData::new(6);
    frame_empty_data.style.fill_color = None;
    let frame_empty: Element = Frame {
        data: frame_empty_data,
        name: "Empty".to_string(),
        preset: FramePreset::Freehand,
        orientation: FrameOrientation::Portrait,
        frame_order: 2,
    }
    .into();
    let page_fe = render_scene_to_pdf_page(&[frame_empty], view, Theme::Storm);
    // Only background rect fill, no extra frame rect.
    assert_eq!(
        String::from_utf8_lossy(&page_fe.contents)
            .matches(" re\n")
            .count(),
        0
    );
}

#[test]
fn zero_clone_pdf_view_matches_materialized_page_across_chunks() {
    use crate::model::Scene;

    let mut scene = Scene::new();
    let mut r = Rectangle {
        data: ElementData::new(0),
    };
    r.data.world_point = Point::new(2200.0, 1400.0);
    r.data.width = 160.0;
    r.data.height = 90.0;
    r.data.style.fill_color = Some(Color::new("#3b82f6"));
    scene.add_element(Element::Rectangle(r));

    let mut fh = Freehand {
        data: ElementData::new(0),
        points: vec![
            Point::new(2210.0, 1520.0),
            Point::new(2260.0, 1550.0),
            Point::new(2310.0, 1510.0),
            Point::new(2360.0, 1560.0),
        ],
    };
    fh.data.style.stroke_width = 2.0;
    scene.add_element(Element::Freehand(fh));

    let view = Rect::new(2100.0, 1300.0, 700.0, 500.0);
    let materialized = scene.elements_in_view(view);
    let expected = render_scene_to_pdf_page(&materialized, view, Theme::Storm);
    let actual = render_scene_view_to_pdf_page(&scene, view, Theme::Storm);
    assert_eq!(actual, expected);

    // Chart in a non-zero chunk produces the same structure, opacities, and coordinates within 0.01 pt.
    let chart = Chart::new_at(
        Point::new(2500.0, 1500.0),
        ChartKind::Bar,
        Color::new("#22c55e"),
    );
    scene.add_element(chart.into());
    let mat_chart = scene.elements_in_view(view);
    let exp_chart = render_scene_to_pdf_page(&mat_chart, view, Theme::Storm);
    let act_chart = render_scene_view_to_pdf_page(&scene, view, Theme::Storm);
    assert_eq!(act_chart.opacities, exp_chart.opacities);
    assert_eq!(act_chart.images, exp_chart.images);
    let act_str = String::from_utf8(act_chart.contents).unwrap();
    let exp_str = String::from_utf8(exp_chart.contents).unwrap();
    let act_tokens: Vec<&str> = act_str.split_whitespace().collect();
    let exp_tokens: Vec<&str> = exp_str.split_whitespace().collect();
    assert_eq!(act_tokens.len(), exp_tokens.len());
    for (a, b) in act_tokens.iter().zip(exp_tokens.iter()) {
        if a != b {
            let fa: f64 = a.parse().expect("only float rounding may differ");
            let fb: f64 = b.parse().expect("only float rounding may differ");
            assert!(
                (fa - fb).abs() <= 0.011,
                "coordinate mismatch: actual={fa} vs expected={fb}"
            );
        }
    }
}

#[test]
fn parallel_multi_frame_pdf_matches_sequential_order_and_bytes() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<Scene>();

    let mut scene = Scene::new();
    let mut bounds = Vec::new();
    for i in 0..6 {
        let x = i as f64 * 1200.0;
        let mut r = Rectangle {
            data: ElementData::new(0),
        };
        r.data.world_point = Point::new(x + 40.0, 60.0);
        r.data.width = 180.0;
        r.data.height = 90.0;
        r.data.style.fill_color = Some(Color::new("#3b82f6"));
        scene.add_element(Element::Rectangle(r));
        bounds.push(Rect::new(x, 0.0, 800.0, 600.0));
    }

    let expected: Vec<PdfPage> = bounds
        .iter()
        .map(|&rect| render_scene_view_to_pdf_page(&scene, rect, Theme::Storm))
        .collect();
    let actual = render_frames_to_pdf_pages(&scene, &bounds, Theme::Storm);
    assert_eq!(actual, expected);
}
