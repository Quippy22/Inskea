use super::*;

#[test]
fn chart_from_drag_has_default_items_and_minimum_dimensions() {
    let chart = Chart::from_drag(
        Point::new(10.0, 20.0),
        Point::new(15.0, 25.0),
        Color::new(Color::WHITE),
        false,
    );
    assert_eq!(chart.items.len(), 4);
    assert!(chart.data.width >= MIN_CHART_SIZE);
    assert!(chart.data.height >= MIN_CHART_SIZE);
    assert_eq!(chart.kind, ChartKind::Bar);
}

#[test]
fn parse_tabular_csv_with_header() {
    let csv = "Quarter,Revenue\nQ1,120\nQ2,240.5\nQ3,$310";
    let (title, items) = Chart::parse_tabular_data(csv).expect("should parse CSV");
    assert_eq!(title.as_deref(), Some("Revenue"));
    assert_eq!(items.len(), 3);
    assert_eq!(items[0], ChartItem::new("Q1", 120.0));
    assert_eq!(items[1], ChartItem::new("Q2", 240.5));
    assert_eq!(items[2], ChartItem::new("Q3", 310.0));
}

#[test]
fn parse_tabular_markdown_table_and_tsv() {
    let md = "| Metric | Score |\n| --- | --- |\n| Speed | 88 |\n| Memory | 94 |";
    let (title, items) = Chart::parse_tabular_data(md).expect("should parse markdown table");
    assert_eq!(title.as_deref(), Some("Score"));
    assert_eq!(items.len(), 2);
    assert_eq!(items[0], ChartItem::new("Speed", 88.0));
    assert_eq!(items[1], ChartItem::new("Memory", 94.0));

    let tsv = "Alpha\t45\nBeta\t65";
    let (title_tsv, items_tsv) = Chart::parse_tabular_data(tsv).expect("should parse TSV");
    assert_eq!(title_tsv, None);
    assert_eq!(items_tsv.len(), 2);
}

#[test]
fn value_handles_match_item_count_and_rotate_with_chart() {
    let mut chart = Chart::new_at(
        Point::new(200.0, 200.0),
        ChartKind::Bar,
        Color::new(Color::WHITE),
    );
    let unrotated = chart.value_handles();
    assert_eq!(unrotated.len(), 4);

    chart.data.rotation = FRAC_PI_2;
    let rotated = chart.value_handles();
    assert_eq!(rotated.len(), 4);
    assert!((unrotated[0].1.x - rotated[0].1.x).abs() > 1.0);
}

#[test]
fn dragging_value_handle_updates_item_value() {
    let mut chart = Chart::new_at(
        Point::new(200.0, 200.0),
        ChartKind::Bar,
        Color::new(Color::WHITE),
    );
    let base_max = chart.scale_max();
    let metrics = chart.plot_metrics();
    // Dragging to the top of the plot area sets value to base_max
    let top_pt = Point::new(metrics.plot.x + 20.0, metrics.plot.y);
    chart.set_value_from_world(0, top_pt, base_max, chart.items[0].value, top_pt);
    assert!((chart.items[0].value - base_max.round()).abs() < 1e-6);

    // Dragging to the bottom of the plot area sets value to 0
    let bottom_pt = Point::new(metrics.plot.x + 20.0, metrics.plot.y + metrics.plot.h);
    chart.set_value_from_world(0, bottom_pt, base_max, chart.items[0].value, top_pt);
    assert_eq!(chart.items[0].value, 0.0);
}

#[test]
fn scene_graph_builds_primitives_for_every_chart_kind() {
    for kind in ChartKind::ALL {
        let mut chart = Chart::new_at(Point::new(150.0, 150.0), kind, Color::new(Color::WHITE));
        chart.title = "Quarterly Overview".to_string();
        chart.show_legend = true;
        let graph = chart.scene_graph();
        match kind {
            ChartKind::Bar => assert_eq!(graph.rects.len(), chart.items.len()),
            ChartKind::Line => {
                assert_eq!(graph.paths.len(), 1);
                assert!(graph.circles.len() >= chart.items.len());
            }
            ChartKind::Area | ChartKind::Sparkline => {
                assert_eq!(graph.paths.len(), 2);
            }
            ChartKind::Donut => {
                assert_eq!(graph.paths.len(), chart.items.len());
            }
        }
    }
}
