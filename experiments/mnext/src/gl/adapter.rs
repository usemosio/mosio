//! The graphics cards Windows lists (DXGI), which are the ones ANGLE can draw on there.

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
    fn the_card_that_draws_is_found_by_what_angle_says() {
        let all = laptop();
        let at = |r: &str| drawing(&all, r);
        assert_eq!(at("ANGLE (Intel, Intel(R) Iris(R) Xe Graphics (0x00009A49) Direct3D11 vs_5_0 ps_5_0, D3D11)"), Some(0));
        assert_eq!(at("ANGLE (NVIDIA, NVIDIA GeForce RTX 3060 Laptop GPU (0x00002520) Direct3D11 vs_5_0 ps_5_0, D3D11)"), Some(1));
        assert_eq!(at("ANGLE (Google, Vulkan 1.3.0 (SwiftShader Device (Subzero) (0x0000C0DE)), SwiftShader driver)"), None);
        assert_eq!(drawing(&[], "ANGLE (Intel, Intel(R) Iris(R) Xe Graphics (0x00009A49) Direct3D11)"), None);
    }
}
