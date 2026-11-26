//! What's New modal dialog displaying the changelog and release highlights
//! embedded from `updates.md` at compile time.

use crate::ui::icon;
use crate::ui::styles;
use leptos::*;

const UPDATES_MD: &str = include_str!("../../updates.md");

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReleaseUpdate {
    pub version: String,
    pub date: Option<String>,
    pub is_current: bool,
    pub intro: Vec<MdBlock>,
    pub sections: Vec<ReleaseSection>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReleaseSection {
    pub title: Vec<InlineNode>,
    pub blocks: Vec<MdBlock>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MdBlock {
    Subheading {
        level: u8,
        inlines: Vec<InlineNode>,
    },
    Paragraph(Vec<InlineNode>),
    List {
        ordered: bool,
        start: usize,
        items: Vec<ListItem>,
    },
    Blockquote(Vec<MdBlock>),
    CodeBlock {
        language: Option<String>,
        code: String,
    },
    ThematicBreak,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListItem {
    pub checked: Option<bool>,
    pub inlines: Vec<InlineNode>,
    pub children: Vec<MdBlock>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InlineNode {
    Text(String),
    Bold(Vec<InlineNode>),
    Italic(Vec<InlineNode>),
    BoldItalic(Vec<InlineNode>),
    Strike(Vec<InlineNode>),
    Code(String),
    Link { label: Vec<InlineNode>, url: String },
    LineBreak,
}

// ── Markdown Parser ────────────────────────────────────────────────────────

fn strip_trailing_hashes(s: &str) -> &str {
    let trimmed = s.trim_end();
    let without_hashes = trimmed.trim_end_matches('#');
    if without_hashes.len() < trimmed.len() && without_hashes.ends_with(char::is_whitespace) {
        without_hashes.trim_end()
    } else {
        trimmed
    }
}

fn parse_release_header(raw: &str) -> (String, Option<String>) {
    let header = strip_trailing_hashes(raw.trim());

    // Handle `## [v3.3.0] - 2026-04-01` or `## [v3.3.0]`
    if let Some(rest) = header.strip_prefix('[') {
        if let Some(close_idx) = rest.find(']') {
            let ver = rest[..close_idx].trim().to_string();
            let after = rest[close_idx + 1..]
                .trim()
                .trim_start_matches(['-', '—', '–', '|', ':'])
                .trim();
            let date = if after.is_empty() {
                None
            } else {
                Some(after.trim_matches(['(', ')']).trim().to_string())
            };
            return (ver, date);
        }
    }

    // Handle `## v3.3.0 — 2026-04-01`, `## v3.3.0 - 2026-04-01`, `## v3.3.0 (2026-04-01)`
    for sep in [" — ", " – ", " - ", " | "] {
        if let Some((ver, date)) = header.split_once(sep) {
            let ver = ver.trim();
            let date = date.trim();
            if !ver.is_empty() && !date.is_empty() {
                return (ver.to_string(), Some(date.to_string()));
            }
        }
    }

    if let Some(open_idx) = header.find('(') {
        if header.ends_with(')') && open_idx > 0 {
            let ver = header[..open_idx].trim();
            let date = header[open_idx + 1..header.len() - 1].trim();
            if !ver.is_empty() && !date.is_empty() {
                return (ver.to_string(), Some(date.to_string()));
            }
        }
    }

    (header.to_string(), None)
}

fn leading_spaces(line: &str) -> usize {
    let mut cols = 0;
    for ch in line.chars() {
        match ch {
            ' ' => cols += 1,
            '\t' => cols += 4,
            _ => break,
        }
    }
    cols
}

fn strip_indent(line: &str, max_cols: usize) -> &str {
    let mut cols = 0;
    for (idx, ch) in line.char_indices() {
        if cols >= max_cols {
            return &line[idx..];
        }
        match ch {
            ' ' => cols += 1,
            '\t' => cols += 4,
            _ => return &line[idx..],
        }
    }
    ""
}

fn parse_fence_open(line: &str) -> Option<(char, usize, Option<String>)> {
    let indent = leading_spaces(line);
    if indent > 3 {
        return None;
    }
    let trimmed = line.trim_start();
    let fence_char = trimmed.chars().next()?;
    if fence_char != '`' && fence_char != '~' {
        return None;
    }
    let len = trimmed.chars().take_while(|&c| c == fence_char).count();
    if len < 3 {
        return None;
    }
    let info = trimmed[len..].trim();
    if fence_char == '`' && info.contains('`') {
        return None;
    }
    let lang = info
        .split_whitespace()
        .next()
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    Some((fence_char, len, lang))
}

fn is_fence_close(line: &str, fence_char: char, min_len: usize) -> bool {
    if leading_spaces(line) > 3 {
        return false;
    }
    let trimmed = line.trim();
    let len = trimmed.chars().take_while(|&c| c == fence_char).count();
    len >= min_len && trimmed[len..].trim().is_empty()
}

fn is_thematic_break(line: &str) -> bool {
    if leading_spaces(line) > 3 {
        return false;
    }
    let trimmed = line.trim();
    let Some(first) = trimmed.chars().next() else {
        return false;
    };
    if first != '-' && first != '*' && first != '_' {
        return false;
    }
    let mut count = 0usize;
    for ch in trimmed.chars() {
        if ch == first {
            count += 1;
        } else if !ch.is_whitespace() {
            return false;
        }
    }
    count >= 3
}

fn parse_atx_heading(line: &str) -> Option<(u8, &str)> {
    if leading_spaces(line) > 3 {
        return None;
    }
    let trimmed = line.trim_start();
    let level = trimmed.bytes().take_while(|&b| b == b'#').count();
    if !(1..=6).contains(&level) {
        return None;
    }
    let rest = &trimmed[level..];
    if rest.is_empty() {
        return Some((level as u8, ""));
    }
    if !rest.starts_with(char::is_whitespace) {
        return None;
    }
    Some((level as u8, strip_trailing_hashes(rest.trim_start())))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ListKind {
    Unordered,
    Ordered(usize),
}

struct ParsedListLine<'a> {
    indent: usize,
    content_indent: usize,
    kind: ListKind,
    rest: &'a str,
}

fn parse_list_marker(line: &str) -> Option<ParsedListLine<'_>> {
    let indent = leading_spaces(line);
    let after_indent = line.trim_start();

    if let Some(first) = after_indent.chars().next() {
        if matches!(first, '-' | '*' | '+') {
            let after_marker = &after_indent[1..];
            if after_marker.is_empty() {
                return Some(ParsedListLine {
                    indent,
                    content_indent: indent + 2,
                    kind: ListKind::Unordered,
                    rest: "",
                });
            }
            if after_marker.starts_with(' ') || after_marker.starts_with('\t') {
                let ws = leading_spaces(after_marker).min(4);
                let rest = strip_indent(after_marker, 1);
                return Some(ParsedListLine {
                    indent,
                    content_indent: indent + 1 + ws.max(1),
                    kind: ListKind::Unordered,
                    rest,
                });
            }
        }
    }

    let digit_count = after_indent
        .bytes()
        .take_while(|b| b.is_ascii_digit())
        .count();
    if (1..=9).contains(&digit_count) {
        let num_str = &after_indent[..digit_count];
        let after_digits = &after_indent[digit_count..];
        if let Some(delim) = after_digits.chars().next() {
            if delim == '.' || delim == ')' {
                let after_delim = &after_digits[1..];
                if after_delim.is_empty()
                    || after_delim.starts_with(' ')
                    || after_delim.starts_with('\t')
                {
                    if let Ok(start) = num_str.parse::<usize>() {
                        let ws = leading_spaces(after_delim).min(4);
                        let rest = strip_indent(after_delim, 1);
                        return Some(ParsedListLine {
                            indent,
                            content_indent: indent + digit_count + 1 + ws.max(1),
                            kind: ListKind::Ordered(start),
                            rest,
                        });
                    }
                }
            }
        }
    }

    None
}

fn extract_task_checkbox(text: &str) -> (Option<bool>, &str) {
    if let Some(rest) = text.strip_prefix("[ ] ") {
        (Some(false), rest)
    } else if let Some(rest) = text
        .strip_prefix("[x] ")
        .or_else(|| text.strip_prefix("[X] "))
    {
        (Some(true), rest)
    } else {
        (None, text)
    }
}

fn parse_blockquote_line(line: &str) -> Option<&str> {
    if leading_spaces(line) > 3 {
        return None;
    }
    let trimmed = line.trim_start();
    let rest = trimmed.strip_prefix('>')?;
    Some(rest.strip_prefix(' ').unwrap_or(rest))
}

fn join_paragraph_lines(lines: &[&str]) -> Vec<InlineNode> {
    let mut nodes = Vec::new();
    for (idx, line) in lines.iter().enumerate() {
        let has_hard_break = idx + 1 < lines.len()
            && (line.ends_with("  ") || (line.ends_with('\\') && !line.ends_with("\\\\")));
        let cleaned = if idx + 1 < lines.len() && has_hard_break {
            if let Some(stripped) = line.strip_suffix('\\') {
                stripped.trim_start()
            } else {
                line.trim_end().trim_start()
            }
        } else {
            line.trim()
        };

        if !cleaned.is_empty() {
            let mut line_nodes = parse_inline_formatting(cleaned);
            nodes.append(&mut line_nodes);
        }

        if idx + 1 < lines.len() {
            if has_hard_break {
                nodes.push(InlineNode::LineBreak);
            } else if !cleaned.is_empty() {
                push_plain_text(&mut nodes, " ");
            }
        }
    }
    coalesce_text_nodes(nodes)
}

fn parse_blocks(lines: &[&str]) -> Vec<MdBlock> {
    let mut blocks = Vec::new();
    let mut i = 0;

    while i < lines.len() {
        let line = lines[i];
        if line.trim().is_empty() {
            i += 1;
            continue;
        }

        // Fenced code block
        if let Some((fence_char, fence_len, language)) = parse_fence_open(line) {
            i += 1;
            let mut code_lines = Vec::new();
            while i < lines.len() {
                if is_fence_close(lines[i], fence_char, fence_len) {
                    i += 1;
                    break;
                }
                code_lines.push(lines[i]);
                i += 1;
            }
            blocks.push(MdBlock::CodeBlock {
                language,
                code: code_lines.join("\n"),
            });
            continue;
        }

        // Thematic break (checked before list marker since `- - -` / `***` could look like `* `)
        if is_thematic_break(line) {
            blocks.push(MdBlock::ThematicBreak);
            i += 1;
            continue;
        }

        // ATX Heading
        if let Some((level, text)) = parse_atx_heading(line) {
            blocks.push(MdBlock::Subheading {
                level,
                inlines: parse_inline_formatting(text),
            });
            i += 1;
            continue;
        }

        // Blockquote
        if parse_blockquote_line(line).is_some() {
            let mut quote_lines = Vec::new();
            while i < lines.len() {
                if let Some(q) = parse_blockquote_line(lines[i]) {
                    quote_lines.push(q);
                    i += 1;
                } else {
                    break;
                }
            }
            blocks.push(MdBlock::Blockquote(parse_blocks(&quote_lines)));
            continue;
        }

        // List (ordered or unordered)
        if let Some(first_marker) = parse_list_marker(line) {
            let (list_block, next_i) = parse_list(lines, i, &first_marker);
            blocks.push(list_block);
            i = next_i;
            continue;
        }

        // Paragraph
        let mut para_lines = Vec::new();
        while i < lines.len() {
            let cur = lines[i];
            if cur.trim().is_empty()
                || parse_fence_open(cur).is_some()
                || is_thematic_break(cur)
                || parse_atx_heading(cur).is_some()
                || parse_blockquote_line(cur).is_some()
                || parse_list_marker(cur).is_some()
            {
                break;
            }
            para_lines.push(cur);
            i += 1;
        }
        if !para_lines.is_empty() {
            blocks.push(MdBlock::Paragraph(join_paragraph_lines(&para_lines)));
        }
    }

    blocks
}

fn list_kinds_match(a: ListKind, b: ListKind) -> bool {
    matches!(
        (a, b),
        (ListKind::Unordered, ListKind::Unordered) | (ListKind::Ordered(_), ListKind::Ordered(_))
    )
}

fn parse_list<'a>(
    lines: &[&'a str],
    start_idx: usize,
    first_marker: &ParsedListLine<'a>,
) -> (MdBlock, usize) {
    let base_indent = first_marker.indent;
    let list_kind = first_marker.kind;
    let start_num = match list_kind {
        ListKind::Ordered(n) => n,
        ListKind::Unordered => 1,
    };

    let mut items = Vec::new();
    let mut i = start_idx;

    while i < lines.len() {
        let Some(marker) = parse_list_marker(lines[i]) else {
            break;
        };
        if marker.indent != base_indent || !list_kinds_match(marker.kind, list_kind) {
            break;
        }

        let (checked, first_rest) = extract_task_checkbox(marker.rest);
        let content_indent = marker.content_indent;
        let mut item_lines: Vec<&str> = Vec::new();
        item_lines.push(first_rest.trim_start());
        i += 1;

        while i < lines.len() {
            let cur = lines[i];
            if cur.trim().is_empty() {
                // Keep blank line only if the item continues with deeper indentation.
                let mut lookahead = i + 1;
                while lookahead < lines.len() && lines[lookahead].trim().is_empty() {
                    lookahead += 1;
                }
                if lookahead < lines.len()
                    && leading_spaces(lines[lookahead]) >= content_indent
                    && parse_list_marker(lines[lookahead])
                        .map(|m| m.indent > base_indent)
                        .unwrap_or(true)
                {
                    item_lines.push("");
                    i += 1;
                    continue;
                }
                break;
            }

            if let Some(next_m) = parse_list_marker(cur) {
                if next_m.indent <= base_indent {
                    break;
                }
                item_lines.push(strip_indent(cur, content_indent));
                i += 1;
                continue;
            }

            let cur_indent = leading_spaces(cur);
            if cur_indent >= content_indent
                || (parse_fence_open(cur).is_none()
                    && !is_thematic_break(cur)
                    && parse_atx_heading(cur).is_none()
                    && parse_blockquote_line(cur).is_none()
                    && item_lines.last().is_some_and(|l| !l.trim().is_empty()))
            {
                item_lines.push(strip_indent(cur, content_indent));
                i += 1;
            } else {
                break;
            }
        }

        let mut parsed_item_blocks = parse_blocks(&item_lines);
        let (inlines, children) = if let Some(first_block) = parsed_item_blocks.first() {
            if let MdBlock::Paragraph(_) = first_block {
                let MdBlock::Paragraph(inlines) = parsed_item_blocks.remove(0) else {
                    unreachable!();
                };
                (inlines, parsed_item_blocks)
            } else {
                (Vec::new(), parsed_item_blocks)
            }
        } else {
            (Vec::new(), Vec::new())
        };

        items.push(ListItem {
            checked,
            inlines,
            children,
        });
    }

    (
        MdBlock::List {
            ordered: matches!(list_kind, ListKind::Ordered(_)),
            start: start_num,
            items,
        },
        i,
    )
}

// ── Inline Parser ──────────────────────────────────────────────────────────

fn is_ascii_punct(b: u8) -> bool {
    matches!(
        b,
        b'!' | b'"'
            | b'#'
            | b'$'
            | b'%'
            | b'&'
            | b'\''
            | b'('
            | b')'
            | b'*'
            | b'+'
            | b','
            | b'-'
            | b'.'
            | b'/'
            | b':'
            | b';'
            | b'<'
            | b'='
            | b'>'
            | b'?'
            | b'@'
            | b'['
            | b'\\'
            | b']'
            | b'^'
            | b'_'
            | b'`'
            | b'{'
            | b'|'
            | b'}'
            | b'~'
    )
}

fn push_plain_text(nodes: &mut Vec<InlineNode>, text: &str) {
    if text.is_empty() {
        return;
    }
    if let Some(InlineNode::Text(existing)) = nodes.last_mut() {
        existing.push_str(text);
    } else {
        nodes.push(InlineNode::Text(text.to_string()));
    }
}

fn push_plain_char(nodes: &mut Vec<InlineNode>, ch: char) {
    if let Some(InlineNode::Text(existing)) = nodes.last_mut() {
        existing.push(ch);
    } else {
        nodes.push(InlineNode::Text(ch.to_string()));
    }
}

fn coalesce_text_nodes(nodes: Vec<InlineNode>) -> Vec<InlineNode> {
    let mut out = Vec::with_capacity(nodes.len());
    for node in nodes {
        match node {
            InlineNode::Text(t) => push_plain_text(&mut out, &t),
            other => out.push(other),
        }
    }
    out
}

fn is_safe_url(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    lower.starts_with("https://")
        || lower.starts_with("http://")
        || lower.starts_with("mailto:")
        || lower.starts_with('/')
        || lower.starts_with('#')
}

fn prev_char_is_alnum(s: &str, idx: usize) -> bool {
    s[..idx]
        .chars()
        .next_back()
        .is_some_and(|c| c.is_alphanumeric())
}

fn next_char_is_alnum(s: &str, idx: usize) -> bool {
    s[idx..].chars().next().is_some_and(|c| c.is_alphanumeric())
}

fn find_closing_delim(s: &str, delim: &str, require_word_boundary: bool) -> Option<usize> {
    let bytes = s.as_bytes();
    let dlen = delim.len();
    let mut i = 0;
    while i + dlen <= bytes.len() {
        if bytes[i] == b'\\' && i + 1 < bytes.len() {
            i += 2;
            continue;
        }
        if bytes[i] == b'`' {
            // Skip inline code span while searching for closing delimiter
            let tick_len = bytes[i..].iter().take_while(|&&b| b == b'`').count();
            if let Some(close) = find_closing_backticks(&s[i + tick_len..], tick_len) {
                i = i + tick_len + close + tick_len;
                continue;
            }
        }
        if s[i..].starts_with(delim) {
            let first_char = s[i..].chars().next();
            let valid_content = !s[..i].is_empty()
                && !s[..i].ends_with(char::is_whitespace)
                && (!require_word_boundary || !next_char_is_alnum(s, i + dlen));
            // Do not match `**` when looking for single `*` unless followed by another `*`
            let same_char_extra =
                first_char.is_some_and(|dc| dlen == 1 && s[i + 1..].starts_with(dc));
            if valid_content && !same_char_extra {
                return Some(i);
            }
        }
        let ch_len = s[i..].chars().next().map_or(1, char::len_utf8);
        i += ch_len;
    }
    None
}

fn find_closing_backticks(s: &str, tick_len: usize) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'`' {
            let run = bytes[i..].iter().take_while(|&&b| b == b'`').count();
            if run == tick_len {
                return Some(i);
            }
            i += run;
        } else {
            i += 1;
        }
    }
    None
}

fn parse_link_at(s: &str) -> Option<(String, String, usize)> {
    // s starts with '['
    let bytes = s.as_bytes();
    let mut depth = 0usize;
    let mut i = 0;
    let mut close_bracket = None;

    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 1 < bytes.len() {
            i += 2;
            continue;
        }
        if bytes[i] == b'`' {
            let tick_len = bytes[i..].iter().take_while(|&&b| b == b'`').count();
            if let Some(close) = find_closing_backticks(&s[i + tick_len..], tick_len) {
                i = i + tick_len + close + tick_len;
                continue;
            }
        }
        if bytes[i] == b'[' {
            depth += 1;
        } else if bytes[i] == b']' {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                close_bracket = Some(i);
                break;
            }
        }
        i += 1;
    }

    let close_bracket = close_bracket?;
    if !s[close_bracket + 1..].starts_with('(') {
        return None;
    }

    let url_start = close_bracket + 2;
    let mut paren_depth = 1usize;
    let mut j = url_start;
    while j < bytes.len() {
        if bytes[j] == b'\\' && j + 1 < bytes.len() {
            j += 2;
            continue;
        }
        if bytes[j] == b'(' {
            paren_depth += 1;
        } else if bytes[j] == b')' {
            paren_depth -= 1;
            if paren_depth == 0 {
                let label = s[1..close_bracket].to_string();
                let raw_target = s[url_start..j].trim();
                // Strip optional title `"title"` or `'title'`
                let url = raw_target
                    .split_whitespace()
                    .next()
                    .unwrap_or("")
                    .trim_matches(['<', '>'])
                    .to_string();
                if url.is_empty() || !is_safe_url(&url) {
                    return None;
                }
                return Some((label, url, j + 1));
            }
        }
        j += 1;
    }

    None
}

fn parse_bare_url_at(s: &str) -> Option<(String, usize)> {
    if !(s.starts_with("https://") || s.starts_with("http://")) {
        return None;
    }
    let end = s
        .find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '\''))
        .unwrap_or(s.len());
    let mut url = &s[..end];

    // Trim trailing sentence punctuation; keep balanced parentheses inside URLs (e.g. Wikipedia).
    loop {
        if let Some(last) = url.chars().next_back() {
            if matches!(last, '.' | ',' | ';' | ':' | '!' | '?') {
                url = &url[..url.len() - last.len_utf8()];
                continue;
            }
            if last == ')' {
                let opens = url.bytes().filter(|&b| b == b'(').count();
                let closes = url.bytes().filter(|&b| b == b')').count();
                if closes > opens {
                    url = &url[..url.len() - 1];
                    continue;
                }
            }
        }
        break;
    }

    if url.len() <= "https://".len() {
        return None;
    }
    Some((url.to_string(), url.len()))
}

pub fn parse_inline_formatting(input: &str) -> Vec<InlineNode> {
    let mut nodes = Vec::new();
    let mut i = 0;
    let bytes = input.as_bytes();

    while i < bytes.len() {
        let rest = &input[i..];

        // Backslash escape
        if bytes[i] == b'\\' && i + 1 < bytes.len() && is_ascii_punct(bytes[i + 1]) {
            push_plain_char(&mut nodes, bytes[i + 1] as char);
            i += 2;
            continue;
        }

        // Code span (`...` or ``...``)
        if bytes[i] == b'`' {
            let tick_len = bytes[i..].iter().take_while(|&&b| b == b'`').count();
            let after_open = &input[i + tick_len..];
            if let Some(close_idx) = find_closing_backticks(after_open, tick_len) {
                let mut content = &after_open[..close_idx];
                if content.len() >= 2
                    && content.starts_with(' ')
                    && content.ends_with(' ')
                    && content.bytes().any(|b| b != b' ')
                {
                    content = &content[1..content.len() - 1];
                }
                nodes.push(InlineNode::Code(content.to_string()));
                i += tick_len + close_idx + tick_len;
                continue;
            }
            push_plain_text(&mut nodes, &input[i..i + tick_len]);
            i += tick_len;
            continue;
        }

        // Markdown link [label](url)
        if bytes[i] == b'[' {
            if let Some((label, url, consumed)) = parse_link_at(rest) {
                nodes.push(InlineNode::Link {
                    label: parse_inline_formatting(&label),
                    url,
                });
                i += consumed;
                continue;
            }
        }

        // Bare URL
        if (rest.starts_with("https://") || rest.starts_with("http://"))
            && (i == 0 || !prev_char_is_alnum(input, i))
        {
            if let Some((url, consumed)) = parse_bare_url_at(rest) {
                nodes.push(InlineNode::Link {
                    label: vec![InlineNode::Text(url.clone())],
                    url,
                });
                i += consumed;
                continue;
            }
        }

        // Strikethrough ~~...~~
        if rest.starts_with("~~") {
            let inner = &rest[2..];
            if !inner.starts_with(char::is_whitespace) {
                if let Some(close) = find_closing_delim(inner, "~~", false) {
                    nodes.push(InlineNode::Strike(parse_inline_formatting(&inner[..close])));
                    i += 2 + close + 2;
                    continue;
                }
            }
        }

        // Bold + Italic (***...*** or ___...___)
        if rest.starts_with("***") || rest.starts_with("___") {
            let delim = &rest[..3];
            let boundary = delim == "___";
            let inner = &rest[3..];
            if (!boundary || !prev_char_is_alnum(input, i))
                && !inner.starts_with(char::is_whitespace)
            {
                if let Some(close) = find_closing_delim(inner, delim, boundary) {
                    nodes.push(InlineNode::BoldItalic(parse_inline_formatting(
                        &inner[..close],
                    )));
                    i += 3 + close + 3;
                    continue;
                }
            }
        }

        // Bold (**...** or __...__)
        if rest.starts_with("**") || rest.starts_with("__") {
            let delim = &rest[..2];
            let boundary = delim == "__";
            let inner = &rest[2..];
            if (!boundary || !prev_char_is_alnum(input, i))
                && !inner.starts_with(char::is_whitespace)
            {
                if let Some(close) = find_closing_delim(inner, delim, boundary) {
                    nodes.push(InlineNode::Bold(parse_inline_formatting(&inner[..close])));
                    i += 2 + close + 2;
                    continue;
                }
            }
        }

        // Italic (*...* or _..._)
        if rest.starts_with('*') || rest.starts_with('_') {
            let delim = &rest[..1];
            let boundary = delim == "_";
            let inner = &rest[1..];
            if (!boundary || !prev_char_is_alnum(input, i))
                && !inner.starts_with(char::is_whitespace)
            {
                if let Some(close) = find_closing_delim(inner, delim, boundary) {
                    nodes.push(InlineNode::Italic(parse_inline_formatting(&inner[..close])));
                    i += 1 + close + 1;
                    continue;
                }
            }
        }

        let ch = rest.chars().next().unwrap();
        push_plain_char(&mut nodes, ch);
        i += ch.len_utf8();
    }

    coalesce_text_nodes(nodes)
}

// ── Changelog Parser ───────────────────────────────────────────────────────

pub fn parse_updates(content: &str, current_version: &str) -> Vec<ReleaseUpdate> {
    let normalized_curr = current_version.trim_start_matches('v');
    let lines: Vec<&str> = content.lines().collect();

    struct RawSection<'a> {
        title: &'a str,
        lines: Vec<&'a str>,
    }

    struct RawRelease<'a> {
        header: &'a str,
        intro_lines: Vec<&'a str>,
        sections: Vec<RawSection<'a>>,
    }

    let mut raw_releases: Vec<RawRelease<'_>> = Vec::new();
    let mut current_release: Option<RawRelease<'_>> = None;
    let mut current_section: Option<RawSection<'_>> = None;
    let mut in_fence: Option<(char, usize)> = None;

    for line in lines {
        if let Some((f_char, f_len)) = in_fence {
            if is_fence_close(line, f_char, f_len) {
                in_fence = None;
            }
            if let Some(sec) = current_section.as_mut() {
                sec.lines.push(line);
            } else if let Some(rel) = current_release.as_mut() {
                rel.intro_lines.push(line);
            }
            continue;
        }

        if let Some((f_char, f_len, _)) = parse_fence_open(line) {
            in_fence = Some((f_char, f_len));
            if let Some(sec) = current_section.as_mut() {
                sec.lines.push(line);
            } else if let Some(rel) = current_release.as_mut() {
                rel.intro_lines.push(line);
            }
            continue;
        }

        if let Some((level, heading_text)) = parse_atx_heading(line) {
            if level == 2 {
                if let Some(sec) = current_section.take() {
                    if let Some(rel) = current_release.as_mut() {
                        rel.sections.push(sec);
                    }
                }
                if let Some(rel) = current_release.take() {
                    raw_releases.push(rel);
                }
                current_release = Some(RawRelease {
                    header: heading_text,
                    intro_lines: Vec::new(),
                    sections: Vec::new(),
                });
                continue;
            } else if level == 3 && current_release.is_some() {
                if let Some(sec) = current_section.take() {
                    if let Some(rel) = current_release.as_mut() {
                        rel.sections.push(sec);
                    }
                }
                current_section = Some(RawSection {
                    title: heading_text,
                    lines: Vec::new(),
                });
                continue;
            } else if level == 1 && current_release.is_none() {
                // Top-level `# What's New` document heading
                continue;
            }
        }

        if let Some(sec) = current_section.as_mut() {
            sec.lines.push(line);
        } else if let Some(rel) = current_release.as_mut() {
            rel.intro_lines.push(line);
        }
    }

    if let Some(sec) = current_section.take() {
        if let Some(rel) = current_release.as_mut() {
            rel.sections.push(sec);
        }
    }
    if let Some(rel) = current_release.take() {
        raw_releases.push(rel);
    }

    raw_releases
        .into_iter()
        .map(|raw| {
            let (version, date) = parse_release_header(raw.header);
            let is_current = version.trim_start_matches('v') == normalized_curr;
            let intro = parse_blocks(&raw.intro_lines);
            let sections = raw
                .sections
                .into_iter()
                .map(|sec| ReleaseSection {
                    title: parse_inline_formatting(sec.title),
                    blocks: parse_blocks(&sec.lines),
                })
                .collect();
            ReleaseUpdate {
                version,
                date,
                is_current,
                intro,
                sections,
            }
        })
        .collect()
}

// ── Markdown View Rendering ────────────────────────────────────────────────

fn render_inlines(nodes: &[InlineNode]) -> View {
    nodes
        .iter()
        .map(|node| match node {
            InlineNode::Text(s) => view! { <span>{s.clone()}</span> }.into_view(),
            InlineNode::Bold(inner) => view! {
                <strong class="font-semibold text-fg">{render_inlines(inner)}</strong>
            }
            .into_view(),
            InlineNode::Italic(inner) => view! {
                <em class="italic text-fg/90">{render_inlines(inner)}</em>
            }
            .into_view(),
            InlineNode::BoldItalic(inner) => view! {
                <strong class="font-semibold italic text-fg">{render_inlines(inner)}</strong>
            }
            .into_view(),
            InlineNode::Strike(inner) => view! {
                <del class="line-through text-subtle/75">{render_inlines(inner)}</del>
            }
            .into_view(),
            InlineNode::Code(code) => view! {
                <code class="px-1.5 py-0.5 rounded bg-bg/80 border border-border/50 font-mono text-[11px] text-accent">
                    {code.clone()}
                </code>
            }
            .into_view(),
            InlineNode::Link { label, url } => view! {
                <a
                    href=url.clone()
                    target="_blank"
                    rel="noopener noreferrer"
                    class="text-accent hover:underline underline-offset-2"
                >
                    {render_inlines(label)}
                </a>
            }
            .into_view(),
            InlineNode::LineBreak => view! { <br /> }.into_view(),
        })
        .collect::<Vec<_>>()
        .into_view()
}

/// Emphasize a short `Label: rest` lead-in on plain-text list items (common in
/// release notes) without altering the underlying Markdown AST.
fn render_list_item_inlines(nodes: &[InlineNode]) -> View {
    if let Some(InlineNode::Text(first)) = nodes.first() {
        if let Some(colon_idx) = first.find(": ") {
            let prefix = &first[..colon_idx];
            if !prefix.is_empty()
                && prefix.chars().count() <= 48
                && !prefix.contains("://")
                && !prefix.contains(". ")
            {
                let label = format!("{prefix}:");
                let remainder = first[colon_idx + 1..].to_string();
                let mut rest_nodes = Vec::with_capacity(nodes.len());
                if !remainder.is_empty() {
                    rest_nodes.push(InlineNode::Text(remainder));
                }
                rest_nodes.extend(nodes[1..].iter().cloned());
                return view! {
                    <span>
                        <span class="font-medium text-fg">{label}</span>
                        {render_inlines(&rest_nodes)}
                    </span>
                }
                .into_view();
            }
        }
    }
    render_inlines(nodes)
}

fn render_blocks(blocks: &[MdBlock]) -> View {
    blocks
        .iter()
        .map(|block| match block {
            MdBlock::Subheading { level, inlines } => {
                let class = if *level <= 4 {
                    "text-[11px] font-semibold uppercase tracking-wider text-fg/90 pt-1"
                } else {
                    "text-xs font-medium text-fg/85 pt-0.5"
                };
                view! { <h4 class=class>{render_inlines(inlines)}</h4> }.into_view()
            }
            MdBlock::Paragraph(inlines) => view! {
                <p class="text-xs text-subtle leading-relaxed">
                    {render_inlines(inlines)}
                </p>
            }
            .into_view(),
            MdBlock::List {
                ordered,
                start,
                items,
            } => {
                let ordered = *ordered;
                let start = *start;
                let item_views = items
                    .iter()
                    .enumerate()
                    .map(|(idx, item)| {
                        let marker = if let Some(checked) = item.checked {
                            if checked {
                                view! {
                                    <span class="mt-0.5 inline-flex items-center justify-center w-3.5 h-3.5 rounded border border-accent bg-accent/20 text-accent text-[9px] font-bold shrink-0">
                                        "✓"
                                    </span>
                                }
                                .into_view()
                            } else {
                                view! {
                                    <span class="mt-0.5 inline-flex items-center justify-center w-3.5 h-3.5 rounded border border-border bg-bg/50 shrink-0"></span>
                                }
                                .into_view()
                            }
                        } else if ordered {
                            view! {
                                <span class="text-[11px] font-mono text-accent/85 tabular-nums shrink-0 min-w-[1.25rem]">
                                    {format!("{}.", start + idx)}
                                </span>
                            }
                            .into_view()
                        } else {
                            view! {
                                <span class="mt-[0.52em] w-1 h-1 rounded-full bg-subtle/80 shrink-0"></span>
                            }
                            .into_view()
                        };

                        let has_text = !item.inlines.is_empty();
                        let has_children = !item.children.is_empty();

                        view! {
                            <li class="flex items-start gap-2 text-xs text-subtle leading-relaxed">
                                {marker}
                                <div class="min-w-0 flex-1 space-y-1.5">
                                    {has_text.then(|| render_list_item_inlines(&item.inlines))}
                                    {has_children.then(|| render_blocks(&item.children))}
                                </div>
                            </li>
                        }
                    })
                    .collect::<Vec<_>>();

                if ordered {
                    view! { <ol class="space-y-1.5">{item_views}</ol> }.into_view()
                } else {
                    view! { <ul class="space-y-1.5">{item_views}</ul> }.into_view()
                }
            }
            MdBlock::Blockquote(inner) => view! {
                <blockquote class="border-l-2 border-accent/50 pl-3 py-1 space-y-1.5 bg-surface/35 rounded-r-md pr-3">
                    {render_blocks(inner)}
                </blockquote>
            }
            .into_view(),
            MdBlock::CodeBlock { language, code } => {
                let lang = language.clone();
                let code = code.clone();
                view! {
                    <div class="rounded-md border border-border/70 bg-bg/75 overflow-hidden">
                        {lang.map(|l| view! {
                            <div class="px-3 py-1 border-b border-border/50 text-[10px] font-mono uppercase tracking-wider text-subtle bg-surface/30">
                                {l}
                            </div>
                        })}
                        <pre class="px-3 py-2 overflow-x-auto font-mono text-[11px] leading-relaxed text-fg">
                            <code>{code}</code>
                        </pre>
                    </div>
                }
                .into_view()
            }
            MdBlock::ThematicBreak => view! {
                <hr class="border-border/60 my-2" />
            }
            .into_view(),
        })
        .collect::<Vec<_>>()
        .into_view()
}

// ── Version Tile Component ─────────────────────────────────────────────────

#[component]
fn VersionTile(release: ReleaseUpdate, is_latest: bool) -> impl IntoView {
    let expanded = create_rw_signal(is_latest);
    let version = release.version.clone();
    let date = release.date.clone();
    let is_current = release.is_current;
    let intro = release.intro.clone();
    let sections = release.sections.clone();

    let tile_class = move || {
        if expanded.get() {
            "rounded-lg border border-border bg-surface/35 overflow-hidden transition-colors"
        } else {
            "rounded-lg border border-border/80 bg-surface/20 hover:bg-surface/45 hover:border-subtle/70 overflow-hidden transition-colors"
        }
    };

    let arrow_class = move || {
        if expanded.get() {
            "text-subtle transition-transform duration-200 rotate-180 shrink-0"
        } else {
            "text-subtle transition-transform duration-200 rotate-0 shrink-0"
        }
    };

    view! {
        <div class=tile_class>
            <button
                type="button"
                class="w-full px-4 py-3 flex items-center justify-between gap-3 text-left transition-colors cursor-pointer select-none focus:outline-none focus-visible:ring-1 focus-visible:ring-accent/60"
                aria-expanded=move || expanded.get().to_string()
                on:click=move |_| expanded.update(|open| *open = !*open)
            >
                <div class="flex items-center gap-2 min-w-0">
                    <span class="font-mono font-semibold text-sm text-fg truncate">
                        {version}
                    </span>
                    {is_latest.then(|| view! {
                        <span class="px-1.5 py-0.5 rounded text-[10px] font-semibold bg-accent/15 text-accent uppercase tracking-wider shrink-0">
                            "Latest"
                        </span>
                    })}
                    {(!is_latest && is_current).then(|| view! {
                        <span class="px-1.5 py-0.5 rounded text-[10px] font-semibold bg-accent/15 text-accent uppercase tracking-wider shrink-0">
                            "Current"
                        </span>
                    })}
                    {move || {
                        if is_latest || expanded.get() {
                            date.as_ref().map(|d| view! {
                                <span class="text-[11px] text-subtle font-mono shrink-0">
                                    {d.clone()}
                                </span>
                            }).into_view()
                        } else {
                            view! {}.into_view()
                        }
                    }}
                </div>
                <span class=arrow_class>
                    {icon::chevron_down_md()}
                </span>
            </button>

            <Show when=move || expanded.get()>
                <div class="px-4 pb-4 pt-3 border-t border-border/60 space-y-4 select-text animate-section-in">
                    {(!intro.is_empty()).then(|| view! {
                        <div class="space-y-2">
                            {render_blocks(&intro)}
                        </div>
                    })}
                    {sections.iter().map(|sec| {
                        let title = sec.title.clone();
                        let blocks = sec.blocks.clone();
                        view! {
                            <div class="space-y-2">
                                <h3 class="text-xs font-semibold text-fg flex items-center gap-2">
                                    <span class="w-1.5 h-1.5 rounded-full bg-accent shrink-0"></span>
                                    <span>{render_inlines(&title)}</span>
                                </h3>
                                <div class="pl-3.5 space-y-2">
                                    {render_blocks(&blocks)}
                                </div>
                            </div>
                        }
                    }).collect::<Vec<_>>()}
                </div>
            </Show>
        </div>
    }
}

// ── Modal Component ────────────────────────────────────────────────────────

#[component]
pub fn WhatsNewModal(open: RwSignal<bool>) -> impl IntoView {
    let current_version = env!("CARGO_PKG_VERSION");
    let updates = parse_updates(UPDATES_MD, current_version);
    let close = move || open.set(false);

    move || {
        if open.get() {
            let updates = updates.clone();
            let close = close;
            view! {
                <>
                    <div
                        class="fixed inset-0 z-[60] bg-black/50 backdrop-blur-sm animate-backdrop-in"
                        on:click=move |_| close()
                    ></div>
                    <div class="fixed inset-0 z-[61] grid place-items-center pointer-events-none p-4">
                        <div
                            class="relative pointer-events-auto rounded-xl bg-panel/95 backdrop-blur-md border border-border shadow-2xl max-w-2xl w-full max-h-[85vh] flex flex-col overflow-hidden select-none animate-panel-expand-y"
                            role="dialog"
                            aria-modal="true"
                            aria-label="What's New in Inskea"
                        >
                            // Header
                            <div class="px-6 pt-5 pb-4 border-b border-border flex items-center justify-between">
                                <div class="flex items-center gap-3">
                                    <div class="flex items-center justify-center w-8 h-8 rounded-lg bg-accent/15 text-accent">
                                        {icon::book_open()}
                                    </div>
                                    <div>
                                        <h2 class="text-base font-semibold text-fg">"What's New in Inskea"</h2>
                                        <div class="flex items-center gap-2 mt-0.5">
                                            <span class="text-xs text-subtle font-mono">
                                                {format!("v{}", current_version)}
                                            </span>
                                            <span class="px-1.5 py-0.5 rounded text-[10px] font-medium bg-accent/20 text-accent">
                                                "Current"
                                            </span>
                                        </div>
                                    </div>
                                </div>
                                <button
                                    class="text-subtle hover:text-fg p-1 rounded-md hover:bg-surface/50 transition-colors"
                                    on:click=move |_| close()
                                    title="Close"
                                >
                                    {icon::close()}
                                </button>
                            </div>

                            // Scrollable version tiles
                            <div class="p-5 overflow-y-auto space-y-2.5 flex-1">
                                {updates.into_iter().enumerate().map(|(idx, rel)| {
                                    let is_latest = idx == 0;
                                    view! { <VersionTile release=rel is_latest=is_latest /> }
                                }).collect::<Vec<_>>()}
                            </div>

                            // Footer
                            <div class="px-6 py-3 border-t border-border bg-surface/20 flex items-center justify-between">
                                <a
                                    href="https://github.com/Quippy22/Inskea/blob/main/updates.md"
                                    target="_blank"
                                    rel="noopener noreferrer"
                                    class="text-xs text-subtle hover:text-accent transition-colors flex items-center gap-1"
                                >
                                    <span>"Changelog on GitHub"</span>
                                </a>
                                <button
                                    class=styles::BTN_TEXT_ACTIVE
                                    on:click=move |_| close()
                                >
                                    "Got it"
                                </button>
                            </div>
                        </div>
                    </div>
                </>
            }
            .into_view()
        } else {
            view! {}.into_view()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_updates_markdown_correctly() {
        let md = r#"
# What's New

## v3.1.1
### Fast Image Rendering
- Blob URL caching: In-memory **Blob URLs** prevent lag.
- Downscaled `raster` decodes smoothly.

### Export Scopes
- Fine-grained export options.

## v3.1.0
### Snippet Catalogue
- Reusable snippet storage.
"#;
        let updates = parse_updates(md, "3.1.1");
        assert_eq!(updates.len(), 2);

        let u0 = &updates[0];
        assert_eq!(u0.version, "v3.1.1");
        assert!(u0.is_current);
        assert_eq!(u0.sections.len(), 2);
        assert_eq!(
            u0.sections[0].title,
            vec![InlineNode::Text("Fast Image Rendering".into())]
        );
        match &u0.sections[0].blocks[0] {
            MdBlock::List { ordered, items, .. } => {
                assert!(!ordered);
                assert_eq!(items.len(), 2);
            }
            other => panic!("Expected list block, got {other:?}"),
        }
        assert_eq!(
            u0.sections[1].title,
            vec![InlineNode::Text("Export Scopes".into())]
        );

        let u1 = &updates[1];
        assert_eq!(u1.version, "v3.1.0");
        assert!(!u1.is_current);
        assert_eq!(u1.sections.len(), 1);
        assert_eq!(
            u1.sections[0].title,
            vec![InlineNode::Text("Snippet Catalogue".into())]
        );
    }

    #[test]
    fn parses_release_dates_nested_lists_code_quotes_and_tasks() {
        let md = r###"
## [v3.4.0] - 2026-05-01
Intro paragraph spanning
two lines.

> Important release note.

### Highlights
1. First ordered item
   - Nested bullet with `inline code`
2. Second ordered item
- [x] Shipped feature
- [ ] Upcoming polish

```rust
fn hello() {
    println!("## not a heading");
}
```
"###;
        let updates = parse_updates(md, "3.4.0");
        assert_eq!(updates.len(), 1);
        let rel = &updates[0];
        assert_eq!(rel.version, "v3.4.0");
        assert_eq!(rel.date.as_deref(), Some("2026-05-01"));
        assert!(rel.is_current);

        assert_eq!(rel.intro.len(), 2);
        assert_eq!(
            rel.intro[0],
            MdBlock::Paragraph(vec![InlineNode::Text(
                "Intro paragraph spanning two lines.".into()
            )])
        );
        assert!(matches!(rel.intro[1], MdBlock::Blockquote(_)));

        assert_eq!(rel.sections.len(), 1);
        let blocks = &rel.sections[0].blocks;
        assert!(matches!(
            &blocks[0],
            MdBlock::List { ordered: true, start: 1, items } if items.len() == 2 && items[0].children.len() == 1
        ));
        assert!(matches!(
            &blocks[1],
            MdBlock::List { ordered: false, items, .. }
                if items.len() == 2 && items[0].checked == Some(true) && items[1].checked == Some(false)
        ));
        assert_eq!(
            blocks[2],
            MdBlock::CodeBlock {
                language: Some("rust".into()),
                code: "fn hello() {\n    println!(\"## not a heading\");\n}".into(),
            }
        );
    }

    #[test]
    fn parses_rich_inline_formatting() {
        let segs = parse_inline_formatting(
            "Hello **world**, *italic*, ~~old~~, `code_here`, snake_case, and [docs](https://example.com)!",
        );
        assert_eq!(
            segs,
            vec![
                InlineNode::Text("Hello ".into()),
                InlineNode::Bold(vec![InlineNode::Text("world".into())]),
                InlineNode::Text(", ".into()),
                InlineNode::Italic(vec![InlineNode::Text("italic".into())]),
                InlineNode::Text(", ".into()),
                InlineNode::Strike(vec![InlineNode::Text("old".into())]),
                InlineNode::Text(", ".into()),
                InlineNode::Code("code_here".into()),
                InlineNode::Text(", snake_case, and ".into()),
                InlineNode::Link {
                    label: vec![InlineNode::Text("docs".into())],
                    url: "https://example.com".into(),
                },
                InlineNode::Text("!".into()),
            ]
        );
    }

    #[test]
    fn rejects_unsafe_link_schemes_and_preserves_escaped_chars() {
        let segs = parse_inline_formatting(r#"Bad [xss](javascript:alert(1)) and \*literal\*"#);
        assert_eq!(
            segs,
            vec![InlineNode::Text(
                "Bad [xss](javascript:alert(1)) and *literal*".into()
            )]
        );
    }

    #[test]
    fn embedded_updates_md_is_valid() {
        let current_version = env!("CARGO_PKG_VERSION");
        let updates = parse_updates(UPDATES_MD, current_version);
        assert!(
            !updates.is_empty(),
            "Embedded updates.md must contain releases"
        );
        assert!(
            updates.iter().any(|u| u.is_current),
            "Embedded updates.md must contain an entry for current version {current_version}"
        );
    }
}
