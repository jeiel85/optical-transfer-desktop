//! Real optical transport for the `DATA`/`REPAIR` plane only (`docs/03_PROTOCOL_SPECIFICATION.md`
//! §9-11): the sender renders each block's `RaptorQ` symbols as a live sequence of QR codes in a
//! window, and the receiver decodes them back from a real camera feed in real time.
//!
//! Every other frame type (`HELLO`/`KEY_CONFIRM`/`BATCH_OFFER`/`BATCH_ACCEPT`/`MANIFEST`/`FIN`/
//! `FIN_ACK`) still travels over the named-pipe transport (`crate::transport`), because a genuine
//! simultaneous duplex optical link needs a camera *and* a screen on both ends facing each
//! other — this machine has exactly one of each, so it cannot show its own outgoing frames and
//! read the peer's incoming frames through the same physical optical medium at once. This is the
//! one deliberate hybrid simplification of the optical-hybrid transport; see this crate's
//! `README.md`.
//!
//! Unlike the named-pipe transport (lossless), a real camera can genuinely miss a displayed frame
//! (motion, focus, timing), so the sender also emits `RaptorQ` repair symbols for headroom, and
//! the receiver tolerates gaps — this is the one place in this crate that actually exercises
//! `otx-fec`'s repair-symbol path against a real lossy channel.

use std::error::Error;
use std::sync::mpsc;
use std::time::Duration;

use minifb::{Window, WindowOptions};
use otx_camera::nokhwa_backend::NokhwaCameraBackend;
use otx_camera::{
    CameraBackend, CameraFormat, CameraId, CameraOpenRequest, CameraStream, CapturedFrame,
    PixelFormat,
};
use otx_codec::{DecodeHints, ImageView, OpticalCodec, RenderedSymbol};
use otx_codec_qr::{QR_DENSE, QrCodec};
use otx_protocol::{FrameLimits, OutboundFrame, ParsedFrame, encode_frame};

/// `RaptorQ` symbol size for the optical data plane, sized so an encrypted `DATA` frame
/// (16-byte `DataSymbolPayload` prefix + symbol + 16-byte AEAD tag + 48-byte OTX header + 4-byte
/// frame CRC) comfortably fits [`QR_DENSE`]'s 700-byte maximum with margin for real-world camera
/// decode reliability.
pub(crate) const OPTICAL_SYMBOL_SIZE: u16 = 512;
/// Block size for the optical data plane. Deliberately much smaller than the named-pipe
/// transport's 256 KiB: each symbol becomes one displayed QR frame held for a few hundred
/// milliseconds, so a live optical run stays a reasonable length. See this crate's `README.md` for
/// the recommended test file size.
pub(crate) const OPTICAL_BLOCK_SIZE: u32 = 16 * 1024;
/// How long each QR frame is held on screen before advancing, chosen for real-world camera
/// reliability (focus/motion) rather than [`QR_DENSE::minimum_hold_ms`]'s idealized minimum.
const DISPLAY_HOLD: Duration = Duration::from_millis(400);
/// Physical window/canvas side length in pixels; each frame's module matrix is centered and scaled
/// to fill it as densely as an integer scale allows.
const CANVAS_SIDE: usize = 640;

/// Live QR display for the sender side of the optical data plane.
pub(crate) struct OpticalDisplay {
    codec: QrCodec,
    frame_tx: mpsc::Sender<WindowCommand>,
    window_thread: Option<std::thread::JoinHandle<()>>,
}

enum WindowCommand {
    Show { dimension: u16, bits_lsb0: Vec<u8> },
    Close,
}

impl OpticalDisplay {
    /// Opens a display window on a dedicated OS thread (required on Windows, where a window must
    /// be pumped from the thread that created it).
    ///
    /// # Errors
    /// Returns an error if the display window cannot be created.
    pub(crate) fn open() -> Result<Self, Box<dyn Error>> {
        let (frame_tx, frame_rx) = mpsc::channel();
        let (ready_tx, ready_rx) = mpsc::channel();
        let window_thread = std::thread::spawn(move || run_window(&frame_rx, &ready_tx));
        ready_rx
            .recv()
            .map_err(|_| "display window thread exited before opening")?
            .map_err(|error| -> Box<dyn Error> { error })?;
        Ok(Self {
            codec: QrCodec::new(),
            frame_tx,
            window_thread: Some(window_thread),
        })
    }

    /// Renders `frame` as a QR code, displays it, and holds it on screen for
    /// [`DISPLAY_HOLD`] before returning.
    ///
    /// # Errors
    /// Returns an error if encoding or rendering fails, or the display window has closed.
    pub(crate) async fn show_frame(
        &self,
        frame: &OutboundFrame,
        limits: FrameLimits,
    ) -> Result<(), Box<dyn Error>> {
        let bytes = encode_frame(frame, limits)?;
        let symbol = self.codec.encode_symbol(&bytes, &QR_DENSE)?;
        let RenderedSymbol::ModuleMatrix {
            dimension,
            bits_lsb0,
            ..
        } = symbol
        else {
            return Err("QR codec did not return a module matrix".into());
        };
        self.frame_tx
            .send(WindowCommand::Show {
                dimension,
                bits_lsb0,
            })
            .map_err(|_| "display window closed")?;
        tokio::time::sleep(DISPLAY_HOLD).await;
        Ok(())
    }
}

impl Drop for OpticalDisplay {
    fn drop(&mut self) {
        let _ = self.frame_tx.send(WindowCommand::Close);
        if let Some(handle) = self.window_thread.take() {
            let _ = handle.join();
        }
    }
}

fn run_window(
    frame_rx: &mpsc::Receiver<WindowCommand>,
    ready_tx: &mpsc::Sender<Result<(), Box<dyn Error + Send + Sync>>>,
) {
    let mut window = match Window::new(
        "otx-transfer-demo: optical data plane",
        CANVAS_SIDE,
        CANVAS_SIDE,
        WindowOptions::default(),
    ) {
        Ok(window) => {
            let _ = ready_tx.send(Ok(()));
            window
        }
        Err(error) => {
            let _ = ready_tx.send(Err(error.to_string().into()));
            return;
        }
    };

    let mut buffer = vec![0x00FF_FFFFu32; CANVAS_SIDE * CANVAS_SIDE];
    loop {
        match frame_rx.recv_timeout(Duration::from_millis(15)) {
            Ok(WindowCommand::Show {
                dimension,
                bits_lsb0,
            }) => {
                render_into(&mut buffer, dimension, &bits_lsb0);
            }
            Ok(WindowCommand::Close) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
        if window
            .update_with_buffer(&buffer, CANVAS_SIDE, CANVAS_SIDE)
            .is_err()
            || !window.is_open()
        {
            break;
        }
    }
}

/// Renders a `dimension`x`dimension` LSB0-packed module matrix into `buffer` (a
/// `CANVAS_SIDE`x`CANVAS_SIDE` 0RGB pixel buffer), scaled up and centered as densely as an integer
/// module scale allows, with the remaining canvas left white.
fn render_into(buffer: &mut [u32], dimension: u16, bits_lsb0: &[u8]) {
    buffer.fill(0x00FF_FFFF);
    let dimension = usize::from(dimension);
    if dimension == 0 {
        return;
    }
    let scale = (CANVAS_SIDE / dimension).max(1);
    let rendered_side = dimension * scale;
    let offset = (CANVAS_SIDE.saturating_sub(rendered_side)) / 2;

    for module_y in 0..dimension {
        for module_x in 0..dimension {
            let index = module_y * dimension + module_x;
            let dark = bits_lsb0
                .get(index / 8)
                .is_some_and(|byte| byte & (1 << (index % 8)) != 0);
            if !dark {
                continue;
            }
            let color = 0x0000_0000u32;
            for dy in 0..scale {
                let y = offset + module_y * scale + dy;
                if y >= CANVAS_SIDE {
                    continue;
                }
                let row_start = y * CANVAS_SIDE;
                for dx in 0..scale {
                    let x = offset + module_x * scale + dx;
                    if x >= CANVAS_SIDE {
                        continue;
                    }
                    if let Some(pixel) = buffer.get_mut(row_start + x) {
                        *pixel = color;
                    }
                }
            }
        }
    }
}

/// Live camera capture and QR decode for the receiver side of the optical data plane.
pub(crate) struct OpticalCapture {
    codec: QrCodec,
    stream: Box<dyn CameraStream>,
    last_sequence: Option<u32>,
}

impl OpticalCapture {
    /// Opens `camera_id` at a format known to negotiate reliably (`docs/04` §5), ready to decode
    /// live QR frames.
    ///
    /// # Errors
    /// Returns an error if the camera cannot be opened.
    pub(crate) async fn open(camera_id: &str) -> Result<Self, Box<dyn Error>> {
        let backend = NokhwaCameraBackend::new();
        let stream = backend
            .open(CameraOpenRequest {
                camera_id: CameraId(camera_id.to_owned()),
                requested_format: CameraFormat {
                    width: 640,
                    height: 480,
                    frames_per_second: 30,
                },
            })
            .await?;
        Ok(Self {
            codec: QrCodec::new(),
            stream,
            last_sequence: None,
        })
    }

    /// Blocks until a genuinely new OTX frame (by wire sequence number, distinguishing a fresh QR
    /// frame from the same still-displayed one already returned) is decoded from the live camera
    /// feed.
    ///
    /// # Errors
    /// Returns an error if the camera stream fails.
    pub(crate) async fn capture_next_frame(
        &mut self,
        limits: FrameLimits,
    ) -> Result<ParsedFrame, Box<dyn Error>> {
        loop {
            let captured = self.stream.next_frame().await?;
            let Some((width, height, luma)) = to_luma(&captured) else {
                continue;
            };
            let view = ImageView {
                width,
                height,
                stride: width,
                pixels: &luma,
            };
            let Ok(decoded) = self.codec.decode_frame(
                view,
                &DecodeHints {
                    try_harder: true,
                    max_symbols: 1,
                },
            ) else {
                continue;
            };
            let Some(symbol) = decoded.into_iter().next() else {
                continue;
            };
            let Ok(parsed) = otx_protocol::decode_frame(&symbol.bytes, limits) else {
                continue;
            };
            if self.last_sequence == Some(parsed.header.sequence.0) {
                continue;
            }
            self.last_sequence = Some(parsed.header.sequence.0);
            return Ok(parsed);
        }
    }
}

/// Extracts a tightly-packed, one-byte-per-pixel grayscale buffer from a captured frame, returning
/// its actual `(width, height, bytes)` regardless of the camera's native pixel format.
///
/// `None` for [`PixelFormat::Mjpeg`] that fails to decode: a full JPEG decode of a single garbled
/// frame is expected occasionally on a live feed and is treated the same as "no symbol this
/// attempt", not a fatal error.
fn to_luma(frame: &CapturedFrame) -> Option<(u32, u32, Vec<u8>)> {
    let width = usize::try_from(frame.format.width).ok()?;
    let height = usize::try_from(frame.format.height).ok()?;
    let stride = usize::try_from(frame.stride).ok()?;
    match frame.pixel_format {
        PixelFormat::Grayscale | PixelFormat::Nv12 => {
            let bytes = extract_step(&frame.pixels, stride, height, width, 1)?;
            Some((frame.format.width, frame.format.height, bytes))
        }
        PixelFormat::Yuyv => {
            let bytes = extract_step(&frame.pixels, stride, height, width * 2, 2)?;
            Some((frame.format.width, frame.format.height, bytes))
        }
        PixelFormat::Rgb | PixelFormat::Bgr => {
            let bytes = average_channels(&frame.pixels, stride, height, width, 3)?;
            Some((frame.format.width, frame.format.height, bytes))
        }
        PixelFormat::Mjpeg => {
            let image =
                image::load_from_memory_with_format(&frame.pixels, image::ImageFormat::Jpeg)
                    .ok()?
                    .into_luma8();
            let (decoded_width, decoded_height) = image.dimensions();
            Some((decoded_width, decoded_height, image.into_raw()))
        }
    }
}

/// Copies every `step`-th byte of the first `valid_len` bytes of each of the first `height` rows
/// (each row being one `stride`-byte chunk), matching `otx_camera::pipeline::mean_selected_bytes`'s
/// row-walking convention but keeping every sample instead of averaging them.
fn extract_step(
    pixels: &[u8],
    stride: usize,
    height: usize,
    valid_len: usize,
    step: usize,
) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(height * valid_len.div_ceil(step.max(1)));
    for row in pixels.chunks(stride.max(1)).take(height) {
        let valid = row.get(..valid_len.min(row.len()))?;
        out.extend(valid.iter().step_by(step.max(1)).copied());
    }
    Some(out)
}

/// Averages every `channels`-byte pixel in the first `width*channels` bytes of each of the first
/// `height` rows into one luma byte per pixel.
fn average_channels(
    pixels: &[u8],
    stride: usize,
    height: usize,
    width: usize,
    channels: usize,
) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(width * height);
    for row in pixels.chunks(stride.max(1)).take(height) {
        let valid = row.get(..(width * channels).min(row.len()))?;
        for chunk in valid.chunks(channels) {
            let sum: u32 = chunk.iter().map(|&byte| u32::from(byte)).sum();
            let channel_count = u32::try_from(chunk.len()).unwrap_or(1).max(1);
            out.push(u8::try_from(sum / channel_count).unwrap_or(255));
        }
    }
    Some(out)
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    reason = "test-only inverse of the codec's own bit-packing, mirroring otx-codec-qr's own tests"
)]
mod tests {
    use otx_codec::{DecodeHints, ImageView, OpticalCodec, RenderedSymbol};
    use otx_protocol::{
        DataSymbolPayload, FEC_SCHEME_RAPTORQ, FrameFlags, FrameLimits, FrameSequence, FrameType,
        SessionId, decode_frame,
    };

    use super::{OPTICAL_SYMBOL_SIZE, OutboundFrame, QR_DENSE, QrCodec, encode_frame};

    /// Proves a real, full-size `DATA` frame — the exact wire shape `crate::transfer`'s
    /// `send_block_symbols` actually sends over the optical data plane (a `DataSymbolPayload` at
    /// [`OPTICAL_SYMBOL_SIZE`] plus a stand-in 16-byte AEAD tag, framed with a real OTX/1 header
    /// and CRC) — fits [`QR_DENSE`] and round-trips byte-for-byte through the QR codec alone. No
    /// camera or display window is involved; this is the codec layer only (AEAD sealing itself is
    /// already covered by `crates/otx-session`'s tests, so the tag here is simulated padding of
    /// the right length, not real ciphertext).
    #[test]
    fn a_full_size_data_frame_round_trips_through_the_qr_codec()
    -> Result<(), Box<dyn std::error::Error>> {
        let data_payload = DataSymbolPayload {
            block_index: 7,
            encoding_symbol_id: 42,
            fec_scheme_id: FEC_SCHEME_RAPTORQ,
            source_block_logical_length: u32::from(OPTICAL_SYMBOL_SIZE),
            symbol: vec![0xA5u8; usize::from(OPTICAL_SYMBOL_SIZE)],
        };
        let mut simulated_ciphertext = data_payload.encode()?;
        simulated_ciphertext.extend_from_slice(&[0u8; 16]);

        let frame = OutboundFrame {
            frame_type: FrameType::Data,
            flags: FrameFlags::default().with(FrameFlags::ENCRYPTED),
            session_id: SessionId([0x11; 16]),
            stream_id: 1,
            sequence: FrameSequence(99),
            ack_sequence: FrameSequence(0),
            payload: simulated_ciphertext,
        };
        let wire_bytes = encode_frame(&frame, FrameLimits::hard_cap())?;

        let codec = QrCodec::new();
        let symbol = codec.encode_symbol(&wire_bytes, &QR_DENSE)?;
        let RenderedSymbol::ModuleMatrix {
            dimension,
            bits_lsb0,
            ..
        } = symbol
        else {
            return Err("expected a module matrix".into());
        };
        let side = u32::from(dimension);
        let pixels = unpack_bits_for_test(&bits_lsb0, side);
        let image = ImageView {
            width: side,
            height: side,
            stride: side,
            pixels: &pixels,
        };
        let decoded = codec.decode_frame(
            image,
            &DecodeHints {
                try_harder: true,
                max_symbols: 1,
            },
        )?;
        let decoded_bytes = decoded
            .into_iter()
            .next()
            .ok_or("expected exactly one decoded QR symbol")?
            .bytes;
        assert_eq!(
            decoded_bytes, wire_bytes,
            "QR round trip must reproduce the exact wire bytes"
        );

        let parsed = decode_frame(&decoded_bytes, FrameLimits::hard_cap())?;
        assert_eq!(parsed.header.frame_type, FrameType::Data);
        assert_eq!(parsed.header.sequence.0, 99);
        assert_eq!(parsed.payload.len(), data_payload.encode()?.len() + 16);
        Ok(())
    }

    /// Inverse of `otx_codec_qr`'s private bit-packing, mirroring its own tests: dark module (`1`)
    /// -> pixel `0`, light module -> pixel `255`.
    fn unpack_bits_for_test(bits_lsb0: &[u8], dimension: u32) -> Vec<u8> {
        let total = usize::try_from(dimension.saturating_mul(dimension)).unwrap_or(0);
        (0..total)
            .map(|i| {
                let is_dark = bits_lsb0
                    .get(i / 8)
                    .is_some_and(|byte| byte & (1 << (i % 8)) != 0);
                if is_dark { 0u8 } else { 255u8 }
            })
            .collect()
    }
}
