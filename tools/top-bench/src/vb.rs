// SPDX-License-Identifier: MPL-2.0
//! Single-thread Nintendo Virtual Boy workloads for Exact-profile measurement
//! (`docs/research/vb/plan.md` D8, ticket VB-PERF).
//!
//! Four deterministic scenes, no external ROMs:
//! - `vb-idle`: halted CPU, VIP display and empty backdrop drawing, VSU idle.
//! - `vb-typical`: active V810 work-RAM loop, 3 full-screen normal worlds,
//!   64 active objects, and 5 active VSU channels (4 wave + noise).
//! - `vb-heavy`: active V810 loop, 6 full-screen worlds (normal, H-bias,
//!   affine, objects), 1,024 active objects, and all 6 VSU channels (sweep +
//!   noise).
//! - `vb-heavy-colour`: same heavy scene with `vb.auto_colour = on` to
//!   measure the colour-origin tracing path.

use std::{collections::BTreeMap, hint::black_box, num::NonZeroU64};

use sha1::{Digest, Sha1};
use top_host_api::{
    AddressSpace, CoreSession, ExecutionPhase, FrameOutputs, HostEvent, HostEventKind, Probe as _,
    RunControl, RunOutcome, VideoOut,
};
use top_runtime::performance::{self, Stage};
use top_session::vb::{VB_AUTO_COLOUR_KEY, VbSession};

use super::{Options, Report, Row, Sink, save_and_compare};

#[derive(Clone, Copy)]
pub(super) enum Workload {
    Idle,
    Typical,
    Heavy,
    HeavyColour,
}

impl Workload {
    pub(super) fn parse(name: &str) -> Option<Self> {
        match name {
            "vb-idle" => Some(Self::Idle),
            "vb-typical" => Some(Self::Typical),
            "vb-heavy" => Some(Self::Heavy),
            "vb-heavy-colour" => Some(Self::HeavyColour),
            _ => None,
        }
    }

    fn rom(self) -> Vec<u8> {
        let mut program: Vec<u16> = Vec::new();
        // r4 = 0x0006_0000 (VIP register window via signed disp -0x7e0..).
        program.extend([0xbc80, 0x0006]);
        for (disp, value) in [
            (0xf824_u16, 0x20_u16), // BRTA
            (0xf826, 0x30),         // BRTB
            (0xf828, 0x18),         // BRTC
            (0xf860, 0xe4),         // GPLT0
            (0xf862, 0xb1),         // GPLT1
            (0xf868, 0xe4),         // JPLT0
            (0xf848, 0x03ff),       // SPT0..SPT3
            (0xf84a, 0x03ff),
            (0xf84c, 0x03ff),
            (0xf84e, 0x03ff),
            (0xf842, 0x0002), // XPCTRL: enable drawing
            (0xf822, 0x0202), // DPCTRL: enable display + sync
        ] {
            // MOVEA value, r0, r5; ST.H r5, disp[r4]
            program.extend([0xa0a0, value, 0xd4a4, disp]);
        }

        if matches!(self, Self::Idle) {
            program.push(0x6800); // HALT
            program.push(0x8000); // BR 0
        } else {
            // Configure VSU channels (base 0x0100_0000 in r6).
            program.extend([0xbcc0, 0x0100]); // MOVHI 0x0100, r0, r6
            // Write a triangle-ish wave into wave table 0 (32 steps, 4 bytes apart).
            for step in 0_u16..32 {
                let sample = if step < 16 { step * 4 } else { (31 - step) * 4 };
                program.extend([0xa0a0, sample, 0xd0a6, step * 4]); // ST.B r5, disp[r6]
            }
            let channels: u16 = if matches!(self, Self::Typical) { 4 } else { 5 };
            for ch in 0..channels {
                let base = 0x0400 + ch * 0x40;
                for (off, val) in [
                    (0x04_u16, 0xee_u16),     // SxLRV
                    (0x08, 0x40 + ch * 0x13), // SxFQL
                    (0x0c, 0x05),             // SxFQH
                    (0x10, 0xf2),             // SxEV0
                    (0x14, 0x03),             // SxEV1 (env on + repeat)
                    (0x18, 0x00),             // SxRAM (wave 0)
                    (0x00, 0x80),             // SxINT (enable)
                ] {
                    program.extend([0xa0a0, val, 0xd0a6, base + off]);
                }
            }
            if !matches!(self, Self::Typical) {
                // Channel 5 frequency sweep active (bit 6 enable, bit 4 clear = sweep,
                // bits 1..0 keep envelope on + repeat).
                program.extend([0xa0a0, 0x43, 0xd0a6, 0x0514]); // S5EV1
                program.extend([0xa0a0, 0x13, 0xd0a6, 0x051c]); // S5SWP
            }
            // Channel 6 noise active.
            let nbase = 0x0540_u16;
            for (off, val) in [
                (0x04_u16, 0x88_u16),
                (0x08, 0x80),
                (0x0c, 0x03),
                (0x10, 0xc1),
                (0x14, 0x23),
                (0x00, 0x80),
            ] {
                program.extend([0xa0a0, val, 0xd0a6, nbase + off]);
            }

            // Active V810 work-RAM loop: r7 = 0x0500_0000, increment r8 and store to WRAM.
            program.extend([0xbce0, 0x0500]); // MOVHI 0x0500, r0, r7
            program.extend([0x4100]); // MOV 0, r8
            // Loop body (6 bytes before JR):
            //   ADD 1, r8       : 0x4501
            //   ST.H r8, 0[r7]  : 0xd507, 0x0000
            //   JR -6           : 0xabff, 0xfffa
            program.extend([0x4501, 0xd507, 0x0000, 0xabff, 0xfffa]);
        }

        // Fit in 4 KiB ROM with reset vector at 0x0ff0 jumping to offset 0x0000.
        let mut rom = vec![0u8; 0x1000];
        for (index, word) in program.into_iter().enumerate() {
            rom[index * 2..index * 2 + 2].copy_from_slice(&word.to_le_bytes());
        }
        // Reset vector at 0x0ff0: JR -0x0ff0 (disp26 = 0x03ff_f010).
        rom[0x0ff0..0x0ff2].copy_from_slice(&0xabff_u16.to_le_bytes());
        rom[0x0ff2..0x0ff4].copy_from_slice(&0xf010_u16.to_le_bytes());
        rom
    }
}

fn boot(workload: Workload) -> Result<(VbSession, String), String> {
    let rom = workload.rom();
    let sha1 = format!("{:x}", Sha1::digest(&rom));
    let mut session = VbSession::boot(rom.into(), None, NonZeroU64::MIN)
        .map_err(|error| format!("Virtual Boy benchmark launch: {error:?}"))?;

    configure_vip(&mut session, workload)?;
    if matches!(workload, Workload::HeavyColour) {
        session
            .push_event(HostEvent {
                at: None,
                kind: HostEventKind::Option {
                    key: VB_AUTO_COLOUR_KEY.into(),
                    value: "on".into(),
                },
            })
            .map_err(|error| format!("enable auto colour: {error:?}"))?;
    }
    Ok((session, sha1))
}

fn configure_vip(session: &mut VbSession, workload: Workload) -> Result<(), String> {
    // AddressSpace(1) is VIP memory (0x00000..0x60000).
    let vip = AddressSpace(1);
    let mut write_u16 = |offset: u64, value: u16| -> Result<(), String> {
        session
            .edit_memory(vip, offset, &value.to_le_bytes())
            .map_err(|error| format!("VIP edit at {offset:#x}: {error:?}"))
    };

    // Character 0 (at 0x6000) and character 1 (at 0x6010) with rich pixel patterns.
    for row in 0_u64..8 {
        write_u16(0x6000 + row * 2, 0xe4e4)?;
        write_u16(0x6010 + row * 2, 0x1b6c)?;
    }

    match workload {
        Workload::Idle => {
            // World 31 ends the list immediately (backdrop only).
            write_u16(0x3_dbe0, 0x0040)?;
        }
        Workload::Typical => {
            // 3 full-screen normal worlds (31, 30, 29), 1 object world (28), end at 27.
            for (index, world) in [31_u64, 30, 29].into_iter().enumerate() {
                let base = 0x3_d800 + world * 32;
                let bg = u16::try_from(index).unwrap_or(0);
                write_u16(base, 0xc000 | bg)?; // LON | RON | Normal | BG index
                write_u16(base + 14, 383)?; // W
                write_u16(base + 16, 223)?; // H
            }
            // Object world 28.
            let obj_world = 0x3_d800 + 28 * 32;
            write_u16(obj_world, 0xf000)?; // LON | RON | Objects
            write_u16(0x3_d800 + 27 * 32, 0x0040)?; // END
            // 64 visible objects at indices 960..=1023.
            for idx in 960_u16..1024 {
                let base = 0x3_e000 + u64::from(idx) * 8;
                let x = (idx - 960) * 6;
                let y = ((idx - 960) * 3) % 216;
                write_u16(base, x)?;
                write_u16(base + 2, 0xc000)?; // JLON | JRON
                write_u16(base + 4, y)?;
                write_u16(base + 6, 0x0001)?; // char 1
            }
        }
        Workload::Heavy | Workload::HeavyColour => {
            // 5 full-screen background worlds (3 normal + 1 H-bias + 1 affine) + 1 object world (1,024 objects).
            for (index, world) in [31_u64, 30, 29].into_iter().enumerate() {
                let base = 0x3_d800 + world * 32;
                let bg = u16::try_from(index).unwrap_or(0);
                write_u16(base, 0xc000 | bg)?;
                write_u16(base + 14, 383)?;
                write_u16(base + 16, 223)?;
            }
            // World 28: H-bias full screen, parameter table at byte 0x2_0000.
            let hb = 0x3_d800 + 28 * 32;
            write_u16(hb, 0xd000)?; // LON | RON | H-bias
            write_u16(hb + 14, 383)?;
            write_u16(hb + 16, 223)?;
            write_u16(hb + 18, 0x0000)?;
            // World 27: Affine full screen, parameter table at halfword 0x1000 (byte 0x2_2000).
            let af = 0x3_d800 + 27 * 32;
            write_u16(af, 0xe000)?; // LON | RON | Affine
            write_u16(af + 14, 383)?;
            write_u16(af + 16, 223)?;
            write_u16(af + 18, 0x1000)?;
            for row in 0_u16..224 {
                let p = 0x2_2000 + u64::from(row) * 16;
                write_u16(p, 0)?; // mx
                write_u16(p + 2, 0)?; // mp
                write_u16(p + 4, row << 3)?; // my
                write_u16(p + 6, 512)?; // dx = 1.0 (7.9 fixed)
                write_u16(p + 8, 0)?; // dy
            }
            // World 26: Object world drawing all 1,024 objects.
            write_u16(0x3_d800 + 26 * 32, 0xf000)?;
            write_u16(0x3_d800 + 25 * 32, 0x0040)?; // END
            for idx in 0_u16..1024 {
                let base = 0x3_e000 + u64::from(idx) * 8;
                let x = (idx * 13) % 376;
                let y = (idx * 7) % 216;
                write_u16(base, x)?;
                write_u16(base + 2, 0xc000)?;
                write_u16(base + 4, y)?;
                write_u16(base + 6, 0x0001)?;
            }
        }
    }
    Ok(())
}

fn fields(session: &mut VbSession, count: u32, video: bool) -> Result<(), String> {
    let control = RunControl {
        video,
        audio: true,
        audio_never_needed: false,
        phase: ExecutionPhase::Retained,
    };
    for _ in 0..count {
        let mut out = FrameOutputs {
            video: VideoOut::None,
            audio: &mut Sink,
            effects: &mut Sink,
        };
        if session.run_frame(control, &mut out) != RunOutcome::FrameDone {
            return Err("Virtual Boy benchmark stopped early.".into());
        }
        black_box(
            session
                .digests()
                .ok_or("Virtual Boy benchmark did not capture native A/V")?,
        );
    }
    Ok(())
}

#[allow(clippy::cast_precision_loss)] // Host-only benchmark timing.
pub(super) fn run(workload: Workload, opts: &Options, cpu: Option<usize>) -> Result<(), String> {
    let (mut session, sha1) = boot(workload)?;
    let video = matches!(workload, Workload::HeavyColour);
    fields(&mut session, opts.warmup, video)?;
    let start = session.cut().edge;
    let (result, meter) = performance::measure(!opts.wall_only, Stage::Scheduler, |_| {
        fields(&mut session, opts.fields, video)
    });
    result?;
    let ticks = session.cut().edge - start;
    let hz = VbSession::ticks_per_second().get();
    let seconds = meter.wall[Stage::Scheduler as usize].as_secs_f64();
    let instructions = meter.instructions.map(|n| n[Stage::Scheduler as usize]);
    let simulated_seconds = ticks as f64 / hz as f64;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let ips = instructions.map(|n| (n as f64 / simulated_seconds).round() as u64);
    let per_field = 1000.0 * seconds / f64::from(opts.fields);
    let per_field_insns = instructions.map(|n| n as f64 / f64::from(opts.fields));
    let multiple = simulated_seconds / seconds;
    println!(
        "{} Virtual Boy (Exact): {multiple:.2}x real time ({per_field:.2} ms/frame), host instructions {instructions:?} ({per_field_insns:?}/frame)",
        opts.workload
    );
    let report = Report {
        version: 1,
        target: format!("{}-{}", std::env::consts::ARCH, std::env::consts::OS),
        cpu,
        sha1,
        firmware_sha1: None,
        warmup: opts.warmup,
        fields: opts.fields,
        ticks,
        hz,
        width: 384,
        vdp_columns: 0,
        state: session.state_hash().map_err(|error| format!("{error:?}"))?,
        plain_instructions_per_second: ips,
        plain_ms_per_field: per_field,
        profiled_ms_per_field: None,
        stages: BTreeMap::from([(
            format!("Exact ({})", opts.workload),
            Row {
                instructions_per_second: ips,
                host_instructions: instructions,
                work: ticks,
                milliseconds_per_field: per_field,
                budget: None,
            },
        )]),
    };
    save_and_compare(&report, opts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typical_and_heavy_scenes_produce_distinct_pictures_and_sound() {
        let (mut idle, _) = boot(Workload::Idle).unwrap();
        let (mut typical, _) = boot(Workload::Typical).unwrap();
        let (mut heavy, _) = boot(Workload::Heavy).unwrap();
        // Frame 0 enables VIP after phase 0, frame 1 draws into the hidden pair,
        // and frame 2 displays the drawn picture; video=true populates `vid2`.
        fields(&mut idle, 3, true).unwrap();
        fields(&mut typical, 3, true).unwrap();
        fields(&mut heavy, 3, true).unwrap();
        let d_idle = idle.digests().unwrap();
        let d_typical = typical.digests().unwrap();
        let d_heavy = heavy.digests().unwrap();
        assert_ne!(d_idle.vid2, d_typical.vid2);
        assert_ne!(d_typical.vid2, d_heavy.vid2);
        assert_ne!(d_idle.aud1, d_typical.aud1);
    }
}
