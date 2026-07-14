//! Cross-cutting public-error-reporting contract (`docs/06_STATE_MACHINES_AND_DATA_MODEL.md` §14,
//! `docs/07_UI_UX_SPECIFICATION.md` §3.9).
//!
//! Internal crates carry rich, `thiserror`-derived error enums with source chains and path/OS
//! details. None of that may reach the UI directly (`docs/03_PROTOCOL_SPECIFICATION.md` §17:
//! "Error frames MUST avoid sensitive path details"). This module is the one boundary that
//! translates those internal errors into [`PublicError`]: a stable code, an i18n message key, a
//! recoverability classification, a corrective [`SuggestedAction`], and a fresh correlation ID
//! the UI can show next to a support request (`docs/07` §3.9's `Correlation: 8D2A…` example).

/// A stable, machine-readable error identifier.
///
/// One variant per `docs/03_PROTOCOL_SPECIFICATION.md` §17 wire error code, plus one variant per
/// [`otx_camera::CameraError`] code. [`ErrorCode::as_str`] returns the exact existing stable
/// string for each: the protocol variants reproduce their literal `ERR_*` wire names unchanged,
/// and the camera variants reproduce [`otx_camera::CameraError::code`]'s literal `CAMERA-*`
/// strings unchanged, so this enum never mints a third naming convention.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorCode {
    /// Invalid frame magic (`docs/03` §17 `ERR_BAD_MAGIC`).
    BadMagic,
    /// Corrupted fixed header (`docs/03` §17 `ERR_BAD_HEADER_CRC`).
    BadHeaderCrc,
    /// Corrupted frame bytes (`docs/03` §17 `ERR_BAD_FRAME_CRC`).
    BadFrameCrc,
    /// No compatible protocol version (`docs/03` §17 `ERR_UNSUPPORTED_VERSION`).
    UnsupportedVersion,
    /// Mandatory unknown frame type (`docs/03` §17 `ERR_UNSUPPORTED_FRAME`).
    UnsupportedFrame,
    /// Exceeds negotiated or hard cap (`docs/03` §17 `ERR_FRAME_TOO_LARGE`).
    FrameTooLarge,
    /// Wrong session identifier (`docs/03` §17 `ERR_SESSION_MISMATCH`).
    SessionMismatch,
    /// Sequence outside replay policy (`docs/03` §17 `ERR_REPLAY`).
    Replay,
    /// AEAD authentication failure (`docs/03` §17 `ERR_AUTH_FAILED`).
    AuthFailed,
    /// Handshake role tuple collision (`docs/03` §17 `ERR_NONCE_COLLISION`).
    NonceCollision,
    /// User rejected verification code (`docs/03` §17 `ERR_SAS_REJECTED`).
    SasRejected,
    /// Unsafe or inconsistent manifest (`docs/03` §17 `ERR_MANIFEST_INVALID`).
    ManifestInvalid,
    /// Insufficient destination storage (`docs/03` §17 `ERR_STORAGE_FULL`).
    StorageFull,
    /// Filesystem operation failed (`docs/03` §17 `ERR_STORAGE_IO`).
    StorageIo,
    /// Block could not be recovered (`docs/03` §17 `ERR_FEC_DECODE`).
    FecDecode,
    /// Final digest mismatch (`docs/03` §17 `ERR_DIGEST_MISMATCH`).
    DigestMismatch,
    /// Local cancellation (`docs/03` §17 `ERR_USER_CANCELLED`).
    UserCancelled,
    /// Session or operation timeout (`docs/03` §17 `ERR_TIMEOUT`).
    Timeout,
    /// Restart capability did not authenticate (`docs/03` §17 `ERR_RESUME_AUTH`).
    ResumeAuth,
    /// Journal, manifest, or file fingerprint is incompatible (`docs/03` §17 `ERR_RESUME_STATE`).
    ResumeState,
    /// Unexpected internal failure (`docs/03` §17 `ERR_INTERNAL`).
    Internal,
    /// No frame arrived before the deadline (`otx_camera::CameraError::Timeout`).
    CameraTimeout,
    /// The requested camera device is not present (`otx_camera::CameraError::DeviceNotFound`).
    CameraDeviceNotFound,
    /// No supported capture format could be negotiated
    /// (`otx_camera::CameraError::FormatNotSupported`).
    CameraFormatUnsupported,
    /// The camera device was disconnected while streaming
    /// (`otx_camera::CameraError::DeviceDisconnected`).
    CameraDisconnected,
    /// The operating system denied camera access (`otx_camera::CameraError::PermissionDenied`).
    CameraPermissionDenied,
    /// The camera is in use by another process or application (`otx_camera::CameraError::Busy`).
    CameraBusy,
    /// Enumerating camera devices failed (`otx_camera::CameraError::EnumerationFailed`).
    CameraEnumerationFailed,
    /// An underlying camera backend failure not covered by a more specific variant
    /// (`otx_camera::CameraError::BackendFailure`).
    CameraBackendFailure,
}

impl ErrorCode {
    /// The exact stable, machine-readable code string for this variant.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::BadMagic => "ERR_BAD_MAGIC",
            Self::BadHeaderCrc => "ERR_BAD_HEADER_CRC",
            Self::BadFrameCrc => "ERR_BAD_FRAME_CRC",
            Self::UnsupportedVersion => "ERR_UNSUPPORTED_VERSION",
            Self::UnsupportedFrame => "ERR_UNSUPPORTED_FRAME",
            Self::FrameTooLarge => "ERR_FRAME_TOO_LARGE",
            Self::SessionMismatch => "ERR_SESSION_MISMATCH",
            Self::Replay => "ERR_REPLAY",
            Self::AuthFailed => "ERR_AUTH_FAILED",
            Self::NonceCollision => "ERR_NONCE_COLLISION",
            Self::SasRejected => "ERR_SAS_REJECTED",
            Self::ManifestInvalid => "ERR_MANIFEST_INVALID",
            Self::StorageFull => "ERR_STORAGE_FULL",
            Self::StorageIo => "ERR_STORAGE_IO",
            Self::FecDecode => "ERR_FEC_DECODE",
            Self::DigestMismatch => "ERR_DIGEST_MISMATCH",
            Self::UserCancelled => "ERR_USER_CANCELLED",
            Self::Timeout => "ERR_TIMEOUT",
            Self::ResumeAuth => "ERR_RESUME_AUTH",
            Self::ResumeState => "ERR_RESUME_STATE",
            Self::Internal => "ERR_INTERNAL",
            Self::CameraTimeout => "CAMERA-TIMEOUT",
            Self::CameraDeviceNotFound => "CAMERA-NOT-FOUND",
            Self::CameraFormatUnsupported => "CAMERA-FORMAT-UNSUPPORTED",
            Self::CameraDisconnected => "CAMERA-DISCONNECTED",
            Self::CameraPermissionDenied => "CAMERA-PERMISSION-DENIED",
            Self::CameraBusy => "CAMERA-BUSY",
            Self::CameraEnumerationFailed => "CAMERA-ENUMERATION-FAILED",
            Self::CameraBackendFailure => "CAMERA-BACKEND-FAILURE",
        }
    }
}

impl std::fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// How the UI should classify a failure, distinguishing the three ways
/// `docs/07_UI_UX_SPECIFICATION.md` talks about failures continuing or ending a session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Recoverability {
    /// The system will retry or resume on its own without the user doing anything, the way
    /// `docs/07` §3.7's link-interruption overlay keeps transfer state and resumes automatically
    /// "after valid authenticated frames" once the link returns.
    Recoverable,
    /// The current operation is blocked until the user takes a specific corrective step (see
    /// [`SuggestedAction`]), matching `docs/07` §3.2's action-guidance texts (move closer, check
    /// the privacy shutter) and §3.9's "corrective action" requirement, but the session itself is
    /// not necessarily over.
    RequiresUserAction,
    /// The current operation or session cannot continue and is terminal, the way `docs/07` §3.9's
    /// full-screen error view (title, explanation, correlation ID) replaces the normal flow
    /// rather than overlaying it.
    Fatal,
}

/// The corrective-action vocabulary `docs/07_UI_UX_SPECIFICATION.md` §3.2's "Action guidance
/// examples" and §3.9's error-view example actually use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SuggestedAction {
    /// Free at least this many bytes of destination storage (`docs/07` §3.9: "Choose another
    /// destination or free at least 2.4 GiB.").
    FreeDiskSpace {
        /// The minimum number of additional free bytes needed, when known. `0` means the exact
        /// shortfall was not available at the error site; the UI should fall back to generic
        /// "free some space" guidance rather than displaying a bogus quantity.
        at_least_bytes: u64,
    },
    /// Check whether the camera's privacy shutter is closed (`docs/07` §3.2: "The camera image is
    /// too dark. Check the privacy shutter."; §3.7: "Check the camera privacy shutter.").
    CheckCameraPrivacyShutter,
    /// Move the two computers closer together or reduce glare on the peer's screen (`docs/07`
    /// §3.2: "Move the computers closer so the code fills more of the guide."; "Reduce glare on
    /// the other screen.").
    MoveCloserOrReduceGlare,
    /// Wait and retry; the condition is expected to clear on its own (`docs/07` §3.7: the link
    /// overlay keeps the transfer available while it waits for the link to return).
    RetryLater,
    /// Direct the user to diagnostics or a support bundle (`docs/07` §3.1: "link to camera
    /// diagnostics"; §4: "export support bundle").
    ContactSupport,
    /// No corrective action applies (for example, the user already caused this outcome
    /// intentionally).
    None,
}

/// The cross-cutting public-error-reporting contract (`docs/06_STATE_MACHINES_AND_DATA_MODEL.md`
/// §14): the only shape of error information that may cross the boundary into the UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublicError {
    /// The stable, machine-readable error code.
    pub code: ErrorCode,
    /// An i18n lookup key in `"domain.error_name"` form; the UI localizes this, never a raw Rust
    /// error message (`docs/06` §14: "The UI localizes `message_key`. It must not display raw
    /// Rust error chains in production.").
    pub message_key: &'static str,
    /// Whether the failure is self-recovering, needs a user action, or is terminal.
    pub recoverability: Recoverability,
    /// The corrective action the UI should surface to the user.
    pub action: SuggestedAction,
    /// A fresh, per-occurrence identifier for correlating this failure with logs or a support
    /// bundle (`docs/07` §3.9: `Correlation: 8D2A…`).
    pub correlation_id: uuid::Uuid,
}

impl From<&otx_camera::CameraError> for PublicError {
    fn from(error: &otx_camera::CameraError) -> Self {
        use otx_camera::CameraError;

        let (code, message_key, recoverability, action) = match error {
            CameraError::Timeout => (
                ErrorCode::CameraTimeout,
                "error.camera.timeout",
                Recoverability::Recoverable,
                SuggestedAction::CheckCameraPrivacyShutter,
            ),
            CameraError::DeviceNotFound(_) => (
                ErrorCode::CameraDeviceNotFound,
                "error.camera.device_not_found",
                Recoverability::RequiresUserAction,
                SuggestedAction::None,
            ),
            CameraError::FormatNotSupported => (
                ErrorCode::CameraFormatUnsupported,
                "error.camera.format_unsupported",
                Recoverability::Fatal,
                SuggestedAction::ContactSupport,
            ),
            CameraError::DeviceDisconnected => (
                ErrorCode::CameraDisconnected,
                "error.camera.disconnected",
                Recoverability::Recoverable,
                SuggestedAction::RetryLater,
            ),
            CameraError::PermissionDenied => (
                ErrorCode::CameraPermissionDenied,
                "error.camera.permission_denied",
                Recoverability::RequiresUserAction,
                SuggestedAction::None,
            ),
            CameraError::Busy => (
                ErrorCode::CameraBusy,
                "error.camera.busy",
                Recoverability::RequiresUserAction,
                SuggestedAction::ContactSupport,
            ),
            CameraError::EnumerationFailed(_) => (
                ErrorCode::CameraEnumerationFailed,
                "error.camera.enumeration_failed",
                Recoverability::Fatal,
                SuggestedAction::ContactSupport,
            ),
            CameraError::BackendFailure(_) => (
                ErrorCode::CameraBackendFailure,
                "error.camera.backend_failure",
                Recoverability::Fatal,
                SuggestedAction::ContactSupport,
            ),
        };

        Self {
            code,
            message_key,
            recoverability,
            action,
            correlation_id: uuid::Uuid::new_v4(),
        }
    }
}

impl From<&otx_storage::StorageError> for PublicError {
    fn from(error: &otx_storage::StorageError) -> Self {
        use otx_storage::StorageError;

        let (code, message_key, recoverability, action) = match error {
            StorageError::Io { .. } => (
                ErrorCode::StorageIo,
                "error.storage.io",
                Recoverability::Fatal,
                SuggestedAction::ContactSupport,
            ),
            StorageError::UnsafeName { .. } => (
                ErrorCode::ManifestInvalid,
                "error.storage.unsafe_name",
                Recoverability::Fatal,
                SuggestedAction::ContactSupport,
            ),
            StorageError::JournalTruncated => (
                ErrorCode::ResumeState,
                "error.storage.journal_truncated",
                Recoverability::Fatal,
                SuggestedAction::None,
            ),
            StorageError::JournalBadMagic => (
                ErrorCode::ResumeState,
                "error.storage.journal_bad_magic",
                Recoverability::Fatal,
                SuggestedAction::None,
            ),
            StorageError::JournalChecksumMismatch => (
                ErrorCode::ResumeState,
                "error.storage.journal_checksum_mismatch",
                Recoverability::Fatal,
                SuggestedAction::None,
            ),
            StorageError::JournalUnsupportedVersion { .. } => (
                ErrorCode::ResumeState,
                "error.storage.journal_unsupported_version",
                Recoverability::Fatal,
                SuggestedAction::None,
            ),
            StorageError::JournalDecode(_) => (
                ErrorCode::ResumeState,
                "error.storage.journal_decode_failed",
                Recoverability::Fatal,
                SuggestedAction::None,
            ),
            StorageError::JournalInvalid { .. } => (
                ErrorCode::ResumeState,
                "error.storage.journal_invalid",
                Recoverability::Fatal,
                SuggestedAction::None,
            ),
            StorageError::BlockOutOfBounds { .. } => (
                ErrorCode::ManifestInvalid,
                "error.storage.block_out_of_bounds",
                Recoverability::Fatal,
                SuggestedAction::ContactSupport,
            ),
            StorageError::InsufficientSpace => (
                ErrorCode::StorageFull,
                "error.storage.insufficient_space",
                Recoverability::Fatal,
                SuggestedAction::FreeDiskSpace { at_least_bytes: 0 },
            ),
            StorageError::DigestMismatch => (
                ErrorCode::DigestMismatch,
                "error.storage.digest_mismatch",
                Recoverability::Fatal,
                SuggestedAction::ContactSupport,
            ),
            StorageError::DestinationCollision { .. } => (
                ErrorCode::StorageIo,
                "error.storage.destination_collision",
                Recoverability::RequiresUserAction,
                SuggestedAction::None,
            ),
            StorageError::SecretStore(_) => (
                ErrorCode::ResumeAuth,
                "error.storage.secret_store_failed",
                Recoverability::Fatal,
                SuggestedAction::ContactSupport,
            ),
            StorageError::SecretNotFound => (
                ErrorCode::ResumeAuth,
                "error.storage.secret_not_found",
                Recoverability::Fatal,
                SuggestedAction::None,
            ),
        };

        Self {
            code,
            message_key,
            recoverability,
            action,
            correlation_id: uuid::Uuid::new_v4(),
        }
    }
}

impl From<&otx_transfer::TransferError> for PublicError {
    fn from(error: &otx_transfer::TransferError) -> Self {
        use otx_transfer::TransferError;

        match error {
            TransferError::Storage(storage_error) => Self::from(storage_error),
            TransferError::BlockLengthMismatch { .. } => Self {
                code: ErrorCode::BadFrameCrc,
                message_key: "error.transfer.block_length_mismatch",
                recoverability: Recoverability::Fatal,
                action: SuggestedAction::ContactSupport,
                correlation_id: uuid::Uuid::new_v4(),
            },
            TransferError::WrongState => Self {
                code: ErrorCode::Internal,
                message_key: "error.transfer.wrong_state",
                recoverability: Recoverability::Fatal,
                action: SuggestedAction::ContactSupport,
                correlation_id: uuid::Uuid::new_v4(),
            },
            TransferError::IncompleteAtFin => Self {
                code: ErrorCode::Internal,
                message_key: "error.transfer.incomplete_at_fin",
                recoverability: Recoverability::Fatal,
                action: SuggestedAction::ContactSupport,
                correlation_id: uuid::Uuid::new_v4(),
            },
        }
    }
}

impl From<&otx_fec::FecError> for PublicError {
    fn from(error: &otx_fec::FecError) -> Self {
        use otx_fec::FecError;

        let (code, message_key) = match error {
            FecError::InvalidConfig { .. } => (ErrorCode::Internal, "error.fec.invalid_config"),
            FecError::SymbolOutOfRange { .. } => {
                (ErrorCode::FecDecode, "error.fec.symbol_out_of_range")
            }
            FecError::SymbolLengthMismatch { .. } => {
                (ErrorCode::FecDecode, "error.fec.symbol_length_mismatch")
            }
            FecError::SymbolIdOutOfBounds(_) => {
                (ErrorCode::FecDecode, "error.fec.symbol_id_out_of_bounds")
            }
        };

        Self {
            code,
            message_key,
            recoverability: Recoverability::Fatal,
            action: SuggestedAction::ContactSupport,
            correlation_id: uuid::Uuid::new_v4(),
        }
    }
}

#[cfg(test)]
#[allow(
    clippy::indexing_slicing,
    clippy::expect_used,
    reason = "panicking on unexpected test input is correct test-failure behavior"
)]
mod tests {
    use super::{ErrorCode, PublicError, Recoverability, SuggestedAction};

    /// Mirrors `otx_camera`'s own `every_variant_has_a_distinct_stable_code` test style.
    #[test]
    fn every_variant_has_a_distinct_stable_code() {
        let variants = [
            ErrorCode::BadMagic,
            ErrorCode::BadHeaderCrc,
            ErrorCode::BadFrameCrc,
            ErrorCode::UnsupportedVersion,
            ErrorCode::UnsupportedFrame,
            ErrorCode::FrameTooLarge,
            ErrorCode::SessionMismatch,
            ErrorCode::Replay,
            ErrorCode::AuthFailed,
            ErrorCode::NonceCollision,
            ErrorCode::SasRejected,
            ErrorCode::ManifestInvalid,
            ErrorCode::StorageFull,
            ErrorCode::StorageIo,
            ErrorCode::FecDecode,
            ErrorCode::DigestMismatch,
            ErrorCode::UserCancelled,
            ErrorCode::Timeout,
            ErrorCode::ResumeAuth,
            ErrorCode::ResumeState,
            ErrorCode::Internal,
            ErrorCode::CameraTimeout,
            ErrorCode::CameraDeviceNotFound,
            ErrorCode::CameraFormatUnsupported,
            ErrorCode::CameraDisconnected,
            ErrorCode::CameraPermissionDenied,
            ErrorCode::CameraBusy,
            ErrorCode::CameraEnumerationFailed,
            ErrorCode::CameraBackendFailure,
        ];

        let codes: Vec<&'static str> = variants.iter().copied().map(ErrorCode::as_str).collect();
        assert!(
            codes.iter().all(|code| !code.is_empty()),
            "expected every ErrorCode variant to have a non-empty code"
        );

        let mut deduped = codes.clone();
        deduped.sort_unstable();
        deduped.dedup();
        assert_eq!(
            codes.len(),
            deduped.len(),
            "expected every ErrorCode variant to have a unique code"
        );
    }

    #[test]
    fn camera_variant_codes_match_the_existing_camera_error_stable_strings() {
        assert_eq!(ErrorCode::CameraTimeout.as_str(), "CAMERA-TIMEOUT");
        assert_eq!(ErrorCode::CameraDeviceNotFound.as_str(), "CAMERA-NOT-FOUND");
        assert_eq!(
            ErrorCode::CameraFormatUnsupported.as_str(),
            "CAMERA-FORMAT-UNSUPPORTED"
        );
        assert_eq!(
            ErrorCode::CameraDisconnected.as_str(),
            "CAMERA-DISCONNECTED"
        );
        assert_eq!(
            ErrorCode::CameraPermissionDenied.as_str(),
            "CAMERA-PERMISSION-DENIED"
        );
        assert_eq!(ErrorCode::CameraBusy.as_str(), "CAMERA-BUSY");
        assert_eq!(
            ErrorCode::CameraEnumerationFailed.as_str(),
            "CAMERA-ENUMERATION-FAILED"
        );
        assert_eq!(
            ErrorCode::CameraBackendFailure.as_str(),
            "CAMERA-BACKEND-FAILURE"
        );
    }

    #[test]
    fn display_delegates_to_as_str() {
        assert_eq!(ErrorCode::BadMagic.to_string(), "ERR_BAD_MAGIC");
        assert_eq!(ErrorCode::ResumeState.to_string(), "ERR_RESUME_STATE");
    }

    #[test]
    fn camera_timeout_converts_to_a_recoverable_public_error() {
        let source = otx_camera::CameraError::Timeout;
        let public: PublicError = (&source).into();
        assert_eq!(public.code, ErrorCode::CameraTimeout);
        assert_eq!(public.recoverability, Recoverability::Recoverable);
        assert_eq!(public.action, SuggestedAction::CheckCameraPrivacyShutter);
        assert_eq!(public.message_key, "error.camera.timeout");
    }

    #[test]
    fn camera_device_disconnected_suggests_retry() {
        let source = otx_camera::CameraError::DeviceDisconnected;
        let public: PublicError = (&source).into();
        assert_eq!(public.code, ErrorCode::CameraDisconnected);
        assert_eq!(public.recoverability, Recoverability::Recoverable);
        assert_eq!(public.action, SuggestedAction::RetryLater);
    }

    #[test]
    fn camera_busy_is_not_treated_as_self_recovering() {
        let source = otx_camera::CameraError::Busy;
        let public: PublicError = (&source).into();
        assert_eq!(public.code, ErrorCode::CameraBusy);
        assert_eq!(public.recoverability, Recoverability::RequiresUserAction);
        assert_eq!(public.message_key, "error.camera.busy");
    }

    #[test]
    fn storage_insufficient_space_maps_to_storage_full_with_free_disk_space_action() {
        let source = otx_storage::StorageError::InsufficientSpace;
        let public: PublicError = (&source).into();
        assert_eq!(public.code, ErrorCode::StorageFull);
        assert_eq!(public.recoverability, Recoverability::Fatal);
        assert_eq!(
            public.action,
            SuggestedAction::FreeDiskSpace { at_least_bytes: 0 }
        );
        assert_eq!(public.message_key, "error.storage.insufficient_space");
    }

    #[test]
    fn storage_digest_mismatch_maps_to_digest_mismatch_code() {
        let source = otx_storage::StorageError::DigestMismatch;
        let public: PublicError = (&source).into();
        assert_eq!(public.code, ErrorCode::DigestMismatch);
        assert_eq!(public.recoverability, Recoverability::Fatal);
    }

    #[test]
    fn transfer_storage_variant_delegates_to_the_inner_storage_conversion() {
        let source =
            otx_transfer::TransferError::Storage(otx_storage::StorageError::SecretNotFound);
        let public: PublicError = (&source).into();
        assert_eq!(public.code, ErrorCode::ResumeAuth);
        assert_eq!(public.message_key, "error.storage.secret_not_found");
    }

    #[test]
    fn transfer_incomplete_at_fin_maps_to_internal() {
        let source = otx_transfer::TransferError::IncompleteAtFin;
        let public: PublicError = (&source).into();
        assert_eq!(public.code, ErrorCode::Internal);
        assert_eq!(public.recoverability, Recoverability::Fatal);
    }

    #[test]
    fn fec_symbol_out_of_range_maps_to_fec_decode() {
        let source = otx_fec::FecError::SymbolOutOfRange {
            esi: 5,
            source_symbols: 3,
        };
        let public: PublicError = (&source).into();
        assert_eq!(public.code, ErrorCode::FecDecode);
        assert_eq!(public.message_key, "error.fec.symbol_out_of_range");
    }

    #[test]
    fn fec_invalid_config_maps_to_internal() {
        let source = otx_fec::FecError::InvalidConfig {
            reason: "bad symbol size",
        };
        let public: PublicError = (&source).into();
        assert_eq!(public.code, ErrorCode::Internal);
        assert_eq!(public.message_key, "error.fec.invalid_config");
    }

    #[test]
    fn correlation_id_is_randomized_across_conversions_of_the_same_logical_error() {
        let first: PublicError = (&otx_camera::CameraError::Timeout).into();
        let second: PublicError = (&otx_camera::CameraError::Timeout).into();
        assert_ne!(
            first.correlation_id, second.correlation_id,
            "expected each conversion to mint a fresh correlation id"
        );
    }
}
