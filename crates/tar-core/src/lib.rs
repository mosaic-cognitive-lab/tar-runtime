//! TAR-0 core runtime (`#![no_std]`, zero-heap, `#![forbid(unsafe_code)]`).
//!
//! Dirancang agar satu crate yang sama dapat berjalan pada Host (`x86_64`)
//! maupun MCU bare-metal (`riscv32imc-unknown-none-elf` untuk ESP32-C3).

#![no_std]
#![forbid(unsafe_code)]

pub mod in_memory;
pub mod memory;
pub mod queue;
pub mod scheduler;
pub mod store;
pub mod types;

pub use in_memory::{FakeClock, InMemoryStore};
pub use memory::TurnArena;
pub use queue::BoundedRing;
pub use scheduler::{AgentExecutor, PumpSummary, Scheduler, ToolRegistry, TurnOutcome};
pub use store::{
    AgentRecord, Clock, EventEnvelope, PersistentStore, TimerRecord, ToolDescriptor, TurnCommit,
};
pub use types::{
    AgentId, CapabilityId, DeliveryState, EventId, EventKind, FixedBuf, IdempotencyKey,
    InvocationId, Lifecycle, ModuleId, NodeId, Revision, TarError, TimerId, TurnBudget, TurnId,
    MAX_AGENT_CAPS,
};
