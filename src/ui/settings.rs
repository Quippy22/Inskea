use std::rc::Rc;

use crate::canvas::settings::{CanvasSettings, CenterStyle, GridSize, GridStyle, Theme};
use crate::document::{PendingAction, RequestAction};
use crate::tauri_bridge::{self, UpdateCheck, UpdateOutcome};
use crate::ui::catalogue::{Catalogue, CatalogueContext};
use crate::ui::components::{IconButton, NumberSlider, SegmentedControl};
use crate::ui::frames::{FramesContext, FramesPanel};
use crate::ui::icon;
use crate::ui::notify;
use crate::ui::panel_zone::PanelZone;
use crate::ui::styles;
use leptos::*;
use serde::{Deserialize, Serialize};
use wasm_bindgen_futures::spawn_local;

#[derive(Clone, Debug, PartialEq, Eq)]
enum UpdateState {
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
struct RelaunchPrompt {
    version: String,
    deferred_install: bool,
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

// ── Settings panel ──────────────────────────────────────────────────────────

#[component]
pub fn SettingsPanel(
    settings: RwSignal<CanvasSettings>,
    theme_open: RwSignal<bool>,
    catalogue: CatalogueContext,
    frames: FramesContext,
    request_action: RequestAction,
) -> impl IntoView {
    let is_tauri = tauri_bridge::is_tauri();
    let open = create_rw_signal(false);
    let update_state = create_rw_signal(UpdateState::Idle);
    let manual_checked = create_rw_signal(false);
    let relaunch_prompt = create_rw_signal::<Option<RelaunchPrompt>>(None);
    let notifications = catalogue.notifications;

    let run_update_install = move |info: UpdateCheck| {
        if matches!(
            update_state.get_untracked(),
            UpdateState::Checking
                | UpdateState::Installing(_)
                | UpdateState::ReadyToRelaunch(_)
                | UpdateState::ReadyToInstall(_)
        ) {
            return;
        }
        update_state.set(UpdateState::Installing(info.clone()));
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
                    open.set(false);
                    update_state.set(UpdateState::ReadyToRelaunch(version.clone()));
                    relaunch_prompt.set(Some(RelaunchPrompt {
                        version,
                        deferred_install: false,
                    }));
                }
                Ok(UpdateOutcome::ReadyToInstall) => {
                    open.set(false);
                    update_state.set(UpdateState::ReadyToInstall(version.clone()));
                    relaunch_prompt.set(Some(RelaunchPrompt {
                        version,
                        deferred_install: true,
                    }));
                }
                Ok(UpdateOutcome::OpenedPage) => {
                    update_state.set(UpdateState::Available(info));
                    notify::info(
                        notifications,
                        format!("Opened Inskea v{version} release page"),
                    );
                }
                Err(e) => {
                    update_state.set(UpdateState::Available(info));
                    notify::error(notifications, format!("Update failed: {e}"));
                }
            }
        });
    };

    let run_update_check = move |user_initiated: bool| {
        if !is_tauri {
            return;
        }
        if matches!(
            update_state.get_untracked(),
            UpdateState::Checking
                | UpdateState::Installing(_)
                | UpdateState::ReadyToRelaunch(_)
                | UpdateState::ReadyToInstall(_)
        ) {
            return;
        }
        if user_initiated {
            manual_checked.set(true);
        }
        update_state.set(UpdateState::Checking);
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
                        update_state.set(UpdateState::Available(info));
                        notify::with_action(
                            notifications,
                            notify::NoticeKind::Update,
                            format!("Inskea v{version} is available"),
                            action_label,
                            Rc::new(move || run_update_install(action_info.clone())),
                        );
                    } else {
                        let current = info.current_version.clone();
                        update_state.set(UpdateState::UpToDate);
                        if user_initiated {
                            notify::success(
                                notifications,
                                format!("Inskea v{current} is up to date"),
                            );
                        }
                    }
                }
                Err(e) => {
                    update_state.set(UpdateState::Failed);
                    if user_initiated {
                        notify::error(notifications, format!("Update check failed: {e}"));
                    }
                }
            }
        });
    };

    let trigger_relaunch: Rc<dyn Fn()> = {
        let request_action = request_action.clone();
        Rc::new(move || {
            open.set(false);
            relaunch_prompt.set(None);
            request_action(PendingAction {
                label: "relaunch Inskea",
                run: Rc::new(tauri_bridge::relaunch_app),
            });
        })
    };

    // Check for updates automatically every time the desktop application opens.
    if is_tauri {
        run_update_check(false);
    }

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

    // ── Options arrays ────────────────────────────────────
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
    let startup_opts = &[(true, "Menu"), (false, "Blank")];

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
                            )
                        }>
                            <span
                                class="pointer-events-none absolute top-1.5 right-1.5 h-2 w-2 rounded-full bg-accent"
                                title="Update available"
                            ></span>
                        </Show>
                    </div>
                </div>

                {
                    let trigger_relaunch = trigger_relaunch.clone();
                    move || {
                        if !open.get() {
                            return view! {}.into_view();
                        }
                        let trigger_relaunch = trigger_relaunch.clone();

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

                                    <div class="flex items-center justify-between">
                                        <span class=styles::SETTINGS_LABEL>"Autosave"</span>
                                        <SegmentedControl options=toggle_opts active=autosave />
                                    </div>

                                    <div class="flex items-center justify-between mt-3">
                                        <span class=styles::SETTINGS_LABEL>"Auto-return to Pan"</span>
                                        <SegmentedControl options=toggle_opts active=auto_return_to_pan />
                                    </div>

                                    {is_tauri.then(|| view! {
                                        <div class="flex items-center justify-between mt-3">
                                            <span class=styles::SETTINGS_LABEL>"Startup"</span>
                                            <SegmentedControl options=startup_opts active=open_home_on_start />
                                        </div>
                                    })}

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
                                                let trigger_relaunch = trigger_relaunch.clone();
                                                match update_state.get() {
                                                    UpdateState::Installing(_) => {
                                                        view! {
                                                            <button
                                                                class=styles::SETTINGS_UPDATE_BTN_ACTIVE
                                                                disabled=true
                                                                title="Installing update"
                                                            >
                                                                "Installing…"
                                                            </button>
                                                        }
                                                            .into_view()
                                                    }
                                                    UpdateState::ReadyToRelaunch(version) => {
                                                        let title =
                                                            format!("Relaunch into Inskea v{version}");
                                                        view! {
                                                            <button
                                                                class=styles::SETTINGS_UPDATE_BTN_ACTIVE
                                                                title=title
                                                                on:click=move |_| trigger_relaunch()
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
                                                                on:click=move |_| trigger_relaunch()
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
                                                            format!(
                                                                "Download and install Inskea v{}",
                                                                info.latest_version
                                                            )
                                                        } else {
                                                            format!(
                                                                "Open the Inskea v{} release page",
                                                                info.latest_version
                                                            )
                                                        };
                                                        view! {
                                                            <button
                                                                class=styles::SETTINGS_UPDATE_BTN_ACTIVE
                                                                title=title
                                                                on:click=move |_| run_update_install(info.clone())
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
                                                                    on:click=move |_| run_update_check(true)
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
                    }
                }
            </div>
        </div>

        <Show when=move || relaunch_prompt.get().is_some()>
            {
                let trigger_relaunch = trigger_relaunch.clone();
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
                    <div class="fixed inset-0 z-[60] bg-black/40"></div>
                    <div class="fixed inset-0 z-[61] grid place-items-center">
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
                                    on:click=move |_| trigger_relaunch()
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
        assert!(save_dir.is_none());
        assert_eq!(settings_from_toml(&light).unwrap().0.theme, Theme::Paper);
    }
}
