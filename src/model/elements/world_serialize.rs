use serde::ser::SerializeSeq;
use serde::{Serialize, Serializer};

use super::image::ImageCrop;
use super::text::WrappedText;
use super::{
    Chart, ChartItem, ChartKind, ChartPalette, ConnectionEnd, Connector, ConnectorVariant, Element,
    ElementData, ElementId, ElementStyle, Ellipse, EmbeddedText, Frame, FrameOrientation,
    FramePreset, Freehand, Image, Line, LineStyle, Rectangle, Text, TextAlign,
};
use crate::model::Point;

/// Serializes a chunk-stored [`Element`] at its absolute world-space position
/// without cloning the element or its heap allocations (`points`, `src`,
/// `wrapped`, `items`, `embedded_text`).
pub(crate) struct WorldElementRef<'a> {
    pub(crate) element: &'a Element,
    pub(crate) origin: Point,
}

impl Serialize for WorldElementRef<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if self.origin.x == 0.0 && self.origin.y == 0.0 {
            return self.element.serialize(serializer);
        }

        let origin = self.origin;
        match self.element {
            Element::Rectangle(Rectangle { data }) => TranslatedElementRef::Rectangle {
                data: ElementDataRef::new(data, origin),
            }
            .serialize(serializer),
            Element::Ellipse(Ellipse { data }) => TranslatedElementRef::Ellipse {
                data: ElementDataRef::new(data, origin),
            }
            .serialize(serializer),
            Element::Line(Line {
                data,
                points,
                line_style,
            }) => TranslatedElementRef::Line {
                data: ElementDataRef::new(data, origin),
                points: TranslatedPointsRef { points, origin },
                line_style,
            }
            .serialize(serializer),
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
                    label_position,
                } = c.as_ref();
                TranslatedElementRef::Connector {
                    data: ElementDataRef::new(data, origin),
                    points: TranslatedPointsRef { points, origin },
                    line_style,
                    variant: *variant,
                    start_binding: *start_binding,
                    end_binding: *end_binding,
                    curve_bend: *curve_bend,
                    elbow_split: *elbow_split,
                    elbow_bends,
                    elbow_angle: *elbow_angle,
                    label_position: *label_position,
                }
                .serialize(serializer)
            }
            Element::Text(t) => {
                let Text {
                    data,
                    wrapped,
                    align,
                } = t.as_ref();
                TranslatedElementRef::Text {
                    data: ElementDataRef::new(data, origin),
                    wrapped,
                    align: *align,
                }
                .serialize(serializer)
            }
            Element::Freehand(Freehand { data, points }) => TranslatedElementRef::Freehand {
                data: ElementDataRef::new(data, origin),
                points: TranslatedPointsRef { points, origin },
            }
            .serialize(serializer),
            Element::Image(Image {
                data,
                src,
                crop,
                lock_aspect,
            }) => TranslatedElementRef::Image {
                data: ElementDataRef::new(data, origin),
                src: src.as_ref(),
                crop: *crop,
                lock_aspect: *lock_aspect,
            }
            .serialize(serializer),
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
                TranslatedElementRef::Chart {
                    data: ElementDataRef::new(data, origin),
                    kind: *kind,
                    palette: *palette,
                    title: title.as_str(),
                    items,
                    show_grid: *show_grid,
                    show_labels: *show_labels,
                    show_values: *show_values,
                    show_legend: *show_legend,
                }
                .serialize(serializer)
            }
            Element::Frame(f) => {
                let Frame {
                    data,
                    name,
                    preset,
                    orientation,
                    frame_order,
                } = f.as_ref();
                TranslatedElementRef::Frame {
                    data: ElementDataRef::new(data, origin),
                    name: name.as_str(),
                    preset: *preset,
                    orientation: *orientation,
                    frame_order: *frame_order,
                }
                .serialize(serializer)
            }
        }
    }
}

#[derive(Serialize)]
struct ElementDataRef<'a> {
    id: ElementId,
    world_point: Point,
    width: f64,
    height: f64,
    rotation: f64,
    style: &'a ElementStyle,
    embedded_text: &'a Option<Box<EmbeddedText>>,
    #[serde(skip_serializing_if = "crate::model::elements::is_false")]
    locked: bool,
}

impl<'a> ElementDataRef<'a> {
    fn new(data: &'a ElementData, origin: Point) -> Self {
        Self {
            id: data.id,
            world_point: Point::new(data.world_point.x + origin.x, data.world_point.y + origin.y),
            width: data.width,
            height: data.height,
            rotation: data.rotation,
            style: &data.style,
            embedded_text: &data.embedded_text,
            locked: data.locked,
        }
    }
}

struct TranslatedPointsRef<'a> {
    points: &'a [Point],
    origin: Point,
}

impl Serialize for TranslatedPointsRef<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut seq = serializer.serialize_seq(Some(self.points.len()))?;
        for point in self.points {
            seq.serialize_element(&Point::new(
                point.x + self.origin.x,
                point.y + self.origin.y,
            ))?;
        }
        seq.end()
    }
}

fn is_zero_f64(value: &f64) -> bool {
    *value == 0.0
}

#[derive(Serialize)]
#[serde(tag = "type")]
enum TranslatedElementRef<'a> {
    Rectangle {
        data: ElementDataRef<'a>,
    },
    Ellipse {
        data: ElementDataRef<'a>,
    },
    Line {
        data: ElementDataRef<'a>,
        points: TranslatedPointsRef<'a>,
        line_style: &'a LineStyle,
    },
    Connector {
        data: ElementDataRef<'a>,
        points: TranslatedPointsRef<'a>,
        line_style: &'a LineStyle,
        variant: ConnectorVariant,
        start_binding: Option<ConnectionEnd>,
        end_binding: Option<ConnectionEnd>,
        #[serde(skip_serializing_if = "Option::is_none")]
        curve_bend: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        elbow_split: Option<f64>,
        #[serde(skip_serializing_if = "<[Point]>::is_empty")]
        elbow_bends: &'a [Point],
        #[serde(skip_serializing_if = "is_zero_f64")]
        elbow_angle: f64,
        #[serde(
            skip_serializing_if = "crate::model::elements::connector::is_default_label_position"
        )]
        label_position: f64,
    },
    Text {
        data: ElementDataRef<'a>,
        wrapped: &'a WrappedText,
        align: TextAlign,
    },
    Freehand {
        data: ElementDataRef<'a>,
        points: TranslatedPointsRef<'a>,
    },
    Image {
        data: ElementDataRef<'a>,
        src: &'a str,
        #[serde(skip_serializing_if = "Option::is_none")]
        crop: Option<ImageCrop>,
        #[serde(skip_serializing_if = "crate::model::elements::image::is_true")]
        lock_aspect: bool,
    },
    Chart {
        data: ElementDataRef<'a>,
        kind: ChartKind,
        palette: ChartPalette,
        #[serde(skip_serializing_if = "str::is_empty")]
        title: &'a str,
        items: &'a [ChartItem],
        show_grid: bool,
        show_labels: bool,
        show_values: bool,
        show_legend: bool,
    },
    Frame {
        data: ElementDataRef<'a>,
        name: &'a str,
        preset: FramePreset,
        orientation: FrameOrientation,
        frame_order: u32,
    },
}
