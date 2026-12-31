//! The graphics cards Windows lists (DXGI), which are the ones ANGLE can draw on there, and the choice of one:
//! `--gl-adapter <text>` or `MNEXT_GL_ADAPTER`, a part of its name. Without it ANGLE takes the first card Windows lists.

const ASKED: &str = "MNEXT_GL_ADAPTER";

/// One card. Its `luid` is Windows' number for it until the machine restarts.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(not(windows), allow(dead_code))]
pub struct Adapter { pub name: String, pub device: u32, pub luid: (i32, u32), /* Windows' own rasterizer on the processor */ pub software: bool }

/// All of them, in Windows' order. Other systems have no such list: empty.
#[cfg(not(windows))]
pub fn list() -> Vec<Adapter> { vec![] }
#[cfg(windows)]
pub fn list() -> Vec<Adapter> {
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIFactory1};
    // SAFETY: plain DXGI calls; the objects are released when they are dropped
    unsafe {
        let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() else { return vec![] };
        (0..).map_while(|i| factory.EnumAdapters1(i).ok()).filter_map(|a| a.GetDesc1().ok()).map(|d| Adapter {
            name: String::from_utf16_lossy(&d.Description).trim_end_matches('\0').trim().to_string(),
            device: d.DeviceId,
            luid: (d.AdapterLuid.HighPart, d.AdapterLuid.LowPart),
            software: d.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0,
        }).collect()
    }
}

/// Reads `--gl-adapter`, for this process and those it starts, and looks whether it can be had: a wrong one ends the
/// program before anything is drawn.
pub fn option(args: &[String]) -> Result<(), String> {
    if let Some(i) = args.iter().position(|a| a == "--gl-adapter") {
        let text = args.get(i + 1).filter(|t| !t.trim().is_empty() && !t.starts_with("--")).ok_or("--gl-adapter: a part of a graphics card's name is missing")?;
        // SAFETY: no other thread reads the environment yet
        unsafe { std::env::set_var(ASKED, text) };
    }
    chosen().map(drop)
}
/// The card that was asked for; none when nobody asked (an empty `MNEXT_GL_ADAPTER` does not ask).
pub fn chosen() -> Result<Option<Adapter>, String> {
    match std::env::var(ASKED).ok().filter(|t| !t.trim().is_empty()) { Some(text) => find(&text).map(Some), None => Ok(None) }
}
#[cfg(windows)]
fn find(text: &str) -> Result<Adapter, String> {
    if std::env::var("MNEXT_GL_DEVICE").is_ok_and(|v| v == "cpu") { return Err(format!("--gl-adapter ({ASKED}) asks for a graphics card and MNEXT_GL_DEVICE=cpu for none")); }
    let mut all = list();
    let i = pick(text, &all)?;
    Ok(all.swap_remove(i))
}
#[cfg(not(windows))]
fn find(_: &str) -> Result<Adapter, String> {
    Err(format!("--gl-adapter ({ASKED}) chooses a graphics card on Windows only{}", if cfg!(target_os = "macos") { "; on macOS WebGL is drawn on the card macOS gives" } else {
        "; on Linux --gl-device (MNEXT_GL_DEVICE) chooses between the card of the Vulkan driver and the processor (VK_ICD_FILENAMES names another driver, ANGLE_PREFERRED_DEVICE a card by its whole Vulkan name)" }))
}
/// The first card with `text` in its name, in any case of letters.
#[cfg_attr(not(windows), allow(dead_code))]
fn pick(text: &str, all: &[Adapter]) -> Result<usize, String> {
    let want = text.trim().to_lowercase();
    all.iter().position(|a| a.name.to_lowercase().contains(&want)).ok_or_else(|| {
        let names: Vec<_> = all.iter().map(|a| format!("\"{}\"", a.name)).collect();
        format!("--gl-adapter ({ASKED}): no graphics card has \"{}\" in its name; there {}", text.trim(), if names.is_empty() { "are none".into() } else { format!("is {}", names.join(", ")) })
    })
}

/// Whether the name ANGLE gives what it draws with is this card's: `ANGLE (<maker>, <card> (0x<device>) Direct3D11 ...)`.
pub fn is(card: &Adapter, renderer: &str) -> bool { renderer.contains(&format!("(0x{:08X})", card.device)) }
/// The one of `all` that ANGLE says it draws with.
pub fn drawing(all: &[Adapter], renderer: &str) -> Option<usize> {
    all.iter().position(|a| is(a, renderer) && renderer.contains(&a.name)).or_else(|| all.iter().position(|a| is(a, renderer)))
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    pub fn laptop() -> Vec<Adapter> {
        let card = |name: &str, device, low, software| Adapter { name: name.into(), device, luid: (0, low), software };
        vec![card("Intel(R) Iris(R) Xe Graphics", 0x9A49, 0xD1A5, false), card("NVIDIA GeForce RTX 3060 Laptop GPU", 0x2520, 0xE0B7, false), card("Microsoft Basic Render Driver", 0x8C, 0xF1C2, true)]
    }
    #[test]
    fn a_card_is_chosen_by_a_part_of_its_name() {
        let all = laptop();
        for (text, at) in [("nvidia", 1), ("RTX 3060", 1), (" intel ", 0), ("iris(r) xe", 0), ("basic render", 2)] { assert_eq!(pick(text, &all), Ok(at), "{text}"); }
        // of two that fit, the first
        assert_eq!(pick("r", &all), Ok(0));
        let e = pick("radeon", &all).unwrap_err();
        assert!(e.contains("\"radeon\"") && all.iter().all(|a| e.contains(&a.name)), "{e}");
        assert!(pick("nvidia", &[]).unwrap_err().ends_with("there are none"));
    }
    #[test]
    fn the_option_needs_a_name() {
        for args in [&["--gl-adapter"][..], &["--gl-adapter", ""], &["--gl-adapter", "--check"]] {
            assert!(option(&args.iter().map(|a| a.to_string()).collect::<Vec<_>>()).unwrap_err().contains("missing"));
        }
    }
    #[test]
    fn the_card_that_draws_is_found_by_what_angle_says() {
        let all = laptop();
        let at = |r: &str| drawing(&all, r);
        assert_eq!(at("ANGLE (Intel, Intel(R) Iris(R) Xe Graphics (0x00009A49) Direct3D11 vs_5_0 ps_5_0, D3D11)"), Some(0));
        assert_eq!(at("ANGLE (NVIDIA, NVIDIA GeForce RTX 3060 Laptop GPU (0x00002520) Direct3D11 vs_5_0 ps_5_0, D3D11)"), Some(1));
        assert_eq!(at("ANGLE (Google, Vulkan 1.3.0 (SwiftShader Device (Subzero) (0x0000C0DE)), SwiftShader driver)"), None);
        assert_eq!(drawing(&[], "ANGLE (Intel, Intel(R) Iris(R) Xe Graphics (0x00009A49) Direct3D11)"), None);
    }
}
