use std::env;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::Command;

use super::package::strip_windows_verbatim_prefix;
#[cfg(windows)]
use super::package::{current_exe_path, relocate_exe_for_update};
use super::{can_overwrite_current_exe, command_exists, UpdateOutcome};

/// Check whether a file path points to an npm installation directory.
pub(super) fn is_npm_path(path: &Path) -> bool {
    path.components().any(|component| {
        let Component::Normal(segment) = component else {
            return false;
        };
        let segment = segment.to_string_lossy();
        segment.split('\\').any(|part| {
            part.eq_ignore_ascii_case("node_modules") || part.eq_ignore_ascii_case(".npm")
        })
    })
}

/// Check if the currently running executable lives inside an npm installation.
pub(super) fn is_npm_installation() -> bool {
    let Ok(exe) = env::current_exe().and_then(fs::canonicalize) else {
        return false;
    };
    is_npm_path(&exe)
}

/// Whether `try_npm_update` is supported on the given OS and environment.
pub(super) fn can_npm_update_for_os(
    os: &str,
    has_npm: bool,
    linux_can_install: impl FnOnce() -> bool,
) -> bool {
    if !has_npm {
        return false;
    }
    match os {
        "windows" => true,
        "linux" => linux_can_install(),
        _ => false,
    }
}

pub(super) fn can_npm_update() -> bool {
    can_npm_update_for_os(env::consts::OS, command_exists("npm"), || {
        can_overwrite_current_exe() || command_exists("pkexec")
    })
}

/// Locate the global `node_modules` root containing this executable so
/// `npm install -g --prefix <prefix>` updates the exact running installation.
fn npm_global_prefix_for_current_exe() -> Option<PathBuf> {
    let exe = env::current_exe()
        .and_then(fs::canonicalize)
        .map(|p| strip_windows_verbatim_prefix(&p))
        .ok()?;
    let mut current = exe.parent();
    let mut outermost_node_modules = None;
    while let Some(dir) = current {
        if dir.file_name().and_then(|n| n.to_str()) == Some("node_modules") {
            outermost_node_modules = Some(dir);
        }
        current = dir.parent();
    }
    let nm = outermost_node_modules?;
    let parent = nm.parent()?;
    if parent.file_name().and_then(|n| n.to_str()) == Some("lib") {
        parent.parent().map(Path::to_path_buf)
    } else {
        Some(parent.to_path_buf())
    }
}

pub(super) fn try_npm_update(staging_dir: Option<&Path>) -> Result<UpdateOutcome, String> {
    if !command_exists("npm") {
        return Err("npm command not found in PATH".into());
    }

    let prefix_arg = npm_global_prefix_for_current_exe();

    #[cfg(windows)]
    {
        // On Windows, a running `.exe` inside `node_modules` cannot be
        // unlinked by `npm`. Relocate it first and restore on failure.
        let relocated = current_exe_path().and_then(|exe| {
            relocate_exe_for_update(&exe, staging_dir, std::process::id())
                .ok()
                .map(|old| (exe, old))
        });

        let mut cmd = Command::new("cmd");
        cmd.args([
            "/C",
            "npm",
            "install",
            "-g",
            "inskea@latest",
            "--prefer-online",
        ]);
        if let Some(prefix) = &prefix_arg {
            cmd.arg("--prefix").arg(prefix);
        }
        let status = cmd.status();
        match status {
            Ok(s) if s.success() => {
                if let Some((orig, old)) = relocated {
                    if !orig.is_file() {
                        let _ = fs::rename(&old, &orig);
                        return Err(
                            "npm install succeeded but did not replace the executable".into()
                        );
                    }
                }
                Ok(UpdateOutcome::ReadyToRelaunch)
            }
            Ok(s) => {
                if let Some((orig, old)) = relocated {
                    if !orig.is_file() {
                        let _ = fs::rename(&old, &orig);
                    }
                }
                Err(format!("npm install exited with status {s}"))
            }
            Err(e) => {
                if let Some((orig, old)) = relocated {
                    if !orig.is_file() {
                        let _ = fs::rename(&old, &orig);
                    }
                }
                Err(format!("failed to run npm install: {e}"))
            }
        }
    }

    #[cfg(target_os = "linux")]
    {
        let _ = staging_dir;
        if can_overwrite_current_exe() {
            let mut cmd = Command::new("npm");
            cmd.args(["install", "-g", "inskea@latest", "--prefer-online"]);
            if let Some(prefix) = &prefix_arg {
                cmd.arg("--prefix").arg(prefix);
            }
            let status = cmd
                .status()
                .map_err(|e| format!("failed to run npm install: {e}"))?;
            if status.success() {
                return Ok(UpdateOutcome::ReadyToRelaunch);
            }
            log::warn!("direct npm install failed, checking pkexec: {status}");
        }

        if command_exists("pkexec") {
            let mut cmd = Command::new("pkexec");
            cmd.args(["npm", "install", "-g", "inskea@latest", "--prefer-online"]);
            if let Some(prefix) = &prefix_arg {
                cmd.arg("--prefix").arg(prefix);
            } else {
                cmd.args(["--prefix", "/usr"]);
            }
            let status = cmd
                .status()
                .map_err(|e| format!("failed to run pkexec npm install: {e}"))?;
            if status.success() {
                return Ok(UpdateOutcome::ReadyToRelaunch);
            }
            return Err(format!("pkexec npm install exited with status {status}"));
        }

        Err("cannot update npm package: directory not writable and pkexec unavailable".into())
    }

    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = (prefix_arg, staging_dir);
        Err("npm update is not supported on this platform".into())
    }
}
