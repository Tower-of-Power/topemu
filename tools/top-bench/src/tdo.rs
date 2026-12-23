// SPDX-License-Identifier: MPL-2.0
//! Synthetic 3DO workloads using the stock FZ-1 USA clocks and MMIO map.

use std::{collections::BTreeMap, env, hint::black_box, num::NonZeroU64};

use sha1::{Digest, Sha1};
use top_core::{
    Play, RunOutcome, System,
    av::{AudioSink, PcmBatch},
    tdo::{ROM_LEN, Tdo, TdoConfig, TdoFirmware, TdoProfile, TdoVideoArena, prelude::*},
};
use top_runtime::performance::{self, Stage};

use super::{Options, Report, Row, save_and_compare};

const ROM_BASE: u32 = 0x0300_0000;
const MADAM: u32 = 0x0330_0000;
const CLIO: u32 = 0x0340_0000;
const VRAM: u32 = 0x0020_0000;
const VDL: u32 = VRAM + 0x0003_0000;

#[derive(Clone, Copy)]
pub(super) enum Scene {
    Cel,
    Dspp,
}

impl Scene {
    pub(super) fn parse(workload: &str) -> Option<Self> {
        match workload {
            "tdo-cel" => Some(Self::Cel),
            "tdo-dspp" => Some(Self::Dspp),
            _ => None,
        }
    }
}

// ARMv3 words. Each store loads two inline literals and branches over them.
fn store(rom: &mut Vec<u32>, address: u32, data: u32) {
    rom.extend([
        0xe59f_0008,
        0xe59f_1008,
        0xe581_0000,
        0xea00_0001,
        data,
        address,
    ]);
}

fn fixture(scene: Scene) -> Box<[u8]> {
    let mut rom = vec![0xeaff_fffe; 16];
    rom[0] = 0xe59f_f018; // ldr pc, [pc, #24], jump to the high ROM alias
    rom[8] = ROM_BASE + 0x40;
    store(&mut rom, 0x100, 0); // Drop the reset overlay.

    // Zero persistence keeps the bitmap configuration through the field.
    let vdl = [
        (1 << 21) | (1 << 16) | (1 << 15) | (2 << 9),
        VRAM,
        VRAM,
        VDL,
        0xe010_2030,                                    // Background color.
        0xc000_0000 | (1 << 25) | (2 << 15) | (2 << 4), // RGB555 bypass.
    ];
    for (index, word) in (0..).zip(vdl) {
        store(&mut rom, VDL + 4 * index, word);
    }
    store(&mut rom, MADAM + 0x580, VDL);
    store(&mut rom, MADAM + 0x008, (1 << 13) | (1 << 14));

    match scene {
        Scene::Cel => cel_program(&mut rom),
        Scene::Dspp => dspp_program(&mut rom),
    }
    rom.resize(ROM_LEN / 4, 0);
    rom.into_iter().flat_map(u32::to_be_bytes).collect()
}

const CCB: u32 = 0x200;
const TEXELS: u32 = 0x1000;
const CEL_WIDTH: u32 = 320;
const CEL_HEIGHT: u32 = 128;

fn cel_program(rom: &mut Vec<u32>) {
    store(rom, MADAM + 0x130, 0x1414); // 320-pixel source and destination strides.
    store(rom, MADAM + 0x134, 0x00ef_013f);
    store(rom, MADAM + 0x138, VRAM); // Framebuffer read base.
    store(rom, MADAM + 0x13c, VRAM); // Framebuffer write base.
    store(rom, MADAM + 0x110, 0x6000_0000);
    let ccb = [
        0x5564_0000, // LAST | SPABS | LDSIZE | LDPPMP | CCBPRE | YOXY | ACW.
        0,
        TEXELS,
        0,
        0,
        0,
        1 << 20, // HDX = 1.0.
        0,
        0,
        1 << 16,     // VDY = 1.0.
        0x1f81_1f81, // 50/50 source and destination blend.
        ((CEL_HEIGHT - 1) << 6) | (1 << 4) | 6,
        ((CEL_WIDTH / 2 - 2) << 16) | (1 << 12) | (CEL_WIDTH - 1),
    ];
    for (index, word) in (0..).zip(ccb) {
        store(rom, CCB + 4 * index, word);
    }
    // Write alternating red/green texels in a compact ARM loop.
    rom.extend([
        0xe59f_0018, // ldr r0, [pc, #24]
        0xe59f_1018, // ldr r1, [pc, #24]
        0xe59f_2018, // ldr r2, [pc, #24]
        0xe481_0004, // str r0, [r1], #4
        0xe252_2001, // subs r2, r2, #1
        0x1aff_fffc, // bne store
        0xea00_0003, // b past literals
        0xeaff_fffe,
        0x7c00_03e0,
        TEXELS,
        CEL_WIDTH * CEL_HEIGHT / 2,
    ]);
    let draw = rom.len();
    store(rom, MADAM + 0x5a4, CCB);
    store(rom, MADAM + 0x100, 1);
    rom.extend([
        0xe511_00d8, // ldr r0, [r1, #-0xd8], MADAM Status
        0xe310_0010, // tst r0, #0x10, SPRON
        0x1aff_fffc, // bne poll
        0xe285_5001, // add r5, r5, #1, finished list counter
    ]);
    let backwards = u32::try_from(rom.len() + 2 - draw).unwrap();
    rom.push(0xea00_0000 | (backwards.wrapping_neg() & 0x00ff_ffff));
}

fn dspp_program(rom: &mut Vec<u32>) {
    // On each DSPP reload, issue 96 multiply and store operations before
    // publishing a stereo pair and sleeping. The multiply writes I[0x100].
    let multiply = [0x7c00_u16, 0xe800, 0xf800, 0x8100];
    let dsp = [0x8280]
        .into_iter()
        .chain((0..96).flat_map(|_| multiply))
        .chain([0x9bfe, 0x8100, 0x9bff, 0x8100, 0x8380, 0x8380, 0x8380])
        .collect::<Vec<_>>();
    for (index, pair) in (0..).zip(dsp.chunks_exact(2)) {
        let word = (u32::from(pair[0]) << 16) | u32::from(pair[1]);
        store(rom, CLIO + 0x1800 + 4 * index, word);
    }
    store(rom, CLIO + 0x0024, 0xc005_0f0f); // AUDOUT, 44.1 kHz.
    store(rom, CLIO + 0x17fc, 1); // DSPPGW.
    rom.push(0xeaff_fffe); // ARM remains in a branch loop.
}

#[derive(Default)]
struct Pcm {
    active: bool,
}

impl AudioSink for Pcm {
    fn push(&mut self, batch: PcmBatch<'_>) {
        self.active |= batch.frames.iter().any(|&pair| pair != [0, 0]);
        black_box(batch.frames);
    }
}

pub(super) fn run(scene: Scene, opts: &Options, cpu: Option<usize>) -> Result<(), String> {
    let rom = fixture(scene);
    let sha1 = format!("{:x}", Sha1::digest(&rom));
    let firmware = TdoFirmware::synthetic(rom, None).map_err(|error| format!("{error:?}"))?;
    let mut system = System::<Tdo>::tdo_power_on(
        TdoConfig::stock(TdoProfile::Fz1Usa),
        firmware,
        NonZeroU64::MIN,
    )
    .map_err(|error| format!("{error:?}"))?;
    let mut recovery = system.slot();
    let mut arena = TdoVideoArena::new();
    let mut fields = |system: &mut System<Tdo>, count| {
        let mut pcm = Pcm::default();
        for _ in 0..count {
            let spec = system.tdo_field();
            let mut writer = arena.writer();
            if system.run_tdo_until_av(&mut Play, spec.target, &mut recovery, &mut writer, &mut pcm)
                != RunOutcome::Reached(spec.target)
            {
                return Err("3DO field did not reach its target".to_owned());
            }
            let field = system
                .finish_tdo_field(spec, writer)
                .ok_or("incomplete 3DO video field")?;
            black_box(field.codes);
        }
        Ok(pcm.active)
    };
    fields(&mut system, opts.warmup)?;
    let start = system.cut().edge;
    let draws = system.tdo_registers().r[5];
    let root = Stage::Presentation;
    let (active, sample) =
        performance::measure(!opts.wall_only, root, |_| fields(&mut system, opts.fields));
    let active = active?;
    match scene {
        Scene::Cel if system.tdo_registers().r[5] == draws || system.tdo_peek_word(VRAM) == 0 => {
            return Err("3DO CEL scene did not finish drawing".into());
        }
        Scene::Dspp if !active => return Err("3DO DSPP scene emitted silent PCM".into()),
        _ => {}
    }
    let ticks = system.cut().edge - start;
    let hz = system.tdo_timebase().ticks_per_second();
    let (mut scratch, mut cache) = system.hash_tools();
    let state = system
        .state_hash(&mut scratch, &mut cache)
        .map_err(|error| format!("{error:?}"))?;
    let wall = sample.wall[root as usize].as_secs_f64();
    let milliseconds_per_field = wall * 1000.0 / f64::from(opts.fields);
    let host_instructions = sample.instructions.map(|counts| counts[root as usize]);
    let normalized = host_instructions.and_then(|count| {
        u64::try_from(u128::from(count) * u128::from(hz) / u128::from(ticks)).ok()
    });
    println!(
        "{}  {wall:.9} s · {milliseconds_per_field:.6} ms/field · {:.3} fields/s · state {state:016x}",
        opts.workload,
        f64::from(opts.fields) / wall,
    );
    let row = Row {
        instructions_per_second: normalized,
        host_instructions,
        work: u64::from(opts.fields),
        milliseconds_per_field,
        budget: None,
    };
    let report = Report {
        version: 1,
        target: format!("{}-{}", env::consts::ARCH, env::consts::OS),
        cpu,
        sha1: sha1.clone(),
        firmware_sha1: Some(sha1),
        warmup: opts.warmup,
        fields: opts.fields,
        ticks,
        hz,
        width: 640,
        vdp_columns: 0,
        state,
        plain_instructions_per_second: normalized,
        plain_ms_per_field: milliseconds_per_field,
        profiled_ms_per_field: None,
        stages: BTreeMap::from([("3do-field".into(), row)]),
    };
    save_and_compare(&report, opts)
}
