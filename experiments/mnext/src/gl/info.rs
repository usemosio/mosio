//! `mnext gl-info [--gl <dir>] [--gl-adapter <text>]`: what WebGL would be drawn with here, without a page. One line of JSON, exit code 0:
//! `{"webgl": <as in a report>, "renderer": <ANGLE's name for it>, "adapters": [{"name", "chosen", "software"}]}`, or
//! `{"webgl": "none", "error": <why>}`. `mosio doctor` reads it.
use super::{Driver, Gl, adapter};
use serde_json::{Value, json};
use std::path::Path;

pub fn info(dir: &Path) -> Value {
    // (WebGL 1 where a card has no WebGL 2)
    let made = Driver::load(dir).and_then(|mut d| {
        Gl::new(&mut d, 1, 2, 16, 16, true, true, false, false, true).or_else(|_| Gl::new(&mut d, 1, 1, 16, 16, true, true, false, false, true))?;
        Ok(d)
    });
    match made { Ok(d) => { let (what, name) = d.drew(); said(what, name, &adapter::list(), d.card.as_ref()) } Err(e) => failed(&e) }
}
fn said(what: &str, renderer: &str, all: &[adapter::Adapter], asked: Option<&adapter::Adapter>) -> Value {
    // (of two cards of one kind, ANGLE's name does not tell which)
    let at = all.iter().position(|a| Some(a) == asked).or_else(|| adapter::drawing(all, renderer));
    let adapters: Vec<Value> = all.iter().enumerate().map(|(i, a)| json!({ "name": a.name, "chosen": Some(i) == at, "software": a.software })).collect();
    json!({ "webgl": what, "renderer": renderer, "adapters": adapters })
}
pub fn failed(why: &str) -> Value { json!({ "webgl": "none", "error": why }) }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_has_the_fields_mosio_reads() {
        let r = "ANGLE (Intel, Intel(R) Iris(R) Xe Graphics (0x00009A49) Direct3D11 vs_5_0 ps_5_0, D3D11)";
        assert_eq!(said("gpu", r, &adapter::tests::laptop(), None), json!({ "webgl": "gpu", "renderer": r, "adapters": [
            { "name": "Intel(R) Iris(R) Xe Graphics", "chosen": true, "software": false },
            { "name": "NVIDIA GeForce RTX 3060 Laptop GPU", "chosen": false, "software": false },
            { "name": "Microsoft Basic Render Driver", "chosen": false, "software": true }] }));
        assert_eq!(said("swiftshader", "ANGLE (Google, ...)", &[], None), json!({ "webgl": "swiftshader", "renderer": "ANGLE (Google, ...)", "adapters": [] }));
        // two of one kind, the second asked for
        let two: Vec<_> = [1, 2].map(|n| adapter::Adapter { luid: (0, n), ..adapter::tests::laptop()[1].clone() }).into();
        let v = said("gpu", "ANGLE (NVIDIA, NVIDIA GeForce RTX 3060 Laptop GPU (0x00002520) Direct3D11)", &two, Some(&two[1]));
        assert!(v["adapters"][0]["chosen"] == false && v["adapters"][1]["chosen"] == true, "{v}");
        let none = info(Path::new("no such folder"));
        assert!(none["webgl"] == "none" && !none["error"].as_str().unwrap().is_empty() && none.as_object().unwrap().len() == 2, "{none}");
    }
}
