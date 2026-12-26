// SPDX-License-Identifier: MPL-2.0
//! Measure retained Mega CD fields with the same rotating stamp as the
//! session picture tests. No external firmware, media or profiling hooks.
use super::{Options, Report, frame, save_and_compare};
use sha1::{Digest, Sha1};
use std::{collections::BTreeMap, env};
use top_core::MdCd;
use top_host_api::{CoreSession, HostEvent, HostEventKind};
use top_runtime::performance::{self, Stage};
use top_session::{MCD_RESOLUTION_KEY, NativeSession};

#[path = "../../../crates/top-session/tests/support/mcd.rs"]
mod fixture;

fn playback(
    session: &mut NativeSession<MdCd>,
    scale: usize,
    warmup: u32,
    fields: u32,
    count: bool,
) -> Result<(u32, u64, performance::Measurement), String> {
    if warmup < 4 {
        return Err("Mega CD rotation needs at least four warm-up fields".into());
    }
    for _ in 1..warmup {
        frame(session)?;
    }
    let before = frame(session)?;
    let width = before.width;
    let mut flipped = fixture::check_tile(before, scale);
    let start = session.cut().edge;
    let (result, meter) = performance::measure(count, Stage::Presentation, |_| {
        for _ in 0..fields {
            let shown = frame(session)?;
            if shown.width != width || shown.height as usize != 224 * scale {
                return Err(String::from("Mega CD rotation changed resolution"));
            }
            // The first dot straddles the diagonal. Its top and bottom must
            // differ at higher detail even if the native frame was enlarged.
            flipped = !flipped;
            let at = 64 * scale * shown.pitch as usize + 64 * (width as usize / 320) * 4;
            let pixel = |y: usize| {
                let offset = at + y * shown.pitch as usize;
                u32::from_ne_bytes(shown.pixels[offset..offset + 4].try_into().unwrap())
            };
            let (red, blue) = (0xff_0000, 0x00_00ff);
            let (top, bottom) = if flipped { (red, blue) } else { (blue, red) };
            if pixel(0) != top || (scale > 1 && pixel(scale - 1) != bottom) {
                return Err(String::from("stale or unscaled Mega CD stamp"));
            }
        }
        Ok(())
    });
    result?;
    let ticks = session.cut().edge - start;
    Ok((width, ticks, meter))
}

fn measure(
    detail: &str,
    cpu: Option<usize>,
    warmup: u32,
    fields: u32,
    count: bool,
) -> Result<Report, String> {
    let scale = match detail {
        "default" | "native" => 1,
        "2x" => 2,
        "4x" => 4,
        _ => return Err(super::USAGE.into()),
    };
    let program = fixture::program();
    let mut session =
        NativeSession::new_cd(fixture::machine(&program)).map_err(|error| format!("{error:?}"))?;
    if detail != "default" {
        session
            .push_event(HostEvent {
                at: None,
                kind: HostEventKind::Option {
                    key: MCD_RESOLUTION_KEY.into(),
                    value: detail.into(),
                },
            })
            .map_err(|error| format!("{error:?}"))?;
    }
    let (width, ticks, meter) = playback(&mut session, scale, warmup, fields, count)?;
    let hz = session.ticks_per_second().get();
    let state = session.state_hash().map_err(|error| format!("{error:?}"))?;
    let root = Stage::Presentation as usize;
    let rate = meter
        .instructions
        .map(|n| u64::try_from(u128::from(n[root]) * u128::from(hz) / u128::from(ticks)).unwrap());
    let ms = meter.wall[root].as_secs_f64() * 1000.0 / f64::from(fields);
    Ok(Report {
        version: 1,
        target: format!(
            "{}-{}-mcd-rotation-{detail}",
            env::consts::ARCH,
            env::consts::OS
        ),
        cpu,
        sha1: format!("{:x}", Sha1::digest(&program)),
        firmware_sha1: None,
        warmup,
        fields,
        ticks,
        hz,
        width,
        vdp_columns: session.video_columns(),
        state,
        plain_instructions_per_second: rate,
        plain_ms_per_field: ms,
        profiled_ms_per_field: None,
        stages: BTreeMap::new(),
    })
}

pub(super) fn run(detail: &str, opts: &Options, cpu: Option<usize>) -> Result<(), String> {
    let report = measure(detail, cpu, opts.warmup, opts.fields, !opts.wall_only)?;
    println!(
        "{} cpu={cpu:?} fields={} ticks={} state={:016x} host instr/emu s={:?} {:.3} ms/field",
        opts.workload,
        report.fields,
        report.ticks,
        report.state,
        report.plain_instructions_per_second,
        report.plain_ms_per_field
    );
    save_and_compare(&report, opts)
}

#[test]
fn rotation_benchmark_reaches_the_same_cut_and_state_at_every_detail() {
    let plain = measure("default", None, 4, 2, false).unwrap();
    assert!(plain.ticks > 0);
    for detail in ["native", "2x", "4x"] {
        let row = measure(detail, None, 4, 2, false).unwrap();
        assert_eq!((row.ticks, row.state), (plain.ticks, plain.state));
        assert_eq!(row.sha1, plain.sha1);
    }
}
