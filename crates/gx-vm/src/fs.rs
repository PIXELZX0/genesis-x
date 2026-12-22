use base64::Engine;
use gx_proto::vm::{Image, VmOutput};
use std::path::{Path, PathBuf};

const DEFAULT_LIMIT: usize = 2000;
const MAX_LINE: usize = 2000;
const MAX_RESULTS: usize = 500;

fn image_type(path: &Path) -> Option<&'static str> {
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        _ => None,
    }
}

pub async fn read(path: &Path, offset: Option<usize>, limit: Option<usize>) -> anyhow::Result<VmOutput> {
    let bytes = tokio::fs::read(path).await.map_err(|e| anyhow::anyhow!("cannot read {}: {e}", path.display()))?;
    if let Some(mt) = image_type(path) {
        return Ok(VmOutput {
            text: format!("[image {} ({} bytes)]", path.display(), bytes.len()),
            images: vec![Image {
                media_type: mt.into(),
                data: base64::engine::general_purpose::STANDARD.encode(&bytes),
            }],
            ..Default::default()
        });
    }
    if bytes[..bytes.len().min(8192)].contains(&0) {
        anyhow::bail!("{} looks like a binary file ({} bytes)", path.display(), bytes.len());
    }
    let text = String::from_utf8_lossy(&bytes);
    let start = offset.unwrap_or(1).max(1);
    let limit = limit.unwrap_or(DEFAULT_LIMIT);
    let total = text.lines().count();
    let mut out = String::new();
    for (i, line) in text.lines().enumerate().skip(start - 1).take(limit) {
        let line = if line.len() > MAX_LINE {
            let mut end = MAX_LINE;
            while !line.is_char_boundary(end) {
                end -= 1;
            }
            format!("{}… [line truncated]", &line[..end])
        } else {
            line.to_string()
        };
        out.push_str(&format!("{:>6}\t{}\n", i + 1, line));
    }
    if out.is_empty() {
        out = if total == 0 {
            "(empty file)".into()
        } else {
            format!("(no lines at offset {start}; file has {total} lines)")
        };
    } else if start - 1 + limit < total {
        out.push_str(&format!("… ({} more lines; use offset to read further)\n", total - (start - 1 + limit)));
    }
    Ok(VmOutput { text: out, data: Some(serde_json::json!({ "total_lines": total })), ..Default::default() })
}

pub async fn write(path: &Path, content: &str) -> anyhow::Result<VmOutput> {
    if let Some(parent) = path.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    tokio::fs::write(path, content).await?;
    Ok(VmOutput::text(format!("wrote {} bytes to {}", content.len(), path.display())))
}

pub async fn edit(path: &Path, old: &str, new: &str, replace_all: bool) -> anyhow::Result<VmOutput> {
    if old.is_empty() {
        anyhow::bail!("old_string must not be empty");
    }
    if old == new {
        anyhow::bail!("old_string and new_string are identical");
    }
    let text =
        tokio::fs::read_to_string(path).await.map_err(|e| anyhow::anyhow!("cannot read {}: {e}", path.display()))?;
    let count = text.matches(old).count();
    let updated = match (count, replace_all) {
        (0, _) => anyhow::bail!("old_string not found in {}", path.display()),
        (1, _) | (_, true) => text.replace(old, new),
        (n, false) => anyhow::bail!(
            "old_string occurs {n} times in {}; add context to make it unique or set replace_all",
            path.display()
        ),
    };
    tokio::fs::write(path, updated).await?;
    Ok(VmOutput::text(format!("replaced {count} occurrence(s) in {}", path.display())))
}

pub async fn glob(base: PathBuf, pattern: String) -> anyhow::Result<VmOutput> {
    tokio::task::spawn_blocking(move || {
        let matcher = globset::GlobBuilder::new(&pattern).literal_separator(true).build()?.compile_matcher();
        let mut hits: Vec<(std::time::SystemTime, String)> = Vec::new();
        for entry in ignore::WalkBuilder::new(&base).hidden(false).build().flatten() {
            let p = entry.path();
            let rel = p.strip_prefix(&base).unwrap_or(p);
            if entry.file_type().is_some_and(|t| t.is_file()) && matcher.is_match(rel) {
                let mtime = entry.metadata().ok().and_then(|m| m.modified().ok()).unwrap_or(std::time::UNIX_EPOCH);
                hits.push((mtime, p.display().to_string()));
            }
        }
        hits.sort_by_key(|h| std::cmp::Reverse(h.0));
        let total = hits.len();
        let mut text: String = hits.iter().take(MAX_RESULTS).map(|(_, p)| format!("{p}\n")).collect();
        if total == 0 {
            text = "no files matched".into();
        } else if total > MAX_RESULTS {
            text.push_str(&format!("… ({} more)\n", total - MAX_RESULTS));
        }
        Ok(VmOutput::text(text))
    })
    .await?
}

pub async fn grep(base: PathBuf, pattern: String, glob: Option<String>, ci: bool) -> anyhow::Result<VmOutput> {
    tokio::task::spawn_blocking(move || {
        let re = regex::RegexBuilder::new(&pattern).case_insensitive(ci).build()?;
        let filter = match glob {
            Some(g) => Some(globset::Glob::new(&g)?.compile_matcher()),
            None => None,
        };
        let mut out = String::new();
        let mut n = 0usize;
        'walk: for entry in ignore::WalkBuilder::new(&base).build().flatten() {
            if !entry.file_type().is_some_and(|t| t.is_file()) {
                continue;
            }
            let p = entry.path();
            if let Some(f) = &filter {
                let name = p.file_name().map(Path::new).unwrap_or(p);
                if !f.is_match(name) && !f.is_match(p.strip_prefix(&base).unwrap_or(p)) {
                    continue;
                }
            }
            let Ok(bytes) = std::fs::read(p) else { continue };
            if bytes[..bytes.len().min(8192)].contains(&0) {
                continue;
            }
            let text = String::from_utf8_lossy(&bytes);
            for (i, line) in text.lines().enumerate() {
                if re.is_match(line) {
                    let shown: String = line.chars().take(300).collect();
                    out.push_str(&format!("{}:{}:{}\n", p.display(), i + 1, shown));
                    n += 1;
                    if n >= MAX_RESULTS {
                        out.push_str("… (result limit reached)\n");
                        break 'walk;
                    }
                }
            }
        }
        if n == 0 {
            out = "no matches".into();
        }
        Ok(VmOutput::text(out))
    })
    .await?
}

pub async fn list(path: &Path) -> anyhow::Result<VmOutput> {
    let mut rd = tokio::fs::read_dir(path).await.map_err(|e| anyhow::anyhow!("cannot list {}: {e}", path.display()))?;
    let mut entries = Vec::new();
    while let Some(e) = rd.next_entry().await? {
        let meta = e.metadata().await.ok();
        entries.push(serde_json::json!({
            "name": e.file_name().to_string_lossy(),
            "is_dir": meta.as_ref().is_some_and(|m| m.is_dir()),
            "size": meta.as_ref().map(|m| m.len()).unwrap_or(0),
            "modified": meta.and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs()),
        }));
    }
    entries.sort_by(|a, b| {
        (!a["is_dir"].as_bool().unwrap_or(false), a["name"].as_str())
            .cmp(&(!b["is_dir"].as_bool().unwrap_or(false), b["name"].as_str()))
    });
    let text = entries
        .iter()
        .map(|e| {
            format!(
                "{}{}",
                e["name"].as_str().unwrap_or(""),
                if e["is_dir"].as_bool().unwrap_or(false) { "/" } else { "" }
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    Ok(VmOutput {
        text: if text.is_empty() { "(empty directory)".into() } else { text },
        data: Some(serde_json::json!({ "path": path.display().to_string(), "entries": entries })),
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmpdir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("gx-vm-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[tokio::test]
    async fn write_read_edit_roundtrip() {
        let d = tmpdir("rw");
        let f = d.join("a/b.txt");
        write(&f, "one\ntwo\ntwo\n").await.unwrap();
        let r = read(&f, None, None).await.unwrap();
        assert!(r.text.contains("     1\tone"));
        assert!(edit(&f, "two", "2", false).await.is_err(), "ambiguous edit must fail");
        edit(&f, "two", "2", true).await.unwrap();
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "one\n2\n2\n");
        assert!(edit(&f, "missing", "x", false).await.is_err());
    }

    #[tokio::test]
    async fn glob_and_grep() {
        let d = tmpdir("gg");
        write(&d.join("src/main.rs"), "fn main() {}\n").await.unwrap();
        write(&d.join("README.md"), "Hello World\n").await.unwrap();
        let g = glob(d.clone(), "**/*.rs".into()).await.unwrap();
        assert!(g.text.contains("main.rs"));
        assert!(!g.text.contains("README"));
        let m = grep(d.clone(), "hello".into(), None, true).await.unwrap();
        assert!(m.text.contains("README.md:1:Hello World"));
        let l = list(&d).await.unwrap();
        assert!(l.text.starts_with("src/"));
    }

    /// What the descriptions of `glob` and `grep` tell the model (gx-server's tools.rs).
    #[tokio::test]
    async fn search_works_as_the_tool_descriptions_say() {
        let d = tmpdir("desc");
        for f in ["top.rs", "a/deep.rs", ".hidden/h.rs", "ignored.rs"] {
            write(&d.join(f), "needle\n").await.unwrap();
        }
        std::fs::create_dir_all(d.join(".git")).unwrap();
        write(&d.join(".gitignore"), "ignored.rs\n").await.unwrap();
        let all = glob(d.clone(), "**/*.rs".into()).await.unwrap().text;
        assert!(all.contains("top.rs") && all.contains("deep.rs") && all.contains("h.rs") && !all.contains("ignored"));
        let top = glob(d.clone(), "*.rs".into()).await.unwrap().text;
        assert!(top.contains("top.rs") && !top.contains("deep.rs"));
        let found = grep(d.clone(), "needle".into(), None, false).await.unwrap().text;
        assert!(found.contains("top.rs") && found.contains("deep.rs"));
        assert!(!found.contains("hidden") && !found.contains("ignored"));
        assert!(grep(d.join(".hidden"), "needle".into(), None, false).await.unwrap().text.contains("h.rs:1:needle"));
        assert!(grep(d.join("top.rs"), "needle".into(), None, false).await.unwrap().text.contains("top.rs:1:needle"));
        assert!(grep(d, "(?=needle)".into(), None, false).await.is_err(), "no look-around");
    }
}
