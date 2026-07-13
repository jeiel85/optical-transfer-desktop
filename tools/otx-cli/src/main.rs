#![forbid(unsafe_code)]

use clap::{Parser, Subcommand};
use serde::Serialize;
use otx_protocol::{Frame, Header, HelloPayload, SessionId};
use otx_testkit::{VirtualChannel, ChannelFaults};
use otx_codec_qr::{QrEccLevel};

#[derive(Parser)]
#[command(name = "otx-cli")]
#[command(about = "Protocol and transfer diagnostic CLI for OTX/1", long_about = None)]
struct Cli {
    #[arg(long, global = true, help = "Output details in JSON format")]
    json: bool,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    #[command(about = "Encode a raw payload into a valid OTX/1 frame")]
    FrameEncode {
        #[arg(long, help = "Frame type name (e.g. HELLO)")]
        r#type: String,

        #[arg(long, help = "Hex-encoded payload data")]
        payload_hex: String,
    },

    #[command(about = "Decode an OTX/1 frame from hex and print its details")]
    FrameDecode {
        #[arg(long, help = "Hex-encoded frame bytes")]
        hex: String,
    },

    #[command(about = "Simulate a lossy channel for a given frame")]
    ChannelSimulate {
        #[arg(long, help = "JSON configuration of ChannelFaults")]
        faults: String,

        #[arg(long, default_value_t = 0, help = "Seed for the deterministic RNG")]
        seed: u64,

        #[arg(long, help = "Hex-encoded frame to transmit")]
        input_hex: String,
    },

    #[command(about = "Scan a QR code image and decode it into frame hex")]
    Scan {
        #[arg(long, help = "Path to the input QR code image file")]
        input: String,
    },

    #[command(about = "Generate a QR code image from frame hex")]
    Generate {
        #[arg(long, help = "Hex-encoded frame bytes")]
        input_hex: String,

        #[arg(long, help = "Path to write the output QR image (PNG or JPG)")]
        output: String,

        #[arg(long, default_value = "M", help = "ECC Level: L, M, Q, or H")]
        ecc: String,

        #[arg(long, default_value_t = 4, help = "Pixel scaling factor (1 to 64)")]
        scale: u32,
    },
}

#[derive(Serialize)]
struct EncodeJsonResult {
    frame_hex: String,
    header_crc32_hex: String,
    frame_crc32_hex: String,
    total_bytes: usize,
}

#[derive(Serialize)]
struct HeaderJson {
    version_major: u8,
    version_minor: u8,
    frame_type: String,
    frame_type_raw: u8,
    flags: u8,
    session_id: String,
    stream_id: u32,
    sequence: u32,
    ack_sequence: u32,
    payload_len: u16,
    header_len: u16,
}

#[derive(Serialize)]
struct HelloPayloadJson {
    endpoint_nonce: String,
    ephemeral_public_key: String,
    supported_versions: Vec<String>,
    supported_codecs: Vec<u32>,
    supported_compressions: Vec<u32>,
    supported_fecs: Vec<u32>,
    max_frame_bytes: u64,
    device_label: Option<String>,
    instance_nonce: String,
    feature_flags: u64,
}

#[derive(Serialize)]
struct DecodeJsonResult {
    header: HeaderJson,
    payload_hex: String,
    hello_payload: Option<HelloPayloadJson>,
}

#[derive(Serialize)]
struct SimulateJsonResult {
    delivered_frames: Vec<String>,
}

#[derive(Serialize)]
struct ScanJsonResult {
    frame_hex: String,
}

#[derive(Serialize)]
struct GenerateJsonResult {
    output_path: String,
    status: String,
}

fn decode_hex(s: &str) -> Result<Vec<u8>, String> {
    let clean = s.trim().replace(" ", "");
    if clean.len() % 2 != 0 {
        return Err("Hex string has odd length".to_string());
    }
    (0..clean.len())
        .step_by(2)
        .map(|i| {
            u8::from_str_radix(&clean[i..i + 2], 16)
                .map_err(|e| format!("Invalid hex character at index {}: {}", i, e))
        })
        .collect()
}

fn encode_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{:02x}", b)).collect()
}

fn main() {
    let cli = Cli::parse();

    match cli.command {
        Commands::FrameEncode { r#type, payload_hex } => {
            let payload = match decode_hex(&payload_hex) {
                Ok(p) => p,
                Err(e) => {
                    eprintln!("Error decoding payload hex: {}", e);
                    std::process::exit(1);
                }
            };

            let frame_type_raw = match r#type.to_uppercase().as_str() {
                "HELLO" => 0x01,
                "HELLOACK" | "HELLO_ACK" => 0x02,
                "KEYCONFIRM" | "KEY_CONFIRM" => 0x03,
                _ => {
                    eprintln!("Unsupported frame type for encoding via CLI: {}", r#type);
                    std::process::exit(1);
                }
            };

            let header = Header {
                version_major: 1,
                version_minor: 0,
                frame_type_raw,
                flags: 0,
                session_id: SessionId([0u8; 16]),
                stream_id: 0,
                sequence: 0,
                ack_sequence: 0,
                payload_len: payload.len() as u16,
                header_len: 48,
            };

            let frame = Frame { header, payload };
            let serialized = match frame.serialize() {
                Ok(s) => s,
                Err(e) => {
                    eprintln!("Failed to serialize frame: {}", e);
                    std::process::exit(1);
                }
            };

            let header_crc = u32::from_be_bytes([serialized[44], serialized[45], serialized[46], serialized[47]]);
            let frame_crc = u32::from_be_bytes([
                serialized[serialized.len() - 4],
                serialized[serialized.len() - 3],
                serialized[serialized.len() - 2],
                serialized[serialized.len() - 1],
            ]);

            if cli.json {
                let res = EncodeJsonResult {
                    frame_hex: encode_hex(&serialized),
                    header_crc32_hex: format!("{:08x}", header_crc),
                    frame_crc32_hex: format!("{:08x}", frame_crc),
                    total_bytes: serialized.len(),
                };
                println!("{}", serde_json::to_string_pretty(&res).unwrap());
            } else {
                println!("Frame encoded successfully:");
                println!("  Total Bytes: {}", serialized.len());
                println!("  Header CRC32: {:08x}", header_crc);
                println!("  Frame CRC32: {:08x}", frame_crc);
                println!("  Frame Hex: {}", encode_hex(&serialized));
            }
        }

        Commands::FrameDecode { hex } => {
            let bytes = match decode_hex(&hex) {
                Ok(b) => b,
                Err(e) => {
                    eprintln!("Error decoding frame hex: {}", e);
                    std::process::exit(1);
                }
            };

            let frame = match Frame::deserialize(&bytes) {
                Ok(f) => f,
                Err(e) => {
                    eprintln!("Failed to deserialize frame: {}", e);
                    std::process::exit(1);
                }
            };

            let type_str = match frame.header.frame_type() {
                Ok(ft) => format!("{:?}", ft),
                Err(val) => format!("UNKNOWN(0x{:02x})", val),
            };

            let mut hello_payload_json = None;
            let is_hello = frame.header.frame_type_raw == 0x01;
            let mut decoded_hello = None;

            if is_hello {
                match HelloPayload::deserialize(&frame.payload) {
                    Ok(p) => {
                        hello_payload_json = Some(HelloPayloadJson {
                            endpoint_nonce: encode_hex(&p.endpoint_nonce),
                            ephemeral_public_key: encode_hex(&p.ephemeral_public_key),
                            supported_versions: p.supported_versions.iter().map(|&(maj, min)| format!("{}.{}", maj, min)).collect(),
                            supported_codecs: p.supported_codecs.clone(),
                            supported_compressions: p.supported_compressions.clone(),
                            supported_fecs: p.supported_fecs.clone(),
                            max_frame_bytes: p.max_frame_bytes,
                            device_label: p.device_label.clone(),
                            instance_nonce: encode_hex(&p.instance_nonce),
                            feature_flags: p.feature_flags,
                        });
                        decoded_hello = Some(p);
                    }
                    Err(e) => {
                        eprintln!("Warning: Failed to deserialize HELLO payload: {}", e);
                    }
                }
            }

            if cli.json {
                let res = DecodeJsonResult {
                    header: HeaderJson {
                        version_major: frame.header.version_major,
                        version_minor: frame.header.version_minor,
                        frame_type: type_str,
                        frame_type_raw: frame.header.frame_type_raw,
                        flags: frame.header.flags,
                        session_id: encode_hex(&frame.header.session_id.0),
                        stream_id: frame.header.stream_id,
                        sequence: frame.header.sequence,
                        ack_sequence: frame.header.ack_sequence,
                        payload_len: frame.header.payload_len,
                        header_len: frame.header.header_len,
                    },
                    payload_hex: encode_hex(&frame.payload),
                    hello_payload: hello_payload_json,
                };
                println!("{}", serde_json::to_string_pretty(&res).unwrap());
            } else {
                println!("Frame Header:");
                println!("  Version: {}.{}", frame.header.version_major, frame.header.version_minor);
                println!("  Type: {} (0x{:02x})", type_str, frame.header.frame_type_raw);
                println!("  Flags: 0x{:02x}", frame.header.flags);
                println!("  Session ID: {}", encode_hex(&frame.header.session_id.0));
                println!("  Stream ID: {}", frame.header.stream_id);
                println!("  Sequence: {}", frame.header.sequence);
                println!("  Ack Sequence: {}", frame.header.ack_sequence);
                println!("  Payload Len: {}", frame.header.payload_len);
                println!("Payload Hex: {}", encode_hex(&frame.payload));

                if let Some(p) = decoded_hello {
                    println!("\nDecoded HELLO Payload:");
                    println!("  Endpoint Nonce: {}", encode_hex(&p.endpoint_nonce));
                    println!("  Ephemeral PubKey: {}", encode_hex(&p.ephemeral_public_key));
                    println!("  Supported Versions: {:?}", p.supported_versions);
                    println!("  Supported Codecs: {:?}", p.supported_codecs);
                    println!("  Supported Compressions: {:?}", p.supported_compressions);
                    println!("  Supported FECs: {:?}", p.supported_fecs);
                    println!("  Max Frame Bytes: {}", p.max_frame_bytes);
                    println!("  Device Label: {:?}", p.device_label);
                    println!("  Instance Nonce: {}", encode_hex(&p.instance_nonce));
                    println!("  Feature Flags: 0x{:08x}", p.feature_flags);
                }
            }
        }

        Commands::ChannelSimulate { faults, seed, input_hex } => {
            let channel_faults: ChannelFaults = match serde_json::from_str(&faults) {
                Ok(f) => f,
                Err(e) => {
                    eprintln!("Error parsing faults JSON: {}", e);
                    std::process::exit(1);
                }
            };

            let input_bytes = match decode_hex(&input_hex) {
                Ok(b) => b,
                Err(e) => {
                    eprintln!("Error decoding input frame hex: {}", e);
                    std::process::exit(1);
                }
            };

            let mut channel = VirtualChannel::new(channel_faults, seed);
            channel.send(input_bytes);

            let max_delay = std::cmp::max(channel_faults.delay_max_ms, channel_faults.delay_min_ms);
            let tick_target = max_delay + (channel_faults.reorder_window as u64) + 100;
            channel.tick(tick_target);

            let delivered = channel.receive();
            let delivered_hex: Vec<String> = delivered.iter().map(|f| encode_hex(f)).collect();

            if cli.json {
                let res = SimulateJsonResult {
                    delivered_frames: delivered_hex,
                };
                println!("{}", serde_json::to_string_pretty(&res).unwrap());
            } else {
                println!("Simulation finished. Delivered {} frames:", delivered.len());
                for (i, hex_str) in delivered_hex.iter().enumerate() {
                    println!("  Frame {}: {}", i + 1, hex_str);
                }
            }
        }

        Commands::Scan { input } => {
            let img = match image::open(&input) {
                Ok(i) => i.to_rgb8(),
                Err(e) => {
                    eprintln!("Failed to open image file '{}': {}", input, e);
                    std::process::exit(1);
                }
            };

            match otx_codec_qr::decode_qr_to_frame(&img) {
                Ok(frame_bytes) => {
                    let hex_str = encode_hex(&frame_bytes);
                    if cli.json {
                        let res = ScanJsonResult { frame_hex: hex_str };
                        println!("{}", serde_json::to_string_pretty(&res).unwrap());
                    } else {
                        println!("QR Code scanned successfully. Recovered frame bytes:");
                        println!("{}", hex_str);
                    }
                }
                Err(e) => {
                    eprintln!("Failed to scan/decode QR code: {}", e);
                    std::process::exit(1);
                }
            }
        }

        Commands::Generate { input_hex, output, ecc, scale } => {
            let bytes = match decode_hex(&input_hex) {
                Ok(b) => b,
                Err(e) => {
                    eprintln!("Error decoding input hex: {}", e);
                    std::process::exit(1);
                }
            };

            let qr_ecc = match ecc.to_uppercase().as_str() {
                "L" => QrEccLevel::Low,
                "M" => QrEccLevel::Medium,
                "Q" => QrEccLevel::Quarter,
                "H" => QrEccLevel::High,
                _ => {
                    eprintln!("Invalid ECC level: {}. Must be L, M, Q, or H.", ecc);
                    std::process::exit(1);
                }
            };

            match otx_codec_qr::encode_frame_to_qr(&bytes, qr_ecc, scale) {
                Ok(img) => {
                    if let Err(e) = img.save(&output) {
                        eprintln!("Failed to save generated QR image to '{}': {}", output, e);
                        std::process::exit(1);
                    }

                    if cli.json {
                        let res = GenerateJsonResult {
                            output_path: output.clone(),
                            status: "success".to_string(),
                        };
                        println!("{}", serde_json::to_string_pretty(&res).unwrap());
                    } else {
                        println!("QR Code generated successfully and saved to: {}", output);
                    }
                }
                Err(e) => {
                    eprintln!("Failed to generate QR code: {}", e);
                    std::process::exit(1);
                }
            }
        }
    }
}
