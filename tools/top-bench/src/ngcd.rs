// SPDX-License-Identifier: MPL-2.0
//! Synthetic Neo Geo CD rewind workload for ADR-0071 §5.5.
//!
//! Run `cargo run --release -p top-bench -- ngcd-rewind --warmup 120 --fields 1200`.
//! Only the session capture is timed. Run the normal worker job synchronously
//! afterwards so scheduling cannot change the packed records or their joins.
//! This fixture has no disc and cannot fill the in-play row.

use super::{Options, Sink};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    num::NonZeroU64,
    time::{Duration, Instant},
};
use top_core::ngcd::{
    Board, Firmware, Ngcd, NgcdTimebase, Profile, Region, SYSTEM_ROM_LEN, ZOOM_ROM_LEN,
};
use top_host_api::{
    CoreSession, ExecutionPhase, FrameOutputs, HostEvent, HostEventKind, RunControl, RunOutcome,
    VideoOut,
};
use top_runtime::PlaybackConfig;
use top_session::{NgcdSession, RewindSample};

pub(super) const FIELDS: u32 = 1_200;
const BUDGET: usize = PlaybackConfig::REWIND_BYTES;

fn fixture() -> Result<(NgcdSession, String), String> {
    let mut system = vec![0; SYSTEM_ROM_LEN];
    system[..8].copy_from_slice(&[0, 0x10, 0xd0, 0, 0, 0xc0, 1, 0]);
    // The 68000 increments a counter on one page and rewrites a constant
    // on another. Holding A adds a burst across fourteen more DRAM pages.
    let mut code: Vec<u16> = vec![
        0x5241, // addq.w #1,d1
        0x33c1, 0x0010, 0, // move.w d1,$100000
        0x33fc, 0x55aa, 0x0010, 0x1000, // move.w #$55aa,$101000
        0x1039, 0x0030, 0, // move.b $300000,d0
        0x0800, 4,      // btst #4,d0 (active low)
        0x66e4, // bne.s start
    ];
    for page in 2..16 {
        code.extend([0x33c1, 0x0010, page << 12]);
    }
    code.push(0x608e); // bra.s start (57 words)
    for (bytes, word) in system[0x100..].chunks_exact_mut(2).zip(code) {
        bytes.copy_from_slice(&word.to_be_bytes());
    }
    let hash = format!("{:x}", Sha256::digest(&system));
    let firmware = Firmware::from_normalized(system.into(), vec![0; ZOOM_ROM_LEN].into())
        .map_err(|error| format!("NGCD fixture: {error:?}"))?;
    let profile = Profile {
        board: Board::EarlyTop,
        region: Region::Japan,
    };
    let system = Ngcd::boot(profile, firmware, None, NonZeroU64::MIN)
        .map_err(|error| format!("NGCD boot: {error:?}"))?;
    let mut session = NgcdSession::from_ngcd_system(system);
    if !session.configure_rewind(BUDGET, usize::MAX) {
        return Err("NGCD rewind unavailable".into());
    }
    Ok((session, hash))
}

fn field(session: &mut NgcdSession, index: u32) -> Result<Duration, String> {
    let buttons = if index % 16 < 2 { 1 << 8 } else { 0 };
    session
        .push_event(HostEvent {
            at: Some(session.cut()),
            kind: HostEventKind::Pad { port: 0, buttons },
        })
        .map_err(|error| format!("NGCD input: {error:?}"))?;
    let control = RunControl {
        video: true,
        audio: true,
        audio_never_needed: false,
        phase: ExecutionPhase::Retained,
    };
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut Sink,
        effects: &mut Sink,
    };
    if session.run_frame(control, &mut out) != RunOutcome::FrameDone {
        return Err(format!("NGCD stopped in field {index}"));
    }
    let start = Instant::now();
    let capture = session.capture_rewind();
    let elapsed = start.elapsed();
    let capture = capture
        .map_err(|error| format!("NGCD capture: {error:?}"))?
        .ok_or_else(|| format!("no capture for field {index}"))?;
    if let Some(result) = capture.compress()
        && !session.accept_rewind(result)
    {
        return Err(format!("rejected compression for field {index}"));
    }
    Ok(elapsed)
}

#[derive(Debug, Eq, PartialEq, Serialize)]
struct Spread<T> {
    p50: T,
    p99: T,
}

fn spread<T: Copy + Ord>(mut values: Vec<T>) -> Spread<T> {
    values.sort_unstable();
    let rank = |percent: usize| values[(values.len() * percent).div_ceil(100) - 1];
    Spread {
        p50: rank(50),
        p99: rank(99),
    }
}

fn seconds_per_field() -> f64 {
    let (numerator, denominator) = NgcdTimebase::FIELD_RATE;
    f64::from(denominator) / f64::from(numerator)
}

// Project full-resolution retention using the mean cost of whole steps.
// The mirror is paid once, and old cuts are never assumed to coarsen.
fn capacity(fields: u32, mirror: usize, steps: usize) -> f64 {
    let remaining = u64::try_from(BUDGET - mirror).unwrap();
    let fits = remaining * u64::from(fields) / u64::try_from(steps).unwrap();
    f64::from(u32::try_from(fits).unwrap()) * seconds_per_field()
}

fn measure(warmup: u32, fields: u32, cpu: Option<usize>) -> Result<serde_json::Value, String> {
    let end = warmup.checked_add(fields).ok_or("too many fields")?;
    let (mut session, hash) = fixture()?;
    // The first capture establishes the mirror and has no undo record.
    for index in 0..warmup {
        field(&mut session, index)?;
    }
    let mut samples = Vec::new();
    let mut times = Vec::new();
    for index in warmup..end {
        times.push(field(&mut session, index)?);
        samples.push(session.rewind_sample().ok_or("missing NGCD undo step")?);
    }
    let (cuts, held, limited) = session.rewind_storage();
    if limited || cuts != usize::try_from(end).unwrap() {
        return Err("NGCD sample exceeded the history budget".into());
    }
    let distribution =
        |metric: fn(&RewindSample) -> usize| spread(samples.iter().map(metric).collect());
    let steps = samples.iter().map(|s| s.step_bytes).sum();
    let mirror = samples.iter().map(|s| s.mirror_bytes).max().unwrap();
    let seconds = capacity(fields, mirror, steps);
    let elapsed = spread(times);
    let percent = elapsed.p99.as_secs_f64() * 100.0 / seconds_per_field();
    let state = session
        .state_hash()
        .map_err(|e| format!("NGCD state: {e:?}"))?;
    Ok(serde_json::json!({
        "workload": "ngcd-rewind",
        "synthetic": true,
        "target": format!("{}-{}", env::consts::ARCH, env::consts::OS),
        "cpu": cpu,
        "system_sha256": hash,
        "state": format!("{state:016x}"),
        "warmup": warmup,
        "fields": fields,
        "stamped_pages": distribution(|s| s.stamped),
        "changed_pages": distribution(|s| s.changed),
        "packed_record_bytes": distribution(|s| s.record_bytes),
        "capture_ns": {"p50": elapsed.p50.as_nanos(), "p99": elapsed.p99.as_nanos()},
        "capture_p99_field_percent": percent,
        "history_bytes_including_warmup": held,
        "mirror_bytes": mirror,
        "measured_step_bytes": steps,
        "estimated_seconds_512_mib": seconds,
        "synthetic_within_limits": percent <= 5.0 && seconds >= 5.0,
    }))
}

pub(super) fn run(opts: &Options, cpu: Option<usize>) -> Result<(), String> {
    if opts.fields < FIELDS
        || opts.family.is_some()
        || opts.firmware.is_some()
        || opts.baseline.is_some()
    {
        return Err("ngcd-rewind requires at least 1200 fields and takes no family, firmware or comparison baseline".into());
    }
    let report = measure(opts.warmup, opts.fields, cpu)?;
    let json = serde_json::to_string_pretty(&report).map_err(|error| error.to_string())?;
    println!("{json}");
    if let Some(path) = &opts.json {
        fs::write(path, json).map_err(|error| error.to_string())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ngcd_rewind_uses_nearest_ranks_and_charges_the_mirror_once() {
        let ranks = spread((1..=FIELDS).rev().collect());
        assert_eq!(ranks.p50, 600);
        assert_eq!(ranks.p99, 1_188);
        // After the mirror, 3,001 bytes buy 300 complete steps of 10 bytes.
        let seconds = capacity(1_200, BUDGET - 3_001, 12_000);
        assert!((seconds - 300.0 * 2_112.0 / 125_875.0).abs() < 1e-12);
    }

    #[test]
    fn ngcd_rewind_excludes_warmup_and_measures_both_write_patterns() {
        let report = measure(1, 5, None).unwrap();
        assert_eq!(report["synthetic"], true);
        assert_eq!(report["fields"], 5);
        let count = |key: &str, rank: &str| report[key][rank].as_u64().unwrap();
        assert!(count("changed_pages", "p50") < count("changed_pages", "p99"));
        assert!(count("changed_pages", "p99") >= 15);
        assert!(count("stamped_pages", "p50") > count("changed_pages", "p50"));
        assert!(count("packed_record_bytes", "p50") > 0);
        let bytes = |key: &str| report[key].as_u64().unwrap();
        assert_eq!(
            bytes("history_bytes_including_warmup"),
            bytes("mirror_bytes") + bytes("measured_step_bytes")
        );
    }

    #[test]
    fn ngcd_rewind_replays_packed_steps_and_state() {
        let (mut session, _) = fixture().unwrap();
        field(&mut session, 0).unwrap();
        assert!(session.rewind_sample().is_none());
        let initial = session.state_hash().unwrap();
        let replay = |session: &mut NgcdSession| {
            let mut steps = Vec::new();
            for index in 1..=4 {
                field(session, index).unwrap();
                steps.push(session.rewind_sample().unwrap());
            }
            (steps, session.state_hash().unwrap())
        };
        let forward = replay(&mut session);
        session.rewind(4).unwrap();
        assert_eq!(session.state_hash().unwrap(), initial);
        assert_eq!(replay(&mut session), forward);
    }
}
