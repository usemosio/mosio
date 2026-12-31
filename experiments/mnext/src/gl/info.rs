//! `mnext gl-info [--gl <dir>]`: what WebGL would be drawn with here, without a page. One line of JSON, exit code 0:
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
    match made { Ok(d) => { let (what, name) = d.drew(); said(what, name, &adapter::list()) } Err(e) => failed(&e) }
}
fn said(what: &str, renderer: &str, all: &[adapter::Adapter]) -> Value {
    let at = adapter::drawing(all, renderer);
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
        assert_eq!(said("gpu", r, &adapter::tests::laptop()), json!({ "webgl": "gpu", "renderer": r, "adapters": [
            { "name": "Intel(R) Iris(R) Xe Graphics", "chosen": true, "software": false },
            { "name": "NVIDIA GeForce RTX 3060 Laptop GPU", "chosen": false, "software": false },
            { "name": "Microsoft Basic Render Driver", "chosen": false, "software": true }] }));
        assert_eq!(said("swiftshader", "ANGLE (Google, ...)", &[]), json!({ "webgl": "swiftshader", "renderer": "ANGLE (Google, ...)", "adapters": [] }));
        let none = info(Path::new("no such folder"));
        assert!(none["webgl"] == "none" && !none["error"].as_str().unwrap().is_empty() && none.as_object().unwrap().len() == 2, "{none}");
    }
}
