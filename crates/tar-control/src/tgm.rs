//! TGM: goal manager zero-heap dengan sub-goal, prioritas, dan progres.

use tar_core::TarError;

/// Identitas goal yang stabil dan monotonik.
#[derive(Copy, Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct GoalId(pub u64);

/// Status goal persisten.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum GoalState {
    Pending,
    Active,
    Done,
    Failed,
}

impl GoalState {
    /// Goal sudah final dan tidak menerima mutasi lagi.
    pub const fn is_terminal(self) -> bool {
        matches!(self, Self::Done | Self::Failed)
    }
}

/// Satu goal dengan parent opsional, prioritas, dan progres 0..=100.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub struct GoalRecord {
    pub id: GoalId,
    pub parent: Option<GoalId>,
    pub priority: u8,
    pub progress: u8,
    pub state: GoalState,
}

/// Goal tree berkapasitas tetap (zero-heap).
pub struct GoalManager<const MAX_GOALS: usize> {
    goals: [Option<GoalRecord>; MAX_GOALS],
    next_id: u64,
}

impl<const MAX_GOALS: usize> GoalManager<MAX_GOALS> {
    /// Manager kosong; ID pertama adalah 1.
    pub const fn new() -> Self {
        Self {
            goals: [None; MAX_GOALS],
            next_id: 1,
        }
    }

    /// Goal root baru.
    pub fn create_goal(&mut self, priority: u8) -> Result<GoalId, TarError> {
        let id = GoalId(self.next_id);
        self.insert(GoalRecord {
            id,
            parent: None,
            priority,
            progress: 0,
            state: GoalState::Pending,
        })?;
        self.next_id = self.next_id.saturating_add(1);
        Ok(id)
    }

    /// Sub-goal baru di bawah parent yang ada dan belum terminal.
    pub fn add_subgoal(&mut self, parent: GoalId, priority: u8) -> Result<GoalId, TarError> {
        let parent_record = self.get(parent).ok_or(TarError::NotFound)?;
        if parent_record.state.is_terminal() {
            return Err(TarError::InvalidInput);
        }
        let id = GoalId(self.next_id);
        self.insert(GoalRecord {
            id,
            parent: Some(parent),
            priority,
            progress: 0,
            state: GoalState::Pending,
        })?;
        self.next_id = self.next_id.saturating_add(1);
        Ok(id)
    }

    /// Snapshot goal berdasarkan ID.
    pub fn get(&self, id: GoalId) -> Option<GoalRecord> {
        self.goals
            .iter()
            .flatten()
            .find(|record| record.id == id)
            .copied()
    }

    /// Mengubah prioritas goal non-terminal.
    pub fn set_priority(&mut self, id: GoalId, priority: u8) -> Result<(), TarError> {
        let record = self.slot_mut(id)?;
        if record.state.is_terminal() {
            return Err(TarError::InvalidInput);
        }
        record.priority = priority;
        Ok(())
    }

    /// `Pending -> Active`.
    pub fn start(&mut self, id: GoalId) -> Result<(), TarError> {
        let record = self.slot_mut(id)?;
        if record.state != GoalState::Pending {
            return Err(TarError::InvalidInput);
        }
        record.state = GoalState::Active;
        Ok(())
    }

    /// Mengatur progres 0..=100 pada goal non-terminal.
    pub fn set_progress(&mut self, id: GoalId, progress: u8) -> Result<(), TarError> {
        if progress > 100 {
            return Err(TarError::InvalidInput);
        }
        let record = self.slot_mut(id)?;
        if record.state.is_terminal() {
            return Err(TarError::InvalidInput);
        }
        record.progress = progress;
        Ok(())
    }

    /// Menyelesaikan goal bila semua child sudah terminal.
    pub fn complete(&mut self, id: GoalId) -> Result<(), TarError> {
        if self.has_active_child(id) {
            return Err(TarError::InvalidInput);
        }
        let record = self.slot_mut(id)?;
        if record.state.is_terminal() {
            return Err(TarError::InvalidInput);
        }
        record.state = GoalState::Done;
        record.progress = 100;
        Ok(())
    }

    /// Menandai goal gagal.
    pub fn fail(&mut self, id: GoalId) -> Result<(), TarError> {
        let record = self.slot_mut(id)?;
        if record.state.is_terminal() {
            return Err(TarError::InvalidInput);
        }
        record.state = GoalState::Failed;
        Ok(())
    }

    /// Goal siap dikerjakan: non-terminal, tanpa child non-terminal,
    /// prioritas tertinggi, lalu `GoalId` terkecil.
    pub fn next_ready(&self) -> Option<GoalId> {
        let mut best: Option<GoalRecord> = None;
        for record in self.goals.iter().flatten() {
            if record.state.is_terminal() || self.has_active_child(record.id) {
                continue;
            }
            best = Some(match best {
                None => *record,
                Some(current)
                    if record.priority > current.priority
                        || (record.priority == current.priority && record.id.0 < current.id.0) =>
                {
                    *record
                }
                Some(current) => current,
            });
        }
        best.map(|record| record.id)
    }

    fn insert(&mut self, record: GoalRecord) -> Result<(), TarError> {
        for slot in &mut self.goals {
            if slot.is_none() {
                *slot = Some(record);
                return Ok(());
            }
        }
        Err(TarError::CapacityExceeded)
    }

    fn slot_mut(&mut self, id: GoalId) -> Result<&mut GoalRecord, TarError> {
        for slot in &mut self.goals {
            if let Some(record) = slot {
                if record.id == id {
                    return Ok(record);
                }
            }
        }
        Err(TarError::NotFound)
    }

    fn has_active_child(&self, id: GoalId) -> bool {
        self.goals
            .iter()
            .flatten()
            .any(|goal| goal.parent == Some(id) && !goal.state.is_terminal())
    }
}

impl<const MAX_GOALS: usize> Default for GoalManager<MAX_GOALS> {
    fn default() -> Self {
        Self::new()
    }
}
