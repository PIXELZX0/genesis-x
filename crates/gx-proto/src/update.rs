//! The update folder an install-script install shares with its containers.
//!
//! `install.sh` keeps `<install dir>/update/` and mounts it into the server and node
//! containers (at [`DEFAULT_DIR`]):
//!
//! * `info`: written by the installer. `channel`, `auto_update`, `schedule`, `mode`,
//!   `version`, as `key=value` lines. Its presence means the install can be updated
//!   from the panel.
//! * `status`: written by `install.sh update`. `state` (`running`, `done`, `failed`,
//!   `current`), `from`, `to`, `at`, `message`.
//! * `request`: written here to ask for an update; a cron job on the host runs
//!   `install.sh update` within a minute when it exists, and removes it.
//! * `update.log`: the updater's output.
use serde::{Deserialize, Serialize};
use std::{
    cmp::Ordering,
    collections::HashMap,
    fs,
    io::{self, Read, Seek, SeekFrom},
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

/// Where the containers see the update folder.
pub const DEFAULT_DIR: &str = "/var/lib/genesis-x/update";

/// What an install-script install reports about updates.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct UpdateInfo {
    /// `stable` or `beta`.
    pub channel: String,
    pub auto_update: bool,
    /// Daily update time (HH:MM, host time), when automatic updates are on.
    #[serde(default)]
    pub schedule: Option<String>,
    /// `running`, `done`, `failed` or `current` (checked, nothing newer).
    #[serde(default)]
    pub state: Option<String>,
    #[serde(default)]
    pub from: Option<String>,
    #[serde(default)]
    pub to: Option<String>,
    /// When `state` was written (RFC 3339, UTC).
    #[serde(default)]
    pub at: Option<String>,
    #[serde(default)]
    pub message: Option<String>,
    /// Unix seconds of a pending request the host has not picked up yet.
    #[serde(default)]
    pub requested_at: Option<i64>,
}

fn key_values(path: &Path) -> Option<HashMap<String, String>> {
    let text = fs::read_to_string(path).ok()?;
    Some(
        text.lines()
            .filter_map(|l| l.split_once('='))
            .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
            .collect(),
    )
}

/// Reads the update folder; `None` when it is missing, i.e. the install was not made
/// by the install script and cannot be updated from the panel.
pub fn read(dir: &Path) -> Option<UpdateInfo> {
    let info = key_values(&dir.join("info"))?;
    let status = key_values(&dir.join("status")).unwrap_or_default();
    let get = |m: &HashMap<String, String>, k: &str| m.get(k).filter(|v| !v.is_empty()).cloned();
    let requested_at = fs::metadata(dir.join("request"))
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64);
    Some(UpdateInfo {
        channel: get(&info, "channel").unwrap_or_else(|| "stable".into()),
        auto_update: info.get("auto_update").map(|v| v != "0").unwrap_or(true),
        schedule: get(&info, "schedule"),
        state: get(&status, "state"),
        from: get(&status, "from"),
        to: get(&status, "to"),
        at: get(&status, "at"),
        message: get(&status, "message"),
        requested_at,
    })
}

/// Asks the host to update: writes `request`, which the host's cron job picks up.
pub fn request(dir: &Path, by: &str) -> io::Result<()> {
    if !dir.join("info").exists() {
        return Err(io::Error::new(io::ErrorKind::NotFound, "this install was not made by the install script"));
    }
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let by: String = by.chars().filter(|c| !c.is_control()).collect();
    fs::write(dir.join("request"), format!("at={now}\nby={by}\n"))
}

/// The last `lines` lines of `update.log` (reads at most the last 64 KiB).
pub fn log_tail(dir: &Path, lines: usize) -> Vec<String> {
    let Ok(mut f) = fs::File::open(dir.join("update.log")) else { return Vec::new() };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    let start = len.saturating_sub(64 * 1024);
    if f.seek(SeekFrom::Start(start)).is_err() {
        return Vec::new();
    }
    let mut buf = Vec::new();
    if f.read_to_end(&mut buf).is_err() {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&buf);
    let mut all: Vec<&str> = text.lines().collect();
    if start > 0 && !all.is_empty() {
        all.remove(0); // probably cut in the middle
    }
    let skip = all.len().saturating_sub(lines);
    all[skip..].iter().map(|l| l.to_string()).collect()
}

/// Compares release versions by semver precedence: `0.2.0 > 0.2.0-beta.10 > 0.2.0-beta.2`.
/// A leading `v` and build metadata are ignored.
pub fn compare(a: &str, b: &str) -> Ordering {
    fn split(v: &str) -> (Vec<u64>, Option<&str>) {
        let v = v.trim().trim_start_matches('v');
        let v = v.split('+').next().unwrap_or(v);
        let (core, pre) = match v.split_once('-') {
            Some((c, p)) => (c, Some(p)),
            None => (v, None),
        };
        let mut nums: Vec<u64> = core.split('.').map(|p| p.parse().unwrap_or(0)).collect();
        nums.resize(3, 0);
        (nums, pre)
    }
    let (ac, ap) = split(a);
    let (bc, bp) = split(b);
    ac.cmp(&bc).then_with(|| match (ap, bp) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(x), Some(y)) => {
            let (xs, ys): (Vec<&str>, Vec<&str>) = (x.split('.').collect(), y.split('.').collect());
            for (p, q) in xs.iter().zip(&ys) {
                let o = match (p.parse::<u64>(), q.parse::<u64>()) {
                    (Ok(m), Ok(n)) => m.cmp(&n),
                    (Ok(_), Err(_)) => Ordering::Less,
                    (Err(_), Ok(_)) => Ordering::Greater,
                    (Err(_), Err(_)) => p.cmp(q),
                };
                if o != Ordering::Equal {
                    return o;
                }
            }
            xs.len().cmp(&ys.len())
        }
    })
}

/// Whether `a` is a later release than `b`.
pub fn newer(a: &str, b: &str) -> bool {
    compare(a, b) == Ordering::Greater
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_order() {
        for (a, b, want) in [
            ("0.1.0", "0.1.0-beta.2", true),
            ("0.1.0-beta.2", "0.1.0", false),
            ("0.1.0-beta.10", "0.1.0-beta.2", true),
            ("0.1.0", "0.1.0", false),
            ("v0.1.1", "0.1.0", true),
            ("0.2.0-beta.1", "0.1.9", true),
            ("0.10.0", "0.9.0", true),
            ("0.1.0-rc.1", "0.1.0-beta.9", true),
            ("0.1.0-beta", "0.1.0-beta.1", false),
            ("0.1.0-beta.1", "0.1.0-alpha", true),
        ] {
            assert_eq!(newer(a, b), want, "{a} > {b}");
        }
    }

    #[test]
    fn folder_roundtrip() {
        let dir = std::env::temp_dir().join(format!("gx-update-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        assert!(read(&dir).is_none());
        assert!(request(&dir, "x").is_err());
        fs::write(dir.join("info"), "channel=beta\nauto_update=0\nschedule=\nmode=server\n").unwrap();
        fs::write(dir.join("status"), "state=failed\nfrom=0.1.0\nto=0.1.1\nmessage=pull failed\n").unwrap();
        let mut log = String::new();
        for i in 0..100 {
            log.push_str(&format!("line {i}\n"));
        }
        fs::write(dir.join("update.log"), log).unwrap();
        let u = read(&dir).unwrap();
        assert_eq!(u.channel, "beta");
        assert!(!u.auto_update);
        assert_eq!(u.schedule, None);
        assert_eq!(u.state.as_deref(), Some("failed"));
        assert_eq!(u.requested_at, None);
        request(&dir, "admin@example.com\nevil=1").unwrap();
        assert!(read(&dir).unwrap().requested_at.is_some());
        assert_eq!(fs::read_to_string(dir.join("request")).unwrap().lines().count(), 2);
        assert_eq!(log_tail(&dir, 3), vec!["line 97", "line 98", "line 99"]);
        fs::remove_dir_all(&dir).unwrap();
    }
}
