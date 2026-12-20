//! Tipe identitas, status lifecycle, batas turn, buffer inline, dan kelas error TAR-0.

/// Kapasitas maksimum allowlist kapabilitas per agen pada `tar-core` (zero-heap).
pub const MAX_AGENT_CAPS: usize = 8;

/// Identitas agen yang stabil lintas perangkat & restart (ADR-004).
#[derive(Copy, Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct AgentId(pub u64);

/// Identitas modul kognitif/spesialis (ADR-004).
#[derive(Copy, Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct ModuleId(pub u16);

/// Identitas lokasi/node fisik saat ini (ADR-004).
#[derive(Copy, Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct NodeId(pub u16);

/// Identitas unik event durabel.
#[derive(Copy, Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct EventId(pub u64);

/// Identitas unik timer wake (`SleepUntil`).
#[derive(Copy, Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct TimerId(pub u64);

/// Identitas unik giliran eksekusi (*turn*).
#[derive(Copy, Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct TurnId(pub u64);

/// Identitas invokasi tool/outbox untuk idempotensi *at-least-once*.
#[derive(Copy, Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct InvocationId(pub u64);

/// Identitas kapabilitas/tool yang terdaftar secara statis.
#[derive(Copy, Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct CapabilityId(pub u16);

/// Nomor revisi monotonik untuk definisi atau state agen.
#[derive(Copy, Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct Revision(pub u64);

/// Kunci idempotensi logis agar duplikasi event tidak memicu eksekusi ganda.
#[derive(Copy, Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct IdempotencyKey(pub u64);

/// Status lifecycle persisten sesuai spesifikasi `TAR-0` §4.
/// `Ready` dan `Running` adalah kondisi runtime sementara, tidak dipersistenkan.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum Lifecycle {
    Enabled,
    Disabled,
    Sleeping,
    WaitingForEvent,
    Faulted,
    Archived,
}

impl Lifecycle {
    /// Apakah agen boleh menerima dispatch event biasa saat ini.
    pub const fn is_dispatchable(self) -> bool {
        matches!(self, Self::Enabled)
    }
}

/// Jenis event yang memicu aktivasi agen.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum EventKind {
    Input,
    Wake,
    Continuation,
    ToolCompleted,
    Operator,
}

/// Status pengiriman event di antrean durabel.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum DeliveryState {
    Pending,
    Claimed,
    Completed,
    DeadLettered,
}

/// Batas kooperatif per giliran (*turn budget*) sesuai `TAR-0` §5.3.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub struct TurnBudget {
    pub max_steps: u32,
    pub max_tool_calls: u16,
    pub max_output_bytes: usize,
    pub max_scratch_bytes: usize,
}

/// 13 kelas error eksplisit sesuai `TAR-0` §10 (pengganti exception).
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum TarError {
    InvalidInput,
    UnsupportedSchema,
    NotFound,
    CapacityExceeded,
    PermissionDenied,
    Timeout,
    Unavailable,
    StaleRevision,
    SerializationFailure,
    PersistenceFailure,
    BudgetExceeded,
    ToolFailure,
    InternalFault,
}

/// Buffer byte inline berkapasitas statis (zero-heap, ramah MCU).
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub struct FixedBuf<const N: usize> {
    data: [u8; N],
    len: usize,
}

impl<const N: usize> FixedBuf<N> {
    /// Membuat buffer kosong.
    pub const fn new() -> Self {
        Self {
            data: [0u8; N],
            len: 0,
        }
    }

    /// Menyalin slice ke dalam buffer; gagal eksplisit bila melebihi `N`.
    pub fn from_slice(src: &[u8]) -> Result<Self, TarError> {
        if src.len() > N {
            return Err(TarError::CapacityExceeded);
        }
        let mut buf = Self::new();
        buf.data[..src.len()].copy_from_slice(src);
        buf.len = src.len();
        Ok(buf)
    }

    /// Mengakses isi aktif buffer sebagai slice.
    pub fn as_slice(&self) -> &[u8] {
        &self.data[..self.len]
    }

    /// Panjang isi aktif saat ini.
    pub const fn len(&self) -> usize {
        self.len
    }

    /// Apakah buffer kosong.
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Mengosongkan isi aktif tanpa alokasi ulang.
    pub fn clear(&mut self) {
        self.len = 0;
    }
}

impl<const N: usize> Default for FixedBuf<N> {
    fn default() -> Self {
        Self::new()
    }
}
