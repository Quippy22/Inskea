use super::px_to_pt;
use crate::model::Rect;
use std::io::Write;

enum PathToken {
    Cmd(char),
    Num(f64),
}

fn tokenize_svg_path(d: &str) -> Vec<PathToken> {
    let mut tokens = Vec::new();
    let bytes = d.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_whitespace() || b == b',' {
            i += 1;
            continue;
        }
        if b.is_ascii_alphabetic() {
            tokens.push(PathToken::Cmd(b as char));
            i += 1;
            continue;
        }
        if !(b.is_ascii_digit() || b == b'.' || b == b'+' || b == b'-') {
            // Skip unexpected / non-ASCII bytes to guarantee forward progress.
            i += 1;
            continue;
        }

        let start = i;
        if bytes[i] == b'-' || bytes[i] == b'+' {
            i += 1;
        }
        let mut seen_dot = false;
        let mut has_digits = false;
        while i < bytes.len() {
            let c = bytes[i];
            if c.is_ascii_digit() {
                has_digits = true;
                i += 1;
            } else if c == b'.' && !seen_dot {
                seen_dot = true;
                i += 1;
            } else {
                break;
            }
        }
        if has_digits && i < bytes.len() && (bytes[i] == b'e' || bytes[i] == b'E') {
            let mut exp_i = i + 1;
            if exp_i < bytes.len() && (bytes[exp_i] == b'+' || bytes[exp_i] == b'-') {
                exp_i += 1;
            }
            let exp_digits_start = exp_i;
            while exp_i < bytes.len() && bytes[exp_i].is_ascii_digit() {
                exp_i += 1;
            }
            if exp_i > exp_digits_start {
                i = exp_i;
            }
        }
        if i == start {
            i += 1;
            continue;
        }
        if let Ok(val) = std::str::from_utf8(&bytes[start..i])
            .unwrap_or("")
            .parse::<f64>()
        {
            if val.is_finite() {
                tokens.push(PathToken::Num(val));
            }
        }
    }
    tokens
}

fn take_nums<const N: usize>(tokens: &[PathToken], i: &mut usize) -> Option<[f64; N]> {
    if *i + N > tokens.len() {
        return None;
    }
    let mut vals = [0.0; N];
    for (k, slot) in vals.iter_mut().enumerate() {
        match tokens[*i + k] {
            PathToken::Num(v) => *slot = v,
            PathToken::Cmd(_) => return None,
        }
    }
    *i += N;
    Some(vals)
}

pub(super) fn render_svg_path(d: &str, view: Rect, out: &mut Vec<u8>) {
    let tokens = tokenize_svg_path(d);
    let map_x = |x: f64| -> f64 { px_to_pt(x - view.x) };
    let map_y = |y: f64| -> f64 { px_to_pt(view.h - (y - view.y)) };

    let mut cur_x = 0.0;
    let mut cur_y = 0.0;
    let mut start_x = 0.0;
    let mut start_y = 0.0;

    let mut i = 0;
    let mut current_cmd = ' ';

    while i < tokens.len() {
        let mut explicit_cmd = false;
        match tokens[i] {
            PathToken::Cmd(c) => {
                current_cmd = c;
                explicit_cmd = true;
                i += 1;
            }
            PathToken::Num(_) => {
                // If numbers follow, repeat the previous command (except M/m become L/l)
                if current_cmd == 'M' {
                    current_cmd = 'L';
                } else if current_cmd == 'm' {
                    current_cmd = 'l';
                }
            }
        }

        let start_i = i;
        match current_cmd {
            'M' => {
                if let Some([x, y]) = take_nums(&tokens, &mut i) {
                    let _ = write!(out, "{:.2} {:.2} m\n", map_x(x), map_y(y));
                    cur_x = x;
                    cur_y = y;
                    start_x = x;
                    start_y = y;
                }
            }
            'm' => {
                if let Some([dx, dy]) = take_nums(&tokens, &mut i) {
                    cur_x += dx;
                    cur_y += dy;
                    let _ = write!(out, "{:.2} {:.2} m\n", map_x(cur_x), map_y(cur_y));
                    start_x = cur_x;
                    start_y = cur_y;
                }
            }
            'L' => {
                if let Some([x, y]) = take_nums(&tokens, &mut i) {
                    let _ = write!(out, "{:.2} {:.2} l\n", map_x(x), map_y(y));
                    cur_x = x;
                    cur_y = y;
                }
            }
            'l' => {
                if let Some([dx, dy]) = take_nums(&tokens, &mut i) {
                    cur_x += dx;
                    cur_y += dy;
                    let _ = write!(out, "{:.2} {:.2} l\n", map_x(cur_x), map_y(cur_y));
                }
            }
            'H' => {
                if let Some([x]) = take_nums(&tokens, &mut i) {
                    cur_x = x;
                    let _ = write!(out, "{:.2} {:.2} l\n", map_x(cur_x), map_y(cur_y));
                }
            }
            'h' => {
                if let Some([dx]) = take_nums(&tokens, &mut i) {
                    cur_x += dx;
                    let _ = write!(out, "{:.2} {:.2} l\n", map_x(cur_x), map_y(cur_y));
                }
            }
            'V' => {
                if let Some([y]) = take_nums(&tokens, &mut i) {
                    cur_y = y;
                    let _ = write!(out, "{:.2} {:.2} l\n", map_x(cur_x), map_y(cur_y));
                }
            }
            'v' => {
                if let Some([dy]) = take_nums(&tokens, &mut i) {
                    cur_y += dy;
                    let _ = write!(out, "{:.2} {:.2} l\n", map_x(cur_x), map_y(cur_y));
                }
            }
            'C' => {
                if let Some([x1, y1, x2, y2, x, y]) = take_nums(&tokens, &mut i) {
                    let _ = write!(
                        out,
                        "{:.2} {:.2} {:.2} {:.2} {:.2} {:.2} c\n",
                        map_x(x1),
                        map_y(y1),
                        map_x(x2),
                        map_y(y2),
                        map_x(x),
                        map_y(y)
                    );
                    cur_x = x;
                    cur_y = y;
                }
            }
            'c' => {
                if let Some([dx1, dy1, dx2, dy2, dx, dy]) = take_nums(&tokens, &mut i) {
                    let x1 = cur_x + dx1;
                    let y1 = cur_y + dy1;
                    let x2 = cur_x + dx2;
                    let y2 = cur_y + dy2;
                    let x = cur_x + dx;
                    let y = cur_y + dy;
                    let _ = write!(
                        out,
                        "{:.2} {:.2} {:.2} {:.2} {:.2} {:.2} c\n",
                        map_x(x1),
                        map_y(y1),
                        map_x(x2),
                        map_y(y2),
                        map_x(x),
                        map_y(y)
                    );
                    cur_x = x;
                    cur_y = y;
                }
            }
            'Q' => {
                if let Some([x1, y1, x, y]) = take_nums(&tokens, &mut i) {
                    let c1_x = cur_x + (2.0 / 3.0) * (x1 - cur_x);
                    let c1_y = cur_y + (2.0 / 3.0) * (y1 - cur_y);
                    let c2_x = x + (2.0 / 3.0) * (x1 - x);
                    let c2_y = y + (2.0 / 3.0) * (y1 - y);
                    let _ = write!(
                        out,
                        "{:.2} {:.2} {:.2} {:.2} {:.2} {:.2} c\n",
                        map_x(c1_x),
                        map_y(c1_y),
                        map_x(c2_x),
                        map_y(c2_y),
                        map_x(x),
                        map_y(y)
                    );
                    cur_x = x;
                    cur_y = y;
                }
            }
            'q' => {
                if let Some([dx1, dy1, dx, dy]) = take_nums(&tokens, &mut i) {
                    let x1 = cur_x + dx1;
                    let y1 = cur_y + dy1;
                    let x = cur_x + dx;
                    let y = cur_y + dy;
                    let c1_x = cur_x + (2.0 / 3.0) * (x1 - cur_x);
                    let c1_y = cur_y + (2.0 / 3.0) * (y1 - cur_y);
                    let c2_x = x + (2.0 / 3.0) * (x1 - x);
                    let c2_y = y + (2.0 / 3.0) * (y1 - y);
                    let _ = write!(
                        out,
                        "{:.2} {:.2} {:.2} {:.2} {:.2} {:.2} c\n",
                        map_x(c1_x),
                        map_y(c1_y),
                        map_x(c2_x),
                        map_y(c2_y),
                        map_x(x),
                        map_y(y)
                    );
                    cur_x = x;
                    cur_y = y;
                }
            }
            'A' | 'a' => {
                if let Some([rx, ry, _rot, large, sweep, mut end_x, mut end_y]) =
                    take_nums(&tokens, &mut i)
                {
                    if current_cmd == 'a' {
                        end_x += cur_x;
                        end_y += cur_y;
                    }
                    let r = (rx.abs() + ry.abs()) / 2.0;
                    let dx = end_x - cur_x;
                    let dy = end_y - cur_y;
                    let d = dx.hypot(dy);
                    if d > 1e-4 && r >= d / 2.0 {
                        let h = (r * r - (d / 2.0) * (d / 2.0)).max(0.0).sqrt();
                        let perp_x = -dy / d;
                        let perp_y = dx / d;
                        let sign = if (large > 0.5) == (sweep > 0.5) {
                            -1.0
                        } else {
                            1.0
                        };
                        let cx = (cur_x + end_x) / 2.0 + sign * h * perp_x;
                        let cy = (cur_y + end_y) / 2.0 + sign * h * perp_y;
                        let mut a1 = (cur_y - cy).atan2(cur_x - cx);
                        let mut a2 = (end_y - cy).atan2(end_x - cx);
                        if sweep > 0.5 && a2 < a1 {
                            a2 += std::f64::consts::TAU;
                        } else if sweep <= 0.5 && a1 < a2 {
                            a1 += std::f64::consts::TAU;
                        }
                        let sweep_angle = a2 - a1;
                        let segs = ((sweep_angle.abs() / (std::f64::consts::FRAC_PI_2)).ceil()
                            as usize)
                            .max(1);
                        let dt = sweep_angle / segs as f64;
                        for s in 0..segs {
                            let t1 = a1 + s as f64 * dt;
                            let t2 = t1 + dt;
                            let alpha = (4.0 / 3.0) * ((t2 - t1) / 4.0).tan();
                            let (sin1, cos1) = t1.sin_cos();
                            let (sin2, cos2) = t2.sin_cos();
                            let p1x = cx + r * cos1;
                            let p1y = cy + r * sin1;
                            let p2x = cx + r * cos2;
                            let p2y = cy + r * sin2;
                            let c1x = p1x - alpha * r * sin1;
                            let c1y = p1y + alpha * r * cos1;
                            let c2x = p2x + alpha * r * sin2;
                            let c2y = p2y - alpha * r * cos2;
                            let _ = write!(
                                out,
                                "{:.2} {:.2} {:.2} {:.2} {:.2} {:.2} c\n",
                                map_x(c1x),
                                map_y(c1y),
                                map_x(c2x),
                                map_y(c2y),
                                map_x(p2x),
                                map_y(p2y)
                            );
                        }
                    } else {
                        let _ = write!(out, "{:.2} {:.2} l\n", map_x(end_x), map_y(end_y));
                    }
                    cur_x = end_x;
                    cur_y = end_y;
                }
            }
            'Z' | 'z' => {
                if explicit_cmd {
                    let _ = write!(out, "h\n");
                    cur_x = start_x;
                    cur_y = start_y;
                }
                current_cmd = ' ';
            }
            _ => {}
        }

        // Guarantee forward progress on malformed, unknown, or truncated argument lists:
        // skip stray/incomplete numbers while preserving any subsequent command token.
        if i == start_i {
            while i < tokens.len() && matches!(tokens[i], PathToken::Num(_)) {
                i += 1;
            }
        }
    }
}
