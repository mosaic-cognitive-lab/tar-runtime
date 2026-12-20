//! Host demo: replays the firmware trace, emits TCMP alert frames, and shows
//! `SleepUntil` surviving a store restart. No emulator or board required.

use std::env;
use std::fs;
use std::io::{self, IsTerminal};
use std::path::PathBuf;
use std::process::ExitCode;

use tar_core::{
    AgentId, AgentRecord, EventId, FakeClock, IdempotencyKey, Lifecycle, PersistentStore,
    Scheduler, TurnArena, TurnBudget,
};
use tar_edge_c3::alert::{decode_alert_tcmp, encode_alert_tcmp, AlertMeta, ALERT_FRAME_MAX_LEN};
use tar_edge_c3::runtime::{enqueue_sample, EdgeExecutor, EdgeState};
use tar_edge_c3::sleep::{plan_sleep, validate_wake_at, SleepPlan, SleepRequest};
use tar_edge_c3::trace::{trace_config, SAMPLE_TRACE_CD};
use tar_edge_c3::trs::{ReflexEngine, ReflexState};
use tar_edge_c3::BANNER;
use tar_store_host::WalStore;

const AGENT: AgentId = AgentId(1);
const MAX_PAYLOAD: usize = 256;
const NOW_MS: u64 = 1_700_000_000_000;
const SLEEP_MS: u64 = 2_000;
const BUDGET: TurnBudget = TurnBudget {
    max_steps: 4,
    max_tool_calls: 0,
    max_output_bytes: 64,
    max_scratch_bytes: 256,
};

struct Style {
    enabled: bool,
}

impl Style {
    fn from_env(no_color: bool) -> Self {
        let term_ok = env::var("TERM").map_or(true, |term| term != "dumb");
        let forced = env::var("FORCE_COLOR").is_ok_and(|value| value != "0" && !value.is_empty());
        let enabled = !no_color
            && env::var_os("NO_COLOR").is_none()
            && (forced || (term_ok && io::stdout().is_terminal()));
        Self { enabled }
    }

    fn paint(&self, code: &str, text: &str) -> String {
        if self.enabled {
            format!("\x1b[{code}m{text}\x1b[0m")
        } else {
            text.to_string()
        }
    }

    fn heading(&self, text: &str) -> String {
        self.paint("1;36", text)
    }

    fn alert(&self, text: &str) -> String {
        self.paint("1;33", text)
    }

    fn result(&self, text: &str) -> String {
        self.paint("1;32", text)
    }
}

fn help() -> &'static str {
    "TAR-EDGE-C3 host demo: replay the firmware trace and show durable SleepUntil.

Usage:
  cargo run -q -p tar-edge-c3 --example edge_demo
  cargo run -q -p tar-edge-c3 --example edge_demo -- --no-color

Options:
  --no-color   plain text even on a terminal (NO_COLOR=1 also disables color;
               FORCE_COLOR=1 forces color when stdout is redirected)
  -h, --help   show this help

Examples:
  cargo run -q -p tar-edge-c3 --example edge_demo
  cargo run -q -p tar-edge-c3 --example edge_demo -- --no-color
"
}

fn state_name(state: ReflexState) -> &'static str {
    match state {
        ReflexState::Normal => "Normal",
        ReflexState::Alerted => "Alerted",
    }
}

fn lifecycle_name(lifecycle: Lifecycle) -> &'static str {
    match lifecycle {
        Lifecycle::Enabled => "Enabled",
        Lifecycle::Disabled => "Disabled",
        Lifecycle::Sleeping => "Sleeping",
        Lifecycle::WaitingForEvent => "WaitingForEvent",
        Lifecycle::Faulted => "Faulted",
        Lifecycle::Archived => "Archived",
    }
}

fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

fn temp_wal() -> PathBuf {
    let path = std::env::temp_dir().join(format!("tar-edge-demo-{}.twal", std::process::id()));
    let _ = fs::remove_file(&path);
    path
}

fn cleanup_wal(path: &PathBuf) {
    let _ = fs::remove_file(path);
    let _ = fs::remove_file(path.with_extension("compact.tmp"));
}

fn opt_ms(value: Option<u64>) -> String {
    value.map_or_else(|| "none".to_string(), |ms| ms.to_string())
}

fn print_alert(index: u32, frame: &[u8], style: &Style) {
    let (decoded, consumed) = decode_alert_tcmp(frame).expect("encoded alert must decode");
    println!(
        "  {} frame {} bytes",
        style.alert(&format!("alert {index}")),
        frame.len()
    );
    println!("    hex   : {}", hex(&frame[..44]));
    println!("            {}", hex(&frame[44..]));
    println!(
        "    decode: kind=Event payload_type=0x{:04x} msg_id={} ts_ms={} consumed={} crc=ok",
        decoded.envelope.payload_type,
        decoded.envelope.message_id,
        decoded.envelope.timestamp_ms,
        consumed
    );
    println!(
        "    fields: sample={} cd threshold={} cd hysteresis={} cd seq={}",
        decoded.alert.sample_cd,
        decoded.alert.threshold_cd,
        decoded.alert.hysteresis_cd,
        decoded.alert.sequence
    );
}

fn main() -> ExitCode {
    let mut no_color = false;
    for arg in env::args().skip(1) {
        match arg.as_str() {
            "--no-color" => no_color = true,
            "--help" | "-h" => {
                print!("{}", help());
                return ExitCode::SUCCESS;
            }
            other => {
                eprintln!("error: unknown option '{other}'");
                eprintln!(
                    "fix: run `cargo run -q -p tar-edge-c3 --example edge_demo -- --help` for usage"
                );
                return ExitCode::from(2);
            }
        }
    }
    let style = Style::from_env(no_color);

    println!(
        "{} host demo (same trace as firmware, no hardware needed)",
        BANNER
    );
    println!();

    let config = trace_config();
    println!("{}", style.heading("[1/3] TRS reflex trace"));
    println!(
        "  config : threshold={} cd, hysteresis={} cd, release={} cd",
        config.threshold_cd,
        config.hysteresis_cd,
        config.release_level_cd()
    );
    let mut engine = ReflexEngine::new(config).expect("default trace config is valid");
    let mut alerts = Vec::new();
    let mut trace_parts = Vec::new();
    for (i, sample) in SAMPLE_TRACE_CD.iter().copied().enumerate() {
        let decision = engine.observe(sample);
        let mut part = format!("{sample} {}", state_name(decision.state));
        if let Some(alert) = decision.alert {
            part.push_str(&style.alert(&format!(" [ALERT {}]", alert.sequence)));
            let meta =
                AlertMeta::edge_default(u64::from(alert.sequence), NOW_MS + (i as u64) * 1_000);
            let mut frame = [0u8; ALERT_FRAME_MAX_LEN];
            let written = encode_alert_tcmp(&alert, &meta, &mut frame).expect("alert frame buffer");
            alerts.push((alert.sequence, frame, written));
        }
        trace_parts.push(part);
    }
    println!("  trace  : {}", trace_parts.join(" | "));
    for (sequence, frame, written) in &alerts {
        print_alert(*sequence, &frame[..*written], &style);
    }
    println!(
        "  summary: samples={} alerts={} final_state={}",
        engine.sample_count(),
        engine.alert_count(),
        state_name(engine.state())
    );
    println!();

    let path = temp_wal();
    let stored_deadline;
    {
        let mut store: WalStore<MAX_PAYLOAD> =
            WalStore::open(&path, true).expect("temporary WAL must open");
        store
            .upsert_agent(AgentRecord::new(AGENT, Lifecycle::Enabled))
            .expect("agent insert");
        let mut executor = EdgeExecutor::new(config, SLEEP_MS).expect("executor config");
        let mut scheduler: Scheduler<4> = Scheduler::new(3);
        let clock = FakeClock::new(NOW_MS);
        enqueue_sample(
            &mut store,
            AGENT,
            EventId(1),
            1,
            3040,
            NOW_MS,
            IdempotencyKey(1),
        )
        .expect("sample enqueue");
        let mut arena_buf = [0u8; 512];
        let mut arena = TurnArena::new(&mut arena_buf);
        let summary = scheduler
            .pump(&mut store, &mut executor, &clock, &mut arena, BUDGET, 4)
            .expect("pump succeeds");
        println!("{}", style.heading("[2/3] SleepUntil plan"));
        println!(
            "  pump   : dispatches={} timers_materialized={} idle={}",
            summary.dispatches, summary.timers_materialized, summary.idle
        );
        let agent = store.load_agent(AGENT).expect("agent loads");
        let state = EdgeState::from_agent_state(&agent.state).unwrap_or_default();
        println!(
            "  agent  : lifecycle={} samples={} alerts={} state_rev={} wake_at_utc_ms={}",
            lifecycle_name(agent.lifecycle),
            state.sample_count,
            state.alert_count,
            agent.state_rev.0,
            opt_ms(agent.wake_at_utc_ms)
        );
        match plan_sleep(&store, &[AGENT], NOW_MS).expect("sleep plan") {
            SleepPlan::DeepSleep { wake_at_utc_ms } => {
                println!("  plan   : DeepSleep wake_at_utc_ms={wake_at_utc_ms}");
            }
            SleepPlan::StayAwake => println!("  plan   : StayAwake"),
        }
        stored_deadline = agent.wake_at_utc_ms;
        if let Some(deadline) = stored_deadline {
            let timer_id = agent.wake_timer_id.unwrap_or(tar_core::TimerId(0));
            let request =
                SleepRequest::new(timer_id, deadline, NOW_MS).expect("deadline is in the future");
            println!(
                "  request: timer_id=0x{:016x} wake_at_utc_ms={}",
                request.timer_id.0, request.wake_at_utc_ms
            );
        }
        println!(
            "  guard  : wake_at<=now rejected={}",
            validate_wake_at(NOW_MS, NOW_MS).is_err()
        );
        println!();
    }

    {
        let mut store: WalStore<MAX_PAYLOAD> =
            WalStore::open(&path, true).expect("WAL reopens after restart");
        let agent = store.load_agent(AGENT).expect("agent recovered");
        let state = EdgeState::from_agent_state(&agent.state).unwrap_or_default();
        println!("{}", style.heading("[3/3] Restart recovery"));
        println!(
            "  reload : lifecycle={} alerts={} wake_at_utc_ms={}",
            lifecycle_name(agent.lifecycle),
            state.alert_count,
            opt_ms(agent.wake_at_utc_ms)
        );
        let mut executor = EdgeExecutor::new(config, SLEEP_MS).expect("executor config");
        let mut scheduler: Scheduler<4> = Scheduler::new(3);
        let mut clock = FakeClock::new(NOW_MS + SLEEP_MS - 1);
        let mut arena_buf = [0u8; 512];
        let mut arena = TurnArena::new(&mut arena_buf);
        let early = scheduler
            .pump(&mut store, &mut executor, &clock, &mut arena, BUDGET, 4)
            .expect("early pump succeeds");
        println!(
            "  before : timers_materialized={} dispatches={} idle={}",
            early.timers_materialized, early.dispatches, early.idle
        );
        clock.advance_ms(1);
        let mut arena = TurnArena::new(&mut arena_buf);
        let due = scheduler
            .pump(&mut store, &mut executor, &clock, &mut arena, BUDGET, 4)
            .expect("due pump succeeds");
        let agent = store.load_agent(AGENT).expect("agent loads after wake");
        let state = EdgeState::from_agent_state(&agent.state).unwrap_or_default();
        println!(
            "  at due : timers_materialized={} dispatches={} lifecycle={} wake_at_utc_ms={} alerts={}",
            due.timers_materialized,
            due.dispatches,
            lifecycle_name(agent.lifecycle),
            opt_ms(agent.wake_at_utc_ms),
            state.alert_count
        );
        println!();
        let deadline = stored_deadline.map_or_else(|| "none".to_string(), |ms| ms.to_string());
        let summary = format!(
            "Result: {} alerts, {} TCMP frames decoded ({} bytes each), SleepUntil wake_at_utc_ms={} materialized after restart",
            engine.alert_count(),
            alerts.len(),
            ALERT_FRAME_MAX_LEN,
            deadline
        );
        println!("{}", style.result(&summary));
    }
    cleanup_wal(&path);
    ExitCode::SUCCESS
}
