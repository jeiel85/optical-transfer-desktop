#![forbid(unsafe_code)]

//! Protocol and transfer diagnostic CLI (`docs/08_IMPLEMENTATION_GOALS.md` Goal 1: "create CLI
//! commands `frame encode`, `frame decode`, and `channel simulate`").

use std::path::PathBuf;

use clap::{Args, Parser, Subcommand};
use otx_protocol::{
    FrameFlags, FrameLimits, FrameSequence, FrameType, HelloPayload, OutboundFrame, SessionId,
    VersionPair, decode_frame, encode_frame,
};
use otx_testkit::{ChannelFaults, simulate};

/// Protocol and transfer diagnostic CLI.
#[derive(Parser)]
#[command(name = "otx-cli", version, about)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Frame encode/decode diagnostics.
    Frame {
        #[command(subcommand)]
        action: FrameCommand,
    },
    /// Virtual optical channel fault simulation.
    Channel {
        #[command(subcommand)]
        action: ChannelCommand,
    },
}

#[derive(Subcommand)]
enum FrameCommand {
    /// Builds a plain (unencrypted) HELLO frame and writes it to a file.
    Encode(EncodeHelloArgs),
    /// Decodes a frame file, printing its header fields and, for HELLO, its payload fields.
    Decode(DecodeArgs),
}

#[derive(Args)]
struct EncodeHelloArgs {
    /// Path to write the encoded frame bytes to.
    #[arg(long)]
    out: PathBuf,
    /// Optional device label (0-64 UTF-8 bytes).
    #[arg(long)]
    device_label: Option<String>,
    /// Maximum frame bytes this endpoint accepts (64-4096).
    #[arg(long, default_value_t = 512)]
    max_frame_bytes: u16,
}

#[derive(Args)]
struct DecodeArgs {
    /// Path to a raw OTX/1 frame file.
    #[arg(long)]
    input: PathBuf,
}

#[derive(Subcommand)]
enum ChannelCommand {
    /// Applies deterministic drop/duplicate/corruption/reorder faults to every file in a
    /// directory (each file is treated as one frame, in filename order) and writes the delivered
    /// frames to an output directory.
    Simulate(SimulateArgs),
}

#[derive(Args)]
struct SimulateArgs {
    /// Directory of input frame files.
    #[arg(long)]
    input_dir: PathBuf,
    /// Directory to write delivered frame files to (created if absent).
    #[arg(long)]
    output_dir: PathBuf,
    /// Probability, in `[0.0, 1.0]`, that a frame is dropped.
    #[arg(long, default_value_t = 0.0)]
    drop_rate: f64,
    /// Probability, in `[0.0, 1.0]`, that a frame is duplicated.
    #[arg(long, default_value_t = 0.0)]
    duplicate_rate: f64,
    /// Probability, in `[0.0, 1.0]`, that a delivered frame has one bit flipped.
    #[arg(long, default_value_t = 0.0)]
    corruption_rate: f64,
    /// Maximum distance a frame may be reordered from its original position.
    #[arg(long, default_value_t = 0)]
    reorder_window: usize,
    /// Seed for the deterministic fault RNG.
    #[arg(long, default_value_t = 0)]
    seed: u64,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cli = Cli::parse();
    match cli.command {
        Command::Frame { action } => run_frame_command(action),
        Command::Channel { action } => run_channel_command(action),
    }
}

fn run_frame_command(action: FrameCommand) -> Result<(), Box<dyn std::error::Error>> {
    match action {
        FrameCommand::Encode(args) => encode_hello(&args),
        FrameCommand::Decode(args) => decode_frame_file(&args),
    }
}

fn encode_hello(args: &EncodeHelloArgs) -> Result<(), Box<dyn std::error::Error>> {
    let hello = HelloPayload {
        endpoint_nonce: [0u8; 16],
        ephemeral_public_key: [0u8; 32],
        supported_versions: vec![VersionPair { major: 1, minor: 0 }],
        supported_profiles: vec![0x0101],
        supported_compression: vec![0],
        supported_fec: vec![0],
        max_frame_bytes: args.max_frame_bytes,
        device_label: args.device_label.clone(),
        instance_nonce: [0u8; 16],
        feature_flags: 0,
        implementation_version: None,
    };
    let payload = hello.encode()?;

    let frame = OutboundFrame {
        frame_type: FrameType::Hello,
        flags: FrameFlags::default(),
        session_id: SessionId([0u8; 16]),
        stream_id: 0,
        sequence: FrameSequence(0),
        ack_sequence: FrameSequence(0),
        payload,
    };
    let bytes = encode_frame(&frame, FrameLimits::hard_cap())?;
    std::fs::write(&args.out, &bytes)?;
    println!("wrote {} bytes to {}", bytes.len(), args.out.display());
    Ok(())
}

fn decode_frame_file(args: &DecodeArgs) -> Result<(), Box<dyn std::error::Error>> {
    let bytes = std::fs::read(&args.input)?;
    let parsed = decode_frame(&bytes, FrameLimits::hard_cap())?;
    println!("frame_type: {:?}", parsed.header.frame_type);
    println!("flags: {:#04x}", parsed.header.flags.0);
    println!("session_id: {}", hex(&parsed.header.session_id.0));
    println!("stream_id: {}", parsed.header.stream_id);
    println!("sequence: {}", parsed.header.sequence.0);
    println!("ack_sequence: {}", parsed.header.ack_sequence.0);
    println!("payload_len: {}", parsed.header.payload_len);
    println!("integrity: {:?}", parsed.integrity);

    if parsed.header.frame_type == FrameType::Hello {
        match HelloPayload::decode(&parsed.payload) {
            Ok(hello) => {
                println!("hello.max_frame_bytes: {}", hello.max_frame_bytes);
                println!("hello.device_label: {:?}", hello.device_label);
                println!("hello.supported_profiles: {:?}", hello.supported_profiles);
            }
            Err(err) => println!("hello payload did not decode: {err}"),
        }
    } else {
        println!("payload (hex, undecrypted): {}", hex(&parsed.payload));
    }
    Ok(())
}

fn run_channel_command(action: ChannelCommand) -> Result<(), Box<dyn std::error::Error>> {
    match action {
        ChannelCommand::Simulate(args) => simulate_channel(&args),
    }
}

fn simulate_channel(args: &SimulateArgs) -> Result<(), Box<dyn std::error::Error>> {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(&args.input_dir)?
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.is_file())
        .collect();
    entries.sort();

    let frames: Vec<Vec<u8>> = entries
        .iter()
        .map(std::fs::read)
        .collect::<Result<_, _>>()?;
    let faults = ChannelFaults {
        drop_rate: args.drop_rate,
        duplicate_rate: args.duplicate_rate,
        corruption_rate: args.corruption_rate,
        reorder_window: args.reorder_window,
        seed: args.seed,
        ..ChannelFaults::default()
    };
    let delivered = simulate(&frames, &faults);

    std::fs::create_dir_all(&args.output_dir)?;
    for (index, frame) in delivered.iter().enumerate() {
        let path = args.output_dir.join(format!("frame-{index:06}.bin"));
        std::fs::write(path, frame)?;
    }

    println!(
        "input frames: {}, delivered frames: {}",
        frames.len(),
        delivered.len()
    );
    Ok(())
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out
}
