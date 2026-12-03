use super::*;

impl Chart {
    /// Parse tabular text (CSV, TSV, semicolon-separated, Markdown table, or `Label: Value` lines)
    /// into an optional chart title and a list of `ChartItem`s.
    pub fn parse_tabular_data(input: &str) -> Option<(Option<String>, Vec<ChartItem>)> {
        let lines: Vec<&str> = input
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .collect();
        if lines.is_empty() {
            return None;
        }

        let mut title: Option<String> = None;
        let mut items = Vec::new();

        for (line_idx, raw_line) in lines.iter().enumerate() {
            // Skip Markdown table separator rows like `|---|---|` or `| :--- | ---: |`
            let trimmed_pipes = raw_line.trim_matches('|').trim();
            if !trimmed_pipes.is_empty()
                && trimmed_pipes
                    .chars()
                    .all(|c| matches!(c, '-' | ':' | '|' | ' ' | '\t'))
            {
                continue;
            }

            let cells = split_tabular_row(raw_line);
            if cells.len() < 2 {
                continue;
            }

            let label_cell = cells[0].trim().trim_matches('"').trim_matches('\'').trim();
            let val_cell = cells[1].trim().trim_matches('"').trim_matches('\'').trim();

            if let Some(val) = parse_numeric_cell(val_cell) {
                let label = if label_cell.is_empty() {
                    format!("Item {}", items.len() + 1)
                } else {
                    label_cell.to_string()
                };
                items.push(ChartItem::new(label, val));
            } else if line_idx == 0 && items.is_empty() {
                // First row is a header row (e.g. "Quarter, Revenue (k)")
                if !val_cell.is_empty()
                    && !val_cell.eq_ignore_ascii_case("value")
                    && !val_cell.eq_ignore_ascii_case("values")
                {
                    title = Some(val_cell.to_string());
                }
            }
        }

        if items.is_empty() {
            None
        } else {
            Some((title, items))
        }
    }

    /// Serialize the current items into clean CSV text for editing or copying.
    pub fn to_csv_string(&self) -> String {
        let mut out = String::new();
        if !self.title.trim().is_empty() {
            out.push_str(&format!("Label,{}\n", self.title.trim()));
        }
        for item in &self.items {
            out.push_str(&format!("{},{}\n", item.label, item.value));
        }
        out
    }
}

fn split_tabular_row(line: &str) -> Vec<&str> {
    if line.contains('|') {
        let trimmed = line.trim_matches('|');
        return trimmed.split('|').collect();
    }
    if line.contains('\t') {
        return line.split('\t').collect();
    }
    if line.contains(';') {
        return line.split(';').collect();
    }
    if line.contains(',') {
        return line.split(',').collect();
    }
    if line.contains(':') {
        return line.splitn(2, ':').collect();
    }
    Vec::new()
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
