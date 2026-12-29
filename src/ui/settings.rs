use std::rc::Rc;

use crate::canvas::settings::{CanvasSettings, CenterStyle, GridSize, GridStyle, Theme};
use crate::document::{PendingAction, RequestAction};
use crate::tauri_bridge::{self, UpdateCheck, UpdateOutcome};
use crate::ui::catalogue::{Catalogue, CatalogueContext};
use crate::ui::components::{IconButton, NumberSlider, SegmentedControl};
use crate::ui::frames::{FramesContext, FramesPanel};
use crate::ui::icon;
use crate::ui::main_menu::MainMenuContext;
use crate::ui::notify::{self, Notifications};
use crate::ui::panel_zone::PanelZone;
use crate::ui::styles;
use leptos::*;
use serde::{Deserialize, Serialize};
use wasm_bindgen_futures::spawn_local;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdateState {
    Idle,
    Checking,
    UpToDate,
    Available(UpdateCheck),
    Installing(UpdateCheck),
    ReadyToRelaunch(String),
    ReadyToInstall(String),
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RelaunchPrompt {
    pub version: String,
    pub deferred_install: bool,
}

/// Shared desktop update state and actions used by startup checks, notifications,
/// the centered Settings screen, and the relaunch confirmation modal.
#[derive(Clone)]
pub struct UpdateController {
    pub state: RwSignal<UpdateState>,
    pub manual_checked: RwSignal<bool>,
    pub relaunch_prompt: RwSignal<Option<RelaunchPrompt>>,
    notifications: Notifications,
    request_action: RequestAction,
}

impl UpdateController {
    pub fn new(notifications: Notifications, request_action: RequestAction) -> Self {
        let ctrl = Self {
            state: create_rw_signal(UpdateState::Idle),
            manual_checked: create_rw_signal(false),
            relaunch_prompt: create_rw_signal(None),
            notifications,
            request_action,
        };
        if tauri_bridge::is_tauri() {
            ctrl.check_for_update(false);
        }
        ctrl
    }

    pub fn has_pending_update(&self) -> bool {
        matches!(
            self.state.get(),
            UpdateState::Available(_)
                | UpdateState::Installing(_)
                | UpdateState::ReadyToRelaunch(_)
                | UpdateState::ReadyToInstall(_)
        )
    }

    pub fn install_update(&self, info: UpdateCheck) {
        if matches!(
            self.state.get_untracked(),
            UpdateState::Checking
                | UpdateState::Installing(_)
                | UpdateState::ReadyToRelaunch(_)
                | UpdateState::ReadyToInstall(_)
        ) {
            return;
        }
        let state = self.state;
        let relaunch_prompt = self.relaunch_prompt;
        let notifications = self.notifications;
        state.set(UpdateState::Installing(info.clone()));
        let progress_notice_id = info.can_install.then(|| {
            notify::push(
                notifications,
                notify::NoticeKind::Info,
                format!("Downloading Inskea v{}…", info.latest_version),
            )
        });
        spawn_local(async move {
            let version = info.latest_version.clone();
            let result = tauri_bridge::install_update(&info).await;
            if let Some(id) = progress_notice_id {
                notify::dismiss(notifications, id);
            }
            match result {
                Ok(UpdateOutcome::ReadyToRelaunch) => {
                    state.set(UpdateState::ReadyToRelaunch(version.clone()));
                    relaunch_prompt.set(Some(RelaunchPrompt {
                        version,
                        deferred_install: false,
                    }));
                }
                Ok(UpdateOutcome::ReadyToInstall) => {
                    state.set(UpdateState::ReadyToInstall(version.clone()));
                    relaunch_prompt.set(Some(RelaunchPrompt {
                        version,
                        deferred_install: true,
                    }));
                }
                Ok(UpdateOutcome::OpenedPage) => {
                    state.set(UpdateState::Available(info));
                    notify::info(
                        notifications,
                        format!("Opened Inskea v{version} release page"),
                    );
                }
                Err(e) => {
                    state.set(UpdateState::Available(info));
                    notify::error(notifications, format!("Update failed: {e}"));
                }
            }
        });
    }

    pub fn check_for_update(&self, user_initiated: bool) {
        if !tauri_bridge::is_tauri() {
            return;
        }
        if matches!(
            self.state.get_untracked(),
            UpdateState::Checking
                | UpdateState::Installing(_)
                | UpdateState::ReadyToRelaunch(_)
                | UpdateState::ReadyToInstall(_)
        ) {
            return;
        }
        if user_initiated {
            self.manual_checked.set(true);
        }
        self.state.set(UpdateState::Checking);
        let this = self.clone();
        spawn_local(async move {
            match tauri_bridge::check_for_update().await {
                Ok(info) => {
                    if info.update_available {
                        let version = info.latest_version.clone();
                        let action_label = if info.can_install {
                            "Install"
                        } else {
                            "Download"
                        };
                        let action_info = info.clone();
                        let installer = this.clone();
                        this.state.set(UpdateState::Available(info));
                        notify::with_action(
                            this.notifications,
                            notify::NoticeKind::Update,
                            format!("Inskea v{version} is available"),
                            action_label,
                            Rc::new(move || installer.install_update(action_info.clone())),
                        );
                    } else {
                        let current = info.current_version.clone();
                        this.state.set(UpdateState::UpToDate);
                        if user_initiated {
                            notify::success(
                                this.notifications,
                                format!("Inskea v{current} is up to date"),
                            );
                        }
                    }
                }
                Err(e) => {
                    this.state.set(UpdateState::Failed);
                    if user_initiated {
                        notify::error(this.notifications, format!("Update check failed: {e}"));
                    }
                }
            }
        });
    }

    pub fn trigger_relaunch(&self) {
        self.relaunch_prompt.set(None);
        (self.request_action)(PendingAction {
            label: "relaunch Inskea",
            run: Rc::new(tauri_bridge::relaunch_app),
        });
    }
}

// ── Persistence ─────────────────────────────────────────────────────────────

thread_local! {
    static ACTIVE_SAVE_DIR: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

pub fn active_save_dir() -> Option<String> {
    ACTIVE_SAVE_DIR.with(|d| d.borrow().clone())
}

pub fn set_active_save_dir(dir: Option<String>) {
    let cleaned = dir.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    ACTIVE_SAVE_DIR.with(|d| *d.borrow_mut() = cleaned);
}

/// Resolve the user's configured default save folder, falling back to `<Documents>/Inskea`.
pub async fn resolve_default_dir() -> Option<String> {
    if let Some(dir) = active_save_dir() {
        return Some(dir);
    }
    tauri_bridge::get_documents_dir().await.ok()
}

/// TOML-serializable snapshot of all settings.
#[derive(Serialize, Deserialize)]
struct PersistentSettings {
    center_style: CenterStyle,
    grid_style: GridStyle,
    grid_size: GridSize,
    autosave: bool,
    #[serde(default)]
    theme: Option<Theme>,
    #[serde(default)]
    tools_zone: Option<PanelZone>,
    #[serde(default)]
    shapes_zone: Option<PanelZone>,
    #[serde(default)]
    toolbar_zone: Option<PanelZone>,
    #[serde(default)]
    auto_return_to_pan: Option<bool>,
    #[serde(default)]
    open_home_on_start: Option<bool>,
    #[serde(default)]
    show_minimap: Option<bool>,
    #[serde(default)]
    save_dir: Option<String>,
    /// Pre-theme settings stored a two-value canvas background. Read it only
    /// so old files keep their look after the upgrade.
    #[serde(default, skip_serializing)]
    canvas_bg: Option<LegacyCanvasBg>,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
enum LegacyCanvasBg {
    Dark,
    Light,
}

/// Serialize settings and optional custom save directory to TOML.
pub fn settings_to_toml(settings: &CanvasSettings, save_dir: Option<&str>) -> String {
    let s = PersistentSettings {
        center_style: settings.center_style,
        grid_style: settings.grid_style,
        grid_size: settings.grid_size,
        autosave: settings.autosave,
        theme: Some(settings.theme),
        tools_zone: Some(settings.tools_zone),
        shapes_zone: Some(settings.shapes_zone),
        toolbar_zone: Some(settings.toolbar_zone),
        auto_return_to_pan: Some(settings.auto_return_to_pan),
        open_home_on_start: Some(settings.open_home_on_start),
        show_minimap: Some(settings.show_minimap),
        save_dir: save_dir
            .map(|d| d.trim().to_string())
            .filter(|d| !d.is_empty()),
        canvas_bg: None,
    };
    toml::to_string(&s).unwrap_or_default()
}

/// Deserialize a TOML string back into `CanvasSettings` and optional custom `save_dir`.
/// Returns `None` if the content is empty or malformed.
pub fn settings_from_toml(content: &str) -> Option<(CanvasSettings, Option<String>)> {
    if content.is_empty() {
        return None;
    }
    let s: PersistentSettings = toml::from_str(content).ok()?;
    let theme = s
        .theme
        .or_else(|| {
            s.canvas_bg.map(|bg| match bg {
                LegacyCanvasBg::Dark => Theme::Storm,
                LegacyCanvasBg::Light => Theme::Paper,
            })
        })
        .unwrap_or(Theme::Storm);
    let canvas = CanvasSettings {
        center_style: s.center_style,
        grid_style: s.grid_style,
        grid_size: s.grid_size,
        autosave: s.autosave,
        theme,
        tools_zone: s.tools_zone.unwrap_or(PanelZone::Left),
        shapes_zone: s.shapes_zone.unwrap_or(PanelZone::Left),
        toolbar_zone: s.toolbar_zone.unwrap_or(PanelZone::Top),
        auto_return_to_pan: s.auto_return_to_pan.unwrap_or(false),
        open_home_on_start: s.open_home_on_start.unwrap_or(true),
        show_minimap: s.show_minimap.unwrap_or(true),
    };
    let save_dir = s.save_dir.filter(|d| !d.trim().is_empty());
    Some((canvas, save_dir))
}

pub(crate) fn bind_setting<T: PartialEq + Copy + 'static>(
    settings: RwSignal<CanvasSettings>,
    get: fn(&CanvasSettings) -> T,
    set: fn(&mut CanvasSettings, T),
) -> RwSignal<T> {
    let signal = create_rw_signal(settings.with_untracked(get));
    create_effect(move |_| {
        let val = settings.with(get);
        if signal.get_untracked() != val {
            signal.set(val);
        }
    });
    create_effect(move |_| {
        let val = signal.get();
        if settings.with_untracked(get) != val {
            settings.update(|s| set(s, val));
        }
    });
    signal
}

// ── Centered Settings Screen ────────────────────────────────────────────────

/// Large centered Settings screen, rendered inside the desktop Main Menu
/// (and opened directly in browser-only builds).
#[component]
pub fn SettingsModal(
    open: RwSignal<bool>,
    settings: RwSignal<CanvasSettings>,
    updater: UpdateController,
    theme_open: RwSignal<bool>,
    shortcuts_open: RwSignal<bool>,
    whats_new_open: RwSignal<bool>,
    notifications: Notifications,
    #[prop(optional)] main_menu: Option<MainMenuContext>,
) -> impl IntoView {
    let is_tauri = tauri_bridge::is_tauri();
    let center_style = bind_setting(settings, |s| s.center_style, |s, v| s.center_style = v);
    let grid_style = bind_setting(settings, |s| s.grid_style, |s, v| s.grid_style = v);
    let grid_size = bind_setting(
        settings,
        |s| s.grid_size.px(),
        |s, v| s.grid_size = GridSize::new(v),
    );
    let autosave = bind_setting(settings, |s| s.autosave, |s, v| s.autosave = v);
    let auto_return_to_pan = bind_setting(
        settings,
        |s| s.auto_return_to_pan,
        |s, v| s.auto_return_to_pan = v,
    );
    let open_home_on_start = bind_setting(
        settings,
        |s| s.open_home_on_start,
        |s, v| s.open_home_on_start = v,
    );
    let show_minimap = bind_setting(settings, |s| s.show_minimap, |s, v| s.show_minimap = v);

    let center_opts = &[
        (CenterStyle::Crosshair, "Crosshair"),
        (CenterStyle::Dot, "Dot"),
        (CenterStyle::Off, "Off"),
    ];
    let grid_opts = &[
        (GridStyle::Dot, "Dot"),
        (GridStyle::Line, "Line"),
        (GridStyle::Off, "Off"),
    ];
    let toggle_opts = &[(true, "On"), (false, "Off")];
    let startup_opts = &[(true, "Main Menu"), (false, "Blank")];

    let updater_stored = store_value(updater);
    let main_menu_stored = store_value(main_menu);

    view! {
        <Show when=move || open.get()>
            <div
                class="fixed inset-0 z-[62] flex items-center justify-center p-4 bg-black/50 backdrop-blur-[2px] animate-backdrop-in"
                on:pointerdown=move |_| open.set(false)
            >
                <div
                    class="w-full max-w-2xl max-h-[82vh] flex flex-col rounded-xl bg-panel/95 backdrop-blur-md border border-border shadow-2xl overflow-hidden select-none animate-section-in"
                    role="dialog"
                    aria-modal="true"
                    aria-label="Settings"
                    on:pointerdown=move |ev| ev.stop_propagation()
                >
                    <header class="flex items-center justify-between gap-3 px-6 py-4 border-b border-border/70 shrink-0">
                        <div class="flex items-center gap-2.5">
                            <span class="text-accent">{icon::gear()}</span>
                            <div>
                                <h2 class="text-sm font-semibold text-fg">"Settings"</h2>
                                <p class="text-[11px] text-subtle">
                                    "Customize appearance, canvas tools, and workspace behavior"
                                </p>
                            </div>
                        </div>
                        <button
                            type="button"
                            class="flex items-center justify-center w-8 h-8 rounded-md text-subtle hover:text-fg hover:bg-surface/60 transition-colors"
                            on:click=move |_| open.set(false)
                            title="Close settings (Esc)"
                        >
                            {icon::close()}
                        </button>
                    </header>

                    <div class="flex-1 overflow-y-auto px-6 py-5 space-y-6">
                        // ── Appearance ───────────────────────────────────────
                        <section class="space-y-3">
                            <div class="flex items-center justify-between">
                                <h3 class="text-[11px] font-semibold uppercase tracking-wider text-subtle">
                                    "Appearance"
                                </h3>
                                <button
                                    type="button"
                                    class="text-[11px] text-subtle hover:text-accent transition-colors"
                                    on:click=move |_| {
                                        open.set(false);
                                        theme_open.set(true);
                                    }
                                >
                                    "Preview gallery…"
                                </button>
                            </div>
                            <div class="grid grid-cols-2 sm:grid-cols-5 gap-2">
                                {Theme::ALL
                                    .into_iter()
                                    .map(|theme| {
                                        let palette = theme.palette();
                                        let is_active = move || settings.with(|s| s.theme == theme);
                                        view! {
                                            <button
                                                type="button"
                                                class=move || {
                                                    if is_active() {
                                                        "flex flex-col items-start gap-2 rounded-lg border border-accent bg-accent/10 p-2.5 text-left transition-all cursor-pointer"
                                                    } else {
                                                        "flex flex-col items-start gap-2 rounded-lg border border-border/80 bg-surface/35 p-2.5 text-left hover:border-subtle hover:bg-surface/60 transition-all cursor-pointer"
                                                    }
                                                }
                                                on:click=move |_| settings.update(|s| s.theme = theme)
                                            >
                                                <div
                                                    class="w-full h-7 rounded border border-black/15 flex items-center justify-end px-1.5 gap-1"
                                                    style=format!("background:{}", palette.canvas)
                                                >
                                                    <span
                                                        class="w-2.5 h-2.5 rounded-full"
                                                        style=format!("background:{}", palette.accent)
                                                    ></span>
                                                    <span
                                                        class="w-2.5 h-2.5 rounded-full"
                                                        style=format!("background:{}", palette.fg)
                                                    ></span>
                                                </div>
                                                <span class="text-xs font-medium text-fg truncate w-full">
                                                    {theme.label()}
                                                </span>
                                            </button>
                                        }
                                    })
                                    .collect_view()}
                            </div>
                        </section>

                        <div class="h-px bg-border/60"></div>

                        // ── Canvas & Grid ────────────────────────────────────
                        <section class="space-y-3.5">
                            <h3 class="text-[11px] font-semibold uppercase tracking-wider text-subtle">
                                "Canvas & Grid"
                            </h3>

                            <div class="grid grid-cols-1 sm:grid-cols-2 gap-4">
                                <div class="flex items-center justify-between gap-3 rounded-lg border border-border/60 bg-surface/25 px-3.5 py-2.5">
                                    <div>
                                        <div class="text-xs font-medium text-fg">"Grid style"</div>
                                        <div class="text-[11px] text-subtle">"Canvas background pattern"</div>
                                    </div>
                                    <SegmentedControl options=grid_opts active=grid_style />
                                </div>

                                <div class="flex items-center justify-between gap-3 rounded-lg border border-border/60 bg-surface/25 px-3.5 py-2.5">
                                    <div>
                                        <div class="text-xs font-medium text-fg">"Origin marker"</div>
                                        <div class="text-[11px] text-subtle">"Center point indicator"</div>
                                    </div>
                                    <SegmentedControl options=center_opts active=center_style />
                                </div>
                            </div>

                            <div class="rounded-lg border border-border/60 bg-surface/25 px-3.5 py-3">
                                <NumberSlider
                                    value=grid_size
                                    min=5.0
                                    max=100.0
                                    increment=5.0
                                    label="Grid spacing (px)"
                                />
                            </div>

                            <div class="flex items-center justify-between gap-3 rounded-lg border border-border/60 bg-surface/25 px-3.5 py-2.5">
                                <div>
                                    <div class="text-xs font-medium text-fg">"Minimap"</div>
                                    <div class="text-[11px] text-subtle">
                                        "Show board overview radar in the bottom-right corner"
                                    </div>
                                </div>
                                <SegmentedControl options=toggle_opts active=show_minimap />
                            </div>

                            <div class="flex items-center justify-between gap-3 rounded-lg border border-border/60 bg-surface/25 px-3.5 py-2.5">
                                <div>
                                    <div class="text-xs font-medium text-fg">"Panel layout"</div>
                                    <div class="text-[11px] text-subtle">
                                        "Restore Tools, Styling, and Toolbar to default edges"
                                    </div>
                                </div>
                                <button
                                    type="button"
                                    class=styles::BTN_TEXT
                                    on:click=move |_| {
                                        settings.update(|s| {
                                            s.tools_zone = PanelZone::Left;
                                            s.shapes_zone = PanelZone::Left;
                                            s.toolbar_zone = PanelZone::Top;
                                        });
                                        crate::storage::save_panel_zones(
                                            PanelZone::Left,
                                            PanelZone::Left,
                                            PanelZone::Top,
                                        );
                                        notify::info(notifications, "Reset panel layout");
                                    }
                                >
                                    "Reset layout"
                                </button>
                            </div>
                        </section>

                        <div class="h-px bg-border/60"></div>

                        // ── Behavior ─────────────────────────────────────────
                        <section class="space-y-3">
                            <h3 class="text-[11px] font-semibold uppercase tracking-wider text-subtle">
                                "Behavior"
                            </h3>

                            <div class="space-y-2.5">
                                <div class="flex items-center justify-between gap-3 rounded-lg border border-border/60 bg-surface/25 px-3.5 py-2.5">
                                    <div>
                                        <div class="text-xs font-medium text-fg">"Autosave"</div>
                                        <div class="text-[11px] text-subtle">
                                            "Automatically save changes in the background"
                                        </div>
                                    </div>
                                    <SegmentedControl options=toggle_opts active=autosave />
                                </div>

                                <div class="flex items-center justify-between gap-3 rounded-lg border border-border/60 bg-surface/25 px-3.5 py-2.5">
                                    <div>
                                        <div class="text-xs font-medium text-fg">"Auto-return to Pan"</div>
                                        <div class="text-[11px] text-subtle">
                                            "Switch back to Hand mode after placing a shape"
                                        </div>
                                    </div>
                                    <SegmentedControl options=toggle_opts active=auto_return_to_pan />
                                </div>

                                {is_tauri.then(|| view! {
                                    <div class="flex items-center justify-between gap-3 rounded-lg border border-border/60 bg-surface/25 px-3.5 py-2.5">
                                        <div>
                                            <div class="text-xs font-medium text-fg">"On launch"</div>
                                            <div class="text-[11px] text-subtle">
                                                "Choose whether to open the board gallery or a blank canvas"
                                            </div>
                                        </div>
                                        <SegmentedControl options=startup_opts active=open_home_on_start />
                                    </div>
                                })}
                            </div>
                        </section>

                        // ── Workspace & Storage (Desktop) ────────────────────
                        {move || {
                            let menu = main_menu_stored.get_value();
                            menu.map(|m| {
                                let m_reset = m.clone();
                                let m_change = m.clone();
                                let m_open = m.clone();
                                view! {
                                    <div class="h-px bg-border/60"></div>
                                    <section class="space-y-3">
                                        <div class="flex items-center justify-between">
                                            <h3 class="text-[11px] font-semibold uppercase tracking-wider text-subtle">
                                                "Workspace"
                                            </h3>
                                            {move || {
                                                m_reset.save_dir.get().is_some().then(|| {
                                                    let mr = m_reset.clone();
                                                    view! {
                                                        <button
                                                            type="button"
                                                            class="text-[11px] text-subtle hover:text-accent transition-colors"
                                                            on:click=move |_| mr.reset_save_dir()
                                                        >
                                                            "Reset to default"
                                                        </button>
                                                    }
                                                })
                                            }}
                                        </div>
                                        <div class="rounded-lg border border-border/60 bg-surface/25 p-3.5 space-y-2.5">
                                            <div class="text-xs font-medium text-fg">"Save directory"</div>
                                            <div
                                                class="rounded-md border border-border bg-bg/70 px-3 py-1.5 font-mono text-[11px] text-fg truncate"
                                                title=move || m.effective_dir.get()
                                            >
                                                {move || {
                                                    let d = m.effective_dir.get();
                                                    if d.is_empty() { "Default".to_string() } else { d }
                                                }}
                                            </div>
                                            <div class="flex gap-2">
                                                <button
                                                    type="button"
                                                    class=styles::BTN_TEXT
                                                    on:click=move |_| m_change.change_save_dir()
                                                >
                                                    "Change folder…"
                                                </button>
                                                <button
                                                    type="button"
                                                    class=styles::BTN_TEXT
                                                    on:click=move |_| {
                                                        let dir = m_open.save_dir.get_untracked();
                                                        spawn_local(async move {
                                                            let _ = tauri_bridge::open_directory(dir.as_deref()).await;
                                                        });
                                                    }
                                                >
                                                    "Open in file manager"
                                                </button>
                                            </div>
                                        </div>
                                    </section>
                                }
                            })
                        }}

                        <div class="h-px bg-border/60"></div>

                        // ── Updates & About ──────────────────────────────────
                        <section class="space-y-3">
                            <h3 class="text-[11px] font-semibold uppercase tracking-wider text-subtle">
                                "About & Updates"
                            </h3>
                            <div class="flex flex-wrap items-center justify-between gap-3 rounded-lg border border-border/60 bg-surface/25 px-3.5 py-3">
                                <div class="flex items-center gap-2.5">
                                    <span class="text-xs font-medium text-fg">"Inskea"</span>
                                    <span class="rounded bg-surface px-1.5 py-0.5 text-[11px] font-mono text-subtle">
                                        {concat!("v", env!("CARGO_PKG_VERSION"))}
                                    </span>
                                </div>
                                <div class="flex items-center gap-2">
                                    <button
                                        type="button"
                                        class=styles::SETTINGS_UPDATE_BTN
                                        on:click=move |_| {
                                            open.set(false);
                                            shortcuts_open.set(true);
                                        }
                                    >
                                        "Shortcuts"
                                    </button>
                                    <button
                                        type="button"
                                        class=styles::SETTINGS_UPDATE_BTN
                                        on:click=move |_| {
                                            open.set(false);
                                            whats_new_open.set(true);
                                        }
                                    >
                                        "What's New"
                                    </button>
                                    {move || {
                                        if !is_tauri {
                                            return view! {}.into_view();
                                        }
                                        let ctrl = updater_stored.get_value();
                                        match ctrl.state.get() {
                                            UpdateState::Installing(_) => view! {
                                                <button
                                                    class=styles::SETTINGS_UPDATE_BTN_ACTIVE
                                                    disabled=true
                                                    title="Installing update"
                                                >
                                                    "Installing…"
                                                </button>
                                            }
                                            .into_view(),
                                            UpdateState::ReadyToRelaunch(version) => {
                                                let title = format!("Relaunch into Inskea v{version}");
                                                let c = ctrl.clone();
                                                view! {
                                                    <button
                                                        class=styles::SETTINGS_UPDATE_BTN_ACTIVE
                                                        title=title
                                                        on:click=move |_| {
                                                            open.set(false);
                                                            c.trigger_relaunch();
                                                        }
                                                    >
                                                        "Relaunch"
                                                    </button>
                                                }
                                                .into_view()
                                            }
                                            UpdateState::ReadyToInstall(version) => {
                                                let title = format!(
                                                    "Close Inskea, install v{version}, and relaunch"
                                                );
                                                let c = ctrl.clone();
                                                view! {
                                                    <button
                                                        class=styles::SETTINGS_UPDATE_BTN_ACTIVE
                                                        title=title
                                                        on:click=move |_| {
                                                            open.set(false);
                                                            c.trigger_relaunch();
                                                        }
                                                    >
                                                        "Install & relaunch"
                                                    </button>
                                                }
                                                .into_view()
                                            }
                                            UpdateState::Available(info) => {
                                                let label = if info.can_install {
                                                    format!("Install v{}", info.latest_version)
                                                } else {
                                                    format!("Get v{}", info.latest_version)
                                                };
                                                let c = ctrl.clone();
                                                view! {
                                                    <button
                                                        class=styles::SETTINGS_UPDATE_BTN_ACTIVE
                                                        on:click=move |_| c.install_update(info.clone())
                                                    >
                                                        {label}
                                                    </button>
                                                }
                                                .into_view()
                                            }
                                            UpdateState::Checking => view! {
                                                <button
                                                    class=styles::SETTINGS_UPDATE_BTN
                                                    disabled=true
                                                >
                                                    "Checking…"
                                                </button>
                                            }
                                            .into_view(),
                                            UpdateState::Idle
                                            | UpdateState::UpToDate
                                            | UpdateState::Failed => {
                                                let c = ctrl.clone();
                                                view! {
                                                    <button
                                                        class=styles::SETTINGS_UPDATE_BTN
                                                        on:click=move |_| c.check_for_update(true)
                                                    >
                                                        "Check for updates"
                                                    </button>
                                                }
                                                .into_view()
                                            }
                                        }
                                    }}
                                </div>
                            </div>
                        </section>
                    </div>
                </div>
            </div>
        </Show>
    }
}

// ── Top-right canvas island + minimal canvas settings dropdown + relaunch prompt ──

#[component]
pub fn SettingsPanel(
    settings: RwSignal<CanvasSettings>,
    open: RwSignal<bool>,
    theme_open: RwSignal<bool>,
    catalogue: CatalogueContext,
    frames: FramesContext,
    updater: UpdateController,
) -> impl IntoView {
    let is_tauri = tauri_bridge::is_tauri();

    let center_style = bind_setting(settings, |s| s.center_style, |s, v| s.center_style = v);
    let grid_style = bind_setting(settings, |s| s.grid_style, |s, v| s.grid_style = v);
    let grid_size = bind_setting(
        settings,
        |s| s.grid_size.px(),
        |s, v| s.grid_size = GridSize::new(v),
    );
    let autosave = bind_setting(settings, |s| s.autosave, |s, v| s.autosave = v);
    let auto_return_to_pan = bind_setting(
        settings,
        |s| s.auto_return_to_pan,
        |s, v| s.auto_return_to_pan = v,
    );
    let show_minimap = bind_setting(settings, |s| s.show_minimap, |s, v| s.show_minimap = v);

    let close = move || open.set(false);
    let toggle = {
        let cat_open = catalogue.open;
        let frames_open = frames.open;
        move || {
            let next = !open.get_untracked();
            if next {
                cat_open.set(false);
                frames_open.set(false);
            }
            open.set(next);
        }
    };

    // Close sibling top-right popovers when one opens.
    {
        let cat_open = catalogue.open;
        let frames_open = frames.open;
        create_effect(move |_| {
            if cat_open.get() {
                frames_open.set(false);
                open.set(false);
            }
        });
        create_effect(move |_| {
            if frames_open.get() {
                cat_open.set(false);
                open.set(false);
            }
        });
    }

    let center_opts = &[
        (CenterStyle::Crosshair, "Crosshair"),
        (CenterStyle::Dot, "Dot"),
        (CenterStyle::Off, "Off"),
    ];
    let grid_opts = &[
        (GridStyle::Dot, "Dot grid"),
        (GridStyle::Line, "Line"),
        (GridStyle::Off, "Off"),
    ];
    let toggle_opts = &[(true, "On"), (false, "Off")];

    let update_state = updater.state;
    let manual_checked = updater.manual_checked;
    let relaunch_prompt = updater.relaunch_prompt;
    let updater_stored = store_value(updater);

    view! {
        <div class="fixed top-4 right-4 z-50 pointer-events-none">
            <div class="relative pointer-events-auto">
                <div class=format!("{} flex items-center", styles::PANEL)>
                    <FramesPanel context=frames />
                    <Catalogue context=catalogue />
                    <div class="relative">
                        <IconButton on_click=toggle title="Settings" class=styles::BTN_COLLAPSE>
                            {icon::gear()}
                        </IconButton>
                        <Show when=move || {
                            matches!(
                                update_state.get(),
                                UpdateState::Available(_)
                                    | UpdateState::Installing(_)
                                    | UpdateState::ReadyToRelaunch(_)
                                    | UpdateState::ReadyToInstall(_)
                            )
                        }>
                            <span
                                class="pointer-events-none absolute top-1.5 right-1.5 h-2 w-2 rounded-full bg-accent"
                                title="Update available"
                            ></span>
                        </Show>
                    </div>
                </div>

                {move || {
                    if !open.get() {
                        return view! {}.into_view();
                    }

                    view! {
                        <>
                            <div class=styles::BACKDROP on:click=move |_| close()></div>

                            <div class=styles::SETTINGS_WINDOW>
                                <div class="flex items-center justify-between mb-3">
                                    <span class=styles::SETTINGS_LABEL>"Theme"</span>
                                    <button
                                        class=styles::SETTINGS_THEME_BTN
                                        on:click=move |_| {
                                            close();
                                            theme_open.set(true);
                                        }
                                        title="Change theme"
                                    >
                                        <span
                                            class="h-3 w-3 rounded-full border border-black/20 shrink-0"
                                            style=move || {
                                                format!("background:{}", settings.with(|s| s.theme.accent()))
                                            }
                                        ></span>
                                        <span>{move || settings.with(|s| s.theme.label())}</span>
                                    </button>
                                </div>

                                <div class="h-px bg-border/70 mb-3"></div>

                                <div class="flex items-center justify-between mb-3">
                                    <span class=styles::SETTINGS_LABEL>"Center"</span>
                                    <SegmentedControl options=center_opts active=center_style />
                                </div>

                                <div class="flex items-center justify-between mb-3">
                                    <span class=styles::SETTINGS_LABEL>"Grid"</span>
                                    <SegmentedControl options=grid_opts active=grid_style />
                                </div>

                                <div class="mb-3">
                                    <NumberSlider
                                        value=grid_size
                                        min=5.0
                                        max=100.0
                                        increment=5.0
                                        label="Grid size"
                                    />
                                </div>

                                <div class="flex items-center justify-between mb-3">
                                    <span class=styles::SETTINGS_LABEL>"Minimap"</span>
                                    <SegmentedControl options=toggle_opts active=show_minimap />
                                </div>

                                <div class="flex items-center justify-between">
                                    <span class=styles::SETTINGS_LABEL>"Autosave"</span>
                                    <SegmentedControl options=toggle_opts active=autosave />
                                </div>

                                <div class="flex items-center justify-between mt-3">
                                    <span class=styles::SETTINGS_LABEL>"Auto-return to Pan"</span>
                                    <SegmentedControl options=toggle_opts active=auto_return_to_pan />
                                </div>

                                <div class="h-px bg-border/70 my-3"></div>

                                <div class="flex items-center justify-between gap-2">
                                    <span class=styles::SETTINGS_LABEL>"Version"</span>
                                    <div class="flex items-center gap-2">
                                        <span class="text-xs text-subtle font-mono">
                                            {concat!("v", env!("CARGO_PKG_VERSION"))}
                                        </span>
                                        {move || {
                                            if !is_tauri {
                                                return view! {}.into_view();
                                            }
                                            match update_state.get() {
                                                UpdateState::Installing(_) => view! {
                                                    <button
                                                        class=styles::SETTINGS_UPDATE_BTN_ACTIVE
                                                        disabled=true
                                                        title="Installing update"
                                                    >
                                                        "Installing…"
                                                    </button>
                                                }
                                                .into_view(),
                                                UpdateState::ReadyToRelaunch(version) => {
                                                    let title = format!("Relaunch into Inskea v{version}");
                                                    view! {
                                                        <button
                                                            class=styles::SETTINGS_UPDATE_BTN_ACTIVE
                                                            title=title
                                                            on:click=move |_| {
                                                                close();
                                                                updater_stored.with_value(UpdateController::trigger_relaunch);
                                                            }
                                                        >
                                                            "Relaunch"
                                                        </button>
                                                    }
                                                    .into_view()
                                                }
                                                UpdateState::ReadyToInstall(version) => {
                                                    let title = format!(
                                                        "Close Inskea, install v{version}, and relaunch"
                                                    );
                                                    view! {
                                                        <button
                                                            class=styles::SETTINGS_UPDATE_BTN_ACTIVE
                                                            title=title
                                                            on:click=move |_| {
                                                                close();
                                                                updater_stored.with_value(UpdateController::trigger_relaunch);
                                                            }
                                                        >
                                                            "Install & relaunch"
                                                        </button>
                                                    }
                                                    .into_view()
                                                }
                                                UpdateState::Available(info) => {
                                                    let label = if info.can_install {
                                                        format!("Install v{}", info.latest_version)
                                                    } else {
                                                        format!("Get v{}", info.latest_version)
                                                    };
                                                    let title = if info.can_install {
                                                        format!("Download and install Inskea v{}", info.latest_version)
                                                    } else {
                                                        format!("Open the Inskea v{} release page", info.latest_version)
                                                    };
                                                    view! {
                                                        <button
                                                            class=styles::SETTINGS_UPDATE_BTN_ACTIVE
                                                            title=title
                                                            on:click=move |_| {
                                                                let info = info.clone();
                                                                updater_stored.with_value(|u| u.install_update(info));
                                                            }
                                                        >
                                                            {label}
                                                        </button>
                                                    }
                                                    .into_view()
                                                }
                                                UpdateState::Idle
                                                | UpdateState::Checking
                                                | UpdateState::UpToDate
                                                | UpdateState::Failed => {
                                                    if manual_checked.get() {
                                                        view! {}.into_view()
                                                    } else {
                                                        view! {
                                                            <button
                                                                class=styles::SETTINGS_UPDATE_BTN
                                                                title="Check for updates"
                                                                on:click=move |_| {
                                                                    updater_stored.with_value(|u| u.check_for_update(true));
                                                                }
                                                            >
                                                                "Check for updates"
                                                            </button>
                                                        }
                                                        .into_view()
                                                    }
                                                }
                                            }
                                        }}
                                    </div>
                                </div>
                            </div>
                        </>
                    }
                    .into_view()
                }}
            </div>
        </div>

        <Show when=move || relaunch_prompt.get().is_some()>
            {
                let prompt = move || relaunch_prompt.get();
                let title = move || match prompt() {
                    Some(p) if p.deferred_install => "Update downloaded",
                    _ => "Update ready",
                };
                let body = move || match prompt() {
                    Some(p) if p.deferred_install => format!(
                        "Inskea v{} is ready to install. Inskea needs to close to finish installing the update.",
                        p.version
                    ),
                    Some(p) => format!(
                        "Inskea v{} has been installed. Relaunch now to switch to the updated version?",
                        p.version
                    ),
                    None => String::new(),
                };
                let later_label = move || match prompt() {
                    Some(p) if p.deferred_install => "Install on exit",
                    _ => "Later",
                };
                let action_label = move || match prompt() {
                    Some(p) if p.deferred_install => "Install & relaunch",
                    _ => "Relaunch",
                };
                view! {
                    <div class="fixed inset-0 z-[65] bg-black/40"></div>
                    <div class="fixed inset-0 z-[66] grid place-items-center">
                        <div class=format!("{} w-80 p-5", styles::PANEL) role="dialog" aria-modal="true">
                            <h2 class="text-sm font-medium text-fg">{title}</h2>
                            <p class="mt-2 text-xs text-subtle">
                                {body}
                            </p>
                            <div class="mt-5 flex justify-end gap-2">
                                <button
                                    class=styles::BTN_TEXT
                                    on:click=move |_| relaunch_prompt.set(None)
                                >
                                    {later_label}
                                </button>
                                <button
                                    class=styles::BTN_TEXT_ACTIVE
                                    autofocus=true
                                    on:click=move |_| updater_stored.with_value(UpdateController::trigger_relaunch)
                                >
                                    {action_label}
                                </button>
                            </div>
                        </div>
                    </div>
                }
            }
        </Show>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip_through_toml() {
        let settings = CanvasSettings {
            center_style: CenterStyle::Dot,
            grid_style: GridStyle::Line,
            grid_size: GridSize::new(37.5),
            autosave: true,
            theme: Theme::Paper,
            tools_zone: PanelZone::Right,
            shapes_zone: PanelZone::Bottom,
            toolbar_zone: PanelZone::Top,
            auto_return_to_pan: true,
            open_home_on_start: false,
            show_minimap: false,
        };

        let content = settings_to_toml(&settings, Some("/tmp/my-boards"));
        assert_eq!(
            settings_from_toml(&content),
            Some((settings, Some("/tmp/my-boards".to_string())))
        );
    }

    #[test]
    fn empty_settings_are_not_loaded() {
        assert!(settings_from_toml("").is_none());
    }

    #[test]
    fn legacy_canvas_background_maps_to_a_theme() {
        let dark = r#"
center_style = "Crosshair"
grid_style = "Dot"
grid_size = 30.0
autosave = false
canvas_bg = "Dark"
"#;
        let light = dark.replace("Dark", "Light");
        let (parsed, save_dir) = settings_from_toml(dark).unwrap();
        assert_eq!(parsed.theme, Theme::Storm);
        assert_eq!(parsed.tools_zone, PanelZone::Left);
        assert_eq!(parsed.shapes_zone, PanelZone::Left);
        assert_eq!(parsed.toolbar_zone, PanelZone::Top);
        assert!(!parsed.auto_return_to_pan);
        assert!(parsed.open_home_on_start);
        assert!(parsed.show_minimap);
        assert!(save_dir.is_none());
        assert_eq!(settings_from_toml(&light).unwrap().0.theme, Theme::Paper);
    }
}
