#![forbid(unsafe_code)]

//! Optical frame laboratory: generates PNG/GIF sequences of encoded OTX frames and decodes image
//! directories back (`docs/08_IMPLEMENTATION_GOALS.md` Goal 2: "build `frame-lab` to generate
//! PNG/GIF sequences and decode image directories"; "no cryptography yet; test data must be
//! explicitly labeled insecure laboratory mode").
//!
//! The counter payload is carried in the real OTX/1 frame header's `sequence` field (a `Data`
//! frame with an empty payload and no `ENCRYPTED` flag), so decoding a frame's structural CRC and
//! reading its counter directly matches Goal 2's exit gate wording: "receiver shows latest
//! authenticated-by-CRC counter and loss metrics" (CRC only — no AEAD authentication exists yet
//! at this goal).
//!
//! Fully software-verifiable in principle: this tool only reads and writes ordinary image files,
//! so its `generate-counter`/`decode-dir` round trip needs no camera or display hardware.
//! `cargo check`/`cargo clippy` pass cleanly. `cargo test` cannot currently link a runnable test
//! binary in this sandbox's GNU/mingw toolchain substitute, for the same pre-existing reason
//! documented in `otx-codec-qr`'s module doc (a `libc++`/`libstdc++` ABI mismatch in the bundled
//! ZXing-C++ native build, not a defect in this code) — this crate depends on `otx-codec-qr`
//! transitively, so it inherits that link-time limitation. The pure metrics logic
//! ([`compute_metrics`]) has no such dependency and is a genuine unit-testable component.

use std::path::{Path, PathBuf};

use clap::{Args, Parser, Subcommand, ValueEnum};
use frame_lab::compute_metrics;
use image::codecs::gif::GifEncoder;
use image::{Delay, Frame, RgbaImage};
use otx_codec::{CodecProfile, DecodeHints, ImageView, OpticalCodec, RenderedSymbol};
use otx_codec_qr::{QR_BALANCED, QR_DENSE, QR_SAFE, QrCodec};
use otx_protocol::{
    FrameFlags, FrameLimits, FrameSequence, FrameType, OutboundFrame, SessionId, decode_frame,
    encode_frame,
};

/// Which reviewed QR profile to use (`otx_codec_qr`).
#[derive(Debug, Clone, Copy, ValueEnum)]
enum ProfileArg {
    /// [`QR_SAFE`].
    Safe,
    /// [`QR_BALANCED`].
    Balanced,
    /// [`QR_DENSE`].
    Dense,
}

impl ProfileArg {
    const fn profile(self) -> CodecProfile {
        match self {
            Self::Safe => QR_SAFE,
            Self::Balanced => QR_BALANCED,
            Self::Dense => QR_DENSE,
        }
    }
}

/// Optical frame laboratory CLI.
#[derive(Parser)]
#[command(name = "frame-lab", version, about)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Generates a sequence of insecure-lab-mode counter frames as PNG images (and optionally an
    /// animated GIF).
    GenerateCounter(GenerateArgs),
    /// Decodes a directory of QR frame images, reporting counter gaps/duplicates/decode rate.
    DecodeDir(DecodeDirArgs),
}

#[derive(Args)]
struct GenerateArgs {
    /// Directory to write `frame-NNNNNNNN.png` images to (created if absent).
    #[arg(long)]
    out_dir: PathBuf,
    /// Number of frames to generate.
    #[arg(long, default_value_t = 100)]
    count: u32,
    /// First counter value.
    #[arg(long, default_value_t = 0)]
    start: u32,
    /// QR profile to encode with.
    #[arg(long, value_enum, default_value_t = ProfileArg::Balanced)]
    profile: ProfileArg,
    /// Pixels per module in the rendered image.
    #[arg(long, default_value_t = 4)]
    module_scale: u32,
    /// Optional path to also write an animated GIF of the same sequence.
    #[arg(long)]
    gif: Option<PathBuf>,
}

#[derive(Args)]
struct DecodeDirArgs {
    /// Directory of QR frame images, decoded in filename order.
    #[arg(long)]
    in_dir: PathBuf,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cli = Cli::parse();
    match cli.command {
        Command::GenerateCounter(args) => generate_counter(&args),
        Command::DecodeDir(args) => decode_dir(&args),
    }
}

/// Builds the OTX/1 bytes for an insecure-lab-mode counter frame: a `Data` frame with `sequence`
/// set to `counter`, no payload, and no `ENCRYPTED` flag.
fn counter_frame_bytes(counter: u32) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let frame = OutboundFrame {
        frame_type: FrameType::Data,
        flags: FrameFlags::default(),
        session_id: SessionId([0u8; 16]),
        stream_id: 0,
        sequence: FrameSequence(counter),
        ack_sequence: FrameSequence(0),
        payload: Vec::new(),
    };
    Ok(encode_frame(&frame, FrameLimits::hard_cap())?)
}

/// Renders a bit-packed, row-major LSB0 module matrix (`otx_codec::RenderedSymbol::ModuleMatrix`
/// convention: `1` = dark) to an RGBA image, expanding each module to a `scale`x`scale` block.
fn render_module_matrix(dimension: u16, bits_lsb0: &[u8], scale: u32) -> RgbaImage {
    let dimension = u32::from(dimension);
    let scale = scale.max(1);
    let side = dimension * scale;
    RgbaImage::from_fn(side, side, |x, y| {
        let module_x = x / scale;
        let module_y = y / scale;
        let index = (module_y * dimension + module_x) as usize;
        let dark = bits_lsb0
            .get(index / 8)
            .is_some_and(|byte| byte & (1 << (index % 8)) != 0);
        if dark {
            image::Rgba([0, 0, 0, 255])
        } else {
            image::Rgba([255, 255, 255, 255])
        }
    })
}

fn generate_counter(args: &GenerateArgs) -> Result<(), Box<dyn std::error::Error>> {
    std::fs::create_dir_all(&args.out_dir)?;
    let codec = QrCodec::new();
    let profile = args.profile.profile();

    let mut gif_frames: Vec<RgbaImage> = Vec::new();
    for offset in 0..args.count {
        let counter = args.start.wrapping_add(offset);
        let payload = counter_frame_bytes(counter)?;
        let symbol = codec.encode_symbol(&payload, &profile)?;
        let RenderedSymbol::ModuleMatrix {
            dimension,
            bits_lsb0,
            ..
        } = symbol
        else {
            return Err("QR codec did not return a module matrix".into());
        };
        let image = render_module_matrix(dimension, &bits_lsb0, args.module_scale);

        let path = args.out_dir.join(format!("frame-{offset:08}.png"));
        image.save(&path)?;
        if args.gif.is_some() {
            gif_frames.push(image);
        }
    }

    if let Some(gif_path) = &args.gif {
        write_gif(gif_path, &gif_frames)?;
    }

    println!(
        "wrote {} frame(s) to {}",
        args.count,
        args.out_dir.display()
    );
    Ok(())
}

fn write_gif(path: &Path, frames: &[RgbaImage]) -> Result<(), Box<dyn std::error::Error>> {
    let file = std::fs::File::create(path)?;
    let mut encoder = GifEncoder::new(file);
    for frame in frames {
        encoder.encode_frame(Frame::from_parts(
            frame.clone(),
            0,
            0,
            Delay::from_numer_denom_ms(100, 1),
        ))?;
    }
    Ok(())
}

/// Decodes one image file into a CRC-valid counter, if possible. `Ok(None)` covers every
/// non-fatal decode failure (no QR symbol found, or the decoded bytes are not a valid OTX/1
/// `Data` frame): a lossy lab image directory is expected input, not an error.
fn decode_one(path: &Path, codec: QrCodec) -> Result<Option<u32>, Box<dyn std::error::Error>> {
    let luma = image::open(path)?.into_luma8();
    let (width, height) = luma.dimensions();
    let view = ImageView {
        width,
        height,
        stride: width,
        pixels: luma.as_raw(),
    };
    let decoded = codec.decode_frame(
        view,
        &DecodeHints {
            try_harder: true,
            max_symbols: 1,
        },
    )?;
    let Some(symbol) = decoded.into_iter().next() else {
        return Ok(None);
    };
    let Ok(parsed) = decode_frame(&symbol.bytes, FrameLimits::hard_cap()) else {
        return Ok(None);
    };
    if parsed.header.frame_type == FrameType::Data {
        Ok(Some(parsed.header.sequence.0))
    } else {
        Ok(None)
    }
}

fn decode_dir(args: &DecodeDirArgs) -> Result<(), Box<dyn std::error::Error>> {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(&args.in_dir)?
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.is_file())
        .collect();
    entries.sort();

    let codec = QrCodec::new();
    let mut qr_decoded = 0usize;
    let mut counters = Vec::with_capacity(entries.len());
    for path in &entries {
        if let Some(counter) = decode_one(path, codec)? {
            qr_decoded += 1;
            counters.push(counter);
        }
    }

    let metrics = compute_metrics(entries.len(), qr_decoded, &counters);
    println!("total images:      {}", metrics.total_images);
    println!("qr decoded:        {}", metrics.qr_decoded);
    println!("crc-valid counters:{}", metrics.crc_valid_counters);
    println!("unique counters:   {}", metrics.unique_counters);
    println!("duplicate counters:{}", metrics.duplicate_counters);
    println!("gap count:         {}", metrics.gap_count);
    #[allow(
        clippy::cast_precision_loss,
        reason = "image counts here are at most a few tens of thousands, far below f64's exact-integer range"
    )]
    let decode_rate = if metrics.total_images == 0 {
        0.0
    } else {
        metrics.qr_decoded as f64 / metrics.total_images as f64
    };
    println!("decode rate:       {decode_rate:.4}");
    Ok(())
}

#[cfg(test)]
#[allow(
    clippy::indexing_slicing,
    clippy::expect_used,
    reason = "panicking on unexpected test input is correct test-failure behavior"
)]
mod tests {
    use super::{DecodeDirArgs, GenerateArgs, ProfileArg, decode_dir, generate_counter};

    /// Fully software-verifiable Goal 2 round trip: generate real QR-encoded OTX/1 counter
    /// frames as PNG files, decode the directory back, and confirm every counter survives with
    /// no gaps or duplicates. No camera or display hardware is involved.
    #[test]
    fn generate_then_decode_round_trips_a_clean_counter_sequence()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let out_dir = dir.path().join("frames");
        generate_counter(&GenerateArgs {
            out_dir: out_dir.clone(),
            count: 25,
            start: 100,
            profile: ProfileArg::Balanced,
            module_scale: 3,
            gif: None,
        })?;

        let entries: Vec<_> = std::fs::read_dir(&out_dir)?
            .filter_map(Result::ok)
            .collect();
        assert_eq!(entries.len(), 25, "expected one PNG per generated frame");

        // decode_dir prints its report; re-derive the counters directly to assert on them.
        let mut paths: Vec<_> = std::fs::read_dir(&out_dir)?
            .filter_map(|entry| entry.ok().map(|entry| entry.path()))
            .collect();
        paths.sort();
        let codec = super::QrCodec::new();
        let counters: Vec<u32> = paths
            .iter()
            .filter_map(|path| {
                super::decode_one(path, codec)
                    .expect("decode_one should not error on a freshly generated image")
            })
            .collect();

        assert_eq!(counters, (100..125).collect::<Vec<u32>>());

        decode_dir(&DecodeDirArgs { in_dir: out_dir })?;
        Ok(())
    }

    #[test]
    fn generate_writes_a_gif_when_requested() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let out_dir = dir.path().join("frames");
        let gif_path = dir.path().join("sequence.gif");
        generate_counter(&GenerateArgs {
            out_dir,
            count: 5,
            start: 0,
            profile: ProfileArg::Safe,
            module_scale: 2,
            gif: Some(gif_path.clone()),
        })?;
        assert!(gif_path.is_file());
        assert!(std::fs::metadata(&gif_path)?.len() > 0);
        Ok(())
    }
}
