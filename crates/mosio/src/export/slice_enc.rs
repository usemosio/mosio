//! Encoding a scene run's pieces off the capture threads: each piece (one GOP of body frames) has an encode thread that
//! decodes the captured PNGs, hashes them and feeds the segment encoder, and a reorder buffer in front of it, so the
//! slices of one piece can be captured by several pages at once and still reach the encoder in frame order.

use super::*;

/// Whether a scene's JPEG captures of `size` go to the encoder undecoded: a lossy capture, an encoder that converts in
/// FFmpeg, and frames the video takes as they are (one with an odd side is decoded here, where it gets the column or
/// row the video has more: [`crate::encode::OutputPreset::video_size`]).
pub(super) fn jpeg_direct(capture: &str, preset: &crate::encode::OutputPreset, size: (u32, u32)) -> bool {
    capture.starts_with("jpeg:") && preset.splits() && preset.video_size(size.0, size.1) == size
}

/// What a piece's encode thread did.
#[derive(Default)]
pub(super) struct EncDone {
    pub(super) file: PathBuf,
    pub(super) hashes: Vec<String>,
    pub(super) decode_ms: f64,
    pub(super) hash_ms: f64,
    pub(super) encode_write_ms: f64,
    pub(super) encode_finish_ms: f64,
}

/// A piece's encode thread: decodes each captured image, hashes it and feeds the encoder while the pages capture the
/// next frames, so capture overlaps decode and encode instead of following them. The thread starts and finishes its
/// encoder (an FFmpeg dies with the thread that spawned it). Dropped before [`finish`](Self::finish) (an error or a
/// cancel), it abandons the piece: the encoder is killed and its file removed.
pub(super) struct SliceEnc {
    pub(super) tx: Option<std::sync::mpsc::SyncSender<Arc<[u8]>>>,
    pub(super) abort: Arc<AtomicBool>,
    pub(super) thread: Option<std::thread::JoinHandle<Result<EncDone>>>,
}

/// Captured frames a piece's encode thread may lag behind its pages.
pub(super) const ENC_QUEUE: usize = 8;

impl SliceEnc {
    /// `jpeg`: the frames are JPEG images and go to FFmpeg as they are (it decodes and converts them); frame hashes are
    /// those of the image bytes. Needs an encoder that splits ([`OutputPreset::splits`]); [`jpeg_direct`] says when.
    pub(super) fn start(sh: &Shared, tmp: PathBuf, capture: (u32, u32), jpeg: bool) -> Result<SliceEnc> {
        let (tx, rx) = std::sync::mpsc::sync_channel::<Arc<[u8]>>(ENC_QUEUE);
        let abort = Arc::new(AtomicBool::new(false));
        let (stop, (w, h), fps, preset, token) = (abort.clone(), sh.out_size(), sh.fps, sh.plan.preset.clone(), sh.job.clone());
        let thread = std::thread::Builder::new().name("mosio-slice-enc".into()).spawn(move || -> Result<EncDone> {
            let mut enc = if jpeg {
                SegmentEncoder::start_jpeg(&tmp, w, h, fps, &preset, token)?
            } else {
                SegmentEncoder::start(&tmp, w, h, fps, &preset, token)?
            };
            let mut d = EncDone::default();
            // the previous frame's image and pixels: a byte-identical image is the same pixels, whichever page took it
            let mut last: Option<(Arc<[u8]>, Vec<u8>)> = None;
            for png in rx {
                if stop.load(Ordering::SeqCst) {
                    bail!("E_CANCELLED: slice abandoned");
                }
                if let (Some((prev, px)), Some(hash)) = (&last, d.hashes.last())
                    && (Arc::ptr_eq(prev, &png) || prev[..] == png[..])
                {
                    let hash = hash.clone();
                    d.hashes.push(hash);
                    let t = Instant::now();
                    if enc.can_repeat() && enc.frames > 0 {
                        enc.repeat()?;
                    } else if jpeg {
                        enc.write_jpeg(&png)?;
                    } else {
                        enc.write(px)?;
                    }
                    d.encode_write_ms += t.elapsed().as_secs_f64() * 1000.0;
                    continue;
                }
                if jpeg {
                    let t = Instant::now();
                    anyhow::ensure!(
                        jpeg_size(&png) == Some(capture),
                        "E_CAPTURE: captured {:?}, expected {}x{}",
                        jpeg_size(&png),
                        capture.0,
                        capture.1
                    );
                    d.hashes.push(blake3::hash(&png).to_hex().to_string());
                    d.hash_ms += t.elapsed().as_secs_f64() * 1000.0;
                    let t = Instant::now();
                    enc.write_jpeg(&png)?;
                    d.encode_write_ms += t.elapsed().as_secs_f64() * 1000.0;
                    last = Some((png, Vec::new()));
                    continue;
                }
                let t = Instant::now();
                let (rgba, cw, ch) = crate::render::decode_image(&png).context("E_CAPTURE: undecodable frame")?;
                anyhow::ensure!((cw, ch) == capture, "E_CAPTURE: captured {cw}x{ch}, expected {}x{}", capture.0, capture.1);
                d.decode_ms += t.elapsed().as_secs_f64() * 1000.0;
                let t = Instant::now();
                d.hashes.push(blake3::hash(&rgba).to_hex().to_string());
                d.hash_ms += t.elapsed().as_secs_f64() * 1000.0;
                let t = Instant::now();
                enc.write(&rgba)?;
                d.encode_write_ms += t.elapsed().as_secs_f64() * 1000.0;
                last = Some((png, rgba));
            }
            if stop.load(Ordering::SeqCst) {
                bail!("E_CANCELLED: slice abandoned");
            }
            let t = Instant::now();
            d.file = enc.finish()?;
            d.encode_finish_ms = t.elapsed().as_secs_f64() * 1000.0;
            Ok(d)
        })?;
        Ok(SliceEnc { tx: Some(tx), abort, thread: Some(thread) })
    }

    /// Hand a captured frame to the encode thread (blocks while it is `ENC_QUEUE` frames behind). A thread that stopped
    /// answers with its error.
    pub(super) fn send(&mut self, png: Arc<[u8]>) -> Result<()> {
        let tx = self.tx.as_ref().context("E_INTERNAL: frame after the slice's end")?;
        if tx.send(png).is_err() {
            self.tx = None;
            let r = self.thread.take().map(|t| t.join());
            return Err(match r {
                Some(Ok(Err(e))) => e,
                _ => anyhow!("E_ENCODE: the slice's encode thread stopped"),
            });
        }
        Ok(())
    }

    /// The piece's last frame was sent: the thread encodes what is queued and finishes the encoder on its own.
    pub(super) fn close(&mut self) {
        self.tx = None;
    }

    /// Wait for the thread to encode the last frame and finish the encoder.
    pub(super) fn finish(mut self) -> Result<EncDone> {
        self.tx = None;
        match self.thread.take().map(|t| t.join()) {
            Some(Ok(r)) => r,
            _ => bail!("E_ENCODE: the slice's encode thread panicked"),
        }
    }
}

impl Drop for SliceEnc {
    fn drop(&mut self) {
        if self.thread.is_some() {
            self.abort.store(true, Ordering::SeqCst);
            self.tx = None;
        }
    }
}

/// One encoded piece of a scene run (body frames `[first, end)`, one GOP) fed by the pages that capture its slices,
/// through a [`Reorder`] so frames reach the encoder in frame order.
pub(super) struct PieceEnc {
    pub(super) enc: SliceEnc,
    pub(super) order: Reorder,
}

impl PieceEnc {
    pub(super) fn new(enc: SliceEnc, first: u32, end: u32, spill: PathBuf) -> PieceEnc {
        PieceEnc { enc, order: Reorder::new(first, end, spill, EARLY_MEM) }
    }

    pub(super) fn put(&mut self, f: u32, png: Arc<[u8]>) -> Result<()> {
        let enc = &mut self.enc;
        if self.order.put(f, png, |p| enc.send(p))? {
            enc.close();
        }
        Ok(())
    }
}

/// Frames `[next, end)` in frame order, whatever order they arrive in. A frame that arrives early waits as its PNG, in
/// memory up to `cap` bytes and in a file beyond that (`spill` + frame number), so a page never waits for another and
/// memory stays bounded (pieces with early frames are at most one per page). A frame already passed on is dropped: a
/// slice retried after a crash captures the same images again (every frame is a function of its scene and index).
pub(super) struct Reorder {
    pub(super) next: u32,
    pub(super) end: u32,
    early: BTreeMap<u32, Early>,
    mem: usize,
    cap: usize,
    spill: PathBuf,
}

enum Early {
    Mem(Arc<[u8]>),
    Disk(PathBuf),
}

/// Bytes of early PNGs a piece keeps in memory (about 27 frames at 1080p); later ones go to disk.
pub(super) const EARLY_MEM: usize = 32 << 20;

impl Reorder {
    pub(super) fn new(next: u32, end: u32, spill: PathBuf, cap: usize) -> Reorder {
        Reorder { next, end, early: BTreeMap::new(), mem: 0, cap, spill }
    }

    /// Take frame `f`; pass every frame that is now in order to `send`. True once the last frame was passed on.
    pub(super) fn put(&mut self, f: u32, png: Arc<[u8]>, mut send: impl FnMut(Arc<[u8]>) -> Result<()>) -> Result<bool> {
        if f < self.next || f >= self.end {
            return Ok(self.next == self.end);
        }
        if f > self.next {
            let e = if self.mem + png.len() <= self.cap {
                self.mem += png.len();
                Early::Mem(png)
            } else {
                let path = PathBuf::from(format!("{}.{f}.png", self.spill.display()));
                std::fs::write(&path, &png[..]).context("E_IO: keeping an early frame")?;
                Early::Disk(path)
            };
            match self.early.insert(f, e) {
                Some(Early::Mem(old)) => self.mem -= old.len(),
                Some(Early::Disk(old)) if !matches!(self.early.get(&f), Some(Early::Disk(p)) if *p == old) => {
                    let _ = std::fs::remove_file(old);
                }
                _ => {}
            }
            return Ok(false);
        }
        send(png)?;
        self.next += 1;
        while let Some(e) = self.early.remove(&self.next) {
            let png = match e {
                Early::Mem(p) => {
                    self.mem -= p.len();
                    p
                }
                Early::Disk(path) => {
                    let p: Arc<[u8]> = std::fs::read(&path).context("E_IO: reading an early frame")?.into();
                    let _ = std::fs::remove_file(&path);
                    p
                }
            };
            send(png)?;
            self.next += 1;
        }
        Ok(self.next == self.end)
    }
}

/// Wait for a piece's encode thread and add its timings; the piece's file and frame hashes.
pub(super) fn finish_piece(p: PieceEnc, local: &mut Profile) -> Result<EncDone> {
    anyhow::ensure!(p.order.next == p.order.end, "E_INTERNAL: piece encoder finished at frame {} of {}", p.order.next, p.order.end);
    let d = p.enc.finish()?;
    local.stages.decode_ms += d.decode_ms;
    local.hash_ms += d.hash_ms;
    local.encode_write_ms += d.encode_write_ms;
    local.encode_finish_ms += d.encode_finish_ms;
    Ok(d)
}

/// Width and height of a JPEG from its first start-of-frame segment, without decoding it.
fn jpeg_size(b: &[u8]) -> Option<(u32, u32)> {
    let mut i = 2;
    while i + 9 < b.len() {
        if b[i] != 0xFF {
            return None;
        }
        let m = b[i + 1];
        if m == 0xFF {
            i += 1;
            continue;
        }
        let len = u16::from_be_bytes([b[i + 2], b[i + 3]]) as usize;
        if matches!(m, 0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF) {
            return Some((u32::from(u16::from_be_bytes([b[i + 7], b[i + 8]])), u32::from(u16::from_be_bytes([b[i + 5], b[i + 6]]))));
        }
        i += 2 + len;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::jpeg_size;

    /// The size of a JPEG is read from its first start-of-frame segment, after any other segment.
    #[test]
    fn jpeg_size_reads_the_frame_header() {
        let mut b = vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x04, 0x4A, 0x46];
        b.extend([0xFF, 0xC2, 0x00, 0x11, 0x08, 0x07, 0x80, 0x04, 0x38, 0x03, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(jpeg_size(&b), Some((1080, 1920)));
        assert_eq!(jpeg_size(b"\x89PNG\r\n\x1a\n and some more bytes"), None);
    }
}
