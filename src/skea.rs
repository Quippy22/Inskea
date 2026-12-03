use serde::{Deserialize, Serialize};

use crate::model::Scene;

/// A `.skea` file is the `Scene` struct plus a version header. Files written by
/// any supported format load through [`migrate`]; formats older than
/// [`MIN_FORMAT_VERSION`] are rejected with a version error.
///
/// Version 7 added embedded images; version 8 added connectors; version 9
/// added adjustable connector routes; version 10 added hand-shaped elbow
/// bends; version 11 added text labels attached to elements; version 12 added
/// document-local catalogue snippets; version 13 added rotated elbow
/// orientation.
pub const FORMAT_VERSION: u32 = 13;

/// Oldest format this build still reads.
const MIN_FORMAT_VERSION: u32 = 6;

#[derive(Serialize)]
struct SkeaFileRef<'a> {
    format_version: u32,
    scene: &'a Scene,
}

#[derive(Deserialize)]
struct SkeaFile {
    #[allow(dead_code)]
    format_version: u32,
    scene: Scene,
}

#[derive(Deserialize)]
struct VersionProbe {
    #[serde(default)]
    format_version: u32,
}

pub fn save_to_string(scene: &Scene) -> Result<String, String> {
    let file = SkeaFileRef {
        format_version: FORMAT_VERSION,
        scene,
    };
    serde_json::to_string_pretty(&file).map_err(|e| format!("failed to serialize the drawing: {e}"))
}

pub fn load_from_str(input: &str) -> Result<Scene, String> {
    let probe: VersionProbe =
        serde_json::from_str(input).map_err(|e| format!("failed to parse .skea file: {e}"))?;
    let version = probe.format_version;

    if !(MIN_FORMAT_VERSION..=FORMAT_VERSION).contains(&version) {
        return Err(format!(
            "unsupported format version: {version} (expected {MIN_FORMAT_VERSION} to {FORMAT_VERSION})"
        ));
    }

    let file: SkeaFile =
        serde_json::from_str(input).map_err(|e| format!("failed to parse .skea file: {e}"))?;
    let mut scene = file.scene;
    scene.normalize_groups();
    migrate(&mut scene, version);
    scene.clear_pending();
    #[cfg(target_arch = "wasm32")]
    prewarm_images(&scene);
    Ok(scene)
}

#[cfg(target_arch = "wasm32")]
fn prewarm_images(scene: &Scene) {
    scene.for_each_element(|el| {
        if let crate::model::Element::Image(img) = el {
            crate::model::elements::image::display_href(&img.src);
        }
    });
}

/// Bring a scene written by an older supported build up to the current layout.
///
/// Connector endpoints are already re-pinned by `Scene::from_file` during
/// deserialization; keep this hook for future schema migrations.
fn migrate(_scene: &mut Scene, from_version: u32) {
    debug_assert!(from_version <= FORMAT_VERSION);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::elements::path::CurveMode;
    use crate::model::elements::text::WrappedText;
    use crate::model::{
        Color, Element, ElementData, Ellipse, Freehand, Line, LineStyle, Point, Rectangle, Text,
        TextAlign,
    };

    fn make_scene() -> Scene {
        let mut s = Scene::new();
        let mut rd = ElementData::new(0);
        rd.world_point.set(10.0, 20.0);
        rd.width = 100.0;
        rd.height = 50.0;
        rd.style.stroke_color = Color::new(Color::BLUE);
        rd.style.fill_color = Some(Color::new(Color::YELLOW));
        s.add_element(Element::Rectangle(Rectangle { data: rd }));

        let mut ed = ElementData::new(0);
        ed.world_point.set(5.0, 5.0);
        ed.width = 60.0;
        ed.height = 60.0;
        ed.style.stroke_color = Color::new(Color::RED);
        s.add_element(Element::Ellipse(Ellipse { data: ed }));

        let mut ld = ElementData::new(0);
        ld.style.stroke_color = Color::new(Color::GREEN);
        ld.style.stroke_width = 3.0;
        s.add_element(Element::Line(Line {
            data: ld,
            points: vec![Point { x: 0.0, y: 0.0 }, Point { x: 100.0, y: 100.0 }].into_boxed_slice(),
            line_style: LineStyle {
                curve_mode: CurveMode::Straight,
                has_start_arrowhead: false,
                has_end_arrowhead: false,
            },
        }));

        let mut ad = ElementData::new(0);
        ad.style.stroke_color = Color::new(Color::RED);
        s.add_element(Element::Line(Line {
            data: ad,
            points: vec![Point { x: 10.0, y: 10.0 }, Point { x: 200.0, y: 50.0 }]
                .into_boxed_slice(),
            line_style: LineStyle {
                curve_mode: CurveMode::Straight,
                has_start_arrowhead: false,
                has_end_arrowhead: true,
            },
        }));

        let mut td = ElementData::new(0);
        td.world_point.set(30.0, 40.0);
        td.style.fill_color = Some(Color::new(Color::WHITE));
        s.add_element(Element::Text(Text {
            data: td,
            wrapped: WrappedText::new("hello world"),
            align: crate::model::TextAlign::Left,
        }));

        let mut fd = ElementData::new(0);
        fd.style.stroke_color = Color::new(Color::GREEN);
        fd.style.stroke_width = 1.5;
        s.add_element(Element::Freehand(Freehand {
            data: fd,
            points: vec![
                Point { x: 1.0, y: 2.0 },
                Point { x: 3.0, y: 4.0 },
                Point { x: 5.0, y: 6.0 },
            ],
        }));

        s
    }

    #[test]
    fn round_trip_all_types() {
        let scene = make_scene();
        let saved = save_to_string(&scene).unwrap();
        let loaded = load_from_str(&saved).unwrap();
        assert_eq!(scene, loaded);
    }

    #[test]
    fn round_trip_local_catalogue_snippets() {
        use crate::catalogue;

        let mut scene = Scene::new();
        scene.add_element(Element::Rectangle(Rectangle {
            data: ElementData::new(0),
        }));
        let pending = catalogue::capture_selection(&scene, &[1]).unwrap();
        scene.add_snippet(pending.into_snippet("one".into(), "One".into()));

        let saved = save_to_string(&scene).unwrap();
        let loaded = load_from_str(&saved).unwrap();
        assert_eq!(loaded.snippets(), scene.snippets());
        assert_eq!(save_to_string(&loaded).unwrap(), saved);
    }

    #[test]
    fn older_scenes_load_with_an_empty_catalogue() {
        let mut scene = Scene::new();
        scene.add_element(Element::Rectangle(Rectangle {
            data: ElementData::new(0),
        }));
        let mut raw: serde_json::Value =
            serde_json::from_str(&save_to_string(&scene).unwrap()).unwrap();
        raw["format_version"] = serde_json::json!(11);
        raw["scene"].as_object_mut().unwrap().remove("catalogue");

        let loaded = load_from_str(&serde_json::to_string(&raw).unwrap()).unwrap();
        assert!(loaded.snippets().is_empty());
    }

    #[test]
    fn round_trip_text_with_newlines() {
        let mut s = Scene::new();
        let mut td = ElementData::new(0);
        td.world_point.set(10.0, 10.0);
        td.style.fill_color = Some(Color::new(Color::WHITE));
        s.add_element(Element::Text(Text {
            data: td,
            wrapped: WrappedText::new("line one\nline two\nline three"),
            align: crate::model::TextAlign::Left,
        }));
        let saved = save_to_string(&s).unwrap();
        let loaded = load_from_str(&saved).unwrap();
        assert_eq!(s, loaded);
    }

    #[test]
    fn round_trip_image_data() {
        use crate::model::elements::image::Image;

        let mut scene = Scene::new();
        scene.add_element(Element::Image(Image::new(
            "data:image/svg+xml;base64,PHN2Zy8+".into(),
            120.0,
            80.0,
            Point::new(10.0, 10.0),
        )));
        let saved = save_to_string(&scene).unwrap();
        let loaded = load_from_str(&saved).unwrap();
        assert_eq!(scene, loaded);
    }

    #[test]
    fn round_trip_chart_data() {
        use crate::model::elements::chart::{Chart, ChartKind, ChartPalette};

        let mut scene = Scene::new();
        let mut chart = Chart::new_at(
            Point::new(200.0, 160.0),
            ChartKind::Donut,
            Color::new(Color::WHITE),
        );
        chart.title = "Revenue Share".to_string();
        chart.palette = ChartPalette::Sunset;
        scene.add_element(Element::Chart(chart));

        let saved = save_to_string(&scene).unwrap();
        let loaded = load_from_str(&saved).unwrap();
        assert_eq!(scene, loaded);
    }

    #[test]
    fn round_trip_frame_data() {
        use crate::model::elements::frame::{Frame, FrameOrientation, FramePreset};

        let mut scene = Scene::new();
        let mut f1 = Frame {
            data: ElementData::new(0),
            name: "Cover Page".to_string(),
            preset: FramePreset::A4,
            orientation: FrameOrientation::Landscape,
            frame_order: 1,
        };
        f1.apply_preset(FramePreset::A4, FrameOrientation::Landscape);
        scene.add_element(Element::Frame(f1));

        let mut f2 = Frame {
            data: ElementData::new(0),
            name: "Appendix".to_string(),
            preset: FramePreset::B4,
            orientation: FrameOrientation::Portrait,
            frame_order: 2,
        };
        f2.apply_preset(FramePreset::B4, FrameOrientation::Portrait);
        scene.add_element(Element::Frame(f2));

        let saved = save_to_string(&scene).unwrap();
        let loaded = load_from_str(&saved).unwrap();
        assert_eq!(scene, loaded);
        let ordered = loaded.frames_ordered();
        assert_eq!(ordered.len(), 2);
        assert_eq!(ordered[0].name, "Cover Page");
        assert_eq!(ordered[0].preset, FramePreset::A4);
        assert_eq!(ordered[0].orientation, FrameOrientation::Landscape);
        assert_eq!(ordered[1].name, "Appendix");
        assert_eq!(ordered[1].preset, FramePreset::B4);
    }

    #[test]
    fn round_trip_rotation_and_font_size() {
        let mut s = Scene::new();
        let mut rd = ElementData::new(0);
        rd.world_point.set(10.0, 10.0);
        rd.width = 100.0;
        rd.height = 50.0;
        rd.style.stroke_color = Color::new(Color::BLUE);
        rd.rotation = std::f64::consts::FRAC_PI_4; // ~45 degrees
        s.add_element(Element::Rectangle(Rectangle { data: rd }));

        let mut td = ElementData::new(0);
        td.world_point.set(50.0, 50.0);
        td.style.fill_color = Some(Color::new(Color::WHITE));
        td.style.font_size = 36.0;
        s.add_element(Element::Text(Text {
            data: td,
            wrapped: WrappedText::new("big text"),
            align: crate::model::TextAlign::Left,
        }));

        let saved = save_to_string(&s).unwrap();
        let loaded = load_from_str(&saved).unwrap();
        assert_eq!(s, loaded);
    }

    #[test]
    fn round_trip_text_alignment_and_old_scenes_default_to_left() {
        let mut center_scene = Scene::new();
        let mut td = ElementData::new(0);
        td.world_point.set(10.0, 10.0);
        td.style.fill_color = Some(Color::new(Color::WHITE));
        center_scene.add_element(Element::Text(Text {
            data: td,
            wrapped: WrappedText::new("aligned"),
            align: TextAlign::Center,
        }));
        let saved = save_to_string(&center_scene).unwrap();
        let loaded = load_from_str(&saved).unwrap();
        assert_eq!(center_scene, loaded);
        assert_eq!(save_to_string(&loaded).unwrap(), saved);

        // A scene saved before alignment existed has no `align` field and
        // loads with the Left default; re-saving restores the field.
        let mut left_scene = Scene::new();
        let ld = ElementData::new(0);
        left_scene.add_element(Element::Text(Text {
            data: ld,
            wrapped: WrappedText::new("aligned"),
            align: TextAlign::Left,
        }));
        let with_field = save_to_string(&left_scene).unwrap();
        let legacy = with_field.replace(r#","align":"left""#, "");
        let loaded = load_from_str(&legacy).unwrap();
        assert_eq!(left_scene, loaded);
        assert_eq!(save_to_string(&loaded).unwrap(), with_field);
        let elements = loaded.elements();
        let Some(Element::Text(t)) = elements.first() else {
            panic!("expected text element");
        };
        assert_eq!(t.align, TextAlign::Left);
    }

    #[test]
    fn legacy_groups_receive_ids_when_loaded() {
        let mut scene = Scene::new();
        for _ in 0..2 {
            scene.add_element(Element::Rectangle(Rectangle {
                data: ElementData::new(0),
            }));
        }
        scene.create_group(&[1, 2]);

        let mut raw: serde_json::Value =
            serde_json::from_str(&save_to_string(&scene).unwrap()).unwrap();
        raw.pointer_mut("/scene/groups/0")
            .and_then(serde_json::Value::as_object_mut)
            .unwrap()
            .remove("id");
        raw.pointer_mut("/scene")
            .and_then(serde_json::Value::as_object_mut)
            .unwrap()
            .remove("next_group_id");

        let loaded = load_from_str(&serde_json::to_string(&raw).unwrap()).unwrap();
        assert_eq!(loaded.groups[0].id, 1);
        assert_eq!(loaded.next_group_id, 2);
    }

    #[test]
    fn round_trip_connector_bindings_and_variants() {
        use crate::model::elements::connector::{connection_points, ConnectionEnd, Connector};
        use crate::model::elements::ConnectorVariant;

        let mut scene = Scene::new();
        let mut rd = ElementData::new(0);
        rd.world_point.set(0.0, 0.0);
        rd.width = 100.0;
        rd.height = 80.0;
        scene.add_element(Element::Rectangle(Rectangle { data: rd }));

        let mut ed = ElementData::new(0);
        ed.world_point.set(300.0, 0.0);
        ed.width = 120.0;
        ed.height = 100.0;
        scene.add_element(Element::Ellipse(Ellipse { data: ed }));

        let elements = scene.elements();
        let start = connection_points(&elements[0]).unwrap()[2];
        let end = connection_points(&elements[1]).unwrap()[6];

        let mut cd = ElementData::new(0);
        cd.style.stroke_color = Color::new(Color::GREEN);
        scene.add_element(Element::Connector(Connector {
            data: cd,
            points: vec![start, end].into_boxed_slice(),
            line_style: LineStyle {
                has_end_arrowhead: true,
                ..Default::default()
            },
            variant: ConnectorVariant::Curved,
            start_binding: Some(ConnectionEnd::new(1, 2)),
            end_binding: Some(ConnectionEnd::new(2, 6)),
            curve_bend: None,
            elbow_split: None,
            elbow_bends: Vec::new(),
            elbow_angle: 0.0,
        }));

        let saved = save_to_string(&scene).unwrap();
        let loaded = load_from_str(&saved).unwrap();
        assert_eq!(scene, loaded);
        assert_eq!(save_to_string(&loaded).unwrap(), saved);
    }

    #[test]
    fn round_trip_embedded_element_text() {
        use crate::model::EmbeddedText;

        let mut scene = Scene::new();
        let mut data = ElementData::new(0);
        data.width = 180.0;
        data.height = 90.0;
        let mut label = EmbeddedText::new(Color::new(Color::RED), 18.0, 180.0, 90.0);
        label.set_content("A bound label");
        data.embedded_text = Some(label);
        scene.add_element(Element::Rectangle(Rectangle { data }));

        let saved = save_to_string(&scene).unwrap();
        let loaded = load_from_str(&saved).unwrap();
        assert_eq!(scene, loaded);
        assert_eq!(save_to_string(&loaded).unwrap(), saved);
    }

    #[test]
    fn older_elements_load_without_embedded_text_fields() {
        let mut scene = Scene::new();
        scene.add_element(Element::Rectangle(Rectangle {
            data: ElementData::new(0),
        }));
        let mut raw: serde_json::Value =
            serde_json::from_str(&save_to_string(&scene).unwrap()).unwrap();
        raw["format_version"] = serde_json::json!(10);

        fn remove_embedded_text(value: &mut serde_json::Value) {
            match value {
                serde_json::Value::Object(object) => {
                    object.remove("embedded_text");
                    for value in object.values_mut() {
                        remove_embedded_text(value);
                    }
                }
                serde_json::Value::Array(array) => {
                    for value in array {
                        remove_embedded_text(value);
                    }
                }
                _ => {}
            }
        }
        remove_embedded_text(&mut raw);

        let loaded = load_from_str(&serde_json::to_string(&raw).unwrap()).unwrap();
        assert!(loaded
            .elements()
            .iter()
            .all(|element| element.data().embedded_text.is_none()));
    }

    #[test]
    fn round_trip_connector_route_tuning() {
        use crate::model::elements::connector::Connector;
        use crate::model::elements::ConnectorVariant;

        let mut scene = Scene::new();
        scene.add_element(Element::Connector(Connector {
            data: ElementData::new(0),
            points: vec![Point::new(0.0, 0.0), Point::new(100.0, 100.0)].into_boxed_slice(),
            line_style: LineStyle::default(),
            variant: ConnectorVariant::Curved,
            start_binding: None,
            end_binding: None,
            curve_bend: Some(-0.35),
            elbow_split: Some(0.3),
            elbow_bends: Vec::new(),
            elbow_angle: 0.0,
        }));

        let loaded = load_from_str(&save_to_string(&scene).unwrap()).unwrap();
        let Some(Element::Connector(connector)) = loaded.elements().first().cloned() else {
            panic!("expected connector");
        };
        assert_eq!(connector.curve_bend, Some(-0.35));
        assert_eq!(connector.elbow_split, Some(0.3));

        // v8 files predate the route-tuning fields; they must load centred
        // and self-bowing rather than being rejected.
        let mut raw: serde_json::Value =
            serde_json::from_str(&save_to_string(&scene).unwrap()).unwrap();
        raw["format_version"] = serde_json::json!(8);
        let element = raw["scene"]["elements"][0].as_object_mut().unwrap();
        element.remove("curve_bend");
        element.remove("elbow_split");
        element.remove("elbow_bends");

        let loaded = load_from_str(&serde_json::to_string(&raw).unwrap()).unwrap();
        let Some(Element::Connector(connector)) = loaded.elements().first().cloned() else {
            panic!("expected connector");
        };
        assert_eq!(connector.curve_bend, None);
        assert_eq!(connector.elbow_split, None);
        assert!(connector.elbow_bends.is_empty());
    }

    #[test]
    fn round_trip_hand_shaped_elbow() {
        use crate::model::elements::connector::Connector;
        use crate::model::elements::ConnectorVariant;

        let bends = vec![Point::new(0.25, 0.0), Point::new(0.25, 0.4)];
        let mut scene = Scene::new();
        scene.add_element(Element::Connector(Connector {
            data: ElementData::new(0),
            points: vec![Point::new(0.0, 0.0), Point::new(100.0, 100.0)].into_boxed_slice(),
            line_style: LineStyle::default(),
            variant: ConnectorVariant::Straight,
            start_binding: None,
            end_binding: None,
            curve_bend: None,
            elbow_split: None,
            elbow_bends: bends.clone(),
            elbow_angle: 0.0,
        }));

        let loaded = load_from_str(&save_to_string(&scene).unwrap()).unwrap();
        let Some(Element::Connector(connector)) = loaded.elements().first().cloned() else {
            panic!("expected connector");
        };
        assert_eq!(connector.elbow_bends, bends);

        // v9 files predate hand-shaped bends and must fall back to the
        // generated route.
        let mut raw: serde_json::Value =
            serde_json::from_str(&save_to_string(&scene).unwrap()).unwrap();
        raw["format_version"] = serde_json::json!(9);
        raw["scene"]["elements"][0]
            .as_object_mut()
            .unwrap()
            .remove("elbow_bends");
        let loaded = load_from_str(&serde_json::to_string(&raw).unwrap()).unwrap();
        let Some(Element::Connector(connector)) = loaded.elements().first().cloned() else {
            panic!("expected connector");
        };
        assert!(connector.elbow_bends.is_empty());
        assert_eq!(connector.route_points().len(), 4);
    }

    #[test]
    fn round_trip_rotated_elbow_angle_and_v12_fallback() {
        use crate::model::elements::connector::Connector;
        use crate::model::elements::ConnectorVariant;

        let mut scene = Scene::new();
        scene.add_element(Element::Connector(Connector {
            data: ElementData::new(0),
            points: vec![Point::new(0.0, 0.0), Point::new(100.0, 100.0)].into_boxed_slice(),
            line_style: LineStyle::default(),
            variant: ConnectorVariant::Straight,
            start_binding: None,
            end_binding: None,
            curve_bend: None,
            elbow_split: None,
            elbow_bends: vec![Point::new(0.25, 0.0), Point::new(0.25, 0.5)],
            elbow_angle: 0.75,
        }));

        let loaded = load_from_str(&save_to_string(&scene).unwrap()).unwrap();
        let Some(Element::Connector(connector)) = loaded.elements().first().cloned() else {
            panic!("expected connector");
        };
        assert!((connector.elbow_angle - 0.75).abs() < 1e-12);

        // v12 files predate `elbow_angle` and must default to 0.0.
        let mut raw: serde_json::Value =
            serde_json::from_str(&save_to_string(&scene).unwrap()).unwrap();
        raw["format_version"] = serde_json::json!(12);
        raw["scene"]["elements"][0]
            .as_object_mut()
            .unwrap()
            .remove("elbow_angle");
        let loaded = load_from_str(&serde_json::to_string(&raw).unwrap()).unwrap();
        let Some(Element::Connector(connector)) = loaded.elements().first().cloned() else {
            panic!("expected connector");
        };
        assert_eq!(connector.elbow_angle, 0.0);
    }

    #[test]
    fn malformed_input_returns_err() {
        let err = load_from_str("this is not json").unwrap_err();
        assert!(err.contains("failed to parse"));
    }

    #[test]
    fn older_supported_versions_still_load() {
        for version in 6..FORMAT_VERSION {
            let mut raw: serde_json::Value =
                serde_json::from_str(&save_to_string(&make_scene()).unwrap()).unwrap();
            raw["format_version"] = serde_json::json!(version);

            let loaded = load_from_str(&serde_json::to_string(&raw).unwrap()).unwrap();
            assert!(!loaded.is_empty(), "version {version} should load");

            // Loading migrates the scene; saving always writes the current
            // version header.
            let saved: serde_json::Value =
                serde_json::from_str(&save_to_string(&loaded).unwrap()).unwrap();
            assert_eq!(saved["format_version"], serde_json::json!(FORMAT_VERSION));
        }
    }

    #[test]
    fn load_repins_connector_endpoints_to_their_bindings() {
        use crate::model::elements::connector::{connection_points, ConnectionEnd, Connector};
        use crate::model::elements::ConnectorVariant;

        let mut scene = Scene::new();
        let mut rd = ElementData::new(0);
        rd.world_point.set(0.0, 0.0);
        rd.width = 100.0;
        rd.height = 80.0;
        scene.add_element(Element::Rectangle(Rectangle { data: rd }));

        let points = connection_points(&scene.elements()[0]).unwrap();
        scene.add_element(Element::Connector(Connector {
            data: ElementData::new(0),
            // Deliberately stale: the file carries a binding but stores the
            // endpoint somewhere else.
            points: vec![Point::new(-500.0, -500.0), points[4]].into_boxed_slice(),
            line_style: LineStyle::default(),
            variant: ConnectorVariant::Direct,
            start_binding: Some(ConnectionEnd::new(1, 0)),
            end_binding: Some(ConnectionEnd::new(1, 4)),
            curve_bend: None,
            elbow_split: None,
            elbow_bends: Vec::new(),
            elbow_angle: 0.0,
        }));

        let loaded = load_from_str(&save_to_string(&scene).unwrap()).unwrap();
        let Some(Element::Connector(connector)) = loaded.elements().last().cloned() else {
            panic!("expected connector");
        };
        assert_eq!(connector.points[0], points[0]);
        assert_eq!(connector.points[1], points[4]);
    }

    #[test]
    fn load_drops_bindings_to_missing_shapes() {
        use crate::model::elements::connector::{ConnectionEnd, Connector};
        use crate::model::elements::ConnectorVariant;

        let mut scene = Scene::new();
        scene.add_element(Element::Connector(Connector {
            data: ElementData::new(0),
            points: vec![Point::new(0.0, 0.0), Point::new(50.0, 50.0)].into_boxed_slice(),
            line_style: LineStyle::default(),
            variant: ConnectorVariant::Curved,
            start_binding: Some(ConnectionEnd::new(99, 0)),
            end_binding: Some(ConnectionEnd::new(99, 8)),
            curve_bend: None,
            elbow_split: None,
            elbow_bends: Vec::new(),
            elbow_angle: 0.0,
        }));

        let loaded = load_from_str(&save_to_string(&scene).unwrap()).unwrap();
        let Some(Element::Connector(connector)) = loaded.elements().first().cloned() else {
            panic!("expected connector");
        };
        assert_eq!(connector.start_binding, None);
        assert_eq!(connector.end_binding, None);
        assert_eq!(connector.variant, ConnectorVariant::Curved);
    }

    #[test]
    fn connector_fields_missing_from_early_v8_files_use_defaults() {
        use crate::model::elements::connector::Connector;
        use crate::model::elements::ConnectorVariant;

        let mut scene = Scene::new();
        scene.add_element(Element::Connector(Connector {
            data: ElementData::new(0),
            points: vec![Point::new(0.0, 0.0), Point::new(50.0, 50.0)].into_boxed_slice(),
            line_style: LineStyle::default(),
            variant: ConnectorVariant::Curved,
            start_binding: None,
            end_binding: None,
            curve_bend: None,
            elbow_split: None,
            elbow_bends: Vec::new(),
            elbow_angle: 0.0,
        }));

        let mut raw: serde_json::Value =
            serde_json::from_str(&save_to_string(&scene).unwrap()).unwrap();
        let element = raw.pointer_mut("/scene/elements/0").unwrap();
        for field in ["variant", "start_binding", "end_binding"] {
            element.as_object_mut().unwrap().remove(field);
        }

        let loaded = load_from_str(&serde_json::to_string(&raw).unwrap()).unwrap();
        let Some(Element::Connector(connector)) = loaded.elements().first().cloned() else {
            panic!("expected connector");
        };
        assert_eq!(connector.variant, ConnectorVariant::Direct);
        assert_eq!(connector.start_binding, None);
        assert_eq!(connector.end_binding, None);
    }

    #[test]
    fn unsupported_version_returns_err() {
        let input = r#"{"format_version":99,"scene":{"elements":[],"next_id":1}}"#;
        let err = load_from_str(input).unwrap_err();
        assert!(err.contains("unsupported format version"));
    }

    #[test]
    fn missing_version_header() {
        let input = r#"{"scene":{"elements":[],"next_id":1}}"#;
        let err = load_from_str(input).unwrap_err();
        assert!(err.contains("unsupported format version"));
    }
}
