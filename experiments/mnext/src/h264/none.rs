//! In place of the encoder (src/h264.rs) where there is no AVX2 at all: frames go to FFmpeg.

pub fn wanted() -> bool { false }

pub struct Encoder { pub w: usize, pub h: usize }
impl Encoder {
    pub fn new(w: usize, h: usize, _: i32, _: u32) -> Self { Encoder { w, h } }
    pub fn frame(&mut self, _: &[u8], _: Option<&[kurbo::Rect]>, _: &mut Vec<u8>) { unreachable!("not wanted here") }
}

pub fn film(_: &[Vec<u8>], _: usize, _: usize, _: u32, _: &str) -> std::io::Result<()> { unreachable!("not wanted here") }
