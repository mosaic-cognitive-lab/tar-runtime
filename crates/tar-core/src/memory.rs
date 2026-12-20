//! Arena sementara per giliran (*turn-lifetime & scratch memory*) tanpa heap/GC.

use crate::types::TarError;

/// Bump arena sederhana di atas slice `&mut [u8]` milik pemanggil.
///
/// Borrow checker Rust menjamin saat kompilasi bahwa tidak ada slice yang hidup
/// melewati panggilan [`TurnArena::reset`] atau [`TurnArena::restore`].
pub struct TurnArena<'a> {
    buf: &'a mut [u8],
    offset: usize,
    peak_used: usize,
}

impl<'a> TurnArena<'a> {
    /// Membuat arena baru dari buffer statis/stack milik pemanggil.
    pub fn new(buf: &'a mut [u8]) -> Self {
        Self {
            buf,
            offset: 0,
            peak_used: 0,
        }
    }

    /// Mengalokasikan slice nol berukuran `len`.
    /// Bila kapasitas tidak cukup, state arena tidak berubah dan `CapacityExceeded` dikembalikan.
    pub fn alloc_slice(&mut self, len: usize) -> Result<&mut [u8], TarError> {
        let end = self.offset.checked_add(len).ok_or(TarError::CapacityExceeded)?;
        if end > self.buf.len() {
            return Err(TarError::CapacityExceeded);
        }
        let start = self.offset;
        self.offset = end;
        if self.offset > self.peak_used {
            self.peak_used = self.offset;
        }
        let slice = &mut self.buf[start..end];
        slice.fill(0);
        Ok(slice)
    }

    /// Menyalin byte `src` ke dalam arena dan mengembalikan slice hasil salinan.
    pub fn copy_slice(&mut self, src: &[u8]) -> Result<&mut [u8], TarError> {
        let dst = self.alloc_slice(src.len())?;
        dst.copy_from_slice(src);
        Ok(dst)
    }

    /// Menyimpan titik mark untuk scratch scope sementara.
    pub const fn mark(&self) -> usize {
        self.offset
    }

    /// Mengembalikan posisi arena ke mark sebelumnya.
    pub fn restore(&mut self, mark: usize) {
        if mark <= self.offset {
            self.offset = mark;
        }
    }

    /// Mereset pemakaian arena ke nol sambil mempertahankan `peak_used` untuk uji steady-state.
    pub fn reset(&mut self) {
        self.offset = 0;
    }

    /// Byte yang sedang terpakai.
    pub const fn used(&self) -> usize {
        self.offset
    }

    /// Kapasitas total arena.
    pub const fn capacity(&self) -> usize {
        self.buf.len()
    }

    /// Puncak pemakaian sejak arena dibuat.
    pub const fn peak_used(&self) -> usize {
        self.peak_used
    }
}
