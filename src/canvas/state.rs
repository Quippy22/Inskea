use crate::canvas::settings::CanvasSettings;
use crate::canvas::smart_guides::{GuideBox, SmartGuideState};
use crate::model::interaction::GuideFrame;
use crate::model::resize::ResizeHandle;
use crate::model::{
    ChartStyle, ConnectionEnd, ConnectorVariant, Element, ElementId, ElementStyle, FrameStyle,
    GroupId, LineStyle, Point, Rect, Scene,
};
use crate::ui::dock::Tool;
use leptos::*;
use std::rc::Rc;

/// Interaction mode of the canvas.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CanvasMode {
    /// Select, move, resize, and edit existing elements.
    Select,
    /// Pan the viewport by dragging.
    Pan,
    /// Draw a new element based on the active tool.
    Draw,
    /// Erase elements by clicking or dragging over them.
    Erase,
}

/// Which canvas operation is currently being dragged.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum DragOperation {
    /// Resize corner or edge handle on the bounding box.
    Resize(ResizeHandle),
    /// Move via the centre crosshair.
    Move,
    /// Rotate via the top handle.
    Rotate,
    /// Dragging an existing path point at this index.
    PathPoint(usize),
    /// Grabbed the ghost handle between points[i] and points[i+1].
    /// Resolved to PathPoint once the drag exceeds MIN_DRAG_DIST.
    PathMidpoint(usize),
    /// Dragging a curved connector's bow handle.
    CurveBend,
    /// Dragging one of an elbow connector's section midpoints.
    ElbowSection(usize),
    /// Dragging a chart data item's interactive value handle (bar top, line node, donut slice).
    ChartValue(usize),
}

/// A collection snippet requested for interactive placement.
#[derive(Clone, Debug, PartialEq)]
pub struct PendingPlacement {
    pub ids: Vec<ElementId>,
    pub origin: Point,
}

/// Drag-related state (resize, move, rotate, path-point drag).
#[derive(Clone, Copy)]
pub struct DragState {
    pub moving_anchor: RwSignal<Option<Point>>,
    pub drag_action: RwSignal<Option<DragOperation>>,
    pub drag_bounds: RwSignal<Option<Rect>>,
    pub drag_angle: RwSignal<Option<f64>>,
    pub last_world: RwSignal<Option<Point>>,
    pub drag_originals: RwSignal<Vec<Element>>,
    /// Offset already applied to the selection by the current move drag. Each
    /// pointer frame applies only the difference, so moving a large freehand
    /// stroke never clones or rewrites its points from the originals.
    pub move_applied: RwSignal<Point>,
    pub overlay_freeze: RwSignal<Option<Rect>>,
    pub rotation_delta: RwSignal<f64>,
    pub hovered_handle: RwSignal<Option<DragOperation>>,
    pub smart_guides: RwSignal<SmartGuideState>,
    /// Frames of every element outside the drag, captured when a move starts.
    /// The scene cannot change underneath a drag, so each pointer update reads
    /// this list instead of rescanning and re-measuring the whole scene.
    pub smart_guide_targets: RwSignal<Vec<GuideBox>>,
    /// The moving selection's frame at the same moment, so guides meet a
    /// rotated element — or a circle's outline — rather than the corners of
    /// its envelope.
    pub smart_guide_frame: RwSignal<Option<GuideFrame>>,
    /// Set when a Shift press grabbed an already selected element: unless the
    /// press turns into a real drag, pointer-up applies the toggle instead.
    pub pending_shift_toggle: RwSignal<Option<Vec<ElementId>>>,
    /// Set when an Alt+drag quick-cloned the selection: stores `(cloned_ids, original_ids)`
    /// so sub-threshold clicks or Escape cleanly remove the clones.
    pub quick_clone_ids: RwSignal<Option<(Vec<ElementId>, Vec<ElementId>)>>,
}

impl DragState {
    pub fn new() -> Self {
        Self {
            moving_anchor: create_rw_signal(None),
            drag_action: create_rw_signal(None),
            drag_bounds: create_rw_signal(None),
            drag_angle: create_rw_signal(None),
            last_world: create_rw_signal(None),
            drag_originals: create_rw_signal(Vec::new()),
            move_applied: create_rw_signal(Point::default()),
            overlay_freeze: create_rw_signal(None),
            rotation_delta: create_rw_signal(0.0),
            hovered_handle: create_rw_signal(None),
            smart_guides: create_rw_signal(SmartGuideState::default()),
            smart_guide_targets: create_rw_signal(Vec::new()),
            smart_guide_frame: create_rw_signal(None),
            pending_shift_toggle: create_rw_signal(None),
            quick_clone_ids: create_rw_signal(None),
        }
    }
}

/// Text-editing state.
#[derive(Clone, Copy)]
pub struct TextEditState {
    pub editing_id: RwSignal<Option<ElementId>>,
    pub editing_embedded: RwSignal<bool>,
    pub editing_new: RwSignal<bool>,
    pub edit_text: RwSignal<String>,
    pub textarea_ref: NodeRef<leptos::html::Textarea>,
}

impl TextEditState {
    pub fn new() -> Self {
        Self {
            editing_id: create_rw_signal(None),
            editing_embedded: create_rw_signal(false),
            editing_new: create_rw_signal(false),
            edit_text: create_rw_signal(String::new()),
            textarea_ref: create_node_ref(),
        }
    }

    /// Open the inline text editor for `id` with its initial `text`.
    pub fn begin(&self, id: ElementId, embedded: bool, is_new: bool, text: String) {
        let this = *self;
        batch(move || {
            this.editing_embedded.set(embedded);
            this.editing_new.set(is_new);
            this.edit_text.set(text);
            this.editing_id.set(Some(id));
        });
    }
}

pub type CropExportCallback = Rc<dyn Fn(Rect)>;

/// Tracks an in-progress draw operation.
#[derive(Clone)]
pub struct DrawingState {
    /// World-space point where the drag started.
    pub anchor: (f64, f64),
    /// Which tool is being used.
    pub tool: Tool,
    /// The element already placed in the scene by this draw, if any
    /// (only Freehand creates its element on pointer-down).
    pub element_id: Option<ElementId>,
    /// Connection point the drag started on, if it snapped to a shape.
    pub start_binding: Option<ConnectionEnd>,
}

/// All interior mutable state owned by the canvas component.
#[derive(Clone, Copy)]
pub struct CanvasState {
    pub screen_size: RwSignal<Point>,
    pub svg_ref: NodeRef<leptos::svg::Svg>,
    pub drawing: RwSignal<Option<DrawingState>>,
    pub shift_pressed: RwSignal<bool>,
    pub alt_pressed: RwSignal<bool>,
    pub pan_anchor: RwSignal<Option<(f64, f64)>>,
    /// True while the middle mouse button holds a temporary pan. The action in
    /// progress (draw, move, resize, …) is left intact and resumes on release.
    pub temporary_pan: RwSignal<bool>,
    pub select_anchor: RwSignal<Option<Point>>,
    pub erasing: RwSignal<bool>,
    pub selected_ids: RwSignal<Vec<ElementId>>,
    /// The group currently being edited member-by-member, if any.
    pub group_editing: RwSignal<Option<GroupId>>,
    pub cursor_style: RwSignal<String>,
    pub drag: DragState,
    pub text_edit: TextEditState,
    /// Chart currently open in the floating mini-sheet data editor.
    pub chart_editing_id: RwSignal<Option<ElementId>>,
    pub active_touches: RwSignal<Vec<(i32, Point)>>,
    pub touch_pinching: RwSignal<bool>,
    pub last_touch_pinch: RwSignal<Option<(f64, Point)>>,
    /// Timestamp (ms) and world position of the previous pointer-down, used for software double-click detection.
    pub last_pointer_down: RwSignal<Option<(f64, Point)>>,
    /// True while an added collection snippet is floating on the cursor, waiting for click-to-place.
    pub is_placing: RwSignal<bool>,
}

impl CanvasState {
    pub fn new(
        selected_ids: RwSignal<Vec<ElementId>>,
        chart_editing_id: RwSignal<Option<ElementId>>,
    ) -> Self {
        Self {
            screen_size: create_rw_signal(Point::new(0.0, 0.0)),
            svg_ref: create_node_ref(),
            drawing: create_rw_signal(None),
            shift_pressed: create_rw_signal(false),
            alt_pressed: create_rw_signal(false),
            pan_anchor: create_rw_signal(None),
            temporary_pan: create_rw_signal(false),
            select_anchor: create_rw_signal(None),
            erasing: create_rw_signal(false),
            selected_ids,
            group_editing: create_rw_signal(None),
            cursor_style: create_rw_signal("default".to_string()),
            drag: DragState::new(),
            text_edit: TextEditState::new(),
            chart_editing_id,
            active_touches: create_rw_signal(Vec::new()),
            touch_pinching: create_rw_signal(false),
            last_touch_pinch: create_rw_signal(None),
            last_pointer_down: create_rw_signal(None),
            is_placing: create_rw_signal(false),
        }
    }
}

/// Reactive default styling signals applied to newly drawn shapes and used as
/// the styling panel's fallback when nothing is selected.
#[derive(Clone, Copy)]
pub struct DefaultStyles {
    pub element: RwSignal<ElementStyle>,
    pub line: RwSignal<LineStyle>,
    pub connector_variant: RwSignal<ConnectorVariant>,
    pub chart: RwSignal<ChartStyle>,
    pub frame: RwSignal<FrameStyle>,
}

impl DefaultStyles {
    /// Allocate a fresh set of default style signals with `stroke_color`.
    pub fn with_stroke(stroke_color: crate::model::Color) -> Self {
        Self {
            element: create_rw_signal(ElementStyle {
                stroke_color,
                ..Default::default()
            }),
            line: create_rw_signal(LineStyle::default()),
            connector_variant: create_rw_signal(ConnectorVariant::default()),
            chart: create_rw_signal(ChartStyle::default()),
            frame: create_rw_signal(FrameStyle::default()),
        }
    }

    /// Allocate a fresh set of default style signals with standard defaults.
    #[cfg(test)]
    pub fn new() -> Self {
        Self::with_stroke(crate::model::Color::default())
    }

    /// Subscribe the current reactive scope to all five default style signals
    /// without cloning their contents.
    pub fn track(&self) {
        self.element.with(|_| ());
        self.line.with(|_| ());
        self.connector_variant.with(|_| ());
        self.chart.with(|_| ());
        self.frame.with(|_| ());
    }
}

/// Props passed into the Canvas component, bundled for easy forwarding to handlers.
#[derive(Clone)]
pub struct CanvasInputs {
    pub selected_ids: RwSignal<Vec<ElementId>>,
    pub cursor_screen: RwSignal<(f64, f64)>,
    pub cursor_world: RwSignal<Point>,
    pub viewport: RwSignal<super::viewport::Viewport>,
    pub selected_tool: RwSignal<Tool>,
    pub canvas_mode: RwSignal<CanvasMode>,
    pub scene: RwSignal<Scene>,
    pub settings: RwSignal<CanvasSettings>,
    /// Suppresses the canvas centre marker while the opening screen is shown.
    pub hide_center: RwSignal<bool>,
    pub push_snapshot: Rc<dyn Fn()>,
    /// Seals the current undo entry. Used when an interaction ends or is
    /// aborted, so a no-op interaction leaves no entry.
    pub discard_snapshot: Rc<dyn Fn()>,
    pub export_crop_active: RwSignal<bool>,
    pub on_crop_export: RwSignal<Option<CropExportCallback>>,
    pub defaults: DefaultStyles,
    pub chart_editing_id: RwSignal<Option<ElementId>>,
    pub modal_open: Signal<bool>,
    /// Open the selection menu at these client coordinates after a shape was
    /// right-clicked and selected.
    pub on_context_menu: Rc<dyn Fn(f64, f64)>,
    /// A collection snippet requested for interactive placement.
    pub pending_placement: RwSignal<Option<PendingPlacement>>,
}

// ── Helper functions used by pointer event handlers ──────────────────────

pub fn hit_and_erase(point: Point, scene: RwSignal<Scene>) {
    let id = scene.with_untracked(|s| {
        s.hit_test_topmost_unlocked(point, crate::model::interaction::HIT_MARGIN)
    });
    if let Some(id) = id {
        scene.update(|s| s.remove_by_id(id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::elements::rect::Rectangle;
    use crate::model::elements::Bounds;
    use crate::model::interaction::{combined_bounds, hit_test_topmost};
    use crate::model::ElementData;

    fn rectangle(id: ElementId, x: f64, y: f64, w: f64, h: f64) -> Element {
        let mut data = ElementData {
            id,
            world_point: Point::new(x, y),
            width: w,
            height: h,
            ..ElementData::new(id)
        };
        data.style.fill_color = Some(crate::model::Color::new(crate::model::Color::WHITE));
        Element::Rectangle(Rectangle { data })
    }

    #[test]
    fn combined_bounds_only_includes_selected_elements() {
        let elements = vec![
            rectangle(1, 10.0, 20.0, 30.0, 40.0),
            rectangle(2, 100.0, 200.0, 10.0, 15.0),
        ];

        assert_eq!(
            combined_bounds(&[1], &elements),
            Some(Rect::new(10.0, 20.0, 30.0, 40.0))
        );
        assert_eq!(
            combined_bounds(&[1, 2], &elements),
            Some(Rect::new(10.0, 20.0, 100.0, 195.0))
        );
    }

    #[test]
    fn hit_testing_prefers_the_frontmost_element() {
        let elements = vec![
            rectangle(1, 0.0, 0.0, 100.0, 100.0),
            rectangle(2, 20.0, 20.0, 100.0, 100.0),
        ];

        assert_eq!(
            hit_test_topmost(
                Point::new(50.0, 50.0),
                &elements,
                crate::model::interaction::HIT_MARGIN,
            ),
            Some(2)
        );
        assert_eq!(
            hit_test_topmost(
                Point::new(5.0, 5.0),
                &elements,
                crate::model::interaction::HIT_MARGIN,
            ),
            Some(1)
        );
    }

    #[test]
    fn marquee_containment_uses_the_whole_element_bounds() {
        let element = rectangle(1, 10.0, 20.0, 30.0, 40.0);
        assert!(Rect::new(0.0, 0.0, 100.0, 100.0).contains_rect(&element.bounds()));
        assert!(!Rect::new(10.0, 20.0, 29.0, 40.0).contains_rect(&element.bounds()));
    }
}
