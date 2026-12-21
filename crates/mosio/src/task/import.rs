//! `TASK=import`: the video of one social post, fetched with yt-dlp (what `mosio-import`, import.sh, did in the Node
//! image). It is the one task with a network; the container still holds no credentials and the root is read-only.
//!
//! - `job/ytdlp.args`: yt-dlp's arguments, NUL separated, written by the worker (the extractor allowlist, the limits
//!   and `-- <url>` last); everything about what may be fetched is decided there;
//! - `out/source.mp4`, `out/import.log` (yt-dlp's words, at most 64 KB), `out/result.json` `{ok, exit}`.
//!
//! yt-dlp is run directly (no shell) with its own output path, so the worker's arguments never name one. No config,
//! cache or cookies are read (`HOME` and the cache are the scratch folder) and the environment is not passed on, so the
//! manifest's signed URLs are not in yt-dlp's reach. yt-dlp is the PyInstaller build: it unpacks into `TMPDIR`, which
//! must allow exec (Cloud Run's memory file system does).

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::process::{Command, Stdio};

/// The most of yt-dlp's words kept: the end is where it says what went wrong.
const LOG_CAP: u64 = 64 * 1024;

/// The NUL separated arguments of `ytdlp.args` (a trailing NUL ends the last one).
fn read_args(file: &Path) -> Option<Vec<std::ffi::OsString>> {
    let raw = std::fs::read(file).ok()?;
    let raw = raw.strip_suffix(&[0]).unwrap_or(&raw);
    if raw.is_empty() {
        return Some(Vec::new());
    }
    Some(raw.split(|b| *b == 0).map(|a| std::ffi::OsString::from(String::from_utf8_lossy(a).into_owned())).collect())
}

fn write_result(out: &Path, code: i32) {
    let _ = std::fs::write(out.join("result.json"), format!("{{\"ok\":{},\"exit\":{code}}}\n", code == 0));
}

/// yt-dlp's exit code; a signal is 128 + its number, as the shell reports it.
#[cfg(unix)]
fn exit_code(status: std::process::ExitStatus) -> i32 {
    use std::os::unix::process::ExitStatusExt;
    status.code().unwrap_or_else(|| 128 + status.signal().unwrap_or(0))
}

#[cfg(not(unix))]
fn exit_code(status: std::process::ExitStatus) -> i32 {
    status.code().unwrap_or(1)
}

/// Runs yt-dlp (`YTDLP_PATH`, default `yt-dlp` on the PATH) with the worker's arguments; returns its exit code.
pub fn run(get: &dyn Fn(&str) -> Option<String>, job: &Path, out: &Path, work: &Path) -> i32 {
    let Some(args) = read_args(&job.join("ytdlp.args")) else {
        write_result(out, 2);
        return 2;
    };
    let log_path = work.join("ytdlp.log");
    let run = || -> std::io::Result<i32> {
        let log = File::create(&log_path)?;
        let status = Command::new(get("YTDLP_PATH").unwrap_or_else(|| "yt-dlp".into()))
            .arg("-o")
            .arg(out.join("source.mp4"))
            .args(&args)
            .current_dir(work)
            .env_clear()
            .env("PATH", get("PATH").unwrap_or_else(|| "/usr/local/bin:/usr/bin:/bin".into()))
            .env("LANG", get("LANG").unwrap_or_else(|| "C.UTF-8".into()))
            .env("HOME", work)
            .env("XDG_CACHE_HOME", work)
            .env("TMPDIR", work)
            .stdin(Stdio::null())
            .stdout(log.try_clone()?)
            .stderr(log)
            .status()?;
        Ok(exit_code(status))
    };
    let code = run().unwrap_or_else(|e| {
        let _ = std::fs::write(&log_path, format!("yt-dlp tidak bisa dijalankan: {e}\n"));
        127
    });
    let _ = std::fs::write(out.join("import.log"), tail(&log_path));
    write_result(out, code);
    code
}

fn tail(file: &Path) -> Vec<u8> {
    let Ok(mut f) = File::open(file) else { return Vec::new() };
    let len = f.metadata().map_or(0, |m| m.len());
    let _ = f.seek(SeekFrom::Start(len.saturating_sub(LOG_CAP)));
    let mut buf = Vec::new();
    let _ = f.read_to_end(&mut buf);
    buf
}

#[cfg(all(test, unix))]
mod tests {
    #![expect(clippy::unwrap_used, reason = "tests: an unexpected error is the failure")]
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    /// A stand-in yt-dlp: records its arguments and, unless the URL says `fail`, writes the `-o` file.
    fn fake(dir: &Path) -> std::path::PathBuf {
        let p = dir.join("fake-ytdlp");
        std::fs::write(
            &p,
            "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"$HOME/seen.txt\"\nenv | grep -c TASK_MANIFEST >> \"$HOME/seen.txt\"\n\
             echo hello-from-ytdlp\n\
             for last; do :; done\n\
             [ \"$last\" = fail ] && { echo boom >&2; exit 3; }\n\
             printf 'xxxxftypmp42' > \"$2\"\n",
        )
        .unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        p
    }

    fn exec(args: &[u8], tool: &Path, dir: &Path) -> i32 {
        let (job, out) = (dir.join("job"), dir.join("out"));
        std::fs::create_dir_all(&job).unwrap();
        std::fs::create_dir_all(&out).unwrap();
        std::fs::write(job.join("ytdlp.args"), args).unwrap();
        let tool = tool.to_str().unwrap().to_string();
        let get = move |k: &str| match k {
            "YTDLP_PATH" => Some(tool.clone()),
            "TASK_MANIFEST" => Some("secret".into()),
            _ => None,
        };
        run(&get, &job, &out, dir)
    }

    #[test]
    fn import_passes_the_workers_arguments_as_they_are_and_writes_the_three_outputs() {
        let d = tempfile::tempdir().unwrap();
        let tool = fake(d.path());
        assert_eq!(exec(b"--ignore-config\0--match-filters\0!is_live & a b\0--\0https://x/y z\0", &tool, d.path()), 0);
        let seen = std::fs::read_to_string(d.path().join("seen.txt")).unwrap();
        let out = d.path().join("out");
        assert_eq!(
            seen,
            format!("-o\n{}\n--ignore-config\n--match-filters\n!is_live & a b\n--\nhttps://x/y z\n0\n", out.join("source.mp4").display())
        );
        assert_eq!(&std::fs::read(out.join("source.mp4")).unwrap()[4..8], b"ftyp");
        assert_eq!(std::fs::read_to_string(out.join("import.log")).unwrap(), "hello-from-ytdlp\n");
        assert_eq!(std::fs::read_to_string(out.join("result.json")).unwrap().trim(), r#"{"ok":true,"exit":0}"#);

        let d = tempfile::tempdir().unwrap();
        let tool = fake(d.path());
        assert_eq!(exec(b"--\0fail\0", &tool, d.path()), 3);
        let out = d.path().join("out");
        assert_eq!(std::fs::read_to_string(out.join("import.log")).unwrap(), "hello-from-ytdlp\nboom\n");
        assert_eq!(std::fs::read_to_string(out.join("result.json")).unwrap().trim(), r#"{"ok":false,"exit":3}"#);
    }
}
