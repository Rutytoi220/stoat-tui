//! External file picker command parsing, secure temp files, and CLI clipboard image paste.

use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

pub const MAX_CLIPBOARD_IMAGE_BYTES: usize = 20 * 1024 * 1024;
static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Splits a command template into `argv` without invoking a shell (`sh -c`).
/// Supports single quotes, double quotes, and backslash escapes.
/// Replaces `{chooser}` with `chooser_path` directly as part of the token it appears in.
pub fn parse_file_picker_command(template: &str, chooser_path: &Path) -> Result<Vec<String>, String> {
    let trimmed = template.trim();
    if trimmed.is_empty() {
        return Err("File picker command is empty".to_string());
    }

    let chooser_str = chooser_path.to_string_lossy();
    let mut args = Vec::new();
    let mut cur = String::new();
    let mut in_token = false;
    let mut quote: Option<char> = None;
    let mut chars = trimmed.chars().peekable();

    while let Some(ch) = chars.next() {
        match quote {
            Some('\'') => {
                if ch == '\'' {
                    quote = None;
                } else {
                    cur.push(ch);
                    in_token = true;
                }
            }
            Some('"') => match ch {
                '"' => quote = None,
                '\\' => {
                    if let Some(next) = chars.next() {
                        cur.push(next);
                        in_token = true;
                    } else {
                        return Err("Unterminated escape sequence in file picker command".to_string());
                    }
                }
                other => {
                    cur.push(other);
                    in_token = true;
                }
            },
            Some(_) => unreachable!(),
            None => match ch {
                '\'' | '"' => {
                    quote = Some(ch);
                    in_token = true;
                }
                '\\' => {
                    if let Some(next) = chars.next() {
                        cur.push(next);
                        in_token = true;
                    } else {
                        return Err("Unterminated escape sequence in file picker command".to_string());
                    }
                }
                c if c.is_whitespace() => {
                    if in_token {
                        args.push(cur.clone());
                        cur.clear();
                        in_token = false;
                    }
                }
                other => {
                    cur.push(other);
                    in_token = true;
                }
            },
        }
    }

    if quote.is_some() {
        return Err("Unterminated quote in file picker command".to_string());
    }
    if in_token {
        args.push(cur);
    }
    if args.is_empty() {
        return Err("File picker command has no executable".to_string());
    }

    let has_chooser = args.iter().any(|a| a.contains("{chooser}"));
    if has_chooser {
        for arg in &mut args {
            if arg.contains("{chooser}") {
                *arg = arg.replace("{chooser}", &chooser_str);
            }
        }
        return Ok(args);
    }

    // Auto-append standard chooser flag for bare known TUI pickers
    if args.len() == 1 {
        let bin = Path::new(&args[0])
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(args[0].as_str())
            .to_ascii_lowercase();
        let flag = match bin.as_str() {
            "yazi" => Some("--chooser-file"),
            "lf" => Some("-selection-path"),
            "ranger" => Some("--choosefiles"),
            "nnn" => Some("-p"),
            _ => None,
        };
        if let Some(f) = flag {
            args.push(f.to_string());
            args.push(chooser_str.into_owned());
            return Ok(args);
        }
    }

    Err("file_picker must include {chooser} (e.g. yazi --chooser-file {chooser})".to_string())
}

/// Determines whether `stoat-tui` should suspend the TTY (leave alt-screen/raw mode)
/// for the configured `file_picker`. When `explicit` is `None`, terminal/GUI wrappers
/// (`kitty`, `foot`, `alacritty`, `wezterm`, `ghostty`, `zenity`, `kdialog`, `yad`)
/// default to `false` (non-suspending background spawn), while direct TUI pickers
/// (`yazi`, `lf`, `ranger`, `nnn`, etc.) default to `true`.
pub fn should_suspend_for_picker(command_template: &str, explicit: Option<bool>) -> bool {
    if let Some(val) = explicit {
        return val;
    }
    let dummy = Path::new("/tmp/chooser");
    let first = parse_file_picker_command(command_template, dummy)
        .ok()
        .and_then(|argv| argv.into_iter().next())
        .unwrap_or_default();
    let bin = Path::new(&first)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(first.as_str())
        .to_ascii_lowercase();
    !matches!(
        bin.as_str(),
        "kitty" | "foot" | "alacritty" | "wezterm" | "ghostty" | "zenity" | "kdialog" | "yad"
    )
}

/// Creates a unique temp file with `0600` permissions on Unix.
pub fn create_secure_temp_file(prefix: &str, ext: &str) -> std::io::Result<PathBuf> {
    let dir = std::env::temp_dir();
    let pid = std::process::id();
    let suffix = if ext.is_empty() {
        String::new()
    } else {
        format!(".{}", ext.trim_start_matches('.'))
    };

    for _ in 0..32 {
        let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let ts = chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0);
        let path = dir.join(format!("{}-{}-{}-{}{}", prefix, pid, ts, seq, suffix));

        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        match opts.open(&path) {
            Ok(_) => return Ok(path),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }

    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "Failed to allocate unique temp file",
    ))
}

/// Parses newline-separated paths from a chooser output file, skipping blanks
/// and keeping only existing regular files.
pub fn parse_chooser_output(contents: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for raw in contents.lines() {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let path = PathBuf::from(trimmed);
        if path.is_file() {
            out.push(path);
        }
    }
    out
}

/// Selects the preferred supported image MIME type from newline-separated clipboard targets
/// (`wl-paste --list-types` or `xclip -selection clipboard -t TARGETS -o`).
pub fn pick_preferred_image_mime(list_output: &str) -> Option<&'static str> {
    let targets: Vec<&str> = list_output
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    for preferred in ["image/png", "image/jpeg", "image/webp", "image/gif"] {
        if targets.iter().any(|t| t.eq_ignore_ascii_case(preferred)) {
            return Some(preferred);
        }
    }
    None
}

pub fn extension_for_mime(mime: &str) -> &'static str {
    match mime.to_ascii_lowercase().as_str() {
        "image/png" => "png",
        "image/jpeg" | "image/jpg" => "jpg",
        "image/webp" => "webp",
        "image/gif" => "gif",
        _ => "png",
    }
}

pub fn validate_clipboard_image_bytes(bytes: &[u8]) -> Result<(), String> {
    if bytes.is_empty() {
        return Err("Clipboard image is empty".to_string());
    }
    if bytes.len() > MAX_CLIPBOARD_IMAGE_BYTES {
        return Err(format!(
            "Clipboard image too large ({:.1} MB, max {} MB)",
            bytes.len() as f64 / (1024.0 * 1024.0),
            MAX_CLIPBOARD_IMAGE_BYTES / (1024 * 1024)
        ));
    }
    Ok(())
}

/// Reads an image from the system clipboard on Wayland (`wl-paste`) or X11 (`xclip`)
/// and writes it to a `0600` temp file with matching extension.
pub fn read_clipboard_image_to_temp() -> Result<(PathBuf, String), String> {
    let has_wayland = std::env::var_os("WAYLAND_DISPLAY")
        .map(|v| !v.is_empty())
        .unwrap_or(false);
    let has_x11 = std::env::var_os("DISPLAY")
        .map(|v| !v.is_empty())
        .unwrap_or(false);

    if has_wayland {
        match read_wayland_clipboard_image() {
            Ok(res) => return Ok(res),
            Err(e) if has_x11 => {
                // Fall back to X11 if wl-paste is missing or fails under XWayland
                if e.contains("not installed") || e.contains("No supported image") {
                    return read_x11_clipboard_image();
                }
                return Err(e);
            }
            Err(e) => return Err(e),
        }
    }

    if has_x11 {
        return read_x11_clipboard_image();
    }

    Err("No Wayland/X11 display detected for clipboard image paste".to_string())
}

fn read_wayland_clipboard_image() -> Result<(PathBuf, String), String> {
    let list_out = Command::new("wl-paste")
        .arg("--list-types")
        .output()
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                "wl-paste is not installed (install wl-clipboard)".to_string()
            } else {
                format!("wl-paste failed: {}", e)
            }
        })?;
    if !list_out.status.success() {
        return Err("No supported image in clipboard".to_string());
    }
    let list_str = String::from_utf8_lossy(&list_out.stdout);
    let mime = pick_preferred_image_mime(&list_str)
        .ok_or_else(|| "No supported image in clipboard".to_string())?;

    let data_out = Command::new("wl-paste")
        .args(["--type", mime])
        .output()
        .map_err(|e| format!("wl-paste failed reading {}: {}", mime, e))?;
    if !data_out.status.success() {
        return Err(format!("Failed to read {} from clipboard", mime));
    }
    write_clipboard_bytes_to_temp(mime, &data_out.stdout)
}

fn read_x11_clipboard_image() -> Result<(PathBuf, String), String> {
    let list_out = Command::new("xclip")
        .args(["-selection", "clipboard", "-t", "TARGETS", "-o"])
        .output()
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                "Neither wl-paste nor xclip is installed".to_string()
            } else {
                format!("xclip failed: {}", e)
            }
        })?;
    if !list_out.status.success() {
        return Err("No supported image in clipboard".to_string());
    }
    let list_str = String::from_utf8_lossy(&list_out.stdout);
    let mime = pick_preferred_image_mime(&list_str)
        .ok_or_else(|| "No supported image in clipboard".to_string())?;

    let data_out = Command::new("xclip")
        .args(["-selection", "clipboard", "-t", mime, "-o"])
        .output()
        .map_err(|e| format!("xclip failed reading {}: {}", mime, e))?;
    if !data_out.status.success() {
        return Err(format!("Failed to read {} from clipboard", mime));
    }
    write_clipboard_bytes_to_temp(mime, &data_out.stdout)
}

fn write_clipboard_bytes_to_temp(mime: &str, bytes: &[u8]) -> Result<(PathBuf, String), String> {
    validate_clipboard_image_bytes(bytes)?;
    let ext = extension_for_mime(mime);
    let path = create_secure_temp_file("stoat-tui-clip", ext)
        .map_err(|e| format!("Failed to create temp image file: {}", e))?;
    let mut file = OpenOptions::new()
        .write(true)
        .truncate(true)
        .open(&path)
        .map_err(|e| format!("Failed to open temp image file: {}", e))?;
    if let Err(e) = file.write_all(bytes) {
        let _ = std::fs::remove_file(&path);
        return Err(format!("Failed to write temp image file: {}", e));
    }
    let filename = path
        .file_name()
        .and_then(|f| f.to_str())
        .map(str::to_string)
        .unwrap_or_else(|| format!("clipboard.{}", ext));
    Ok((path, filename))
}
