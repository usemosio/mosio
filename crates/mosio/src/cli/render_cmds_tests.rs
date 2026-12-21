//! Tests for `render_cmds` (kept apart so the module stays under the file-size limit).

use super::*;

#[test]
fn the_renders_own_output_is_not_an_edit() {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join("mosio.json"), "{}").unwrap();
    std::fs::create_dir_all(d.path().join("scenes")).unwrap();
    std::fs::write(d.path().join("scenes/a.html"), "a").unwrap();
    let base = revision::tree_files(d.path()).unwrap();
    let out = d.path().join("out.mp4");
    std::fs::write(&out, "video").unwrap();
    std::fs::write(d.path().join("out.frames.json"), "{}").unwrap();
    std::fs::write(d.path().join("out.trace.json"), "{}").unwrap();
    assert!(!changed_besides(d.path(), &base, &own_outputs(&out)).unwrap());
    std::fs::write(d.path().join("scenes/a.html"), "b").unwrap();
    assert!(changed_besides(d.path(), &base, &own_outputs(&out)).unwrap());
}

/// `mosio render . -o out.mp4` in the project root, however the two paths are spelled (`.`, `..`, a symlinked
/// folder): the output and its sidecars are still the render's own files.
#[test]
fn the_output_in_the_project_root_is_recognised_however_the_paths_are_spelled() {
    let d = tempfile::tempdir().unwrap();
    let proj = d.path().join("proj");
    std::fs::create_dir_all(proj.join("scenes")).unwrap();
    std::fs::write(proj.join("mosio.json"), "{}").unwrap();
    let base = revision::tree_files(&proj).unwrap();
    // the project as `proj/.`, the output through `scenes/..`
    let out = proj.join("scenes").join("..").join("out.mp4");
    for f in ["out.mp4", "out.frames.json", "out.trace.json"] {
        std::fs::write(proj.join(f), "x").unwrap();
    }
    assert!(!changed_besides(&proj.join("."), &base, &own_outputs(&out)).unwrap());
    #[cfg(unix)]
    {
        let link = d.path().join("link");
        std::os::unix::fs::symlink(&proj, &link).unwrap();
        assert!(!changed_besides(&proj, &base, &own_outputs(&link.join("out.mp4"))).unwrap());
    }
    std::fs::write(proj.join("other.txt"), "edit").unwrap();
    assert!(changed_besides(&proj, &base, &own_outputs(&out)).unwrap());
}

#[test]
fn the_default_quality_is_high_on_every_platform() {
    // no cfg: one constant for Linux, macOS and Windows, GPU or not, local or cloud; only $MOSIO_QUALITY overrides it
    assert_eq!(PLATFORM_DEFAULT_QUALITY, "high");
    assert_eq!(capture_of_quality(PLATFORM_DEFAULT_QUALITY).unwrap(), MASTER_CAPTURE);
    assert_eq!(capture_of_quality("fast").unwrap(), DRAFT_CAPTURE);
}
