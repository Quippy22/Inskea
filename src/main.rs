#![allow(clippy::redundant_locals)]
mod app;
mod canvas;
mod catalogue;
mod document;
mod edit_ops;
mod fonts;
mod history;
mod hotkeys;
mod lifecycle;
mod model;
mod paste_drop;
pub mod pdf;
mod skea;
mod storage;
mod tauri_bridge;
mod ui;
mod util;

use app::App;
use leptos::*;

fn main() {
    console_error_panic_hook::set_once();
    mount_to_body(|| view! { <App /> });
}
