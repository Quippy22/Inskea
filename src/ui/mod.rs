pub(crate) mod browser_io;
mod catalogue;
mod chart_editor;
pub(crate) mod chart_import;
mod command_palette;
pub mod components;
pub(crate) mod cursor;
pub(crate) mod diagram_import;
pub mod dock;
pub(crate) mod export;
pub(crate) mod file_ops;
mod find_bar;
pub(crate) mod frames;
pub(crate) mod icon;
pub(crate) mod image_import;
pub(crate) mod main_menu;
mod minimap;
pub(crate) mod notify;
pub mod panel_zone;
pub(crate) mod settings;
mod shortcuts_modal;
mod status;
/// UI overlay components: toolbar, dock, settings, icons, Tailwind class constants,
/// and reusable UI building blocks.
pub(crate) mod styles;
mod theme_picker;
mod toolbar;
pub(crate) mod unsaved_dialog;
mod welcome;
mod welcome_tips;
mod whats_new;

pub use catalogue::{
    CatalogueContext, CatalogueContextMenu, CatalogueTab, SaveSnippetDialog, SelectionContextMenu,
};
pub use chart_editor::ChartDataEditor;
pub use command_palette::{CommandPalette, CommandPaletteContext};
pub use components::OpeningScreen;
pub use diagram_import::ImportDiagramModal;
pub use find_bar::CanvasFindBar;
pub use frames::{FrameReaderOverlay, FramesContext, FramesContextMenu};
pub use main_menu::{DeleteUndoBanner, MainMenu, MainMenuButton, MainMenuContext};
pub use panel_zone::{
    grip_line_horizontal, grip_line_vertical, shapes_container_class, DraggedPanel, PanelDrag,
    PanelSnapHighlight, PanelZone,
};
pub use settings::{SettingsPanel, UpdateController};
pub use shortcuts_modal::ShortcutsModal;
pub use status::CanvasStatus;
pub use theme_picker::ThemePicker;
pub use toolbar::ToolBar;
pub use unsaved_dialog::UnsavedChangesDialog;
pub use welcome::WelcomeOverlay;
pub use whats_new::WhatsNewModal;
