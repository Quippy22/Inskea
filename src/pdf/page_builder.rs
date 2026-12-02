use super::{px_to_pt, PdfImage};
use crate::model::elements::{EdgeStyle, StrokeStyle};
use crate::model::{Color, Point, Rect};
use std::io::Write;

// ── Text metrics for standard PDF Helvetica ─────────────────────────────

fn helvetica_char_width(c: char) -> f64 {
    match c {
        'i' | 'l' | '!' | '|' | ':' | ';' | '.' | ',' | '\'' => 0.222,
        'j' | 'r' | 't' | 'f' | '(' | ')' | '[' | ']' | '-' => 0.278,
        ' ' => 0.278,
        's' | 'c' | 'z' | 'k' | 'v' => 0.444,
        'a' | 'b' | 'd' | 'e' | 'g' | 'h' | 'n' | 'o' | 'p' | 'q' | 'u' | 'x' | 'y' => 0.556,
        '0'..='9' => 0.556,
        'w' | 'm' => 0.778,
        'A' | 'B' | 'C' | 'D' | 'E' | 'F' | 'G' | 'H' | 'K' | 'N' | 'O' | 'P' | 'Q' | 'R' | 'T'
        | 'U' | 'V' | 'X' | 'Y' | 'Z' => 0.667,
        'I' => 0.278,
        'J' => 0.500,
        'L' => 0.556,
        'M' | 'W' => 0.833,
        _ => 0.500,
    }
}

pub(super) fn helvetica_text_width(text: &str, font_size_pt: f64) -> f64 {
    text.chars().map(helvetica_char_width).sum::<f64>() * font_size_pt
}

pub(super) fn escape_pdf_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for b in s.as_bytes() {
        match b {
            b'\\' => out.push_str("\\\\"),
            b'(' => out.push_str("\\("),
            b')' => out.push_str("\\)"),
            b'\r' => out.push_str("\\r"),
            b'\n' => out.push_str("\\n"),
            32..=126 => out.push(*b as char),
            _ => {
                use std::fmt::Write;
                let _ = write!(out, "\\{:03o}", b);
            }
        }
    }
    out
}

pub(super) fn jpeg_dimensions(data: &[u8]) -> Option<(u32, u32)> {
    let mut i = 0;
    while i + 8 < data.len() {
        if data[i] == 0xFF {
            let marker = data[i + 1];
            if marker == 0xC0 || marker == 0xC1 || marker == 0xC2 {
                let h = u16::from_be_bytes([data[i + 5], data[i + 6]]) as u32;
                let w = u16::from_be_bytes([data[i + 7], data[i + 8]]) as u32;
                return Some((w, h));
            }
            if marker == 0xD8 || marker == 0xD9 {
                i += 2;
                continue;
            }
            let len = u16::from_be_bytes([data[i + 2], data[i + 3]]) as usize;
            i += 2 + len;
        } else {
            i += 1;
        }
    }
    None
}

// ── Context for emitting a vector PDF page ─────────────────────────────

pub(super) struct PageBuilder {
    pub(super) view: Rect,
    pub(super) bg_color: Color,
    pub(super) out: Vec<u8>,
    pub(super) images: Vec<PdfImage>,
    pub(super) opacities: Vec<f64>,
}

impl PageBuilder {
    pub(super) fn new(view: Rect, bg_color: Color) -> Self {
        let mut out = Vec::new();
        // Page bounds clipping
        let w_pt = px_to_pt(view.w);
        let h_pt = px_to_pt(view.h);
        let _ = write!(out, "0 0 {:.2} {:.2} re W n\n", w_pt, h_pt);

        Self {
            view,
            bg_color,
            out,
            images: Vec::new(),
            opacities: vec![1.0],
        }
    }

    pub(super) fn map_x(&self, x: f64) -> f64 {
        px_to_pt(x - self.view.x)
    }

    pub(super) fn map_y(&self, y: f64) -> f64 {
        px_to_pt(self.view.h - (y - self.view.y))
    }

    fn register_opacity(&mut self, op: f64) -> usize {
        let op_clamped = (op.clamp(0.0, 1.0) * 100.0).round() / 100.0;
        if let Some(pos) = self
            .opacities
            .iter()
            .position(|&o| (o - op_clamped).abs() < 1e-3)
        {
            pos
        } else {
            self.opacities.push(op_clamped);
            self.opacities.len() - 1
        }
    }

    pub(super) fn set_opacity(&mut self, op: f64) {
        if (op - 1.0).abs() > 1e-3 {
            let idx = self.register_opacity(op);
            let _ = write!(self.out, "/GS{} gs\n", idx);
        } else {
            let _ = write!(self.out, "/GS0 gs\n");
        }
    }

    pub(super) fn set_stroke_style(&mut self, style: StrokeStyle) {
        self.set_dasharray(style.stroke_dasharray());
    }

    pub(super) fn set_dasharray(&mut self, dash: &str) {
        let trimmed = dash.trim();
        if trimmed.is_empty() || trimmed == "none" {
            let _ = write!(self.out, "[] 0 d\n");
            return;
        }
        let mut any = false;
        let _ = write!(self.out, "[");
        for token in trimmed.split(|c: char| c.is_ascii_whitespace() || c == ',') {
            if let Ok(val) = token.parse::<f64>() {
                if val.is_finite() && val >= 0.0 {
                    if any {
                        let _ = write!(self.out, " ");
                    }
                    let _ = write!(self.out, "{:.2}", px_to_pt(val));
                    any = true;
                }
            }
        }
        let _ = write!(self.out, "] 0 d\n");
    }

    pub(super) fn set_edge_style(&mut self, style: EdgeStyle) {
        match style {
            EdgeStyle::Sharp => {
                let _ = write!(self.out, "0 j 0 J\n");
            }
            EdgeStyle::Rounded => {
                let _ = write!(self.out, "1 j 1 J\n");
            }
        }
    }

    pub(super) fn set_stroke_color(&mut self, color: Color) {
        let (r, g, b) = color.to_pdf_rgb();
        let _ = write!(self.out, "{:.3} {:.3} {:.3} RG\n", r, g, b);
    }

    pub(super) fn set_fill_color(&mut self, color: Color) {
        let (r, g, b) = color.to_pdf_rgb();
        let _ = write!(self.out, "{:.3} {:.3} {:.3} rg\n", r, g, b);
    }

    pub(super) fn push_rotation(&mut self, cx: f64, cy: f64, rot: f64) {
        if rot.abs() < 1e-4 {
            return;
        }
        let cx_pt = self.map_x(cx);
        let cy_pt = self.map_y(cy);
        let cos = rot.cos();
        let sin = rot.sin();
        let a = cos;
        let b = -sin;
        let c = sin;
        let d = cos;
        let e = cx_pt - cx_pt * cos - cy_pt * sin;
        let f = cy_pt + cx_pt * sin - cy_pt * cos;
        let _ = write!(
            self.out,
            "q\n{:.6} {:.6} {:.6} {:.6} {:.2} {:.2} cm\n",
            a, b, c, d, e, f
        );
    }

    pub(super) fn pop_rotation(&mut self, rot: f64) {
        if rot.abs() >= 1e-4 {
            let _ = write!(self.out, "Q\n");
        }
    }

    pub(super) fn render_rect_path(&mut self, x: f64, y: f64, w: f64, h: f64, roundness: f64) {
        let x_pt = self.map_x(x);
        let y_pt = self.map_y(y + h);
        let w_pt = px_to_pt(w);
        let h_pt = px_to_pt(h);

        let r = px_to_pt(roundness).min(w_pt / 2.0).min(h_pt / 2.0);
        if r <= 0.5 {
            let _ = write!(
                self.out,
                "{:.2} {:.2} {:.2} {:.2} re\n",
                x_pt, y_pt, w_pt, h_pt
            );
        } else {
            let k = 0.55228475;
            let rk = r * k;
            let _ = write!(
                self.out,
                "{:.2} {:.2} m\n{:.2} {:.2} l\n{:.2} {:.2} {:.2} {:.2} {:.2} {:.2} c\n{:.2} {:.2} l\n{:.2} {:.2} {:.2} {:.2} {:.2} {:.2} c\n{:.2} {:.2} l\n{:.2} {:.2} {:.2} {:.2} {:.2} {:.2} c\n{:.2} {:.2} l\n{:.2} {:.2} {:.2} {:.2} {:.2} {:.2} c\nh\n",
                x_pt + r, y_pt,
                x_pt + w_pt - r, y_pt,
                x_pt + w_pt - r + rk, y_pt, x_pt + w_pt, y_pt + r - rk, x_pt + w_pt, y_pt + r,
                x_pt + w_pt, y_pt + h_pt - r,
                x_pt + w_pt, y_pt + h_pt - r + rk, x_pt + w_pt - r + rk, y_pt + h_pt, x_pt + w_pt - r, y_pt + h_pt,
                x_pt + r, y_pt + h_pt,
                x_pt + r - rk, y_pt + h_pt, x_pt, y_pt + h_pt - r + rk, x_pt, y_pt + h_pt - r,
                x_pt, y_pt + r,
                x_pt, y_pt + r - rk, x_pt + r - rk, y_pt, x_pt + r, y_pt
            );
        }
    }

    pub(super) fn render_ellipse_path(&mut self, cx: f64, cy: f64, rx: f64, ry: f64) {
        let cx_pt = self.map_x(cx);
        let cy_pt = self.map_y(cy);
        let rx_pt = px_to_pt(rx);
        let ry_pt = px_to_pt(ry);
        let kx = rx_pt * 0.55228475;
        let ky = ry_pt * 0.55228475;

        let _ = write!(
            self.out,
            "{:.2} {:.2} m\n{:.2} {:.2} {:.2} {:.2} {:.2} {:.2} c\n{:.2} {:.2} {:.2} {:.2} {:.2} {:.2} c\n{:.2} {:.2} {:.2} {:.2} {:.2} {:.2} c\n{:.2} {:.2} {:.2} {:.2} {:.2} {:.2} c\nh\n",
            cx_pt + rx_pt, cy_pt,
            cx_pt + rx_pt, cy_pt + ky, cx_pt + kx, cy_pt + ry_pt, cx_pt, cy_pt + ry_pt,
            cx_pt - kx, cy_pt + ry_pt, cx_pt - rx_pt, cy_pt + ky, cx_pt - rx_pt, cy_pt,
            cx_pt - rx_pt, cy_pt - ky, cx_pt - kx, cy_pt - ry_pt, cx_pt, cy_pt - ry_pt,
            cx_pt + kx, cy_pt - ry_pt, cx_pt + rx_pt, cy_pt - ky, cx_pt + rx_pt, cy_pt
        );
    }

    pub(super) fn render_polyline_points(&mut self, points: &[Point]) {
        let Some((first, rest)) = points.split_first() else {
            return;
        };
        if rest.is_empty() {
            return;
        }
        let _ = write!(
            self.out,
            "{:.2} {:.2} m\n",
            self.map_x(first.x),
            self.map_y(first.y)
        );
        for p in rest {
            let _ = write!(
                self.out,
                "{:.2} {:.2} l\n",
                self.map_x(p.x),
                self.map_y(p.y)
            );
        }
        let _ = write!(self.out, "S\n");
    }

    pub(super) fn render_text_line(
        &mut self,
        font: &str,
        font_size_pt: f64,
        x_pt: f64,
        y_pt: f64,
        text: &str,
    ) {
        let escaped = escape_pdf_text(text);
        let _ = write!(
            self.out,
            "BT\n{} {:.2} Tf\n1 0 0 1 {:.2} {:.2} Tm\n({}) Tj\nET\n",
            font, font_size_pt, x_pt, y_pt, escaped
        );
    }
}
