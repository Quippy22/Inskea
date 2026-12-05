#[cfg(target_os = "linux")]
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::time::Duration;

use crate::fs_ops::rename_replace;
use crate::setup::{ensure_private_dir, http_agent};

use super::{
    can_overwrite_current_exe, command_exists, is_safe_asset_name, is_valid_github_url,
    UpdateOutcome, USER_AGENT,
};

/// Path to a downloaded Windows NSIS installer waiting to run on relaunch.
pub(super) static STAGED_WINDOWS_INSTALLER: Mutex<Option<PathBuf>> = Mutex::new(None);

pub(super) fn can_install_asset(asset_name: &str) -> bool {
    if !is_safe_asset_name(asset_name) {
        return false;
    }
    let lower = asset_name.to_ascii_lowercase();
    if cfg!(target_os = "windows") {
        lower.ends_with(".exe")
    } else if cfg!(target_os = "linux") {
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
    } else {
        false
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

    let tmp_exe = parent.join(format!(".inskea-update-{}.tmp", std::process::id()));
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
) -> Result<UpdateOutcome, String> {
    let path = download_asset(staging_dir, asset_url, asset_name)?;
    let lower = asset_name.to_ascii_lowercase();

    if cfg!(target_os = "windows") && lower.ends_with(".exe") {
        let mut staged = STAGED_WINDOWS_INSTALLER
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *staged = Some(path);
        return Ok(UpdateOutcome::ReadyToRelaunch);
    }

    #[cfg(target_os = "linux")]
    {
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
        let _ = fs::remove_file(&path);
        Err("direct installation is not supported on this platform".into())
    }
}
