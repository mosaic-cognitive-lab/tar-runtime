//! Amplop biner **`TCMP` v0.1** (*Tiny Cognitive Message Protocol*, ADR-010).

use crate::crc::crc32;
use crate::WireError;

pub const TCMP_MAGIC: [u8; 4] = *b"TCMP";
pub const TCMP_VERSION: u8 = 1;
pub const TCMP_HEADER_LEN: usize = 72;
pub const TCMP_TRAILER_LEN: usize = 4;

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum TcmpKind {
    Request = 1,
    Response = 2,
    Event = 3,
    Delegate = 4,
    Heartbeat = 5,
}

impl TcmpKind {
    pub const fn from_u8(v: u8) -> Result<Self, WireError> {
        match v {
            1 => Ok(Self::Request),
            2 => Ok(Self::Response),
            3 => Ok(Self::Event),
            4 => Ok(Self::Delegate),
            5 => Ok(Self::Heartbeat),
            _ => Err(WireError::InvalidKind),
        }
    }
}

/// Amplop pesan `TCMP` v0.1 dengan payload zero-copy (`&'a [u8]`).
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub struct TcmpEnvelope<'a> {
    pub version: u8,
    pub kind: TcmpKind,
    pub priority: u8,
    pub message_id: u64,
    pub correlation_id: u64,
    pub timestamp_ms: u64,
    pub from_agent: u64,
    pub from_module: u16,
    pub from_node: u16,
    pub to_agent: u64,
    pub to_module: u16,
    pub to_node: u16,
    pub goal_id: u64,
    pub deadline_ms: u32,
    pub payload_type: u16,
    pub payload: &'a [u8],
}

/// Meng-encode amplop `TCMP` v0.1 ke buffer `out` dan mengembalikan jumlah byte tertulis.
pub fn encode_tcmp(env: &TcmpEnvelope<'_>, out: &mut [u8]) -> Result<usize, WireError> {
    if env.version != TCMP_VERSION {
        return Err(WireError::UnsupportedVersion);
    }
    let payload_len = u16::try_from(env.payload.len()).map_err(|_| WireError::LengthOverflow)?;
    let total = TCMP_HEADER_LEN
        .checked_add(env.payload.len())
        .and_then(|n| n.checked_add(TCMP_TRAILER_LEN))
        .ok_or(WireError::LengthOverflow)?;
    if out.len() < total {
        return Err(WireError::BufferTooSmall);
    }

    let mut pos = 0;
    put_bytes(out, &mut pos, &TCMP_MAGIC);
    put_u8(out, &mut pos, env.version);
    put_u8(out, &mut pos, env.kind as u8);
    put_u8(out, &mut pos, env.priority);
    put_u8(out, &mut pos, 0); // reserved
    put_u64(out, &mut pos, env.message_id);
    put_u64(out, &mut pos, env.correlation_id);
    put_u64(out, &mut pos, env.timestamp_ms);
    put_u64(out, &mut pos, env.from_agent);
    put_u16(out, &mut pos, env.from_module);
    put_u16(out, &mut pos, env.from_node);
    put_u64(out, &mut pos, env.to_agent);
    put_u16(out, &mut pos, env.to_module);
    put_u16(out, &mut pos, env.to_node);
    put_u64(out, &mut pos, env.goal_id);
    put_u32(out, &mut pos, env.deadline_ms);
    put_u16(out, &mut pos, env.payload_type);
    put_u16(out, &mut pos, payload_len);
    debug_assert_eq!(pos, TCMP_HEADER_LEN);

    put_bytes(out, &mut pos, env.payload);
    let checksum = crc32(&out[..pos]);
    put_u32(out, &mut pos, checksum);
    Ok(pos)
}

/// Men-decode amplop `TCMP` v0.1 secara zero-copy serta memverifikasi magic, versi, dan CRC32.
pub fn decode_tcmp(input: &[u8]) -> Result<(TcmpEnvelope<'_>, usize), WireError> {
    if input.len() < TCMP_HEADER_LEN + TCMP_TRAILER_LEN {
        return Err(WireError::Truncated);
    }
    if input[0..4] != TCMP_MAGIC {
        return Err(WireError::InvalidMagic);
    }
    let version = input[4];
    if version != TCMP_VERSION {
        return Err(WireError::UnsupportedVersion);
    }
    let kind = TcmpKind::from_u8(input[5])?;
    let priority = input[6];

    let mut pos = 8;
    let message_id = get_u64(input, &mut pos);
    let correlation_id = get_u64(input, &mut pos);
    let timestamp_ms = get_u64(input, &mut pos);
    let from_agent = get_u64(input, &mut pos);
    let from_module = get_u16(input, &mut pos);
    let from_node = get_u16(input, &mut pos);
    let to_agent = get_u64(input, &mut pos);
    let to_module = get_u16(input, &mut pos);
    let to_node = get_u16(input, &mut pos);
    let goal_id = get_u64(input, &mut pos);
    let deadline_ms = get_u32(input, &mut pos);
    let payload_type = get_u16(input, &mut pos);
    let payload_len = get_u16(input, &mut pos) as usize;
    debug_assert_eq!(pos, TCMP_HEADER_LEN);

    let body_end = TCMP_HEADER_LEN
        .checked_add(payload_len)
        .ok_or(WireError::LengthOverflow)?;
    let total = body_end
        .checked_add(TCMP_TRAILER_LEN)
        .ok_or(WireError::LengthOverflow)?;
    if input.len() < total {
        return Err(WireError::Truncated);
    }

    let expected_crc = u32::from_le_bytes([
        input[body_end],
        input[body_end + 1],
        input[body_end + 2],
        input[body_end + 3],
    ]);
    let actual_crc = crc32(&input[..body_end]);
    if expected_crc != actual_crc {
        return Err(WireError::ChecksumMismatch);
    }

    let env = TcmpEnvelope {
        version,
        kind,
        priority,
        message_id,
        correlation_id,
        timestamp_ms,
        from_agent,
        from_module,
        from_node,
        to_agent,
        to_module,
        to_node,
        goal_id,
        deadline_ms,
        payload_type,
        payload: &input[TCMP_HEADER_LEN..body_end],
    };
    Ok((env, total))
}

#[inline]
fn put_u8(out: &mut [u8], pos: &mut usize, v: u8) {
    out[*pos] = v;
    *pos += 1;
}

#[inline]
fn put_u16(out: &mut [u8], pos: &mut usize, v: u16) {
    let b = v.to_le_bytes();
    out[*pos..*pos + 2].copy_from_slice(&b);
    *pos += 2;
}

#[inline]
fn put_u32(out: &mut [u8], pos: &mut usize, v: u32) {
    let b = v.to_le_bytes();
    out[*pos..*pos + 4].copy_from_slice(&b);
    *pos += 4;
}

#[inline]
fn put_u64(out: &mut [u8], pos: &mut usize, v: u64) {
    let b = v.to_le_bytes();
    out[*pos..*pos + 8].copy_from_slice(&b);
    *pos += 8;
}

#[inline]
fn put_bytes(out: &mut [u8], pos: &mut usize, src: &[u8]) {
    out[*pos..*pos + src.len()].copy_from_slice(src);
    *pos += src.len();
}

#[inline]
fn get_u16(src: &[u8], pos: &mut usize) -> u16 {
    let v = u16::from_le_bytes([src[*pos], src[*pos + 1]]);
    *pos += 2;
    v
}

#[inline]
fn get_u32(src: &[u8], pos: &mut usize) -> u32 {
    let v = u32::from_le_bytes([src[*pos], src[*pos + 1], src[*pos + 2], src[*pos + 3]]);
    *pos += 4;
    v
}

#[inline]
fn get_u64(src: &[u8], pos: &mut usize) -> u64 {
    let mut b = [0u8; 8];
    b.copy_from_slice(&src[*pos..*pos + 8]);
    *pos += 8;
    u64::from_le_bytes(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tcmp_round_trip_and_corruption_detection() {
        let env = TcmpEnvelope {
            version: TCMP_VERSION,
            kind: TcmpKind::Delegate,
            priority: 2,
            message_id: 42,
            correlation_id: 7,
            timestamp_ms: 1_700_000_000_000,
            from_agent: 1,
            from_module: 3,
            from_node: 10,
            to_agent: 9,
            to_module: 5,
            to_node: 20,
            goal_id: 88,
            deadline_ms: 5_000,
            payload_type: 100,
            payload: b"temp=24.6",
        };
        let mut buf = [0u8; 128];
        let written = encode_tcmp(&env, &mut buf).unwrap();
        assert_eq!(written, TCMP_HEADER_LEN + 9 + TCMP_TRAILER_LEN);

        let (decoded, consumed) = decode_tcmp(&buf[..written]).unwrap();
        assert_eq!(consumed, written);
        assert_eq!(decoded, env);

        // Satu bit berubah di payload wajib terdeteksi oleh CRC32.
        buf[TCMP_HEADER_LEN] ^= 0x01;
        assert_eq!(decode_tcmp(&buf[..written]), Err(WireError::ChecksumMismatch));
    }
}
