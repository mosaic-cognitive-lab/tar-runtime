#![no_std]
#![no_main]

use esp_backtrace as _;
use esp_hal::rtc_cntl::sleep::{LowPower, RtcSleepConfig};
use esp_hal::rtc_cntl::{wakeup_cause, Rtc, WakeupSource};
use esp_hal::time::{Duration, Instant};
use esp_println::println;
use tar_core::{
    AgentId, AgentRecord, EventId, FakeClock, IdempotencyKey, InMemoryStore, Lifecycle,
    PersistentStore, Scheduler, TurnArena, TurnBudget,
};
use tar_edge_c3::alert::{decode_alert_tcmp, encode_alert_tcmp, AlertMeta, ALERT_FRAME_MAX_LEN};
use tar_edge_c3::runtime::{enqueue_sample, EdgeExecutor, EdgeState};
use tar_edge_c3::sleep::{plan_sleep, validate_wake_at, SleepPlan, SleepRequest};
use tar_edge_c3::trace::{trace_config, SAMPLE_TRACE_CD};
use tar_edge_c3::trs::{ReflexEngine, ReflexState};
use tar_edge_c3::BANNER;

esp_bootloader_esp_idf::esp_app_desc!();

const AGENT: AgentId = AgentId(1);
const MAX_PAYLOAD: usize = 256;
const EDGE_SLEEP_MS: u64 = 2_000;
const RTC_SLEEP_MS: u64 = 1_500;
const SLEEP_MARKER_MAGIC: u32 = 0x5441_5245; // "TARE"

// RTC fast RAM yang bertahan melewati deep sleep; marker membedakan cold boot dari wake.
#[esp_hal::ram(unstable(rtc_fast, persistent))]
static mut SLEEP_MARKER: u32 = 0;
#[esp_hal::ram(unstable(rtc_fast, persistent))]
static mut SLEEP_WAKE_AT_LO: u32 = 0;
#[esp_hal::ram(unstable(rtc_fast, persistent))]
static mut SLEEP_WAKE_AT_HI: u32 = 0;

fn read_rtc_u32(ptr: *const u32) -> u32 {
    // SAFETY: pointer menunjuk static RTC persisten milik modul ini.
    unsafe { core::ptr::read_volatile(ptr) }
}

fn write_rtc_u32(ptr: *mut u32, value: u32) {
    // SAFETY: pointer menunjuk static RTC persisten milik modul ini.
    unsafe { core::ptr::write_volatile(ptr, value) }
}

const BUDGET: TurnBudget = TurnBudget {
    max_steps: 4,
    max_tool_calls: 0,
    max_output_bytes: 64,
    max_scratch_bytes: 256,
};

fn print_hex(bytes: &[u8]) {
    let mut out = [0u8; ALERT_FRAME_MAX_LEN * 2];
    let mut len = 0usize;
    let digits = b"0123456789abcdef";
    for &byte in bytes {
        if len + 2 > out.len() {
            break;
        }
        out[len] = digits[(byte >> 4) as usize];
        out[len + 1] = digits[(byte & 0x0f) as usize];
        len += 2;
    }
    match core::str::from_utf8(&out[..len]) {
        Ok(text) => println!("{}", text),
        Err(_) => println!("<hex-error>"),
    }
}

#[esp_hal::main]
fn main() -> ! {
    let peripherals = esp_hal::init(esp_hal::Config::default());
    let rtc = Rtc::new(peripherals.RTC_TIMER);
    let rtc_ms = rtc.time_since_power_up().as_millis();
    let wake = wakeup_cause();
    let timer_wake = wake.contains(WakeupSource::Timer);
    let marker = read_rtc_u32(&raw const SLEEP_MARKER);

    println!();
    println!("{} Phase 2B edge profile A", BANNER);
    println!(
        "boot: rtc_ms={} wake_cause_timer={} wake_cause_empty={} rtc_marker=0x{:08x}",
        rtc_ms,
        timer_wake,
        wake.is_empty(),
        marker
    );
    if marker == SLEEP_MARKER_MAGIC {
        let lo = read_rtc_u32(&raw const SLEEP_WAKE_AT_LO);
        let hi = read_rtc_u32(&raw const SLEEP_WAKE_AT_HI);
        let wake_at = (u64::from(hi) << 32) | u64::from(lo);
        write_rtc_u32(&raw mut SLEEP_MARKER, 0);
        println!(
            "wake: RTC timer (SleepUntil due) wake_at_utc_ms={} -> state recovered after deep sleep",
            wake_at
        );
        println!("{} wake trace complete", BANNER);
        // Heartbeat keeps the wake proof observable after USB-Serial-JTAG re-enumerates,
        // then the node idles (sleep until the next scheduled event).
        let delay = esp_hal::delay::Delay::new();
        for beat in 1..=25u32 {
            delay.delay_millis(200);
            println!("{} wake heartbeat {}/25", BANNER, beat);
        }
        println!("{} idle after wake (heartbeat stopped)", BANNER);
        loop {}
    }
    println!("boot: cold boot (no SleepUntil marker; fresh trace)");

    // 1. Loop refleks TRS + frame TCMP alert di atas sampel sintetis deterministik.
    let config = trace_config();
    println!(
        "TRS config: threshold={} cd, hysteresis={} cd, release={} cd",
        config.threshold_cd,
        config.hysteresis_cd,
        config.release_level_cd()
    );
    let mut engine = match ReflexEngine::new(config) {
        Ok(engine) => engine,
        Err(_) => {
            println!("TRS init failed");
            loop {}
        }
    };
    for (i, sample) in SAMPLE_TRACE_CD.iter().copied().enumerate() {
        let decision = engine.observe(sample);
        let state_name = match decision.state {
            ReflexState::Normal => "Normal",
            ReflexState::Alerted => "Alerted",
        };
        match decision.alert {
            Some(alert) => {
                println!(
                    "sample[{}]={} cd -> {} ALERT seq={}",
                    i, sample, state_name, alert.sequence
                );
                let meta = AlertMeta::edge_default(
                    u64::from(alert.sequence),
                    1_700_000_000_000 + (i as u64) * 1_000,
                );
                let mut frame = [0u8; ALERT_FRAME_MAX_LEN];
                match encode_alert_tcmp(&alert, &meta, &mut frame) {
                    Ok(written) => {
                        println!("TCMP alert frame ({} bytes):", written);
                        print_hex(&frame[..written]);
                        match decode_alert_tcmp(&frame[..written]) {
                            Ok((decoded, consumed)) => {
                                println!(
                                    "TCMP decode ok: kind=Event payload_type=0x{:04x} msg_id={} ts_ms={} consumed={} crc=ok",
                                    decoded.envelope.payload_type,
                                    decoded.envelope.message_id,
                                    decoded.envelope.timestamp_ms,
                                    consumed
                                );
                                println!(
                                    "TCMP alert fields: sample={} cd threshold={} cd hysteresis={} cd seq={}",
                                    decoded.alert.sample_cd,
                                    decoded.alert.threshold_cd,
                                    decoded.alert.hysteresis_cd,
                                    decoded.alert.sequence
                                );
                            }
                            Err(_) => println!("TCMP decode FAILED"),
                        }
                    }
                    Err(_) => println!("TCMP encode FAILED"),
                }
            }
            None => println!("sample[{}]={} cd -> {} (no alert)", i, sample, state_name),
        }
    }
    println!(
        "TRS summary: samples={} alerts={} final_state={}",
        engine.sample_count(),
        engine.alert_count(),
        match engine.state() {
            ReflexState::Normal => "Normal",
            ReflexState::Alerted => "Alerted",
        }
    );

    // 2. Runtime edge di atas tar-core: Input -> alert -> SleepUntil -> plan deep sleep.
    let mut store: InMemoryStore<2, 16, 4, MAX_PAYLOAD> = InMemoryStore::new();
    let _ = store.insert_agent(AgentRecord::new(AGENT, Lifecycle::Enabled));
    let mut executor = match EdgeExecutor::new(config, EDGE_SLEEP_MS) {
        Ok(executor) => executor,
        Err(_) => {
            println!("executor init failed");
            loop {}
        }
    };
    let mut scheduler: Scheduler<2> = Scheduler::new(3);
    let mut arena_buf = [0u8; 512];
    let now = 1_700_000_000_000u64;
    let clock = FakeClock::new(now);
    let _ = enqueue_sample(
        &mut store,
        AGENT,
        EventId(1),
        1,
        3040,
        now,
        IdempotencyKey(1),
    );
    let mut arena = TurnArena::new(&mut arena_buf);
    let pumped = scheduler.pump(&mut store, &mut executor, &clock, &mut arena, BUDGET, 4);
    match pumped {
        Ok(summary) => println!(
            "pump: dispatches={} timers_materialized={} idle={}",
            summary.dispatches, summary.timers_materialized, summary.idle
        ),
        Err(_) => println!("pump FAILED"),
    }
    let wake_at = match store.load_agent(AGENT) {
        Ok(agent) => {
            let state = EdgeState::from_agent_state(&agent.state).unwrap_or_default();
            println!(
                "agent: lifecycle={} samples={} alerts={} state_rev={} wake_at_utc_ms={:?}",
                match agent.lifecycle {
                    Lifecycle::Enabled => "Enabled",
                    Lifecycle::Disabled => "Disabled",
                    Lifecycle::Sleeping => "Sleeping",
                    Lifecycle::WaitingForEvent => "WaitingForEvent",
                    Lifecycle::Faulted => "Faulted",
                    Lifecycle::Archived => "Archived",
                },
                state.sample_count,
                state.alert_count,
                agent.state_rev.0,
                agent.wake_at_utc_ms
            );
            agent.wake_at_utc_ms
        }
        Err(_) => {
            println!("agent load FAILED");
            None
        }
    };
    match plan_sleep(&store, &[AGENT], now) {
        Ok(SleepPlan::DeepSleep { wake_at_utc_ms }) => {
            println!("plan_sleep: DeepSleep wake_at_utc_ms={}", wake_at_utc_ms)
        }
        Ok(SleepPlan::StayAwake) => println!("plan_sleep: StayAwake"),
        Err(_) => println!("plan_sleep FAILED"),
    }
    if let Some(deadline) = wake_at {
        let timer_id = store
            .load_agent(AGENT)
            .ok()
            .and_then(|agent| agent.wake_timer_id)
            .unwrap_or(tar_core::TimerId(0));
        match SleepRequest::new(timer_id, deadline, now) {
            Ok(request) => println!(
                "SleepRequest ok: timer_id=0x{:016x} wake_at_utc_ms={}",
                request.timer_id.0, request.wake_at_utc_ms
            ),
            Err(_) => println!("SleepRequest FAILED"),
        }
    }
    println!(
        "guard wake_at<=now: rejected={}",
        validate_wake_at(now, now).is_err()
    );

    // 3. RTC deep sleep: simpan marker + deadline di RTC fast RAM, arm timer, lalu tidur.
    let stored_deadline = wake_at.unwrap_or(now + EDGE_SLEEP_MS);
    write_rtc_u32(&raw mut SLEEP_WAKE_AT_LO, stored_deadline as u32);
    write_rtc_u32(&raw mut SLEEP_WAKE_AT_HI, (stored_deadline >> 32) as u32);
    write_rtc_u32(&raw mut SLEEP_MARKER, SLEEP_MARKER_MAGIC);
    let mut low_power = LowPower::new(peripherals.LPWR);
    low_power.set_wakeup_deadline(Instant::now() + Duration::from_millis(RTC_SLEEP_MS));
    println!(
        "SLEEP_UNTIL rtc_deep_sleep armed_ms={} marker=0x{:08x} (wake via RTC timer)",
        RTC_SLEEP_MS, SLEEP_MARKER_MAGIC
    );
    let mut sleep_config = RtcSleepConfig::deep();
    // Pertahankan RTC fast RAM agar marker/state wake terbaca setelah deep sleep.
    sleep_config.set_rtc_fastmem_pd_en(false);
    low_power.sleep_deep(sleep_config);
}
