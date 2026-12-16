//! Desktop (GUI) control on the VM's X display via `xdotool` and ImageMagick `import`.
use base64::Engine;
use gx_proto::vm::{DesktopAction, Image, VmOutput};
use std::time::Duration;

async fn sh(args: &[&str]) -> anyhow::Result<Vec<u8>> {
    let out = tokio::process::Command::new(args[0])
        .args(&args[1..])
        .output()
        .await
        .map_err(|e| anyhow::anyhow!("{} unavailable: {e} (is this computer's image desktop-enabled?)", args[0]))?;
    if !out.status.success() {
        anyhow::bail!("{} failed: {}", args[0], String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(out.stdout)
}

pub async fn screenshot() -> anyhow::Result<Image> {
    if std::env::var_os("DISPLAY").is_none() {
        anyhow::bail!("no X display (DISPLAY unset); this computer has no desktop");
    }
    let png = sh(&["import", "-silent", "-window", "root", "png:-"]).await?;
    Ok(Image { media_type: "image/png".into(), data: base64::engine::general_purpose::STANDARD.encode(png) })
}

/// Moves the pointer to (x, y) and waits until it is there. `mousemove --sync` waits for
/// the pointer to move, so for a pointer already there it would hang (about 15 s).
async fn move_to(x: i32, y: i32) -> anyhow::Result<()> {
    let at = sh(&["xdotool", "getmouselocation", "--shell"]).await.unwrap_or_default();
    let at = String::from_utf8_lossy(&at);
    let get = |k: &str| at.lines().find_map(|l| l.strip_prefix(k)).and_then(|v| v.trim().parse::<i32>().ok());
    if get("X=") == Some(x) && get("Y=") == Some(y) {
        return Ok(());
    }
    sh(&["xdotool", "mousemove", "--sync", &x.to_string(), &y.to_string()]).await.map(drop)
}

fn button_code(b: Option<&str>) -> &'static str {
    match b {
        Some("right") => "3",
        Some("middle") => "2",
        _ => "1",
    }
}

/// Window classes of web browsers. A page in one gets secrets only through the browser
/// tool's fill, which checks the page's site; typed here, it would go to whatever site
/// the window shows.
const BROWSERS: &[&str] = &[
    "firefox",
    "firefox-esr",
    "navigator",
    "librewolf",
    "chromium",
    "chromium-browser",
    "google-chrome",
    "chrome",
    "brave-browser",
    "microsoft-edge",
    "vivaldi-stable",
    "opera",
    "epiphany",
    "falkon",
    "qutebrowser",
    "midori",
];

/// The window that has the keyboard focus, and its class names (WM_CLASS, lower-cased).
async fn focused_window() -> anyhow::Result<(String, Vec<String>)> {
    let id = match sh(&["xdotool", "getactivewindow"]).await {
        Ok(id) => id,
        Err(_) => sh(&["xdotool", "getwindowfocus"]).await?,
    };
    let id = String::from_utf8_lossy(&id).trim().to_string();
    // WM_CLASS(STRING) = "Navigator", "firefox-esr"
    let prop = sh(&["xprop", "-id", &id, "WM_CLASS"]).await.unwrap_or_default();
    Ok((id, window_classes(&String::from_utf8_lossy(&prop))))
}

fn window_classes(prop: &str) -> Vec<String> {
    prop.split_once('=')
        .map(|(_, v)| {
            v.split(',').map(|c| c.trim().trim_matches('"').to_ascii_lowercase()).filter(|c| !c.is_empty()).collect()
        })
        .unwrap_or_default()
}

fn is_browser(classes: &[String]) -> bool {
    classes.iter().any(|c| BROWSERS.contains(&c.as_str()))
}

/// Clicks (x, y) and types `text` into the window that then has focus, from stdin so it
/// shows on no command line. Refuses browser windows, and fails when the focus moved to
/// another window while it typed.
async fn fill(x: i32, y: i32, text: &str) -> anyhow::Result<String> {
    if std::env::var_os("DISPLAY").is_none() {
        anyhow::bail!("no X display (DISPLAY unset); this computer has no desktop");
    }
    move_to(x, y).await?;
    sh(&["xdotool", "click", "1"]).await?;
    tokio::time::sleep(Duration::from_millis(300)).await;
    let (window, classes) = focused_window().await?;
    if classes.is_empty() {
        anyhow::bail!("cannot tell which app has the focus at ({x}, {y}), so the secret was not typed");
    }
    if is_browser(&classes) {
        anyhow::bail!(
            "({x}, {y}) is in a web browser window; type secrets into web pages with the browser's fill (a CSS selector), which checks the page's site"
        );
    }
    let mut child = tokio::process::Command::new("xdotool")
        .args(["type", "--clearmodifiers", "--delay", "40", "--file", "-"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| anyhow::anyhow!("xdotool unavailable: {e} (is this computer's image desktop-enabled?)"))?;
    {
        use tokio::io::AsyncWriteExt;
        let mut stdin = child.stdin.take().expect("stdin");
        stdin.write_all(text.as_bytes()).await?;
    }
    let out = child.wait_with_output().await?;
    if !out.status.success() {
        anyhow::bail!("xdotool failed: {}", String::from_utf8_lossy(&out.stderr).trim());
    }
    let (after, _) = focused_window().await?;
    if after != window {
        anyhow::bail!("another window took the focus while the secret was typed; part of it may have gone there");
    }
    let app = classes.last().cloned().unwrap_or_else(|| "the focused window".into());
    Ok(format!("filled ({x}, {y}) in {app}"))
}

pub async fn run(action: DesktopAction) -> anyhow::Result<VmOutput> {
    let summary = match &action {
        // No screenshot: the agent takes one when it wants to see the field.
        DesktopAction::Fill { x, y, text } => return Ok(VmOutput::text(fill(*x, *y, text).await?)),
        DesktopAction::Screenshot => {
            return Ok(VmOutput { text: "screenshot".into(), images: vec![screenshot().await?], ..Default::default() })
        }
        DesktopAction::Click { x, y, button, double } => {
            let b = button_code(button.as_deref());
            move_to(*x, *y).await?;
            let mut args = vec!["xdotool", "click"];
            if *double {
                args.extend(["--repeat", "2"]);
            }
            args.push(b);
            sh(&args).await?;
            format!("clicked ({x}, {y})")
        }
        DesktopAction::MouseMove { x, y } => {
            move_to(*x, *y).await?;
            format!("moved to ({x}, {y})")
        }
        DesktopAction::Drag { from_x, from_y, to_x, to_y } => {
            move_to(*from_x, *from_y).await?;
            sh(&["xdotool", "mousedown", "1"]).await?;
            move_to(*to_x, *to_y).await?;
            sh(&["xdotool", "mouseup", "1"]).await?;
            format!("dragged ({from_x}, {from_y}) -> ({to_x}, {to_y})")
        }
        DesktopAction::Type { text } => {
            sh(&["xdotool", "type", "--delay", "12", "--", text]).await?;
            format!("typed {} characters", text.chars().count())
        }
        DesktopAction::Key { keys } => {
            let keys: Vec<&str> = keys.split_whitespace().collect();
            let mut args = vec!["xdotool", "key", "--"];
            args.extend(keys);
            sh(&args).await?;
            "key sent".to_string()
        }
        DesktopAction::Scroll { x, y, direction, amount } => {
            let b = match direction.as_str() {
                "up" => "4",
                "down" => "5",
                "left" => "6",
                "right" => "7",
                d => anyhow::bail!("unknown scroll direction {d:?}"),
            };
            let n = amount.unwrap_or(3).to_string();
            move_to(*x, *y).await?;
            sh(&["xdotool", "click", "--repeat", &n, b]).await?;
            format!("scrolled {direction} x{n}")
        }
    };
    // Give the UI a moment to settle, then show the model the result.
    tokio::time::sleep(Duration::from_millis(400)).await;
    let images = screenshot().await.map(|i| vec![i]).unwrap_or_default();
    Ok(VmOutput { text: summary, images, ..Default::default() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browser_windows_are_known_by_class() {
        let c = window_classes(r#"WM_CLASS(STRING) = "Navigator", "firefox-esr""#);
        assert_eq!(c, ["navigator", "firefox-esr"]);
        assert!(is_browser(&c));
        let c = window_classes(r#"WM_CLASS(STRING) = "xfce4-terminal", "Xfce4-terminal""#);
        assert!(!is_browser(&c));
        assert!(window_classes("WM_CLASS:  not found.").is_empty());
    }
}
