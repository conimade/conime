//! Binary frame-header codec for named-pipe IPC frames.
//!
//! Header layout (little-endian, fixed 6 bytes):
//!
//! | offset | size | field |
//! | --- | --- | --- |
//! | 0 | 1 | magic `0xC7` |
//! | 1 | 1 | frame kind (`0x01` streaming preview, `0x02` segment commit, `0x03` control) |
//! | 2 | 4 | payload length in bytes (`u32`, capped at [`MAX_PAYLOAD_LEN`]) |
//!
//! The decoder never allocates and never indexes past `bytes.len()`: a short
//! (half/sticky) buffer yields [`FrameHeaderError::Incomplete`] until enough
//! bytes arrive, and a forged or oversized header yields
//! [`FrameHeaderError::InvalidFrame`]. The executable logic mirrors
//! `crate::verified::frame`.

/// First byte of every IPC frame header.
pub const FRAME_MAGIC: u8 = 0xC7;
/// Fixed header size in bytes.
pub const FRAME_HEADER_LEN: usize = 6;
/// Upper bound for one frame payload (64 KiB).
pub const MAX_PAYLOAD_LEN: u32 = 64 * 1024;

/// Kind of IPC frame carried after the header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum FrameKind {
    /// Streaming preview frame (`Partial`).
    StreamingPreview = 0x01,
    /// Committed segment frame (`SegmentCommit`).
    SegmentCommit = 0x02,
    /// Session/state control frame.
    Control = 0x03,
}

impl FrameKind {
    /// Map one wire code to a frame kind; unknown codes return `None`.
    pub fn from_code(code: u8) -> Option<Self> {
        match code {
            0x01 => Some(FrameKind::StreamingPreview),
            0x02 => Some(FrameKind::SegmentCommit),
            0x03 => Some(FrameKind::Control),
            _ => None,
        }
    }

    /// Wire code for this frame kind.
    pub fn code(self) -> u8 {
        self as u8
    }
}

/// Decoded frame header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameHeader {
    pub kind: FrameKind,
    pub payload_len: u32,
}

/// Why a frame header could not be decoded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameHeaderError {
    /// More bytes are required before the header can be decided.
    Incomplete,
    /// Bad magic, unknown frame kind, or forged/oversized payload length.
    InvalidFrame,
}

/// Decode one frame header from the start of `bytes`.
///
/// Never panics and never allocates. Extra bytes after the 6-byte header are
/// treated as the beginning of the payload (sticky packets).
pub fn decode_frame_header(bytes: &[u8]) -> Result<FrameHeader, FrameHeaderError> {
    if bytes.is_empty() || bytes[0] != FRAME_MAGIC {
        return if bytes.is_empty() {
            Err(FrameHeaderError::Incomplete)
        } else {
            Err(FrameHeaderError::InvalidFrame)
        };
    }
    if bytes.len() < 2 {
        return Err(FrameHeaderError::Incomplete);
    }
    let Some(kind) = FrameKind::from_code(bytes[1]) else {
        return Err(FrameHeaderError::InvalidFrame);
    };
    if bytes.len() < FRAME_HEADER_LEN {
        return Err(FrameHeaderError::Incomplete);
    }
    let payload_len = (bytes[2] as u32)
        | ((bytes[3] as u32) << 8)
        | ((bytes[4] as u32) << 16)
        | ((bytes[5] as u32) << 24);
    if payload_len > MAX_PAYLOAD_LEN {
        return Err(FrameHeaderError::InvalidFrame);
    }
    Ok(FrameHeader { kind, payload_len })
}

/// Serialize one frame header. Returns `None` when `payload_len` exceeds
/// [`MAX_PAYLOAD_LEN`], so a forged length can never be emitted either.
pub fn encode_frame_header(kind: FrameKind, payload_len: u32) -> Option<[u8; FRAME_HEADER_LEN]> {
    if payload_len > MAX_PAYLOAD_LEN {
        return None;
    }
    Some([
        FRAME_MAGIC,
        kind.code(),
        (payload_len & 0xFF) as u8,
        ((payload_len >> 8) & 0xFF) as u8,
        ((payload_len >> 16) & 0xFF) as u8,
        ((payload_len >> 24) & 0xFF) as u8,
    ])
}

/// Total frame length (header + payload) for a decoded header. Safe to use as
/// a slice offset because `payload_len` is already capped by the decoder.
pub fn frame_total_len(header: &FrameHeader) -> usize {
    FRAME_HEADER_LEN + header.payload_len as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_complete_header_and_round_trips() {
        for &kind in &[
            FrameKind::StreamingPreview,
            FrameKind::SegmentCommit,
            FrameKind::Control,
        ] {
            for &len in &[0u32, 1, 255, 256, 65535, MAX_PAYLOAD_LEN] {
                let bytes = encode_frame_header(kind, len).expect("length within cap");
                let header = decode_frame_header(&bytes).expect("round trip");
                assert_eq!(header, FrameHeader { kind, payload_len: len });
                assert_eq!(frame_total_len(&header), FRAME_HEADER_LEN + len as usize);
            }
        }
    }

    #[test]
    fn half_packets_return_incomplete() {
        let full = encode_frame_header(FrameKind::SegmentCommit, 1234).unwrap();
        for prefix_len in 0..FRAME_HEADER_LEN {
            assert_eq!(
                decode_frame_header(&full[..prefix_len]),
                Err(FrameHeaderError::Incomplete),
                "prefix_len={prefix_len}"
            );
        }
        // Valid magic but truncated kind / length bytes.
        assert_eq!(
            decode_frame_header(&[FRAME_MAGIC]),
            Err(FrameHeaderError::Incomplete)
        );
        assert_eq!(
            decode_frame_header(&[FRAME_MAGIC, 0x01, 0x00]),
            Err(FrameHeaderError::Incomplete)
        );
    }

    #[test]
    fn invalid_headers_are_rejected_without_panicking() {
        // Bad magic with full length.
        assert_eq!(
            decode_frame_header(&[0x00, 0x01, 0, 0, 0, 0]),
            Err(FrameHeaderError::InvalidFrame)
        );
        // Unknown kind code.
        assert_eq!(
            decode_frame_header(&[FRAME_MAGIC, 0xFF, 0, 0, 0, 0]),
            Err(FrameHeaderError::InvalidFrame)
        );
        // Forged length above the cap (u32::MAX, MAX_PAYLOAD_LEN + 1).
        for forged in [MAX_PAYLOAD_LEN + 1, u32::MAX, 0x00FF_FFFF] {
            let bytes = [
                FRAME_MAGIC,
                0x02,
                (forged & 0xFF) as u8,
                ((forged >> 8) & 0xFF) as u8,
                ((forged >> 16) & 0xFF) as u8,
                ((forged >> 24) & 0xFF) as u8,
            ];
            assert_eq!(
                decode_frame_header(&bytes),
                Err(FrameHeaderError::InvalidFrame),
                "forged={forged}"
            );
            assert_eq!(encode_frame_header(FrameKind::SegmentCommit, forged), None);
        }
        // Truncated bad magic still rejected, empty input incomplete.
        assert_eq!(
            decode_frame_header(&[0x01]),
            Err(FrameHeaderError::InvalidFrame)
        );
        assert_eq!(decode_frame_header(&[]), Err(FrameHeaderError::Incomplete));
    }

    #[test]
    fn sticky_packet_keeps_trailing_payload_bytes() {
        let header = encode_frame_header(FrameKind::StreamingPreview, 4).unwrap();
        let next = encode_frame_header(FrameKind::Control, 0).unwrap();
        let mut packet = header.to_vec();
        packet.extend_from_slice(b"abcd");
        packet.extend_from_slice(&next);
        let decoded = decode_frame_header(&packet).unwrap();
        assert_eq!(decoded.kind, FrameKind::StreamingPreview);
        assert_eq!(decoded.payload_len, 4);
        assert_eq!(frame_total_len(&decoded), FRAME_HEADER_LEN + 4);
        // The bytes after one frame start the next complete header.
        let second = decode_frame_header(&packet[frame_total_len(&decoded)..]).unwrap();
        assert_eq!(second, FrameHeader { kind: FrameKind::Control, payload_len: 0 });
        // Garbage after one frame is rejected, not misread.
        let garbage = [packet.as_slice(), b"NEXT".as_slice()].concat();
        let tail = frame_total_len(&decoded) + frame_total_len(&second);
        assert_eq!(
            decode_frame_header(&garbage[tail..]),
            Err(FrameHeaderError::InvalidFrame)
        );
    }
}
