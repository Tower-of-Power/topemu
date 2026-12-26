// SPDX-License-Identifier: MPL-2.0
//! Stage-boundary guards for every family that takes profiling hooks.
//!
//! Each test runs ordinary and sampled fields of one synthetic Play session,
//! checks that the hooks do not change picture/audio digests or saved state,
//! and bounds the stage boundaries counted per field.

use std::{cell::RefCell, num::NonZeroU64, sync::Arc};

use top_host_api::{
    AudioSink, Effect, EffectSink, ExecutionPhase, FrameOutputs, PcmBatch, RunControl, RunOutcome,
    StateContext, StateError, StateSink, VideoOut,
};

use super::{Callbacks, STAGES, Stage};
use crate::RuntimeSession;

struct Saved(Vec<u8>);

impl StateSink for Saved {
    fn write(&mut self, bytes: &[u8]) -> Result<(), StateError> {
        self.0.extend_from_slice(bytes);
        Ok(())
    }
}

struct Discard;

impl AudioSink for Discard {
    fn push(&mut self, _: PcmBatch<'_>) {}
}

impl EffectSink for Discard {
    fn stage(&mut self, _: Effect) {}
}

thread_local! {
    /// Stage boundaries (outer scopes plus sampled segments) and work units
    /// counted on the current test thread.
    static COUNTS: RefCell<([u64; STAGES], [u64; STAGES])> =
        const { RefCell::new(([0; STAGES], [0; STAGES])) };
}

struct BoundaryExpectation<'a> {
    fields: u64,
    state_context: StateContext,
    expect_digests: bool,
    segments: &'a [Stage],
    work: &'a [Stage],
    max_per_field: u64,
}

fn check_boundaries<S: RuntimeSession>(
    plain: &mut S,
    sampled: &mut S,
    expect: &BoundaryExpectation<'_>,
) {
    COUNTS.with_borrow_mut(|(segments, work)| {
        *segments = [0; STAGES];
        *work = [0; STAGES];
    });
    let hooks = Callbacks {
        enter: |stage| {
            COUNTS.with_borrow_mut(|(segments, _)| {
                segments[stage as usize] += 1;
            });
        },
        exit: |_| {},
        work: |stage, count| {
            COUNTS.with_borrow_mut(|(_, work)| {
                work[stage as usize] += count;
            });
        },
        sampling: Some(top_session::profile::SampleCallbacks {
            boundary: |_, _| {},
            totals: |stage, segs, count| {
                COUNTS.with_borrow_mut(|(segments, work)| {
                    segments[stage as usize] += segs;
                    work[stage as usize] += count;
                });
            },
        }),
        inclusive_regions: false,
    };
    let run = |session: &mut S, journal: &mut top_session::EffectJournal, field| {
        let outcome = RuntimeSession::run_field(
            session,
            journal,
            field,
            RunControl {
                video: true,
                audio: true,
                audio_never_needed: false,
                phase: ExecutionPhase::Retained,
            },
            &mut FrameOutputs {
                video: VideoOut::None,
                audio: &mut Discard,
                effects: &mut Discard,
            },
        );
        assert_eq!(outcome, RunOutcome::FrameDone, "field {field}");
        let mut state = Saved(Vec::new());
        session
            .core()
            .save_state(expect.state_context, &mut state)
            .unwrap();
        assert!(!state.0.is_empty(), "empty state on field {field}");
        (session.frame_digests(), state.0)
    };
    let mut plain_journal = top_session::EffectJournal::default();
    let mut sampled_journal = top_session::EffectJournal::default();
    let mut complete_digests = 0_u64;
    for field in 0..expect.fields {
        let expected = run(plain, &mut plain_journal, field);
        sampled.set_profiling(Some(hooks));
        let measured = run(sampled, &mut sampled_journal, field);
        sampled.set_profiling(None);
        complete_digests += u64::from(expected.0.is_some());
        assert_eq!(measured.0, expected.0, "digests on field {field}");
        assert!(measured.1 == expected.1, "state on field {field}");
    }
    if expect.expect_digests {
        assert!(complete_digests > 0, "no complete field digests produced");
    }
    COUNTS.with_borrow(|(segments, work)| {
        for &stage in expect.segments {
            assert!(
                segments[stage as usize] > 0,
                "expected segments for {}",
                stage.label()
            );
        }
        for &stage in expect.work {
            assert!(
                work[stage as usize] > 0,
                "expected work for {}",
                stage.label()
            );
        }
        let per_field = segments.iter().sum::<u64>() / expect.fields;
        assert!(per_field > 0, "no stage boundaries counted");
        assert!(
            per_field < expect.max_per_field,
            "{per_field} stage boundaries/field (limit {}); breakdown: {:?}",
            expect.max_per_field,
            Stage::ALL
                .iter()
                .filter_map(|&stage| {
                    let count = segments[stage as usize] / expect.fields;
                    (count > 0).then_some((stage.label(), count))
                })
                .collect::<Vec<_>>(),
        );
    });
}

fn md_program(words: &[u16]) -> Vec<u8> {
    let mut bytes = vec![0; 0x200];
    bytes[..8].copy_from_slice(&[0, 0xff, 0xff, 0xf0, 0, 0, 2, 0]);
    bytes.extend(words.iter().flat_map(|word| word.to_be_bytes()));
    bytes
}

#[test]
fn a_sampled_mega_drive_field_runs_the_play_loop_with_few_boundaries() {
    let make = || {
        top_session::MdSettings::default()
            .load(
                &md_program(&[0x60fe]),
                top_session::Format::Raw,
                Box::default(),
                &[],
                NonZeroU64::MIN,
            )
            .unwrap()
    };
    let (mut plain, mut sampled) = (make(), make());
    check_boundaries(
        &mut plain,
        &mut sampled,
        &BoundaryExpectation {
            fields: 3,
            state_context: StateContext::SameBinary,
            expect_digests: true,
            segments: &[Stage::M68000, Stage::Video, Stage::Vdp, Stage::Mix],
            work: &[Stage::M68000],
            max_per_field: 100_000,
        },
    );
}

#[test]
fn a_sampled_mega_cd_field_runs_the_play_loop_with_few_boundaries() {
    use top_core::{
        Board, CdBios, CdBiosStatus, CdModel, CdRegion, Mode2Config, System, WordRamProfile,
    };
    let mut main = vec![
        // Request the Sub bus, then wait for the reset / bus handshake.
        0x13fc, 2, 0xa1, 0x2001, 0x0839, 1, 0xa1, 0x2001, 0x67f6,
        // Install the Sub reset vectors in program RAM.
        0x23fc, 7, 0xfff0, 2, 0, 0x23fc, 0, 0x80, 2, 4,
    ];
    for (i, word) in [
        0x33fc, 4, 0xff, 0x8036, // Enable CDD communication.
        0x33fc, 0x0400, 0xff, 0x805e, // Stamp image base.
        0x33fc, 8, 0xff, 0x8062, // Eight dots, one line.
        0x33fc, 1, 0xff, 0x8064, 0x33fc, 0x0c00, 0xff, 0x8066, // Start the stamp job.
        0x60fe,
    ]
    .into_iter()
    .enumerate()
    {
        main.extend([0x33fc, word, 2, 0x80 + u16::try_from(i * 2).unwrap()]);
    }
    // Give Sub Word RAM, release reset and bus request, then loop on Main.
    main.extend([0x13fc, 2, 0xa1, 0x2003, 0x13fc, 1, 0xa1, 0x2001, 0x60fe]);
    let mut bytes = md_program(&main);
    bytes.resize(top_core::CD_BIOS_LEN, 0);
    bytes[0x70..0x72].copy_from_slice(&[0xff, 0xff]);
    let make = || {
        top_session::NativeSession::new_no_disc(
            System::power_on_mode2(
                Mode2Config {
                    board: Board::EARLY_NTSC,
                    options: top_core::MdOptions::default(),
                    bios: CdBios::new(
                        bytes.clone().into_boxed_slice(),
                        CdRegion::Usa,
                        CdModel::Model1,
                        CdBiosStatus::Candidate,
                    )
                    .unwrap(),
                    phase: 0,
                    drive_phase: 0,
                    strict: false,
                    word: WordRamProfile::default(),
                },
                Box::default(),
                NonZeroU64::MIN,
            )
            .unwrap(),
        )
        .unwrap()
    };
    let (mut plain, mut sampled) = (make(), make());
    check_boundaries(
        &mut plain,
        &mut sampled,
        &BoundaryExpectation {
            fields: 3,
            state_context: StateContext::SameBinary,
            expect_digests: true,
            segments: &[
                Stage::M68000,
                Stage::Sub68000,
                Stage::Video,
                Stage::Mix,
                Stage::CdDrive,
                Stage::CdStamp,
            ],
            work: &[Stage::M68000],
            max_per_field: 100_000,
        },
    );
}

#[test]
fn a_sampled_32x_field_runs_the_play_loop_with_few_boundaries() {
    let mut cartridge = Vec::new();
    // Install a RAM routine that enables the adapter and releases both SH-2s.
    for (i, word) in [0x33fc, 1, 0xa1, 0x5100, 0x33fc, 3, 0xa1, 0x5100, 0x60fe]
        .into_iter()
        .enumerate()
    {
        cartridge.extend([0x33fc, word, 0xff, u16::try_from(i * 2).unwrap()]);
    }
    cartridge.extend([0x4ef9, 0xff, 0]);
    let mut master = Box::new([0; 2048]);
    let mut slave = Box::new([0; 1024]);
    // Reset vectors followed by a looping SH-2 BRA and its NOP delay slot.
    let sh = [0, 0, 0, 8, 6, 3, 0xf0, 0, 0xaf, 0xfe, 0, 9];
    master[..sh.len()].copy_from_slice(&sh);
    slave[..sh.len()].copy_from_slice(&sh);
    let make = || {
        top_session::MdSettings::default()
            .load_s32x(
                &md_program(&cartridge),
                top_session::Format::Raw,
                Box::default(),
                top_core::S32xFirmware {
                    overlay: Box::new([0; 256]),
                    master: master.clone(),
                    slave: slave.clone(),
                },
                NonZeroU64::MIN,
                None,
            )
            .unwrap()
    };
    let (mut plain, mut sampled) = (make(), make());
    check_boundaries(
        &mut plain,
        &mut sampled,
        // Cooperative 32X Play counts ~259k boundaries/field (pair + SH phase kernels).
        &BoundaryExpectation {
            fields: 3,
            state_context: StateContext::SameBinary,
            expect_digests: true,
            segments: &[
                Stage::M68000,
                Stage::Video,
                Stage::Vdp,
                Stage::Mix,
                Stage::XDriver,
                Stage::XPair,
                Stage::XChip,
                Stage::XDevices,
                Stage::MdTail,
            ],
            work: &[Stage::M68000],
            max_per_field: 500_000,
        },
    );
}

#[test]
fn a_sampled_32x_cd_field_runs_the_play_loop_with_few_boundaries() {
    use top_core::{
        Board, CdBios, CdBiosStatus, CdModel, CdRegion, CdToc, CdTrack, MdOptions, S32xCd,
        S32xCdFirmware, S32xCdProfile, S32xFirmware, System,
    };
    let make = || {
        let mut cd = vec![0; top_core::CD_BIOS_LEN];
        cd[..8].copy_from_slice(&0xff_ff00_0000_0200_u64.to_be_bytes());
        // MOVE.W $A15100,D0; BRA.S *
        cd[0x200..0x208].copy_from_slice(&[0x30, 0x39, 0, 0xa1, 0x51, 0, 0x60, 0xfe]);
        let firmware = S32xCdFirmware {
            cd: CdBios::new(
                cd.into_boxed_slice(),
                CdRegion::Usa,
                CdModel::Model1,
                CdBiosStatus::Candidate,
            )
            .unwrap(),
            adapter: S32xFirmware {
                overlay: Box::new([0; 256]),
                master: Box::new([0; 2048]),
                slave: Box::new([0; 1024]),
            },
        };
        let toc = CdToc::try_new(
            Box::new([CdTrack {
                start: 0,
                index_one: 150,
                data: true,
            }]),
            151,
        )
        .unwrap()
        .with_fingerprint([7; 32]);
        let system = System::<S32xCd>::power_on_32xcd_disc_with_profile(
            Board::EARLY_NTSC,
            MdOptions::default(),
            S32xCdProfile::Play,
            firmware,
            vec![toc],
            Some(0),
            NonZeroU64::MIN,
        )
        .unwrap();
        top_session::NativeSession::new_x32cd(system)
    };
    let (mut plain, mut sampled) = (make(), make());
    check_boundaries(
        &mut plain,
        &mut sampled,
        // 32X CD Play counts ~289k boundaries/field (pair + SH master/slave + CD).
        &BoundaryExpectation {
            fields: 3,
            state_context: StateContext::File,
            expect_digests: true,
            segments: &[
                Stage::M68000,
                Stage::Video,
                Stage::Mix,
                Stage::CdDrive,
                Stage::XPair,
                Stage::ShMaster,
                Stage::ShSlave,
            ],
            work: &[Stage::M68000],
            max_per_field: 550_000,
        },
    );
}

#[test]
fn a_sampled_neo_geo_field_runs_the_play_loop_with_few_boundaries() {
    let make = || crate::neogeo_desktop::tests::cabinet(crate::ngp_desktop::FIXED_CLOCK);
    let (mut plain, mut sampled) = (make(), make());
    check_boundaries(
        &mut plain,
        &mut sampled,
        // Neo Geo Play counts ~228k boundaries/field (68000 + Z80 + bus decode).
        &BoundaryExpectation {
            fields: 2,
            state_context: StateContext::SameBinary,
            expect_digests: true,
            segments: &[
                Stage::M68000,
                Stage::BusDecode,
                Stage::LspcRender,
                Stage::Ym2610,
                Stage::NgcdMix,
                Stage::NgcdOutput,
            ],
            work: &[Stage::LspcRender, Stage::NgcdMix],
            max_per_field: 450_000,
        },
    );
}

#[test]
fn a_sampled_neo_geo_cd_field_runs_the_play_loop_with_few_boundaries() {
    use top_core::ngcd::prelude::*;
    use top_core::{
        System,
        ngcd::{Board, Firmware, Profile, Region, SYSTEM_ROM_LEN, ZOOM_ROM_LEN},
    };
    let make = || {
        let mut rom = vec![0; SYSTEM_ROM_LEN];
        rom[..8].copy_from_slice(&[0x00, 0x10, 0xd0, 0x00, 0x00, 0xc0, 0x01, 0x00]);
        let code: [u16; 11] = [
            0x13fc, 1, 0x00ff, 0x0119, // move.b #1,$ff0119 (enable video)
            0x13fc, 1, 0x00ff, 0x0183, // move.b #1,$ff0183 (release Z80)
            0x7002, // moveq #2,d0
            0x5280, // addq.l #1,d0
            0x60fc, // bra.s -4
        ];
        for (bytes, word) in rom[0x100..].chunks_exact_mut(2).zip(code) {
            bytes.copy_from_slice(&word.to_be_bytes());
        }
        let firmware = Firmware::from_normalized(rom.into(), vec![0; ZOOM_ROM_LEN].into()).unwrap();
        let profile = Profile {
            board: Board::EarlyTop,
            region: Region::Japan,
        };
        top_session::NgcdSession::from_ngcd_system(
            System::ngcd_boot_with_media(
                profile,
                firmware,
                None,
                NonZeroU64::MIN,
                Box::default(),
                None,
            )
            .unwrap(),
        )
    };
    let (mut plain, mut sampled) = (make(), make());
    check_boundaries(
        &mut plain,
        &mut sampled,
        &BoundaryExpectation {
            fields: 2,
            state_context: StateContext::SameBinary,
            expect_digests: true,
            segments: &[
                Stage::M68000,
                Stage::BusDecode,
                Stage::LspcRender,
                Stage::Ym2610,
                Stage::NgcdMix,
                Stage::NgcdOutput,
            ],
            work: &[Stage::LspcRender, Stage::NgcdMix],
            max_per_field: 450_000,
        },
    );
}

#[test]
fn a_sampled_neo_geo_pocket_field_runs_the_play_loop_with_few_boundaries() {
    let make = || {
        let mut cart = vec![0xff; 0x8_0000];
        cart[..64].fill(0);
        cart[..28].copy_from_slice(b" LICENSED BY SNK CORPORATION");
        cart[28..32].copy_from_slice(&0x20_0040_u32.to_le_bytes());
        cart[35] = 16;
        cart[36..48].copy_from_slice(b"TOPEMU TEST1");
        cart[64..66].copy_from_slice(&[0x68, 0xfe]); // JR -2
        let session = top_session::NgpSession::boot(top_session::NgpBoot {
            model: top_content::firmware::ngp::Role::Ngpc,
            bios: None,
            cartridge: Some(crate::ngp_desktop::cartridge(cart)),
            clock: crate::ngp_desktop::FIXED_CLOCK,
            loaded: None,
            factory: false,
            instance: NonZeroU64::MIN,
        })
        .unwrap();
        crate::ngp_desktop::NgpDesktop::new(session, None)
    };
    let (mut plain, mut sampled) = (make(), make());
    check_boundaries(
        &mut plain,
        &mut sampled,
        // Neo Geo Pocket Play counts ~214k boundaries/field (TLCS-900/H + MCU steps).
        &BoundaryExpectation {
            fields: 2,
            state_context: StateContext::SameBinary,
            expect_digests: true,
            segments: &[
                Stage::Tlcs900,
                Stage::NgpMcu,
                Stage::K2geRender,
                Stage::T6w28,
                Stage::NgpMix,
            ],
            work: &[
                Stage::Tlcs900,
                Stage::NgpMcu,
                Stage::K2geRender,
                Stage::T6w28,
                Stage::NgpMix,
            ],
            max_per_field: 450_000,
        },
    );
}

#[test]
fn a_sampled_pc_engine_field_runs_the_play_loop_with_few_boundaries() {
    let make = || {
        let rom = [0xea; 0x2000];
        top_session::PceSession::boot(top_core::pce::PceProfile::default(), &rom, NonZeroU64::MIN)
            .unwrap()
    };
    let (mut plain, mut sampled) = (make(), make());
    check_boundaries(
        &mut plain,
        &mut sampled,
        &BoundaryExpectation {
            fields: 3,
            state_context: StateContext::SameBinary,
            expect_digests: true,
            segments: &[Stage::PceCpu, Stage::PceVideo, Stage::PceSound],
            work: &[Stage::PceCpu, Stage::PceVideo, Stage::PceSound],
            max_per_field: 100_000,
        },
    );
}

#[test]
fn a_sampled_pcfx_field_runs_the_play_loop_with_few_boundaries() {
    let make = || {
        let mut bios = vec![0_u8; 0x10_0000];
        // At 0xfff0_0000: ADD 1, r2; BR -2.
        for (slot, hw) in bios[..4].chunks_exact_mut(2).zip([0x4441_u16, 0x8bfe]) {
            slot.copy_from_slice(&hw.to_le_bytes());
        }
        // Reset trampoline at 0xffff_fff0: MOVHI 0xfff0, r0, r1; MOVEA 0, r1, r1; JMP [r1].
        for (slot, hw) in bios[0x0f_fff0..0x0f_fffa]
            .chunks_exact_mut(2)
            .zip([0xbc20_u16, 0xfff0, 0xa021, 0x0000, 0x1801])
        {
            slot.copy_from_slice(&hw.to_le_bytes());
        }
        let boot = top_session::PcfxBoot {
            bios: top_session::PcfxBios::synthetic(bios.into_boxed_slice()).unwrap(),
            fxbmp: false,
            discs: Vec::new(),
            program: None,
        };
        crate::pcfx::PcfxRuntimeSession::from(
            top_session::PcfxSession::boot(boot, NonZeroU64::MIN).unwrap(),
        )
    };
    let (mut plain, mut sampled) = (make(), make());
    check_boundaries(
        &mut plain,
        &mut sampled,
        // PC-FX Play counts ~330k boundaries/field (V810 + scheduler + bus decode).
        &BoundaryExpectation {
            fields: 2,
            state_context: StateContext::SameBinary,
            expect_digests: true,
            segments: &[
                Stage::PcfxCpu,
                Stage::PcfxVideo,
                Stage::PcfxAudio,
                Stage::Video,
            ],
            work: &[Stage::PcfxCpu, Stage::PcfxVideo, Stage::PcfxAudio],
            max_per_field: 650_000,
        },
    );
}

#[test]
fn a_sampled_jaguar_field_runs_the_play_loop_with_few_boundaries() {
    // Match the runtime core thread's 8 MiB stack so two unoptimized Jaguar
    // sessions do not overflow the 2 MiB default test thread stack.
    std::thread::Builder::new()
        .stack_size(8 * 1024 * 1024)
        .spawn(|| {
            use crate::launch::jag::{Cartridge, CartridgeFormat, Firmware, JagLaunch, JagOptions};
            let scratch = tempfile::tempdir().unwrap();
            let make = || {
                let mut console = vec![0xff; 0x100];
                console[..4].copy_from_slice(&0x20_0000_u32.to_be_bytes());
                console[4..8].copy_from_slice(&0xe0_0100_u32.to_be_bytes());
                let move_word = |code: &mut Vec<u8>, addr: u32, data: u16| {
                    code.extend_from_slice(&[0x33, 0xfc]);
                    code.extend_from_slice(&data.to_be_bytes());
                    code.extend_from_slice(&addr.to_be_bytes());
                };
                for (addr, data) in [
                    (0xf0_0000, 0x001b), // ROMHI, 16-bit ROM1
                    (0xf0_0002, 0x100c), // big endian
                    (0xf0_002e, 844),    // HDB1 / field timing
                    (0xf0_003e, 523),    // VDB
                    (0xf0_0028, 1),      // VMODE
                    (0xdf_ff00, 0),      // release CD ROM
                ] {
                    move_word(&mut console, addr, data);
                }
                // JMP $800000
                console.extend_from_slice(&[0x4e, 0xf9, 0, 0x80, 0, 0]);
                let mut cart = vec![0xff; 0x8_0000];
                cart[0..2].copy_from_slice(&[0x60, 0xfe]); // BRA.S *
                let launch = JagLaunch {
                    firmware: Firmware::synthetic_cd(&console, &[]),
                    machine_options: JagOptions::default(),
                    cartridge: Some(Cartridge::parse(&cart, CartridgeFormat::Raw).unwrap()),
                    sideload: None,
                    save_paths: ["cart.srm", "cd-eeprom.srm", "track.srm"]
                        .map(|name| scratch.path().join(name)),
                    label: "Synthetic Jaguar".into(),
                    device_labels: Default::default(),
                    ports: [1, 1],
                    run_ahead: 0,
                    object_resolution: top_session::jag::ObjectResolution::Native,
                };
                Box::new(launch.open_with_discs(Arc::from([])).unwrap())
            };
            let (mut plain, mut sampled) = (make(), make());
            check_boundaries(
                &mut *plain,
                &mut *sampled,
                // Jaguar Play counts ~333k boundaries/field (68000 + scheduler).
                &BoundaryExpectation {
                    fields: 2,
                    state_context: StateContext::SameBinary,
                    expect_digests: false,
                    segments: &[Stage::M68000],
                    work: &[Stage::M68000],
                    max_per_field: 650_000,
                },
            );
            plain.close_stores();
            sampled.close_stores();
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn a_sampled_3do_field_runs_the_play_loop_with_few_boundaries() {
    // About 13k boundaries per field in Play, compared with 48k in Exact.
    check_3do_boundaries(top_core::tdo::TdoExecutionProfile::Play, 20_000);
}

#[test]
fn a_sampled_3do_field_runs_the_exact_loop_with_few_boundaries() {
    check_3do_boundaries(top_core::tdo::TdoExecutionProfile::Exact, 100_000);
}

fn check_3do_boundaries(execution: top_core::tdo::TdoExecutionProfile, max_per_field: u64) {
    let make = || {
        let words = [
            0xe59f_1008_u32, // ldr r1, [pc, #8]
            0xe3a0_0055,     // mov r0, #0x55
            0xe581_0000,     // str r0, [r1]
            0xeaff_fffe,     // b .
            0x0314_0400,
        ];
        let mut rom = vec![0; top_core::tdo::ROM_LEN].into_boxed_slice();
        for (page, word) in rom.chunks_exact_mut(4).zip(words) {
            page.copy_from_slice(&word.to_be_bytes());
        }
        crate::tdo::TdoRuntimeSession::open(
            crate::tdo::TdoLaunch {
                config: crate::tdo::TdoConfig::default().with_execution(execution),
                firmware: crate::tdo::TdoFirmware::synthetic(rom, None).unwrap(),
                disc: None,
                instance: NonZeroU64::MIN,
            },
            None,
        )
        .unwrap()
    };
    let (mut plain, mut sampled) = (make(), make());
    check_boundaries(
        &mut plain,
        &mut sampled,
        &BoundaryExpectation {
            fields: 2,
            state_context: StateContext::SameBinary,
            expect_digests: true,
            segments: &[Stage::TdoArm, Stage::Video],
            work: &[Stage::TdoArm, Stage::Scheduler],
            max_per_field,
        },
    );
}

#[test]
fn a_sampled_nes_field_runs_the_play_loop_with_few_boundaries() {
    let make = || {
        let mut rom = vec![0xea; 16 + 0x4000];
        rom[..16].fill(0);
        rom[..4].copy_from_slice(b"NES\x1a");
        rom[4] = 1;
        rom[16..19].copy_from_slice(&[0x4c, 0x00, 0xc0]);
        rom[16 + 0x3ffc..16 + 0x3ffe].copy_from_slice(&0xc000_u16.to_le_bytes());
        top_session::NesSession::boot(top_core::nes::NesConfig::ntsc(), &rom, NonZeroU64::MIN)
            .unwrap()
    };
    let (mut plain, mut sampled) = (make(), make());
    check_boundaries(
        &mut plain,
        &mut sampled,
        &BoundaryExpectation {
            fields: 3,
            state_context: StateContext::SameBinary,
            expect_digests: false,
            segments: &[Stage::Scheduler, Stage::NesVideo],
            work: &[Stage::Scheduler, Stage::NesVideo],
            max_per_field: 16,
        },
    );
}
