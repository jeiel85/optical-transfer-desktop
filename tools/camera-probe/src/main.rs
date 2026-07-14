#![forbid(unsafe_code)]

//! Camera enumeration and format/control test CLI
//! (`docs/08_IMPLEMENTATION_GOALS.md` Goal 2: "create `camera-probe` enumeration and format
//! test").
//!
//! Runtime verification status: this sandbox unexpectedly exposes a real Windows camera, so
//! `list` and `probe` were both run against actual hardware — `list` enumerated a physical
//! "Integrated Camera", and `probe` opened it, negotiated 640x480@30 YUYV, and captured real
//! frames of the expected byte size. The two-laptop optical exit gate
//! (`docs/08_IMPLEMENTATION_GOALS.md` Goal 2) still needs a second physical device/display and
//! remains unverified here.

use clap::{Args, Parser, Subcommand};
use otx_camera::compatibility::CameraCompatibilityRecord;
use otx_camera::nokhwa_backend::NokhwaCameraBackend;
use otx_camera::{CameraBackend, CameraError, CameraFormat, CameraId, CameraOpenRequest};

/// Camera enumeration and format/control test CLI.
#[derive(Parser)]
#[command(name = "camera-probe", version, about)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Enumerates available cameras.
    List,
    /// Opens a camera, negotiates a format, and captures a handful of frames.
    Probe(ProbeArgs),
    /// Runs the `docs/04` §10 Phase 1 readiness checks and prints a compatibility record as JSON.
    CompatRecord(CompatRecordArgs),
}

#[derive(Args)]
struct ProbeArgs {
    /// Camera identifier as printed by `list`.
    #[arg(long)]
    camera: String,
    /// Requested width in pixels.
    #[arg(long, default_value_t = 1280)]
    width: u32,
    /// Requested height in pixels.
    #[arg(long, default_value_t = 720)]
    height: u32,
    /// Requested frame rate.
    #[arg(long, default_value_t = 30)]
    fps: u16,
    /// Number of frames to capture before closing the stream.
    #[arg(long, default_value_t = 5)]
    frame_count: u32,
}

#[derive(Args)]
struct CompatRecordArgs {
    /// Camera identifier as printed by `list`.
    #[arg(long)]
    camera: String,
    /// Requested width in pixels.
    #[arg(long, default_value_t = 1280)]
    width: u32,
    /// Requested height in pixels.
    #[arg(long, default_value_t = 720)]
    height: u32,
    /// Requested frame rate.
    #[arg(long, default_value_t = 30)]
    fps: u16,
    /// Operating system build string recorded in the compatibility record
    /// (`docs/04` §16: `os_build`).
    #[arg(long, default_value = "unknown")]
    os_build: String,
    /// Driver identifier or version string recorded in the compatibility record
    /// (`docs/04` §16: `driver`).
    #[arg(long, default_value = "unknown")]
    driver: String,
    /// Decode profile name recorded in the compatibility record (`docs/04` §16: `decode_profile`).
    #[arg(long, default_value = "unknown")]
    decode_profile: String,
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cli = Cli::parse();
    let backend = NokhwaCameraBackend::new();
    match cli.command {
        Command::List => list_cameras(&backend).await,
        Command::Probe(args) => probe_camera(&backend, &args).await,
        Command::CompatRecord(args) => compat_record(&backend, &args).await,
    }
}

async fn list_cameras(backend: &NokhwaCameraBackend) -> Result<(), Box<dyn std::error::Error>> {
    let descriptors = backend.enumerate().await?;
    if descriptors.is_empty() {
        println!("no cameras found");
        return Ok(());
    }
    for descriptor in &descriptors {
        println!(
            "{}\t{}\tbackend={}\tvirtual={}\tstable_id={:?}",
            descriptor.id.0,
            descriptor.display_name,
            descriptor.backend.0,
            descriptor.is_virtual,
            descriptor.stable_id_quality
        );
    }
    Ok(())
}

async fn probe_camera(
    backend: &NokhwaCameraBackend,
    args: &ProbeArgs,
) -> Result<(), Box<dyn std::error::Error>> {
    let request = CameraOpenRequest {
        camera_id: CameraId(args.camera.clone()),
        requested_format: CameraFormat {
            width: args.width,
            height: args.height,
            frames_per_second: args.fps,
        },
    };
    let mut stream = backend.open(request).await?;
    let negotiated = stream.active_format();
    println!(
        "negotiated format: {}x{} @ {} fps",
        negotiated.width, negotiated.height, negotiated.frames_per_second
    );

    for index in 0..args.frame_count {
        let frame = stream.next_frame().await?;
        println!(
            "frame {index}: pixel_format={:?} stride={} bytes={}",
            frame.pixel_format,
            frame.stride,
            frame.pixels.len()
        );
    }

    stream.close().await?;
    Ok(())
}

async fn compat_record(
    backend: &NokhwaCameraBackend,
    args: &CompatRecordArgs,
) -> Result<(), Box<dyn std::error::Error>> {
    let camera_id = CameraId(args.camera.clone());
    let descriptors = backend.enumerate().await?;
    let descriptor = descriptors
        .into_iter()
        .find(|candidate| candidate.id == camera_id)
        .ok_or_else(|| CameraError::DeviceNotFound(camera_id.clone()))?;

    let request = CameraOpenRequest {
        camera_id,
        requested_format: CameraFormat {
            width: args.width,
            height: args.height,
            frames_per_second: args.fps,
        },
    };

    let record = CameraCompatibilityRecord::from_phase1_checks(
        backend,
        &descriptor,
        request,
        args.os_build.clone(),
        args.driver.clone(),
        args.decode_profile.clone(),
    )
    .await?;

    println!("{}", serde_json::to_string_pretty(&record)?);
    Ok(())
}
