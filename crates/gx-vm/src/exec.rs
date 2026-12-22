use gx_proto::vm::VmOutput;
use std::{collections::HashMap, path::Path, process::Stdio, time::Duration};
use tokio::io::AsyncReadExt;

const DEFAULT_TIMEOUT_MS: u64 = 120_000;
const MAX_TIMEOUT_MS: u64 = 600_000;
const MAX_OUTPUT: usize = 30_000;

pub async fn run(
    command: &str,
    cwd: &Path,
    timeout_ms: Option<u64>,
    env: &HashMap<String, String>,
) -> anyhow::Result<VmOutput> {
    let timeout = Duration::from_millis(timeout_ms.unwrap_or(DEFAULT_TIMEOUT_MS).min(MAX_TIMEOUT_MS));
    let mut child = tokio::process::Command::new("bash")
        .arg("-c")
        .arg(command)
        .current_dir(cwd)
        .envs(env)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .kill_on_drop(true)
        .spawn()?;
    let pid = child.id();
    let mut stdout = child.stdout.take().expect("piped");
    let mut stderr = child.stderr.take().expect("piped");
    let collect = async {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let (a, b) = tokio::join!(stdout.read_to_end(&mut out), stderr.read_to_end(&mut err));
        a?;
        b?;
        let status = child.wait().await?;
        anyhow::Ok((status, out, err))
    };
    match tokio::time::timeout(timeout, collect).await {
        Ok(res) => {
            let (status, out, err) = res?;
            let code = status.code().unwrap_or(-1);
            let mut text = String::new();
            let out = truncate(&String::from_utf8_lossy(&out));
            let err = truncate(&String::from_utf8_lossy(&err));
            if !out.is_empty() {
                text.push_str(&out);
            }
            if !err.is_empty() {
                if !text.is_empty() && !text.ends_with('\n') {
                    text.push('\n');
                }
                text.push_str("[stderr]\n");
                text.push_str(&err);
            }
            if code != 0 {
                if !text.is_empty() && !text.ends_with('\n') {
                    text.push('\n');
                }
                text.push_str(&format!("[exit code {code}]"));
            }
            if text.is_empty() {
                text = "(no output)".into();
            }
            Ok(VmOutput {
                text,
                is_error: code != 0,
                data: Some(serde_json::json!({ "exit_code": code })),
                ..Default::default()
            })
        }
        Err(_) => {
            if let Some(pid) = pid {
                // Kill the whole process group started for this command.
                unsafe {
                    libc::kill(-(pid as i32), libc::SIGKILL);
                }
            }
            Ok(VmOutput::error(format!("command timed out after {} ms and was killed", timeout.as_millis())))
        }
    }
}

/// Keep the head and tail of very long output.
pub fn truncate(s: &str) -> String {
    if s.len() <= MAX_OUTPUT {
        return s.to_string();
    }
    let half = MAX_OUTPUT / 2;
    let head = floor_char(s, half);
    let tail = ceil_char(s, s.len() - half);
    format!("{}\n... [{} bytes truncated] ...\n{}", &s[..head], tail - head, &s[tail..])
}

fn floor_char(s: &str, mut i: usize) -> usize {
    while !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

fn ceil_char(s: &str, mut i: usize) -> usize {
    while !s.is_char_boundary(i) {
        i += 1;
    }
    i
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn runs_and_reports_exit_code() {
        let out = run("echo hi; echo oops >&2; exit 3", Path::new("/tmp"), None, &HashMap::new()).await.unwrap();
        assert!(out.is_error);
        assert!(out.text.contains("hi"));
        assert!(out.text.contains("[stderr]\noops"));
        assert!(out.text.contains("[exit code 3]"));
    }

    #[tokio::test]
    async fn times_out() {
        let out = run("sleep 5", Path::new("/tmp"), Some(200), &HashMap::new()).await.unwrap();
        assert!(out.is_error);
        assert!(out.text.contains("timed out"));
    }

    /// The way the `bash` description says to start something long (gx-server's tools.rs).
    #[tokio::test]
    async fn a_background_command_with_its_output_in_a_file_returns_at_once() {
        let log = std::env::temp_dir().join(format!("gx-vm-test-bg-{}.log", std::process::id()));
        let cmd = format!("nohup sh -c 'sleep 1; echo finished' > {} 2>&1 &", log.display());
        let out = run(&cmd, Path::new("/tmp"), Some(800), &HashMap::new()).await.unwrap();
        assert!(!out.is_error, "{}", out.text);
        tokio::time::sleep(Duration::from_millis(1_800)).await;
        assert!(std::fs::read_to_string(&log).unwrap().contains("finished"), "it outlives the call");
        let _ = std::fs::remove_file(log);
    }

    #[test]
    fn truncates_long_output() {
        let s = "가".repeat(20_000);
        let t = truncate(&s);
        assert!(t.len() < s.len());
        assert!(t.contains("truncated"));
    }
}
