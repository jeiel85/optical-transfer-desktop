#![forbid(unsafe_code)]

//! Codec-independent optical symbol contracts (`docs/02_SYSTEM_ARCHITECTURE.md` §2.5,
//! `docs/15_API_CONTRACTS.md` §4).

/// Identifier for a negotiated optical codec.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CodecId(pub String);

/// A reviewed, static optical rendering profile (`docs/04_CAMERA_AND_OPTICAL_PIPELINE.md` §9.1).
///
/// Profiles come from a code-reviewed table, never from arbitrary settings proposed by an
/// untrusted peer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodecProfile {
    /// Numeric identifier negotiated between endpoints for this profile.
    pub profile_id: u16,
    /// Maximum payload size in bytes for a single frame under this profile.
    pub max_frame_bytes: u16,
    /// Width of the quiet zone border, in codec modules.
    pub quiet_zone_modules: u8,
    /// Minimum time a frame must be held on screen, in milliseconds.
    pub minimum_hold_ms: u16,
    /// Maximum target frames-per-second for this profile.
    pub maximum_target_fps: u16,
}

/// What a codec implementation supports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodecCapabilities {
    /// Profiles this codec instance can render and decode.
    pub profiles: Vec<CodecProfile>,
}

/// A rendered optical symbol, transport-neutral (`docs/02` §2.5).
///
/// [`RenderedSymbol::ModuleMatrix`] is a bit-packed module grid the UI can render at an exact
/// integer pixel scale without browser interpolation (`docs/04` §9.2). A future non-matrix codec
/// may return [`RenderedSymbol::MonochromeRaster`] instead.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RenderedSymbol {
    /// A square module grid, row-major, least-significant-bit-first within each byte.
    ModuleMatrix {
        /// Side length of the matrix in modules, including the quiet zone.
        dimension: u16,
        /// Quiet zone width already included in `dimension`, in modules.
        quiet_zone_modules: u8,
        /// Row-major, bit-packed module bits (`1` = dark module).
        bits_lsb0: Vec<u8>,
    },
    /// A bounded monochrome pixel buffer for a non-matrix codec.
    MonochromeRaster {
        /// Width in pixels.
        width: u16,
        /// Height in pixels.
        height: u16,
        /// Bytes per row, which may exceed `width` for alignment.
        stride: u16,
        /// Row-major pixel bytes, one byte per pixel (0 = black, 255 = white).
        pixels: Vec<u8>,
    },
}

/// A borrowed grayscale image to decode, row-major with an explicit stride
/// (`docs/04` §7.1: prefer a luminance plane over a full RGB allocation).
#[derive(Debug, Clone, Copy)]
pub struct ImageView<'a> {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Bytes per row, which may exceed `width` for alignment.
    pub stride: u32,
    /// Row-major, one-byte-per-pixel grayscale samples.
    pub pixels: &'a [u8],
}

/// Decode hints (`docs/04` §8: "enable harder search only in calibration or degraded mode").
#[derive(Debug, Clone, Copy)]
pub struct DecodeHints {
    /// Whether to enable a more exhaustive (slower) search.
    pub try_harder: bool,
    /// Upper bound on symbols returned from one image (`docs/04` §8: "cap the number of symbols
    /// accepted per image").
    pub max_symbols: usize,
}

/// A 2D point in image pixel coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PointF {
    /// Horizontal coordinate.
    pub x: f32,
    /// Vertical coordinate.
    pub y: f32,
}

/// A decoded optical symbol with its detected geometry (`docs/02` §2.5).
#[derive(Debug, Clone, PartialEq)]
pub struct DecodedSymbol {
    /// Raw decoded bytes, never implicitly converted through a text encoding
    /// (`docs/04` §8: "return raw bytes, not implicitly converted text").
    pub bytes: Vec<u8>,
    /// The four detected corner points, in the order the codec reports them.
    pub corners: [PointF; 4],
}

/// Outcome of a codec self-test (`docs/04` §9.1: "attempt to encode the profile's maximum frame
/// size... A profile failing its self-test is disabled").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SelfTestReport {
    /// The profile that was tested.
    pub profile_id: u16,
    /// Whether encoding the profile's maximum payload and decoding it back reproduced the exact
    /// original bytes.
    pub round_trip_ok: bool,
}

/// Errors from an [`OpticalCodec`] operation.
#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum CodecError {
    /// The payload exceeds the profile's `max_frame_bytes`.
    #[error("payload of {actual} bytes exceeds the profile maximum of {maximum}")]
    PayloadTooLarge {
        /// The payload length that was rejected.
        actual: usize,
        /// The profile's declared maximum.
        maximum: u16,
    },
    /// The requested profile ID is not one this codec instance supports.
    #[error("profile {0} is not supported by this codec")]
    UnsupportedProfile(u16),
    /// The underlying codec failed to render a symbol.
    #[error("encoding failed: {0}")]
    EncodeFailed(String),
    /// The underlying codec failed to decode an image, or found no symbol.
    #[error("decoding failed: {0}")]
    DecodeFailed(String),
    /// The image dimensions were zero, mismatched with the pixel buffer length, or otherwise
    /// invalid.
    #[error("invalid image dimensions: {width}x{height}")]
    InvalidImageDimensions {
        /// The rejected width.
        width: u32,
        /// The rejected height.
        height: u32,
    },
}

/// The optical codec contract (`docs/02` §2.5, `docs/15` §4).
pub trait OpticalCodec: Send + Sync {
    /// This codec's identifier.
    fn codec_id(&self) -> CodecId;
    /// The profiles this instance supports.
    fn capabilities(&self) -> CodecCapabilities;

    /// Renders `payload` under `profile`.
    ///
    /// # Errors
    /// Returns [`CodecError::PayloadTooLarge`] or [`CodecError::UnsupportedProfile`] before
    /// attempting to encode, or [`CodecError::EncodeFailed`] if the underlying codec rejects the
    /// bytes.
    fn encode_symbol(
        &self,
        payload: &[u8],
        profile: &CodecProfile,
    ) -> Result<RenderedSymbol, CodecError>;

    /// Decodes zero or more symbols from `image`.
    ///
    /// # Errors
    /// Returns [`CodecError::InvalidImageDimensions`] or [`CodecError::DecodeFailed`].
    fn decode_frame(
        &self,
        image: ImageView<'_>,
        hints: &DecodeHints,
    ) -> Result<Vec<DecodedSymbol>, CodecError>;

    /// Encodes `profile`'s maximum payload and decodes it back, confirming an exact round trip
    /// (`docs/04` §9.1).
    ///
    /// # Errors
    /// Returns the first [`CodecError`] encountered while encoding or decoding.
    fn self_test(&self, profile: &CodecProfile) -> Result<SelfTestReport, CodecError>;
}
