//! In place of the encoder (src/h264.rs) on processors that are not x86-64: FFmpeg encodes.
use std::io::Result;

pub fn can(_: u32, _: u32, _: u32, _: &str) -> bool { false }

pub enum Film {}
impl Film {
    pub fn new(_: &str, _: (u32, u32), _: u32, _: &str, _: u32, _: u32) -> Result<Film> { Err(std::io::Error::other("FFmpeg encodes here")) }
    pub fn put(&mut self, _: &[u8]) -> Result<()> { match *self {} }
    pub fn end(self) -> Result<()> { match self {} }
}
