use super::data::{
    build_sorted_cards, format_file_size, format_relative_time, quick_open_target,
    step_grid_selection,
};
use crate::tauri_bridge::{CanvasFileEntry, CanvasMetadataStore};

#[test]
fn formats_file_sizes_concisely() {
    assert_eq!(format_file_size(512), "512 B");
    assert_eq!(format_file_size(14_336), "14 KB");
    assert_eq!(format_file_size(1_572_864), "1.5 MB");
}

#[test]
fn formats_relative_timestamps() {
    let now = 1_700_000_000_000;
    assert_eq!(format_relative_time(now - 20_000, now), "Just now");
    assert_eq!(format_relative_time(now - 12 * 60_000, now), "12m ago");
    assert_eq!(format_relative_time(now - 3 * 3_600_000, now), "3h ago");
    assert_eq!(format_relative_time(now - 2 * 86_400_000, now), "2d ago");
}

#[test]
fn sorts_pinned_then_recent_and_maps_quick_open_slots() {
    let mut meta = CanvasMetadataStore::default();
    meta.pinned.push("/dir/older-pinned.skea".into());
    meta.last_opened_ms
        .insert("/dir/opened-latest.skea".into(), 5000);

    let entries = vec![
        CanvasFileEntry {
            path: "/dir/older-pinned.skea".into(),
            name: "older-pinned".into(),
            size_bytes: 100,
            modified_ms: 1000,
            element_count: 3,
        },
        CanvasFileEntry {
            path: "/dir/modified-mid.skea".into(),
            name: "modified-mid".into(),
            size_bytes: 200,
            modified_ms: 3000,
            element_count: 1,
        },
        CanvasFileEntry {
            path: "/dir/opened-latest.skea".into(),
            name: "opened-latest".into(),
            size_bytes: 300,
            modified_ms: 2000,
            element_count: 0,
        },
    ];

    let cards = build_sorted_cards(entries, &meta);
    assert_eq!(quick_open_target(&cards, 0), Some("/dir/older-pinned.skea"));
    assert_eq!(
        quick_open_target(&cards, 1),
        Some("/dir/opened-latest.skea")
    );
    assert_eq!(quick_open_target(&cards, 2), Some("/dir/modified-mid.skea"));
    assert_eq!(quick_open_target(&cards, 3), None);
}

#[test]
fn steps_grid_selection_with_bounds() {
    let paths: Vec<String> = (0..5).map(|i| format!("/dir/c{i}.skea")).collect();
    assert_eq!(
        step_grid_selection(&paths, None, 1, 0, 3).as_deref(),
        Some("/dir/c0.skea")
    );
    assert_eq!(
        step_grid_selection(&paths, Some("/dir/c0.skea"), 0, 1, 3).as_deref(),
        Some("/dir/c3.skea")
    );
    assert_eq!(
        step_grid_selection(&paths, Some("/dir/c3.skea"), 1, 0, 3).as_deref(),
        Some("/dir/c4.skea")
    );
    assert_eq!(
        step_grid_selection(&paths, Some("/dir/c3.skea"), 0, -1, 3).as_deref(),
        Some("/dir/c0.skea")
    );
}
