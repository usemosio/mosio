//! The installers: Chromium, FFmpeg, fonts (with the fontconfig file) and the scene libraries.

use super::error::{Result, SetupError};
use super::fetch::{
    download, download_with_mirrors, gunzip, has_sha, make_executable, safe_rel, tmp_path, untar_picked, unzip_all, unzip_member, verify,
};
use super::lock::{Lock, Pinned};
use super::{Layout, Log, progress};
use std::fs;
use std::path::Path;
use std::time::Instant;

/// What an installer did: bytes downloaded and seconds taken.
pub(crate) struct Done {
    pub bytes: u64,
    pub seconds: f64,
}

fn io(p: &Path) -> impl Fn(std::io::Error) -> SetupError + '_ {
    move |e| SetupError::io(p, e)
}

fn fresh_dir(p: &Path) -> Result<()> {
    let _ = fs::remove_dir_all(p);
    fs::create_dir_all(p).map_err(io(p))
}

/// macOS: drop a quarantine attribute so Gatekeeper does not block the tools.
fn unquarantine(p: &Path) {
    if cfg!(target_os = "macos") {
        let _ = std::process::Command::new("xattr").args(["-dr", "com.apple.quarantine"]).arg(p).status();
    }
}

pub(crate) fn chromium(home: &Path, lock: &Lock, l: &Layout, log: &Log) -> Result<Done> {
    let c = &lock.chrome;
    let t0 = Instant::now();
    log(&format!("Chromium {} (chrome-headless-shell, {})", c.version, c.url));
    let zip = home.join("downloads").join(format!("chrome-headless-shell-{}-{}.zip", c.version, &c.zip_sha256[..12]));
    let (bytes, source) = download_with_mirrors(
        &c.url,
        &c.mirrors,
        |u| download(u, &zip, Some(&c.zip_sha256), "chrome-headless-shell zip", &mut progress("downloading", log)),
        |u, e| log(&format!("  {u} failed ({e}), trying the next source")),
    )?;
    if source != c.url {
        log(&format!("  downloaded from mirror {source}"));
    }
    let tmp = tmp_path(&l.chrome_dir);
    fresh_dir(&tmp)?;
    let r = unzip_all(&zip, &tmp).and_then(|()| {
        verify(&tmp.join(&c.binary_relpath), &c.binary_sha256, "chrome-headless-shell binary after unzip")?;
        let _ = fs::remove_dir_all(&l.chrome_dir);
        fs::rename(&tmp, &l.chrome_dir).map_err(io(&l.chrome_dir))
    });
    if let Err(e) = r {
        let _ = fs::remove_dir_all(&tmp);
        return Err(e);
    }
    unquarantine(&l.chrome_dir);
    let _ = fs::remove_file(&zip);
    log(&format!("  installed at {}", l.chrome_dir.display()));
    Ok(Done { bytes, seconds: t0.elapsed().as_secs_f64() })
}

fn ffmpeg_binary(
    home: &Path,
    name: &str,
    spec: &Pinned,
    archive_zip: bool,
    dest: &Path,
    log: &Log,
    zips: &mut Vec<(String, std::path::PathBuf)>,
) -> Result<u64> {
    let tmp = tmp_path(dest);
    let mut bytes = 0;
    if archive_zip {
        let sha = spec.zip_sha256.as_deref().unwrap_or_default();
        let zip = match zips.iter().find(|(s, _)| s == sha) {
            Some((_, z)) => z.clone(),
            None => {
                let z = home.join("downloads").join(format!("ffmpeg-{}.zip", &sha[..sha.len().min(12)]));
                bytes += download(&spec.url, &z, Some(sha), &format!("{name} zip"), &mut progress(name, log))?;
                zips.push((sha.to_string(), z.clone()));
                z
            }
        };
        unzip_member(&zip, spec.member.as_deref().unwrap_or(name), &tmp)?;
    } else {
        let gz = home.join("downloads").join(format!("{name}.gz"));
        bytes += download(&spec.url, &gz, spec.gz_sha256.as_deref(), &format!("{name} gz"), &mut progress(name, log))?;
        let r = gunzip(&gz, &tmp);
        let _ = fs::remove_file(&gz);
        r?;
    }
    if let Err(e) = verify(&tmp, &spec.binary_sha256, &format!("{name} binary")) {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    make_executable(&tmp)?;
    fs::rename(&tmp, dest).map_err(io(dest))?;
    Ok(bytes)
}

pub(crate) fn ffmpeg(home: &Path, lock: &Lock, l: &Layout, log: &Log) -> Result<Done> {
    let s = &lock.ffmpeg;
    let t0 = Instant::now();
    log(&format!("FFmpeg {} static build (GPL-3.0-or-later; downloaded for you, not shipped in the npm package)", s.version));
    fs::create_dir_all(&l.ffmpeg_bin).map_err(io(&l.ffmpeg_bin))?;
    let zip = s.archive.as_deref() == Some("zip");
    let mut zips = Vec::new();
    let mut bytes = ffmpeg_binary(home, "ffmpeg", &s.ffmpeg, zip, &l.ffmpeg, log, &mut zips)?;
    bytes += ffmpeg_binary(home, "ffprobe", &s.ffprobe, zip, &l.ffprobe, log, &mut zips)?;
    for (_, z) in zips {
        let _ = fs::remove_file(z);
    }
    unquarantine(&l.ffmpeg_bin);
    let lic = l.ffmpeg_bin.parent().unwrap_or(&l.ffmpeg_bin).join("LICENSE.txt");
    bytes += download(&s.license_file.url, &lic, Some(&s.license_file.sha256), "FFmpeg licence text", &mut |_, _| {})?;
    log(&format!("  installed at {}", l.ffmpeg_bin.display()));
    Ok(Done { bytes, seconds: t0.elapsed().as_secs_f64() })
}

fn xml_esc(x: &str) -> String {
    x.replace('&', "&amp;").replace('<', "&lt;")
}

/// The fontconfig file the browser reads: the system configuration, the downloaded font directory, the pinned emoji
/// font preferred for the generic "emoji" family, and "Inter" resolving to the downloaded "Inter Variable" file.
fn fontconfig(lock: &Lock, l: &Layout) -> String {
    let fonts = l.font_file.parent().unwrap_or(&l.font_file);
    let cache = l.font_conf.parent().unwrap_or(&l.font_conf).join("cache");
    let mut alias = String::new();
    if let Some(e) = &lock.emoji {
        alias += &format!(
            "  <alias binding=\"same\">\n    <family>emoji</family>\n    <prefer><family>{}</family></prefer>\n  </alias>\n",
            xml_esc(&e.family)
        );
    }
    let fam = xml_esc(&lock.font.family);
    // InterVariable.ttf names its family "Inter Variable", so a page asking for "Inter" would not find it
    alias += &format!(
        "  <match target=\"pattern\">\n    <test qual=\"any\" name=\"family\"><string>{fam}</string></test>\n    <edit name=\"family\" mode=\"prepend\" binding=\"same\"><string>{fam} Variable</string></edit>\n  </match>\n"
    );
    format!(
        "<?xml version=\"1.0\"?>\n<!DOCTYPE fontconfig SYSTEM \"urn:fontconfig:fonts.dtd\">\n<fontconfig>\n  <include ignore_missing=\"yes\">/etc/fonts/fonts.conf</include>\n  <dir>{}</dir>\n  <cachedir>{}</cachedir>\n{alias}</fontconfig>\n",
        xml_esc(&fonts.display().to_string()),
        xml_esc(&cache.display().to_string())
    )
}

pub(crate) fn fonts(_home: &Path, lock: &Lock, l: &Layout, log: &Log) -> Result<Done> {
    let f = &lock.font;
    let t0 = Instant::now();
    let mut bytes = 0;
    let none = &mut |_: u64, _: u64| {};
    if !has_sha(&l.font_file, &f.file_sha256) && !super::system_has_inter() {
        log(&format!("Font {} {} ({})", f.family, f.version, f.license));
        bytes += download(&f.url, &l.font_file, Some(&f.file_sha256), "Inter font", none)?;
        let lic = l.font_file.with_file_name("Inter-LICENSE.txt");
        bytes += download(&f.license_file.url, &lic, Some(&f.license_file.sha256), "Inter licence", none)?;
    }
    // always the pinned emoji file, even where a system emoji font exists: its version may differ from the cloud image's
    if let (Some(e), Some(file)) = (&lock.emoji, &l.emoji_file)
        && !has_sha(file, &e.file_sha256)
    {
        log(&format!("Font {} {} ({})", e.family, e.version, e.license));
        bytes += download(&e.url, file, Some(&e.file_sha256), "emoji font", none)?;
        let lic = file.with_file_name("NotoColorEmoji-LICENSE.txt");
        bytes += download(&e.license_file.url, &lic, Some(&e.license_file.sha256), "emoji font licence", none)?;
    }
    if let Some(dir) = l.font_conf.parent() {
        fs::create_dir_all(dir).map_err(io(dir))?;
    }
    fs::write(&l.font_conf, fontconfig(lock, l)).map_err(io(&l.font_conf))?;
    log(&format!("  installed in {}", l.font_file.parent().unwrap_or(&l.font_file).display()));
    Ok(Done { bytes, seconds: t0.elapsed().as_secs_f64() })
}

pub(crate) fn libraries(home: &Path, lock: &Lock, log: &Log) -> Result<Done> {
    let t0 = Instant::now();
    let mut bytes = 0;
    for (name, lib) in &lock.libraries {
        let dir = home.join("lib").join(format!("{name}@{}", lib.version));
        let file = lib.file();
        if has_sha(&dir.join(&file), &lib.file_sha256) {
            continue;
        }
        log(&format!("Library {name}@{} ({})", lib.version, lib.tarball));
        let tgz = home.join("downloads").join(format!("{name}-{}.tgz", lib.version));
        bytes += download(&lib.tarball, &tgz, Some(&lib.tarball_sha256), &format!("{name} tarball"), &mut |_, _| {})?;
        let tmp = tmp_path(&dir);
        fresh_dir(&tmp)?;
        // extract_dirs keeps the layout below the package root (three: build/, examples/jsm/); otherwise the one file
        let pick = |p: &str| -> Option<String> {
            match &lib.extract_dirs {
                Some(dirs) => dirs
                    .iter()
                    .any(|d| p == d || p.strip_prefix(d.as_str()).is_some_and(|r| r.starts_with('/')))
                    .then(|| p.split('/').skip(1).collect::<Vec<_>>().join("/")),
                None => (p == lib.file_in_tarball).then(|| p.rsplit('/').next().unwrap_or_default().to_string()),
            }
        };
        let r = untar_picked(&tgz, &tmp, &pick).and_then(|()| {
            debug_assert!(safe_rel(&file));
            verify(&tmp.join(&file), &lib.file_sha256, &format!("{name} {file} after extraction"))?;
            let _ = fs::remove_dir_all(&dir);
            if let Some(p) = dir.parent() {
                fs::create_dir_all(p).map_err(io(p))?;
            }
            fs::rename(&tmp, &dir).map_err(io(&dir))
        });
        let _ = fs::remove_file(&tgz);
        if let Err(e) = r {
            let _ = fs::remove_dir_all(&tmp);
            return Err(e);
        }
        log(&format!("  installed at {}", dir.display()));
    }
    Ok(Done { bytes, seconds: t0.elapsed().as_secs_f64() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fontconfig_has_the_inter_alias_and_the_emoji_preference() {
        let lock = Lock::parse(super::super::lock::EMBEDDED).expect("lock");
        let l = Layout::new(Path::new("/h"), &lock);
        let x = fontconfig(&lock, &l);
        assert!(x.contains("<string>Inter Variable</string>"), "{x}");
        assert!(x.contains("fonts</dir>"), "{x}");
        assert_eq!(x.contains("<family>emoji</family>"), lock.emoji.is_some());
    }
}
