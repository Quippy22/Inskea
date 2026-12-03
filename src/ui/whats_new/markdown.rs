//! Markdown block, inline, and changelog parser for `updates.md`.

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

// ── Block Parser ───────────────────────────────────────────────────────────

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
    if leading_spaces(line) > 3 {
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

        if let Some((level, text)) = parse_atx_heading(line) {
            blocks.push(MdBlock::Subheading {
                level,
                inlines: parse_inline_formatting(text),
            });
            i += 1;
            continue;
        }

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

        if let Some(first_marker) = parse_list_marker(line) {
            let (list_block, next_i) = parse_list(lines, i, &first_marker);
            blocks.push(list_block);
            i = next_i;
            continue;
        }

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
        let mut item_lines: Vec<&str> = vec![first_rest.trim_start()];
        i += 1;

        while i < lines.len() {
            let cur = lines[i];
            if cur.trim().is_empty() {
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
        let (inlines, children) =
            if matches!(parsed_item_blocks.first(), Some(MdBlock::Paragraph(_))) {
                let MdBlock::Paragraph(inlines) = parsed_item_blocks.remove(0) else {
                    unreachable!();
                };
                (inlines, parsed_item_blocks)
            } else {
                (Vec::new(), parsed_item_blocks)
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
        .is_some_and(char::is_alphanumeric)
}

fn next_char_is_alnum(s: &str, idx: usize) -> bool {
    s[idx..].chars().next().is_some_and(char::is_alphanumeric)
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

fn try_parse_delimited_span(
    input: &str,
    offset: usize,
    delim: &str,
    require_word_boundary: bool,
) -> Option<(Vec<InlineNode>, usize)> {
    let inner = input[offset..].strip_prefix(delim)?;
    if (require_word_boundary && prev_char_is_alnum(input, offset))
        || inner.starts_with(char::is_whitespace)
    {
        return None;
    }
    let close = find_closing_delim(inner, delim, require_word_boundary)?;
    let dlen = delim.len();
    Some((
        parse_inline_formatting(&inner[..close]),
        dlen + close + dlen,
    ))
}

pub fn parse_inline_formatting(input: &str) -> Vec<InlineNode> {
    let mut nodes = Vec::new();
    let mut i = 0;
    let bytes = input.as_bytes();

    while i < bytes.len() {
        let rest = &input[i..];

        // Backslash escape
        if bytes[i] == b'\\' && i + 1 < bytes.len() && bytes[i + 1].is_ascii_punctuation() {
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

        // Delimited emphasis / strikethrough spans (ordered longest delimiter first)
        type DelimRule = (&'static str, bool, fn(Vec<InlineNode>) -> InlineNode);
        const DELIMS: [DelimRule; 7] = [
            ("~~", false, InlineNode::Strike),
            ("***", false, InlineNode::BoldItalic),
            ("___", true, InlineNode::BoldItalic),
            ("**", false, InlineNode::Bold),
            ("__", true, InlineNode::Bold),
            ("*", false, InlineNode::Italic),
            ("_", true, InlineNode::Italic),
        ];
        if let Some((inner, consumed, ctor)) = DELIMS.iter().find_map(|&(delim, boundary, ctor)| {
            try_parse_delimited_span(input, i, delim, boundary).map(|(n, c)| (n, c, ctor))
        }) {
            nodes.push(ctor(inner));
            i += consumed;
            continue;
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

    fn push_line<'a>(
        line: &'a str,
        section: &mut Option<RawSection<'a>>,
        release: &mut Option<RawRelease<'a>>,
    ) {
        if let Some(sec) = section.as_mut() {
            sec.lines.push(line);
        } else if let Some(rel) = release.as_mut() {
            rel.intro_lines.push(line);
        }
    }

    for line in content.lines() {
        if let Some((f_char, f_len)) = in_fence {
            if is_fence_close(line, f_char, f_len) {
                in_fence = None;
            }
            push_line(line, &mut current_section, &mut current_release);
            continue;
        }

        if let Some((f_char, f_len, _)) = parse_fence_open(line) {
            in_fence = Some((f_char, f_len));
            push_line(line, &mut current_section, &mut current_release);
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
                continue;
            }
        }

        push_line(line, &mut current_section, &mut current_release);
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
