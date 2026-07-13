#![forbid(unsafe_code)]

//! Standard QR optical codec adapter.

use std::fmt;

/// Errors returned by the QR optical codec.
#[derive(Debug, thiserror::Error)]
pub enum QrCodecError {
    #[error("Frame too large: {0} bytes (max {1})")]
    FrameTooLarge(usize, usize),
    #[error("QR generation failed: {0}")]
    GenerationError(String),
    #[error("QR scanning failed: {0}")]
    ScanError(String),
    #[error("Invalid image format or size")]
    InvalidImage,
    #[error("Protocol logic error: {0}")]
    Protocol(#[from] otx_protocol::ProtocolError),
}

/// QR Code Error Correction levels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QrEccLevel {
    Low,
    Medium,
    Quarter,
    High,
}

impl fmt::Display for QrEccLevel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Low => write!(f, "L"),
            Self::Medium => write!(f, "M"),
            Self::Quarter => write!(f, "Q"),
            Self::High => write!(f, "H"),
        }
    }
}

impl From<QrEccLevel> for qrcodegen::QrCodeEcc {
    fn from(level: QrEccLevel) -> Self {
        match level {
            QrEccLevel::Low => qrcodegen::QrCodeEcc::Low,
            QrEccLevel::Medium => qrcodegen::QrCodeEcc::Medium,
            QrEccLevel::Quarter => qrcodegen::QrCodeEcc::Quartile,
            QrEccLevel::High => qrcodegen::QrCodeEcc::High,
        }
    }
}

/// Helper to draw fiducial target marks at the four corners of the image.
fn draw_fiducials(img: &mut image::RgbImage, size: u32) {
    let marker_size = 5;
    if size < (marker_size * 2) as u32 {
        return;
    }
    let red = image::Rgb([255, 0, 0]);
    // Top-left corner
    for y in 0..marker_size {
        for x in 0..marker_size {
            img.put_pixel(x, y, red);
        }
    }
    // Top-right corner
    for y in 0..marker_size {
        for x in (size - marker_size)..size {
            img.put_pixel(x, y, red);
        }
    }
    // Bottom-left corner
    for y in (size - marker_size)..size {
        for x in 0..marker_size {
            img.put_pixel(x, y, red);
        }
    }
    // Bottom-right corner
    for y in (size - marker_size)..size {
        for x in (size - marker_size)..size {
            img.put_pixel(x, y, red);
        }
    }
}

/// Encodes binary frame data into a standardized QR Code RGB image with fiducial corner markings.
pub fn encode_frame_to_qr(
    frame_bytes: &[u8],
    ecc: QrEccLevel,
    scale: u32,
) -> Result<image::RgbImage, QrCodecError> {
    if frame_bytes.len() > otx_protocol::HARD_MAX_FRAME_BYTES {
        return Err(QrCodecError::FrameTooLarge(
            frame_bytes.len(),
            otx_protocol::HARD_MAX_FRAME_BYTES,
        ));
    }

    let scale = std::cmp::max(scale, 1);

    // Generate QR code structure
    let qr = qrcodegen::QrCode::encode_binary(frame_bytes, ecc.into())
        .map_err(|e| QrCodecError::GenerationError(format!("{:?}", e)))?;

    let qr_size = qr.size();
    let border = 4; // Standard quiet zone
    let img_size = (qr_size + border * 2) as u32 * scale;

    // Draw the image background as white
    let mut img = image::ImageBuffer::from_pixel(img_size, img_size, image::Rgb([255u8, 255u8, 255u8]));

    for y in 0..qr_size {
        for x in 0..qr_size {
            if qr.get_module(x, y) {
                let start_x = (x + border) as u32 * scale;
                let start_y = (y + border) as u32 * scale;
                for dy in 0..scale {
                    for dx in 0..scale {
                        img.put_pixel(start_x + dx, start_y + dy, image::Rgb([0, 0, 0]));
                    }
                }
            }
        }
    }

    // Apply alignment/corner fiducial overlay marks
    draw_fiducials(&mut img, img_size);

    Ok(img)
}

/// Scans a QR Code RGB image and recovers the original binary frame data.
pub fn decode_qr_to_frame(img: &image::RgbImage) -> Result<Vec<u8>, QrCodecError> {
    let width = img.width();
    let height = img.height();
    if width == 0 || height == 0 {
        return Err(QrCodecError::InvalidImage);
    }

    let mut luma_pixels = vec![0u8; (width * height) as usize];
    for y in 0..height {
        for x in 0..width {
            let p = img.get_pixel(x, y);
            // Convert to grayscale
            let luma = (0.299 * p.0[0] as f32 + 0.587 * p.0[1] as f32 + 0.114 * p.0[2] as f32) as u8;
            luma_pixels[(y * width + x) as usize] = luma;
        }
    }

    let mut prepared = rqrr::PreparedImage::prepare_from_greyscale(
        width as usize,
        height as usize,
        |x, y| luma_pixels[y * width as usize + x],
    );

    let grids = prepared.detect_grids();
    if grids.is_empty() {
        return Err(QrCodecError::ScanError("No QR grids detected".to_string()));
    }

    let mut last_err = "QR decoding failed".to_string();
    for grid in grids {
        let mut content = Vec::new();
        match grid.decode_to(&mut content) {
            Ok(_) => return Ok(content),
            Err(e) => last_err = format!("{:?}", e),
        }
    }

    Err(QrCodecError::ScanError(last_err))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_qr_encode_decode_roundtrip() {
        let original_data = b"OTX/1 QR Code test payload with some length. 1234567890!@#$%^&*()_+";
        
        // Encode
        let img = encode_frame_to_qr(original_data, QrEccLevel::Medium, 4).unwrap();
        assert!(img.width() > 0);
        assert_eq!(img.width(), img.height());

        // Decode
        let decoded = decode_qr_to_frame(&img).unwrap();
        assert_eq!(decoded, original_data);
    }
}
