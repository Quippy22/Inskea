// ── Tailwind class constants ──────────────────────────────────────────────
//
// Convention:
//   PANEL_*        Floating panels (frosted glass, border, shadow)
//   BTN_*          Button base classes (use _ACTIVE / _INACTIVE suffix for states)
//   CONTAINER_*    Outer layout wrappers (fixed positioning, etc.)
//   MENU_*         Menu dropdown
// ──────────────────────────────────────────────────────────────────────────

/// Frosted-glass floating panel.
pub const PANEL: &str =
    "rounded-lg bg-panel/80 backdrop-blur-sm border border-border shadow-lg pointer-events-auto";

/// Bottom-right canvas HUD wrapper.
pub const CONTAINER_HUD: &str = "fixed max-sm:bottom-2 max-sm:right-2 bottom-4 right-4 z-50 flex flex-col items-end gap-2 select-none pointer-events-none";

/// Read-only element / group counter pill in the canvas HUD.
pub const HUD_COUNTER: &str =
    "rounded-md border border-border bg-panel/80 backdrop-blur-sm px-2 py-1 text-[11px] text-subtle tabular-nums";

/// Action button in the canvas HUD.
pub const BTN_HUD: &str = "pointer-events-auto flex items-center justify-center h-8 px-3 text-xs rounded-md border border-border bg-panel/90 backdrop-blur-sm text-fg shadow-lg hover:text-accent hover:bg-surface/50 transition-colors";

/// Active toolbar button (hand / select / draw).
pub const BTN_TBAR_ACTIVE: &str = "flex items-center justify-center h-8 w-8 rounded-md transition-colors text-accent bg-accent/10";

/// Inactive toolbar button.
pub const BTN_TBAR_INACTIVE: &str = "flex items-center justify-center h-8 w-8 rounded-md transition-colors text-subtle hover:text-fg hover:bg-surface/50";

/// Ghost toolbar button (home, undo, redo, menu — no toggling).
pub const BTN_GHOST: &str = "flex items-center justify-center h-8 w-8 rounded-md text-subtle hover:text-fg hover:bg-surface/50 transition-colors";

/// Collapse / expand button inside the dock.
pub const BTN_COLLAPSE: &str = "flex items-center justify-center h-9 w-9 text-subtle hover:text-fg hover:bg-surface/50 transition-colors";

/// Color swatch with selection ring.
pub const BTN_SWATCH_SEL: &str = "w-7 h-7 rounded-md border transition-transform hover:scale-110 border-accent ring-2 ring-accent/50";

/// Color swatch (no selection).
pub const BTN_SWATCH_OFF: &str =
    "w-7 h-7 rounded-md border transition-transform hover:scale-110 border-border";

/// Layer order button (centers an SVG icon).
pub const BTN_LAYER: &str = "flex items-center justify-center w-7 h-7 rounded-md border border-border transition-transform hover:scale-110";

/// Panel icon button.
pub const BTN_ICON: &str = "flex items-center justify-center w-7 h-7 rounded-md border border-border text-fg hover:bg-surface/50 transition-colors";

/// Panel icon button — active (accent border + fill).
pub const BTN_ICON_ACTIVE: &str = "flex items-center justify-center w-7 h-7 rounded-md border border-accent text-accent bg-accent/10 hover:bg-surface/50 transition-colors";

/// Compact text button inside panels.
pub const BTN_TEXT: &str = "flex items-center justify-center h-8 px-3 text-xs rounded-md border border-border text-fg hover:bg-surface/50 transition-colors";

/// Compact text button inside panels — active (accent border + fill).
pub const BTN_TEXT_ACTIVE: &str = "flex items-center justify-center h-8 px-3 text-xs rounded-md border border-accent text-accent bg-accent/10 hover:bg-surface/50 transition-colors";

/// Menu dropdown container (frosted panel anchored below the menu button).
pub const MENU_DROPDOWN: &str = "absolute top-full right-0 mt-1 z-50 min-w-40 rounded-lg bg-panel/95 backdrop-blur-sm border border-border shadow-xl py-1 pointer-events-auto";

/// Menu dropdown item.
pub const MENU_ITEM: &str = "flex items-center justify-between w-full text-left px-4 py-1.5 text-sm text-fg hover:bg-accent/10 transition-colors";

/// Frosted backdrop behind dropdown windows.
pub const BACKDROP: &str = "fixed inset-0 z-40 bg-black/15 backdrop-blur-[1px] animate-backdrop-in";

/// Settings panel window (dropdown anchored below gear button).
pub const SETTINGS_WINDOW: &str = "absolute top-full right-0 mt-2 z-50 w-64 rounded-lg bg-panel/95 backdrop-blur-sm border border-border shadow-xl py-3 px-4 pointer-events-auto select-none animate-dropdown-in";

/// Settings section label.
pub const SETTINGS_LABEL: &str = "text-xs text-subtle shrink-0";

/// Catalogue dropdown anchored below the top-right tools island.
pub const CATALOGUE_WINDOW: &str = "absolute top-full right-0 mt-2 z-50 w-80 rounded-lg bg-panel/95 backdrop-blur-sm border border-border shadow-xl p-3 pointer-events-auto select-none animate-dropdown-in";

/// Catalogue scope tab — active.
pub const CATALOGUE_TAB_ACTIVE: &str =
    "flex-1 h-7 rounded-md text-xs transition-colors bg-accent/10 text-accent";

/// Catalogue scope tab — inactive.
pub const CATALOGUE_TAB_INACTIVE: &str =
    "flex-1 h-7 rounded-md text-xs transition-colors text-subtle hover:text-fg hover:bg-surface/50";

/// One catalogue snippet row.
pub const CATALOGUE_ITEM: &str = "flex items-center gap-2 w-full rounded-md border border-border bg-surface/30 p-1.5 text-left hover:border-subtle hover:bg-surface/60 transition-all duration-150 hover:translate-x-0.5 active:scale-[0.99]";

/// Theme picker trigger in the settings window.
pub const SETTINGS_THEME_BTN: &str = "flex items-center gap-1.5 h-8 px-2 text-xs rounded-md border border-border text-fg hover:bg-surface/50 transition-colors";

/// Update action button in the settings window.
pub const SETTINGS_UPDATE_BTN: &str = "flex items-center justify-center h-6 px-2 text-[11px] rounded-md border border-border text-fg hover:bg-surface/50 disabled:opacity-50 disabled:pointer-events-none transition-colors shrink-0 whitespace-nowrap";

/// Update action button in the settings window when a new release is ready.
pub const SETTINGS_UPDATE_BTN_ACTIVE: &str = "flex items-center justify-center h-6 px-2 text-[11px] rounded-md border border-accent text-accent bg-accent/10 hover:bg-surface/50 disabled:opacity-50 disabled:pointer-events-none transition-colors shrink-0 whitespace-nowrap";

/// Segmented control button — active state.
pub const SEG_BTN_ACTIVE: &str = "px-2.5 py-1 text-xs transition-colors bg-accent/10 text-accent";

/// Segmented control button — inactive state.
pub const SEG_BTN_INACTIVE: &str =
    "px-2.5 py-1 text-xs transition-colors text-subtle hover:text-fg hover:bg-surface/50";

// ── NumberSlider ──────────────────────────────────────────────────────────

/// NumberSlider outer row.
pub const SLIDER_ROW: &str = "flex items-center gap-2 w-full";

/// NumberSlider drag track (background bar).
pub const SLIDER_TRACK: &str = "relative flex-1 h-1 bg-surface/50 rounded-sm cursor-pointer";

/// NumberSlider fill bar (accent-coloured progress).
pub const SLIDER_FILL: &str =
    "absolute inset-y-0 left-0 rounded-sm bg-accent transition-[width] duration-75";

/// NumberSlider draggable thumb.
pub const SLIDER_THUMB: &str = "absolute top-1/2 -translate-y-1/2 w-1 h-4 rounded-xs bg-accent cursor-pointer transition-[left] duration-75";

/// NumberSlider numeric readout.
pub const SLIDER_READOUT: &str = "text-xs text-fg font-mono tabular-nums w-8 text-right shrink-0";

/// NumberSlider arrow stepper pill container.
pub const SLIDER_STEPPER: &str =
    "flex flex-col rounded border border-border overflow-hidden shrink-0";

/// NumberSlider stepper button (up/down arrow).
pub const SLIDER_STEP_BTN: &str =
    "flex items-center justify-center px-1 py-0.5 text-subtle hover:text-fg hover:bg-accent/10 transition-colors";

// ── Notifications / Toasts ────────────────────────────────────────────────

/// Bottom-centre floating notification stack.
pub const TOAST_STACK: &str = "fixed bottom-4 left-1/2 -translate-x-1/2 z-[70] flex flex-col items-center gap-2 pointer-events-none max-w-[calc(100vw-2rem)]";

/// Neutral informational toast pill.
pub const TOAST_INFO: &str = "pointer-events-auto flex items-center gap-2.5 rounded-xl border border-border bg-panel/95 px-3.5 py-2 text-xs text-fg shadow-xl backdrop-blur-md animate-toast-in";

/// Positive confirmation toast pill (save, export, up to date).
pub const TOAST_SUCCESS: &str = "pointer-events-auto flex items-center gap-2.5 rounded-xl border border-green/45 bg-panel/95 px-3.5 py-2 text-xs text-fg shadow-xl backdrop-blur-md animate-toast-in";

/// Highlighted update-available toast pill with subtle accent framing.
pub const TOAST_UPDATE: &str = "pointer-events-auto flex items-center gap-2.5 rounded-xl border border-accent/60 bg-panel/95 px-3.5 py-2 text-xs text-fg shadow-xl ring-1 ring-accent/20 backdrop-blur-md animate-toast-in";

/// Error toast pill with red border and readable foreground copy.
pub const TOAST_ERROR: &str = "pointer-events-auto flex items-center gap-2.5 rounded-xl border border-red/55 bg-panel/95 px-3.5 py-2 text-xs text-fg shadow-xl backdrop-blur-md animate-toast-in";

/// Inline primary action button inside an actionable toast (e.g. Install update).
pub const TOAST_ACTION_BTN: &str = "ml-1 inline-flex items-center justify-center h-6 px-2.5 text-[11px] font-medium rounded-md border border-accent/80 bg-accent/15 text-accent hover:bg-accent/25 transition-colors shrink-0 whitespace-nowrap cursor-pointer";

/// Compact dismiss (`×`) button on errors and actionable toasts.
pub const TOAST_DISMISS_BTN: &str = "inline-flex items-center justify-center w-5 h-5 -mr-1 rounded-md text-subtle hover:text-fg hover:bg-surface/60 transition-colors shrink-0 cursor-pointer";
