//! Desktop (GUI) control on the VM's X display via `xdotool` and ImageMagick `import`.
use base64::Engine;
use gx_proto::guest::{DesktopAction, GuestOutput, Image};
use std::time::Duration;

async fn sh(args: &[&str]) -> anyhow::Result<Vec<u8>> {
    let out = tokio::process::Command::new(args[0])
        .args(&args[1..])
        .output()
        .await
        .map_err(|e| anyhow::anyhow!("{} unavailable: {e} (is this VM image desktop-enabled?)", args[0]))?;
    if !out.status.success() {
        anyhow::bail!("{} failed: {}", args[0], String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(out.stdout)
}

pub async fn screenshot() -> anyhow::Result<Image> {
    if std::env::var_os("DISPLAY").is_none() {
        anyhow::bail!("no X display (DISPLAY unset); this VM has no desktop");
    }
    let png = sh(&["import", "-silent", "-window", "root", "png:-"]).await?;
    Ok(Image { media_type: "image/png".into(), data: base64::engine::general_purpose::STANDARD.encode(png) })
}

fn button_code(b: Option<&str>) -> &'static str {
    match b {
        Some("right") => "3",
        Some("middle") => "2",
        _ => "1",
    }
}

pub async fn run(action: DesktopAction) -> anyhow::Result<GuestOutput> {
    let summary = match &action {
        DesktopAction::Screenshot => {
            return Ok(GuestOutput {
                text: "screenshot".into(),
                images: vec![screenshot().await?],
                ..Default::default()
            })
        }
        DesktopAction::Click { x, y, button, double } => {
            let (xs, ys) = (x.to_string(), y.to_string());
            let b = button_code(button.as_deref());
            let mut args = vec!["xdotool", "mousemove", "--sync", &xs, &ys, "click"];
            if *double {
                args.extend(["--repeat", "2"]);
            }
            args.push(b);
            sh(&args).await?;
            format!("clicked ({x}, {y})")
        }
        DesktopAction::MouseMove { x, y } => {
            sh(&["xdotool", "mousemove", "--sync", &x.to_string(), &y.to_string()]).await?;
            format!("moved to ({x}, {y})")
        }
        DesktopAction::Drag { from_x, from_y, to_x, to_y } => {
            sh(&["xdotool", "mousemove", "--sync", &from_x.to_string(), &from_y.to_string(), "mousedown", "1"]).await?;
            sh(&["xdotool", "mousemove", "--sync", &to_x.to_string(), &to_y.to_string(), "mouseup", "1"]).await?;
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
            sh(&["xdotool", "mousemove", "--sync", &x.to_string(), &y.to_string(), "click", "--repeat", &n, b]).await?;
            format!("scrolled {direction} x{n}")
        }
    };
    // Give the UI a moment to settle, then show the model the result.
    tokio::time::sleep(Duration::from_millis(400)).await;
    let images = screenshot().await.map(|i| vec![i]).unwrap_or_default();
    Ok(GuestOutput { text: summary, images, ..Default::default() })
}
