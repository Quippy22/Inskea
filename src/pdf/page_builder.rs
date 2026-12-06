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

fn char_to_winansi(c: char) -> Option<u8> {
    match c {
        '\u{0000}'..='\u{007F}' | '\u{00A0}'..='\u{00FF}' => Some(c as u8),
        '\u{20AC}' => Some(0x80), // €
        '\u{201A}' => Some(0x82), // ‚
        '\u{0192}' => Some(0x83), // ƒ
        '\u{201E}' => Some(0x84), // „
        '\u{2026}' => Some(0x85), // …
        '\u{2020}' => Some(0x86), // †
        '\u{2021}' => Some(0x87), // ‡
        '\u{02C6}' => Some(0x88), // ˆ
        '\u{2030}' => Some(0x89), // ‰
        '\u{0160}' => Some(0x8A), // Š
        '\u{2039}' => Some(0x8B), // ‹
        '\u{0152}' => Some(0x8C), // Œ
        '\u{017D}' => Some(0x8E), // Ž
        '\u{2018}' => Some(0x91), // ‘
        '\u{2019}' => Some(0x92), // ’
        '\u{201C}' => Some(0x93), // “
        '\u{201D}' => Some(0x94), // ”
        '\u{2022}' => Some(0x95), // •
        '\u{2013}' => Some(0x96), // –
        '\u{2014}' => Some(0x97), // —
        '\u{02DC}' => Some(0x98), // ˜
        '\u{2122}' => Some(0x99), // ™
        '\u{0161}' => Some(0x9A), // š
        '\u{203A}' => Some(0x9B), // ›
        '\u{0153}' => Some(0x9C), // œ
        '\u{017E}' => Some(0x9E), // ž
        '\u{0178}' => Some(0x9F), // Ÿ
        _ => None,
    }
}

fn non_winansi_fallback(c: char) -> &'static str {
    match c {
        // Typographic dashes and spaces
        '\u{2010}' | '\u{2011}' | '\u{2012}' | '\u{2015}' | '\u{2212}' => "-",
        '\u{2000}'..='\u{200A}' | '\u{202F}' | '\u{205F}' | '\u{3000}' => " ",
        '\u{200B}' | '\u{FEFF}' => "",
        // Common math & comparison operators
        '\u{2264}' => "<=", // ≤
        '\u{2265}' => ">=", // ≥
        '\u{2260}' => "!=", // ≠
        '\u{2248}' => "~=", // ≈
        '\u{221E}' => "inf",
        '\u{221A}' => "sqrt",
        // Arrows & UI symbols
        '\u{2192}' => "->",  // →
        '\u{2190}' => "<-",  // ←
        '\u{2194}' => "<->", // ↔
        '\u{2191}' => "^",   // ↑
        '\u{2193}' => "v",   // ↓
        '\u{21D2}' => "=>",  // ⇒
        '\u{21D0}' => "<=",  // ⇐
        '\u{2713}' | '\u{2714}' => "v",
        '\u{2717}' | '\u{2718}' => "x",
        '\u{2605}' | '\u{2606}' => "*",
        // Common Latin Extended-A/B letters outside WinAnsi
        'ă' | 'ā' | 'ą' => "a",
        'Ă' | 'Ā' | 'Ą' => "A",
        'ć' | 'č' | 'ĉ' | 'ċ' => "c",
        'Ć' | 'Č' | 'Ĉ' | 'Ċ' => "C",
        'ď' | 'đ' => "d",
        'Ď' | 'Đ' => "D",
        'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => "e",
        'Ē' | 'Ĕ' | 'Ė' | 'Ę' | 'Ě' => "E",
        'ğ' | 'ĝ' | 'ġ' | 'ģ' => "g",
        'Ğ' | 'Ĝ' | 'Ġ' | 'Ģ' => "G",
        'ı' | 'ī' | 'ĭ' | 'į' => "i",
        'İ' | 'Ī' | 'Ĭ' | 'Į' => "I",
        'ł' | 'ĺ' | 'ļ' | 'ľ' => "l",
        'Ł' | 'Ĺ' | 'Ļ' | 'Ľ' => "L",
        'ń' | 'ņ' | 'ň' => "n",
        'Ń' | 'Ņ' | 'Ň' => "N",
        'ō' | 'ŏ' | 'ő' => "o",
        'Ō' | 'Ŏ' | 'Ő' => "O",
        'ŕ' | 'ŗ' | 'ř' => "r",
        'Ŕ' | 'Ŗ' | 'Ř' => "R",
        'ś' | 'ŝ' | 'ş' | 'ș' => "s",
        'Ś' | 'Ŝ' | 'Ş' | 'Ș' => "S",
        'ţ' | 'ť' | 'ț' | 'ŧ' => "t",
        'Ţ' | 'Ť' | 'Ț' | 'Ŧ' => "T",
        'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => "u",
        'Ū' | 'Ŭ' | 'Ů' | 'Ű' | 'Ų' => "U",
        'ź' | 'ż' => "z",
        'Ź' | 'Ż' => "Z",
        _ => "?",
    }
}

#[inline]
fn push_pdf_escaped_byte_vec(out: &mut Vec<u8>, b: u8) {
    match b {
        b'\\' => out.extend_from_slice(b"\\\\"),
        b'(' => out.extend_from_slice(b"\\("),
        b')' => out.extend_from_slice(b"\\)"),
        b'\r' => out.extend_from_slice(b"\\r"),
        b'\n' => out.extend_from_slice(b"\\n"),
        32..=126 => out.push(b),
        _ => out.extend_from_slice(&[
            b'\\',
            b'0' + (b >> 6),
            b'0' + ((b >> 3) & 7),
            b'0' + (b & 7),
        ]),
    }
}

pub(super) fn write_escaped_pdf_text(out: &mut Vec<u8>, s: &str) {
    for ch in s.chars() {
        if let Some(b) = char_to_winansi(ch) {
            push_pdf_escaped_byte_vec(out, b);
        } else {
            for &b in non_winansi_fallback(ch).as_bytes() {
                push_pdf_escaped_byte_vec(out, b);
            }
        }
    }
}

pub(super) fn escape_pdf_text(s: &str) -> String {
    let mut out = Vec::with_capacity(s.len() + 8);
    write_escaped_pdf_text(&mut out, s);
    // SAFETY: `write_escaped_pdf_text` emits only printable ASCII bytes.
    unsafe { String::from_utf8_unchecked(out) }
}

/// Fast ASCII writer for unsigned integers directly into a PDF byte stream.
#[inline]
pub(super) fn write_usize_bytes(out: &mut Vec<u8>, mut n: usize) {
    if n == 0 {
        out.push(b'0');
        return;
    }
    let mut buf = [0u8; 20];
    let mut idx = buf.len();
    while n > 0 {
        idx -= 1;
        buf[idx] = b'0' + (n % 10) as u8;
        n /= 10;
    }
    out.extend_from_slice(&buf[idx..]);
}

/// Fast fixed-2-decimal formatter matching `{:.2}` without `core::fmt` overhead.
#[inline]
pub(super) fn write_f2(out: &mut Vec<u8>, v: f64) {
    if !v.is_finite() || v.abs() >= 1e12 {
        let _ = write!(out, "{v:.2}");
        return;
    }
    let scaled = (v * 100.0).round() as i64;
    if scaled < 0 {
        out.push(b'-');
    }
    let abs = scaled.unsigned_abs();
    write_usize_bytes(out, (abs / 100) as usize);
    let frac = (abs % 100) as u8;
    out.extend_from_slice(&[b'.', b'0' + frac / 10, b'0' + frac % 10]);
}

/// Fast fixed-3-decimal formatter matching `{:.3}` without `core::fmt` overhead.
#[inline]
pub(super) fn write_f3(out: &mut Vec<u8>, v: f64) {
    if !v.is_finite() || v.abs() >= 1e12 {
        let _ = write!(out, "{v:.3}");
        return;
    }
    let scaled = (v * 1000.0).round() as i64;
    if scaled < 0 {
        out.push(b'-');
    }
    let abs = scaled.unsigned_abs();
    write_usize_bytes(out, (abs / 1000) as usize);
    let frac = (abs % 1000) as u16;
    out.extend_from_slice(&[
        b'.',
        b'0' + (frac / 100) as u8,
        b'0' + ((frac / 10) % 10) as u8,
        b'0' + (frac % 10) as u8,
    ]);
}

pub(super) fn jpeg_dimensions(data: &[u8]) -> Option<(u32, u32)> {
    if data.len() < 4 || data[0] != 0xFF || data[1] != 0xD8 {
        return None;
    }
    let mut i = 2;
    while i + 1 < data.len() {
        if data[i] != 0xFF {
            i += 1;
            continue;
        }
        // Skip one or more 0xFF fill bytes before the marker byte.
        while i < data.len() && data[i] == 0xFF {
            i += 1;
        }
        if i >= data.len() {
            break;
        }
        let marker = data[i];
        i += 1;

        // Stuffed zero, TEM, RST0..RST7, or repeated SOI have no length payload.
        if marker == 0x00 || marker == 0x01 || (0xD0..=0xD8).contains(&marker) {
            continue;
        }
        // EOI reached before any SOF frame header.
        if marker == 0xD9 {
            return None;
        }
        if i + 2 > data.len() {
            return None;
        }
        let len = u16::from_be_bytes([data[i], data[i + 1]]) as usize;
        if len < 2 || i + len > data.len() {
            return None;
        }
        if matches!(marker, 0xC0..=0xC2) {
            if len < 7 {
                return None;
            }
            let h = u16::from_be_bytes([data[i + 3], data[i + 4]]) as u32;
            let w = u16::from_be_bytes([data[i + 5], data[i + 6]]) as u32;
            if w == 0 || h == 0 {
                return None;
            }
            return Some((w, h));
        }
        i += len;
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
    pub(super) fn with_capacity(view: Rect, bg_color: Color, capacity: usize) -> Self {
        let mut out = Vec::with_capacity(capacity);
        // Page bounds clipping
        let w_pt = px_to_pt(view.w);
        let h_pt = px_to_pt(view.h);
        out.extend_from_slice(b"0 0 ");
        write_f2(&mut out, w_pt);
        out.push(b' ');
        write_f2(&mut out, h_pt);
        out.extend_from_slice(b" re W n\n");

        Self {
            view,
            bg_color,
            out,
            images: Vec::new(),
            opacities: vec![1.0],
        }
    }

    pub(super) fn write_bg_rect(&mut self, w_pt: f64, h_pt: f64) {
        self.out.extend_from_slice(b"0 0 ");
        write_f2(&mut self.out, w_pt);
        self.out.push(b' ');
        write_f2(&mut self.out, h_pt);
        self.out.extend_from_slice(b" re f\n");
    }

    pub(super) fn finish(self, width_pt: f64, height_pt: f64) -> super::PdfPage {
        super::PdfPage {
            width_pt,
            height_pt,
            contents: self.out,
            images: self.images,
            opacities: self.opacities,
        }
    }

    #[inline]
    pub(super) fn map_x(&self, x: f64) -> f64 {
        px_to_pt(x - self.view.x)
    }

    #[inline]
    pub(super) fn map_y(&self, y: f64) -> f64 {
        px_to_pt(self.view.h - (y - self.view.y))
    }

    #[inline]
    pub(super) fn write_line_width(&mut self, width_pt: f64) {
        write_f2(&mut self.out, width_pt);
        self.out.extend_from_slice(b" w\n");
    }

    #[inline]
    pub(super) fn write_moveto(&mut self, x_pt: f64, y_pt: f64) {
        write_f2(&mut self.out, x_pt);
        self.out.push(b' ');
        write_f2(&mut self.out, y_pt);
        self.out.extend_from_slice(b" m\n");
    }

    #[inline]
    pub(super) fn write_lineto(&mut self, x_pt: f64, y_pt: f64) {
        write_f2(&mut self.out, x_pt);
        self.out.push(b' ');
        write_f2(&mut self.out, y_pt);
        self.out.extend_from_slice(b" l\n");
    }

    #[inline]
    pub(super) fn write_curveto(&mut self, x1: f64, y1: f64, x2: f64, y2: f64, x3: f64, y3: f64) {
        write_f2(&mut self.out, x1);
        self.out.push(b' ');
        write_f2(&mut self.out, y1);
        self.out.push(b' ');
        write_f2(&mut self.out, x2);
        self.out.push(b' ');
        write_f2(&mut self.out, y2);
        self.out.push(b' ');
        write_f2(&mut self.out, x3);
        self.out.push(b' ');
        write_f2(&mut self.out, y3);
        self.out.extend_from_slice(b" c\n");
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
            self.out.extend_from_slice(b"/GS");
            write_usize_bytes(&mut self.out, idx);
            self.out.extend_from_slice(b" gs\n");
        } else {
            self.out.extend_from_slice(b"/GS0 gs\n");
        }
    }

    pub(super) fn set_stroke_style(&mut self, style: StrokeStyle) {
        match style {
            StrokeStyle::Solid => self.out.extend_from_slice(b"[] 0 d\n"),
            StrokeStyle::Dashed => self.out.extend_from_slice(b"[4.50 2.25] 0 d\n"),
            StrokeStyle::Dotted => self.out.extend_from_slice(b"[1.50 3.00] 0 d\n"),
        }
    }

    pub(super) fn set_dasharray(&mut self, dash: &str) {
        let trimmed = dash.trim();
        if trimmed.is_empty() || trimmed == "none" {
            self.out.extend_from_slice(b"[] 0 d\n");
            return;
        }
        let mut any = false;
        self.out.push(b'[');
        for token in trimmed.split(|c: char| c.is_ascii_whitespace() || c == ',') {
            if let Ok(val) = token.parse::<f64>() {
                if val.is_finite() && val >= 0.0 {
                    if any {
                        self.out.push(b' ');
                    }
                    write_f2(&mut self.out, px_to_pt(val));
                    any = true;
                }
            }
        }
        self.out.extend_from_slice(b"] 0 d\n");
    }

    pub(super) fn set_edge_style(&mut self, style: EdgeStyle) {
        match style {
            EdgeStyle::Sharp => self.out.extend_from_slice(b"0 j 0 J\n"),
            EdgeStyle::Rounded => self.out.extend_from_slice(b"1 j 1 J\n"),
        }
    }

    pub(super) fn set_stroke_color(&mut self, color: Color) {
        let (r, g, b) = color.to_pdf_rgb();
        write_f3(&mut self.out, r);
        self.out.push(b' ');
        write_f3(&mut self.out, g);
        self.out.push(b' ');
        write_f3(&mut self.out, b);
        self.out.extend_from_slice(b" RG\n");
    }

    pub(super) fn set_fill_color(&mut self, color: Color) {
        let (r, g, b) = color.to_pdf_rgb();
        write_f3(&mut self.out, r);
        self.out.push(b' ');
        write_f3(&mut self.out, g);
        self.out.push(b' ');
        write_f3(&mut self.out, b);
        self.out.extend_from_slice(b" rg\n");
    }

    pub(super) fn push_rotation(&mut self, cx: f64, cy: f64, rot: f64) {
        if rot.abs() < 1e-4 {
            return;
        }
        let cx_pt = self.map_x(cx);
        let cy_pt = self.map_y(cy);
        let (sin, cos) = rot.sin_cos();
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
            self.out.extend_from_slice(b"Q\n");
        }
    }

    pub(super) fn render_rect_path(&mut self, x: f64, y: f64, w: f64, h: f64, roundness: f64) {
        let x_pt = self.map_x(x);
        let y_pt = self.map_y(y + h);
        let w_pt = px_to_pt(w);
        let h_pt = px_to_pt(h);

        let r = px_to_pt(roundness).min(w_pt / 2.0).min(h_pt / 2.0);
        if r <= 0.5 {
            write_f2(&mut self.out, x_pt);
            self.out.push(b' ');
            write_f2(&mut self.out, y_pt);
            self.out.push(b' ');
            write_f2(&mut self.out, w_pt);
            self.out.push(b' ');
            write_f2(&mut self.out, h_pt);
            self.out.extend_from_slice(b" re\n");
        } else {
            let rk = r * 0.55228475;
            self.write_moveto(x_pt + r, y_pt);
            self.write_lineto(x_pt + w_pt - r, y_pt);
            self.write_curveto(
                x_pt + w_pt - r + rk,
                y_pt,
                x_pt + w_pt,
                y_pt + r - rk,
                x_pt + w_pt,
                y_pt + r,
            );
            self.write_lineto(x_pt + w_pt, y_pt + h_pt - r);
            self.write_curveto(
                x_pt + w_pt,
                y_pt + h_pt - r + rk,
                x_pt + w_pt - r + rk,
                y_pt + h_pt,
                x_pt + w_pt - r,
                y_pt + h_pt,
            );
            self.write_lineto(x_pt + r, y_pt + h_pt);
            self.write_curveto(
                x_pt + r - rk,
                y_pt + h_pt,
                x_pt,
                y_pt + h_pt - r + rk,
                x_pt,
                y_pt + h_pt - r,
            );
            self.write_lineto(x_pt, y_pt + r);
            self.write_curveto(x_pt, y_pt + r - rk, x_pt + r - rk, y_pt, x_pt + r, y_pt);
            self.out.extend_from_slice(b"h\n");
        }
    }

    pub(super) fn render_ellipse_path(&mut self, cx: f64, cy: f64, rx: f64, ry: f64) {
        let cx_pt = self.map_x(cx);
        let cy_pt = self.map_y(cy);
        let rx_pt = px_to_pt(rx);
        let ry_pt = px_to_pt(ry);
        let kx = rx_pt * 0.55228475;
        let ky = ry_pt * 0.55228475;

        self.write_moveto(cx_pt + rx_pt, cy_pt);
        self.write_curveto(
            cx_pt + rx_pt,
            cy_pt + ky,
            cx_pt + kx,
            cy_pt + ry_pt,
            cx_pt,
            cy_pt + ry_pt,
        );
        self.write_curveto(
            cx_pt - kx,
            cy_pt + ry_pt,
            cx_pt - rx_pt,
            cy_pt + ky,
            cx_pt - rx_pt,
            cy_pt,
        );
        self.write_curveto(
            cx_pt - rx_pt,
            cy_pt - ky,
            cx_pt - kx,
            cy_pt - ry_pt,
            cx_pt,
            cy_pt - ry_pt,
        );
        self.write_curveto(
            cx_pt + kx,
            cy_pt - ry_pt,
            cx_pt + rx_pt,
            cy_pt - ky,
            cx_pt + rx_pt,
            cy_pt,
        );
        self.out.extend_from_slice(b"h\n");
    }

    pub(super) fn render_polyline_points(&mut self, points: &[Point]) {
        let Some((first, rest)) = points.split_first() else {
            return;
        };
        if rest.is_empty() {
            return;
        }
        let fx = self.map_x(first.x);
        let fy = self.map_y(first.y);
        self.write_moveto(fx, fy);
        for p in rest {
            let x = self.map_x(p.x);
            let y = self.map_y(p.y);
            self.write_lineto(x, y);
        }
        self.out.extend_from_slice(b"S\n");
    }

    pub(super) fn render_text_line(
        &mut self,
        font: &str,
        font_size_pt: f64,
        x_pt: f64,
        y_pt: f64,
        text: &str,
    ) {
        self.out.extend_from_slice(b"BT\n");
        self.out.extend_from_slice(font.as_bytes());
        self.out.push(b' ');
        write_f2(&mut self.out, font_size_pt);
        self.out.extend_from_slice(b" Tf\n1 0 0 1 ");
        write_f2(&mut self.out, x_pt);
        self.out.push(b' ');
        write_f2(&mut self.out, y_pt);
        self.out.extend_from_slice(b" Tm\n(");
        write_escaped_pdf_text(&mut self.out, text);
        self.out.extend_from_slice(b") Tj\nET\n");
    }
}
