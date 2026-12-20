//! Ring buffer FIFO berkapasitas statis (zero-heap, zero-unsafe).

use crate::types::TarError;

/// Antrean FIFO berkapasitas tetap `CAP`.
/// Menggunakan `[Option<T>; CAP]` agar tidak memerlukan `unsafe` (`MaybeUninit`).
pub struct BoundedRing<T, const CAP: usize> {
    items: [Option<T>; CAP],
    head: usize,
    tail: usize,
    len: usize,
}

impl<T, const CAP: usize> BoundedRing<T, CAP> {
    /// Membuat antrean kosong.
    pub const fn new() -> Self {
        Self {
            items: [const { None }; CAP],
            head: 0,
            tail: 0,
            len: 0,
        }
    }

    /// Menambah elemen di belakang; mengembalikan `CapacityExceeded` bila penuh.
    pub fn push(&mut self, value: T) -> Result<(), TarError> {
        if CAP == 0 || self.len == CAP {
            return Err(TarError::CapacityExceeded);
        }
        self.items[self.tail] = Some(value);
        self.tail = (self.tail + 1) % CAP;
        self.len += 1;
        Ok(())
    }

    /// Mengambil elemen paling depan (FIFO).
    pub fn pop(&mut self) -> Option<T> {
        if self.len == 0 {
            return None;
        }
        let item = self.items[self.head].take();
        self.head = (self.head + 1) % CAP;
        self.len -= 1;
        item
    }

    /// Melihat referensi elemen terdepan tanpa menghapus.
    pub fn peek(&self) -> Option<&T> {
        if self.len == 0 {
            return None;
        }
        self.items[self.head].as_ref()
    }

    /// Jumlah elemen aktif saat ini.
    pub const fn len(&self) -> usize {
        self.len
    }

    /// Kapasitas maksimum antrean.
    pub const fn capacity(&self) -> usize {
        CAP
    }

    /// Apakah antrean kosong.
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Apakah antrean sudah penuh.
    pub const fn is_full(&self) -> bool {
        self.len == CAP
    }
}

impl<T: PartialEq, const CAP: usize> BoundedRing<T, CAP> {
    /// Memeriksa apakah nilai sudah berada di dalam antrean.
    pub fn contains(&self, needle: &T) -> bool {
        if self.len == 0 {
            return false;
        }
        let mut idx = self.head;
        let mut seen = 0;
        while seen < self.len {
            if let Some(ref existing) = self.items[idx] {
                if existing == needle {
                    return true;
                }
            }
            idx = (idx + 1) % CAP;
            seen += 1;
        }
        false
    }
}

impl<T, const CAP: usize> Default for BoundedRing<T, CAP> {
    fn default() -> Self {
        Self::new()
    }
}
