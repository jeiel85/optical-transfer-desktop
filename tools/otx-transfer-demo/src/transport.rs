//! Two-pipe local transport standing in for the real optical channel.
//!
//! The real product carries OTX/1 frames over a display-and-camera optical link
//! (`docs/02_SYSTEM_ARCHITECTURE.md`); that link cannot be built or run in this sandbox (see this
//! crate's `README.md`). This module carries the exact same `OutboundFrame`/`ParsedFrame` wire
//! bytes (`otx_protocol::encode_frame`/`decode_frame`) over two Windows named pipes instead — one
//! per direction — so every layer above the transport (crypto, session, batch, transfer, FEC)
//! runs unmodified and genuinely, not simulated.
//!
//! [`FrameChannel::listen`]/[`FrameChannel::dial`] return an owned [`FrameWriter`] and
//! [`FrameReader`] separately (not bundled behind one `&mut self`), because the handshake needs to
//! send its own `HELLO`/`KEY_CONFIRM` and receive the peer's concurrently — `docs/03` §7 calls
//! this a "simultaneous handshake" for exactly that reason.

use std::io;
use std::time::Duration;

use otx_protocol::{FIXED_HEADER_LEN, FrameLimits, OutboundFrame, ParsedFrame, encode_frame};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::windows::named_pipe::{
    ClientOptions, NamedPipeClient, NamedPipeServer, ServerOptions,
};
use tokio::time::sleep;

/// Byte offset of the `payload_len` field within the fixed 48-byte header (`docs/03` §3), used to
/// know how many more bytes to read before a frame is complete.
const PAYLOAD_LEN_OFFSET: usize = 36;
/// Trailing frame CRC-32 length (`otx_protocol::frame::FRAME_CRC_LEN`, not re-exported at the
/// crate root, so this mirrors the same constant value here).
const FRAME_CRC_LEN: usize = 4;
/// How long a dialer retries connecting before giving up (the listener side is expected to be
/// started first, but this tolerates a few seconds of skew).
const DIAL_TIMEOUT: Duration = Duration::from_secs(15);
const DIAL_RETRY_DELAY: Duration = Duration::from_millis(100);

/// This endpoint's outbound pipe.
pub(crate) struct FrameWriter(PipeHalf);

/// This endpoint's inbound pipe.
pub(crate) struct FrameReader(PipeHalf);

enum PipeHalf {
    Server(NamedPipeServer),
    Client(NamedPipeClient),
}

/// Sets up the two-pipe transport for one endpoint.
pub(crate) struct FrameChannel;

impl FrameChannel {
    /// Creates both named pipes as the listening side and waits for the dialer to connect to
    /// both. `pipe_name` is a short identifier shared by both processes (for example
    /// `otx-demo`); the two directions are named from it.
    ///
    /// # Errors
    /// Returns an [`io::Error`] if either pipe cannot be created or connected.
    pub(crate) async fn listen(pipe_name: &str) -> io::Result<(FrameWriter, FrameReader)> {
        let to_listener_path = to_listener_pipe_path(pipe_name);
        let to_dialer_path = to_dialer_pipe_path(pipe_name);

        let reader_pipe = ServerOptions::new()
            .first_pipe_instance(true)
            .create(&to_listener_path)?;
        let writer_pipe = ServerOptions::new()
            .first_pipe_instance(true)
            .create(&to_dialer_path)?;

        // Both accepts must be outstanding before the dialer connects to either, or the dialer's
        // second `open` could race a listener that has not yet created the second pipe.
        let (reader_pipe, writer_pipe) =
            tokio::try_join!(connect_server(reader_pipe), connect_server(writer_pipe))?;

        Ok((
            FrameWriter(PipeHalf::Server(writer_pipe)),
            FrameReader(PipeHalf::Server(reader_pipe)),
        ))
    }

    /// Connects to both named pipes as the dialing side, retrying while the listener has not yet
    /// created or accepted them.
    ///
    /// # Errors
    /// Returns an [`io::Error`] if connecting does not succeed within a bounded retry window.
    pub(crate) async fn dial(pipe_name: &str) -> io::Result<(FrameWriter, FrameReader)> {
        let to_listener_path = to_listener_pipe_path(pipe_name);
        let to_dialer_path = to_dialer_pipe_path(pipe_name);

        let writer_pipe = open_client_with_retry(&to_listener_path).await?;
        let reader_pipe = open_client_with_retry(&to_dialer_path).await?;

        Ok((
            FrameWriter(PipeHalf::Client(writer_pipe)),
            FrameReader(PipeHalf::Client(reader_pipe)),
        ))
    }
}

impl FrameWriter {
    /// Encodes and writes one frame.
    ///
    /// # Errors
    /// Returns an [`io::Error`] if encoding or the underlying write fails.
    pub(crate) async fn write_frame(
        &mut self,
        frame: &OutboundFrame,
        limits: FrameLimits,
    ) -> io::Result<()> {
        let bytes = encode_frame(frame, limits)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
        match &mut self.0 {
            PipeHalf::Server(pipe) => pipe.write_all(&bytes).await,
            PipeHalf::Client(pipe) => pipe.write_all(&bytes).await,
        }
    }
}

impl FrameReader {
    /// Reads exactly one frame: the fixed header first (to learn `payload_len`), then the
    /// payload and trailing CRC.
    ///
    /// # Errors
    /// Returns an [`io::Error`] if the read fails or the bytes do not decode as a structurally
    /// valid OTX/1 frame.
    pub(crate) async fn read_frame(&mut self, limits: FrameLimits) -> io::Result<ParsedFrame> {
        let mut header = [0u8; FIXED_HEADER_LEN];
        self.read_exact(&mut header).await?;

        let payload_len_bytes: [u8; 2] = header
            .get(PAYLOAD_LEN_OFFSET..PAYLOAD_LEN_OFFSET + 2)
            .and_then(|slice| slice.try_into().ok())
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "short header buffer"))?;
        let payload_len = usize::from(u16::from_be_bytes(payload_len_bytes));
        let mut rest = vec![0u8; payload_len + FRAME_CRC_LEN];
        self.read_exact(&mut rest).await?;

        let mut full = Vec::with_capacity(FIXED_HEADER_LEN + rest.len());
        full.extend_from_slice(&header);
        full.extend_from_slice(&rest);
        otx_protocol::decode_frame(&full, limits)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
    }

    async fn read_exact(&mut self, buf: &mut [u8]) -> io::Result<()> {
        match &mut self.0 {
            PipeHalf::Server(pipe) => pipe.read_exact(buf).await.map(|_| ()),
            PipeHalf::Client(pipe) => pipe.read_exact(buf).await.map(|_| ()),
        }
    }
}

async fn connect_server(server: NamedPipeServer) -> io::Result<NamedPipeServer> {
    server.connect().await?;
    Ok(server)
}

async fn open_client_with_retry(path: &str) -> io::Result<NamedPipeClient> {
    let deadline = tokio::time::Instant::now() + DIAL_TIMEOUT;
    loop {
        match ClientOptions::new().open(path) {
            Ok(client) => return Ok(client),
            Err(error) if tokio::time::Instant::now() < deadline => {
                let _ = error;
                sleep(DIAL_RETRY_DELAY).await;
            }
            Err(error) => return Err(error),
        }
    }
}

fn to_listener_pipe_path(pipe_name: &str) -> String {
    format!(r"\\.\pipe\{pipe_name}-to-listener")
}

fn to_dialer_pipe_path(pipe_name: &str) -> String {
    format!(r"\\.\pipe\{pipe_name}-to-dialer")
}
