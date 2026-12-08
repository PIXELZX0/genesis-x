//! Whole-node computers: the daemon starts in a privileged container that shares the
//! host's PID namespace, then joins the host's other namespaces so that commands, files
//! and terminals are the host's own.

#[cfg(target_os = "linux")]
pub fn enter() -> anyhow::Result<()> {
    use std::os::fd::AsRawFd;
    // Open them all before joining any, while /proc is still the container's view.
    let kinds = [
        ("net", libc::CLONE_NEWNET),
        ("uts", libc::CLONE_NEWUTS),
        ("ipc", libc::CLONE_NEWIPC),
        ("mnt", libc::CLONE_NEWNS),
    ];
    let mut files = Vec::new();
    for (name, flag) in kinds {
        let path = format!("/proc/1/ns/{name}");
        let f = std::fs::File::open(&path).map_err(|e| {
            anyhow::anyhow!("cannot open {path}: {e} (the container needs --pid=host and --privileged)")
        })?;
        files.push((name, flag, f));
    }
    for (name, flag, f) in &files {
        // SAFETY: setns on a valid namespace fd; no other threads exist yet.
        if unsafe { libc::setns(f.as_raw_fd(), *flag) } != 0 {
            anyhow::bail!("cannot join the host's {name} namespace: {}", std::io::Error::last_os_error());
        }
    }
    std::env::set_current_dir("/")?;
    tracing::info!("running on the host");
    Ok(())
}

#[cfg(not(target_os = "linux"))]
pub fn enter() -> anyhow::Result<()> {
    anyhow::bail!("--enter-host works on Linux only")
}
