//! Implementasi IEEE 802.3 CRC32 tanpa lookup table besar (hemat Flash MCU ~1 KB).

const CRC32_POLY: u32 = 0xEDB8_8320;

/// Memperbarui CRC32 dengan potongan byte berikutnya.
pub fn crc32_update(mut crc: u32, data: &[u8]) -> u32 {
    for &byte in data {
        crc ^= byte as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (CRC32_POLY & mask);
        }
    }
    crc
}

/// Menghitung CRC32 IEEE 802.3 untuk seluruh slice `data`.
pub fn crc32(data: &[u8]) -> u32 {
    !crc32_update(!0u32, data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ieee_standard_check_value() {
        // Check value standar IEEE 802.3 CRC-32 untuk "123456789".
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn incremental_matches_oneshot() {
        let a = crc32_update(!0u32, b"1234");
        let b = crc32_update(a, b"56789");
        assert_eq!(!b, crc32(b"123456789"));
    }
}
