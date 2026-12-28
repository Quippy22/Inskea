use crate::canvas::{CanvasMode, Viewport};
use crate::document::DocContext;
use crate::edit_ops;
use crate::model::elements::connector::{ConnectionEnd, Connector, ConnectorVariant};
use crate::model::elements::ellipse::Ellipse;
use crate::model::elements::line::{Line, LineStyle};
use crate::model::elements::path::CurveMode;
use crate::model::elements::rect::Rectangle;
use crate::model::elements::text::{EmbeddedText, Text, TextAlign, WrappedText, MIN_FONT_SIZE};
use crate::model::{
    Bounds, Color, EdgeStyle, Element, ElementData, ElementId, ElementStyle, Point, Rect, Scene,
    StrokeStyle,
};
use crate::ui::image_import::ImageImport;
use crate::ui::notify;
use crate::ui::styles;
use crate::util::window_size;
use base64::Engine;
use leptos::*;
use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::spawn_local;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiagramImportMode {
    Auto,
    Mermaid,
    Markdown,
    Svg,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiagramDirection {
    TopDown,
    BottomUp,
    LeftRight,
    RightLeft,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeShape {
    Rect,
    RoundedRect,
    Ellipse,
    Decision,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiagramNode {
    pub id: String,
    pub label: String,
    pub shape: NodeShape,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiagramEdge {
    pub from: String,
    pub to: String,
    pub label: Option<String>,
    pub dashed: bool,
    pub arrow: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiagramGraph {
    pub direction: DiagramDirection,
    pub nodes: Vec<DiagramNode>,
    pub edges: Vec<DiagramEdge>,
}

const SAMPLE_MERMAID: &str = "\
flowchart TD
    A([Start]) --> B[Draft diagram]
    B --> C{Looks good?}
    C -->|Yes| D((Export))
    C -.->|Revise| B";

const SAMPLE_MARKDOWN: &str = "\
# Product Launch
## Engineering
- Core API
- Performance tests
## Design
- Brand assets
- Landing page";

const SAMPLE_SVG: &str = "\
<svg viewBox=\"0 0 320 140\" xmlns=\"http://www.w3.org/2000/svg\">
  <rect x=\"10\" y=\"20\" width=\"120\" height=\"70\" rx=\"10\" stroke=\"#3b82f6\" fill=\"#eff6ff\" stroke-width=\"2\" />
  <line x1=\"130\" y1=\"55\" x2=\"190\" y2=\"55\" stroke=\"#64748b\" stroke-width=\"2\" />
  <circle cx=\"240\" cy=\"55\" r=\"36\" stroke=\"#10b981\" fill=\"#ecfdf5\" stroke-width=\"2\" />
  <text x=\"36\" y=\"62\" font-size=\"16\" fill=\"#1e293b\">Input</text>
  <text x=\"216\" y=\"62\" font-size=\"16\" fill=\"#1e293b\">Done</text>
</svg>";

// ── Mermaid flowchart parser ──────────────────────────────────────────

fn strip_code_fences(input: &str) -> &str {
    let trimmed = input.trim();
    if let Some(rest) = trimmed.strip_prefix("```") {
        let after_lang = rest.find('\n').map(|i| &rest[i + 1..]).unwrap_or("");
        if let Some(end) = after_lang.rfind("```") {
            return after_lang[..end].trim();
        }
        return after_lang.trim();
    }
    trimmed
}

fn parse_direction(token: &str) -> Option<DiagramDirection> {
    match token.trim().to_ascii_uppercase().as_str() {
        "TD" | "TB" => Some(DiagramDirection::TopDown),
        "BT" => Some(DiagramDirection::BottomUp),
        "LR" => Some(DiagramDirection::LeftRight),
        "RL" => Some(DiagramDirection::RightLeft),
        _ => None,
    }
}

fn unquote(s: &str) -> String {
    let t = s.trim();
    if t.len() >= 2
        && ((t.starts_with('"') && t.ends_with('"')) || (t.starts_with('\'') && t.ends_with('\'')))
    {
        t[1..t.len() - 1].to_string()
    } else {
        t.to_string()
    }
}

fn parse_node_token(raw: &str) -> Option<DiagramNode> {
    let token = raw.trim().trim_end_matches(';').trim();
    if token.is_empty() {
        return None;
    }

    let delimiters: &[(&str, &str, NodeShape)] = &[
        ("((", "))", NodeShape::Ellipse),
        ("([", "])", NodeShape::RoundedRect),
        ("[[", "]]", NodeShape::Rect),
        ("[", "]", NodeShape::Rect),
        ("(", ")", NodeShape::RoundedRect),
        ("{", "}", NodeShape::Decision),
    ];

    for &(open, close, shape) in delimiters {
        if let Some(open_idx) = token.find(open) {
            if token.ends_with(close) && open_idx > 0 {
                let id = token[..open_idx].trim();
                let inner_start = open_idx + open.len();
                let inner_end = token.len() - close.len();
                if !id.is_empty() && inner_end >= inner_start {
                    let label = unquote(&token[inner_start..inner_end]);
                    return Some(DiagramNode {
                        id: id.to_string(),
                        label: if label.is_empty() {
                            id.to_string()
                        } else {
                            label
                        },
                        shape,
                    });
                }
            }
        }
    }

    if token
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        Some(DiagramNode {
            id: token.to_string(),
            label: token.to_string(),
            shape: NodeShape::Rect,
        })
    } else {
        None
    }
}

struct ParsedEdgeOp {
    start: usize,
    end: usize,
    label: Option<String>,
    dashed: bool,
    arrow: bool,
}

/// Find the first Mermaid edge operator outside of node bracket delimiters.
fn find_edge_op(line: &str) -> Option<ParsedEdgeOp> {
    let bytes = line.as_bytes();
    let mut depth = 0i32;
    let mut in_quotes = false;
    let mut i = 0;

    while i < bytes.len() {
        let ch = bytes[i] as char;
        if ch == '"' {
            in_quotes = !in_quotes;
            i += 1;
            continue;
        }
        if !in_quotes {
            match ch {
                '[' | '(' | '{' => {
                    depth += 1;
                    i += 1;
                    continue;
                }
                ']' | ')' | '}' => {
                    depth = (depth - 1).max(0);
                    i += 1;
                    continue;
                }
                _ => {}
            }
        }
        if in_quotes || depth > 0 {
            i += 1;
            continue;
        }

        let rest = &line[i..];

        // Inline labeled dashed edge: `-. label .->` or `-. label .-`
        if let Some(after) = rest.strip_prefix("-.") {
            if let Some(rel_end) = after.find(".->") {
                let lbl = after[..rel_end].trim();
                let label = (!lbl.is_empty()).then(|| unquote(lbl));
                return Some(ParsedEdgeOp {
                    start: i,
                    end: i + 2 + rel_end + 3,
                    label,
                    dashed: true,
                    arrow: true,
                });
            }
            if let Some(rel_end) = after.find(".-") {
                let lbl = after[..rel_end].trim();
                let label = (!lbl.is_empty()).then(|| unquote(lbl));
                return Some(ParsedEdgeOp {
                    start: i,
                    end: i + 2 + rel_end + 2,
                    label,
                    dashed: true,
                    arrow: false,
                });
            }
        }

        // Inline labeled solid edge: `-- label -->` or `-- label ---`
        if let Some(after) = rest.strip_prefix("-- ") {
            if let Some(rel_end) = after.find("-->") {
                let lbl = after[..rel_end].trim();
                if !lbl.contains("--") && !lbl.is_empty() {
                    return Some(ParsedEdgeOp {
                        start: i,
                        end: i + 3 + rel_end + 3,
                        label: Some(unquote(lbl)),
                        dashed: false,
                        arrow: true,
                    });
                }
            }
            if let Some(rel_end) = after.find("---") {
                let lbl = after[..rel_end].trim();
                if !lbl.contains("--") && !lbl.is_empty() {
                    return Some(ParsedEdgeOp {
                        start: i,
                        end: i + 3 + rel_end + 3,
                        label: Some(unquote(lbl)),
                        dashed: false,
                        arrow: false,
                    });
                }
            }
        }

        // Standard operators (longest match first)
        let ops: &[(&str, bool, bool)] = &[
            ("-.->", true, true),
            ("--->", false, true),
            ("===>", false, true),
            ("-->", false, true),
            ("==>", false, true),
            ("---", false, false),
            ("===", false, false),
            ("-.-", true, false),
        ];

        for &(op, dashed, arrow) in ops {
            if let Some(after_op) = rest.strip_prefix(op) {
                let mut end = i + op.len();
                let mut label = None;
                let trimmed_after = after_op.trim_start();
                let ws_len = after_op.len() - trimmed_after.len();
                if let Some(pipe_rest) = trimmed_after.strip_prefix('|') {
                    if let Some(close_pipe) = pipe_rest.find('|') {
                        let lbl = pipe_rest[..close_pipe].trim();
                        if !lbl.is_empty() {
                            label = Some(unquote(lbl));
                        }
                        end += ws_len + 1 + close_pipe + 1;
                    }
                }
                return Some(ParsedEdgeOp {
                    start: i,
                    end,
                    label,
                    dashed,
                    arrow,
                });
            }
        }

        i += 1;
    }
    None
}

fn upsert_node(
    nodes: &mut Vec<DiagramNode>,
    index: &mut HashMap<String, usize>,
    node: DiagramNode,
) {
    if let Some(&idx) = index.get(&node.id) {
        // Upgrade a bare ID placeholder when a richer declaration appears later.
        let existing = &mut nodes[idx];
        if existing.label == existing.id && node.label != node.id {
            existing.label = node.label;
        }
        if existing.shape == NodeShape::Rect && node.shape != NodeShape::Rect {
            existing.shape = node.shape;
        }
    } else {
        let idx = nodes.len();
        index.insert(node.id.clone(), idx);
        nodes.push(node);
    }
}

/// Parse a Mermaid `flowchart` or `graph` definition into a [`DiagramGraph`].
pub fn parse_mermaid_flowchart(input: &str) -> Option<DiagramGraph> {
    let body = strip_code_fences(input);
    let mut lines = body.lines().map(str::trim).filter(|l| !l.is_empty());
    let header = lines.next()?;
    let mut header_parts = header.split_whitespace();
    let keyword = header_parts.next()?.to_ascii_lowercase();
    if keyword != "flowchart" && keyword != "graph" {
        return None;
    }
    let direction = header_parts
        .next()
        .and_then(parse_direction)
        .unwrap_or(DiagramDirection::TopDown);

    let mut nodes = Vec::new();
    let mut node_index = HashMap::new();
    let mut edges = Vec::new();

    for raw_line in lines {
        let line = raw_line.split("%%").next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let lower = line.to_ascii_lowercase();
        if lower.starts_with("subgraph ")
            || lower == "end"
            || lower.starts_with("classdef ")
            || lower.starts_with("class ")
            || lower.starts_with("style ")
            || lower.starts_with("linkstyle ")
            || lower.starts_with("direction ")
        {
            continue;
        }

        // Split chained edges: `A --> B -->|ok| C`
        let mut remaining = line;
        let mut prev_id: Option<String> = None;
        let mut saw_edge = false;

        while let Some(op) = find_edge_op(remaining) {
            saw_edge = true;
            let lhs = remaining[..op.start].trim();
            let from_id = if !lhs.is_empty() {
                let node = parse_node_token(lhs)?;
                let id = node.id.clone();
                upsert_node(&mut nodes, &mut node_index, node);
                id
            } else {
                prev_id.clone()?
            };

            remaining = remaining[op.end..].trim();
            let next_rhs_end = find_edge_op(remaining)
                .map(|next| next.start)
                .unwrap_or(remaining.len());
            let rhs = remaining[..next_rhs_end].trim();
            let to_node = parse_node_token(rhs)?;
            let to_id = to_node.id.clone();
            upsert_node(&mut nodes, &mut node_index, to_node);

            edges.push(DiagramEdge {
                from: from_id,
                to: to_id.clone(),
                label: op.label,
                dashed: op.dashed,
                arrow: op.arrow,
            });
            prev_id = Some(to_id);
            remaining = remaining[next_rhs_end..].trim();
        }

        if !saw_edge {
            if let Some(node) = parse_node_token(line) {
                upsert_node(&mut nodes, &mut node_index, node);
            }
        }
    }

    if nodes.is_empty() {
        return None;
    }
    Some(DiagramGraph {
        direction,
        nodes,
        edges,
    })
}

// ── Markdown outline parser ───────────────────────────────────────────

/// Parse a Markdown heading / bullet-list outline into a left-to-right tree diagram.
pub fn parse_markdown_outline(input: &str) -> Option<DiagramGraph> {
    let body = strip_code_fences(input);
    let mut nodes = Vec::new();
    let mut edges = Vec::new();
    // Stack of (depth_key, node_id)
    let mut stack: Vec<(usize, String)> = Vec::new();
    let mut last_heading_depth: usize = 0;

    for raw_line in body.lines() {
        if raw_line.trim().is_empty() {
            continue;
        }
        let trimmed = raw_line.trim_start();
        let indent = raw_line.len() - trimmed.len();

        let (depth, label, shape) = if trimmed.starts_with('#') {
            let hashes = trimmed.chars().take_while(|&c| c == '#').count();
            let text = trimmed[hashes..].trim();
            if hashes == 0 || hashes > 6 || text.is_empty() {
                continue;
            }
            last_heading_depth = hashes;
            let shape = if hashes == 1 {
                NodeShape::RoundedRect
            } else {
                NodeShape::Rect
            };
            (hashes, text.to_string(), shape)
        } else if let Some(rest) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
            .or_else(|| trimmed.strip_prefix("+ "))
        {
            let text = rest
                .trim()
                .trim_start_matches("[ ] ")
                .trim_start_matches("[x] ")
                .trim_start_matches("[X] ")
                .trim();
            if text.is_empty() {
                continue;
            }
            let list_depth = last_heading_depth + 1 + (indent / 2);
            (list_depth, text.to_string(), NodeShape::Rect)
        } else if let Some((num_part, rest)) = trimmed.split_once(". ") {
            if !num_part.is_empty() && num_part.chars().all(|c| c.is_ascii_digit()) {
                let text = rest.trim();
                if text.is_empty() {
                    continue;
                }
                let list_depth = last_heading_depth + 1 + (indent / 2);
                (list_depth, text.to_string(), NodeShape::Rect)
            } else {
                continue;
            }
        } else {
            continue;
        };

        let id = format!("md_{}", nodes.len() + 1);
        nodes.push(DiagramNode {
            id: id.clone(),
            label,
            shape,
        });

        while let Some((top_depth, _)) = stack.last() {
            if *top_depth >= depth {
                stack.pop();
            } else {
                break;
            }
        }
        if let Some((_, parent_id)) = stack.last() {
            edges.push(DiagramEdge {
                from: parent_id.clone(),
                to: id.clone(),
                label: None,
                dashed: false,
                arrow: true,
            });
        }
        stack.push((depth, id));
    }

    if nodes.len() < 2 {
        return None;
    }
    Some(DiagramGraph {
        direction: DiagramDirection::LeftRight,
        nodes,
        edges,
    })
}

// ── Diagram layout & native Inskea element construction ───────────────

fn assign_layers(graph: &DiagramGraph) -> HashMap<String, usize> {
    let mut adj: HashMap<&str, Vec<&str>> = HashMap::new();
    let mut in_deg: HashMap<&str, usize> = HashMap::new();
    for node in &graph.nodes {
        adj.entry(node.id.as_str()).or_default();
        in_deg.entry(node.id.as_str()).or_insert(0);
    }
    for edge in &graph.edges {
        if edge.from != edge.to {
            adj.entry(edge.from.as_str())
                .or_default()
                .push(edge.to.as_str());
            *in_deg.entry(edge.to.as_str()).or_insert(0) += 1;
        }
    }

    let mut layer: HashMap<String, usize> = HashMap::new();
    let mut queue: VecDeque<&str> = VecDeque::new();
    let mut visited: HashSet<&str> = HashSet::new();

    for node in &graph.nodes {
        if in_deg.get(node.id.as_str()).copied().unwrap_or(0) == 0 {
            layer.insert(node.id.clone(), 0);
            queue.push_back(node.id.as_str());
            visited.insert(node.id.as_str());
        }
    }
    // Cycle-only graph fallback: seed with first node.
    if queue.is_empty() {
        if let Some(first) = graph.nodes.first() {
            layer.insert(first.id.clone(), 0);
            queue.push_back(first.id.as_str());
            visited.insert(first.id.as_str());
        }
    }

    while let Some(u) = queue.pop_front() {
        let u_layer = layer.get(u).copied().unwrap_or(0);
        if let Some(neighbors) = adj.get(u) {
            for &v in neighbors {
                if !visited.contains(v) {
                    visited.insert(v);
                    layer.insert(v.to_string(), u_layer + 1);
                    queue.push_back(v);
                }
            }
        }
    }

    // Place any disconnected cyclic components cleanly.
    for node in &graph.nodes {
        layer.entry(node.id.clone()).or_insert(0);
    }
    layer
}

fn node_size(node: &DiagramNode, font_size: f64) -> (f64, f64) {
    let char_w = font_size * 0.56;
    let longest = node
        .label
        .lines()
        .map(|l| l.chars().count())
        .max()
        .unwrap_or(4);
    let line_count = node.label.lines().count().max(1);
    let pad_x = match node.shape {
        NodeShape::Ellipse => 52.0,
        NodeShape::Decision => 44.0,
        _ => 36.0,
    };
    let w = (longest as f64 * char_w + pad_x).clamp(116.0, 280.0);
    let h = (line_count as f64 * font_size * 1.4 + 28.0).clamp(52.0, 140.0);
    (w, h)
}

/// Insert a [`DiagramGraph`] into `scene` centered on `target_center`, returning
/// the newly created element IDs (nodes + bound connectors).
pub fn insert_diagram_into_scene(
    scene: &mut Scene,
    graph: &DiagramGraph,
    target_center: Point,
    base_style: &ElementStyle,
) -> Vec<ElementId> {
    if graph.nodes.is_empty() {
        return Vec::new();
    }

    let font_size = base_style.font_size.clamp(14.0, 20.0);
    let layers = assign_layers(graph);
    let max_layer = layers.values().copied().max().unwrap_or(0);

    let mut buckets: Vec<Vec<&DiagramNode>> = vec![Vec::new(); max_layer + 1];
    for node in &graph.nodes {
        let l = layers.get(&node.id).copied().unwrap_or(0);
        buckets[l].push(node);
    }

    let is_horizontal = matches!(
        graph.direction,
        DiagramDirection::LeftRight | DiagramDirection::RightLeft
    );
    let is_reversed = matches!(
        graph.direction,
        DiagramDirection::BottomUp | DiagramDirection::RightLeft
    );

    let gap_major = 84.0;
    let gap_minor = 44.0;

    // Precompute node dimensions.
    let sizes: HashMap<&str, (f64, f64)> = graph
        .nodes
        .iter()
        .map(|n| (n.id.as_str(), node_size(n, font_size)))
        .collect();

    // Compute raw top-left coordinates per node before centering.
    let mut rects: HashMap<String, Rect> = HashMap::new();
    let mut major_cursor = 0.0;

    let layer_iter: Vec<usize> = if is_reversed {
        (0..=max_layer).rev().collect()
    } else {
        (0..=max_layer).collect()
    };

    for l in layer_iter {
        let bucket = &buckets[l];
        if bucket.is_empty() {
            continue;
        }
        let layer_thickness = bucket
            .iter()
            .map(|n| {
                let (w, h) = sizes[n.id.as_str()];
                if is_horizontal {
                    w
                } else {
                    h
                }
            })
            .fold(0.0_f64, f64::max);

        let total_minor: f64 = bucket
            .iter()
            .map(|n| {
                let (w, h) = sizes[n.id.as_str()];
                if is_horizontal {
                    h
                } else {
                    w
                }
            })
            .sum::<f64>()
            + gap_minor * bucket.len().saturating_sub(1) as f64;

        let mut minor_cursor = -total_minor / 2.0;
        for n in bucket {
            let (w, h) = sizes[n.id.as_str()];
            let (x, y) = if is_horizontal {
                let x = major_cursor + (layer_thickness - w) / 2.0;
                let y = minor_cursor;
                minor_cursor += h + gap_minor;
                (x, y)
            } else {
                let x = minor_cursor;
                let y = major_cursor + (layer_thickness - h) / 2.0;
                minor_cursor += w + gap_minor;
                (x, y)
            };
            rects.insert(n.id.clone(), Rect::new(x, y, w, h));
        }

        major_cursor += layer_thickness + gap_major;
    }

    // Center layout on `target_center`.
    let mut all_bounds: Option<Rect> = None;
    for r in rects.values() {
        all_bounds = Some(match all_bounds {
            Some(acc) => acc.union(r),
            None => *r,
        });
    }
    let shift = if let Some(b) = all_bounds {
        let c = b.center();
        Point::new(target_center.x - c.x, target_center.y - c.y)
    } else {
        Point::default()
    };

    let mut created_ids = Vec::new();
    let mut id_map: HashMap<String, (ElementId, Rect)> = HashMap::new();

    for node in &graph.nodes {
        let mut r = rects[&node.id];
        r.x += shift.x;
        r.y += shift.y;

        let mut style = base_style.clone();
        style.font_size = font_size;
        match node.shape {
            NodeShape::RoundedRect => {
                style.edge_style = EdgeStyle::Rounded;
                style.roundness = 18.0;
            }
            NodeShape::Decision => {
                style.edge_style = EdgeStyle::Rounded;
                style.roundness = 12.0;
                style.stroke_style = StrokeStyle::Dashed;
            }
            NodeShape::Rect | NodeShape::Ellipse => {
                style.edge_style = EdgeStyle::Rounded;
                style.roundness = 8.0;
            }
        }

        let mut embedded = EmbeddedText::new(style.stroke_color, font_size, r.w, r.h);
        embedded.set_content(&node.label);

        let data = ElementData {
            world_point: Point::new(r.x, r.y),
            width: r.w,
            height: r.h,
            style,
            embedded_text: Some(Box::new(embedded)),
            ..ElementData::new(0)
        };

        let element = match node.shape {
            NodeShape::Ellipse => Element::Ellipse(Ellipse { data }),
            NodeShape::Rect | NodeShape::RoundedRect | NodeShape::Decision => {
                Element::Rectangle(Rectangle { data })
            }
        };
        let el_id = scene.add_element(element);
        created_ids.push(el_id);
        id_map.insert(node.id.clone(), (el_id, r));
    }

    // Add bound connectors for edges.
    for edge in &graph.edges {
        let (Some(&(from_id, from_rect)), Some(&(to_id, to_rect))) =
            (id_map.get(&edge.from), id_map.get(&edge.to))
        else {
            continue;
        };

        let (start_idx, end_idx) = choose_ports(from_rect, to_rect);
        let start_pt = port_point(from_rect, start_idx);
        let end_pt = port_point(to_rect, end_idx);

        let mut conn = Connector::new(
            start_pt,
            end_pt,
            base_style.stroke_color,
            ConnectorVariant::Straight,
        );
        conn.data.style.stroke_width = base_style.stroke_width;
        if edge.dashed {
            conn.data.style.stroke_style = StrokeStyle::Dashed;
        }
        conn.line_style = LineStyle {
            curve_mode: CurveMode::Straight,
            has_start_arrowhead: false,
            has_end_arrowhead: edge.arrow,
        };
        conn.start_binding = Some(ConnectionEnd::new(from_id, start_idx));
        conn.end_binding = Some(ConnectionEnd::new(to_id, end_idx));
        if let Some(ref lbl) = edge.label {
            let mut embedded = EmbeddedText::new(
                base_style.stroke_color,
                (font_size - 2.0).max(MIN_FONT_SIZE),
                120.0,
                32.0,
            );
            embedded.set_content(lbl);
            conn.data.embedded_text = Some(Box::new(embedded));
            conn.label_position = 0.5;
        }
        let cid = scene.add_element(Element::Connector(Box::new(conn)));
        created_ids.push(cid);
    }

    scene.sync_all_connectors();
    created_ids
}

fn choose_ports(from: Rect, to: Rect) -> (usize, usize) {
    let fc = from.center();
    let tc = to.center();
    let dx = tc.x - fc.x;
    let dy = tc.y - fc.y;
    if dx.abs() >= dy.abs() {
        if dx >= 0.0 {
            (5, 3) // right -> left
        } else {
            (3, 5) // left -> right
        }
    } else if dy >= 0.0 {
        (7, 1) // bottom -> top
    } else {
        (1, 7) // top -> bottom
    }
}

fn port_point(r: Rect, idx: usize) -> Point {
    match idx {
        1 => Point::new(r.x + r.w / 2.0, r.y),
        3 => Point::new(r.x, r.y + r.h / 2.0),
        5 => Point::new(r.x + r.w, r.y + r.h / 2.0),
        7 => Point::new(r.x + r.w / 2.0, r.y + r.h),
        _ => r.center(),
    }
}

// ── SVG primitive vector parser ───────────────────────────────────────

fn unescape_xml(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

fn parse_attrs(tag_body: &str) -> HashMap<String, String> {
    let mut attrs = HashMap::new();
    let bytes = tag_body.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let name_start = i;
        while i < bytes.len()
            && !bytes[i].is_ascii_whitespace()
            && bytes[i] != b'='
            && bytes[i] != b'/'
            && bytes[i] != b'>'
        {
            i += 1;
        }
        if name_start == i {
            i += 1;
            continue;
        }
        let name = tag_body[name_start..i].to_ascii_lowercase();
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b'=' {
            continue;
        }
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let quote = bytes[i];
        if quote == b'"' || quote == b'\'' {
            i += 1;
            let val_start = i;
            while i < bytes.len() && bytes[i] != quote {
                i += 1;
            }
            let val = unescape_xml(&tag_body[val_start..i]);
            attrs.insert(name, val);
            if i < bytes.len() {
                i += 1;
            }
        }
    }
    attrs
}

fn parse_num(attrs: &HashMap<String, String>, key: &str) -> Option<f64> {
    attrs
        .get(key)?
        .trim()
        .trim_end_matches("px")
        .trim_end_matches("pt")
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
}

fn parse_svg_color(raw: Option<&String>) -> Option<Color> {
    let val = raw?.trim();
    if val.is_empty()
        || val.eq_ignore_ascii_case("none")
        || val.eq_ignore_ascii_case("transparent")
        || val.starts_with("url(")
    {
        return None;
    }
    Some(Color::new(val))
}

/// Whether `input` looks like raw SVG markup.
pub fn looks_like_svg(input: &str) -> bool {
    let t = strip_code_fences(input).trim_start();
    t.contains("<svg") && t.contains("</svg>")
}

/// Parse basic geometric primitives (`<rect>`, `<circle>`, `<ellipse>`, `<line>`,
/// `<text>`) from SVG markup into editable native Inskea elements centered at
/// `target_center`. Returns an empty `Vec` if no editable primitives are found.
pub fn parse_svg_elements(
    svg_input: &str,
    target_center: Point,
    default_stroke: &Color,
) -> Vec<Element> {
    let svg = strip_code_fences(svg_input);
    if !svg.contains("<svg") {
        return Vec::new();
    }

    let mut elements = Vec::new();
    let bytes = svg.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        let Some(rel_lt) = svg[i..].find('<') else {
            break;
        };
        i += rel_lt + 1;
        if i >= bytes.len() {
            break;
        }
        // Skip comments, processing instructions, closing tags.
        if svg[i..].starts_with("!--") {
            if let Some(end) = svg[i..].find("-->") {
                i += end + 3;
                continue;
            }
            break;
        }
        if bytes[i] == b'/' || bytes[i] == b'!' || bytes[i] == b'?' {
            if let Some(end) = svg[i..].find('>') {
                i += end + 1;
                continue;
            }
            break;
        }

        let name_start = i;
        while i < bytes.len()
            && !bytes[i].is_ascii_whitespace()
            && bytes[i] != b'>'
            && bytes[i] != b'/'
        {
            i += 1;
        }
        let tag_name = svg[name_start..i].to_ascii_lowercase();
        let Some(rel_gt) = svg[i..].find('>') else {
            break;
        };
        let attr_slice = &svg[i..i + rel_gt];
        let self_closing = attr_slice.trim_end().ends_with('/');
        let attrs = parse_attrs(attr_slice);
        i += rel_gt + 1;

        let stroke = parse_svg_color(attrs.get("stroke")).unwrap_or(*default_stroke);
        let fill = parse_svg_color(attrs.get("fill"));
        let stroke_width = parse_num(&attrs, "stroke-width")
            .unwrap_or(2.0)
            .clamp(0.5, 24.0);
        let opacity = parse_num(&attrs, "opacity").unwrap_or(1.0).clamp(0.05, 1.0);
        let dashed = attrs
            .get("stroke-dasharray")
            .is_some_and(|v| !v.trim().is_empty() && v.trim() != "none");

        match tag_name.as_str() {
            "rect" => {
                let x = parse_num(&attrs, "x").unwrap_or(0.0);
                let y = parse_num(&attrs, "y").unwrap_or(0.0);
                let w = parse_num(&attrs, "width").unwrap_or(0.0);
                let h = parse_num(&attrs, "height").unwrap_or(0.0);
                if w > 0.5 && h > 0.5 {
                    let rx = parse_num(&attrs, "rx").or_else(|| parse_num(&attrs, "ry"));
                    let mut style = ElementStyle {
                        stroke_color: stroke,
                        fill_color: fill,
                        stroke_width,
                        opacity,
                        stroke_style: if dashed {
                            StrokeStyle::Dashed
                        } else {
                            StrokeStyle::Solid
                        },
                        ..Default::default()
                    };
                    if let Some(r) = rx.filter(|&r| r > 0.0) {
                        style.edge_style = EdgeStyle::Rounded;
                        style.roundness = r;
                    }
                    elements.push(Element::Rectangle(Rectangle {
                        data: ElementData {
                            world_point: Point::new(x, y),
                            width: w,
                            height: h,
                            style,
                            ..ElementData::new(0)
                        },
                    }));
                }
            }
            "circle" => {
                let cx = parse_num(&attrs, "cx").unwrap_or(0.0);
                let cy = parse_num(&attrs, "cy").unwrap_or(0.0);
                let r = parse_num(&attrs, "r").unwrap_or(0.0);
                if r > 0.5 {
                    let style = ElementStyle {
                        stroke_color: stroke,
                        fill_color: fill,
                        stroke_width,
                        opacity,
                        stroke_style: if dashed {
                            StrokeStyle::Dashed
                        } else {
                            StrokeStyle::Solid
                        },
                        ..Default::default()
                    };
                    elements.push(Element::Ellipse(Ellipse {
                        data: ElementData {
                            world_point: Point::new(cx - r, cy - r),
                            width: r * 2.0,
                            height: r * 2.0,
                            style,
                            ..ElementData::new(0)
                        },
                    }));
                }
            }
            "ellipse" => {
                let cx = parse_num(&attrs, "cx").unwrap_or(0.0);
                let cy = parse_num(&attrs, "cy").unwrap_or(0.0);
                let rx = parse_num(&attrs, "rx").unwrap_or(0.0);
                let ry = parse_num(&attrs, "ry").unwrap_or(0.0);
                if rx > 0.5 && ry > 0.5 {
                    let style = ElementStyle {
                        stroke_color: stroke,
                        fill_color: fill,
                        stroke_width,
                        opacity,
                        stroke_style: if dashed {
                            StrokeStyle::Dashed
                        } else {
                            StrokeStyle::Solid
                        },
                        ..Default::default()
                    };
                    elements.push(Element::Ellipse(Ellipse {
                        data: ElementData {
                            world_point: Point::new(cx - rx, cy - ry),
                            width: rx * 2.0,
                            height: ry * 2.0,
                            style,
                            ..ElementData::new(0)
                        },
                    }));
                }
            }
            "line" => {
                let x1 = parse_num(&attrs, "x1").unwrap_or(0.0);
                let y1 = parse_num(&attrs, "y1").unwrap_or(0.0);
                let x2 = parse_num(&attrs, "x2").unwrap_or(0.0);
                let y2 = parse_num(&attrs, "y2").unwrap_or(0.0);
                if (x2 - x1).hypot(y2 - y1) > 0.5 {
                    let style = ElementStyle {
                        stroke_color: stroke,
                        stroke_width,
                        opacity,
                        stroke_style: if dashed {
                            StrokeStyle::Dashed
                        } else {
                            StrokeStyle::Solid
                        },
                        ..Default::default()
                    };
                    elements.push(Element::Line(Line {
                        data: ElementData {
                            style,
                            ..ElementData::new(0)
                        },
                        points: vec![Point::new(x1, y1), Point::new(x2, y2)].into_boxed_slice(),
                        line_style: LineStyle {
                            curve_mode: CurveMode::Straight,
                            has_start_arrowhead: false,
                            has_end_arrowhead: false,
                        },
                    }));
                }
            }
            "text" if !self_closing => {
                if let Some(close_rel) = svg[i..].find("</text>") {
                    let inner = &svg[i..i + close_rel];
                    i += close_rel + "</text>".len();
                    // Strip inner `<tspan>` tags cleanly.
                    let mut plain = String::new();
                    let mut in_tag = false;
                    for ch in inner.chars() {
                        match ch {
                            '<' => in_tag = true,
                            '>' => in_tag = false,
                            _ if !in_tag => plain.push(ch),
                            _ => {}
                        }
                    }
                    let text_str = unescape_xml(plain.trim());
                    if !text_str.is_empty() {
                        let x = parse_num(&attrs, "x").unwrap_or(0.0);
                        let y = parse_num(&attrs, "y").unwrap_or(0.0);
                        let font_size = parse_num(&attrs, "font-size")
                            .unwrap_or(16.0)
                            .max(MIN_FONT_SIZE);
                        let color = fill.unwrap_or(stroke);
                        let style = ElementStyle {
                            stroke_color: color,
                            font_size,
                            opacity,
                            ..Default::default()
                        };
                        let mut text_el = Text {
                            data: ElementData {
                                world_point: Point::new(x, (y - font_size).max(0.0)),
                                width: 0.0,
                                height: font_size * 1.2,
                                style,
                                ..ElementData::new(0)
                            },
                            wrapped: WrappedText::raw_only(&text_str),
                            align: TextAlign::Left,
                        };
                        text_el.recalc();
                        elements.push(Element::Text(Box::new(text_el)));
                    }
                }
            }
            _ => {}
        }
    }

    if elements.is_empty() {
        return elements;
    }

    // Center parsed SVG shapes on `target_center`.
    let mut bounds: Option<Rect> = None;
    for el in &elements {
        let b = el.bounds();
        bounds = Some(match bounds {
            Some(acc) => acc.union(&b),
            None => b,
        });
    }
    if let Some(b) = bounds {
        let c = b.center();
        let dx = target_center.x - c.x;
        let dy = target_center.y - c.y;
        for el in &mut elements {
            el.translate_storage(dx, dy);
        }
    }

    elements
}

// ── Live import helpers ───────────────────────────────────────────────

fn view_centre(viewport: RwSignal<Viewport>) -> Point {
    let visible = viewport.get_untracked().visible_rect(window_size());
    Point::new(visible.x + visible.w / 2.0, visible.y + visible.h / 2.0)
}

/// Import Mermaid, Markdown, or SVG text directly into the scene.
/// Returns `true` if the text was recognized and imported.
#[allow(clippy::too_many_arguments)]
pub fn import_diagram_text(
    doc: &DocContext,
    viewport: RwSignal<Viewport>,
    canvas_mode: RwSignal<CanvasMode>,
    default_style: &ElementStyle,
    image_import: &ImageImport,
    push_snapshot: &Rc<dyn Fn()>,
    raw: &str,
    mode: DiagramImportMode,
    at: Option<Point>,
) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return false;
    }
    let center = at.unwrap_or_else(|| view_centre(viewport));

    // 1. SVG path
    if matches!(mode, DiagramImportMode::Svg)
        || (matches!(mode, DiagramImportMode::Auto) && looks_like_svg(trimmed))
    {
        let elements = parse_svg_elements(trimmed, center, &default_style.stroke_color);
        if !elements.is_empty() {
            let count = elements.len();
            let mut ids = Vec::with_capacity(count);
            edit_ops::mutate_scene(doc.scene, push_snapshot, |scene| {
                for el in elements {
                    ids.push(scene.add_element(el));
                }
            });
            doc.selected_ids.set(ids);
            canvas_mode.set(CanvasMode::Select);
            doc.show_welcome.set(false);
            notify::success(
                doc.notifications,
                format!("Imported {count} editable SVG elements"),
            );
            return true;
        }
        // Fallback: embed complex SVG as an Image data URL.
        if looks_like_svg(trimmed) {
            let clean_svg = strip_code_fences(trimmed);
            let encoded = base64::engine::general_purpose::STANDARD.encode(clean_svg.as_bytes());
            let data_url = format!("data:image/svg+xml;base64,{encoded}");
            image_import.place_data_urls(vec![data_url], Some(center));
            return true;
        }
        return false;
    }

    // 2. Mermaid flowchart path
    if matches!(mode, DiagramImportMode::Auto | DiagramImportMode::Mermaid) {
        if let Some(graph) = parse_mermaid_flowchart(trimmed) {
            let node_count = graph.nodes.len();
            let edge_count = graph.edges.len();
            let ids = edit_ops::mutate_scene(doc.scene, push_snapshot, |scene| {
                insert_diagram_into_scene(scene, &graph, center, default_style)
            });
            doc.selected_ids.set(ids);
            canvas_mode.set(CanvasMode::Select);
            doc.show_welcome.set(false);
            notify::success(
                doc.notifications,
                format!("Imported Mermaid diagram ({node_count} nodes, {edge_count} links)"),
            );
            return true;
        }
        if matches!(mode, DiagramImportMode::Mermaid) {
            return false;
        }
    }

    // 3. Markdown outline path
    if matches!(mode, DiagramImportMode::Auto | DiagramImportMode::Markdown) {
        if let Some(graph) = parse_markdown_outline(trimmed) {
            let node_count = graph.nodes.len();
            let ids = edit_ops::mutate_scene(doc.scene, push_snapshot, |scene| {
                insert_diagram_into_scene(scene, &graph, center, default_style)
            });
            doc.selected_ids.set(ids);
            canvas_mode.set(CanvasMode::Select);
            doc.show_welcome.set(false);
            notify::success(
                doc.notifications,
                format!("Imported Markdown outline ({node_count} nodes)"),
            );
            return true;
        }
    }

    false
}

/// Open a `.svg` file picker and import it as editable vector elements (with
/// automatic fallback to an embedded SVG image for complex artwork).
pub fn pick_svg_file(
    doc: DocContext,
    viewport: RwSignal<Viewport>,
    canvas_mode: RwSignal<CanvasMode>,
    default_style: RwSignal<ElementStyle>,
    image_import: ImageImport,
    push_snapshot: Rc<dyn Fn()>,
) {
    let Some(document) = web_sys::window().and_then(|w| w.document()) else {
        return;
    };
    let Ok(el) = document.create_element("input") else {
        return;
    };
    let Ok(input) = el.dyn_into::<web_sys::HtmlInputElement>() else {
        return;
    };
    input.set_type("file");
    input.set_accept(".svg,image/svg+xml");

    let input_ref = input.clone();
    let cb = Closure::once(move |_: web_sys::Event| {
        let Some(files) = input_ref.files() else {
            return;
        };
        let Some(file) = files.item(0) else {
            return;
        };
        spawn_local(async move {
            let Ok(text) = crate::ui::browser_io::read_file_text(&file).await else {
                notify::error(doc.notifications, "Could not read the SVG file.");
                return;
            };
            let style = default_style.get_untracked();
            if !import_diagram_text(
                &doc,
                viewport,
                canvas_mode,
                &style,
                &image_import,
                &push_snapshot,
                &text,
                DiagramImportMode::Svg,
                None,
            ) {
                notify::error(doc.notifications, "That file did not contain valid SVG.");
            }
        });
    });
    input.set_onchange(Some(cb.as_ref().unchecked_ref()));
    cb.forget();
    input.click();
}

// ── Import Diagram Modal ──────────────────────────────────────────────

#[component]
pub fn ImportDiagramModal(
    open: RwSignal<bool>,
    doc: DocContext,
    viewport: RwSignal<Viewport>,
    canvas_mode: RwSignal<CanvasMode>,
    default_style: RwSignal<ElementStyle>,
    image_import: ImageImport,
    push_snapshot: Rc<dyn Fn()>,
) -> impl IntoView {
    let mode = create_rw_signal(DiagramImportMode::Auto);
    let source = create_rw_signal(String::new());
    let error_msg = create_rw_signal::<Option<String>>(None);

    let do_import = {
        let doc = doc.clone();
        let image_import = image_import.clone();
        let push_snapshot = push_snapshot.clone();
        move || {
            let raw = source.get_untracked();
            let style = default_style.get_untracked();
            let ok = import_diagram_text(
                &doc,
                viewport,
                canvas_mode,
                &style,
                &image_import,
                &push_snapshot,
                &raw,
                mode.get_untracked(),
                None,
            );
            if ok {
                error_msg.set(None);
                source.set(String::new());
                open.set(false);
            } else {
                error_msg.set(Some(
                    "Could not parse input. Try a Mermaid flowchart (flowchart TD), a Markdown outline, or raw <svg> markup.".to_string(),
                ));
            }
        }
    };

    let tab_btn = move |target: DiagramImportMode, label: &'static str| {
        let active = move || mode.get() == target;
        view! {
            <button
                type="button"
                class=move || {
                    if active() {
                        "px-2.5 py-1 rounded text-xs font-medium bg-accent text-accent-fg transition-colors"
                    } else {
                        "px-2.5 py-1 rounded text-xs text-muted hover:text-fg hover:bg-hover transition-colors"
                    }
                }
                on:click=move |_| {
                    mode.set(target);
                    error_msg.set(None);
                }
            >
                {label}
            </button>
        }
    };

    view! {
        <Show when=move || open.get()>
            <div
                class="fixed inset-0 z-50 flex items-center justify-center bg-black/40 backdrop-blur-[2px] p-4 animate-backdrop-in"
                on:click=move |_| open.set(false)
                on:keydown=move |ev: web_sys::KeyboardEvent| {
                    if ev.key() == "Escape" {
                        open.set(false);
                    }
                }
            >
                <div
                    class="w-full max-w-xl rounded-xl border border-border bg-panel/95 backdrop-blur-md shadow-2xl p-5 select-none animate-dropdown-in"
                    on:click=|ev| ev.stop_propagation()
                >
                    <div class="flex items-center justify-between gap-2 mb-3">
                        <div>
                            <h2 class="text-sm font-semibold text-fg">
                                "Import Mermaid, Markdown, or SVG"
                            </h2>
                            <p class="text-[11px] text-subtle mt-0.5">
                                "Converts flowcharts, outlines, and simple SVG markup into native editable shapes and connectors."
                            </p>
                        </div>
                        <button
                            type="button"
                            class=styles::BTN_TEXT
                            on:click=move |_| open.set(false)
                        >
                            "Close"
                        </button>
                    </div>

                    <div class="flex items-center justify-between gap-2 mb-2.5 flex-wrap">
                        <div class="flex items-center gap-1 rounded-md border border-border bg-canvas/50 p-0.5">
                            {tab_btn(DiagramImportMode::Auto, "Auto")}
                            {tab_btn(DiagramImportMode::Mermaid, "Mermaid")}
                            {tab_btn(DiagramImportMode::Markdown, "Markdown")}
                            {tab_btn(DiagramImportMode::Svg, "SVG")}
                        </div>
                        <div class="flex items-center gap-1.5 text-[11px]">
                            <span class="text-subtle">"Example:"</span>
                            <button
                                type="button"
                                class="text-accent hover:underline"
                                on:click=move |_| {
                                    mode.set(DiagramImportMode::Mermaid);
                                    source.set(SAMPLE_MERMAID.to_string());
                                    error_msg.set(None);
                                }
                            >
                                "Mermaid"
                            </button>
                            <span class="text-border">"·"</span>
                            <button
                                type="button"
                                class="text-accent hover:underline"
                                on:click=move |_| {
                                    mode.set(DiagramImportMode::Markdown);
                                    source.set(SAMPLE_MARKDOWN.to_string());
                                    error_msg.set(None);
                                }
                            >
                                "Markdown"
                            </button>
                            <span class="text-border">"·"</span>
                            <button
                                type="button"
                                class="text-accent hover:underline"
                                on:click=move |_| {
                                    mode.set(DiagramImportMode::Svg);
                                    source.set(SAMPLE_SVG.to_string());
                                    error_msg.set(None);
                                }
                            >
                                "SVG"
                            </button>
                        </div>
                    </div>

                    <textarea
                        rows="10"
                        class="w-full rounded-md border border-border bg-surface/40 px-3 py-2 text-fg placeholder:text-subtle focus:border-accent focus:outline-none font-mono text-xs resize-y min-h-[180px]"
                        placeholder="flowchart TD\n    A[Start] --> B[Next step]"
                        prop:value=move || source.get()
                        on:input=move |ev| {
                            source.set(event_target_value(&ev));
                            error_msg.set(None);
                        }
                    />

                    <Show when=move || error_msg.with(Option::is_some)>
                        <p class="mt-2 text-xs text-red">
                            {move || error_msg.get().unwrap_or_default()}
                        </p>
                    </Show>

                    <div class="mt-4 flex items-center justify-end gap-2">
                        <button
                            type="button"
                            class=styles::BTN_TEXT
                            on:click=move |_| open.set(false)
                        >
                            "Cancel"
                        </button>
                        <button
                            type="button"
                            class=styles::BTN_TEXT_ACTIVE
                            on:click={
                                let do_import = do_import.clone();
                                move |_| do_import()
                            }
                        >
                            "Import to canvas"
                        </button>
                    </div>
                </div>
            </div>
        </Show>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_mermaid_flowchart_shapes_labels_and_chained_edges() {
        let src = r#"
```mermaid
flowchart LR
    A([Start]) --> B[Process] -->|yes| C((Done))
    B -.->|retry| A
    B -- fallback --> D{Check}
```
"#;
        let graph = parse_mermaid_flowchart(src).expect("should parse mermaid");
        assert_eq!(graph.direction, DiagramDirection::LeftRight);
        assert_eq!(graph.nodes.len(), 4);
        assert_eq!(graph.nodes[0].shape, NodeShape::RoundedRect);
        assert_eq!(graph.nodes[0].label, "Start");
        assert_eq!(graph.nodes[2].shape, NodeShape::Ellipse);
        assert_eq!(graph.nodes[3].shape, NodeShape::Decision);

        assert_eq!(graph.edges.len(), 4);
        assert_eq!(graph.edges[1].label.as_deref(), Some("yes"));
        assert!(graph.edges[2].dashed);
        assert_eq!(graph.edges[2].label.as_deref(), Some("retry"));
        assert_eq!(graph.edges[3].label.as_deref(), Some("fallback"));

        let mut scene = Scene::new();
        let ids = insert_diagram_into_scene(
            &mut scene,
            &graph,
            Point::new(400.0, 300.0),
            &ElementStyle::default(),
        );
        assert_eq!(ids.len(), 8); // 4 nodes + 4 bound connectors

        let connectors: Vec<_> = scene
            .elements()
            .into_iter()
            .filter_map(|e| match e {
                Element::Connector(c) => Some(c),
                _ => None,
            })
            .collect();
        assert_eq!(connectors.len(), 4);
        assert!(connectors
            .iter()
            .all(|c| c.start_binding.is_some() && c.end_binding.is_some()));
        assert!(connectors.iter().any(|c| c
            .data
            .embedded_text
            .as_deref()
            .map(|l| l.wrapped.raw.as_str())
            == Some("yes")));
        assert!(connectors
            .iter()
            .any(|c| c.data.style.stroke_style == StrokeStyle::Dashed));
    }

    #[test]
    fn parses_markdown_outline_into_connected_tree() {
        let md = "\
# Roadmap
## Backend
- Auth
- Sync
## Frontend
- Canvas";
        let graph = parse_markdown_outline(md).expect("should parse markdown");
        assert_eq!(graph.direction, DiagramDirection::LeftRight);
        assert_eq!(graph.nodes.len(), 6);
        assert_eq!(graph.edges.len(), 5);
        assert_eq!(graph.nodes[0].label, "Roadmap");
        assert_eq!(graph.edges[0].from, graph.nodes[0].id);
        assert_eq!(graph.edges[0].to, graph.nodes[1].id);
    }

    #[test]
    fn parses_svg_primitives_into_editable_elements() {
        let els = parse_svg_elements(SAMPLE_SVG, Point::new(500.0, 500.0), &Color::new("#ffffff"));
        assert_eq!(els.len(), 5);
        assert!(els.iter().any(|e| matches!(e, Element::Rectangle(_))));
        assert!(els.iter().any(|e| matches!(e, Element::Ellipse(_))));
        assert!(els.iter().any(|e| matches!(e, Element::Line(_))));
        assert_eq!(
            els.iter().filter(|e| matches!(e, Element::Text(_))).count(),
            2
        );
    }
}
