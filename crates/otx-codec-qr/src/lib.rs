#![forbid(unsafe_code)]

//! Standard QR adapter around the approved ZXing-C++ Rust wrapper
//! (`docs/02_SYSTEM_ARCHITECTURE.md` §2.6, `docs/04_CAMERA_AND_OPTICAL_PIPELINE.md` §8-9,
//! `docs/19_PAYLOAD_SCHEMAS.md` §2.2).
//!
//! No camera or Tauri integration here (`docs/08_IMPLEMENTATION_GOALS.md` Goal 2): this crate only
//! renders and decodes QR symbols from in-memory image buffers, verifiable without hardware via
//! [`QrCodec::self_test`], which encodes a profile's maximum payload and decodes it straight back.
//!
//! Local verification status: `cargo check`/`cargo clippy` pass cleanly against the real
//! `zxing-cpp` bindings (the bundled native ZXing-C++ core does compile here). Actually *running*
//! the tests in this development sandbox fails at the final native link step, because this
//! sandbox has no MSVC linker (the project's pinned toolchain) and the GNU/llvm-mingw
//! cross-toolchain substitute used elsewhere in this session links the ZXing-C++ core's `libc++`
//! symbols inconsistently across attempted GCC/Clang combinations. This is a link-time toolchain
//! mismatch in this sandbox's substitute toolchain, not a defect in this module; it is expected to
//! build and run normally under the pinned MSVC toolchain in CI.

use otx_codec::{
    CodecCapabilities, CodecError, CodecId, CodecProfile, DecodeHints, DecodedSymbol, ImageView,
    OpticalCodec, PointF, RenderedSymbol, SelfTestReport,
};

/// Conservative profile: lower density, more error-correction headroom
/// (`docs/19` §2.2 `QR_SAFE`).
pub const QR_SAFE: CodecProfile = CodecProfile {
    profile_id: 0x0101,
    max_frame_bytes: 200,
    quiet_zone_modules: 4,
    minimum_hold_ms: 200,
    maximum_target_fps: 5,
};

/// Calibrated default profile (`docs/19` §2.2 `QR_BALANCED`).
pub const QR_BALANCED: CodecProfile = CodecProfile {
    profile_id: 0x0102,
    max_frame_bytes: 400,
    quiet_zone_modules: 4,
    minimum_hold_ms: 120,
    maximum_target_fps: 8,
};

/// High-density profile; only enabled once [`QrCodec::self_test`] passes for it
/// (`docs/19` §2.2 `QR_DENSE`, `docs/04` §9.1).
pub const QR_DENSE: CodecProfile = CodecProfile {
    profile_id: 0x0103,
    max_frame_bytes: 700,
    quiet_zone_modules: 4,
    minimum_hold_ms: 100,
    maximum_target_fps: 10,
};

/// The standard QR optical codec, backed by the bundled ZXing-C++ core.
#[derive(Debug, Clone, Copy, Default)]
pub struct QrCodec;

impl QrCodec {
    /// Creates a new standard QR codec instance.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl OpticalCodec for QrCodec {
    fn codec_id(&self) -> CodecId {
        CodecId("CODEC_QR".to_owned())
    }

    fn capabilities(&self) -> CodecCapabilities {
        CodecCapabilities {
            profiles: vec![QR_SAFE, QR_BALANCED, QR_DENSE],
        }
    }

    fn encode_symbol(
        &self,
        payload: &[u8],
        profile: &CodecProfile,
    ) -> Result<RenderedSymbol, CodecError> {
        if payload.len() > usize::from(profile.max_frame_bytes) {
            return Err(CodecError::PayloadTooLarge {
                actual: payload.len(),
                maximum: profile.max_frame_bytes,
            });
        }

        let barcode = zxingcpp::create(zxingcpp::BarcodeFormat::QRCode)
            .from_slice(payload)
            .map_err(|err| CodecError::EncodeFailed(err.to_string()))?;
        let image = barcode
            .to_image_with(&zxingcpp::write().scale(1).add_quiet_zones(true))
            .map_err(|err| CodecError::EncodeFailed(err.to_string()))?;

        let width =
            u32::try_from(image.width()).map_err(|_| encode_failed("negative image width"))?;
        let height =
            u32::try_from(image.height()).map_err(|_| encode_failed("negative image height"))?;
        if width == 0 || height != width {
            return Err(encode_failed_owned(format!(
                "expected a square module matrix, got {width}x{height}"
            )));
        }
        let dimension = u16::try_from(width).map_err(|_| encode_failed("matrix too large"))?;

        Ok(RenderedSymbol::ModuleMatrix {
            dimension,
            quiet_zone_modules: profile.quiet_zone_modules,
            bits_lsb0: pack_bits(&image.data()),
        })
    }

    fn decode_frame(
        &self,
        image: ImageView<'_>,
        hints: &DecodeHints,
    ) -> Result<Vec<DecodedSymbol>, CodecError> {
        if image.width == 0 || image.height == 0 {
            return Err(CodecError::InvalidImageDimensions {
                width: image.width,
                height: image.height,
            });
        }
        let packed = compact_rows(image.pixels, image.width, image.height, image.stride).ok_or(
            CodecError::InvalidImageDimensions {
                width: image.width,
                height: image.height,
            },
        )?;

        let view = zxingcpp::ImageView::from_slice(
            &packed,
            image.width,
            image.height,
            zxingcpp::ImageFormat::Lum,
        )
        .map_err(|err| CodecError::DecodeFailed(err.to_string()))?;

        let max_symbols = i32::try_from(hints.max_symbols).unwrap_or(i32::MAX);
        let results = zxingcpp::read()
            .formats([zxingcpp::BarcodeFormat::QRCode])
            .try_harder(hints.try_harder)
            .max_number_of_symbols(max_symbols)
            .from(view)
            .map_err(|err| CodecError::DecodeFailed(err.to_string()))?;

        Ok(results
            .into_iter()
            .take(hints.max_symbols)
            .map(|barcode| {
                let position = barcode.position();
                DecodedSymbol {
                    bytes: barcode.bytes(),
                    corners: [
                        point(position.top_left),
                        point(position.top_right),
                        point(position.bottom_right),
                        point(position.bottom_left),
                    ],
                }
            })
            .collect())
    }

    fn self_test(&self, profile: &CodecProfile) -> Result<SelfTestReport, CodecError> {
        let payload = vec![0xA5u8; usize::from(profile.max_frame_bytes)];
        let symbol = self.encode_symbol(&payload, profile)?;
        let RenderedSymbol::ModuleMatrix {
            dimension,
            bits_lsb0,
            ..
        } = &symbol
        else {
            return Ok(SelfTestReport {
                profile_id: profile.profile_id,
                round_trip_ok: false,
            });
        };

        let side = u32::from(*dimension);
        let pixels = unpack_bits(bits_lsb0, side);
        let image = ImageView {
            width: side,
            height: side,
            stride: side,
            pixels: &pixels,
        };
        let decoded = self.decode_frame(
            image,
            &DecodeHints {
                try_harder: true,
                max_symbols: 1,
            },
        )?;
        let round_trip_ok = decoded
            .first()
            .is_some_and(|symbol| symbol.bytes == payload);

        Ok(SelfTestReport {
            profile_id: profile.profile_id,
            round_trip_ok,
        })
    }
}

const fn point(p: zxingcpp::PointI) -> PointF {
    // Corner coordinates are small pixel offsets; converting to f32 loses no meaningful precision.
    #[allow(
        clippy::cast_precision_loss,
        reason = "pixel coordinates fit exactly in f32's range"
    )]
    PointF {
        x: p.x as f32,
        y: p.y as f32,
    }
}

fn encode_failed(message: &'static str) -> CodecError {
    CodecError::EncodeFailed(message.to_owned())
}

const fn encode_failed_owned(message: String) -> CodecError {
    CodecError::EncodeFailed(message)
}

/// Packs a tightly-packed one-byte-per-pixel grayscale buffer (as returned by `Image::data()` for
/// a `Lum`-format image with no row padding) into row-major, LSB0 module bits. A pixel below the
/// midpoint is treated as a dark module.
fn pack_bits(pixels: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8; pixels.len().div_ceil(8)];
    for (i, &pixel) in pixels.iter().enumerate() {
        if pixel < 128
            && let Some(byte) = out.get_mut(i / 8)
        {
            *byte |= 1 << (i % 8);
        }
    }
    out
}

/// Inverse of [`pack_bits`] for a `dimension`x`dimension` matrix, producing a tightly-packed
/// grayscale buffer (dark module -> `0`, light module -> `255`).
fn unpack_bits(bits: &[u8], dimension: u32) -> Vec<u8> {
    let total = usize::try_from(dimension.saturating_mul(dimension)).unwrap_or(0);
    (0..total)
        .map(|i| {
            let is_dark = bits
                .get(i / 8)
                .is_some_and(|byte| byte & (1 << (i % 8)) != 0);
            if is_dark { 0u8 } else { 255u8 }
        })
        .collect()
}

/// Copies `pixels` (`height` rows of `stride` bytes each, one channel per pixel) into a
/// tightly-packed `width`x`height` buffer with no row padding, as ZXing-C++'s `ImageView::from_slice`
/// requires.
fn compact_rows(pixels: &[u8], width: u32, height: u32, stride: u32) -> Option<Vec<u8>> {
    if stride == width {
        return Some(pixels.to_vec());
    }
    let width = usize::try_from(width).ok()?;
    let height = usize::try_from(height).ok()?;
    let stride = usize::try_from(stride).ok()?;
    let mut out = Vec::with_capacity(width.checked_mul(height)?);
    for row in 0..height {
        let start = row.checked_mul(stride)?;
        let row_pixels = pixels.get(start..start.checked_add(width)?)?;
        out.extend_from_slice(row_pixels);
    }
    Some(out)
}

#[cfg(test)]
#[allow(
    clippy::expect_used,
    reason = "panicking on an unexpected result is the correct test-failure behavior"
)]
mod tests {
    use super::{QR_BALANCED, QR_DENSE, QR_SAFE, QrCodec};
    use otx_codec::{DecodeHints, OpticalCodec, RenderedSymbol};

    /// Goal 2 exit gate: "QR self-test verifies every configured maximum payload can be encoded
    /// and decoded from a pristine image", exercised without any camera or display hardware.
    #[test]
    fn every_profile_self_test_round_trips_its_maximum_payload() {
        let codec = QrCodec::new();
        for profile in [&QR_SAFE, &QR_BALANCED, &QR_DENSE] {
            let report = codec
                .self_test(profile)
                .expect("self-test runs without error");
            assert!(
                report.round_trip_ok,
                "profile {:#06x} failed its self-test",
                profile.profile_id
            );
        }
    }

    #[test]
    fn encode_then_decode_round_trips_arbitrary_binary_bytes()
    -> Result<(), Box<dyn std::error::Error>> {
        let codec = QrCodec::new();
        // Includes NUL and non-UTF-8-valid bytes: docs/04 §8 requires raw bytes, never an
        // implicit text transformation that would corrupt arbitrary binary payloads.
        let payload: Vec<u8> = vec![0x00, 0xFF, 0x80, 0x01, 0xC3, 0x28, b'h', b'i'];

        let symbol = codec.encode_symbol(&payload, &QR_BALANCED)?;
        let RenderedSymbol::ModuleMatrix {
            dimension,
            bits_lsb0,
            ..
        } = symbol
        else {
            return Err("expected a module matrix".into());
        };

        let side = u32::from(dimension);
        let pixels = super::unpack_bits(&bits_lsb0, side);
        let image = otx_codec::ImageView {
            width: side,
            height: side,
            stride: side,
            pixels: &pixels,
        };
        let decoded = codec.decode_frame(
            image,
            &DecodeHints {
                try_harder: true,
                max_symbols: 1,
            },
        )?;

        assert_eq!(decoded.len(), 1);
        assert_eq!(decoded.first().map(|symbol| &symbol.bytes), Some(&payload));
        Ok(())
    }

    #[test]
    fn rejects_payload_larger_than_the_profile_maximum() {
        let codec = QrCodec::new();
        let payload = vec![0u8; usize::from(QR_SAFE.max_frame_bytes) + 1];
        let result = codec.encode_symbol(&payload, &QR_SAFE);
        assert!(matches!(
            result,
            Err(otx_codec::CodecError::PayloadTooLarge { .. })
        ));
    }

    #[test]
    fn decode_of_a_blank_image_finds_no_symbol() {
        let codec = QrCodec::new();
        let pixels = vec![255u8; 64 * 64];
        let image = otx_codec::ImageView {
            width: 64,
            height: 64,
            stride: 64,
            pixels: &pixels,
        };
        let decoded = codec
            .decode_frame(
                image,
                &DecodeHints {
                    try_harder: false,
                    max_symbols: 4,
                },
            )
            .expect("decoding a blank image is not itself an error");
        assert!(decoded.is_empty());
    }

    #[test]
    fn decode_rejects_zero_sized_image() {
        let codec = QrCodec::new();
        let pixels: Vec<u8> = Vec::new();
        let image = otx_codec::ImageView {
            width: 0,
            height: 0,
            stride: 0,
            pixels: &pixels,
        };
        let result = codec.decode_frame(
            image,
            &DecodeHints {
                try_harder: false,
                max_symbols: 1,
            },
        );
        assert!(matches!(
            result,
            Err(otx_codec::CodecError::InvalidImageDimensions { .. })
        ));
    }

    #[test]
    fn pack_and_unpack_bits_round_trip() {
        let pixels: Vec<u8> = (0..64)
            .map(|i| if i % 3 == 0 { 0u8 } else { 255u8 })
            .collect();
        let packed = super::pack_bits(&pixels);
        let unpacked = super::unpack_bits(&packed, 8);
        assert_eq!(unpacked, pixels);
    }
}
