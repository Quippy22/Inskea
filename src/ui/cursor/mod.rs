mod svgs;

use crate::canvas::settings::Theme;
use crate::canvas::{CanvasMode, DragOperation};
use crate::ui::dock::Tool;

fn to_cursor(svg: &str, x: u32, y: u32, fallback: &str, stroke: &str) -> String {
    let svg = svg.replace(['\n', '\r'], "").replace("white", stroke);
    format!(
        r#"url("data:image/svg+xml,{}") {} {}, {}"#,
        svg, x, y, fallback
    )
}

fn handle_cursor(handle: DragOperation, active: bool) -> &'static str {
    match handle {
        DragOperation::Resize(rh) => rh.css_cursor(),
        DragOperation::Move => "move",
        DragOperation::Rotate => {
            if active {
                "grabbing"
            } else {
                "grab"
            }
        }
        DragOperation::PathPoint(_)
        | DragOperation::PathMidpoint(_)
        | DragOperation::CurveBend
        | DragOperation::ElbowSection(_) => "pointer",
        DragOperation::ChartValue(_) => "ns-resize",
    }
}

pub fn cursor_style(
    mode: CanvasMode,
    tool: Tool,
    drag_action: Option<DragOperation>,
    pan_dragging: bool,
    crop_active: bool,
    hovered_handle: Option<DragOperation>,
    theme: Theme,
) -> String {
    let stroke = theme.cursor();

    if pan_dragging {
        return "grabbing".to_string();
    }

    if crop_active {
        return to_cursor(svgs::CROSSHAIR, 16, 16, "crosshair", stroke);
    }

    match mode {
        CanvasMode::Erase => to_cursor(svgs::ERASER_CURSOR, 4, 18, "default", stroke),
        CanvasMode::Select => {
            if let Some(handle) = drag_action {
                handle_cursor(handle, true).to_string()
            } else if let Some(handle) = hovered_handle {
                handle_cursor(handle, false).to_string()
            } else {
                "default".to_string()
            }
        }
        CanvasMode::Pan => "grab".to_string(),
        CanvasMode::Draw => draw_cursor(tool, stroke),
    }
}

fn draw_cursor(tool: Tool, stroke: &str) -> String {
    match tool {
        Tool::Rectangle | Tool::Ellipse | Tool::Line | Tool::Arrow | Tool::Chart | Tool::Frame => {
            to_cursor(svgs::CROSSHAIR, 16, 16, "crosshair", stroke)
        }
        Tool::Text => to_cursor(svgs::TEXT_CURSOR, 16, 22, "text", stroke),
        Tool::Freehand => to_cursor(svgs::FREEHAND_CURSOR, 7, 24, "crosshair", stroke),
    }
}
