//! Browser persistence for settings and the autosaved drawing. The desktop
//! app uses Tauri commands for these; the browser keeps them in localStorage.

use crate::ui::panel_zone::PanelZone;

const SETTINGS_KEY: &str = "inskea.settings";
const AUTOSAVE_KEY: &str = "inskea.autosave";
const CATALOGUE_KEY: &str = "inskea.catalogue";
const LAST_SEEN_VERSION_KEY: &str = "inskea.last_seen_version";
const PANEL_ZONES_KEY: &str = "inskea.panel_zones";

fn local_storage() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok().flatten()
}

fn get_str(key: &str) -> Option<String> {
    local_storage()?.get_item(key).ok().flatten()
}

fn set_str(key: &str, value: &str) -> bool {
    local_storage()
        .and_then(|storage| storage.set_item(key, value).ok())
        .is_some()
}

pub fn load_settings() -> Option<String> {
    get_str(SETTINGS_KEY)
}

pub fn save_settings(content: &str) {
    let _ = set_str(SETTINGS_KEY, content);
}

pub fn load_autosave() -> Option<String> {
    get_str(AUTOSAVE_KEY)
}

/// Returns false when the browser refused the write (quota, private mode), so
/// callers must not treat the drawing as safely stored.
pub fn save_autosave(content: &str) -> bool {
    set_str(AUTOSAVE_KEY, content)
}

pub fn clear_autosave() {
    if let Some(storage) = local_storage() {
        let _ = storage.remove_item(AUTOSAVE_KEY);
    }
}

/// The browser's global-catalogue blob, or `None` before the first save.
pub fn load_catalogue() -> Option<String> {
    get_str(CATALOGUE_KEY)
}

/// Returns false when the browser refused the write.
pub fn save_catalogue(content: &str) -> bool {
    set_str(CATALOGUE_KEY, content)
}

/// The version of the app the user last saw the What's New modal for.
pub fn load_last_seen_version() -> Option<String> {
    get_str(LAST_SEEN_VERSION_KEY)
}

/// Save the current app version as the last seen version.
pub fn save_last_seen_version(version: &str) {
    let _ = set_str(LAST_SEEN_VERSION_KEY, version);
}

#[derive(serde::Deserialize)]
#[serde(untagged)]
enum StoredPanelZones {
    Triple(PanelZone, PanelZone, PanelZone),
    Pair(PanelZone, PanelZone),
}

/// Loads the persisted panel zones (tools_zone, shapes_zone, toolbar_zone) from browser storage.
pub fn load_panel_zones() -> Option<(PanelZone, PanelZone, PanelZone)> {
    let raw = get_str(PANEL_ZONES_KEY)?;
    match serde_json::from_str::<StoredPanelZones>(&raw).ok()? {
        StoredPanelZones::Triple(tz, sz, tb) => Some((tz, sz, tb)),
        StoredPanelZones::Pair(tz, sz) => Some((tz, sz, PanelZone::Top)),
    }
}

/// Persists the panel zones to browser storage.
pub fn save_panel_zones(tools: PanelZone, shapes: PanelZone, toolbar: PanelZone) {
    if let Ok(serialized) = serde_json::to_string(&(tools, shapes, toolbar)) {
        let _ = set_str(PANEL_ZONES_KEY, &serialized);
    }
}
