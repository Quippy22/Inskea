use std::borrow::Cow;

use super::*;

impl Chart {
    /// Parse tabular text (CSV, TSV, semicolon-separated, Markdown table, or `Label: Value` lines)
    /// into an optional chart title and a list of `ChartItem`s.
    pub fn parse_tabular_data(input: &str) -> Option<(Option<String>, Vec<ChartItem>)> {
        let records = split_tabular_records(input);
        if records.is_empty() {
            return None;
        }

        let mut title: Option<String> = None;
        let mut items = Vec::new();

        for (line_idx, raw_record) in records.iter().enumerate() {
            // Skip Markdown table separator rows like `|---|---|` or `| :--- | ---: |`
            let trimmed_pipes = raw_record.trim().trim_matches('|').trim();
            if !trimmed_pipes.is_empty()
                && trimmed_pipes
                    .chars()
                    .all(|c| matches!(c, '-' | ':' | '|' | ' ' | '\t'))
            {
                continue;
            }

            let cells = split_tabular_row(raw_record);
            if cells.len() < 2 {
                continue;
            }

            let label_cell = &cells[0];
            let val_cell = &cells[1];

            if let Some(val) = parse_numeric_cell(val_cell.trim()) {
                let label = if label_cell.trim().is_empty() {
                    format!("Item {}", items.len() + 1)
                } else {
                    label_cell.clone()
                };
                items.push(ChartItem::new(label, val));
            } else if line_idx == 0 && items.is_empty() {
                // First row is a header row (e.g. "Quarter, Revenue (k)")
                let header_title = val_cell.trim();
                if !header_title.is_empty()
                    && !header_title.eq_ignore_ascii_case("value")
                    && !header_title.eq_ignore_ascii_case("values")
                {
                    title = Some(val_cell.clone());
                }
            }
        }

        if items.is_empty() {
            None
        } else {
            Some((title, items))
        }
    }

    /// Serialize the current items into RFC 4180 CSV text for editing, copying, or export.
    pub fn to_csv_string(&self) -> String {
        let mut out = String::new();
        if !self.title.trim().is_empty() {
            out.push_str(&format!("Label,{}\n", escape_csv_field(self.title.trim())));
        }
        for item in &self.items {
            out.push_str(&format!(
                "{},{}\n",
                escape_csv_field(&item.label),
                item.value
            ));
        }
        out
    }
}

/// Quote a CSV field per RFC 4180 when it contains delimiters, quotes, line breaks,
/// or leading/trailing whitespace so exported CSV round-trips cleanly.
fn escape_csv_field(field: &str) -> Cow<'_, str> {
    let needs_quotes = field.contains([',', '"', '\n', '\r', ';', '|', '\t'])
        || field.starts_with(char::is_whitespace)
        || field.ends_with(char::is_whitespace);
    if !needs_quotes {
        return Cow::Borrowed(field);
    }
    let mut escaped = String::with_capacity(field.len() + 2);
    escaped.push('"');
    for ch in field.chars() {
        if ch == '"' {
            escaped.push_str("\"\"");
        } else {
            escaped.push(ch);
        }
    }
    escaped.push('"');
    Cow::Owned(escaped)
}

/// Split tabular input into logical records, preserving line breaks that occur
/// inside double-quoted CSV fields.
fn split_tabular_records(input: &str) -> Vec<&str> {
    let mut records = Vec::new();
    let mut start = 0;
    let mut in_quotes = false;
    let mut at_field_start = true;
    let mut iter = input.char_indices().peekable();

    while let Some((idx, ch)) = iter.next() {
        if in_quotes {
            if ch == '"' {
                if matches!(iter.peek(), Some((_, '"'))) {
                    iter.next();
                } else {
                    in_quotes = false;
                }
            }
            continue;
        }

        match ch {
            '"' if at_field_start => {
                in_quotes = true;
                at_field_start = false;
            }
            ',' | ';' | '\t' | '|' | ':' => {
                at_field_start = true;
            }
            ' ' => {}
            '\r' | '\n' => {
                let slice = &input[start..idx];
                if !slice.trim().is_empty() {
                    records.push(slice);
                }
                if ch == '\r' && matches!(iter.peek(), Some((_, '\n'))) {
                    iter.next();
                }
                start = iter.peek().map_or(input.len(), |&(next_idx, _)| next_idx);
                at_field_start = true;
            }
            _ => {
                at_field_start = false;
            }
        }
    }

    if start < input.len() {
        let slice = &input[start..];
        if !slice.trim().is_empty() {
            records.push(slice);
        }
    }

    records
}

/// Detect the active field delimiter on a record, ignoring characters inside double quotes.
fn detect_delimiter(record: &str) -> Option<char> {
    let mut has_pipe = false;
    let mut has_tab = false;
    let mut has_semi = false;
    let mut has_comma = false;
    let mut has_colon = false;

    let mut in_quotes = false;
    let mut at_field_start = true;
    let mut iter = record.chars().peekable();

    while let Some(ch) = iter.next() {
        if in_quotes {
            if ch == '"' {
                if matches!(iter.peek(), Some('"')) {
                    iter.next();
                } else {
                    in_quotes = false;
                }
            }
            continue;
        }

        match ch {
            '"' if at_field_start => {
                in_quotes = true;
                at_field_start = false;
            }
            '|' => {
                has_pipe = true;
                at_field_start = true;
            }
            '\t' => {
                has_tab = true;
                at_field_start = true;
            }
            ';' => {
                has_semi = true;
                at_field_start = true;
            }
            ',' => {
                has_comma = true;
                at_field_start = true;
            }
            ':' => {
                has_colon = true;
                at_field_start = true;
            }
            ' ' => {}
            _ => {
                at_field_start = false;
            }
        }
    }

    if has_pipe {
        Some('|')
    } else if has_tab {
        Some('\t')
    } else if has_semi {
        Some(';')
    } else if has_comma {
        Some(',')
    } else if has_colon {
        Some(':')
    } else {
        None
    }
}

fn split_tabular_row(record: &str) -> Vec<String> {
    let Some(delim) = detect_delimiter(record) else {
        return Vec::new();
    };
    let (input, max_fields) = match delim {
        '|' => (record.trim().trim_matches('|'), None),
        ':' => (record, Some(2)),
        _ => (record, None),
    };
    parse_delimited_fields(input, delim, max_fields)
}

fn parse_delimited_fields(record: &str, delim: char, max_fields: Option<usize>) -> Vec<String> {
    let mut fields = Vec::new();
    let mut chars = record.chars().peekable();

    loop {
        let split_on_delim = max_fields.is_none_or(|max| fields.len() + 1 < max);

        // Buffer leading horizontal whitespace: if a double-quoted field follows,
        // discard it; otherwise keep it for trimming on unquoted fields.
        let mut leading_ws = String::new();
        while let Some(&ch) = chars.peek() {
            if (ch == ' ' || (ch == '\t' && delim != '\t')) && (!split_on_delim || ch != delim) {
                leading_ws.push(ch);
                chars.next();
            } else {
                break;
            }
        }

        let mut field = String::new();
        let mut saw_delim = false;

        if matches!(chars.peek(), Some('"')) {
            // RFC 4180 double-quoted field: unescape `""` -> `"` and preserve inner characters.
            chars.next();
            while let Some(ch) = chars.next() {
                if ch == '"' {
                    if matches!(chars.peek(), Some('"')) {
                        chars.next();
                        field.push('"');
                    } else {
                        break;
                    }
                } else {
                    field.push(ch);
                }
            }
            // Consume any trailing characters up to the next delimiter.
            let mut trailing = String::new();
            while let Some(ch) = chars.next() {
                if split_on_delim && ch == delim {
                    saw_delim = true;
                    break;
                }
                trailing.push(ch);
            }
            let trailing_trimmed = trailing.trim();
            if !trailing_trimmed.is_empty() {
                field.push_str(trailing_trimmed);
            }
            fields.push(field);
        } else {
            field.push_str(&leading_ws);
            while let Some(ch) = chars.next() {
                if split_on_delim && ch == delim {
                    saw_delim = true;
                    break;
                }
                field.push(ch);
            }
            let trimmed = field.trim();
            let unquoted = trimmed
                .strip_prefix('\'')
                .and_then(|s| s.strip_suffix('\''))
                .map(str::trim)
                .unwrap_or(trimmed);
            fields.push(unquoted.to_string());
        }

        if !saw_delim {
            break;
        }
    }

    fields
}

fn parse_numeric_cell(raw: &str) -> Option<f64> {
    let cleaned: String = raw
        .chars()
        .filter(|c| !matches!(c, '$' | '€' | '£' | '%' | ',' | ' ' | '_'))
        .collect();
    if cleaned.is_empty() {
        return None;
    }
    cleaned.parse::<f64>().ok().filter(|v| v.is_finite())
}
