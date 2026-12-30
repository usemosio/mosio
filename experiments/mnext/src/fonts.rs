//! Questions to fontconfig, answered in this process: `fc-match` and `fc-list` read its whole configuration again for
//! every one of the thirty or so that a page takes. The answers are the programs' own, as the library is the same;
//! where it cannot be loaded the programs are asked.
use libloading::Library;
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::sync::OnceLock;

type Pattern = *mut c_void;
#[repr(C)]
struct Set { count: c_int, room: c_int, fonts: *mut Pattern }

struct Fontconfig {
    parse: unsafe extern "C" fn(*const c_char) -> Pattern,
    substitute: unsafe extern "C" fn(*mut c_void, Pattern, c_int) -> c_int,
    defaults: unsafe extern "C" fn(Pattern),
    find: unsafe extern "C" fn(*mut c_void, Pattern, *mut c_int) -> Pattern,
    list: unsafe extern "C" fn(*mut c_void, Pattern, *mut c_void) -> *mut Set,
    format: unsafe extern "C" fn(Pattern, *const c_char) -> *mut c_char,
    free: unsafe extern "C" fn(*mut c_char),
    destroy: unsafe extern "C" fn(Pattern),
    destroy_set: unsafe extern "C" fn(*mut Set),
}

fn library() -> Option<&'static Fontconfig> {
    static LOADED: OnceLock<Option<Fontconfig>> = OnceLock::new();
    LOADED.get_or_init(|| {
        // SAFETY: fontconfig's own library; the types are those of its header, and it is never unloaded
        unsafe {
            let l = Library::new("libfontconfig.so.1").ok()?;
            let init: unsafe extern "C" fn() -> c_int = *l.get(b"FcInit\0").ok()?;
            let f = Fontconfig {
                parse: *l.get(b"FcNameParse\0").ok()?,
                substitute: *l.get(b"FcConfigSubstitute\0").ok()?,
                defaults: *l.get(b"FcDefaultSubstitute\0").ok()?,
                find: *l.get(b"FcFontMatch\0").ok()?,
                list: *l.get(b"FcFontList\0").ok()?,
                format: *l.get(b"FcPatternFormat\0").ok()?,
                free: *l.get(b"FcStrFree\0").ok()?,
                destroy: *l.get(b"FcPatternDestroy\0").ok()?,
                destroy_set: *l.get(b"FcFontSetDestroy\0").ok()?,
            };
            std::mem::forget(l);
            (init() != 0).then_some(f)
        }
    }).as_ref()
}

impl Fontconfig {
    /// # Safety
    /// `p` is a pattern.
    unsafe fn text(&self, p: Pattern, format: &CStr) -> Vec<u8> {
        // SAFETY: the answer is a string of the library's, freed by it
        unsafe {
            let s = (self.format)(p, format.as_ptr());
            if s.is_null() { return vec![]; }
            let text = CStr::from_ptr(s).to_bytes().to_vec();
            (self.free)(s);
            text
        }
    }

    fn matched(&self, pattern: &CStr, format: &CStr) -> Option<String> {
        // SAFETY: both patterns are checked, and given back; a null configuration is the current one
        unsafe {
            let p = (self.parse)(pattern.as_ptr());
            if p.is_null() { return None; }
            (self.substitute)(std::ptr::null_mut(), p, 0);
            (self.defaults)(p);
            let mut result = 0;
            let found = (self.find)(std::ptr::null_mut(), p, &mut result);
            (self.destroy)(p);
            if found.is_null() { return None; }
            let text = self.text(found, format);
            (self.destroy)(found);
            String::from_utf8(text).ok()
        }
    }

    fn listed(&self, pattern: &CStr, format: &CStr) -> Option<String> {
        // SAFETY: as above; without a list of names each font comes with all it has
        unsafe {
            let p = (self.parse)(pattern.as_ptr());
            if p.is_null() { return None; }
            let set = (self.list)(std::ptr::null_mut(), p, std::ptr::null_mut());
            (self.destroy)(p);
            if set.is_null() { return None; }
            let mut text = vec![];
            for i in 0..usize::try_from((*set).count).unwrap_or(0) { text.extend(self.text(*(*set).fonts.add(i), format)); }
            (self.destroy_set)(set);
            String::from_utf8(text).ok()
        }
    }
}

/// Skia's font manager, made once: every new one reads the machine's whole font list.
pub fn manager() -> skia_safe::FontMgr {
    thread_local! { static MANAGER: skia_safe::FontMgr = skia_safe::FontMgr::new(); }
    MANAGER.with(Clone::clone)
}

fn program(name: &str, format: &str, pattern: &str) -> Option<String> {
    let o = std::process::Command::new(name).args(["-f", format, pattern]).output().ok()?;
    if !o.status.success() { return None; }
    String::from_utf8(o.stdout).ok()
}

/// `fc-match -f <format> <pattern>`: the font the machine has for a pattern.
pub fn matched(format: &str, pattern: &str) -> Option<String> {
    let Some(f) = library() else { return program("fc-match", format, pattern) };
    f.matched(&CString::new(pattern).ok()?, &CString::new(format).ok()?)
}

/// `fc-list -f <format> <pattern>`: every font of the machine that has what a pattern asks for.
pub fn listed(format: &str, pattern: &str) -> Option<String> {
    let Some(f) = library() else { return program("fc-list", format, pattern) };
    f.listed(&CString::new(pattern).ok()?, &CString::new(format).ok()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_answers_are_those_of_the_programs() {
        if library().is_none() || program("fc-match", "%{file}", "serif").is_none() { return; }
        for p in ["Arial", "Arial:bold", "Times New Roman:italic", "Courier New:bold:italic", "system-ui", "emoji", "no such font", ":charset=2713:scalable=true", ":charset=4e2d:scalable=true", "serif:charset=5d0"] {
            assert_eq!(matched("%{weight}\n%{file}", p), program("fc-match", "%{weight}\n%{file}", p), "{p}");
            let family = matched("%{family[0]}", p).unwrap();
            assert_eq!(Some(&family), program("fc-match", "%{family[0]}", p).as_ref());
            assert_eq!(listed("%{file}\n", &format!(":family={family}")), program("fc-list", "%{file}\n", &format!(":family={family}")), "{family}");
        }
        assert_eq!(listed("%{file}\n", ":family=no such font").as_deref(), Some(""));
    }
}
