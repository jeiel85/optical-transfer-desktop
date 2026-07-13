#![forbid(unsafe_code)]

//! OTX/1 binary protocol types.

use ciborium::value::Value;
use std::convert::TryFrom;

/// Protocol magic bytes.
pub const OTX_MAGIC: [u8; 4] = *b"OTX1";
/// OTX/1 fixed header length in bytes.
pub const FIXED_HEADER_LEN: usize = 48;
/// Maximum implementation hard cap before codec-specific negotiation.
pub const HARD_MAX_FRAME_BYTES: usize = 4096;

/// A frame sequence number. Sequence zero is reserved for pre-key HELLO traffic.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FrameSequence(pub u32);

/// Strong session identifier type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SessionId(pub [u8; 16]);

/// OTX/1 frame type values.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameType {
    Hello = 0x01,
    HelloAck = 0x02,
    KeyConfirm = 0x03,
    Calibrate = 0x04,
    Keepalive = 0x05,
    CapsUpdate = 0x06,
    BatchOffer = 0x10,
    BatchAccept = 0x11,
    Manifest = 0x12,
    Data = 0x20,
    Repair = 0x21,
    Ack = 0x22,
    Flow = 0x23,
    Fin = 0x30,
    FinAck = 0x31,
    Cancel = 0x32,
    Error = 0x33,
    ResumeOffer = 0x34,
    ResumeAccept = 0x35,
}

impl TryFrom<u8> for FrameType {
    type Error = u8;
    fn try_from(value: u8) -> Result<Self, u8> {
        match value {
            0x01 => Ok(Self::Hello),
            0x02 => Ok(Self::HelloAck),
            0x03 => Ok(Self::KeyConfirm),
            0x04 => Ok(Self::Calibrate),
            0x05 => Ok(Self::Keepalive),
            0x06 => Ok(Self::CapsUpdate),
            0x10 => Ok(Self::BatchOffer),
            0x11 => Ok(Self::BatchAccept),
            0x12 => Ok(Self::Manifest),
            0x20 => Ok(Self::Data),
            0x21 => Ok(Self::Repair),
            0x22 => Ok(Self::Ack),
            0x23 => Ok(Self::Flow),
            0x30 => Ok(Self::Fin),
            0x31 => Ok(Self::FinAck),
            0x32 => Ok(Self::Cancel),
            0x33 => Ok(Self::Error),
            0x34 => Ok(Self::ResumeOffer),
            0x35 => Ok(Self::ResumeAccept),
            _ => Err(value),
        }
    }
}

/// Bit flags for the OTX/1 frame header.
pub mod flags {
    pub const ENCRYPTED: u8 = 0x01;
    pub const COMPRESSED: u8 = 0x02;
    pub const FEC: u8 = 0x04;
    pub const FINAL: u8 = 0x08;
    pub const RETRANSMIT: u8 = 0x10;
    pub const OPTIONAL: u8 = 0x20;
    pub const PRIORITY: u8 = 0x40;
}

/// Error codes returned by parser and protocol layers.
#[derive(Debug, thiserror::Error, Clone, Copy, PartialEq, Eq)]
pub enum ProtocolError {
    #[error("Invalid frame magic")]
    BadMagic,
    #[error("Corrupted fixed header")]
    BadHeaderCrc,
    #[error("Corrupted frame bytes")]
    BadFrameCrc,
    #[error("No compatible protocol version")]
    UnsupportedVersion,
    #[error("Mandatory unknown frame type")]
    UnsupportedFrame,
    #[error("Exceeds negotiated or hard cap")]
    FrameTooLarge,
    #[error("Payload length mismatch")]
    PayloadLengthMismatch,
    #[error("Input buffer too short")]
    BufferTooShort,
    #[error("CBOR decoding error")]
    CborError,
    #[error("UTF-8 decoding error or length limit exceeded")]
    InvalidString,
    #[error("Array or map limit exceeded")]
    LimitExceeded,
    #[error("Required field missing from payload map")]
    MissingField,
    #[error("Block ranges are not sorted, overlap, or overflow")]
    InvalidRange,
}

/// The fixed 48-byte OTX/1 header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Header {
    pub version_major: u8,
    pub version_minor: u8,
    pub frame_type_raw: u8,
    pub flags: u8,
    pub session_id: SessionId,
    pub stream_id: u32,
    pub sequence: u32,
    pub ack_sequence: u32,
    pub payload_len: u16,
    pub header_len: u16,
}

impl Header {
    /// Attempts to parse the raw frame type into the FrameType enum.
    pub fn frame_type(&self) -> Result<FrameType, u8> {
        FrameType::try_from(self.frame_type_raw)
    }

    /// Serializes the header into a fixed 48-byte buffer.
    pub fn serialize(&self, buf: &mut [u8; 48]) {
        buf[0..4].copy_from_slice(&OTX_MAGIC);
        buf[4] = self.version_major;
        buf[5] = self.version_minor;
        buf[6] = self.frame_type_raw;
        buf[7] = self.flags;
        buf[8..24].copy_from_slice(&self.session_id.0);
        buf[24..28].copy_from_slice(&self.stream_id.to_be_bytes());
        buf[28..32].copy_from_slice(&self.sequence.to_be_bytes());
        buf[32..36].copy_from_slice(&self.ack_sequence.to_be_bytes());
        buf[36..38].copy_from_slice(&self.payload_len.to_be_bytes());
        buf[38..40].copy_from_slice(&self.header_len.to_be_bytes());
        buf[40..44].copy_from_slice(&[0u8; 4]); // reserved bytes (must be zero)

        // CRC-32 over bytes 0-43
        let mut hasher = crc32fast::Hasher::new();
        hasher.update(&buf[0..44]);
        let crc = hasher.finalize();
        buf[44..48].copy_from_slice(&crc.to_be_bytes());
    }

    /// Deserializes a header from a fixed 48-byte buffer, performing CRC and validation checks.
    pub fn deserialize(buf: &[u8; 48]) -> Result<Self, ProtocolError> {
        if buf[0..4] != OTX_MAGIC {
            return Err(ProtocolError::BadMagic);
        }

        // Validate Header CRC
        let mut hasher = crc32fast::Hasher::new();
        hasher.update(&buf[0..44]);
        let calculated_crc = hasher.finalize();
        let provided_crc = u32::from_be_bytes([buf[44], buf[45], buf[46], buf[47]]);
        if calculated_crc != provided_crc {
            return Err(ProtocolError::BadHeaderCrc);
        }

        let version_major = buf[4];
        let version_minor = buf[5];
        if version_major != 1 {
            return Err(ProtocolError::UnsupportedVersion);
        }

        let frame_type_raw = buf[6];
        let flags = buf[7];
        let header_len = u16::from_be_bytes([buf[38], buf[39]]);
        if header_len != 48 {
            return Err(ProtocolError::UnsupportedVersion);
        }

        // Parser requirements: reject unknown mandatory frames
        if FrameType::try_from(frame_type_raw).is_err() && (flags & flags::OPTIONAL) == 0 {
            return Err(ProtocolError::UnsupportedFrame);
        }

        let mut session_id_bytes = [0u8; 16];
        session_id_bytes.copy_from_slice(&buf[8..24]);
        let session_id = SessionId(session_id_bytes);

        let stream_id = u32::from_be_bytes([buf[24], buf[25], buf[26], buf[27]]);
        let sequence = u32::from_be_bytes([buf[28], buf[29], buf[30], buf[31]]);
        let ack_sequence = u32::from_be_bytes([buf[32], buf[33], buf[34], buf[35]]);
        let payload_len = u16::from_be_bytes([buf[36], buf[37]]);

        Ok(Self {
            version_major,
            version_minor,
            frame_type_raw,
            flags,
            session_id,
            stream_id,
            sequence,
            ack_sequence,
            payload_len,
            header_len,
        })
    }
}

/// An OTX/1 Frame composed of a Header and raw payload bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub header: Header,
    pub payload: Vec<u8>,
}

impl Frame {
    /// Serializes the frame into a byte vector, appending the frame CRC32.
    pub fn serialize(&self) -> Result<Vec<u8>, ProtocolError> {
        if self.payload.len() > u16::MAX as usize {
            return Err(ProtocolError::PayloadLengthMismatch);
        }
        let total_size = FIXED_HEADER_LEN + self.payload.len() + 4;
        if total_size > HARD_MAX_FRAME_BYTES {
            return Err(ProtocolError::FrameTooLarge);
        }

        let mut buf = vec![0u8; total_size];

        let mut header_buf = [0u8; 48];
        self.header.serialize(&mut header_buf);
        buf[0..48].copy_from_slice(&header_buf);
        buf[48..48 + self.payload.len()].copy_from_slice(&self.payload);

        // Frame CRC-32 over header and payload
        let mut hasher = crc32fast::Hasher::new();
        hasher.update(&buf[0..48 + self.payload.len()]);
        let crc = hasher.finalize();
        buf[48 + self.payload.len()..total_size].copy_from_slice(&crc.to_be_bytes());

        Ok(buf)
    }

    /// Deserializes a frame from a raw byte slice, checking overall frame CRC32 and bounds.
    pub fn deserialize(buf: &[u8]) -> Result<Self, ProtocolError> {
        if buf.len() < FIXED_HEADER_LEN + 4 {
            return Err(ProtocolError::BufferTooShort);
        }
        if buf.len() > HARD_MAX_FRAME_BYTES {
            return Err(ProtocolError::FrameTooLarge);
        }

        let mut header_bytes = [0u8; 48];
        header_bytes.copy_from_slice(&buf[0..48]);
        let header = Header::deserialize(&header_bytes)?;

        let payload_len = header.payload_len as usize;
        if buf.len() != FIXED_HEADER_LEN + payload_len + 4 {
            return Err(ProtocolError::PayloadLengthMismatch);
        }

        // Validate Frame CRC
        let mut hasher = crc32fast::Hasher::new();
        hasher.update(&buf[0..48 + payload_len]);
        let calculated_crc = hasher.finalize();
        let provided_crc = u32::from_be_bytes([
            buf[48 + payload_len],
            buf[48 + payload_len + 1],
            buf[48 + payload_len + 2],
            buf[48 + payload_len + 3],
        ]);
        if calculated_crc != provided_crc {
            return Err(ProtocolError::BadFrameCrc);
        }

        let payload = buf[48..48 + payload_len].to_vec();

        Ok(Self { header, payload })
    }
}

/// The structured payload of the HELLO handshake frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HelloPayload {
    pub endpoint_nonce: [u8; 16],
    pub ephemeral_public_key: [u8; 32],
    pub supported_versions: Vec<(u8, u8)>,
    pub supported_codecs: Vec<u32>,
    pub supported_compressions: Vec<u32>,
    pub supported_fecs: Vec<u32>,
    pub max_frame_bytes: u64,
    pub device_label: Option<String>,
    pub instance_nonce: [u8; 16],
    pub feature_flags: u64,
}

impl HelloPayload {
    /// Serializes the HELLO payload into a deterministic CBOR mapping.
    pub fn serialize(&self) -> Result<Vec<u8>, ProtocolError> {
        let mut map = Vec::new();
        map.push((
            Value::Integer(1.into()),
            Value::Bytes(self.endpoint_nonce.to_vec()),
        ));
        map.push((
            Value::Integer(2.into()),
            Value::Bytes(self.ephemeral_public_key.to_vec()),
        ));

        let versions: Vec<Value> = self
            .supported_versions
            .iter()
            .map(|&(maj, min)| {
                Value::Array(vec![Value::Integer(maj.into()), Value::Integer(min.into())])
            })
            .collect();
        map.push((Value::Integer(3.into()), Value::Array(versions)));

        let codecs: Vec<Value> = self
            .supported_codecs
            .iter()
            .map(|&c| Value::Integer(c.into()))
            .collect();
        map.push((Value::Integer(4.into()), Value::Array(codecs)));

        let compressions: Vec<Value> = self
            .supported_compressions
            .iter()
            .map(|&c| Value::Integer(c.into()))
            .collect();
        map.push((Value::Integer(5.into()), Value::Array(compressions)));

        let fecs: Vec<Value> = self
            .supported_fecs
            .iter()
            .map(|&f| Value::Integer(f.into()))
            .collect();
        map.push((Value::Integer(6.into()), Value::Array(fecs)));

        map.push((
            Value::Integer(7.into()),
            Value::Integer(self.max_frame_bytes.into()),
        ));

        if let Some(ref label) = self.device_label {
            if label.len() > 64 {
                return Err(ProtocolError::InvalidString);
            }
            map.push((Value::Integer(8.into()), Value::Text(label.clone())));
        }

        map.push((
            Value::Integer(9.into()),
            Value::Bytes(self.instance_nonce.to_vec()),
        ));
        map.push((
            Value::Integer(10.into()),
            Value::Integer(self.feature_flags.into()),
        ));

        let mut buf = Vec::new();
        ciborium::into_writer(&Value::Map(map), &mut buf).map_err(|_| ProtocolError::CborError)?;
        Ok(buf)
    }

    /// Deserializes the HELLO payload from a CBOR byte slice with bounds and validation checks.
    pub fn deserialize(bytes: &[u8]) -> Result<Self, ProtocolError> {
        let val: Value = ciborium::from_reader(bytes).map_err(|_| ProtocolError::CborError)?;
        let map = match val {
            Value::Map(m) => m,
            _ => return Err(ProtocolError::CborError),
        };

        if map.len() > 20 {
            return Err(ProtocolError::LimitExceeded);
        }

        let mut endpoint_nonce = [0u8; 16];
        let mut ephemeral_public_key = [0u8; 32];
        let mut supported_versions = Vec::new();
        let mut supported_codecs = Vec::new();
        let mut supported_compressions = Vec::new();
        let mut supported_fecs = Vec::new();
        let mut max_frame_bytes = 0u64;
        let mut device_label = None;
        let mut instance_nonce = [0u8; 16];
        let mut feature_flags = 0u64;

        let mut seen_keys = std::collections::HashSet::new();

        for (k, v) in map {
            let key_int = match k {
                Value::Integer(i) => i128::from(i),
                _ => return Err(ProtocolError::CborError),
            };

            if !seen_keys.insert(key_int) {
                return Err(ProtocolError::CborError);
            }

            match key_int {
                1 => {
                    let b = match v {
                        Value::Bytes(b) => b,
                        _ => return Err(ProtocolError::CborError),
                    };
                    if b.len() != 16 {
                        return Err(ProtocolError::CborError);
                    }
                    endpoint_nonce.copy_from_slice(&b);
                }
                2 => {
                    let b = match v {
                        Value::Bytes(b) => b,
                        _ => return Err(ProtocolError::CborError),
                    };
                    if b.len() != 32 {
                        return Err(ProtocolError::CborError);
                    }
                    ephemeral_public_key.copy_from_slice(&b);
                }
                3 => {
                    let arr = match v {
                        Value::Array(a) => a,
                        _ => return Err(ProtocolError::CborError),
                    };
                    if arr.len() > 16 {
                        return Err(ProtocolError::LimitExceeded);
                    }
                    for item in arr {
                        let ver_arr = match item {
                            Value::Array(a) => a,
                            _ => return Err(ProtocolError::CborError),
                        };
                        if ver_arr.len() != 2 {
                            return Err(ProtocolError::CborError);
                        }
                        let maj = match ver_arr[0] {
                            Value::Integer(val) => {
                                u8::try_from(val).map_err(|_| ProtocolError::CborError)?
                            }
                            _ => return Err(ProtocolError::CborError),
                        };
                        let min = match ver_arr[1] {
                            Value::Integer(val) => {
                                u8::try_from(val).map_err(|_| ProtocolError::CborError)?
                            }
                            _ => return Err(ProtocolError::CborError),
                        };
                        supported_versions.push((maj, min));
                    }
                }
                4 => {
                    let arr = match v {
                        Value::Array(a) => a,
                        _ => return Err(ProtocolError::CborError),
                    };
                    if arr.len() > 64 {
                        return Err(ProtocolError::LimitExceeded);
                    }
                    for item in arr {
                        let i = match item {
                            Value::Integer(val) => {
                                u32::try_from(val).map_err(|_| ProtocolError::CborError)?
                            }
                            _ => return Err(ProtocolError::CborError),
                        };
                        supported_codecs.push(i);
                    }
                }
                5 => {
                    let arr = match v {
                        Value::Array(a) => a,
                        _ => return Err(ProtocolError::CborError),
                    };
                    if arr.len() > 16 {
                        return Err(ProtocolError::LimitExceeded);
                    }
                    for item in arr {
                        let i = match item {
                            Value::Integer(val) => {
                                u32::try_from(val).map_err(|_| ProtocolError::CborError)?
                            }
                            _ => return Err(ProtocolError::CborError),
                        };
                        supported_compressions.push(i);
                    }
                }
                6 => {
                    let arr = match v {
                        Value::Array(a) => a,
                        _ => return Err(ProtocolError::CborError),
                    };
                    if arr.len() > 16 {
                        return Err(ProtocolError::LimitExceeded);
                    }
                    for item in arr {
                        let i = match item {
                            Value::Integer(val) => {
                                u32::try_from(val).map_err(|_| ProtocolError::CborError)?
                            }
                            _ => return Err(ProtocolError::CborError),
                        };
                        supported_fecs.push(i);
                    }
                }
                7 => {
                    max_frame_bytes = match v {
                        Value::Integer(val) => {
                            u64::try_from(val).map_err(|_| ProtocolError::CborError)?
                        }
                        _ => return Err(ProtocolError::CborError),
                    };
                }
                8 => {
                    let s = match v {
                        Value::Text(t) => t,
                        _ => return Err(ProtocolError::CborError),
                    };
                    if s.len() > 64 {
                        return Err(ProtocolError::InvalidString);
                    }
                    device_label = Some(s);
                }
                9 => {
                    let b = match v {
                        Value::Bytes(b) => b,
                        _ => return Err(ProtocolError::CborError),
                    };
                    if b.len() != 16 {
                        return Err(ProtocolError::CborError);
                    }
                    instance_nonce.copy_from_slice(&b);
                }
                10 => {
                    feature_flags = match v {
                        Value::Integer(val) => {
                            u64::try_from(val).map_err(|_| ProtocolError::CborError)?
                        }
                        _ => return Err(ProtocolError::CborError),
                    };
                }
                _ => {}
            }
        }

        Ok(Self {
            endpoint_nonce,
            ephemeral_public_key,
            supported_versions,
            supported_codecs,
            supported_compressions,
            supported_fecs,
            max_frame_bytes,
            device_label,
            instance_nonce,
            feature_flags,
        })
    }
}

/// The structured payload of the HELLO_ACK handshake frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HelloAckPayload {
    pub peer_hello_hash: [u8; 32],
    pub local_hello_hash: [u8; 32],
    pub session_id: SessionId,
    pub negotiated_version_major: u8,
    pub negotiated_version_minor: u8,
    pub negotiated_codec: u32,
    pub negotiated_compression: u32,
    pub negotiated_fec: u32,
    pub negotiated_max_frame_bytes: u64,
    pub feature_flags: u64,
    pub instance_nonce: [u8; 16],
}

impl HelloAckPayload {
    /// Serializes the HELLO_ACK payload into a deterministic CBOR mapping.
    pub fn serialize(&self) -> Result<Vec<u8>, ProtocolError> {
        let mut map = Vec::new();
        map.push((
            Value::Integer(1.into()),
            Value::Bytes(self.peer_hello_hash.to_vec()),
        ));
        map.push((
            Value::Integer(2.into()),
            Value::Bytes(self.local_hello_hash.to_vec()),
        ));
        map.push((
            Value::Integer(3.into()),
            Value::Bytes(self.session_id.0.to_vec()),
        ));
        map.push((
            Value::Integer(4.into()),
            Value::Integer(self.negotiated_version_major.into()),
        ));

        let ver = Value::Array(vec![
            Value::Integer(self.negotiated_version_major.into()),
            Value::Integer(self.negotiated_version_minor.into()),
        ]);
        map.push((Value::Integer(5.into()), ver));
        map.push((
            Value::Integer(6.into()),
            Value::Integer(self.negotiated_codec.into()),
        ));
        map.push((
            Value::Integer(7.into()),
            Value::Integer(self.negotiated_compression.into()),
        ));
        map.push((
            Value::Integer(8.into()),
            Value::Integer(self.negotiated_fec.into()),
        ));
        map.push((
            Value::Integer(9.into()),
            Value::Integer(self.negotiated_max_frame_bytes.into()),
        ));
        map.push((
            Value::Integer(10.into()),
            Value::Integer(self.feature_flags.into()),
        ));
        map.push((
            Value::Integer(11.into()),
            Value::Bytes(self.instance_nonce.to_vec()),
        ));

        let mut buf = Vec::new();
        ciborium::into_writer(&Value::Map(map), &mut buf).map_err(|_| ProtocolError::CborError)?;
        Ok(buf)
    }

    /// Deserializes the HELLO_ACK payload from a CBOR byte slice with bounds check.
    pub fn deserialize(bytes: &[u8]) -> Result<Self, ProtocolError> {
        let val: Value = ciborium::from_reader(bytes).map_err(|_| ProtocolError::CborError)?;
        let map = match val {
            Value::Map(m) => m,
            _ => return Err(ProtocolError::CborError),
        };

        if map.len() > 20 {
            return Err(ProtocolError::LimitExceeded);
        }

        let mut peer_hello_hash = [0u8; 32];
        let mut local_hello_hash = [0u8; 32];
        let mut session_id_bytes = [0u8; 16];
        let mut negotiated_version_major = 0u8;
        let mut negotiated_version_minor = 0u8;
        let mut negotiated_codec = 0u32;
        let mut negotiated_compression = 0u32;
        let mut negotiated_fec = 0u32;
        let mut negotiated_max_frame_bytes = 0u64;
        let mut feature_flags = 0u64;
        let mut instance_nonce = [0u8; 16];

        let mut seen_keys = std::collections::HashSet::new();

        for (k, v) in map {
            let key_int = match k {
                Value::Integer(i) => i128::from(i),
                _ => return Err(ProtocolError::CborError),
            };

            if !seen_keys.insert(key_int) {
                return Err(ProtocolError::CborError);
            }

            match key_int {
                1 => {
                    let b = match v {
                        Value::Bytes(b) => b,
                        _ => return Err(ProtocolError::CborError),
                    };
                    if b.len() != 32 {
                        return Err(ProtocolError::CborError);
                    }
                    peer_hello_hash.copy_from_slice(&b);
                }
                2 => {
                    let b = match v {
                        Value::Bytes(b) => b,
                        _ => return Err(ProtocolError::CborError),
                    };
                    if b.len() != 32 {
                        return Err(ProtocolError::CborError);
                    }
                    local_hello_hash.copy_from_slice(&b);
                }
                3 => {
                    let b = match v {
                        Value::Bytes(b) => b,
                        _ => return Err(ProtocolError::CborError),
                    };
                    if b.len() != 16 {
                        return Err(ProtocolError::CborError);
                    }
                    session_id_bytes.copy_from_slice(&b);
                }
                4 => {
                    negotiated_version_major = match v {
                        Value::Integer(val) => {
                            u8::try_from(val).map_err(|_| ProtocolError::CborError)?
                        }
                        _ => return Err(ProtocolError::CborError),
                    };
                }
                5 => {
                    let arr = match v {
                        Value::Array(a) => a,
                        _ => return Err(ProtocolError::CborError),
                    };
                    if arr.len() != 2 {
                        return Err(ProtocolError::CborError);
                    }
                    let maj = match arr[0] {
                        Value::Integer(val) => {
                            u8::try_from(val).map_err(|_| ProtocolError::CborError)?
                        }
                        _ => return Err(ProtocolError::CborError),
                    };
                    let min = match arr[1] {
                        Value::Integer(val) => {
                            u8::try_from(val).map_err(|_| ProtocolError::CborError)?
                        }
                        _ => return Err(ProtocolError::CborError),
                    };
                    negotiated_version_major = maj;
                    negotiated_version_minor = min;
                }
                6 => {
                    negotiated_codec = match v {
                        Value::Integer(val) => {
                            u32::try_from(val).map_err(|_| ProtocolError::CborError)?
                        }
                        _ => return Err(ProtocolError::CborError),
                    };
                }
                7 => {
                    negotiated_compression = match v {
                        Value::Integer(val) => {
                            u32::try_from(val).map_err(|_| ProtocolError::CborError)?
                        }
                        _ => return Err(ProtocolError::CborError),
                    };
                }
                8 => {
                    negotiated_fec = match v {
                        Value::Integer(val) => {
                            u32::try_from(val).map_err(|_| ProtocolError::CborError)?
                        }
                        _ => return Err(ProtocolError::CborError),
                    };
                }
                9 => {
                    negotiated_max_frame_bytes = match v {
                        Value::Integer(val) => {
                            u64::try_from(val).map_err(|_| ProtocolError::CborError)?
                        }
                        _ => return Err(ProtocolError::CborError),
                    };
                }
                10 => {
                    feature_flags = match v {
                        Value::Integer(val) => {
                            u64::try_from(val).map_err(|_| ProtocolError::CborError)?
                        }
                        _ => return Err(ProtocolError::CborError),
                    };
                }
                11 => {
                    let b = match v {
                        Value::Bytes(b) => b,
                        _ => return Err(ProtocolError::CborError),
                    };
                    if b.len() != 16 {
                        return Err(ProtocolError::CborError);
                    }
                    instance_nonce.copy_from_slice(&b);
                }
                _ => {}
            }
        }

        Ok(Self {
            peer_hello_hash,
            local_hello_hash,
            session_id: SessionId(session_id_bytes),
            negotiated_version_major,
            negotiated_version_minor,
            negotiated_codec,
            negotiated_compression,
            negotiated_fec,
            negotiated_max_frame_bytes,
            feature_flags,
            instance_nonce,
        })
    }
}

/// The structured payload of the KEY_CONFIRM frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyConfirmPayload {
    pub transcript_hash: [u8; 32],
    pub role: u8, // A = 1, B = 2
    pub confirmed_sas: u32,
    pub local_policy_flags: u32,
}

impl KeyConfirmPayload {
    pub fn serialize(&self, buf: &mut [u8; 41]) {
        buf[0..32].copy_from_slice(&self.transcript_hash);
        buf[32] = self.role;
        buf[33..37].copy_from_slice(&self.confirmed_sas.to_be_bytes());
        buf[37..41].copy_from_slice(&self.local_policy_flags.to_be_bytes());
    }

    pub fn deserialize(buf: &[u8; 41]) -> Self {
        let mut transcript_hash = [0u8; 32];
        transcript_hash.copy_from_slice(&buf[0..32]);
        let role = buf[32];
        let confirmed_sas = u32::from_be_bytes([buf[33], buf[34], buf[35], buf[36]]);
        let local_policy_flags = u32::from_be_bytes([buf[37], buf[38], buf[39], buf[40]]);
        Self {
            transcript_hash,
            role,
            confirmed_sas,
            local_policy_flags,
        }
    }
}

/// The structured file manifest payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestPayload {
    pub format_version: u32,
    pub batch_id: [u8; 16],
    pub file_id: [u8; 16],
    pub stream_id: u32,
    pub file_name: String,
    pub file_size: u64,
    pub block_size: u64,
    pub file_hash: [u8; 32],
    pub compression_id: u16,
    pub fec_id: u16,
    pub total_blocks: u32,
}

impl ManifestPayload {
    pub fn serialize(&self) -> Result<Vec<u8>, ProtocolError> {
        let mut map = Vec::new();
        map.push((
            Value::Integer(1.into()),
            Value::Integer(self.format_version.into()),
        ));
        map.push((
            Value::Integer(2.into()),
            Value::Bytes(self.batch_id.to_vec()),
        ));
        map.push((
            Value::Integer(3.into()),
            Value::Bytes(self.file_id.to_vec()),
        ));
        map.push((
            Value::Integer(4.into()),
            Value::Integer(self.stream_id.into()),
        ));
        map.push((
            Value::Integer(5.into()),
            Value::Text(self.file_name.clone()),
        ));
        map.push((
            Value::Integer(6.into()),
            Value::Integer(self.file_size.into()),
        ));
        map.push((
            Value::Integer(7.into()),
            Value::Integer(self.block_size.into()),
        ));
        map.push((
            Value::Integer(8.into()),
            Value::Bytes(self.file_hash.to_vec()),
        ));
        map.push((
            Value::Integer(10.into()),
            Value::Integer(self.compression_id.into()),
        ));
        map.push((
            Value::Integer(12.into()),
            Value::Integer(self.fec_id.into()),
        ));
        map.push((
            Value::Integer(14.into()),
            Value::Integer(self.total_blocks.into()),
        ));

        let mut buf = Vec::new();
        ciborium::into_writer(&Value::Map(map), &mut buf).map_err(|_| ProtocolError::CborError)?;
        Ok(buf)
    }

    pub fn deserialize(bytes: &[u8]) -> Result<Self, ProtocolError> {
        let val: Value = ciborium::from_reader(bytes).map_err(|_| ProtocolError::CborError)?;
        let map = match val {
            Value::Map(m) => m,
            _ => return Err(ProtocolError::CborError),
        };

        let mut format_version = 1;
        let mut batch_id = [0u8; 16];
        let mut file_id = [0u8; 16];
        let mut stream_id = 0u32;
        let mut file_name = String::new();
        let mut file_size = 0u64;
        let mut block_size = 0u64;
        let mut file_hash = [0u8; 32];
        let mut compression_id = 0u16;
        let mut fec_id = 0u16;
        let mut total_blocks = 0u32;

        for (k, v) in map {
            let key_int = match k {
                Value::Integer(i) => i128::from(i),
                _ => continue,
            };
            match key_int {
                1 => {
                    format_version = match v {
                        Value::Integer(val) => {
                            u32::try_from(val).map_err(|_| ProtocolError::CborError)?
                        }
                        _ => return Err(ProtocolError::CborError),
                    };
                }
                2 => {
                    let b = match v {
                        Value::Bytes(b) => b,
                        _ => return Err(ProtocolError::CborError),
                    };
                    if b.len() != 16 {
                        return Err(ProtocolError::CborError);
                    }
                    batch_id.copy_from_slice(&b);
                }
                3 => {
                    let b = match v {
                        Value::Bytes(b) => b,
                        _ => return Err(ProtocolError::CborError),
                    };
                    if b.len() != 16 {
                        return Err(ProtocolError::CborError);
                    }
                    file_id.copy_from_slice(&b);
                }
                4 => {
                    stream_id = match v {
                        Value::Integer(val) => {
                            u32::try_from(val).map_err(|_| ProtocolError::CborError)?
                        }
                        _ => return Err(ProtocolError::CborError),
                    };
                }
                5 => {
                    file_name = match v {
                        Value::Text(s) => s,
                        _ => return Err(ProtocolError::CborError),
                    };
                }
                6 => {
                    file_size = match v {
                        Value::Integer(val) => {
                            u64::try_from(val).map_err(|_| ProtocolError::CborError)?
                        }
                        _ => return Err(ProtocolError::CborError),
                    };
                }
                7 => {
                    block_size = match v {
                        Value::Integer(val) => {
                            u64::try_from(val).map_err(|_| ProtocolError::CborError)?
                        }
                        _ => return Err(ProtocolError::CborError),
                    };
                }
                8 => {
                    let b = match v {
                        Value::Bytes(b) => b,
                        _ => return Err(ProtocolError::CborError),
                    };
                    if b.len() != 32 {
                        return Err(ProtocolError::CborError);
                    }
                    file_hash.copy_from_slice(&b);
                }
                10 => {
                    compression_id = match v {
                        Value::Integer(val) => {
                            u16::try_from(val).map_err(|_| ProtocolError::CborError)?
                        }
                        _ => return Err(ProtocolError::CborError),
                    };
                }
                12 => {
                    fec_id = match v {
                        Value::Integer(val) => {
                            u16::try_from(val).map_err(|_| ProtocolError::CborError)?
                        }
                        _ => return Err(ProtocolError::CborError),
                    };
                }
                14 => {
                    total_blocks = match v {
                        Value::Integer(val) => {
                            u32::try_from(val).map_err(|_| ProtocolError::CborError)?
                        }
                        _ => return Err(ProtocolError::CborError),
                    };
                }
                _ => {}
            }
        }

        Ok(Self {
            format_version,
            batch_id,
            file_id,
            stream_id,
            file_name,
            file_size,
            block_size,
            file_hash,
            compression_id,
            fec_id,
            total_blocks,
        })
    }
}

fn read_bytes16(v: Value) -> Result<[u8; 16], ProtocolError> {
    let Value::Bytes(b) = v else {
        return Err(ProtocolError::CborError);
    };
    b.try_into().map_err(|_| ProtocolError::CborError)
}

fn read_bytes32(v: Value) -> Result<[u8; 32], ProtocolError> {
    let Value::Bytes(b) = v else {
        return Err(ProtocolError::CborError);
    };
    b.try_into().map_err(|_| ProtocolError::CborError)
}

/// A contiguous, half-open range of verified block indices: blocks `[start, start + count)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlockRange {
    pub start: u32,
    pub count: u32,
}

/// Validates that ranges are sorted ascending, non-overlapping, and free of addition overflow.
///
/// A shared `[start, count]` end-bound check also rejects adjacency ambiguity, matching the
/// docs/19 §19-20 requirement that reconciled ranges be "sorted, nonoverlapping, ... checked
/// for addition overflow."
fn validate_block_ranges(ranges: &[BlockRange]) -> Result<(), ProtocolError> {
    if ranges.len() > 256 {
        return Err(ProtocolError::LimitExceeded);
    }
    let mut prev_end: Option<u32> = None;
    for r in ranges {
        let end = r
            .start
            .checked_add(r.count)
            .ok_or(ProtocolError::InvalidRange)?;
        if let Some(pe) = prev_end
            && r.start < pe
        {
            return Err(ProtocolError::InvalidRange);
        }
        prev_end = Some(end);
    }
    Ok(())
}

fn serialize_block_ranges(ranges: &[BlockRange]) -> Value {
    Value::Array(
        ranges
            .iter()
            .map(|r| {
                Value::Array(vec![
                    Value::Integer(r.start.into()),
                    Value::Integer(r.count.into()),
                ])
            })
            .collect(),
    )
}

fn deserialize_block_ranges(v: Value) -> Result<Vec<BlockRange>, ProtocolError> {
    let Value::Array(arr) = v else {
        return Err(ProtocolError::CborError);
    };
    if arr.len() > 256 {
        return Err(ProtocolError::LimitExceeded);
    }
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let Value::Array(pair) = item else {
            return Err(ProtocolError::CborError);
        };
        if pair.len() != 2 {
            return Err(ProtocolError::CborError);
        }
        let start = match pair[0] {
            Value::Integer(val) => u32::try_from(val).map_err(|_| ProtocolError::CborError)?,
            _ => return Err(ProtocolError::CborError),
        };
        let count = match pair[1] {
            Value::Integer(val) => u32::try_from(val).map_err(|_| ProtocolError::CborError)?,
            _ => return Err(ProtocolError::CborError),
        };
        out.push(BlockRange { start, count });
    }
    validate_block_ranges(&out)?;
    Ok(out)
}

/// Requested resume operation for a stream in a `RESUME_OFFER` entry (docs/19 §19 key 9).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResumeOperation {
    ContinueSend = 0,
    ContinueReceive = 1,
}

impl TryFrom<u8> for ResumeOperation {
    type Error = ProtocolError;
    fn try_from(value: u8) -> Result<Self, ProtocolError> {
        match value {
            0 => Ok(Self::ContinueSend),
            1 => Ok(Self::ContinueReceive),
            _ => Err(ProtocolError::CborError),
        }
    }
}

/// One resumable stream advertised inside a `RESUME_OFFER` payload (docs/19 §19).
///
/// `resume_capability` is a bearer credential (docs/03 §16.1). It is deliberately excluded
/// from `Debug` output so that logging an entry with `{:?}` cannot leak it; callers should
/// convert it into `otx_crypto`'s zeroizing secret type immediately after parsing.
#[derive(Clone, PartialEq, Eq)]
pub struct ResumeOfferEntry {
    pub journal_uuid: [u8; 16],
    pub stream_uuid: [u8; 16],
    pub manifest_hash: [u8; 32],
    pub resume_capability: [u8; 32],
    pub source_fingerprint_hash: [u8; 32],
    pub current_source_length: u64,
    pub completed_block_ranges: Vec<BlockRange>,
    pub verified_transformed_bytes: u64,
    pub operation: ResumeOperation,
}

impl std::fmt::Debug for ResumeOfferEntry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ResumeOfferEntry")
            .field("journal_uuid", &self.journal_uuid)
            .field("stream_uuid", &self.stream_uuid)
            .field("manifest_hash", &self.manifest_hash)
            .field("resume_capability", &"REDACTED")
            .field("source_fingerprint_hash", &self.source_fingerprint_hash)
            .field("current_source_length", &self.current_source_length)
            .field("completed_block_ranges", &self.completed_block_ranges)
            .field(
                "verified_transformed_bytes",
                &self.verified_transformed_bytes,
            )
            .field("operation", &self.operation)
            .finish()
    }
}

impl ResumeOfferEntry {
    fn to_value(&self) -> Value {
        Value::Map(vec![
            (
                Value::Integer(1.into()),
                Value::Bytes(self.journal_uuid.to_vec()),
            ),
            (
                Value::Integer(2.into()),
                Value::Bytes(self.stream_uuid.to_vec()),
            ),
            (
                Value::Integer(3.into()),
                Value::Bytes(self.manifest_hash.to_vec()),
            ),
            (
                Value::Integer(4.into()),
                Value::Bytes(self.resume_capability.to_vec()),
            ),
            (
                Value::Integer(5.into()),
                Value::Bytes(self.source_fingerprint_hash.to_vec()),
            ),
            (
                Value::Integer(6.into()),
                Value::Integer(self.current_source_length.into()),
            ),
            (
                Value::Integer(7.into()),
                serialize_block_ranges(&self.completed_block_ranges),
            ),
            (
                Value::Integer(8.into()),
                Value::Integer(self.verified_transformed_bytes.into()),
            ),
            (
                Value::Integer(9.into()),
                Value::Integer((self.operation as u8).into()),
            ),
        ])
    }

    fn from_value(v: Value) -> Result<Self, ProtocolError> {
        let Value::Map(map) = v else {
            return Err(ProtocolError::CborError);
        };
        if map.len() > 9 {
            return Err(ProtocolError::LimitExceeded);
        }

        let mut journal_uuid = None;
        let mut stream_uuid = None;
        let mut manifest_hash = None;
        let mut resume_capability = None;
        let mut source_fingerprint_hash = None;
        let mut current_source_length = None;
        let mut completed_block_ranges = Vec::new();
        let mut verified_transformed_bytes = None;
        let mut operation = None;
        let mut seen_keys = std::collections::HashSet::new();

        for (k, v) in map {
            let key_int = match k {
                Value::Integer(i) => i128::from(i),
                _ => return Err(ProtocolError::CborError),
            };
            if !seen_keys.insert(key_int) {
                return Err(ProtocolError::CborError);
            }
            match key_int {
                1 => journal_uuid = Some(read_bytes16(v)?),
                2 => stream_uuid = Some(read_bytes16(v)?),
                3 => manifest_hash = Some(read_bytes32(v)?),
                4 => resume_capability = Some(read_bytes32(v)?),
                5 => source_fingerprint_hash = Some(read_bytes32(v)?),
                6 => {
                    current_source_length = Some(match v {
                        Value::Integer(val) => {
                            u64::try_from(val).map_err(|_| ProtocolError::CborError)?
                        }
                        _ => return Err(ProtocolError::CborError),
                    });
                }
                7 => completed_block_ranges = deserialize_block_ranges(v)?,
                8 => {
                    verified_transformed_bytes = Some(match v {
                        Value::Integer(val) => {
                            u64::try_from(val).map_err(|_| ProtocolError::CborError)?
                        }
                        _ => return Err(ProtocolError::CborError),
                    });
                }
                9 => {
                    let raw = match v {
                        Value::Integer(val) => {
                            u8::try_from(val).map_err(|_| ProtocolError::CborError)?
                        }
                        _ => return Err(ProtocolError::CborError),
                    };
                    operation = Some(ResumeOperation::try_from(raw)?);
                }
                _ => {}
            }
        }

        Ok(Self {
            journal_uuid: journal_uuid.ok_or(ProtocolError::MissingField)?,
            stream_uuid: stream_uuid.ok_or(ProtocolError::MissingField)?,
            manifest_hash: manifest_hash.ok_or(ProtocolError::MissingField)?,
            resume_capability: resume_capability.ok_or(ProtocolError::MissingField)?,
            source_fingerprint_hash: source_fingerprint_hash.ok_or(ProtocolError::MissingField)?,
            current_source_length: current_source_length.ok_or(ProtocolError::MissingField)?,
            completed_block_ranges,
            verified_transformed_bytes: verified_transformed_bytes
                .ok_or(ProtocolError::MissingField)?,
            operation: operation.ok_or(ProtocolError::MissingField)?,
        })
    }
}

/// The structured payload of the encrypted `RESUME_OFFER` frame (docs/19 §19).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResumeOfferPayload {
    pub resume_epoch: u32,
    pub entries: Vec<ResumeOfferEntry>,
    pub sender_flags: u32,
}

impl ResumeOfferPayload {
    /// Serializes into deterministic CBOR.
    ///
    /// # Errors
    ///
    /// Returns [`ProtocolError::LimitExceeded`] if `entries` is empty or exceeds 64 items.
    pub fn serialize(&self) -> Result<Vec<u8>, ProtocolError> {
        if self.entries.is_empty() || self.entries.len() > 64 {
            return Err(ProtocolError::LimitExceeded);
        }
        let entries: Vec<Value> = self
            .entries
            .iter()
            .map(ResumeOfferEntry::to_value)
            .collect();
        let map = vec![
            (
                Value::Integer(1.into()),
                Value::Integer(self.resume_epoch.into()),
            ),
            (Value::Integer(2.into()), Value::Array(entries)),
            (
                Value::Integer(3.into()),
                Value::Integer(self.sender_flags.into()),
            ),
        ];
        let mut buf = Vec::new();
        ciborium::into_writer(&Value::Map(map), &mut buf).map_err(|_| ProtocolError::CborError)?;
        Ok(buf)
    }

    /// Deserializes from deterministic CBOR.
    ///
    /// # Errors
    ///
    /// Returns [`ProtocolError::CborError`] for malformed CBOR, [`ProtocolError::LimitExceeded`]
    /// for oversized arrays, and [`ProtocolError::MissingField`] if a required key is absent.
    pub fn deserialize(bytes: &[u8]) -> Result<Self, ProtocolError> {
        let val: Value = ciborium::from_reader(bytes).map_err(|_| ProtocolError::CborError)?;
        let Value::Map(map) = val else {
            return Err(ProtocolError::CborError);
        };
        if map.len() > 3 {
            return Err(ProtocolError::LimitExceeded);
        }

        let mut resume_epoch = None;
        let mut entries: Option<Vec<ResumeOfferEntry>> = None;
        let mut sender_flags = None;
        let mut seen_keys = std::collections::HashSet::new();

        for (k, v) in map {
            let key_int = match k {
                Value::Integer(i) => i128::from(i),
                _ => return Err(ProtocolError::CborError),
            };
            if !seen_keys.insert(key_int) {
                return Err(ProtocolError::CborError);
            }
            match key_int {
                1 => {
                    resume_epoch = Some(match v {
                        Value::Integer(val) => {
                            u32::try_from(val).map_err(|_| ProtocolError::CborError)?
                        }
                        _ => return Err(ProtocolError::CborError),
                    });
                }
                2 => {
                    let Value::Array(arr) = v else {
                        return Err(ProtocolError::CborError);
                    };
                    if arr.is_empty() || arr.len() > 64 {
                        return Err(ProtocolError::LimitExceeded);
                    }
                    let mut parsed = Vec::with_capacity(arr.len());
                    for item in arr {
                        parsed.push(ResumeOfferEntry::from_value(item)?);
                    }
                    entries = Some(parsed);
                }
                3 => {
                    sender_flags = Some(match v {
                        Value::Integer(val) => {
                            u32::try_from(val).map_err(|_| ProtocolError::CborError)?
                        }
                        _ => return Err(ProtocolError::CborError),
                    });
                }
                _ => {}
            }
        }

        Ok(Self {
            resume_epoch: resume_epoch.ok_or(ProtocolError::MissingField)?,
            entries: entries.ok_or(ProtocolError::MissingField)?,
            sender_flags: sender_flags.ok_or(ProtocolError::MissingField)?,
        })
    }
}

/// Receiver decision for one stream inside a `RESUME_ACCEPT` payload (docs/19 §20 key 2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResumeDecisionKind {
    Reject = 0,
    Accept = 1,
    RestartZero = 2,
}

impl TryFrom<u8> for ResumeDecisionKind {
    type Error = ProtocolError;
    fn try_from(value: u8) -> Result<Self, ProtocolError> {
        match value {
            0 => Ok(Self::Reject),
            1 => Ok(Self::Accept),
            2 => Ok(Self::RestartZero),
            _ => Err(ProtocolError::CborError),
        }
    }
}

/// One resume decision inside a `RESUME_ACCEPT` payload (docs/19 §20).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResumeDecision {
    pub stream_uuid: [u8; 16],
    pub decision: ResumeDecisionKind,
    pub reconciled_completed_ranges: Vec<BlockRange>,
    pub verified_transformed_bytes: u64,
    pub error_code: Option<u32>,
}

impl ResumeDecision {
    fn to_value(&self) -> Value {
        let mut map = vec![
            (
                Value::Integer(1.into()),
                Value::Bytes(self.stream_uuid.to_vec()),
            ),
            (
                Value::Integer(2.into()),
                Value::Integer((self.decision as u8).into()),
            ),
            (
                Value::Integer(3.into()),
                serialize_block_ranges(&self.reconciled_completed_ranges),
            ),
            (
                Value::Integer(4.into()),
                Value::Integer(self.verified_transformed_bytes.into()),
            ),
        ];
        if let Some(code) = self.error_code {
            map.push((Value::Integer(5.into()), Value::Integer(code.into())));
        }
        Value::Map(map)
    }

    fn from_value(v: Value) -> Result<Self, ProtocolError> {
        let Value::Map(map) = v else {
            return Err(ProtocolError::CborError);
        };
        if map.len() > 5 {
            return Err(ProtocolError::LimitExceeded);
        }

        let mut stream_uuid = None;
        let mut decision = None;
        let mut reconciled_completed_ranges = Vec::new();
        let mut verified_transformed_bytes = None;
        let mut error_code = None;
        let mut seen_keys = std::collections::HashSet::new();

        for (k, v) in map {
            let key_int = match k {
                Value::Integer(i) => i128::from(i),
                _ => return Err(ProtocolError::CborError),
            };
            if !seen_keys.insert(key_int) {
                return Err(ProtocolError::CborError);
            }
            match key_int {
                1 => stream_uuid = Some(read_bytes16(v)?),
                2 => {
                    let raw = match v {
                        Value::Integer(val) => {
                            u8::try_from(val).map_err(|_| ProtocolError::CborError)?
                        }
                        _ => return Err(ProtocolError::CborError),
                    };
                    decision = Some(ResumeDecisionKind::try_from(raw)?);
                }
                3 => reconciled_completed_ranges = deserialize_block_ranges(v)?,
                4 => {
                    verified_transformed_bytes = Some(match v {
                        Value::Integer(val) => {
                            u64::try_from(val).map_err(|_| ProtocolError::CborError)?
                        }
                        _ => return Err(ProtocolError::CborError),
                    });
                }
                5 => {
                    error_code = Some(match v {
                        Value::Integer(val) => {
                            u32::try_from(val).map_err(|_| ProtocolError::CborError)?
                        }
                        _ => return Err(ProtocolError::CborError),
                    });
                }
                _ => {}
            }
        }

        Ok(Self {
            stream_uuid: stream_uuid.ok_or(ProtocolError::MissingField)?,
            decision: decision.ok_or(ProtocolError::MissingField)?,
            reconciled_completed_ranges,
            verified_transformed_bytes: verified_transformed_bytes
                .ok_or(ProtocolError::MissingField)?,
            error_code,
        })
    }
}

/// The structured payload of the encrypted `RESUME_ACCEPT` frame (docs/19 §20).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResumeAcceptPayload {
    pub resume_epoch: u32,
    pub decisions: Vec<ResumeDecision>,
    pub receiver_flags: u32,
}

impl ResumeAcceptPayload {
    /// Serializes into deterministic CBOR.
    ///
    /// # Errors
    ///
    /// Returns [`ProtocolError::LimitExceeded`] if `decisions` is empty or exceeds 64 items.
    pub fn serialize(&self) -> Result<Vec<u8>, ProtocolError> {
        if self.decisions.is_empty() || self.decisions.len() > 64 {
            return Err(ProtocolError::LimitExceeded);
        }
        let decisions: Vec<Value> = self
            .decisions
            .iter()
            .map(ResumeDecision::to_value)
            .collect();
        let map = vec![
            (
                Value::Integer(1.into()),
                Value::Integer(self.resume_epoch.into()),
            ),
            (Value::Integer(2.into()), Value::Array(decisions)),
            (
                Value::Integer(3.into()),
                Value::Integer(self.receiver_flags.into()),
            ),
        ];
        let mut buf = Vec::new();
        ciborium::into_writer(&Value::Map(map), &mut buf).map_err(|_| ProtocolError::CborError)?;
        Ok(buf)
    }

    /// Deserializes from deterministic CBOR.
    ///
    /// # Errors
    ///
    /// Returns [`ProtocolError::CborError`] for malformed CBOR, [`ProtocolError::LimitExceeded`]
    /// for oversized arrays, and [`ProtocolError::MissingField`] if a required key is absent.
    pub fn deserialize(bytes: &[u8]) -> Result<Self, ProtocolError> {
        let val: Value = ciborium::from_reader(bytes).map_err(|_| ProtocolError::CborError)?;
        let Value::Map(map) = val else {
            return Err(ProtocolError::CborError);
        };
        if map.len() > 3 {
            return Err(ProtocolError::LimitExceeded);
        }

        let mut resume_epoch = None;
        let mut decisions: Option<Vec<ResumeDecision>> = None;
        let mut receiver_flags = None;
        let mut seen_keys = std::collections::HashSet::new();

        for (k, v) in map {
            let key_int = match k {
                Value::Integer(i) => i128::from(i),
                _ => return Err(ProtocolError::CborError),
            };
            if !seen_keys.insert(key_int) {
                return Err(ProtocolError::CborError);
            }
            match key_int {
                1 => {
                    resume_epoch = Some(match v {
                        Value::Integer(val) => {
                            u32::try_from(val).map_err(|_| ProtocolError::CborError)?
                        }
                        _ => return Err(ProtocolError::CborError),
                    });
                }
                2 => {
                    let Value::Array(arr) = v else {
                        return Err(ProtocolError::CborError);
                    };
                    if arr.is_empty() || arr.len() > 64 {
                        return Err(ProtocolError::LimitExceeded);
                    }
                    let mut parsed = Vec::with_capacity(arr.len());
                    for item in arr {
                        parsed.push(ResumeDecision::from_value(item)?);
                    }
                    decisions = Some(parsed);
                }
                3 => {
                    receiver_flags = Some(match v {
                        Value::Integer(val) => {
                            u32::try_from(val).map_err(|_| ProtocolError::CborError)?
                        }
                        _ => return Err(ProtocolError::CborError),
                    });
                }
                _ => {}
            }
        }

        Ok(Self {
            resume_epoch: resume_epoch.ok_or(ProtocolError::MissingField)?,
            decisions: decisions.ok_or(ProtocolError::MissingField)?,
            receiver_flags: receiver_flags.ok_or(ProtocolError::MissingField)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decode_hex(s: &str) -> Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    #[test]
    fn test_hello_vector_001_roundtrip() {
        let hex_str = "4f5458310100010000000000000000000000000000000000000000000000000000000000006d003000000000c541aa03aa0150000102030405060708090a0b0c0d0e0f02582007a37cbc142093c8b755dc1b10e86cb426374ad16aa853ed0bdfc0b2b86d1c7c038182010004821901011901020582000106820001071902000868566563746f7220410950a0a1a2a3a4a5a6a7a8a9aaabacadaeaf0a005925d8ac";
        let expected_bytes = decode_hex(hex_str);

        // Deserialize Frame
        let frame = Frame::deserialize(&expected_bytes).unwrap();
        assert_eq!(frame.header.version_major, 1);
        assert_eq!(frame.header.version_minor, 0);
        assert_eq!(frame.header.frame_type_raw, 0x01); // Hello
        assert_eq!(frame.header.flags, 0);
        assert_eq!(frame.header.payload_len, 109);

        // Deserialize Payload
        let payload = HelloPayload::deserialize(&frame.payload).unwrap();
        assert_eq!(
            payload.endpoint_nonce,
            [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15]
        );
        assert_eq!(payload.supported_versions, vec![(1, 0)]);
        assert_eq!(payload.supported_codecs, vec![257, 258]);
        assert_eq!(payload.supported_compressions, vec![0, 1]);
        assert_eq!(payload.supported_fecs, vec![0, 1]);
        assert_eq!(payload.max_frame_bytes, 512);
        assert_eq!(payload.device_label, Some("Vector A".to_string()));
        assert_eq!(
            payload.instance_nonce,
            [
                0xa0, 0xa1, 0xa2, 0xa3, 0xa4, 0xa5, 0xa6, 0xa7, 0xa8, 0xa9, 0xaa, 0xab, 0xac, 0xad,
                0xae, 0xaf
            ]
        );
        assert_eq!(payload.feature_flags, 0);

        // Serialize Payload & Frame back
        let serialized_payload = payload.serialize().unwrap();
        assert_eq!(serialized_payload, frame.payload);

        let serialized_frame = frame.serialize().unwrap();
        assert_eq!(serialized_frame, expected_bytes);
    }

    fn sample_resume_offer_entry() -> ResumeOfferEntry {
        ResumeOfferEntry {
            journal_uuid: [0x11; 16],
            stream_uuid: [0x22; 16],
            manifest_hash: [0x33; 32],
            resume_capability: [0x44; 32],
            source_fingerprint_hash: [0x55; 32],
            current_source_length: 123_456,
            completed_block_ranges: vec![
                BlockRange { start: 0, count: 4 },
                BlockRange {
                    start: 10,
                    count: 2,
                },
            ],
            verified_transformed_bytes: 65536,
            operation: ResumeOperation::ContinueSend,
        }
    }

    #[test]
    fn test_resume_offer_roundtrip() -> Result<(), ProtocolError> {
        let payload = ResumeOfferPayload {
            resume_epoch: 7,
            entries: vec![sample_resume_offer_entry()],
            sender_flags: 0,
        };
        let bytes = payload.serialize()?;
        let decoded = ResumeOfferPayload::deserialize(&bytes)?;
        assert_eq!(decoded, payload);
        Ok(())
    }

    #[test]
    fn test_resume_offer_vector_001_roundtrip() -> Result<(), ProtocolError> {
        // Committed deterministic vector for a single-entry RESUME_OFFER payload.
        let hex_str = "a301070281a9015011111111111111111111111111111111025022222222222222222222222222222222035820333333333333333333333333333333333333333333333333333333333333333304582044444444444444444444444444444444444444444444444444444444444444440558205555555555555555555555555555555555555555555555555555555555555555061a0001e2400782820004820a02081a0001000009000300";
        let expected_bytes = decode_hex(hex_str);

        let payload = ResumeOfferPayload {
            resume_epoch: 7,
            entries: vec![sample_resume_offer_entry()],
            sender_flags: 0,
        };
        let serialized = payload.serialize()?;
        assert_eq!(serialized, expected_bytes);

        let decoded = ResumeOfferPayload::deserialize(&expected_bytes)?;
        assert_eq!(decoded, payload);
        Ok(())
    }

    #[test]
    fn test_resume_offer_rejects_empty_entries() {
        let payload = ResumeOfferPayload {
            resume_epoch: 0,
            entries: vec![],
            sender_flags: 0,
        };
        assert_eq!(payload.serialize(), Err(ProtocolError::LimitExceeded));
    }

    #[test]
    fn test_resume_offer_rejects_more_than_64_entries() {
        let payload = ResumeOfferPayload {
            resume_epoch: 0,
            entries: (0..65).map(|_| sample_resume_offer_entry()).collect(),
            sender_flags: 0,
        };
        assert_eq!(payload.serialize(), Err(ProtocolError::LimitExceeded));
    }

    #[test]
    fn test_resume_offer_entry_debug_redacts_capability() {
        let entry = sample_resume_offer_entry();
        let debug_str = format!("{entry:?}");
        assert!(debug_str.contains("REDACTED"));
        assert!(!debug_str.contains("68, 68, 68"));
    }

    #[test]
    fn test_resume_offer_rejects_missing_field() -> Result<(), Box<dyn std::error::Error>> {
        // Map with only key 1 present; keys 2 and 3 (entries, sender_flags) are missing.
        let map = Value::Map(vec![(Value::Integer(1.into()), Value::Integer(0.into()))]);
        let mut buf = Vec::new();
        ciborium::into_writer(&map, &mut buf)?;
        assert_eq!(
            ResumeOfferPayload::deserialize(&buf),
            Err(ProtocolError::MissingField)
        );
        Ok(())
    }

    #[test]
    fn test_block_range_rejects_overlap() {
        let ranges = vec![
            BlockRange { start: 0, count: 5 },
            BlockRange { start: 3, count: 2 },
        ];
        assert_eq!(
            validate_block_ranges(&ranges),
            Err(ProtocolError::InvalidRange)
        );
    }

    #[test]
    fn test_block_range_rejects_addition_overflow() {
        let ranges = vec![BlockRange {
            start: u32::MAX - 1,
            count: 10,
        }];
        assert_eq!(
            validate_block_ranges(&ranges),
            Err(ProtocolError::InvalidRange)
        );
    }

    #[test]
    fn test_block_range_accepts_sorted_adjacent() {
        let ranges = vec![
            BlockRange { start: 0, count: 4 },
            BlockRange { start: 4, count: 6 },
        ];
        assert!(validate_block_ranges(&ranges).is_ok());
    }

    #[test]
    fn test_block_range_rejects_more_than_256() {
        let ranges: Vec<BlockRange> = (0..257u32)
            .map(|i| BlockRange {
                start: i * 2,
                count: 1,
            })
            .collect();
        assert_eq!(
            validate_block_ranges(&ranges),
            Err(ProtocolError::LimitExceeded)
        );
    }

    fn sample_resume_decision() -> ResumeDecision {
        ResumeDecision {
            stream_uuid: [0x22; 16],
            decision: ResumeDecisionKind::Accept,
            reconciled_completed_ranges: vec![BlockRange { start: 0, count: 4 }],
            verified_transformed_bytes: 65536,
            error_code: None,
        }
    }

    #[test]
    fn test_resume_accept_roundtrip() -> Result<(), ProtocolError> {
        let payload = ResumeAcceptPayload {
            resume_epoch: 7,
            decisions: vec![sample_resume_decision()],
            receiver_flags: 0,
        };
        let bytes = payload.serialize()?;
        let decoded = ResumeAcceptPayload::deserialize(&bytes)?;
        assert_eq!(decoded, payload);
        Ok(())
    }

    #[test]
    fn test_resume_accept_roundtrip_with_error_code() -> Result<(), ProtocolError> {
        let payload = ResumeAcceptPayload {
            resume_epoch: 1,
            decisions: vec![ResumeDecision {
                error_code: Some(0x0017),
                decision: ResumeDecisionKind::Reject,
                ..sample_resume_decision()
            }],
            receiver_flags: 0,
        };
        let bytes = payload.serialize()?;
        let decoded = ResumeAcceptPayload::deserialize(&bytes)?;
        assert_eq!(decoded, payload);
        assert_eq!(decoded.decisions[0].error_code, Some(0x0017));
        Ok(())
    }

    #[test]
    fn test_resume_accept_rejects_empty_decisions() {
        let payload = ResumeAcceptPayload {
            resume_epoch: 0,
            decisions: vec![],
            receiver_flags: 0,
        };
        assert_eq!(payload.serialize(), Err(ProtocolError::LimitExceeded));
    }

    #[test]
    fn test_resume_offer_frame_type_constants_match_spec() -> Result<(), Box<dyn std::error::Error>>
    {
        // docs/03 §5 and docs/19 §19-20: 0x34 RESUME_OFFER, 0x35 RESUME_ACCEPT.
        let offer =
            FrameType::try_from(0x34).map_err(|b| format!("unexpected raw frame type {b}"))?;
        let accept =
            FrameType::try_from(0x35).map_err(|b| format!("unexpected raw frame type {b}"))?;
        assert_eq!(offer, FrameType::ResumeOffer);
        assert_eq!(accept, FrameType::ResumeAccept);
        Ok(())
    }
}
