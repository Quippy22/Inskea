//! GitHub release checks and in-place self-update helpers.
//!
//! Queries the latest GitHub release for `Quippy22/Inskea` (or npm when
//! installed globally via npm), compares its tag against the running crate
//! version, and either installs the update in place or opens the release page.

mod npm;
mod package;

use std::env;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::setup::{http_agent, update_staging_dir};
use npm::{can_npm_update, is_npm_installation, try_npm_update};
use package::{
    can_install_asset, is_windows_nsis_installation, spawn_windows_installer, try_install_package,
    STAGED_WINDOWS_INSTALLER,
};

const GITHUB_LATEST_RELEASE_URL: &str =
    "https://api.github.com/repos/Quippy22/Inskea/releases/latest";
const GITHUB_LATEST_RELEASE_PAGE: &str = "https://github.com/Quippy22/Inskea/releases/latest";
const NPM_LATEST_VERSION_URL: &str = "https://registry.npmjs.org/inskea/latest";
const NPM_PACKAGE_PAGE: &str = "https://www.npmjs.com/package/inskea";
pub(super) const ALLOWED_GITHUB_PREFIX: &str = "https://github.com/Quippy22/Inskea/";
const ALLOWED_NPM_PREFIX: &str = "https://www.npmjs.com/package/inskea";
pub(super) const USER_AGENT: &str = concat!("Inskea/", env!("CARGO_PKG_VERSION"));

#[derive(Deserialize)]
struct GithubRelease {
    tag_name: String,
    #[serde(default)]
    assets: Vec<GithubAsset>,
}

#[derive(Deserialize)]
struct NpmPackageMeta {
    version: String,
}

#[derive(Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct GithubAsset {
    pub name: String,
    pub browser_download_url: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct UpdateCheck {
    pub current_version: String,
    pub latest_version: String,
    pub update_available: bool,
    pub release_url: String,
    pub asset_name: Option<String>,
    pub asset_url: Option<String>,
    pub can_install: bool,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateOutcome {
    /// The updated binary is already installed on disk; relaunching switches to it.
    ReadyToRelaunch,
    /// A Windows NSIS installer has been downloaded and will run on relaunch or exit.
    ReadyToInstall,
    OpenedPage,
}

/// Strip a leading `v`/`V` prefix and surrounding whitespace from a tag name.
pub fn normalize_version(raw: &str) -> &str {
    let trimmed = raw.trim();
    trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed)
}

fn parse_semver(version: &str) -> Option<(u64, u64, u64, Option<&str>)> {
    let normalized = normalize_version(version);
    let without_build = normalized.split('+').next()?;
    let (core, prerelease) = match without_build.split_once('-') {
        Some((core, pre)) => (core, Some(pre)),
        None => (without_build, None),
    };
    let mut parts = core.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    let patch = parts.next()?.parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch, prerelease))
}

/// Return `true` when `candidate` is strictly newer than `current`.
pub fn is_newer_version(current: &str, candidate: &str) -> bool {
    let Some((c_maj, c_min, c_pat, c_pre)) = parse_semver(current) else {
        return false;
    };
    let Some((n_maj, n_min, n_pat, n_pre)) = parse_semver(candidate) else {
        return false;
    };
    match (n_maj, n_min, n_pat).cmp(&(c_maj, c_min, c_pat)) {
        std::cmp::Ordering::Greater => true,
        std::cmp::Ordering::Less => false,
        std::cmp::Ordering::Equal => match (c_pre, n_pre) {
            (Some(_), None) => true,
            (None, Some(_)) => false,
            (Some(c), Some(n)) => n > c,
            (None, None) => false,
        },
    }
}

fn has_unsafe_url_tail(rest: &str) -> bool {
    if rest
        .chars()
        .any(|ch| ch.is_whitespace() || ch.is_control() || ch == '\\')
    {
        return true;
    }
    let path = rest.split(['?', '#']).next().unwrap_or(rest);
    path.split('/').any(|seg| {
        seg == ".."
            || seg.eq_ignore_ascii_case("%2e%2e")
            || seg.eq_ignore_ascii_case(".%2e")
            || seg.eq_ignore_ascii_case("%2e.")
    })
}

pub(super) fn is_valid_github_url(url: &str) -> bool {
    let Some(rest) = url.strip_prefix(ALLOWED_GITHUB_PREFIX) else {
        return false;
    };
    !has_unsafe_url_tail(rest)
}

fn is_valid_npm_url(url: &str) -> bool {
    let Some(rest) = url.strip_prefix(ALLOWED_NPM_PREFIX) else {
        return false;
    };
    if !rest.is_empty() && !rest.starts_with(['/', '?', '#']) {
        return false;
    }
    !has_unsafe_url_tail(rest)
}

fn resolve_release_url(url: &str, is_npm: bool) -> &str {
    if is_valid_npm_url(url) || is_valid_github_url(url) {
        url
    } else if is_npm {
        NPM_PACKAGE_PAGE
    } else {
        GITHUB_LATEST_RELEASE_PAGE
    }
}

pub(super) fn is_safe_asset_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_'))
}

pub(super) fn command_exists(program: &str) -> bool {
    let Some(path_var) = env::var_os("PATH") else {
        return false;
    };
    for dir in env::split_paths(&path_var) {
        if dir.join(program).is_file() {
            return true;
        }
        #[cfg(windows)]
        if dir.join(format!("{program}.exe")).is_file() {
            return true;
        }
    }
    false
}

fn is_arch_linux() -> bool {
    Path::new("/etc/arch-release").exists() || command_exists("pacman")
}

fn is_debian_linux() -> bool {
    Path::new("/etc/debian_version").exists() || command_exists("dpkg")
}

/// Whether the running executable lives in a directory writable by the current
/// user (so its binary can be atomically replaced in place without root).
pub(super) fn can_overwrite_current_exe() -> bool {
    let Ok(exe) = env::current_exe().and_then(fs::canonicalize) else {
        return false;
    };
    let Some(parent) = exe.parent() else {
        return false;
    };
    let probe = parent.join(format!(".inskea-write-probe-{}", std::process::id()));
    match fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
    {
        Ok(_) => {
            let _ = fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

/// Pick the release asset that matches the given platform and installation kind.
///
/// On Windows, NSIS installations select `*-setup.exe` while standalone/portable
/// `.exe` downloads select the standalone `.exe` binary so in-place updates
/// overwrite the running `.exe` instead of installing a separate NSIS copy.
pub fn select_asset_for_platform<'a>(
    assets: &'a [GithubAsset],
    os: &str,
    arch: &str,
    arch_linux: bool,
    debian_linux: bool,
    windows_nsis: bool,
) -> Option<&'a GithubAsset> {
    let valid_assets: Vec<&GithubAsset> = assets
        .iter()
        .filter(|a| is_safe_asset_name(&a.name) && is_valid_github_url(&a.browser_download_url))
        .collect();

    match os {
        "windows" => {
            if windows_nsis {
                valid_assets
                    .into_iter()
                    .find(|a| a.name.to_ascii_lowercase().ends_with("-setup.exe"))
            } else {
                valid_assets.into_iter().find(|a| {
                    let lower = a.name.to_ascii_lowercase();
                    lower.ends_with(".exe") && !lower.ends_with("-setup.exe")
                })
            }
        }
        "linux" => {
            let find_arch = || {
                valid_assets.iter().copied().find(|a| {
                    let lower = a.name.to_ascii_lowercase();
                    lower.ends_with(".pkg.tar.zst") && !lower.contains("-debug-")
                })
            };
            if arch_linux {
                if let Some(asset) = find_arch() {
                    return Some(asset);
                }
            }
            if debian_linux {
                if let Some(asset) = valid_assets
                    .iter()
                    .copied()
                    .find(|a| a.name.to_ascii_lowercase().ends_with(".deb"))
                {
                    return Some(asset);
                }
            }
            // Fallback to the Arch bundle if `tar` is available for in-place binary extraction.
            find_arch()
        }
        "macos" => {
            let suffix = match arch {
                "aarch64" => "_aarch64.dmg",
                "x86_64" => "_x64.dmg",
                _ => return None,
            };
            valid_assets
                .into_iter()
                .find(|asset| asset.name.to_ascii_lowercase().ends_with(suffix))
        }
        _ => None,
    }
}

fn fetch_json<T: serde::de::DeserializeOwned>(
    agent: &ureq::Agent,
    url: &str,
    accept: &str,
    label: &str,
) -> Result<T, String> {
    let mut resp = agent
        .get(url)
        .header("Accept", accept)
        .header("User-Agent", USER_AGENT)
        .call()
        .map_err(|e| format!("request failed: {e}"))?;
    let body = resp
        .body_mut()
        .read_to_string()
        .map_err(|e| format!("failed to read response: {e}"))?;
    serde_json::from_str(&body).map_err(|e| format!("invalid {label} JSON: {e}"))
}

/// Fetch the latest version and compare it with the running version.
pub fn check_for_update() -> Result<UpdateCheck, String> {
    let agent = http_agent(Duration::from_secs(15));
    let current_version = env!("CARGO_PKG_VERSION").to_string();

    if is_npm_installation() {
        let meta: NpmPackageMeta =
            fetch_json(&agent, NPM_LATEST_VERSION_URL, "application/json", "npm")?;
        let latest_version = normalize_version(&meta.version).to_string();
        let update_available = is_newer_version(&current_version, &latest_version);

        return Ok(UpdateCheck {
            current_version,
            latest_version,
            update_available,
            release_url: NPM_PACKAGE_PAGE.to_string(),
            asset_name: None,
            asset_url: None,
            can_install: can_npm_update(),
        });
    }

    let release: GithubRelease = fetch_json(
        &agent,
        GITHUB_LATEST_RELEASE_URL,
        "application/vnd.github+json",
        "release",
    )?;
    let latest_version = normalize_version(&release.tag_name).to_string();
    let update_available = is_newer_version(&current_version, &latest_version);

    let windows_nsis = is_windows_nsis_installation();
    let selected = select_asset_for_platform(
        &release.assets,
        env::consts::OS,
        env::consts::ARCH,
        is_arch_linux(),
        is_debian_linux(),
        windows_nsis,
    );
    let can_install = selected
        .map(|asset| can_install_asset(&asset.name, windows_nsis))
        .unwrap_or(false);

    Ok(UpdateCheck {
        current_version,
        latest_version,
        update_available,
        release_url: GITHUB_LATEST_RELEASE_PAGE.to_string(),
        asset_name: selected.map(|a| a.name.clone()),
        asset_url: selected.map(|a| a.browser_download_url.clone()),
        can_install,
    })
}

/// Open the release or npm package page in the system browser.
pub fn open_release_url(url: &str) -> Result<(), String> {
    let target = resolve_release_url(url, is_npm_installation());

    #[cfg(target_os = "windows")]
    let mut cmd = {
        let mut c = Command::new("rundll32");
        c.args(["url.dll,FileProtocolHandler", target]);
        c
    };

    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut c = Command::new("open");
        c.arg(target);
        c
    };

    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let mut cmd = {
        let mut c = Command::new("xdg-open");
        c.arg(target);
        c
    };

    cmd.spawn()
        .map(|_| ())
        .map_err(|e| format!("failed to open release page: {e}"))
}

/// Install the update in place if supported, otherwise open its release page.
pub fn install_or_open(
    app_handle: &tauri::AppHandle,
    release_url: &str,
    asset_name: Option<&str>,
    asset_url: Option<&str>,
) -> Result<UpdateOutcome, String> {
    let staging_dir = update_staging_dir(app_handle).ok();

    if is_npm_installation() {
        match try_npm_update(staging_dir.as_deref()) {
            Ok(outcome) => return Ok(outcome),
            Err(err) => {
                log::warn!("npm update failed, opening npm package page instead: {err}");
                open_release_url(release_url)?;
                return Ok(UpdateOutcome::OpenedPage);
            }
        }
    }

    let windows_nsis = is_windows_nsis_installation();
    if let (Some(name), Some(url)) = (asset_name, asset_url) {
        if can_install_asset(name, windows_nsis) {
            match update_staging_dir(app_handle)
                .and_then(|dir| try_install_package(&dir, name, url, windows_nsis))
            {
                Ok(outcome) => return Ok(outcome),
                Err(err) => {
                    log::warn!("direct update install failed, opening release page instead: {err}");
                }
            }
        }
    }

    open_release_url(release_url)?;
    Ok(UpdateOutcome::OpenedPage)
}

/// Best-effort cleanup of leftover relocated executables and staged update
/// packages from previous runs. Called from startup background setup.
pub fn cleanup_stale_files(app_handle: &tauri::AppHandle) {
    let staging_dir = update_staging_dir(app_handle).ok();
    package::cleanup_stale_files(staging_dir.as_deref());
}

/// Run a staged Windows NSIS installer in passive update mode (without `/R`)
/// when the user chose to defer installation until app exit.
pub fn run_pending_on_exit() {
    let staged = {
        let mut guard = STAGED_WINDOWS_INSTALLER
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.take()
    };

    if let Some(installer) = staged {
        if let Err(err) = spawn_windows_installer(&installer, false) {
            log::error!(
                "failed to launch staged installer {} on exit: {err}",
                installer.installer_path.display()
            );
        }
    }
}

/// Restart into the newly installed version. On Windows NSIS installs, runs the
/// staged NSIS installer in passive update-and-relaunch mode (`/P /UPDATE /R`)
/// targeting the existing install directory and exits cleanly.
pub fn relaunch(app_handle: &tauri::AppHandle) -> Result<(), String> {
    let staged = {
        let mut guard = match STAGED_WINDOWS_INSTALLER.lock() {
            Ok(guard) => guard,
            Err(poisoned) => {
                log::warn!("staged Windows installer mutex was poisoned; recovering");
                poisoned.into_inner()
            }
        };
        guard.take()
    };

    if let Some(installer) = staged {
        if let Err(err) = spawn_windows_installer(&installer, true) {
            log::error!(
                "failed to launch staged installer {}: {err}",
                installer.installer_path.display()
            );
            let mut guard = STAGED_WINDOWS_INSTALLER
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            *guard = Some(installer);
            return Err(format!("failed to launch staged installer: {err}"));
        }
        app_handle.exit(0);
        return Ok(());
    }

    app_handle.restart();
}

#[cfg(test)]
mod tests {
    use super::npm::{can_npm_update_for_os, is_npm_path};
    use super::package::{
        can_install_windows_asset, cleanup_stale_files_in_dir, format_nsis_installer_args,
        is_nsis_install_dir, replace_exe_in_place, strip_windows_verbatim_prefix,
        validate_pe_binary,
    };
    use super::{
        is_newer_version, is_safe_asset_name, is_valid_github_url, is_valid_npm_url,
        normalize_version, resolve_release_url, select_asset_for_platform, GithubAsset,
        GITHUB_LATEST_RELEASE_PAGE, NPM_PACKAGE_PAGE,
    };
    use std::fs;
    use std::path::{Path, PathBuf};

    fn unique_temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "inskea-updater-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn detects_npm_installation_paths() {
        assert!(is_npm_path(Path::new(
            "/usr/local/lib/node_modules/@quippy/inskea-linux-x64/bin/inskea"
        )));
        assert!(is_npm_path(Path::new(
            "/home/user/.nvm/versions/node/v20.0.0/lib/node_modules/inskea/bin/inskea"
        )));
        assert!(is_npm_path(Path::new(
            "/home/user/.npm/_npx/1234/bin/inskea"
        )));
        assert!(is_npm_path(Path::new(
            "C:\\Users\\User\\AppData\\Roaming\\npm\\node_modules\\@quippy\\inskea-win32-x64\\bin\\inskea.exe"
        )));
        assert!(!is_npm_path(Path::new("/usr/bin/inskea")));
        assert!(!is_npm_path(Path::new(
            "C:\\Program Files\\Inskea\\Inskea.exe"
        )));
        // Arbitrary substrings that are not actual path components must not match.
        assert!(!is_npm_path(Path::new(
            "/home/user/my_node_modules_backup/inskea"
        )));
        assert!(!is_npm_path(Path::new("/home/user/project.npmrc/inskea")));
        assert!(!is_npm_path(Path::new("/home/user/not.npm/inskea")));
    }

    #[test]
    fn npm_can_install_matches_supported_platforms() {
        assert!(!can_npm_update_for_os("macos", true, || true));
        assert!(!can_npm_update_for_os("windows", false, || true));
        assert!(can_npm_update_for_os("windows", true, || false));
        assert!(can_npm_update_for_os("linux", true, || true));
        assert!(!can_npm_update_for_os("linux", true, || false));
    }

    #[test]
    fn normalizes_leading_v_prefix() {
        assert_eq!(normalize_version("v2.0.0"), "2.0.0");
        assert_eq!(normalize_version("V1.7.1"), "1.7.1");
        assert_eq!(normalize_version(" 2.1.0 "), "2.1.0");
    }

    #[test]
    fn compares_semantic_versions() {
        assert!(is_newer_version("2.0.0", "v2.0.1"));
        assert!(is_newer_version("2.0.0", "2.1.0"));
        assert!(is_newer_version("1.9.9", "2.0.0"));
        assert!(is_newer_version("2.0.0-alpha.1", "2.0.0"));
        assert!(!is_newer_version("2.0.0", "2.0.0"));
        assert!(!is_newer_version("2.0.0", "v1.7.1"));
        assert!(!is_newer_version("2.0.0", "2.0.0-rc.1"));
    }

    #[test]
    fn validates_asset_names_and_urls() {
        assert!(is_safe_asset_name("inskea-2.0.0-1-x86_64.pkg.tar.zst"));
        assert!(is_safe_asset_name("Inskea_2.0.0_x64-setup.exe"));
        assert!(is_safe_asset_name("inskea.exe"));
        assert!(!is_safe_asset_name("../escape.exe"));
        assert!(!is_safe_asset_name("bad/name.deb"));

        assert!(is_valid_github_url(
            "https://github.com/Quippy22/Inskea/releases/tag/v2.0.0"
        ));
        assert!(!is_valid_github_url("https://example.com/evil.exe"));
        assert!(!is_valid_github_url(
            "https://github.com/Quippy22/Inskea/../../evil/repo"
        ));
        assert!(!is_valid_github_url(
            "https://github.com/Quippy22/Inskea/%2e%2e/evil"
        ));
        assert!(!is_valid_github_url(
            "https://github.com/Quippy22/Inskea/releases\\..\\evil"
        ));

        assert!(is_valid_npm_url("https://www.npmjs.com/package/inskea"));
        assert!(is_valid_npm_url(
            "https://www.npmjs.com/package/inskea/v/3.5.0"
        ));
        assert!(is_valid_npm_url(
            "https://www.npmjs.com/package/inskea?activeTab=versions"
        ));
        assert!(is_valid_npm_url(
            "https://www.npmjs.com/package/inskea#readme"
        ));
        assert!(!is_valid_npm_url(
            "https://www.npmjs.com/package/inskea-malicious"
        ));
        assert!(!is_valid_npm_url(
            "https://www.npmjs.com/package/inskea/../evil"
        ));
        assert!(!is_valid_npm_url("https://example.com/evil.exe"));
    }

    #[test]
    fn release_url_fallback_matches_install_kind() {
        assert_eq!(
            resolve_release_url("https://evil.example/payload", false),
            GITHUB_LATEST_RELEASE_PAGE
        );
        assert_eq!(
            resolve_release_url("https://evil.example/payload", true),
            NPM_PACKAGE_PAGE
        );
        assert_eq!(
            resolve_release_url(
                "https://github.com/Quippy22/Inskea/releases/tag/v3.5.0",
                false
            ),
            "https://github.com/Quippy22/Inskea/releases/tag/v3.5.0"
        );
    }

    #[test]
    fn selects_matching_platform_assets_and_skips_debug_packages() {
        let assets = vec![
            GithubAsset {
                name: "inskea-debug-2.0.0-1-x86_64.pkg.tar.zst".into(),
                browser_download_url:
                    "https://github.com/Quippy22/Inskea/releases/download/v2.0.0/inskea-debug-2.0.0-1-x86_64.pkg.tar.zst".into(),
            },
            GithubAsset {
                name: "inskea-2.0.0-1-x86_64.pkg.tar.zst".into(),
                browser_download_url:
                    "https://github.com/Quippy22/Inskea/releases/download/v2.0.0/inskea-2.0.0-1-x86_64.pkg.tar.zst".into(),
            },
            GithubAsset {
                name: "Inskea_2.0.0_amd64.deb".into(),
                browser_download_url:
                    "https://github.com/Quippy22/Inskea/releases/download/v2.0.0/Inskea_2.0.0_amd64.deb".into(),
            },
            GithubAsset {
                name: "Inskea_2.0.0_x64-setup.exe".into(),
                browser_download_url:
                    "https://github.com/Quippy22/Inskea/releases/download/v2.0.0/Inskea_2.0.0_x64-setup.exe".into(),
            },
            GithubAsset {
                name: "inskea.exe".into(),
                browser_download_url:
                    "https://github.com/Quippy22/Inskea/releases/download/v2.0.0/inskea.exe".into(),
            },
            GithubAsset {
                name: "Inskea_2.0.0_aarch64.dmg".into(),
                browser_download_url:
                    "https://github.com/Quippy22/Inskea/releases/download/v2.0.0/Inskea_2.0.0_aarch64.dmg".into(),
            },
            GithubAsset {
                name: "Inskea_2.0.0_x64.dmg".into(),
                browser_download_url:
                    "https://github.com/Quippy22/Inskea/releases/download/v2.0.0/Inskea_2.0.0_x64.dmg".into(),
            },
        ];

        assert_eq!(
            select_asset_for_platform(&assets, "linux", "x86_64", true, false, false)
                .map(|a| a.name.as_str()),
            Some("inskea-2.0.0-1-x86_64.pkg.tar.zst")
        );
        assert_eq!(
            select_asset_for_platform(&assets, "linux", "x86_64", false, true, false)
                .map(|a| a.name.as_str()),
            Some("Inskea_2.0.0_amd64.deb")
        );
        // NSIS Windows installation picks the NSIS setup executable.
        assert_eq!(
            select_asset_for_platform(&assets, "windows", "x86_64", false, false, true)
                .map(|a| a.name.as_str()),
            Some("Inskea_2.0.0_x64-setup.exe")
        );
        // Standalone Windows .exe picks the portable executable, not the NSIS setup.
        assert_eq!(
            select_asset_for_platform(&assets, "windows", "x86_64", false, false, false)
                .map(|a| a.name.as_str()),
            Some("inskea.exe")
        );
        // Standalone Windows .exe does not fall back to -setup.exe when no portable exe exists.
        let setup_only = vec![assets[3].clone()];
        assert_eq!(
            select_asset_for_platform(&setup_only, "windows", "x86_64", false, false, false),
            None
        );
        assert_eq!(
            select_asset_for_platform(&assets, "macos", "aarch64", false, false, false),
            Some(&assets[5])
        );
        assert_eq!(
            select_asset_for_platform(&assets, "macos", "x86_64", false, false, false)
                .map(|a| a.name.as_str()),
            Some("Inskea_2.0.0_x64.dmg")
        );
    }

    #[test]
    fn windows_can_install_matches_install_kind_and_writability() {
        assert!(can_install_windows_asset(
            "Inskea_3.5.1_x64-setup.exe",
            true,
            false
        ));
        assert!(!can_install_windows_asset("inskea.exe", true, true));
        assert!(can_install_windows_asset("inskea.exe", false, true));
        assert!(!can_install_windows_asset("inskea.exe", false, false));
        assert!(!can_install_windows_asset(
            "Inskea_3.5.1_x64-setup.exe",
            false,
            true
        ));
    }

    #[test]
    fn distinguishes_nsis_install_dirs_from_portable_folders() {
        let root = unique_temp_dir("nsis-detect");

        // Portable download folder: no uninstall.exe.
        let downloads = root.join("Downloads");
        fs::create_dir_all(&downloads).unwrap();
        assert!(!is_nsis_install_dir(&downloads));

        // Stray uninstall.exe in Downloads without Inskea fonts or Inskea dir name.
        fs::write(downloads.join("uninstall.exe"), b"MZ").unwrap();
        assert!(!is_nsis_install_dir(&downloads));

        // Custom-named NSIS folder with uninstall.exe + bundled font.
        let custom_nsis = root.join("MyDrawingApp");
        fs::create_dir_all(custom_nsis.join("fonts")).unwrap();
        fs::write(custom_nsis.join("uninstall.exe"), b"MZ").unwrap();
        fs::write(
            custom_nsis.join("fonts").join("Cabin-Variable.ttf"),
            b"font",
        )
        .unwrap();
        assert!(is_nsis_install_dir(&custom_nsis));

        // Standard Inskea NSIS folder with uninstall.exe.
        let std_nsis = root.join("Inskea");
        fs::create_dir_all(&std_nsis).unwrap();
        fs::write(std_nsis.join("uninstall.exe"), b"MZ").unwrap();
        assert!(is_nsis_install_dir(&std_nsis));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn strips_windows_verbatim_prefixes() {
        assert_eq!(
            strip_windows_verbatim_prefix(Path::new(r"\\?\C:\Users\Alice\Inskea")),
            PathBuf::from(r"C:\Users\Alice\Inskea")
        );
        assert_eq!(
            strip_windows_verbatim_prefix(Path::new(r"\\?\UNC\server\share\Inskea")),
            PathBuf::from(r"\\server\share\Inskea")
        );
        assert_eq!(
            strip_windows_verbatim_prefix(Path::new(r"C:\Users\Alice\Inskea")),
            PathBuf::from(r"C:\Users\Alice\Inskea")
        );
    }

    #[test]
    fn formats_nsis_installer_args_with_unquoted_install_dir_last() {
        assert_eq!(format_nsis_installer_args(true, None), "/P /UPDATE /R");
        assert_eq!(format_nsis_installer_args(false, None), "/P /UPDATE");
        assert_eq!(
            format_nsis_installer_args(
                true,
                Some(Path::new(r"\\?\C:\Users\Alice Smith\AppData\Local\Inskea\"))
            ),
            r"/P /UPDATE /R /D=C:\Users\Alice Smith\AppData\Local\Inskea"
        );
        assert_eq!(
            format_nsis_installer_args(false, Some(Path::new(r"D:\My Apps\Inskea"))),
            r"/P /UPDATE /D=D:\My Apps\Inskea"
        );
    }

    #[test]
    fn replace_exe_in_place_updates_target_and_relocates_old_binary() {
        let root = unique_temp_dir("self-replace");
        let app_dir = root.join("Downloads");
        let staging_dir = root.join("staging");
        fs::create_dir_all(&app_dir).unwrap();
        fs::create_dir_all(&staging_dir).unwrap();

        let current_exe = app_dir.join("inskea.exe");
        let downloaded = staging_dir.join("inskea.exe");
        fs::write(&current_exe, b"MZ-old-version").unwrap();
        fs::write(&downloaded, b"MZ-new-version").unwrap();

        let old_path = replace_exe_in_place(&current_exe, &downloaded, &staging_dir, 4242).unwrap();
        assert_eq!(fs::read(&current_exe).unwrap(), b"MZ-new-version");
        assert_eq!(fs::read(&old_path).unwrap(), b"MZ-old-version");
        // Relocated into staging_dir so Downloads stays clean.
        assert_eq!(old_path.parent(), Some(staging_dir.as_path()));
        assert_eq!(fs::read_dir(&app_dir).unwrap().count(), 1);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn replace_exe_in_place_rejects_invalid_pe_without_touching_current_exe() {
        let root = unique_temp_dir("invalid-pe");
        let app_dir = root.join("Downloads");
        let staging_dir = root.join("staging");
        fs::create_dir_all(&app_dir).unwrap();
        fs::create_dir_all(&staging_dir).unwrap();

        let current_exe = app_dir.join("inskea.exe");
        let bad_download = staging_dir.join("inskea.exe");
        fs::write(&current_exe, b"MZ-old-version").unwrap();
        fs::write(&bad_download, b"<html>404 Not Found</html>").unwrap();

        assert!(validate_pe_binary(&bad_download).is_err());
        assert!(replace_exe_in_place(&current_exe, &bad_download, &staging_dir, 4242).is_err());
        assert_eq!(fs::read(&current_exe).unwrap(), b"MZ-old-version");

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn cleanup_stale_files_removes_only_update_artifacts() {
        let root = unique_temp_dir("cleanup");
        let app_dir = root.join("Downloads");
        let staging_dir = root.join("staging");
        fs::create_dir_all(&app_dir).unwrap();
        fs::create_dir_all(&staging_dir).unwrap();

        fs::write(app_dir.join("inskea.exe"), b"MZ").unwrap();
        fs::write(app_dir.join(".inskea-old-999.exe"), b"MZ").unwrap();
        fs::write(app_dir.join(".inskea-update-999.tmp"), b"MZ").unwrap();
        fs::write(app_dir.join("drawing.skea"), b"{}").unwrap();

        fs::write(staging_dir.join(".inskea-old-999.exe"), b"MZ").unwrap();
        fs::write(staging_dir.join("Inskea_3.5.1_x64-setup.exe"), b"MZ").unwrap();
        fs::write(staging_dir.join(".inskea.exe.999.part"), b"MZ").unwrap();
        fs::write(staging_dir.join("keep.txt"), b"ok").unwrap();

        cleanup_stale_files_in_dir(&app_dir, false);
        cleanup_stale_files_in_dir(&staging_dir, true);

        assert!(app_dir.join("inskea.exe").exists());
        assert!(app_dir.join("drawing.skea").exists());
        assert!(!app_dir.join(".inskea-old-999.exe").exists());
        assert!(!app_dir.join(".inskea-update-999.tmp").exists());

        assert!(staging_dir.join("keep.txt").exists());
        assert!(!staging_dir.join(".inskea-old-999.exe").exists());
        assert!(!staging_dir.join("Inskea_3.5.1_x64-setup.exe").exists());
        assert!(!staging_dir.join(".inskea.exe.999.part").exists());

        let _ = fs::remove_dir_all(&root);
    }
}
