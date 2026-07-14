//! Outgoing-stream sending: fixed-block scheduling and ACK-driven selective-repeat
//! retransmission (`docs/02_SYSTEM_ARCHITECTURE.md` §2.4, `docs/08_IMPLEMENTATION_GOALS.md`
//! Goal 5).
//!
//! Goal 5 sends blocks directly, without FEC: each outgoing block *is* one `DATA` frame's
//! payload, matching the receiver's `IncomingBlockEvent::Block` (`docs/03_PROTOCOL_SPECIFICATION.md`
//! §10: "an endpoint MAY use `fec_id = NONE` and direct selective-repeat symbols"). `RaptorQ`
//! repair-symbol scheduling is Goal 6.

use std::collections::BTreeSet;
use std::path::PathBuf;

use otx_protocol::BlockIndex;
use tokio::io::{AsyncReadExt, AsyncSeekExt, SeekFrom};

/// Errors from [`FileSender`] construction or block reads.
#[derive(Debug, thiserror::Error)]
pub enum SenderError {
    /// An I/O operation failed reading the source file.
    #[error("I/O error reading source file: {0}")]
    Io(#[from] std::io::Error),
    /// The underlying storage layer's digest helper failed.
    #[error(transparent)]
    Storage(#[from] otx_storage::StorageError),
    /// The source file's length changed since [`FileSender::open`] computed the block layout
    /// (`docs/03_PROTOCOL_SPECIFICATION.md` §10: "A source change after manifest finalization is
    /// fatal to that stream").
    #[error("source file changed size during send: expected {expected}, found {actual}")]
    SourceChanged {
        /// The length observed at [`FileSender::open`].
        expected: u64,
        /// The length observed on this read.
        actual: u64,
    },
}

/// One block ready to send: its index and plaintext bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutgoingBlock {
    /// Zero-based index of this block within the source stream.
    pub index: BlockIndex,
    /// This block's plaintext bytes, exactly `block_size` long except for the final block.
    pub bytes: Vec<u8>,
}

/// Sends one outgoing file stream: fixed-size block scheduling with ACK-bitmap-driven selective
/// repeat.
///
/// Never buffers the whole file in memory (`docs/14_CODING_STANDARDS.md` §11): each block is
/// read from disk only when scheduled.
pub struct FileSender {
    source_path: PathBuf,
    block_size: u32,
    block_count: u32,
    final_block_len: u32,
    original_len: u64,
    acked: BTreeSet<BlockIndex>,
}

impl FileSender {
    /// Opens `source_path`, computing block layout from its current length and `block_size`
    /// (minimum `1`). Reads no file content yet.
    ///
    /// # Errors
    /// Returns [`SenderError::Io`] if the file cannot be statted.
    pub async fn open(source_path: PathBuf, block_size: u32) -> Result<Self, SenderError> {
        let metadata = tokio::fs::metadata(&source_path).await?;
        let original_len = metadata.len();
        let block_size = block_size.max(1);
        let block_size_u64 = u64::from(block_size);

        let block_count =
            u32::try_from(original_len.div_ceil(block_size_u64).max(1)).unwrap_or(u32::MAX);
        let final_block_len = if original_len == 0 {
            0
        } else {
            let remainder = original_len % block_size_u64;
            u32::try_from(if remainder == 0 {
                block_size_u64
            } else {
                remainder
            })
            .unwrap_or(block_size)
        };

        Ok(Self {
            source_path,
            block_size,
            block_count,
            final_block_len,
            original_len,
            acked: BTreeSet::new(),
        })
    }

    /// Total number of fixed-size blocks in this stream.
    #[must_use]
    pub const fn block_count(&self) -> u32 {
        self.block_count
    }

    /// The source file's length observed at [`Self::open`].
    #[must_use]
    pub const fn original_len(&self) -> u64 {
        self.original_len
    }

    /// The configured block size.
    #[must_use]
    pub const fn block_size(&self) -> u32 {
        self.block_size
    }

    /// This block index's expected plaintext length: `block_size`, except the final block.
    #[must_use]
    pub const fn expected_block_len(&self, index: BlockIndex) -> u32 {
        if index.0 + 1 == self.block_count {
            self.final_block_len
        } else {
            self.block_size
        }
    }

    /// Reads block `index`'s plaintext bytes directly from the source file.
    ///
    /// # Errors
    /// Returns [`SenderError::Io`] if the read fails.
    pub async fn read_block(&self, index: BlockIndex) -> Result<OutgoingBlock, SenderError> {
        let mut file = tokio::fs::File::open(&self.source_path).await?;
        let offset = u64::from(index.0) * u64::from(self.block_size);
        file.seek(SeekFrom::Start(offset)).await?;

        let len = self.expected_block_len(index);
        let mut buf = vec![0u8; usize::try_from(len).unwrap_or(0)];
        file.read_exact(&mut buf).await?;
        Ok(OutgoingBlock { index, bytes: buf })
    }

    /// Blocks not yet acknowledged as verified, in ascending order.
    pub fn pending_blocks(&self) -> impl Iterator<Item = BlockIndex> + '_ {
        (0..self.block_count)
            .map(BlockIndex)
            .filter(|index| !self.acked.contains(index))
    }

    /// Records that `index` was reported verified by the receiver. Idempotent.
    pub fn mark_acked(&mut self, index: BlockIndex) {
        self.acked.insert(index);
    }

    /// Whether every block has been acknowledged.
    #[must_use]
    pub fn is_complete(&self) -> bool {
        self.acked.len() >= usize::try_from(self.block_count).unwrap_or(usize::MAX)
    }

    /// Computes the whole source file's SHA-256 (streaming; `docs/14_CODING_STANDARDS.md` §11),
    /// for the terminal `FIN`. Goal 5 sends files uncompressed, so the transformed stream equals
    /// the original file and shares this same digest and length.
    ///
    /// # Errors
    /// Returns [`SenderError::Storage`] on a read failure, or [`SenderError::SourceChanged`] if
    /// the file's length no longer matches what [`Self::open`] observed.
    pub async fn compute_sha256(&self) -> Result<[u8; 32], SenderError> {
        let (hash, len) = otx_storage::sha256_file(&self.source_path).await?;
        if len != self.original_len {
            return Err(SenderError::SourceChanged {
                expected: self.original_len,
                actual: len,
            });
        }
        Ok(hash)
    }
}

#[cfg(test)]
mod tests {
    use super::FileSender;
    use otx_protocol::BlockIndex;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    #[tokio::test]
    async fn block_layout_matches_manifest_expectations() -> TestResult {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("source.bin");
        tokio::fs::write(&path, vec![7u8; 10]).await?;

        let sender = FileSender::open(path, 4).await?;
        assert_eq!(sender.block_count(), 3);
        assert_eq!(sender.original_len(), 10);
        assert_eq!(sender.expected_block_len(BlockIndex(0)), 4);
        assert_eq!(sender.expected_block_len(BlockIndex(1)), 4);
        assert_eq!(sender.expected_block_len(BlockIndex(2)), 2);
        Ok(())
    }

    #[tokio::test]
    async fn empty_file_has_one_zero_length_block_conceptually() -> TestResult {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("empty.bin");
        tokio::fs::write(&path, []).await?;

        let sender = FileSender::open(path, 4).await?;
        assert_eq!(sender.block_count(), 1);
        assert_eq!(sender.expected_block_len(BlockIndex(0)), 0);
        Ok(())
    }

    #[tokio::test]
    async fn read_block_returns_the_correct_slice() -> TestResult {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("source.bin");
        tokio::fs::write(&path, b"abcdefghij").await?;

        let sender = FileSender::open(path, 4).await?;
        assert_eq!(sender.read_block(BlockIndex(0)).await?.bytes, b"abcd");
        assert_eq!(sender.read_block(BlockIndex(1)).await?.bytes, b"efgh");
        assert_eq!(sender.read_block(BlockIndex(2)).await?.bytes, b"ij");
        Ok(())
    }

    #[tokio::test]
    async fn pending_blocks_shrinks_as_acks_arrive() -> TestResult {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("source.bin");
        tokio::fs::write(&path, vec![0u8; 10]).await?;

        let mut sender = FileSender::open(path, 4).await?;
        assert_eq!(
            sender.pending_blocks().collect::<Vec<_>>(),
            vec![BlockIndex(0), BlockIndex(1), BlockIndex(2)]
        );
        assert!(!sender.is_complete());

        sender.mark_acked(BlockIndex(1));
        assert_eq!(
            sender.pending_blocks().collect::<Vec<_>>(),
            vec![BlockIndex(0), BlockIndex(2)]
        );

        sender.mark_acked(BlockIndex(0));
        sender.mark_acked(BlockIndex(2));
        assert_eq!(sender.pending_blocks().count(), 0);
        assert!(sender.is_complete());
        Ok(())
    }

    #[tokio::test]
    async fn duplicate_ack_is_harmless() -> TestResult {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("source.bin");
        tokio::fs::write(&path, vec![0u8; 4]).await?;

        let mut sender = FileSender::open(path, 4).await?;
        sender.mark_acked(BlockIndex(0));
        sender.mark_acked(BlockIndex(0));
        assert!(sender.is_complete());
        Ok(())
    }

    #[tokio::test]
    async fn compute_sha256_matches_a_direct_digest() -> TestResult {
        use sha2::{Digest, Sha256};

        let dir = tempfile::tempdir()?;
        let path = dir.path().join("source.bin");
        let content = b"the quick brown fox jumps over the lazy dog";
        tokio::fs::write(&path, content).await?;

        let sender = FileSender::open(path, 8).await?;
        let expected: [u8; 32] = Sha256::digest(content).into();
        assert_eq!(sender.compute_sha256().await?, expected);
        Ok(())
    }
}
