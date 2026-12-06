use crate::catalogue::Snippet;
use crate::model::elements::text::WrappedText;
use crate::model::elements::{
    Chart, ChartItem, ConnectionEnd, Connector, Element, ElementData, ElementStyle, Ellipse,
    EmbeddedText, Frame, Freehand, Image, Line, LineStyle, Rectangle, Text,
};
use crate::model::{Color, Group, Point};

use super::chunks::chunk_origin;
use super::Scene;

/// 128-bit deterministic world-space content digest of a [`Scene`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SceneDigest(u64, u64);

/// Compact 32-byte fingerprint of a saved [`Scene`], replacing a full duplicate
/// `Scene` clone in memory while preserving exact dirty-state semantics (including
/// clearing the dirty flag when edits are undone back to the saved state).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SceneBaseline {
    render_generation: u32,
    mutation_version: u64,
    digest: SceneDigest,
}

impl SceneBaseline {
    /// Capture a baseline for `scene` without cloning any element payloads.
    pub fn capture(scene: &Scene) -> Self {
        Self {
            render_generation: scene.render_generation,
            mutation_version: scene.mutation_version,
            digest: scene.content_digest(),
        }
    }

    /// True when `scene` has the exact same persisted content as this baseline.
    ///
    /// Takes an O(1) fast path whenever the scene has not been mutated since the
    /// baseline was captured; otherwise compares cached 128-bit world-space digests.
    #[inline]
    pub fn is_clean(&self, scene: &Scene) -> bool {
        if self.render_generation == scene.render_generation
            && self.mutation_version == scene.mutation_version
        {
            return true;
        }
        scene.content_digest() == self.digest
    }

    /// True when `scene` differs from this baseline.
    #[inline]
    pub fn is_dirty(&self, scene: &Scene) -> bool {
        !self.is_clean(scene)
    }
}

/// Dual-lane 128-bit non-cryptographic streaming hasher (zero heap allocation).
struct DigestHasher {
    h1: u64,
    h2: u64,
}

impl DigestHasher {
    const K1: u64 = 0x9e37_79b9_7f4a_7c15;
    const K2: u64 = 0xbf58_476d_1ce4_e5b9;
    const K3: u64 = 0x94d0_49bb_1331_11eb;

    #[inline]
    fn new() -> Self {
        Self {
            h1: 0x243f_6a88_85a3_08d3,
            h2: 0x1319_8a2e_0370_7344,
        }
    }

    #[inline]
    fn write_u64(&mut self, v: u64) {
        self.h1 = (self.h1 ^ v).rotate_left(27).wrapping_mul(Self::K1);
        self.h2 = (self.h2 ^ v.wrapping_add(Self::K2))
            .rotate_left(31)
            .wrapping_mul(Self::K3);
    }

    #[inline]
    fn write_u8(&mut self, v: u8) {
        self.write_u64(u64::from(v));
    }

    #[inline]
    fn write_bool(&mut self, v: bool) {
        self.write_u8(u8::from(v));
    }

    #[inline]
    fn write_u32(&mut self, v: u32) {
        self.write_u64(u64::from(v));
    }

    #[inline]
    fn write_usize(&mut self, v: usize) {
        self.write_u64(v as u64);
    }

    #[inline]
    fn write_f64(&mut self, v: f64) {
        // Canonicalize -0.0 == +0.0 and NaN so equal floats always hash identically.
        let bits = if v == 0.0 {
            0
        } else if v.is_nan() {
            0x7ff8_0000_0000_0000
        } else {
            v.to_bits()
        };
        self.write_u64(bits);
    }

    #[inline]
    fn write_opt_f64(&mut self, v: Option<f64>) {
        match v {
            None => self.write_u8(0),
            Some(x) => {
                self.write_u8(1);
                self.write_f64(x);
            }
        }
    }

    #[inline]
    fn write_bytes(&mut self, bytes: &[u8]) {
        self.write_usize(bytes.len());
        let mut chunks = bytes.chunks_exact(8);
        for chunk in &mut chunks {
            let word = u64::from_le_bytes(chunk.try_into().unwrap());
            self.write_u64(word);
        }
        let rem = chunks.remainder();
        if !rem.is_empty() {
            let mut tail = [0u8; 8];
            tail[..rem.len()].copy_from_slice(rem);
            self.write_u64(u64::from_le_bytes(tail));
        }
    }

    #[inline]
    fn write_str(&mut self, s: &str) {
        self.write_bytes(s.as_bytes());
    }

    #[inline]
    fn write_color(&mut self, c: Color) {
        let [r, g, b] = c.rgb();
        self.write_u64((u64::from(r) << 16) | (u64::from(g) << 8) | u64::from(b));
    }

    #[inline]
    fn write_point(&mut self, p: Point, origin: Point) {
        self.write_f64(p.x + origin.x);
        self.write_f64(p.y + origin.y);
    }

    #[inline]
    fn write_binding(&mut self, b: Option<ConnectionEnd>) {
        match b {
            None => self.write_u8(0),
            Some(ConnectionEnd { element, point }) => {
                self.write_u8(1);
                self.write_u64(element);
                self.write_u8(point);
            }
        }
    }

    fn write_wrapped_text(&mut self, w: &WrappedText) {
        self.write_str(&w.raw);
        self.write_usize(w.lines.len());
        for line in w.lines.iter() {
            self.write_str(line);
        }
    }

    fn write_embedded_text(&mut self, t: &Option<Box<EmbeddedText>>) {
        match t {
            None => self.write_u8(0),
            Some(boxed) => {
                let EmbeddedText {
                    wrapped,
                    color,
                    font_size,
                    reference_width,
                    reference_height,
                } = boxed.as_ref();
                self.write_u8(1);
                self.write_wrapped_text(wrapped);
                self.write_color(*color);
                self.write_f64(*font_size);
                self.write_f64(*reference_width);
                self.write_f64(*reference_height);
            }
        }
    }

    fn write_style(&mut self, style: &ElementStyle) {
        let ElementStyle {
            stroke_color,
            fill_color,
            stroke_width,
            font_size,
            stroke_style,
            edge_style,
            roundness,
            opacity,
        } = style;
        self.write_color(*stroke_color);
        match fill_color {
            None => self.write_u8(0),
            Some(c) => {
                self.write_u8(1);
                self.write_color(*c);
            }
        }
        self.write_f64(*stroke_width);
        self.write_f64(*font_size);
        self.write_u8(*stroke_style as u8);
        self.write_u8(*edge_style as u8);
        self.write_f64(*roundness);
        self.write_f64(*opacity);
    }

    fn write_line_style(&mut self, ls: &LineStyle) {
        let LineStyle {
            curve_mode,
            has_start_arrowhead,
            has_end_arrowhead,
        } = ls;
        self.write_u8(*curve_mode as u8);
        self.write_bool(*has_start_arrowhead);
        self.write_bool(*has_end_arrowhead);
    }

    fn write_element_data(&mut self, data: &ElementData, origin: Point) {
        let ElementData {
            id,
            world_point,
            width,
            height,
            rotation,
            style,
            embedded_text,
        } = data;
        self.write_u64(*id);
        self.write_point(*world_point, origin);
        self.write_f64(*width);
        self.write_f64(*height);
        self.write_f64(*rotation);
        self.write_style(style);
        self.write_embedded_text(embedded_text);
    }

    fn write_element(&mut self, el: &Element, origin: Point) {
        match el {
            Element::Rectangle(Rectangle { data }) => {
                self.write_u8(0);
                self.write_element_data(data, origin);
            }
            Element::Ellipse(Ellipse { data }) => {
                self.write_u8(1);
                self.write_element_data(data, origin);
            }
            Element::Line(Line {
                data,
                points,
                line_style,
            }) => {
                self.write_u8(2);
                self.write_element_data(data, origin);
                self.write_usize(points.len());
                for &p in points.iter() {
                    self.write_point(p, origin);
                }
                self.write_line_style(line_style);
            }
            Element::Connector(c) => {
                let Connector {
                    data,
                    points,
                    line_style,
                    variant,
                    start_binding,
                    end_binding,
                    curve_bend,
                    elbow_split,
                    elbow_bends,
                    elbow_angle,
                } = c.as_ref();
                self.write_u8(3);
                self.write_element_data(data, origin);
                self.write_usize(points.len());
                for &p in points.iter() {
                    self.write_point(p, origin);
                }
                self.write_line_style(line_style);
                self.write_u8(*variant as u8);
                self.write_binding(*start_binding);
                self.write_binding(*end_binding);
                self.write_opt_f64(*curve_bend);
                self.write_opt_f64(*elbow_split);
                self.write_usize(elbow_bends.len());
                for &b in elbow_bends {
                    self.write_f64(b.x);
                    self.write_f64(b.y);
                }
                self.write_f64(*elbow_angle);
            }
            Element::Text(t) => {
                let Text {
                    data,
                    wrapped,
                    align,
                } = t.as_ref();
                self.write_u8(4);
                self.write_element_data(data, origin);
                self.write_wrapped_text(wrapped);
                self.write_u8(*align as u8);
            }
            Element::Freehand(Freehand { data, points }) => {
                self.write_u8(5);
                self.write_element_data(data, origin);
                self.write_usize(points.len());
                for &p in points {
                    self.write_point(p, origin);
                }
            }
            Element::Image(Image { data, src }) => {
                self.write_u8(6);
                self.write_element_data(data, origin);
                self.write_str(src);
            }
            Element::Chart(c) => {
                let Chart {
                    data,
                    kind,
                    palette,
                    title,
                    items,
                    show_grid,
                    show_labels,
                    show_values,
                    show_legend,
                } = c.as_ref();
                self.write_u8(7);
                self.write_element_data(data, origin);
                self.write_u8(*kind as u8);
                self.write_u8(*palette as u8);
                self.write_str(title);
                self.write_usize(items.len());
                for ChartItem { label, value } in items {
                    self.write_str(label);
                    self.write_f64(*value);
                }
                self.write_bool(*show_grid);
                self.write_bool(*show_labels);
                self.write_bool(*show_values);
                self.write_bool(*show_legend);
            }
            Element::Frame(f) => {
                let Frame {
                    data,
                    name,
                    preset,
                    orientation,
                    frame_order,
                } = f.as_ref();
                self.write_u8(8);
                self.write_element_data(data, origin);
                self.write_str(name);
                self.write_u8(*preset as u8);
                self.write_u8(*orientation as u8);
                self.write_u32(*frame_order);
            }
        }
    }

    fn write_groups(&mut self, groups: &[Group]) {
        self.write_usize(groups.len());
        for Group { id, members } in groups {
            self.write_u64(*id);
            self.write_usize(members.len());
            for &member in members {
                self.write_u64(member);
            }
        }
    }

    fn write_snippet(&mut self, snippet: &Snippet) {
        let Snippet {
            id,
            name,
            starred,
            elements,
            groups,
        } = snippet;
        self.write_str(id);
        self.write_str(name);
        self.write_bool(*starred);
        self.write_usize(elements.len());
        let zero = Point::new(0.0, 0.0);
        for el in elements {
            self.write_element(el, zero);
        }
        self.write_groups(groups);
    }

    fn finish(self) -> SceneDigest {
        let mix = |mut z: u64| {
            z = (z ^ (z >> 30)).wrapping_mul(Self::K2);
            z = (z ^ (z >> 27)).wrapping_mul(Self::K3);
            z ^ (z >> 31)
        };
        let a = mix(self.h1 ^ self.h2.rotate_left(17));
        let b = mix(self.h2 ^ self.h1.rotate_left(43) ^ Self::K1);
        SceneDigest(a, b)
    }
}

pub(super) fn compute_scene_digest(scene: &Scene) -> SceneDigest {
    let mut hasher = DigestHasher::new();
    hasher.write_u64(scene.next_id);
    hasher.write_u64(scene.next_group_id);
    hasher.write_groups(&scene.groups);
    hasher.write_usize(scene.catalogue.len());
    for snippet in &scene.catalogue {
        hasher.write_snippet(snippet);
    }

    let ordered = scene.ordered_stored();
    hasher.write_usize(ordered.len());
    for (key, stored) in ordered {
        hasher.write_element(&stored.element, chunk_origin(key));
    }
    hasher.finish()
}
