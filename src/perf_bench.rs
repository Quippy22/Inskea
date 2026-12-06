//! Opt-in release benchmark suite (`cargo test --release perf_bench -- --ignored --nocapture`).
//! Measures struct memory footprint and hot-path execution times deterministically.

use crate::canvas::settings::Theme;
use crate::canvas::smart_guides::{resolve_move, GuideBox, SmartGuideState};
use crate::model::elements::embedded_text::layout_rectangle;
use crate::model::elements::freehand::{build_smooth_path, render_points_for_zoom};
use crate::model::elements::text::WrappedText;
use crate::model::elements::{
    Bounds, Chart, ChartKind, Connector, ConnectorVariant, ElementData, EmbeddedText, Frame,
    FrameOrientation, FramePreset, Freehand, HitTest, Image, Line, LineStyle, Rectangle, Text,
    TextAlign,
};
use crate::model::interaction::{guide_bounds, guide_frame, GuideFrame};
use crate::model::{Color, Element, Point, Rect, Scene, VisibleKey};
use crate::pdf;
use crate::ui::export;
use std::hint::black_box;
use std::mem::size_of;
use std::time::Instant;

fn build_large_scene(n: usize) -> Scene {
    let mut scene = Scene::new();
    // Spread elements across a sparse grid of chunks, mixing element types.
    for i in 0..n {
        let col = (i % 100) as f64;
        let row = (i / 100) as f64;
        let x = col * 180.0;
        let y = row * 160.0;
        let mut data = ElementData::new(0);
        data.world_point = Point::new(x, y);
        data.width = 110.0;
        data.height = 70.0;
        data.style.stroke_color = Color::new(Color::BLUE);
        if i % 3 == 0 {
            data.style.fill_color = Some(Color::new(Color::WHITE));
        }
        let el: Element = match i % 20 {
            0 => {
                let mut f = Frame {
                    data,
                    name: format!("Frame {}", i / 20 + 1),
                    preset: FramePreset::Freehand,
                    orientation: FrameOrientation::Portrait,
                    frame_order: (i / 20 + 1) as u32,
                };
                f.data.width = 800.0;
                f.data.height = 600.0;
                f.into()
            }
            5 => {
                let pts: Vec<Point> = (0..24)
                    .map(|k| Point::new(x + k as f64 * 4.5, y + (k as f64 * 0.4).sin() * 20.0))
                    .collect();
                Freehand { data, points: pts }.into()
            }
            10 => Text {
                data,
                wrapped: WrappedText::new("Sample architecture block\nwith wrapped label"),
                align: TextAlign::Left,
            }
            .into(),
            15 => Line {
                data,
                points: vec![Point::new(x, y), Point::new(x + 90.0, y + 40.0)].into_boxed_slice(),
                line_style: LineStyle::default(),
            }
            .into(),
            _ => Rectangle { data }.into(),
        };
        scene.add_element(el);
    }
    scene.clear_pending();
    scene
}

#[test]
#[ignore]
fn perf_bench_all() {
    println!("=== STRUCT SIZES (bytes) ===");
    println!("ElementData:  {}", size_of::<ElementData>());
    println!("Element:      {}", size_of::<Element>());
    println!("Rectangle:    {}", size_of::<Rectangle>());
    println!("Line:         {}", size_of::<Line>());
    println!("Connector:    {}", size_of::<Connector>());
    println!("Text:         {}", size_of::<Text>());
    println!("Freehand:     {}", size_of::<Freehand>());
    println!("Image:        {}", size_of::<Image>());
    println!("Chart:        {}", size_of::<Chart>());
    println!("Frame:        {}", size_of::<Frame>());
    println!("EmbeddedText: {}", size_of::<EmbeddedText>());
    println!("GuideBox:     {}", size_of::<GuideBox>());

    let scene = build_large_scene(10_000);
    // 1. Zoomed-out sparse spatial query
    {
        let mut scratch: Vec<VisibleKey> = Vec::new();
        let view = Rect::new(-20_000.0, -20_000.0, 50_000.0, 50_000.0);
        let t0 = Instant::now();
        let mut total = 0usize;
        for _ in 0..500 {
            scene.visible_keys_into(view, &mut scratch);
            total += scratch.len();
        }
        black_box(total);
        println!(
            "visible_keys_zoomed_out (500x 10k):   {:>8.2} ms",
            t0.elapsed().as_secs_f64() * 1e3
        );
    }

    // 2. Hit testing
    {
        let t0 = Instant::now();
        let mut hits = 0usize;
        for i in 0..20_000usize {
            let x = ((i * 73) % 18_000) as f64;
            let y = ((i * 41) % 16_000) as f64;
            if scene.hit_test_topmost(Point::new(x, y), 6.0).is_some() {
                hits += 1;
            }
        }
        black_box(hits);
        println!(
            "hit_test_topmost (20k queries):       {:>8.2} ms",
            t0.elapsed().as_secs_f64() * 1e3
        );
    }

    // 3. Groups lookup & expand
    {
        let mut gscene = build_large_scene(2_000);
        for g in 0..200 {
            let base = (g * 5 + 1) as u64;
            gscene.create_group(&[base, base + 1, base + 2, base + 3, base + 4]);
        }
        let ids: Vec<u64> = (1..=50).map(|i| i * 5).collect();
        let t0 = Instant::now();
        let mut count = 0usize;
        for _ in 0..2_000 {
            count += gscene.expand_to_groups(&ids).len();
        }
        black_box(count);
        println!(
            "group_expand (2k x 50 ids, 200 grp):  {:>8.2} ms",
            t0.elapsed().as_secs_f64() * 1e3
        );
    }

    // 4. Frame count / frames_ordered on 10k scene
    {
        let t0 = Instant::now();
        let mut count = 0usize;
        for _ in 0..200 {
            count += scene.frame_count();
            count += scene.frames_ordered().len();
        }
        black_box(count);
        println!(
            "frame_queries (200x 10k scene):       {:>8.2} ms",
            t0.elapsed().as_secs_f64() * 1e3
        );
    }

    // 5. Move drag + seal + undo + redo (100 selected elements, 60 frames)
    {
        let mut mscene = build_large_scene(2_000);
        let ids: Vec<u64> = (1..=100).collect();
        let t0 = Instant::now();
        for _ in 0..10 {
            for _ in 0..60 {
                for &id in &ids {
                    mscene.translate_element(id, 1.5, 0.75);
                }
            }
            let cs = mscene.seal_pending().unwrap();
            mscene.apply_change_set(&cs, false);
            mscene.apply_change_set(&cs, true);
        }
        black_box(mscene.element_count());
        println!(
            "move_drag_undo_redo (10x60x100):      {:>8.2} ms",
            t0.elapsed().as_secs_f64() * 1e3
        );
    }

    // 6. Dirty check (SceneBaseline fast-path + post-mutation digest)
    {
        let mut dscene = scene.clone();
        let baseline = crate::model::SceneBaseline::capture(&dscene);
        let t0 = Instant::now();
        let mut checks = 0usize;
        for i in 0..40 {
            if i == 20 {
                // Trigger one mutation + undo back to clean to exercise digest recomputation too.
                dscene.translate_element(1, 5.0, 0.0);
                if baseline.is_dirty(black_box(&dscene)) {
                    checks += 1;
                }
                dscene.translate_element(1, -5.0, 0.0);
            }
            if !baseline.is_dirty(black_box(&dscene)) {
                checks += 1;
            }
        }
        black_box(checks);
        println!(
            "dirty_check_baseline (40x 10k scene): {:>8.2} ms (SceneBaseline={} B)",
            t0.elapsed().as_secs_f64() * 1e3,
            std::mem::size_of::<crate::model::SceneBaseline>(),
        );
    }

    // 7. Smart guides resolve_move (500 targets, ~96 in reach, 100 frames)
    {
        let mut targets = Vec::with_capacity(500);
        for i in 0..500usize {
            let x = (i % 25) as f64 * 45.0;
            let y = (i / 25) as f64 * 45.0;
            let mut d = ElementData::new(i as u64 + 1);
            d.world_point = Point::new(x, y);
            d.width = 30.0;
            d.height = 30.0;
            let el = Element::Rectangle(Rectangle { data: d });
            targets.push(GuideBox {
                id: el.id(),
                bounds: guide_bounds(&el),
                frame: guide_frame(&el),
            });
        }
        let visible = Rect::new(-100.0, -100.0, 1400.0, 1000.0);
        let t0 = Instant::now();
        let mut prev = SmartGuideState::default();
        let mut snaps = 0.0f64;
        for f in 0..100 {
            let moving = Rect::new(400.0 + f as f64 * 1.3, 400.0 + f as f64 * 0.7, 30.0, 30.0);
            let res = resolve_move(
                moving,
                GuideFrame::rect(moving),
                &targets,
                visible,
                1.0,
                &prev,
            );
            snaps += res.snap_dx + res.snap_dy;
            prev = res.state;
        }
        black_box(snaps);
        println!(
            "smart_guides (100 frames, 500 tgt):   {:>8.2} ms",
            t0.elapsed().as_secs_f64() * 1e3
        );
    }

    // 8. Freehand smooth path + decimation + hit test
    {
        let strokes: Vec<Freehand> = (0..200)
            .map(|s| {
                let pts: Vec<Point> = (0..200)
                    .map(|i| {
                        Point::new(
                            i as f64 * 2.5,
                            s as f64 * 10.0 + (i as f64 * 0.15).sin() * 12.0,
                        )
                    })
                    .collect();
                Freehand {
                    data: ElementData::new(s as u64 + 1),
                    points: pts,
                }
            })
            .collect();
        let t0 = Instant::now();
        let mut acc = 0usize;
        for fh in &strokes {
            acc += build_smooth_path(&fh.points).len();
            acc += render_points_for_zoom(&fh.points, 0.25).len();
            if fh.hit_test(Point::new(250.0, 50.0), 4.0) {
                acc += 1;
            }
        }
        black_box(acc);
        println!(
            "freehand_path_lod_hit (200x200pts):   {:>8.2} ms",
            t0.elapsed().as_secs_f64() * 1e3
        );
    }

    // 9. Embedded text wrapping (200 multi-word labels)
    {
        let mut data = ElementData::new(1);
        data.width = 160.0;
        data.height = 90.0;
        let mut label = EmbeddedText::new(Color::default(), 16.0, 160.0, 90.0);
        label.set_content(
            "Distributed event pipeline service responsible for synchronizing canvas geometry and rendering vector nodes smoothly",
        );
        data.embedded_text = Some(Box::new(label));
        let t0 = Instant::now();
        let mut lines = 0usize;
        for _ in 0..400 {
            if let Some(l) = layout_rectangle(&data) {
                lines += l.lines.len();
            }
        }
        black_box(lines);
        println!(
            "embedded_text_wrap (400 layouts):     {:>8.2} ms",
            t0.elapsed().as_secs_f64() * 1e3
        );
    }

    // 10. SVG export + thumbnail crop (2,000 elements)
    {
        let small = build_large_scene(2_000);
        let crop = Rect::new(0.0, 0.0, 20_000.0, 5_000.0);
        let t0 = Instant::now();
        let mut bytes = 0usize;
        for _ in 0..10 {
            bytes += export::scene_to_svg_crop(&small, crop, Theme::Storm).len();
            if let Some(t) = export::scene_to_thumbnail_svg(&small, Theme::Storm, 480, 300) {
                bytes += t.len();
            }
        }
        black_box(bytes);
        println!(
            "svg_export_and_thumb (10x 2k els):    {:>8.2} ms",
            t0.elapsed().as_secs_f64() * 1e3
        );
    }

    // 11. PDF multi-frame export (10 frames x 2k scene)
    {
        let mut pscene = build_large_scene(2_000);
        let mut chart = Chart::new_at(Point::new(250.0, 250.0), ChartKind::Bar, Color::default());
        chart.title = "Metrics".into();
        pscene.add_element(chart.into());
        let frames = pscene.frames_ordered();
        let sample_frames: Vec<_> = frames.into_iter().take(10).collect();
        let t0 = Instant::now();
        let mut total_bytes = 0usize;
        for _ in 0..5 {
            let mut pages = Vec::with_capacity(sample_frames.len());
            for frame in &sample_frames {
                let bounds = frame.bounds();
                pages.push(pdf::render_scene_view_to_pdf_page(
                    &pscene,
                    bounds,
                    Theme::Storm,
                ));
            }
            total_bytes += pdf::build_pdf(&pages, "Bench").len();
        }
        black_box(total_bytes);
        println!(
            "pdf_export (5x 10 frames):            {:>8.2} ms",
            t0.elapsed().as_secs_f64() * 1e3
        );
    }

    // 12. Connector bounds/render sanity (included for size check)
    let _ = Connector::new(
        Point::new(0.0, 0.0),
        Point::new(100.0, 100.0),
        Color::default(),
        ConnectorVariant::Straight,
    );
}
