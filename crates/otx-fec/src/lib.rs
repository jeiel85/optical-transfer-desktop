#![forbid(unsafe_code)]

//! Forward-error-correction adapter boundary (`docs/02_SYSTEM_ARCHITECTURE.md` §2.8).
//!
//! [`FecEncoder`] and [`FecDecoder`] are erasure-code operations scoped to a single manifest
//! block: `docs/03_PROTOCOL_SPECIFICATION.md` §10 splits a transformed stream into fixed-size
//! blocks and RaptorQ-encodes each one independently. The [`raptorq_adapter`] module wraps the
//! `raptorq` crate's single-source-block API (`SourceBlockEncoder`/`SourceBlockDecoder`) to
//! implement these traits; callers never see `raptorq` types directly.

pub mod raptorq_adapter;

pub use raptorq_adapter::{RaptorQDecoder, RaptorQEncoder};

/// Negotiated FEC identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FecScheme {
    /// No forward error correction is applied.
    None,
    /// `RaptorQ` fountain-code forward error correction.
    RaptorQ,
}

/// One FEC symbol: a wire-visible encoding symbol ID plus its payload bytes.
///
/// For a systematic (`DATA`) symbol the ID identifies a source symbol; for a repair (`REPAIR`)
/// symbol it identifies a generated repair symbol, per `docs/03_PROTOCOL_SPECIFICATION.md` §11.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Symbol {
    /// The encoding symbol ID, as carried on the wire.
    pub encoding_symbol_id: u32,
    /// The symbol payload. Always [`FecEncoder::symbol_size`] bytes for a valid symbol.
    pub data: Vec<u8>,
}

/// Outcome of feeding one symbol to a [`FecDecoder`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecodeStatus {
    /// Not enough symbols have arrived yet to recover the block.
    Incomplete,
    /// The block was recovered; [`FecDecoder::recover`] now returns the data.
    Complete,
}

/// Errors constructing, encoding, or decoding a FEC block.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FecError {
    /// A configuration parameter was outside the range this adapter accepts.
    #[error("invalid FEC configuration: {reason}")]
    InvalidConfig {
        /// Human-readable reason the configuration was rejected.
        reason: &'static str,
    },
    /// The requested systematic encoding symbol ID was outside the block's source-symbol range.
    #[error("systematic esi {esi} is out of range for {source_symbols} source symbols")]
    SymbolOutOfRange {
        /// The out-of-range encoding symbol ID that was requested.
        esi: u32,
        /// The number of source symbols in this block.
        source_symbols: u32,
    },
    /// A symbol's payload length did not match the negotiated symbol size.
    #[error("symbol length {actual} does not match the negotiated symbol size {expected}")]
    SymbolLengthMismatch {
        /// The negotiated symbol size.
        expected: u16,
        /// The actual length of the offered symbol payload.
        actual: usize,
    },
    /// The encoding symbol ID exceeds `RaptorQ`'s 24-bit wire limit (RFC 6330 §3.2).
    #[error("encoding symbol id {0} exceeds the 24-bit RaptorQ limit")]
    SymbolIdOutOfBounds(u32),
}

/// Erasure-code encoder for a single manifest block (`docs/02_SYSTEM_ARCHITECTURE.md` §2.8).
pub trait FecEncoder {
    /// Number of systematic (source) symbols this block is split into.
    fn source_symbols(&self) -> u32;
    /// The negotiated symbol size in bytes.
    fn symbol_size(&self) -> u16;
    /// Returns systematic symbol `esi` (`0..source_symbols()`), carrying unmodified source data.
    ///
    /// # Errors
    /// Returns [`FecError::SymbolOutOfRange`] if `esi >= source_symbols()`.
    fn systematic(&self, esi: u32) -> Result<Symbol, FecError>;
    /// Generates the `esi`-th repair symbol for this block (`0`-based, independent of the
    /// systematic ESI space).
    ///
    /// # Errors
    /// Returns [`FecError::SymbolIdOutOfBounds`] if the resulting wire encoding symbol ID would
    /// exceed `RaptorQ`'s 24-bit limit.
    fn repair(&self, esi: u32) -> Result<Symbol, FecError>;
}

/// Erasure-code decoder for a single manifest block (`docs/02_SYSTEM_ARCHITECTURE.md` §2.8).
pub trait FecDecoder {
    /// Feeds one received symbol (systematic or repair) to the decoder.
    ///
    /// # Errors
    /// Returns [`FecError`] if the symbol is malformed: wrong length or an out-of-bounds ID.
    fn receive(&mut self, symbol: Symbol) -> Result<DecodeStatus, FecError>;
    /// Returns the recovered block bytes, once [`Self::receive`] has reported
    /// [`DecodeStatus::Complete`]; `None` otherwise.
    ///
    /// # Errors
    /// This crate's adapter never fails here once `Complete` has been reported; the `Result`
    /// exists so other decoders can report post-hoc integrity failures.
    fn recover(&mut self) -> Result<Option<Vec<u8>>, FecError>;
}
