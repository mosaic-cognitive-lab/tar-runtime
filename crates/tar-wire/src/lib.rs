//! Codec biner **`TCMP` v0.1**, *WAL framing*, dan **CRC32 IEEE 802.3** (`#![no_std]`, zero-heap).
//!
//! Dipakai bersama oleh `tar-store-host` (PC/RPi 5) maupun firmware MCU (`ESP32-C3`/`S3`).

#![no_std]
#![forbid(unsafe_code)]

pub mod crc;
pub mod tcmp;
pub mod wal;

pub use crc::{crc32, crc32_update};
pub use tcmp::{
    decode_tcmp, encode_tcmp, TcmpEnvelope, TcmpKind, TCMP_HEADER_LEN, TCMP_MAGIC,
    TCMP_TRAILER_LEN, TCMP_VERSION,
};
pub use wal::{
    decode_wal_frame, encode_wal_frame, WalFrame, WAL_HEADER_LEN, WAL_MAGIC, WAL_TRAILER_LEN,
    WAL_VERSION,
};

/// Error eksplisit saat encode/decode frame biner.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum WireError {
    BufferTooSmall,
    Truncated,
    InvalidMagic,
    UnsupportedVersion,
    InvalidKind,
    ChecksumMismatch,
    LengthOverflow,
}
