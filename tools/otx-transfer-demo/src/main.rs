//! Minimal, genuinely real, end-to-end OTX transfer between two local processes.
//!
//! See this crate's `README.md` for exactly what is real here (the entire crypto/session/batch/
//! manifest/block/FEC/storage pipeline) versus what is a deliberate stand-in (a named-pipe
//! transport instead of camera+QR — real optical capture cannot be linked into a runnable binary
//! in the sandbox this was built in; see the README for why).
//!
//! Usage (run each in its own terminal):
//! ```text
//! otx-transfer-demo --role listen --pipe-name otx-demo --receive-dir C:\out
//! otx-transfer-demo --role dial   --pipe-name otx-demo --send C:\in\photo.jpg
//! ```

// This is a binary crate: every `mod` below is crate-private, so `pub(crate)` on an item inside
// one of them is exactly what the workspace's `unreachable_pub` lint wants (an item genuinely not
// reachable outside this crate) — clippy's `redundant_pub_crate` disagrees only because it does
// not know the enclosing module is unreachable from outside the crate either; the two lints
// contradict each other here, and `unreachable_pub` is the workspace's own explicit policy.
#![allow(clippy::redundant_pub_crate)]

mod aad;
mod handshake;
mod optical;
mod transfer;
mod transport;

use std::path::PathBuf;

use clap::{ArgGroup, Parser, ValueEnum};
use otx_protocol::FrameLimits;

use crate::transfer::{DataPlane, SessionContext};
use crate::transport::FrameChannel;

/// Minimal real end-to-end OTX transfer over two local processes.
#[derive(Parser)]
#[command(name = "otx-transfer-demo", version, about)]
#[command(group(ArgGroup::new("direction").args(["send", "receive_dir"]).required(true)))]
struct Cli {
    /// Whether this process listens for the peer to connect, or dials an already-listening peer.
    /// Start the `listen` side first.
    #[arg(long, value_enum)]
    role: ConnectionRole,
    /// Shared identifier for the two named pipes both processes use to find each other. Always
    /// used for the handshake and control frames, even under `--data-plane optical`.
    #[arg(long, default_value = "otx-transfer-demo")]
    pipe_name: String,
    /// Where `DATA`/`REPAIR` frames travel: the named pipe (`pipe`, the original transport), or a
    /// live camera + QR display (`optical`) — see this crate's `README.md` for what "optical"
    /// means here (a real camera and a real display, but not true simultaneous duplex).
    #[arg(long, value_enum, default_value_t = DataPlaneArg::Pipe)]
    data_plane: DataPlaneArg,
    /// Camera identifier as printed by `camera-probe list`. Required for the receiver when
    /// `--data-plane optical` is used; ignored otherwise.
    #[arg(long)]
    camera: Option<String>,
    /// Path of the file to send. Mutually exclusive with `--receive-dir`.
    #[arg(long)]
    send: Option<PathBuf>,
    /// Destination directory to receive into. Mutually exclusive with `--send`.
    #[arg(long)]
    receive_dir: Option<PathBuf>,
    /// Optional device label included in this endpoint's HELLO.
    #[arg(long)]
    device_label: Option<String>,
}

#[derive(Clone, Copy, ValueEnum)]
enum ConnectionRole {
    Listen,
    Dial,
}

#[derive(Clone, Copy, ValueEnum)]
enum DataPlaneArg {
    Pipe,
    Optical,
}

#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cli = Cli::parse();

    let (mut writer, mut reader) = match cli.role {
        ConnectionRole::Listen => {
            println!("Listening on pipe \"{}\"...", cli.pipe_name);
            FrameChannel::listen(&cli.pipe_name).await?
        }
        ConnectionRole::Dial => {
            println!("Dialing pipe \"{}\"...", cli.pipe_name);
            FrameChannel::dial(&cli.pipe_name).await?
        }
    };
    println!("Connected.");

    let data_plane = match cli.data_plane {
        DataPlaneArg::Pipe => DataPlane::Pipe,
        DataPlaneArg::Optical => DataPlane::Optical,
    };

    let limits = FrameLimits::hard_cap();
    let outcome = handshake::run(&mut writer, &mut reader, limits, cli.device_label).await?;
    let session = SessionContext {
        material: &outcome.material,
        local_role: outcome.local_role,
        session_id: outcome.session_id,
    };

    match (cli.send, cli.receive_dir) {
        (Some(source_path), None) => {
            transfer::run_as_sender(
                &mut writer,
                &mut reader,
                limits,
                &session,
                source_path,
                data_plane,
            )
            .await?;
        }
        (None, Some(dest_dir)) => {
            transfer::run_as_receiver(
                &mut writer,
                &mut reader,
                limits,
                &session,
                dest_dir,
                data_plane,
                cli.camera,
            )
            .await?;
        }
        _ => unreachable!("clap's ArgGroup guarantees exactly one of --send/--receive-dir"),
    }

    println!("Done.");
    Ok(())
}
