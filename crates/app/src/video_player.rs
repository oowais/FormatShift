//! Real-time video playback via ffmpeg rawvideo pipe.
//!
//! Spawns ffmpeg to decode the video to raw BGRA frames on stdout, reads
//! them on a background thread, wraps each in a GPUI `RenderImage`, and
//! delivers frames through a bounded channel. The UI polls the channel
//! on a timer at the video's native frame rate.
//!
//! No audio in v1 (`-an`). Frames are scaled down to `MAX_WIDTH` for
//! decode/render performance — this is a preview, not a full player.

use std::io::Read;
use std::path::Path;
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender};
use std::sync::Arc;
use std::thread::JoinHandle;

use formatshift_core::error::Error;
use formatshift_core::ffmpeg::{hidden_command, probe_streams};
use gpui_kit::RenderImage;

/// Maximum width of decoded frames. Keeps per-frame memory and pipe
/// throughput reasonable: 640x360 BGRA is ~920KB/frame.
const MAX_WIDTH: u32 = 640;

/// How many decoded frames may be in flight before the reader blocks.
/// Bounds memory when the UI falls behind.
const CHANNEL_CAPACITY: usize = 3;

/// A running video playback session. Dropping kills the ffmpeg process
/// and joins the reader thread.
pub struct VideoPlayer {
    child: Child,
    reader: Option<JoinHandle<()>>,
    frame_rx: Receiver<Arc<RenderImage>>,
    /// Set by the reader thread when it exits (EOF or error).
    finished: Arc<AtomicBool>,
    /// Native frame rate of the source video.
    pub fps: f64,
}

impl VideoPlayer {
    /// Probe the video and spawn ffmpeg decoding to raw BGRA frames.
    /// Frames are scaled to at most `MAX_WIDTH` wide, preserving aspect.
    pub fn spawn(ffmpeg: &Path, ffprobe: &Path, input: &Path) -> Result<Self, Error> {
        let info = probe_streams(ffprobe, input)?;
        if info.width == 0 || info.height == 0 {
            return Err(Error::ProbeFailed("video has no dimensions".into()));
        }

        // Scale down for preview performance, preserving aspect ratio.
        // Ensure even dimensions (required by rawvideo consumers).
        let scale = if info.width > MAX_WIDTH {
            MAX_WIDTH as f64 / info.width as f64
        } else {
            1.0
        };
        let width = (((info.width as f64 * scale) as u32) & !1).max(2);
        let height = (((info.height as f64 * scale) as u32) & !1).max(2);

        let fps = if info.fps > 0.0 { info.fps } else { 30.0 };

        // Decode to raw BGRA (GPUI's RenderImage format) at native FPS.
        // -vsync 0 passthrough: one output frame per input frame.
        let mut child = hidden_command(ffmpeg)
            .args(["-v", "error", "-i"])
            .arg(input)
            .args([
                "-an",
                "-vf",
                &format!("scale={width}:{height}"),
                "-f",
                "rawvideo",
                "-pix_fmt",
                "bgra",
                "-vsync",
                "0",
                "pipe:1",
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .stdin(Stdio::null())
            .spawn()?;

        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| Error::Io(std::io::Error::other("failed to capture ffmpeg stdout")))?;

        let (tx, rx) = sync_channel(CHANNEL_CAPACITY);
        let finished = Arc::new(AtomicBool::new(false));
        let finished_clone = Arc::clone(&finished);
        let reader = std::thread::Builder::new()
            .name("video-frame-reader".into())
            .spawn(move || {
                read_frames(stdout, width, height, tx);
                finished_clone.store(true, Ordering::SeqCst);
            })
            .map_err(|e| Error::Io(std::io::Error::other(format!("spawn reader: {e}"))))?;

        Ok(Self {
            child,
            reader: Some(reader),
            frame_rx: rx,
            finished,
            fps,
        })
    }

    /// Drain the channel and return the most recent decoded frame.
    /// Non-blocking; the UI always shows the freshest data even when it
    /// polls slower than the frame rate.
    pub fn try_recv_latest(&self) -> Option<Arc<RenderImage>> {
        let mut latest = None;
        while let Ok(frame) = self.frame_rx.try_recv() {
            latest = Some(frame);
        }
        latest
    }

    /// True when the decoder has finished and no more frames will arrive
    /// (ffmpeg exited, reader thread ended).
    pub fn is_finished(&self) -> bool {
        self.finished.load(Ordering::SeqCst)
    }
}

impl Drop for VideoPlayer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }
}

/// Reader thread: read exact-size raw BGRA frames from ffmpeg stdout,
/// wrap each in a `RenderImage`, and send through the bounded channel.
/// Exits on EOF (video end), read error, or channel disconnect (UI
/// dropped the player).
fn read_frames(mut stdout: impl Read, width: u32, height: u32, tx: SyncSender<Arc<RenderImage>>) {
    let frame_bytes = (width * height * 4) as usize;
    let mut buf = vec![0u8; frame_bytes];
    loop {
        if stdout.read_exact(&mut buf).is_err() {
            break; // EOF or error — ffmpeg finished or was killed
        }
        // ffmpeg outputs BGRA directly (we requested -pix_fmt bgra),
        // which is what RenderImage expects. Wrap without conversion.
        let raw = std::mem::replace(&mut buf, vec![0u8; frame_bytes]);
        let Some(image) = image::RgbaImage::from_raw(width, height, raw) else {
            break;
        };
        let frame = image::Frame::new(image);
        let render = Arc::new(RenderImage::new(vec![frame]));
        if tx.send(render).is_err() {
            break; // receiver dropped
        }
    }
}
