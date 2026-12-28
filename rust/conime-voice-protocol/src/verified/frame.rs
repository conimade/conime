//! Verus-verified model of the named-pipe IPC frame-header decoder and
//! serializer (`crate::frame`).
//!
//! Properties proved for every input byte sequence:
//! 1. `decode_frame_header` never panics and never allocates: every index it
//!    reads is proved in bounds (`i < bytes.len()`).
//! 2. Half packets (empty, magic only, truncated kind or length) return
//!    `Incomplete`; bad magic, unknown frame kind and forged payload lengths
//!    above `MAX_PAYLOAD_LEN` return `InvalidFrame`.
//! 3. `encode_frame_header` refuses payload lengths above `MAX_PAYLOAD_LEN`
//!    and, for every accepted length, the encoded 6-byte header decodes back
//!    to the same `(kind, payload_len)`.

use vstd::prelude::*;

verus! {

pub const FRAME_MAGIC: u8 = 0xC7;
pub const FRAME_HEADER_LEN: usize = 6;
pub const MAX_PAYLOAD_LEN: u32 = 64 * 1024;

#[derive(Clone, Copy, PartialEq, Eq, Structural)]
pub enum FrameKind {
    StreamingPreview,
    SegmentCommit,
    Control,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FrameHeaderResult {
    Incomplete,
    InvalidFrame,
    Complete { kind: FrameKind, payload_len: u32 },
}

pub open spec fn kind_from_code(code: u8) -> Option<FrameKind> {
    if code == 1 {
        Some(FrameKind::StreamingPreview)
    } else if code == 2 {
        Some(FrameKind::SegmentCommit)
    } else if code == 3 {
        Some(FrameKind::Control)
    } else {
        None
    }
}

pub open spec fn kind_code(kind: FrameKind) -> u8 {
    match kind {
        FrameKind::StreamingPreview => 1,
        FrameKind::SegmentCommit => 2,
        FrameKind::Control => 3,
    }
}

/// Safe byte read: returns `0` past the end so the spec stays total.
pub open spec fn byte_at(bytes: Seq<u8>, index: nat) -> u8 {
    if index < bytes.len() {
        bytes[index as int]
    } else {
        0u8
    }
}

/// Little-endian u32 read from `bytes[offset..offset + 4]`.
pub open spec fn read_u32_le(bytes: Seq<u8>, offset: nat) -> u32 {
    (byte_at(bytes, offset) as u32)
        | ((byte_at(bytes, offset + 1) as u32) << 8)
        | ((byte_at(bytes, offset + 2) as u32) << 16)
        | ((byte_at(bytes, offset + 3) as u32) << 24)
}

/// Spec decoder mirroring `crate::frame::decode_frame_header`.
pub open spec fn decode_frame_header_spec(bytes: Seq<u8>) -> FrameHeaderResult {
    if bytes.len() == 0 {
        FrameHeaderResult::Incomplete
    } else if bytes[0] != FRAME_MAGIC {
        FrameHeaderResult::InvalidFrame
    } else if bytes.len() < 2 {
        FrameHeaderResult::Incomplete
    } else if kind_from_code(bytes[1]).is_none() {
        FrameHeaderResult::InvalidFrame
    } else if bytes.len() < FRAME_HEADER_LEN {
        FrameHeaderResult::Incomplete
    } else {
        let payload_len = read_u32_le(bytes, 2);
        if payload_len > MAX_PAYLOAD_LEN {
            FrameHeaderResult::InvalidFrame
        } else {
            match kind_from_code(bytes[1]) {
                Some(kind) => FrameHeaderResult::Complete { kind, payload_len },
                None => FrameHeaderResult::InvalidFrame,
            }
        }
    }
}

/// Spec serializer mirroring `crate::frame::encode_frame_header`.
pub open spec fn encode_frame_header_spec(kind: FrameKind, payload_len: u32) -> Option<Seq<u8>> {
    if payload_len > MAX_PAYLOAD_LEN {
        None
    } else {
        Some(seq![
            FRAME_MAGIC,
            kind_code(kind),
            ((payload_len & 0xFF) as u8),
            (((payload_len >> 8) & 0xFF) as u8),
            (((payload_len >> 16) & 0xFF) as u8),
            (((payload_len >> 24) & 0xFF) as u8),
        ])
    }
}

fn kind_from_code_exec(code: u8) -> (result: Option<FrameKind>)
    ensures
        result == kind_from_code(code),
{
    if code == 1 {
        Some(FrameKind::StreamingPreview)
    } else if code == 2 {
        Some(FrameKind::SegmentCommit)
    } else if code == 3 {
        Some(FrameKind::Control)
    } else {
        None
    }
}

fn kind_code_exec(kind: FrameKind) -> (result: u8)
    ensures
        result == kind_code(kind),
{
    match kind {
        FrameKind::StreamingPreview => 1,
        FrameKind::SegmentCommit => 2,
        FrameKind::Control => 3,
    }
}

/// Executable frame-header decoder. No heap allocation and no panicking index:
/// every read is guarded by a length check.
pub fn decode_frame_header(bytes: &[u8]) -> (result: FrameHeaderResult)
    ensures
        result == decode_frame_header_spec(bytes@),
{
    if bytes.len() == 0 {
        proof {
            assert(decode_frame_header_spec(bytes@) == FrameHeaderResult::Incomplete);
        }
        return FrameHeaderResult::Incomplete;
    }
    if bytes[0] != FRAME_MAGIC {
        proof {
            assert(bytes@[0] != FRAME_MAGIC);
            assert(decode_frame_header_spec(bytes@) == FrameHeaderResult::InvalidFrame);
        }
        return FrameHeaderResult::InvalidFrame;
    }
    if bytes.len() < 2 {
        proof {
            assert(decode_frame_header_spec(bytes@) == FrameHeaderResult::Incomplete);
        }
        return FrameHeaderResult::Incomplete;
    }
    let kind = match kind_from_code_exec(bytes[1]) {
        Some(kind) => kind,
        None => {
            proof {
                assert(kind_from_code(bytes@[1]).is_none());
                assert(decode_frame_header_spec(bytes@) == FrameHeaderResult::InvalidFrame);
            }
            return FrameHeaderResult::InvalidFrame;
        }
    };
    if bytes.len() < FRAME_HEADER_LEN {
        proof {
            assert(decode_frame_header_spec(bytes@) == FrameHeaderResult::Incomplete);
        }
        return FrameHeaderResult::Incomplete;
    }
    let payload_len = (bytes[2] as u32)
        | ((bytes[3] as u32) << 8)
        | ((bytes[4] as u32) << 16)
        | ((bytes[5] as u32) << 24);
    proof {
        assert(payload_len == read_u32_le(bytes@, 2));
        assert(kind_from_code(bytes@[1]) == Some(kind));
    }
    if payload_len > MAX_PAYLOAD_LEN {
        proof {
            assert(read_u32_le(bytes@, 2) > MAX_PAYLOAD_LEN);
            assert(decode_frame_header_spec(bytes@) == FrameHeaderResult::InvalidFrame);
        }
        return FrameHeaderResult::InvalidFrame;
    }
    proof {
        assert(decode_frame_header_spec(bytes@) == FrameHeaderResult::Complete {
            kind,
            payload_len,
        });
    }
    FrameHeaderResult::Complete { kind, payload_len }
}

/// Executable frame-header serializer.
pub fn encode_frame_header(kind: FrameKind, payload_len: u32) -> (result: Option<Vec<u8>>)
    ensures
        match result {
            Some(bytes) => encode_frame_header_spec(kind, payload_len) == Some(bytes@),
            None => encode_frame_header_spec(kind, payload_len) == None,
        },
{
    if payload_len > MAX_PAYLOAD_LEN {
        proof {
            assert(encode_frame_header_spec(kind, payload_len) == None);
        }
        return None;
    }
    let code = kind_code_exec(kind);
    let mut bytes: Vec<u8> = Vec::with_capacity(FRAME_HEADER_LEN);
    bytes.push(FRAME_MAGIC);
    bytes.push(code);
    bytes.push(((payload_len & 0xFF) as u8));
    bytes.push((((payload_len >> 8) & 0xFF) as u8));
    bytes.push((((payload_len >> 16) & 0xFF) as u8));
    bytes.push((((payload_len >> 24) & 0xFF) as u8));
    proof {
        assert(bytes@ == seq![
            FRAME_MAGIC,
            code,
            ((payload_len & 0xFF) as u8),
            (((payload_len >> 8) & 0xFF) as u8),
            (((payload_len >> 16) & 0xFF) as u8),
            (((payload_len >> 24) & 0xFF) as u8),
        ]);
        assert(bytes@ == encode_frame_header_spec(kind, payload_len).unwrap());
    }
    Some(bytes)
}

/// Bit-vector helper: splitting and recombining a `u32` into four LE bytes is
/// lossless.
pub proof fn lemma_u32_le_bytes(payload_len: u32)
    ensures
        ((payload_len & 0xFF) as u8 as u32)
            | ((((payload_len >> 8) & 0xFF) as u8 as u32) << 8)
            | ((((payload_len >> 16) & 0xFF) as u8 as u32) << 16)
            | ((((payload_len >> 24) & 0xFF) as u8 as u32) << 24) == payload_len,
{
    assert(
        ((payload_len & 0xFF) as u8 as u32)
            | ((((payload_len >> 8) & 0xFF) as u8 as u32) << 8)
            | ((((payload_len >> 16) & 0xFF) as u8 as u32) << 16)
            | ((((payload_len >> 24) & 0xFF) as u8 as u32) << 24) == payload_len
    ) by (bit_vector);
}

/// Round-trip property: every accepted header encodes and decodes back to the
/// same `(kind, payload_len)`.
pub proof fn lemma_header_roundtrip(kind: FrameKind, payload_len: u32)
    requires
        payload_len <= MAX_PAYLOAD_LEN,
    ensures
        match encode_frame_header_spec(kind, payload_len) {
            Some(bytes) => decode_frame_header_spec(bytes) == FrameHeaderResult::Complete {
                kind,
                payload_len,
            },
            None => false,
        },
{
    let bytes = encode_frame_header_spec(kind, payload_len).unwrap();
    assert(bytes.len() == FRAME_HEADER_LEN);
    assert(bytes[0] == FRAME_MAGIC);
    assert(bytes[1] == kind_code(kind));
    assert(kind_from_code(kind_code(kind)) == Some(kind)) by {
        match kind {
            FrameKind::StreamingPreview => {}
            FrameKind::SegmentCommit => {}
            FrameKind::Control => {}
        }
    };
    lemma_u32_le_bytes(payload_len);
    assert(byte_at(bytes, 2) == bytes[2]);
    assert(byte_at(bytes, 3) == bytes[3]);
    assert(byte_at(bytes, 4) == bytes[4]);
    assert(byte_at(bytes, 5) == bytes[5]);
    assert(bytes[2] == ((payload_len & 0xFF) as u8));
    assert(bytes[3] == (((payload_len >> 8) & 0xFF) as u8));
    assert(bytes[4] == (((payload_len >> 16) & 0xFF) as u8));
    assert(bytes[5] == (((payload_len >> 24) & 0xFF) as u8));
    assert(read_u32_le(bytes, 2) == payload_len);
}

/// Oversized payload lengths are rejected by the serializer and never produce
/// a header that could trigger a large allocation.
pub proof fn lemma_encode_rejects_oversized(payload_len: u32)
    requires
        payload_len > MAX_PAYLOAD_LEN,
    ensures
        encode_frame_header_spec(FrameKind::Control, payload_len) == None,
{
}

} // verus!
