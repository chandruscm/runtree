use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use std::io::{self, IsTerminal, Write};
use std::process::{Command, Stdio};

/// Copies `text` into the system clipboard (`pbcopy` on macOS, `clip.exe` on WSL2,
/// `wl-copy`/`xclip`/`xsel` on Linux), falling back to an **OSC 52** terminal escape sequence
/// over SSH / cloud terminals when attached to a TTY.
pub fn copy_to_clipboard(text: &str) -> Result<&'static str, String> {
    copy_to_clipboard_with_options(text, true)
}

/// Like [`copy_to_clipboard`], but lets callers disable the OSC 52 `stdout` fallback (for
/// structured `--json` output or TUI background threads that must never write raw escape
/// sequences to `stdout`).
pub fn copy_to_clipboard_with_options(
    text: &str,
    allow_osc52: bool,
) -> Result<&'static str, String> {
    #[cfg(target_os = "macos")]
    let candidates: &[(&str, &[&str])] = &[("pbcopy", &[])];

    #[cfg(not(target_os = "macos"))]
    let is_wsl = std::env::var("WSL_DISTRO_NAME")
        .map(|v| !v.trim().is_empty())
        .unwrap_or(false)
        || std::env::var("WSL_INTEROP")
            .map(|v| !v.trim().is_empty())
            .unwrap_or(false);

    #[cfg(not(target_os = "macos"))]
    let candidates: &[(&str, &[&str])] = if is_wsl {
        &[
            ("clip.exe", &[]),
            ("wl-copy", &[]),
            ("xclip", &["-selection", "clipboard"]),
            ("xsel", &["--clipboard", "--input"]),
        ]
    } else {
        &[
            ("wl-copy", &[]),
            ("xclip", &["-selection", "clipboard"]),
            ("xsel", &["--clipboard", "--input"]),
        ]
    };

    let is_remote_ssh = std::env::var("SSH_CONNECTION").is_ok() || std::env::var("SSH_TTY").is_ok();
    if !is_remote_ssh {
        for (bin, args) in candidates {
            if let Ok(mut child) = Command::new(bin)
                .args(*args)
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
            {
                if let Some(mut stdin) = child.stdin.take() {
                    let _ = stdin.write_all(text.as_bytes());
                }
                if let Ok(status) = child.wait()
                    && status.success()
                {
                    return Ok(bin);
                }
            }
        }
    }

    // OSC 52 fallback works seamlessly across SSH, cloud terminals, Ghostty, iTerm2, WezTerm, Kitty, Alacritty
    if allow_osc52 && io::stdout().is_terminal() {
        let encoded = B64.encode(text.as_bytes());
        let seq = format!("\x1b]52;c;{encoded}\x07");
        let mut stdout = io::stdout();
        if stdout.write_all(seq.as_bytes()).is_ok() && stdout.flush().is_ok() {
            return Ok("osc52");
        }
    }

    Err("No supported clipboard utility found on PATH".to_string())
}
