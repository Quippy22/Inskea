# Inskea

Inskea is an infinite-canvas drawing app written in Rust, focused on ease of use and performance. The root crate is a Leptos 0.6 WASM editor that runs in the browser and inside a Tauri 2 desktop wrapper (`src-tauri/`). There is no Cargo workspace, so pass `--manifest-path src-tauri/Cargo.toml` for native commands.

## Implementation conventions

- Keep shared editor behavior in the root crate. Put OS/file-system-specific behavior behind `src/tauri_bridge.rs` and corresponding Tauri commands; preserve the browser fallback.
- Treat `Scene` and its element geometry as the source of truth. When changing transforms, hit testing, selection bounds, or rendering, check all of those paths together.
- Use Leptos signals and existing component patterns rather than introducing a second state mechanism. Keep mutation/undo snapshots at the same boundary as the existing edit operation.
- Add or update focused `#[cfg(test)]` tests for pure geometry, model, editing, and serialization changes. Prefer deterministic tests that do not require a browser or native window.
- When changing `.skea` serialization, increment and migrate `format_version` deliberately, retain readers for older versions, and add round-trip/backward-compatibility tests.
- Follow the existing Tailwind utility-class approach and shared style constants in `src/ui/styles.rs`; do not hand-edit generated `output.css`.

## Checks

- Format & tests: `cargo fmt --all -- --check`, `cargo test`, `cargo test --manifest-path src-tauri/Cargo.toml`
- Lints (zero warnings): `cargo clippy --all-targets -- -D warnings`, `cargo clippy --target wasm32-unknown-unknown -- -D warnings`, `cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings`
- Benchmarks (when touching scene, canvas, export, or library hot paths): `cargo test --release perf_bench_all -- --ignored --nocapture` and `cargo test --manifest-path src-tauri/Cargo.toml --release bench_list_canvases_cold -- --ignored --nocapture`
- Occasionally run `cargo clean` (and `cargo clean --manifest-path src-tauri/Cargo.toml`) to clear stale incremental artifacts and keep disk usage in check.

## Releases

Bump version in `Cargo.toml`, `src-tauri/Cargo.toml`, `src-tauri/tauri.conf.json`, and `README.md`, sync both `Cargo.lock` files, and add a new entry to `updates.md` (verified by `cargo test ui::whats_new`).
