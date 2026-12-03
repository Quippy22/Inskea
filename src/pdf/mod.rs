//! Native vector PDF document generation for Inskea.
//!
//! Produces compliant, self-contained PDF 1.4 documents containing one or more pages
//! with native vector graphics, selectable/searchable text, and embedded raster images.
//! Supports arbitrary per-page paper dimensions (e.g. ISO A2, A3, A4, B-series, or custom
//! freehand sizes).
#![allow(clippy::write_with_newline)]

mod elements;
mod page_builder;
mod svg_path;
mod writer;

#[cfg(test)]
mod tests;

use crate::canvas::settings::Theme;
use crate::model::elements::Element;
use crate::model::{Color, Rect};
use std::io::Write;

use page_builder::PageBuilder;
pub use writer::build_pdf;

/// Convert CSS / Canvas pixels (at 96 DPI) to PDF points (at 72 DPI).
pub fn px_to_pt(px: f64) -> f64 {
    px * 72.0 / 96.0
}

/// A raster image embedded in a PDF page.
#[derive(Clone, Debug, PartialEq)]
pub struct PdfImage {
    pub id: usize,
    pub width: u32,
    pub height: u32,
    pub jpeg_data: Vec<u8>,
}

/// A single page in the PDF document.
#[derive(Clone, Debug, PartialEq)]
pub struct PdfPage {
    /// Page width in PDF points (1 pt = 1/72 inch).
    pub width_pt: f64,
    /// Page height in PDF points.
    pub height_pt: f64,
    /// PDF content stream containing native vector operators.
    pub contents: Vec<u8>,
    /// Any embedded raster images referenced by `/Im{id}`.
    pub images: Vec<PdfImage>,
    /// Unique opacity values (0.0 to 1.0) used on this page for `/ExtGState`.
    pub opacities: Vec<f64>,
}

/// Render a set of elements and canvas background into a native vector [`PdfPage`].
pub fn render_scene_to_pdf_page(elements: &[Element], view: Rect, bg: Theme) -> PdfPage {
    let bg_color = Color::new(bg.canvas());
    let mut builder = PageBuilder::new(view, bg_color);

    // 1. Canvas background
    builder.set_fill_color(bg_color);
    let w_pt = px_to_pt(view.w);
    let h_pt = px_to_pt(view.h);
    let _ = write!(builder.out, "0 0 {:.2} {:.2} re f\n", w_pt, h_pt);

    // 2. Scene elements
    for el in elements {
        elements::render_element(el, &mut builder);
    }

    PdfPage {
        width_pt: w_pt,
        height_pt: h_pt,
        contents: builder.out,
        images: builder.images,
        opacities: builder.opacities,
    }
}
