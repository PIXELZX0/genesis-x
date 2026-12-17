//! Copying a file or folder from one computer to another, for people (the Files tab,
//! `POST /api/vms/{id}/transfers`) and agents (`transfer_file`).
//!
//! The bytes go through the server, so the two computers need not reach each other
//! (they may sit on different nodes behind NAT). The source packs a folder into a
//! tar.gz and splits what it sends into pieces in a temporary folder; the server reads
//! them one at a time and writes them to the destination the way chat files are placed
//! (`attachments::write_stream`), where they are joined and, for a folder, unpacked.
//! No more than a piece is ever held in memory. Each copy is a row of `file_transfers`,
//! whose `done` counts the bytes moved so far.
use crate::{
    api::attachments::{self, remove, resolve_sh, sh_quote, upload_dir, ByteStream, READ_CHUNK},
    state::AppState,
    vmops::{self, Vm},
};
use axum::body::Bytes;
use base64::Engine;
use futures::StreamExt;
use gx_proto::vm::VmRequest;
use std::{collections::HashSet, sync::LazyLock, sync::Mutex, time::Duration};
use uuid::Uuid;

/// The agent tool's name.
pub const TOOL: &str = "transfer_file";
/// The most one copy moves (a folder's packed size).
pub const MAX: u64 = 20 << 30;
const LONG: Duration = Duration::from_secs(960);
const LONG_MS: u64 = 900_000;

/// Copies running in this server, so the rows of copies a restart cut off can be closed.
static RUNNING: LazyLock<Mutex<HashSet<Uuid>>> = LazyLock::new(Default::default);

/// Who asked for a copy.
pub enum Who {
    User(Uuid),
    Agent(Uuid),
}

/// A copy, recorded and about to run.
pub struct Job {
    pub id: Uuid,
    path: String,
    to_path: String,
}

/// A finished copy.
#[derive(Debug)]
pub struct Done {
    /// The absolute path copied.
    pub from: String,
    /// Where it is now, absolute.
    pub to: String,
    pub is_dir: bool,
    /// Bytes moved: a folder's packed size.
    pub size: u64,
}

impl Job {
    /// Checks the request and records the copy, as running.
    pub async fn new(st: &AppState, from: &Vm, path: &str, to: &Vm, to_path: &str, who: Who) -> Result<Job, String> {
        let path = path.trim();
        if path.is_empty() {
            return Err("path is required: the file or folder to copy".into());
        }
        if from.org_id != to.org_id {
            return Err("both computers must belong to the same organization".into());
        }
        for vm in [from, to] {
            if vm.status != "running" {
                return Err(format!("{} is {}; start it first", vm.name, vm.status));
            }
        }
        let to_path = match to_path.trim() {
            "" => "~".to_string(),
            p => p.to_string(),
        };
        let (user, agent) = match who {
            Who::User(u) => (Some(u), None),
            Who::Agent(a) => (None, Some(a)),
        };
        let id = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO file_transfers (id, org_id, from_vm, to_vm, from_name, to_name, from_path, to_path, user_id, agent_id)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
        )
        .bind(id)
        .bind(from.org_id)
        .bind(from.id)
        .bind(to.id)
        .bind(&from.name)
        .bind(&to.name)
        .bind(path)
        .bind(&to_path)
        .bind(user)
        .bind(agent)
        .execute(&st.db)
        .await
        .map_err(|e| e.to_string())?;
        Ok(Job { id, path: path.to_string(), to_path })
    }

    /// Copies, and records how it ended.
    pub async fn run(&self, st: &AppState, from: &Vm, to: &Vm) -> Result<Done, String> {
        RUNNING.lock().unwrap().insert(self.id);
        let res = if from.id == to.id { self.local(st, from).await } else { self.relay(st, from, to).await };
        RUNNING.lock().unwrap().remove(&self.id);
        let q = match &res {
            Ok(d) => sqlx::query(
                "UPDATE file_transfers SET status = 'done', is_dir = $2, size = $3, done = $3, result_path = $4,
                     from_path = $5, finished_at = now() WHERE id = $1",
            )
            .bind(self.id)
            .bind(d.is_dir)
            .bind(d.size as i64)
            .bind(&d.to)
            .bind(&d.from),
            Err(e) => sqlx::query(
                "UPDATE file_transfers SET status = 'failed', error = $2, finished_at = now() WHERE id = $1",
            )
            .bind(self.id)
            .bind(e),
        };
        if let Err(e) = q.execute(&st.db).await {
            tracing::warn!(id = %self.id, "recording a copy between computers: {e}");
        }
        res
    }

    /// Both ends on one computer: `cp -a`.
    async fn local(&self, st: &AppState, vm: &Vm) -> Result<Done, String> {
        let o = exec(st, vm, local_script(&self.path, &self.to_path)).await?;
        let r = Report::parse(&o)?;
        let to = r.get("GXPATH:").ok_or_else(|| unexpected(&o))?;
        Ok(Done { from: r.real, to, is_dir: r.is_dir, size: r.size })
    }

    /// Between two computers, through the server.
    async fn relay(&self, st: &AppState, from: &Vm, to: &Vm) -> Result<Done, String> {
        let tmp = format!("/tmp/.gx-transfer-{}", Uuid::new_v4().simple());
        let o = exec(st, from, pack_script(&self.path, &tmp)).await?;
        let src = match Report::parse(&o) {
            Ok(r) => r,
            Err(e) => {
                let _ = remove(st, from, &tmp).await;
                return Err(e);
            }
        };
        let _ = sqlx::query("UPDATE file_transfers SET is_dir = $2, size = $3, from_path = $4 WHERE id = $1")
            .bind(self.id)
            .bind(src.is_dir)
            .bind(src.size as i64)
            .bind(&src.real)
            .execute(&st.db)
            .await;
        let dest = upload_dir();
        let res = async {
            let moved = attachments::write_stream(st, to, &dest, self.pieces(st, from, &tmp, src.size)).await?;
            if moved != src.size {
                return Err(format!("moved {moved} of {} bytes; the source may have changed", src.size));
            }
            let o = exec(st, to, unpack_script(&dest, &self.to_path, &src.name, src.is_dir)).await?;
            Report::check(&o)?;
            o.text.lines().find_map(|l| l.strip_prefix("GXPATH:")).map(str::to_string).ok_or_else(|| unexpected(&o))
        }
        .await;
        let _ = remove(st, from, &tmp).await;
        if res.is_err() {
            let _ = remove(st, to, &dest).await;
        }
        Ok(Done { from: src.real, to: res?, is_dir: src.is_dir, size: src.size })
    }

    /// The source's pieces, read off the computer one at a time, counting the bytes
    /// moved in the row as they go.
    fn pieces(&self, st: &AppState, vm: &Vm, tmp: &str, size: u64) -> ByteStream {
        let (st, vm, tmp, id) = (st.clone(), vm.clone(), tmp.to_string(), self.id);
        futures::stream::iter(0..size.div_ceil(READ_CHUNK))
            .then(move |i| {
                let (st, vm, tmp) = (st.clone(), vm.clone(), tmp.clone());
                async move {
                    let req = VmRequest::ReadFile { path: format!("{tmp}/p/{i:05}.png"), offset: None, limit: None };
                    let o = vmops::call(&st, &vm, req, Duration::from_secs(150)).await.map_err(anyhow::Error::msg)?;
                    let data = match o.images.first() {
                        Some(img) if !o.is_error => {
                            base64::engine::general_purpose::STANDARD.decode(img.data.as_str())?
                        }
                        _ => anyhow::bail!("reading from {}: {}", vm.name, o.text),
                    };
                    let done = (i * READ_CHUNK + data.len() as u64) as i64;
                    let _ = sqlx::query("UPDATE file_transfers SET done = $2 WHERE id = $1")
                        .bind(id)
                        .bind(done)
                        .execute(&st.db)
                        .await;
                    Ok(Bytes::from(data))
                }
            })
            .boxed()
    }
}

/// Closes the rows of copies that stopped with an earlier run of the server.
pub async fn sweep(st: &AppState) -> anyhow::Result<()> {
    let running: Vec<Uuid> = RUNNING.lock().unwrap().iter().copied().collect();
    sqlx::query(
        "UPDATE file_transfers SET status = 'failed', error = 'the server restarted during the copy', finished_at = now()
         WHERE status = 'running' AND NOT (id = ANY($1)) AND created_at < now() - interval '1 minute'",
    )
    .bind(&running)
    .execute(&st.db)
    .await?;
    Ok(())
}

async fn exec(st: &AppState, vm: &Vm, script: String) -> Result<gx_proto::vm::VmOutput, String> {
    let req = VmRequest::Exec { command: script, cwd: None, timeout_ms: Some(LONG_MS), env: Default::default() };
    vmops::call(st, vm, req, LONG).await
}

fn unexpected(o: &gx_proto::vm::VmOutput) -> String {
    let t: String = o.text.trim().chars().take(300).collect();
    if t.is_empty() {
        "the computer gave no answer".into()
    } else {
        t
    }
}

/// What a script printed: `GXERR:<why>`, or `GXKIND:`, `GXSIZE:`, `GXNAME:` and
/// `GXREAL:` lines.
#[derive(Debug)]
struct Report {
    is_dir: bool,
    size: u64,
    name: String,
    real: String,
    text: String,
}

impl Report {
    fn check(o: &gx_proto::vm::VmOutput) -> Result<(), String> {
        match o.text.lines().find_map(|l| l.strip_prefix("GXERR:")) {
            Some(e) => Err(e.to_string()),
            None => Ok(()),
        }
    }

    fn parse(o: &gx_proto::vm::VmOutput) -> Result<Report, String> {
        Self::check(o)?;
        let line = |p: &str| o.text.lines().find_map(|l| l.strip_prefix(p)).map(str::to_string);
        let (Some(kind), Some(size), Some(real)) = (line("GXKIND:"), line("GXSIZE:"), line("GXREAL:")) else {
            return Err(unexpected(o));
        };
        Ok(Report {
            is_dir: kind == "dir",
            size: size.trim().parse().map_err(|_| format!("unexpected size {size:?}"))?,
            name: line("GXNAME:").unwrap_or_default(),
            real,
            text: o.text.clone(),
        })
    }

    fn get(&self, p: &str) -> Option<String> {
        self.text.lines().find_map(|l| l.strip_prefix(p)).map(str::to_string)
    }
}

/// Bash that sets `s` to the source, checked, and `n` to its name.
fn source_sh(path: &str) -> String {
    format!(
        "{resolve}s=\"$p\"\n[ \"$s\" = / ] && {{ echo 'GXERR:cannot copy the whole file system'; exit 0; }}\n\
         s=\"${{s%/}}\"\n\
         [ -e \"$s\" ] || {{ echo \"GXERR:$s does not exist\"; exit 0; }}\n\
         [ -r \"$s\" ] || {{ echo \"GXERR:$s is not readable\"; exit 0; }}\n\
         n=$(basename \"$s\")\n",
        resolve = resolve_sh(path)
    )
}

/// Bash that sets `d` to where a copy named `$n` goes for `to`, like cp: inside `to`
/// when it is a folder (or ends in /), else `to` itself.
fn dest_sh(to: &str) -> String {
    format!(
        "{resolve}case \"$p\" in */) mkdir -p \"$p\" ;; esac\n\
         if [ -d \"$p\" ]; then d=\"${{p%/}}/$n\"; else d=\"$p\"; fi\n\
         mkdir -p \"$(dirname \"$d\")\" || {{ echo \"GXERR:cannot make the folder for $d\"; exit 0; }}\n",
        resolve = resolve_sh(to)
    )
}

/// On the source: packs a folder (tar.gz) and splits what is sent into pieces under
/// `<tmp>/p/`, then reports what it is.
fn pack_script(path: &str, tmp: &str) -> String {
    format!(
        "{source}t={tmp}\n\
         rm -rf \"$t\" && mkdir -p \"$t/p\" || {{ echo 'GXERR:cannot make a temporary folder in /tmp'; exit 0; }}\n\
         if [ -d \"$s\" ]; then k=dir; f=\"$t/pack.tgz\"\n\
           tar -czf \"$f\" -C \"$(dirname \"$s\")\" \"./$n\" 2>\"$t/err\" || {{ echo \"GXERR:could not pack $s: $(head -c 300 \"$t/err\")\"; rm -rf \"$t\"; exit 0; }}\n\
         elif [ -f \"$s\" ]; then k=file; f=\"$s\"\n\
         else echo \"GXERR:$s is neither a file nor a folder\"; rm -rf \"$t\"; exit 0; fi\n\
         z=$(stat -c %s \"$f\")\n\
         if [ \"$z\" -gt {max} ]; then echo \"GXERR:$s is $z bytes packed; a copy moves at most {gb} GB\"; rm -rf \"$t\"; exit 0; fi\n\
         if [ \"$z\" -gt 0 ]; then split -b {chunk} -d -a 5 --additional-suffix=.png \"$f\" \"$t/p/\" 2>\"$t/err\" \
           || {{ echo \"GXERR:could not read $s for copying: $(head -c 300 \"$t/err\") (is /tmp full?)\"; rm -rf \"$t\"; exit 0; }}; fi\n\
         rm -f \"$t/pack.tgz\" \"$t/err\"\n\
         printf 'GXKIND:%s\\nGXSIZE:%s\\nGXNAME:%s\\nGXREAL:%s\\n' \"$k\" \"$z\" \"$n\" \"$(readlink -f \"$s\")\"",
        source = source_sh(path),
        tmp = sh_quote(tmp),
        max = MAX,
        gb = MAX >> 30,
        chunk = READ_CHUNK,
    )
}

/// On the destination: joins the pieces under `tmp` (base64, as `write_stream` leaves
/// them) into the file, or unpacks the folder, at `to`.
fn unpack_script(tmp: &str, to: &str, name: &str, is_dir: bool) -> String {
    let place = if is_dir {
        "if [ -e \"$d\" ] && [ ! -d \"$d\" ]; then echo \"GXERR:$d is a file, not a folder\"; exit 0; fi\n\
         x=$(mktemp -d \"$(dirname \"$d\")/.gx-transfer-XXXXXX\")\n\
         cat \"$t\"/* | base64 -d | tar -xzf - -C \"$x\"\n\
         if [ -d \"$d\" ]; then cp -a \"$x/$n/.\" \"$d/\"; else mv \"$x/$n\" \"$d\"; fi\n"
    } else {
        "if [ -d \"$d\" ]; then echo \"GXERR:$d is a folder\"; exit 0; fi\n\
         if [ -d \"$t\" ]; then cat \"$t\"/* | base64 -d > \"$d.gxpart\"; else : > \"$d.gxpart\"; fi\n\
         mv -f \"$d.gxpart\" \"$d\"\n"
    };
    format!(
        "set -e\nt={tmp}\nx=\nn={name}\ntrap 'rm -rf \"$t\" ${{x:+\"$x\"}}' EXIT\n{dest}{place}printf 'GXPATH:%s\\n' \"$(readlink -f \"$d\")\"",
        tmp = sh_quote(tmp),
        name = sh_quote(name),
        dest = dest_sh(to),
    )
}

/// Both ends on one computer.
fn local_script(path: &str, to: &str) -> String {
    format!(
        "{source}{dest}\
         [ \"$(readlink -f \"$s\")\" = \"$(readlink -f \"$d\")\" ] && {{ echo 'GXERR:that is the same path'; exit 0; }}\n\
         if [ -d \"$s\" ]; then k=dir\n\
           if [ -e \"$d\" ] && [ ! -d \"$d\" ]; then echo \"GXERR:$d is a file, not a folder\"; exit 0; fi\n\
           if [ -d \"$d\" ]; then cp -a \"$s/.\" \"$d/\"; else cp -a \"$s\" \"$d\"; fi 2>/tmp/.gx-cp-err.$$ \
             || {{ echo \"GXERR:$(head -c 300 /tmp/.gx-cp-err.$$)\"; rm -f /tmp/.gx-cp-err.$$; exit 0; }}\n\
         else k=file\n\
           if [ -d \"$d\" ]; then echo \"GXERR:$d is a folder\"; exit 0; fi\n\
           cp -a \"$s\" \"$d\" 2>/tmp/.gx-cp-err.$$ || {{ echo \"GXERR:$(head -c 300 /tmp/.gx-cp-err.$$)\"; rm -f /tmp/.gx-cp-err.$$; exit 0; }}\n\
         fi\nrm -f /tmp/.gx-cp-err.$$\n\
         printf 'GXKIND:%s\\nGXSIZE:%s\\nGXNAME:%s\\nGXREAL:%s\\nGXPATH:%s\\n' \"$k\" \"$(du -sb \"$d\" | cut -f1)\" \"$n\" \"$(readlink -f \"$s\")\" \"$(readlink -f \"$d\")\"",
        source = source_sh(path),
        dest = dest_sh(to),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, path::Path, process::Command};

    fn bash(script: &str, home: &Path) -> String {
        let o = Command::new("bash").arg("-c").arg(script).env("HOME", home).output().unwrap();
        format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
    }

    fn out(text: String) -> gx_proto::vm::VmOutput {
        gx_proto::vm::VmOutput::text(text)
    }

    /// Plays the server's part: what `write_stream` leaves on the destination is the
    /// pieces, base64-encoded, under a temporary folder.
    fn carry(src_tmp: &str, dest_tmp: &str) {
        fs::create_dir_all(dest_tmp).unwrap();
        let mut pieces: Vec<_> = fs::read_dir(format!("{src_tmp}/p")).unwrap().map(|e| e.unwrap().path()).collect();
        pieces.sort();
        for (i, p) in pieces.iter().enumerate() {
            let b64 = base64::engine::general_purpose::STANDARD.encode(fs::read(p).unwrap());
            fs::write(format!("{dest_tmp}/{i:06}"), b64).unwrap();
        }
    }

    #[test]
    fn copies_a_folder_and_a_file_like_cp() {
        let root = std::env::temp_dir().join(format!("gx-transfer-{}", Uuid::new_v4().simple()));
        let (a, b) = (root.join("a"), root.join("b"));
        fs::create_dir_all(a.join("reports/2026 q4")).unwrap();
        fs::write(a.join("reports/2026 q4/it's.csv"), "x,y\n1,2\n").unwrap();
        fs::write(a.join("reports/empty.txt"), "").unwrap();
        fs::write(a.join("one.bin"), vec![7u8; 5 << 20]).unwrap();
        fs::create_dir_all(b.join("in")).unwrap();

        // A folder, into a folder that exists.
        let tmp = root.join("t1").to_string_lossy().to_string();
        let r = Report::parse(&out(bash(&pack_script("reports", &tmp), &a))).unwrap();
        assert!(r.is_dir && r.name == "reports" && r.real.ends_with("/a/reports"), "{}", r.text);
        let dest = root.join("d1").to_string_lossy().to_string();
        carry(&tmp, &dest);
        let o = bash(&unpack_script(&dest, "in", &r.name, true), &b);
        assert!(o.contains("GXPATH:") && o.trim_end().ends_with("/b/in/reports"), "{o}");
        assert_eq!(fs::read_to_string(b.join("in/reports/2026 q4/it's.csv")).unwrap(), "x,y\n1,2\n");
        assert!(b.join("in/reports/empty.txt").exists() && !Path::new(&dest).exists());

        // A file of two pieces, to a new name in a new folder.
        let tmp = root.join("t2").to_string_lossy().to_string();
        let r = Report::parse(&out(bash(&pack_script("~/one.bin", &tmp), &a))).unwrap();
        assert!(!r.is_dir && r.size == 5 << 20);
        assert_eq!(fs::read_dir(format!("{tmp}/p")).unwrap().count(), 2);
        let dest = root.join("d2").to_string_lossy().to_string();
        carry(&tmp, &dest);
        let o = bash(&unpack_script(&dest, "new/copy.bin", &r.name, false), &b);
        assert!(o.trim_end().ends_with("/b/new/copy.bin"), "{o}");
        assert_eq!(fs::read(b.join("new/copy.bin")).unwrap(), vec![7u8; 5 << 20]);

        // An empty file has no pieces.
        let tmp = root.join("t3").to_string_lossy().to_string();
        let r = Report::parse(&out(bash(&pack_script("reports/empty.txt", &tmp), &a))).unwrap();
        assert_eq!(r.size, 0);
        let o = bash(&unpack_script(&root.join("d3").to_string_lossy(), "~/", &r.name, false), &b);
        assert!(o.trim_end().ends_with("/b/empty.txt"), "{o}");

        // Refusals.
        let tmp = root.join("t4").to_string_lossy().to_string();
        assert!(Report::parse(&out(bash(&pack_script("nope", &tmp), &a))).unwrap_err().contains("does not exist"));
        assert!(Report::parse(&out(bash(&pack_script("/", &tmp), &a))).unwrap_err().contains("whole file system"));
        fs::create_dir_all(root.join("d5")).unwrap();
        let o = bash(&unpack_script(&root.join("d5").to_string_lossy(), "in", "reports", false), &b);
        assert!(o.contains("GXERR:") && o.contains("is a folder"), "{o}");

        // Both ends on one computer.
        let o = out(bash(&local_script("reports", "backup/"), &a));
        let r = Report::parse(&o).unwrap();
        assert!(r.is_dir && r.get("GXPATH:").unwrap().ends_with("/a/backup/reports"), "{}", r.text);
        assert!(a.join("backup/reports/2026 q4/it's.csv").exists());
        let o = out(bash(&local_script("one.bin", "one.bin"), &a));
        assert!(Report::parse(&o).unwrap_err().contains("same path"));
        fs::remove_dir_all(&root).unwrap();
    }
}
