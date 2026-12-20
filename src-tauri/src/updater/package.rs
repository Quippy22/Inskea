use std::env;
use std::fs;
#[cfg(any(target_os = "windows", test))]
use std::io::Read;
use std::path::{Path, PathBuf};
#[cfg(target_os = "linux")]
use std::process::Command;
use std::sync::Mutex;
use std::time::Duration;

use crate::fs_ops::rename_replace;
use crate::setup::{ensure_private_dir, http_agent};

#[cfg(target_os = "linux")]
use super::command_exists;
use super::{
    can_overwrite_current_exe, is_safe_asset_name, is_valid_github_url, UpdateOutcome, USER_AGENT,
};

const OLD_EXE_PREFIX: &str = ".inskea-old-";
const TEMP_UPDATE_PREFIX: &str = ".inskea-update-";

/// A downloaded Windows NSIS installer waiting to run on relaunch or app exit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct StagedWindowsInstaller {
    pub installer_path: PathBuf,
    pub install_dir: Option<PathBuf>,
}

/// Staged Windows NSIS installer waiting to run when the app exits or relaunches.
pub(super) static STAGED_WINDOWS_INSTALLER: Mutex<Option<StagedWindowsInstaller>> =
    Mutex::new(None);

/// Strip a Windows extended-length verbatim prefix (`\\?\` or `\\?\UNC\`) so
/// paths can be passed safely to NSIS (`/D=`) and `npm` (`--prefix`).
pub(super) fn strip_windows_verbatim_prefix(path: &Path) -> PathBuf {
    let raw = path.to_string_lossy();
    if let Some(rest) = raw
        .strip_prefix(r"\\?\UNC\")
        .or_else(|| raw.strip_prefix(r"\\?\unc\"))
    {
        return PathBuf::from(format!(r"\\{rest}"));
    }
    if let Some(rest) = raw.strip_prefix(r"\\?\") {
        return PathBuf::from(rest);
    }
    path.to_path_buf()
}

/// Resolve the current executable path (canonicalized when possible, without
/// a Windows `\\?\` verbatim prefix).
pub(super) fn current_exe_path() -> Option<PathBuf> {
    let exe = env::current_exe().ok()?;
    let resolved = fs::canonicalize(&exe).unwrap_or(exe);
    Some(strip_windows_verbatim_prefix(&resolved))
}

/// Return `true` when `dir` looks like a Tauri NSIS installation directory
/// rather than a folder containing a standalone downloaded `inskea.exe`.
///
/// NSIS installs always write `uninstall.exe` alongside the executable and
/// bundle `fonts/Cabin-Variable.ttf` (or live in an `Inskea` install folder).
#[cfg(any(target_os = "windows", test))]
pub(super) fn is_nsis_install_dir(dir: &Path) -> bool {
    if !dir.join("uninstall.exe").is_file() {
        return false;
    }
    if dir.join("fonts").join("Cabin-Variable.ttf").is_file() {
        return true;
    }
    dir.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.eq_ignore_ascii_case("Inskea"))
}

/// Whether the running Windows binary comes from an NSIS installation.
pub(super) fn is_windows_nsis_installation() -> bool {
    #[cfg(target_os = "windows")]
    {
        current_exe_path()
            .and_then(|exe| exe.parent().map(is_nsis_install_dir))
            .unwrap_or(false)
    }
    #[cfg(not(target_os = "windows"))]
    {
        false
    }
}

#[cfg(any(target_os = "windows", test))]
pub(super) fn can_install_windows_asset(
    asset_name: &str,
    windows_nsis: bool,
    can_overwrite: bool,
) -> bool {
    if !is_safe_asset_name(asset_name) {
        return false;
    }
    let lower = asset_name.to_ascii_lowercase();
    if windows_nsis {
        lower.ends_with("-setup.exe")
    } else {
        lower.ends_with(".exe") && !lower.ends_with("-setup.exe") && can_overwrite
    }
}

pub(super) fn can_install_asset(asset_name: &str, windows_nsis: bool) -> bool {
    if !is_safe_asset_name(asset_name) {
        return false;
    }
    #[cfg(target_os = "windows")]
    {
        can_install_windows_asset(asset_name, windows_nsis, can_overwrite_current_exe())
    }
    #[cfg(target_os = "linux")]
    {
        let _ = windows_nsis;
        let lower = asset_name.to_ascii_lowercase();
        if can_overwrite_current_exe() && command_exists("tar") {
            if lower.ends_with(".pkg.tar.zst") {
                return true;
            }
            if lower.ends_with(".deb") && command_exists("dpkg-deb") {
                return true;
            }
        }
        if !command_exists("pkexec") {
            return false;
        }
        if lower.ends_with(".pkg.tar.zst") {
            command_exists("pacman")
        } else if lower.ends_with(".deb") {
            command_exists("apt-get") || command_exists("dpkg")
        } else {
            false
        }
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        let _ = (asset_name, windows_nsis);
        false
    }
}

/// Format the NSIS command-line parameters for passive update mode.
///
/// Per NSIS rules, `/D=<dir>` must be the final argument and must not be
/// wrapped in quotes even when `<dir>` contains spaces.
#[cfg(any(target_os = "windows", test))]
pub(super) fn format_nsis_installer_args(relaunch: bool, install_dir: Option<&Path>) -> String {
    let mut args = if relaunch {
        String::from("/P /UPDATE /R")
    } else {
        String::from("/P /UPDATE")
    };
    if let Some(dir) = install_dir {
        let cleaned = strip_windows_verbatim_prefix(dir);
        let raw = cleaned.to_string_lossy();
        let trimmed = if raw.len() > 3 {
            raw.trim_end_matches(['\\', '/'])
        } else {
            raw.as_ref()
        };
        if !trimmed.is_empty()
            && !trimmed
                .chars()
                .any(|ch| matches!(ch, '"' | '\0' | '\n' | '\r'))
        {
            args.push_str(" /D=");
            args.push_str(trimmed);
        }
    }
    args
}

/// Launch a staged Windows NSIS installer via `ShellExecuteW` so unquoted `/D=`
/// arguments and optional UAC elevation work reliably.
#[cfg(windows)]
pub(super) fn spawn_windows_installer(
    staged: &StagedWindowsInstaller,
    relaunch: bool,
) -> Result<(), String> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr;
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOW;

    fn to_wide(value: &OsStr) -> Vec<u16> {
        value.encode_wide().chain(std::iter::once(0)).collect()
    }

    let operation = to_wide(OsStr::new("open"));
    let file = to_wide(staged.installer_path.as_os_str());
    let params = format_nsis_installer_args(relaunch, staged.install_dir.as_deref());
    let params_wide = to_wide(OsStr::new(&params));

    let result = unsafe {
        ShellExecuteW(
            ptr::null_mut(),
            operation.as_ptr(),
            file.as_ptr(),
            params_wide.as_ptr(),
            ptr::null(),
            SW_SHOW,
        )
    };
    let code = result as isize;
    if code <= 32 {
        return Err(format!("ShellExecuteW failed with code {code}"));
    }
    Ok(())
}

#[cfg(not(windows))]
pub(super) fn spawn_windows_installer(
    _staged: &StagedWindowsInstaller,
    _relaunch: bool,
) -> Result<(), String> {
    Err("Windows installer is only supported on Windows".into())
}

/// Sanity-check that a downloaded Windows `.exe` starts with the PE `MZ` magic.
#[cfg(any(target_os = "windows", test))]
pub(super) fn validate_pe_binary(path: &Path) -> Result<(), String> {
    let mut file =
        fs::File::open(path).map_err(|e| format!("failed to open downloaded binary: {e}"))?;
    let mut magic = [0u8; 2];
    file.read_exact(&mut magic)
        .map_err(|_| "downloaded Windows update is truncated or empty".to_string())?;
    if &magic != b"MZ" {
        return Err("downloaded Windows update is not a valid executable".into());
    }
    Ok(())
}

/// Move a running executable out of its path so a replacement can be placed at
/// the original path. Prefers moving into `staging_dir` (same volume leaves no
/// clutter in Downloads/Desktop), falling back to a hidden sibling file.
#[cfg(any(target_os = "windows", test))]
pub(super) fn relocate_exe_for_update(
    current_exe: &Path,
    staging_dir: Option<&Path>,
    pid: u32,
) -> Result<PathBuf, String> {
    let parent = current_exe
        .parent()
        .ok_or_else(|| "executable has no parent directory".to_string())?;
    let old_name = format!("{OLD_EXE_PREFIX}{pid}.exe");

    if let Some(stage) = staging_dir {
        let _ = ensure_private_dir(stage);
        let staged_old = stage.join(&old_name);
        let _ = fs::remove_file(&staged_old);
        if fs::rename(current_exe, &staged_old).is_ok() {
            return Ok(staged_old);
        }
    }

    let sibling_old = parent.join(&old_name);
    let _ = fs::remove_file(&sibling_old);
    fs::rename(current_exe, &sibling_old)
        .map_err(|e| format!("failed to relocate running executable: {e}"))?;
    Ok(sibling_old)
}

/// Replace a standalone Windows executable in place by copying `new_exe` into a
/// sibling temp file, relocating the running `current_exe`, and moving the new
/// binary into `current_exe` (rolling back if the final rename fails).
#[cfg(any(target_os = "windows", test))]
pub(super) fn replace_exe_in_place(
    current_exe: &Path,
    new_exe: &Path,
    staging_dir: &Path,
    pid: u32,
) -> Result<PathBuf, String> {
    validate_pe_binary(new_exe)?;

    let parent = current_exe
        .parent()
        .ok_or_else(|| "executable has no parent directory".to_string())?;
    let temp_new = parent.join(format!("{TEMP_UPDATE_PREFIX}{pid}.tmp"));
    let _ = fs::remove_file(&temp_new);

    fs::copy(new_exe, &temp_new).map_err(|e| {
        let _ = fs::remove_file(&temp_new);
        format!("failed to stage updated executable: {e}")
    })?;

    let old_exe = match relocate_exe_for_update(current_exe, Some(staging_dir), pid) {
        Ok(path) => path,
        Err(err) => {
            let _ = fs::remove_file(&temp_new);
            return Err(err);
        }
    };

    if let Err(err) = fs::rename(&temp_new, current_exe) {
        let _ = fs::rename(&old_exe, current_exe);
        let _ = fs::remove_file(&temp_new);
        return Err(format!("failed to replace executable in place: {err}"));
    }

    Ok(old_exe)
}

fn is_stale_update_artifact(file_name: &str, clean_staged_packages: bool) -> bool {
    if file_name.starts_with(OLD_EXE_PREFIX)
        || file_name.starts_with(TEMP_UPDATE_PREFIX)
        || file_name.ends_with(".part")
    {
        return true;
    }
    if clean_staged_packages {
        let lower = file_name.to_ascii_lowercase();
        return lower.ends_with(".exe")
            || lower.ends_with(".deb")
            || lower.ends_with(".pkg.tar.zst");
    }
    false
}

pub(super) fn cleanup_stale_files_in_dir(dir: &Path, clean_staged_packages: bool) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if is_stale_update_artifact(name, clean_staged_packages) {
            let _ = fs::remove_file(&path);
        }
    }
}

/// Remove leftover relocated binaries and staged update downloads from prior runs.
pub(super) fn cleanup_stale_files(staging_dir: Option<&Path>) {
    if let Some(stage) = staging_dir {
        cleanup_stale_files_in_dir(stage, true);
    }
    if let Some(parent) = current_exe_path().and_then(|exe| exe.parent().map(Path::to_path_buf)) {
        cleanup_stale_files_in_dir(&parent, false);
    }
}

fn download_asset(staging_dir: &Path, url: &str, name: &str) -> Result<PathBuf, String> {
    if !is_valid_github_url(url) {
        return Err("refusing to download from an untrusted URL".into());
    }
    if !is_safe_asset_name(name) {
        return Err("invalid asset file name".into());
    }

    ensure_private_dir(staging_dir)?;
    let dest = staging_dir.join(name);
    let tmp = staging_dir.join(format!(".{name}.{}.part", std::process::id()));

    let agent = http_agent(Duration::from_secs(120));
    let mut resp = agent
        .get(url)
        .header("User-Agent", USER_AGENT)
        .call()
        .map_err(|e| format!("download failed: {e}"))?;

    let write_result = (|| -> Result<(), String> {
        let mut out =
            fs::File::create(&tmp).map_err(|e| format!("failed to create temp file: {e}"))?;
        std::io::copy(&mut resp.body_mut().as_reader(), &mut out)
            .map_err(|e| format!("failed to write update package: {e}"))?;
        Ok(())
    })();
    if let Err(err) = write_result {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }

    rename_replace(&tmp, &dest)?;
    Ok(dest)
}

/// Extract `usr/bin/inskea` from a downloaded Linux package and atomically
/// replace the currently running executable on disk.
#[cfg(target_os = "linux")]
fn replace_current_exe_from_package(package_path: &Path, asset_name: &str) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;

    let current_exe = env::current_exe()
        .and_then(fs::canonicalize)
        .map_err(|e| format!("failed to resolve current executable: {e}"))?;
    let parent = current_exe
        .parent()
        .ok_or_else(|| "executable has no parent directory".to_string())?;

    let lower = asset_name.to_ascii_lowercase();
    let bytes = if lower.ends_with(".pkg.tar.zst") {
        let output = Command::new("tar")
            .args(["--zstd", "-xOf"])
            .arg(package_path)
            .arg("usr/bin/inskea")
            .output()
            .map_err(|e| format!("failed to run tar: {e}"))?;
        if !output.status.success() || output.stdout.is_empty() {
            return Err("failed to extract binary from Arch package".into());
        }
        output.stdout
    } else if lower.ends_with(".deb") {
        let tar_stream = Command::new("dpkg-deb")
            .arg("--fsys-tarfile")
            .arg(package_path)
            .output()
            .map_err(|e| format!("failed to read deb archive: {e}"))?;
        if !tar_stream.status.success() {
            return Err("dpkg-deb failed".into());
        }
        let mut child = Command::new("tar")
            .args(["-xOf", "-", "./usr/bin/inskea"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .map_err(|e| format!("failed to spawn tar: {e}"))?;
        if let Some(mut stdin) = child.stdin.take() {
            use std::io::Write;
            let _ = stdin.write_all(&tar_stream.stdout);
        }
        let output = child
            .wait_with_output()
            .map_err(|e| format!("failed to extract binary from deb: {e}"))?;
        if !output.status.success() || output.stdout.is_empty() {
            return Err("failed to extract binary from Debian package".into());
        }
        output.stdout
    } else {
        return Err("unsupported package archive".into());
    };

    let tmp_exe = parent.join(format!("{TEMP_UPDATE_PREFIX}{}.tmp", std::process::id()));
    fs::write(&tmp_exe, &bytes).map_err(|e| format!("failed to write updated binary: {e}"))?;
    fs::set_permissions(&tmp_exe, fs::Permissions::from_mode(0o755)).map_err(|e| {
        let _ = fs::remove_file(&tmp_exe);
        format!("failed to set executable permissions: {e}")
    })?;
    fs::rename(&tmp_exe, &current_exe).map_err(|e| {
        let _ = fs::remove_file(&tmp_exe);
        format!("failed to replace executable in place: {e}")
    })
}

pub(super) fn try_install_package(
    staging_dir: &Path,
    asset_name: &str,
    asset_url: &str,
    windows_nsis: bool,
) -> Result<UpdateOutcome, String> {
    let path = download_asset(staging_dir, asset_url, asset_name)?;
    let lower = asset_name.to_ascii_lowercase();

    #[cfg(target_os = "windows")]
    if lower.ends_with(".exe") {
        if let Err(err) = validate_pe_binary(&path) {
            let _ = fs::remove_file(&path);
            return Err(err);
        }
        if windows_nsis && lower.ends_with("-setup.exe") {
            let install_dir =
                current_exe_path().and_then(|exe| exe.parent().map(Path::to_path_buf));
            let mut staged = STAGED_WINDOWS_INSTALLER
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            *staged = Some(StagedWindowsInstaller {
                installer_path: path,
                install_dir,
            });
            return Ok(UpdateOutcome::ReadyToInstall);
        }
        if !windows_nsis && !lower.ends_with("-setup.exe") {
            let current_exe = current_exe_path()
                .ok_or_else(|| "failed to resolve current executable".to_string())?;
            let result = replace_exe_in_place(&current_exe, &path, staging_dir, std::process::id());
            let _ = fs::remove_file(&path);
            result?;
            return Ok(UpdateOutcome::ReadyToRelaunch);
        }
        let _ = fs::remove_file(&path);
        return Err("downloaded Windows update does not match installation type".into());
    }

    #[cfg(target_os = "linux")]
    {
        let _ = windows_nsis;
        if can_overwrite_current_exe() {
            match replace_current_exe_from_package(&path, asset_name) {
                Ok(()) => {
                    let _ = fs::remove_file(&path);
                    return Ok(UpdateOutcome::ReadyToRelaunch);
                }
                Err(err) => {
                    log::warn!(
                        "in-place executable replacement failed, trying package manager: {err}"
                    );
                }
            }
        }

        let status = if lower.ends_with(".pkg.tar.zst") {
            Command::new("pkexec")
                .args(["pacman", "-U", "--noconfirm"])
                .arg(&path)
                .status()
        } else if lower.ends_with(".deb") {
            if command_exists("apt-get") {
                Command::new("pkexec")
                    .args(["apt-get", "install", "-y", "--reinstall"])
                    .arg(&path)
                    .status()
            } else {
                Command::new("pkexec")
                    .args(["dpkg", "-i"])
                    .arg(&path)
                    .status()
            }
        } else {
            let _ = fs::remove_file(&path);
            return Err("unsupported Linux package format".into());
        };

        let _ = fs::remove_file(&path);
        let status = status.map_err(|e| format!("failed to run package installer: {e}"))?;
        if status.success() {
            return Ok(UpdateOutcome::ReadyToRelaunch);
        }
        Err(format!("installer exited with status {status}"))
    }

    #[cfg(not(target_os = "linux"))]
    {
        let _ = (windows_nsis, lower);
        let _ = fs::remove_file(&path);
        Err("direct installation is not supported on this platform".into())
    }
}
