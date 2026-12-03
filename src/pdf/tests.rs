use super::*;
use crate::model::elements::chart::{Chart, ChartKind};
use crate::model::elements::rect::Rectangle;
use crate::model::elements::text::{EmbeddedText, Text, WrappedText};
use crate::model::{ElementData, Point, TextAlign};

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

    let elements = vec![Element::Rectangle(rect), Element::Text(text)];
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
    rect.data.embedded_text = Some(label);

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
    let page = render_scene_to_pdf_page(&[Element::Chart(chart)], view, Theme::Storm);
    let content = String::from_utf8_lossy(&page.contents);
    // Chart gridlines use "3 3" -> 2.25 2.25 pt in PDF.
    assert!(content.contains("[2.25 2.25] 0 d"));
}
