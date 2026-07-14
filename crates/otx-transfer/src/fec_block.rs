//! Bridges `otx-fec`'s single-block `FecEncoder`/`FecDecoder` into the block-oriented
//! [`crate::FileSender`]/[`crate::FileReceiver`] API (`docs/08_IMPLEMENTATION_GOALS.md` Goal 6).
//!
//! `docs/03_PROTOCOL_SPECIFICATION.md` §10 step 7 RaptorQ-encodes each fixed-size block
//! independently; this module schedules that per-block encoding so every systematic symbol goes
//! out before any repair symbol, and repair symbols are only generated once the receiver's
//! feedback (an ACK requesting repair, `docs/03` §12) says a block still needs them. Decryption
//! and wire framing stay upstream: `FileReceiver`'s own doc comment already scopes "FEC symbol
//! reconstruction happen\[s\] upstream (session/FEC actors)" before a whole verified block reaches
//! it, which is exactly the boundary [`FecBlockReceiver`] sits on.
//!
//! Decoder memory is bounded by design, not by an explicit cap: a [`FecBlockReceiver`]'s
//! `RaptorQ` solver state scales with its block's symbol count (at most
//! `block_size / symbol_size`, itself bounded by `RaptorQ`'s `56403`-symbol-per-block limit — see
//! `otx_fec::raptorq_adapter`), never with the whole file. A caller holds at most one
//! `FecBlockReceiver` per block actively in flight and drops it immediately once
//! [`otx_fec::DecodeStatus::Complete`] is reported (see the `fec_receivers.remove(&index)` calls
//! in `tests/fec_block_transfer.rs`), so outstanding decoder memory is proportional to the number
//! of blocks in flight at once, not to file size.

use std::collections::BTreeSet;

pub use otx_fec::{DecodeStatus, FecError, Symbol};
use otx_fec::{FecDecoder, FecEncoder, RaptorQDecoder, RaptorQEncoder};

/// Schedules one block's outgoing FEC symbols: every systematic symbol once, then repair symbols
/// only as requested by the receiver's feedback.
pub struct FecBlockSender {
    encoder: RaptorQEncoder,
    next_systematic: u32,
    next_repair: u32,
}

impl FecBlockSender {
    /// Builds a scheduler for `block`, `RaptorQ`-encoding it with `symbol_size`
    /// (`docs/03` §10 step 7).
    ///
    /// # Errors
    /// Returns [`FecError`] if `symbol_size` or `block` is invalid; see
    /// [`otx_fec::RaptorQEncoder::new`].
    pub fn new(block: &[u8], symbol_size: u16) -> Result<Self, FecError> {
        Ok(Self {
            encoder: RaptorQEncoder::new(block, symbol_size)?,
            next_systematic: 0,
            next_repair: 0,
        })
    }

    /// Total systematic (source) symbols in this block.
    #[must_use]
    pub fn source_symbols(&self) -> u32 {
        self.encoder.source_symbols()
    }

    /// The negotiated symbol size.
    #[must_use]
    pub fn symbol_size(&self) -> u16 {
        self.encoder.symbol_size()
    }

    /// Whether every systematic symbol has already been produced once.
    #[must_use]
    pub fn systematic_exhausted(&self) -> bool {
        self.next_systematic >= self.encoder.source_symbols()
    }

    /// Produces the next not-yet-sent systematic symbol, or `None` once all have been sent once
    /// (send every systematic symbol before any repair symbol, per the Goal 6 exit gate).
    ///
    /// # Errors
    /// Returns [`FecError`] if the underlying encoder fails (should not happen for an in-range
    /// esi produced by this scheduler).
    pub fn next_systematic_symbol(&mut self) -> Result<Option<Symbol>, FecError> {
        if self.next_systematic >= self.encoder.source_symbols() {
            return Ok(None);
        }
        let symbol = self.encoder.systematic(self.next_systematic)?;
        self.next_systematic += 1;
        Ok(Some(symbol))
    }

    /// Produces `count` fresh repair symbols, continuing the sequence across calls (used once the
    /// receiver's feedback requests repair for this block).
    ///
    /// # Errors
    /// Returns [`FecError`] if the underlying encoder fails, for example if the repair sequence
    /// would exceed `RaptorQ`'s 24-bit encoding symbol ID.
    pub fn next_repair_symbols(&mut self, count: u32) -> Result<Vec<Symbol>, FecError> {
        let mut out = Vec::new();
        for _ in 0..count {
            out.push(self.encoder.repair(self.next_repair)?);
            self.next_repair += 1;
        }
        Ok(out)
    }

    /// Number of systematic symbols produced so far (observability metric).
    #[must_use]
    pub const fn systematic_sent(&self) -> u32 {
        self.next_systematic
    }

    /// Number of repair symbols produced so far (observability metric): a high count relative to
    /// [`Self::source_symbols`] signals a lossy link, useful for surfacing in a future link-health
    /// UI (`docs/08_IMPLEMENTATION_GOALS.md` Goal 8).
    #[must_use]
    pub const fn repair_sent(&self) -> u32 {
        self.next_repair
    }
}

/// Accumulates one block's incoming FEC symbols (systematic or repair) until recovered.
pub struct FecBlockReceiver {
    decoder: RaptorQDecoder,
    received_esi: BTreeSet<u32>,
    source_symbols: u32,
}

impl FecBlockReceiver {
    /// Builds a decoder expecting `source_symbols` symbols of `symbol_size` bytes, recovering
    /// `logical_length` bytes; see [`otx_fec::RaptorQDecoder::new`].
    ///
    /// # Errors
    /// Returns [`FecError`] for an invalid configuration.
    pub fn new(
        source_symbols: u32,
        symbol_size: u16,
        logical_length: u64,
    ) -> Result<Self, FecError> {
        Ok(Self {
            decoder: RaptorQDecoder::new(source_symbols, symbol_size, logical_length)?,
            received_esi: BTreeSet::new(),
            source_symbols,
        })
    }

    /// Feeds one received symbol (systematic or repair).
    ///
    /// # Errors
    /// Returns [`FecError`] if the symbol is malformed (wrong length or an out-of-bounds ID).
    pub fn receive(&mut self, symbol: Symbol) -> Result<DecodeStatus, FecError> {
        let esi = symbol.encoding_symbol_id;
        let status = self.decoder.receive(symbol)?;
        self.received_esi.insert(esi);
        Ok(status)
    }

    /// The recovered block bytes, once [`Self::receive`] has reported
    /// [`DecodeStatus::Complete`]; `None` otherwise.
    ///
    /// # Errors
    /// See [`otx_fec::FecDecoder::recover`].
    pub fn recover(&mut self) -> Result<Option<Vec<u8>>, FecError> {
        self.decoder.recover()
    }

    /// Number of distinct encoding symbol IDs received so far (systematic or repair, deduplicated
    /// by ID).
    #[must_use]
    pub fn unique_received(&self) -> u32 {
        u32::try_from(self.received_esi.len()).unwrap_or(u32::MAX)
    }

    /// A lower bound on how many more symbols are needed before recovery can even be attempted
    /// (`RaptorQ` may need a small overhead beyond this to actually solve, so a caller requesting
    /// repair symbols should ask for somewhat more than this).
    #[must_use]
    pub fn minimum_symbols_still_needed(&self) -> u32 {
        self.source_symbols.saturating_sub(self.unique_received())
    }
}

#[cfg(test)]
#[allow(
    clippy::expect_used,
    reason = "panicking on unexpected test input is correct test-failure behavior"
)]
mod tests {
    use super::{DecodeStatus, FecBlockReceiver, FecBlockSender};

    fn sample_block(len: usize) -> Vec<u8> {
        (0..len)
            .map(|i| u8::try_from(i % 251).unwrap_or(0))
            .collect()
    }

    #[test]
    fn systematic_symbols_are_exhausted_after_source_symbols_count() {
        let block = sample_block(1000);
        let mut sender = FecBlockSender::new(&block, 64).expect("valid config encodes");
        let total = sender.source_symbols();

        for _ in 0..total {
            assert!(!sender.systematic_exhausted());
            assert!(
                sender
                    .next_systematic_symbol()
                    .expect("systematic esi in range")
                    .is_some()
            );
        }
        assert!(sender.systematic_exhausted());
        assert!(
            sender
                .next_systematic_symbol()
                .expect("querying past exhaustion is not an error")
                .is_none()
        );
    }

    #[test]
    fn sent_counters_track_systematic_and_repair_symbols_produced() {
        let block = sample_block(500);
        let mut sender = FecBlockSender::new(&block, 64).expect("valid config encodes");
        assert_eq!(sender.systematic_sent(), 0);
        assert_eq!(sender.repair_sent(), 0);

        while sender
            .next_systematic_symbol()
            .expect("systematic esi in range")
            .is_some()
        {}
        assert_eq!(sender.systematic_sent(), sender.source_symbols());
        assert_eq!(sender.repair_sent(), 0);

        sender
            .next_repair_symbols(3)
            .expect("repair symbols generate");
        assert_eq!(sender.repair_sent(), 3);
        sender
            .next_repair_symbols(2)
            .expect("repair symbols generate");
        assert_eq!(sender.repair_sent(), 5);
    }

    #[test]
    fn systematic_only_round_trip_recovers_the_block() {
        let block = sample_block(2000);
        let mut sender = FecBlockSender::new(&block, 128).expect("valid config encodes");
        let mut receiver = FecBlockReceiver::new(sender.source_symbols(), 128, block.len() as u64)
            .expect("valid config decodes");

        let mut status = DecodeStatus::Incomplete;
        while let Some(symbol) = sender
            .next_systematic_symbol()
            .expect("systematic esi in range")
        {
            status = receiver.receive(symbol).expect("well-formed symbol");
        }
        assert_eq!(status, DecodeStatus::Complete);
        assert_eq!(
            receiver.recover().expect("no post-hoc error").as_deref(),
            Some(block.as_slice())
        );
    }

    #[test]
    fn repair_on_feedback_recovers_after_systematic_symbol_loss() {
        let block = sample_block(4000);
        let mut sender = FecBlockSender::new(&block, 100).expect("valid config encodes");
        let source_symbols = sender.source_symbols();
        let mut receiver = FecBlockReceiver::new(source_symbols, 100, block.len() as u64)
            .expect("valid config decodes");

        // Simulate losing every third systematic symbol before any repair is requested.
        let mut esi = 0u32;
        while let Some(symbol) = sender
            .next_systematic_symbol()
            .expect("systematic esi in range")
        {
            if !esi.is_multiple_of(3) {
                receiver.receive(symbol).expect("well-formed symbol");
            }
            esi += 1;
        }
        assert!(sender.systematic_exhausted());
        assert!(receiver.minimum_symbols_still_needed() > 0);

        // The receiver's feedback (an ACK requesting repair, docs/03 §12) asks for enough repair
        // symbols to cover the shortfall plus a small safety margin.
        let requested = receiver.minimum_symbols_still_needed() + 5;
        let mut status = DecodeStatus::Incomplete;
        for symbol in sender
            .next_repair_symbols(requested)
            .expect("repair symbols generate")
        {
            status = receiver.receive(symbol).expect("well-formed symbol");
            if status == DecodeStatus::Complete {
                break;
            }
        }

        assert_eq!(status, DecodeStatus::Complete);
        assert_eq!(
            receiver.recover().expect("no post-hoc error").as_deref(),
            Some(block.as_slice())
        );
    }

    #[test]
    fn unique_received_deduplicates_repeated_symbols() {
        let block = sample_block(500);
        let mut sender = FecBlockSender::new(&block, 64).expect("valid config encodes");
        let mut receiver = FecBlockReceiver::new(sender.source_symbols(), 64, block.len() as u64)
            .expect("valid config decodes");

        let symbol = sender
            .next_systematic_symbol()
            .expect("systematic esi in range")
            .expect("at least one source symbol exists");
        receiver
            .receive(symbol.clone())
            .expect("well-formed symbol");
        receiver.receive(symbol).expect("well-formed symbol");

        assert_eq!(receiver.unique_received(), 1);
    }
}
