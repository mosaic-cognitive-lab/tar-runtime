//! Framing record biner untuk Write-Ahead Log (`TWAL`) dengan verifikasi CRC32.
//! Layout: `[magic:4][version:1][rec_type:1][len:4 LE][payload:len][crc32:4 LE]`.

use crate::crc::crc32;
use crate::WireError;

pub const WAL_MAGIC: [u8; 4] = *b"TWAL";
pub const WAL_VERSION: u8 = 1;
pub const WAL_HEADER_LEN: usize = 10;
pub const WAL_TRAILER_LEN: usize = 4;

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub struct WalFrame<'a> {
    pub rec_type: u8,
    pub payload: &'a [u8],
}

/// Meng-encode 1 frame WAL ke buffer `out`.
pub fn encode_wal_frame(rec_type: u8, payload: &[u8], out: &mut [u8]) -> Result<usize, WireError> {
    let payload_len = u32::try_from(payload.len()).map_err(|_| WireError::LengthOverflow)?;
    let total = WAL_HEADER_LEN
        .checked_add(payload.len())
        .and_then(|n| n.checked_add(WAL_TRAILER_LEN))
        .ok_or(WireError::LengthOverflow)?;
    if out.len() < total {
        return Err(WireError::BufferTooSmall);
    }

    out[0..4].copy_from_slice(&WAL_MAGIC);
    out[4] = WAL_VERSION;
    out[5] = rec_type;
    out[6..10].copy_from_slice(&payload_len.to_le_bytes());
    let body_end = WAL_HEADER_LEN + payload.len();
    out[WAL_HEADER_LEN..body_end].copy_from_slice(payload);

    let checksum = crc32(&out[..body_end]);
    out[body_end..total].copy_from_slice(&checksum.to_le_bytes());
    Ok(total)
}

/// Men-decode 1 frame WAL di awal slice `input`, mengembalikan `(frame, total_bytes)`.
pub fn decode_wal_frame(input: &[u8]) -> Result<(WalFrame<'_>, usize), WireError> {
    if input.len() < WAL_HEADER_LEN + WAL_TRAILER_LEN {
        return Err(WireError::Truncated);
    }
    if input[0..4] != WAL_MAGIC {
        return Err(WireError::InvalidMagic);
    }
    if input[4] != WAL_VERSION {
        return Err(WireError::UnsupportedVersion);
    }
    let rec_type = input[5];
    let payload_len = u32::from_le_bytes([input[6], input[7], input[8], input[9]]) as usize;
    let body_end = WAL_HEADER_LEN
        .checked_add(payload_len)
        .ok_or(WireError::LengthOverflow)?;
    let total = body_end
        .checked_add(WAL_TRAILER_LEN)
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
    if crc32(&input[..body_end]) != expected_crc {
        return Err(WireError::ChecksumMismatch);
    }

    Ok((
        WalFrame {
            rec_type,
            payload: &input[WAL_HEADER_LEN..body_end],
        },
        total,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wal_frame_round_trip_and_truncated_detection() {
        let mut buf = [0u8; 64];
        let n = encode_wal_frame(3, b"commit-turn", &mut buf).unwrap();
        let (frame, used) = decode_wal_frame(&buf[..n]).unwrap();
        assert_eq!(used, n);
        assert_eq!(frame.rec_type, 3);
        assert_eq!(frame.payload, b"commit-turn");
        assert_eq!(decode_wal_frame(&buf[..n - 1]), Err(WireError::Truncated));
    }
}
