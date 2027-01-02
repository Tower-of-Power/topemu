// SPDX-License-Identifier: MPL-2.0
//! Original goldens captured at e9d22cce for Fast, Exact and Audit, in that order.
//! Each tuple pins the table fingerprint, observation stream and full File bytes.
//! Mega CD File hashes reflect the identity revisions in reference 810, reference 818 and reference 827.
//! NGCD witnesses were added by NGCD-BASE0 (docs/process/NGCD-BASELINES.md).
//! Trace digests reflect the `ProbeEvent::After` size, pc and write-payload fields added for post-write breakpoints in 4d2b169.
use std::{convert::Infallible, fmt::Debug, num::NonZeroU64};

use top_core::neogeo::prelude::*;
use top_core::ngcd::prelude::*;
use top_core::{
    Apply, Board, CD_BIOS_LEN, CdBios, CdBiosStatus, CdBoard, CdModel, CdRegion, CdToc,
    Composition, Event, Flow, Inspect, Md, MdBoardFilter, MdCd, MdOptions, Mode1Config,
    Mode2Config, Observer, PcbCapacity, PcbConfig, PcbSlot, Play, ProbeEvent, Reservation, Rewind,
    RunOutcome, S32x, S32xCd, S32xCdFirmware, S32xCdMode1Config, S32xCdProfile, S32xFirmware,
    SegaPacBios, System, TableKind, Time, WordRamProfile,
    cartridge::{Format, Image},
};
use top_state::{
    file::{image_epoch, locked_layout},
    xxh64,
};

#[path = "support/mld_bios.rs"]
mod mld_corpus;

const INSTANCE: NonZeroU64 = NonZeroU64::MIN;
const KINDS: [TableKind; 3] = [TableKind::Fast, TableKind::Exact, TableKind::Audit];

#[derive(Default)]
struct Trace {
    digest: u64,
    instruction_sources: u8,
}

impl Trace {
    fn record(&mut self, value: impl Debug) {
        self.digest = xxh64(self.digest, format!("{value:?}").as_bytes());
    }
}

impl Observer for Trace {
    type Reason = Infallible;
    const ENABLED: bool = true;

    fn event(&mut self, master: u8, event: &Event) {
        self.record(("event", master, event));
    }

    fn apply(&mut self, resource: u16, event: &Apply) {
        self.record(("apply", resource, event));
    }

    fn reserve(&mut self, resource: u16, reservation: &Reservation) {
        self.record(("reserve", resource, reservation));
    }

    fn probe(&mut self, event: &ProbeEvent, resumed: bool) -> Flow<Self::Reason> {
        if let ProbeEvent::Insn { master, .. } = *event {
            self.instruction_sources |= 1 << master;
        }
        self.record(("probe", event, resumed));
        Flow::Continue
    }
}

impl Rewind for Trace {
    type Mark = (u64, u8);

    fn mark(&mut self) -> Self::Mark {
        (self.digest, self.instruction_sources)
    }

    fn rewind(&mut self, &(digest, sources): &Self::Mark) {
        self.digest = digest;
        self.instruction_sources = sources;
    }
}

fn program(len: usize, code: &[u8]) -> Vec<u8> {
    let mut image = vec![0; len];
    image[..8].copy_from_slice(&[0, 0xff, 0xff, 0xf0, 0, 0, 2, 0]);
    image[0x100..0x110].copy_from_slice(b"SEGA MEGA DRIVE ");
    image[0x200..0x200 + code.len()].copy_from_slice(code);
    image
}

/// Request the Sub bus, upload SSP/PC and a short loop, then release Sub.
/// The caller appends what Main does next.
fn release_sub(mode1: bool) -> Vec<u8> {
    let base = if mode1 { 0x0040_0000_u32 } else { 0 };
    let mut code = vec![0x13, 0xfc, 0, 2, 0, 0xa1, 0x20, 1];
    for (offset, data) in [(0, 0x0007_fff0_u32), (4, 8), (8, 0x4e71_60fc)] {
        code.extend([0x23, 0xfc]);
        code.extend(data.to_be_bytes());
        code.extend((base + 0x20000 + offset).to_be_bytes());
    }
    code.extend([0x13, 0xfc, 0, 1, 0, 0xa1, 0x20, 1]);
    code
}

fn cd_bios(code: &[u8]) -> CdBios {
    CdBios::new(
        program(CD_BIOS_LEN, code).into(),
        CdRegion::Usa,
        CdModel::Model1,
        CdBiosStatus::Candidate,
    )
    .unwrap()
}

fn disc_boot(bios: CdBios) -> Mode2Config {
    Mode2Config {
        board: Board::EARLY_NTSC,
        options: MdOptions::default(),
        bios,
        phase: 0,
        drive_phase: 0,
        strict: false,
        word: WordRamProfile::default(),
    }
}

fn cd_fixture(mode1: bool) -> System<MdCd> {
    let board = Board::EARLY_NTSC;
    let mut code = release_sub(mode1);
    code.extend([0x60, 0xfe]);
    let bios = cd_bios(if mode1 { &[] } else { &code });
    if mode1 {
        System::load_mode1(
            Mode1Config {
                board,
                options: MdOptions::default(),
                bios,
                toc: CdToc::default(),
                phase: 0,
                drive_phase: 0,
                strict: false,
                word: WordRamProfile::default(),
            },
            &program(0x400, &code),
            Format::Raw,
            Box::default(),
            &[],
            None,
            INSTANCE,
        )
        .unwrap()
    } else {
        System::power_on_mode2(disc_boot(bios), Box::default(), INSTANCE).unwrap()
    }
}

/// Both SH-2 boot ROMs idle in a branch to self.
fn x32_firmware() -> S32xFirmware {
    let boot = [0, 0, 0, 8, 0x06, 0x03, 0xf0, 0, 0xaf, 0xfe, 0x00, 0x09];
    let mut master = Box::new([0; 2048]);
    let mut slave = Box::new([0; 1024]);
    master[..boot.len()].copy_from_slice(&boot);
    slave[..boot.len()].copy_from_slice(&boot);
    S32xFirmware {
        overlay: Box::new([0; 256]),
        master,
        slave,
    }
}

fn run<C: Composition>(system: &mut System<C>, kind: TableKind, expected_sources: u8) -> u64 {
    let mut trace = Inspect::trace(Trace::default(), kind);
    let at = Time::md(8_000);
    assert_eq!(
        system.run_until(&mut trace, at, &mut system.slot()),
        RunOutcome::Reached(at)
    );
    assert_eq!(trace.obs.instruction_sources, expected_sources);
    trace.obs.digest
}

#[test]
fn jaguar_core_state_identity() {
    use top_core::jag::{
        AUDIO_CHUNK, BEHAVIOUR_EPOCH, DEVICE_CHUNKS, Jag, JagMachine, PLAY_BEHAVIOUR_EPOCH,
    };
    use top_state::{Stateful, file::locked_layout};
    use top_time::DomainId;

    assert_eq!(Jag::REFERENCE_DOMAIN, DomainId::Jag);
    assert_eq!(BEHAVIOUR_EPOCH, 18);
    assert_eq!(PLAY_BEHAVIOUR_EPOCH, 1002);
    assert_eq!((JagMachine::CHUNK, JagMachine::VERSION), (*b"JAGB", 3));
    assert_eq!(
        DEVICE_CHUNKS,
        [
            (*b"JAGB", [0; 4]),
            (*b"JBUS", [1, 0, 0, 0]),
            (*b"JG68", [2, 0, 0, 0]),
            (*b"JTOM", [3, 0, 0, 0]),
            (*b"JRIS", [3, 1, 0, 0]),
            (*b"JOPR", [3, 2, 0, 0]),
            (*b"JBLT", [3, 3, 0, 0]),
            (*b"JJRY", [4, 0, 0, 0]),
            (*b"JRIS", [4, 1, 0, 0]),
            (*b"JPRT", [5, 0, 0, 0]),
            (*b"JCRT", [6, 0, 0, 0]),
            (*b"JBUT", [7, 0, 0, 0]),
            (*b"JDRV", [7, 1, 0, 0]),
            (*b"JNVM", [7, 2, 0, 0]),
            (*b"JSKB", [6, 1, 0, 0]),
            (*b"JGDV", [6, 2, 0, 0]),
        ]
    );
    assert_eq!(AUDIO_CHUNK, (*b"JAUD", [8, 0, 0, 0]));
    for (tag, digest) in [
        (*b"JAGB", 0xd1cb_c3e3_8548_1429),
        (*b"JBUS", 0x7f2e_8aa9_7490_e732),
        (*b"JBLT", 0x7ccc_9feb_5db0_ff90),
        (*b"JOPR", 0xf27e_33a8_d28f_775e),
        (*b"JG68", 0x686e_e6c0_6b07_9e5d),
        (*b"JTOM", 0x4315_4564_94f6_ace5),
        (*b"JRIS", 0x3fb5_7584_32a6_0a16),
        (*b"JPRT", 0x2d68_ac50_cbae_e2df),
        (*b"JJRY", 0x408a_cc79_17d9_7298),
        (*b"JAUD", 0x6a2b_3297_a6ad_7c95),
        (*b"JCRT", 0xe203_d0cd_ca61_0512),
        (*b"JBUT", 0xcdf4_8465_1ace_ed44),
        (*b"JDRV", 0x454b_1395_c5ac_3be4),
        (*b"JNVM", 0x9559_3bb1_2db8_71f6),
        (*b"JSKB", 0x896f_5f16_8fea_e019),
        (*b"JGDV", 0xfc48_4fb3_deed_57ac),
    ] {
        assert_eq!(locked_layout(tag, 1), Some(digest));
    }
    assert_eq!(locked_layout(*b"JSKB", 2), Some(0x6677_cef3_258e_7cc8));
    assert_eq!(locked_layout(*b"JSKB", 3), Some(0x7b56_307a_8cbd_6fad));
    assert_eq!(locked_layout(*b"JGDV", 2), Some(0x98b9_3790_f004_04a9));
    assert_eq!(locked_layout(*b"JAGB", 2), Some(0x0192_bd14_c09a_0a8b));
    assert_eq!(locked_layout(*b"JAGB", 3), Some(0xfcd6_b634_3db7_69e2));
    assert_eq!(locked_layout(*b"JTOM", 2), Some(0x1ac3_3e42_2461_8d75));
    assert_eq!(locked_layout(*b"JPRT", 2), Some(0x2d2b_896e_b842_51aa));
    assert_eq!(locked_layout(*b"JPRT", 3), Some(0x78e9_d24d_63ab_c5e0));
    assert_eq!(locked_layout(*b"JBLT", 2), Some(0x0954_df23_f040_5f37));
    assert_eq!(locked_layout(*b"JBLT", 3), Some(0x0954_df23_f040_5f37));
    assert_eq!(locked_layout(*b"JOPR", 2), Some(0xa96f_913a_66f8_e7d5));
    assert_eq!(locked_layout(*b"JDRV", 2), Some(0xec1c_a845_a5d5_e201));
}

#[test]
fn md_tables_files_and_probes() {
    let md = KINDS.map(|kind| {
        let mut system = System::<Md>::power_on(
            Board::EARLY_NTSC,
            program(0x400, &[0x60, 0xfe]).into(),
            Box::default(),
            INSTANCE,
        )
        .unwrap();
        let trace = run(&mut system, kind, 1);
        let mut tools = system.file_tools(0).unwrap();
        let mut file = vec![0; tools.size_bound()];
        let len = system.save_file(&mut file, &mut tools).unwrap();
        (Md::table(kind).fingerprint(), trace, xxh64(0, &file[..len]))
    });
    assert_eq!(
        md,
        [
            (
                0x0d9f_3183_c3f4_ab3f,
                0x0afa_db5b_d777_3c31,
                0x6218_fefe_7b3d_d42d
            ),
            (
                0x7eb0_aa0c_b9b6_23fa,
                0x0afa_db5b_d777_3c31,
                0x6218_fefe_7b3d_d42d
            ),
            (
                0xb3b3_52d1_33fb_4256,
                0xb0ae_4c9c_8af0_5081,
                0x6218_fefe_7b3d_d42d
            ),
        ]
    );
}

#[test]
fn x32_tables_files_and_probes() {
    let x = KINDS.map(|kind| {
        let mut system = System::<S32x>::load_cartridge(
            Board::EARLY_NTSC,
            Image::from_raw(
                program(0x400, &[0x33, 0xfc, 0, 3, 0, 0xa1, 0x51, 0, 0x60, 0xfe]).into(),
            ),
            Box::default(),
            MdOptions::default(),
            x32_firmware(),
            INSTANCE,
        )
        .unwrap();
        assert_eq!(system.behaviour_epoch(), 57);
        let trace = run(&mut system, kind, 0b1_1001);
        let mut tools = system.file_tools(0).unwrap();
        let mut file = vec![0; tools.size_bound()];
        let len = system.save_file(&mut file, &mut tools).unwrap();
        (
            S32x::table(kind).fingerprint(),
            trace,
            xxh64(0, &file[..len]),
        )
    });
    assert_eq!(
        x,
        [
            (
                0x72f2_5029_e69a_66bf,
                0xcad4_c015_bf9a_b5f7,
                0x19f8_20a1_b9db_1024
            ),
            (
                0x59bd_f495_5a2e_436a,
                0x783f_04b1_ee27_a7f0,
                0x01fb_7b62_7de2_1d6a
            ),
            (
                0x205b_3351_ba5a_037b,
                0xbf0c_a322_812b_9a42,
                0x01fb_7b62_7de2_1d6a
            ),
        ]
    );
}

#[test]
fn mega_cd_tables_files_and_probes() {
    let cd = [true, false].map(|mode1| {
        KINDS.map(|kind| {
            let mut system = cd_fixture(mode1);
            let trace = run(&mut system, kind, 0b1001);
            let mut tools = system.cd_file_tools().unwrap();
            let mut file = vec![0; tools.size_bound()];
            let len = system.save_cd_file(&mut file, &mut tools).unwrap();
            (
                MdCd::table(kind).fingerprint(),
                trace,
                xxh64(0, &file[..len]),
            )
        })
    });
    assert_eq!(
        cd,
        [
            [
                (
                    0x0cb0_cf9e_db6a_1c68,
                    0x9fa4_9f06_189e_0f21,
                    0x6e36_8853_7015_eda0
                ),
                (
                    0x84cb_618c_5e94_0aab,
                    0x9fa4_9f06_189e_0f21,
                    0x6e36_8853_7015_eda0
                ),
                (
                    0xf2fe_bc01_9236_9782,
                    0xe770_04c8_cfc1_da1f,
                    0x6e36_8853_7015_eda0
                ),
            ],
            [
                (
                    0x0cb0_cf9e_db6a_1c68,
                    0x61ba_c23b_e3b3_1a4c,
                    0xeed3_7083_4d88_6d5b
                ),
                (
                    0x84cb_618c_5e94_0aab,
                    0x61ba_c23b_e3b3_1a4c,
                    0xeed3_7083_4d88_6d5b
                ),
                (
                    0xf2fe_bc01_9236_9782,
                    0x80cc_66b7_7184_875a,
                    0xeed3_7083_4d88_6d5b
                ),
            ],
        ]
    );
}

/// One line per witness, so a mismatch prints every actual value.
fn assert_rows(actual: &[String], expected: &[&str]) {
    assert!(
        actual.iter().eq(expected),
        "witness moved, actual rows:\n{}",
        actual.join("\n")
    );
}

/// `path tag version layout` of each File chunk, in File order. Scalar layouts
/// must be the ones `schemas/*.lock` registers.
fn chunk_rows(bytes: &[u8]) -> Vec<String> {
    // The File envelope is 22 bytes. A chunk is a 23-byte header, its payload
    // and an 8-byte checksum.
    let mut rest = &bytes[22..];
    let mut rows = Vec::new();
    while !rest.is_empty() {
        let tag: [u8; 4] = rest[..4].try_into().unwrap();
        let (path, kind) = (&rest[4..8], rest[8]);
        let version = u16::from_be_bytes(rest[9..11].try_into().unwrap());
        let layout = u64::from_be_bytes(rest[11..19].try_into().unwrap());
        let len = u32::from_be_bytes(rest[19..23].try_into().unwrap()) as usize;
        if kind == 1 {
            assert_eq!(locked_layout(tag, version), Some(layout), "{tag:?}");
        }
        rows.push(format!(
            "{} {} v{version} {layout:016x}",
            path.escape_ascii(),
            tag.escape_ascii()
        ));
        rest = &rest[23 + len + 8..];
    }
    rows
}

/// The combined 32X + Mega CD composition, with Main enabling the adapter
/// after it releases Sub.
fn x32cd_fixture(mode1: bool, profile: S32xCdProfile, pcb: bool) -> System<S32xCd> {
    let mut code = release_sub(mode1);
    code.extend([0x33, 0xfc, 0, 3, 0, 0xa1, 0x51, 0, 0x60, 0xfe]);
    let firmware = S32xCdFirmware {
        cd: cd_bios(if mode1 { &[] } else { &code }),
        adapter: x32_firmware(),
    };
    let (board, options) = (Board::EARLY_NTSC, MdOptions::default());
    if mode1 {
        System::power_on_32xcd_mode1(
            S32xCdMode1Config::new(board, options, profile, firmware, Vec::new(), None),
            Image::from_raw(program(0x400, &code).into()),
            Box::default(),
            &[],
            None,
            INSTANCE,
        )
    } else if pcb {
        System::power_on_32xcd_pcb(
            board,
            options,
            profile,
            firmware,
            Vec::new(),
            None,
            INSTANCE,
            PcbConfig {
                capacity: PcbCapacity::Mib4,
                slot: PcbSlot::FIRST,
                write_protected: false,
            },
            Box::default(),
        )
    } else {
        System::power_on_32xcd_disc_with_profile(
            board,
            options,
            profile,
            firmware,
            Vec::new(),
            None,
            INSTANCE,
        )
    }
    .unwrap()
}

fn x32cd_file(system: &System<S32xCd>) -> Vec<u8> {
    let mut tools = system.x32cd_file_tools(0).unwrap();
    let mut file = vec![0; tools.size_bound()];
    let len = system.save_x32cd_file(&mut file, &mut tools).unwrap();
    file.truncate(len);
    file
}

/// The combined machine binds its profile at power-on: Exact admits only the
/// Exact stepped driver, Play only an unobserved run.
fn x32cd_row(name: &str, mode1: bool, pcb: bool, profile: S32xCdProfile) -> String {
    let mut system = x32cd_fixture(mode1, profile, pcb);
    let trace = if profile == S32xCdProfile::Exact {
        // Main, both SH-2s and Sub in the combined master numbering.
        format!("{:016x}", run(&mut system, TableKind::Exact, 0b1001_1001))
    } else {
        let at = Time::md(8_000);
        assert_eq!(
            system.run_until(&mut Play, at, &mut system.slot()),
            RunOutcome::Reached(at)
        );
        "unobserved".into()
    };
    let (identity, _) = system.x32cd_identity();
    format!(
        "{name} {profile:?} identity={:032x} trace={trace} file={:016x}",
        u128::from_be_bytes(identity),
        xxh64(0, &x32cd_file(&system))
    )
}

#[test]
fn x32cd_tables_files_and_probes() {
    let mut rows: Vec<_> = KINDS
        .iter()
        .map(|&kind| format!("table {kind:?} {:016x}", S32xCd::table(kind).fingerprint()))
        .collect();
    for (name, mode1, pcb) in [
        ("mode1", true, false),
        ("disc", false, false),
        ("disc+pcb", false, true),
    ] {
        for profile in [S32xCdProfile::Exact, S32xCdProfile::Play] {
            rows.push(x32cd_row(name, mode1, pcb, profile));
        }
    }
    assert_rows(
        &rows,
        &[
            "table Fast 9e1944662546a976",
            "table Exact 8d08b01a9ad96f51",
            "table Audit 28c84f018b44d60e",
            "mode1 Exact identity=45debde97faaa722b02984539205b987 trace=10fbc5c9c9b93da9 file=f11b790c08bdfaf8",
            "mode1 Play identity=41f21d81517f04523a09cbd11f8443c0 trace=unobserved file=f2026d7cc8526ac3",
            "disc Exact identity=b347259a4a304cd1a8ff91672e42cd56 trace=37cac6b0aa9562b7 file=47a3ccf17dff2f0c",
            "disc Play identity=d044dc57c01ee2cbd110d106a7d7f7da trace=unobserved file=86cfa69cd9323fc7",
            "disc+pcb Exact identity=9d3c4216a14042469479f790ae9fb718 trace=37cac6b0aa9562b7 file=2357e38c7082545c",
            "disc+pcb Play identity=e9d0486af11c4ee1f727180dbf53f376 trace=unobserved file=0047ebf49add416e",
        ],
    );
}

/// The board output filter shapes the sound for the host. A run that keeps
/// its audio, one that discards it and one without the filter reach the same
/// state hash, on every machine that contains the Mega Drive.
#[test]
fn md_board_filter_stays_out_of_the_state_hash() {
    const AT: Time = Time::md(200_001);
    macro_rules! check {
        ($name:literal, $make:expr, $file:expr, |$system:ident, $slot:ident| $run:expr) => {{
            let outcome = [
                (MdBoardFilter::COMMON, true),
                (MdBoardFilter::COMMON, false),
                (MdBoardFilter::Bypass, true),
            ]
            .map(|(board, keep)| {
                let mut system = $make;
                system.set_board_filter(board);
                let mut slot = system.slot();
                let reached = if keep {
                    let ($system, $slot) = (&mut system, &mut slot);
                    $run
                } else {
                    system.run_until(&mut Play, AT, &mut slot)
                };
                assert_eq!(reached, RunOutcome::Reached(AT), $name);
                let (mut scratch, mut cache) = system.hash_tools();
                let hash = system.state_hash(&mut scratch, &mut cache).unwrap();
                (hash, $file(&system))
            });
            let [kept, discarded, bypass] = outcome;
            assert_eq!(kept.0, discarded.0, "{}: kept against discarded", $name);
            assert_eq!(kept.0, bypass.0, "{}: filter against bypass", $name);
            // The saved state still carries the preset and the history.
            assert_ne!(kept.1, bypass.1, "{}: filter not saved", $name);
            assert_ne!(discarded.1, bypass.1, "{}: preset not saved", $name);
            kept.1 != discarded.1
        }};
    }
    let md = check!(
        "MD",
        System::<Md>::power_on(
            Board::EARLY_NTSC,
            program(0x400, &[0x60, 0xfe]).into(),
            Box::default(),
            INSTANCE,
        )
        .unwrap(),
        |system: &System<Md>| {
            let mut tools = system.file_tools(0).unwrap();
            let mut file = vec![0; tools.size_bound()];
            let len = system.save_file(&mut file, &mut tools).unwrap();
            file.truncate(len);
            file
        },
        |system, slot| system.run_with_sinks(&mut Play, AT, slot, &mut (), &mut ())
    );
    let x32 = check!(
        "32X",
        System::<S32x>::load_cartridge(
            Board::EARLY_NTSC,
            Image::from_raw(
                program(0x400, &[0x33, 0xfc, 0, 3, 0, 0xa1, 0x51, 0, 0x60, 0xfe]).into(),
            ),
            Box::default(),
            MdOptions::default(),
            x32_firmware(),
            INSTANCE,
        )
        .unwrap(),
        |system: &System<S32x>| {
            let mut tools = system.file_tools(0).unwrap();
            let mut file = vec![0; tools.size_bound()];
            let len = system.save_file(&mut file, &mut tools).unwrap();
            file.truncate(len);
            file
        },
        |system, slot| system.run_serial_with_sinks(&mut Play, AT, slot, &mut (), &mut ())
    );
    let mcd = check!("Mega CD", cd_fixture(true), pac_file, |system, slot| system
        .run_cd_with_sinks(&mut Play, AT, slot, &mut (), &mut ()));
    // A discarded sample leaves the saved history unseeded.
    assert!(md && x32 && mcd, "kept and discarded histories are equal");
    // The combined machine hashes its scalars as one value, and it mixes
    // every sample, so only the hash is compared here.
    let _ = check!(
        "32X CD",
        x32cd_fixture(true, S32xCdProfile::Play, false),
        x32cd_file,
        |system, slot| system
            .run_32xcd_video(&mut Play, AT, slot, &mut (), &mut (), None)
            .0
    );
}

#[test]
fn x32cd_file_epoch_and_chunk_layouts() {
    let files = [S32xCdProfile::Exact, S32xCdProfile::Play]
        .map(|profile| x32cd_file(&x32cd_fixture(true, profile, false)));
    for file in &files {
        assert_eq!(image_epoch(file).unwrap(), 0x3243_440d);
    }
    let rows = chunk_rows(&files[0]);
    assert_eq!(
        rows,
        chunk_rows(&files[1]),
        "both profiles share one layout"
    );
    assert_rows(
        &rows,
        &[
            r"\x00\x00\x00\x00 IDEN v1 8ae3df273dc6da27",
            r"\x00\x00\x00\x00 MD   v4 4414688812112d4a",
            r"\x00\x00\x00\x01 M68K v4 686ee6c06b079e5d",
            r"\x00\x00\x00\x02 Z80  v4 5157b522a061be0a",
            "CLK  MACH v10 b593cce4666e9e33",
            "CART CART v4 0d7524667befc4cb",
            "FM   OPN2 v2 8c94822369a190d0",
            "IO   MDIO v3 0ee091a9c1746edd",
            "PSG  PSG  v2 65abc99ca622ca43",
            "VDP  VDP  v5 a8bba79859fda54a",
            "XSH0 SH2  v8 7a4724cc43d78a72",
            "XSH1 SH2  v8 7a4724cc43d78a72",
            "XBUS XBUS v2 4fdcb153f6f7243d",
            "X32  SERX v24 e97fc1db9c2259c4",
            "CSUB M68K v4 686ee6c06b079e5d",
            "MCD  MCD  v18 e636d7fac62ae76a",
            "XCDL XCDL v3 3454a3a1452993c7",
            r"\x00\x00\x00\x00 MEM\x01 v1 21571fce91f84b09",
            r"\x00\x00\x00\x00 MEM\x02 v1 21571fce91f84b09",
            r"VDP  MEM\x01 v1 21571fce91f84b09",
            r"VDP  MEM\x02 v1 21571fce91f84b09",
            r"VDP  MEM\x03 v1 21571fce91f84b09",
            r"X32  MEM\x01 v1 21571fce91f84b09",
            r"XSH0 MEM\x01 v1 21571fce91f84b09",
            r"XSH1 MEM\x01 v1 21571fce91f84b09",
            r"XVDP MEM\x02 v1 21571fce91f84b09",
            r"XVDP MEM\x03 v1 21571fce91f84b09",
            r"XVDP MEM\x04 v1 21571fce91f84b09",
            r"scd  MEM\x01 v1 21571fce91f84b09",
            r"scd  MEM\x02 v1 21571fce91f84b09",
            r"scd  MEM\x03 v1 21571fce91f84b09",
            r"scd  MEM\x04 v1 21571fce91f84b09",
            r"scd  MEM\x05 v1 21571fce91f84b09",
            r"\x00\x00\x00\x00 END  v1 f697682f0ad8fd7b",
        ],
    );
}

fn pac_file(system: &System<MdCd>) -> Vec<u8> {
    let mut tools = system.cd_file_tools().unwrap();
    let mut file = vec![0; tools.size_bound()];
    let len = system.save_cd_file(&mut file, &mut tools).unwrap();
    file.truncate(len);
    file
}

fn pac_rows(make: impl Fn() -> System<MdCd>, sources: u8) -> Vec<String> {
    KINDS
        .iter()
        .map(|&kind| {
            let mut system = make();
            assert_eq!(system.cd_board(), CdBoard::SegaPac);
            let trace = run(&mut system, kind, sources);
            format!(
                "{kind:?} table={:016x} identity={:032x} trace={trace:016x} file={:016x}",
                MdCd::table(kind).fingerprint(),
                u128::from_be_bytes(system.configuration_fingerprint()),
                xxh64(0, &pac_file(&system))
            )
        })
        .collect()
}

/// The Sega PAC board under an authored boot program. Only a build with
/// `--features pac-test-fixtures` can construct it.
#[cfg(feature = "pac-test-fixtures")]
#[test]
fn mld_authored_tables_files_and_probes() {
    let make = || {
        let mut code = release_sub(false);
        code.extend([0x60, 0xfe]);
        System::power_on_authored_pac(disc_boot(cd_bios(&code)), INSTANCE, Vec::new(), None)
            .unwrap()
    };
    assert_rows(
        &pac_rows(make, 0b1001),
        &[
            "Fast table=0cb0cf9edb6a1c68 identity=75cf6630873740a3d27e5b052da4c5d7 trace=61bac23be3b31a4c file=4141742ca28dea00",
            "Exact table=84cb618c5e940aab identity=75cf6630873740a3d27e5b052da4c5d7 trace=61bac23be3b31a4c file=4141742ca28dea00",
            "Audit table=f2febc0192369782 identity=75cf6630873740a3d27e5b052da4c5d7 trace=80cc66b77184875a file=4141742ca28dea00",
        ],
    );
}

/// The Sega PAC board under the owner's USA 1.04 firmware, looked up by hash.
#[test]
fn mld_tables_files_and_probes() {
    let Some(bios) = mld_corpus::owner_bios(SegaPacBios::Usa104) else {
        return;
    };
    let make =
        || System::power_on_sega_pac(disc_boot(bios.clone()), Box::default(), INSTANCE).unwrap();
    let file = pac_file(&make());
    let mut rows = pac_rows(make, 0b1);
    rows.push(format!("epoch {}", image_epoch(&file).unwrap()));
    rows.extend(chunk_rows(&file));
    assert_rows(
        &rows,
        &[
            "Fast table=0cb0cf9edb6a1c68 identity=c74488059843d0886d8b06e28497caae trace=ede75a15fd72f11e file=473957334674341e",
            "Exact table=84cb618c5e940aab identity=c74488059843d0886d8b06e28497caae trace=ede75a15fd72f11e file=473957334674341e",
            "Audit table=f2febc0192369782 identity=c74488059843d0886d8b06e28497caae trace=4876110ca01c5246 file=473957334674341e",
            "epoch 29",
            r"\x00\x00\x00\x00 IDEN v1 8ae3df273dc6da27",
            r"\x00\x00\x00\x00 MD   v4 4414688812112d4a",
            r"\x00\x00\x00\x01 M68K v4 686ee6c06b079e5d",
            r"\x00\x00\x00\x02 Z80  v4 5157b522a061be0a",
            "CLK  MACH v8 188941e28fcb7f55",
            "CART CART v4 0d7524667befc4cb",
            "FM   OPN2 v2 8c94822369a190d0",
            "IO   MDIO v3 0ee091a9c1746edd",
            "PSG  PSG  v2 65abc99ca622ca43",
            "VDP  VDP  v5 a8bba79859fda54a",
            "CSUB M68K v4 686ee6c06b079e5d",
            "MCD  MCD  v18 e636d7fac62ae76a",
            "MLD  MLD  v3 61f04fb70078f3ac",
            r"\x00\x00\x00\x00 MEM\x01 v1 21571fce91f84b09",
            r"\x00\x00\x00\x00 MEM\x02 v1 21571fce91f84b09",
            r"VDP  MEM\x01 v1 21571fce91f84b09",
            r"VDP  MEM\x02 v1 21571fce91f84b09",
            r"VDP  MEM\x03 v1 21571fce91f84b09",
            r"scd  MEM\x01 v1 21571fce91f84b09",
            r"scd  MEM\x02 v1 21571fce91f84b09",
            r"scd  MEM\x03 v1 21571fce91f84b09",
            r"scd  MEM\x04 v1 21571fce91f84b09",
            r"scd  MEM\x05 v1 21571fce91f84b09",
            r"\x00\x00\x00\x00 END  v1 f697682f0ad8fd7b",
        ],
    );
}

#[test]
fn nmos_6502_chunk_identity() {
    use top_6502::{Cpu, M6502, Snapshot};
    use top_state::{Stateful, file};
    assert_eq!(Cpu::<M6502>::CHUNK, *b"6502");
    assert_eq!(Cpu::<M6502>::VERSION, 1);
    assert_eq!(file::layout::<Snapshot>(), 0x0d08_9419_8535_c90f);
}

#[test]
fn huc6280_chunk_identity() {
    use top_huc6280::{Cpu, Snapshot};
    use top_state::{Stateful, file};

    assert_eq!((Cpu::CHUNK, Cpu::VERSION), (*b"6280", 1));
    assert_eq!(file::layout::<Snapshot>(), 0x42bd_d9d4_2399_9c11);
}

#[test]
fn ngp_mcu_and_tlcs_chunk_identity() {
    use top_core::ngp::Rtc;
    use top_core::ngp::mcu::Mcu;
    use top_state::{Stateful, file};
    use top_tlcs900::{Cpu, Scalars};
    assert_eq!((Cpu::CHUNK, Cpu::VERSION), (*b"T9H ", 3));
    assert_eq!(
        file::layout::<file::CpuImage<Scalars>>(),
        0x10d0_06b4_70d0_f5bb
    );
    assert_eq!((Mcu::CHUNK, Mcu::VERSION), (*b"NMCU", 2));
    assert_eq!(file::layout::<Mcu>(), 0xa4f8_b1cb_9371_107c);
    // NRTC v1 (0x2f36_fb00_35fa_d4ce) and v2 (0xd7d0_9115_f936_9aee) kept their rows in
    // schemas/ngp.lock. v3 adds the count of date writes.
    assert_eq!(file::layout::<top_ngp::rtc::RtcV2>(), 0xd7d0_9115_f936_9aee);
    assert_eq!((Rtc::CHUNK, Rtc::VERSION), (*b"NRTC", 3));
    assert_eq!(file::layout::<Rtc>(), 0x6c7c_ba7f_0e88_d907);
}

#[test]
fn ngp_pair_identity() {
    use top_core::ngp::pair::{Cable, NgpPair, NgpPairMachine};
    use top_state::Stateful;

    assert_eq!(NgpPair::REFERENCE_DOMAIN, top_time::DomainId::Ngp);
    assert_eq!(
        (
            NgpPairMachine::CHUNK,
            NgpPairMachine::VERSION,
            top_state::file::layout::<Cable>()
        ),
        (*b"NGPR", 1, 0x99ca_2508_1e0c_fbf5)
    );
}

#[test]
fn ngp_board_identity() {
    use top_core::ngp::{BIOS_LEN, Machine, Model, Ngp, NgpExt, NgpStateExt};
    use top_state::Stateful;
    assert_eq!((Machine::CHUNK, Machine::VERSION), (*b"NGP ", 5));
    assert_eq!(
        top_state::file::layout::<top_core::ngp::Board>(),
        0x92de_7e68_5f8b_1979
    );
    assert_eq!(
        top_state::file::layout::<top_psg::t6w28::T6w28State>(),
        0x9c2e_9ddb_814e_5ed5
    );
    assert_eq!(
        top_state::file::layout::<top_audio::ngp::NgpMixer>(),
        0xcc7f_23c7_4206_9fe8
    );
    assert_eq!(
        (
            top_cart::ngp::Flash::CHUNK,
            top_cart::ngp::Flash::VERSION,
            top_state::file::layout::<top_cart::ngp::Flash>()
        ),
        (*b"NFLA", 1, 0x65de_a99d_5c8c_27cf)
    );
    assert_eq!(
        (
            top_ngp::shutdown::Off::CHUNK,
            top_ngp::shutdown::Off::VERSION,
            top_state::file::layout::<top_ngp::shutdown::OffState>()
        ),
        (*b"NSDN", 1, 0x2fd6_28e8_e281_b868)
    );
    assert_eq!(
        (
            top_ngp::hle::Hle::CHUNK,
            top_ngp::hle::Hle::VERSION,
            top_state::file::layout::<top_ngp::hle::HleState>()
        ),
        (*b"NHLE", 1, 0x3ab1_8893_eaea_e787)
    );
    let mut cart = vec![0; 0x80000].into_boxed_slice();
    cart[..28].copy_from_slice(b" LICENSED BY SNK CORPORATION");
    cart[28..32].copy_from_slice(&0x20_0040_u32.to_le_bytes());
    let system = System::ngp_testboot(
        Model::Ngpc,
        vec![0xff; BIOS_LEN].into_boxed_slice(),
        cart,
        INSTANCE,
    )
    .unwrap();
    assert_eq!(system.ngp_state_identity().1, 11);
    assert_eq!(Ngp::REFERENCE_DOMAIN, top_time::DomainId::Ngp);
    for kind in KINDS {
        assert_eq!(Ngp::table(kind).fingerprint(), 0x6a0c_15a5_9d00_97da);
    }
}

fn ngcd_fixture(
    board: top_core::ngcd::Board,
    region: top_core::ngcd::Region,
) -> System<top_core::ngcd::Ngcd> {
    use top_core::ngcd::{Firmware, Profile, SYSTEM_ROM_LEN, ZOOM_ROM_LEN};
    let mut rom = vec![0; SYSTEM_ROM_LEN];
    rom[..8].copy_from_slice(&[0x00, 0x10, 0xd0, 0x00, 0x00, 0xc0, 0x01, 0x00]);
    rom[0x100..0x102].copy_from_slice(&[0x60, 0xfe]); // BRA.S self
    let firmware = Firmware::from_normalized(
        rom.into_boxed_slice(),
        vec![0; ZOOM_ROM_LEN].into_boxed_slice(),
    )
    .unwrap();
    System::ngcd_boot(Profile { board, region }, firmware, None, INSTANCE).unwrap()
}

/// The table fingerprint, trace digest and File hash of one idle field.
fn ngcd_idle_run(kind: TableKind) -> (u64, u64, u64) {
    use top_core::ngcd::{Board, Ngcd, Region};

    let mut system = ngcd_fixture(Board::EarlyTop, Region::Japan);
    let mut trace = Inspect::trace(Trace::default(), kind);
    let at = Time::ngcd(top_core::ngcd::NgcdTimebase::FIELD);
    assert_eq!(
        system.run_until(&mut trace, at, &mut system.slot()),
        RunOutcome::Reached(at)
    );
    assert_eq!(trace.obs.instruction_sources, 1);
    let trace = trace.obs.digest;
    let mut scratch = system.state_scratch();
    let (size, _) = system.ngcd_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; size];
    let len = system.save_ngcd_file(&mut file, &mut scratch).unwrap();
    (
        Ngcd::table(kind).fingerprint(),
        trace,
        xxh64(0, &file[..len]),
    )
}

/// NGCD-BASE0 identity witness. Shared-chip cuts that claim "NGCD unchanged"
/// must leave every value below as it is. The behavioural baselines live in
/// `crates/top-core/src/ngcd/baseline_tests.rs`.
#[test]
fn ngcd_tables_files_and_probes() {
    let runs = KINDS.map(ngcd_idle_run);
    assert_eq!(
        runs.map(|(table, trace, _)| (table, trace)),
        [(0xee55_c4ad_52ef_b11c, 0x417d_c24c_ad61_5c52); 3]
    );
    // The table kind never reaches the File. `ngcd_file_digest` pins its hash.
    assert!(runs.iter().all(|run| run.2 == runs[0].2));
}

/// The File hash of the same run, which moves with the behaviour epoch.
#[test]
fn ngcd_file_digest() {
    assert_eq!(ngcd_idle_run(KINDS[0]).2, 0xb9f7_17cb_d10e_e568);
}

#[test]
fn ngcd_state_identity_per_profile() {
    use top_core::ngcd::{Board, Region};

    let identity = [
        (Board::Front, Region::Japan),
        (Board::EarlyTop, Region::Japan),
        (Board::LateTop, Region::Usa),
        (Board::Cdz, Region::Europe),
    ]
    .map(|(board, region)| {
        let (fingerprint, epoch, schema) = ngcd_fixture(board, region).ngcd_state_identity();
        (u128::from_be_bytes(fingerprint), epoch, schema)
    });
    assert_eq!(
        identity,
        [
            (
                0x7d7c_a9b4_c366_a797_de72_4555_9b84_9cd8,
                14,
                0xa254_f3a5_02ef_e3ce
            ),
            (
                0x7a00_9fa5_86bc_e9df_ce22_972f_d060_4c42,
                14,
                0xa254_f3a5_02ef_e3ce
            ),
            (
                0x6ffd_7d2f_8daa_70d6_6ccd_9528_1d08_8f9a,
                14,
                0xa254_f3a5_02ef_e3ce
            ),
            (
                0xbb19_9fd6_bfa7_5e4a_3389_b86b_6417_4551,
                15,
                0xa254_f3a5_02ef_e3ce
            ),
        ]
    );
}

fn neogeo_boot_file(board: top_core::neogeo::Board) -> u64 {
    let system = neogeo_fixture(board);
    let mut scratch = system.state_scratch();
    let (size, _) = system.neogeo_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; size];
    let len = system.save_neogeo_file(&mut file, &mut scratch).unwrap();
    let mut fresh = neogeo_fixture(board);
    fresh
        .load_neogeo_file(
            &file[..len],
            &mut scratch,
            &mut top_state::file::Directory::new(64),
        )
        .unwrap();
    assert_eq!(
        fresh.neogeo_state_identity(),
        system.neogeo_state_identity()
    );
    assert_eq!(fresh.cut(), system.cut());
    xxh64(0, &file[..len])
}

fn neogeo_fixture(board: top_core::neogeo::Board) -> System<top_core::neogeo::NeoGeo> {
    let (firmware, cartridge) = neogeo_parts(board);
    System::neogeo_boot(board, firmware, Some(cartridge), INSTANCE).unwrap()
}

fn neogeo_parts(
    board: top_core::neogeo::Board,
) -> (top_core::neogeo::Firmware, top_core::neogeo::Cartridge) {
    use top_core::neogeo::{Cartridge, Firmware};
    let mut bios = vec![0; 0x2_0000];
    bios[..8].copy_from_slice(&[0x00, 0x10, 0xf3, 0x00, 0x00, 0xc0, 0x01, 0x00]);
    bios[0x100..0x102].copy_from_slice(&[0x60, 0xfe]); // BRA.S self
    let (sm1, sfix) = if board.has_system_pair() {
        (
            Some(vec![0x76; 0x2_0000].into_boxed_slice()), // HALT
            Some(vec![0; 0x2_0000].into_boxed_slice()),
        )
    } else {
        (None, None)
    };
    let firmware = Firmware::new(
        board,
        bios.into_boxed_slice(),
        sm1,
        sfix,
        vec![0; 0x1_0000].into_boxed_slice(),
    )
    .unwrap();
    let cartridge = Cartridge {
        p: vec![0; 0x10_0000].into_boxed_slice(),
        m1: vec![0x76; 0x1_0000].into_boxed_slice(),
        ..Cartridge::default()
    };
    (firmware, cartridge)
}

/// I-NG-CORE1 identity of the cartridge family (ADR-0021). The chunk layouts
/// below are append-only. The table fingerprint, the observation stream and
/// the File of a fixture run are equal across Fast, Exact and Audit because
/// one resource table serves all three.
fn neogeo_chunk_layouts() {
    use top_state::file::layout;

    assert_eq!(
        layout::<top_core::neogeo::regs::Registers>(),
        0x8e92_6811_6306_f0b2
    );
    assert_eq!(
        layout::<top_core::neogeo::link::Link>(),
        0x72d6_a8bd_e87f_910d
    );
    assert_eq!(
        layout::<top_core::neogeo::regs::Inputs>(),
        0xff92_14f0_a737_d00a
    );
    assert_eq!(
        layout::<top_core::neogeo::latch::SystemLatch>(),
        0x5d48_b05d_66de_8786
    );
    assert_eq!(
        layout::<top_core::neogeo::irq::Interrupts>(),
        0xfcb3_7942_cfa0_fed6
    );
    assert_eq!(
        layout::<top_core::neogeo::watchdog::Watchdog>(),
        0x70a5_3846_fe7f_9fcd
    );
    // PWindows and Interrupts are both one u8 field in 0..8, so one digest.
    assert_eq!(
        layout::<top_core::cartridge::neogeo::PWindows>(),
        0xfcb3_7942_cfa0_fed6
    );
    assert_eq!(
        layout::<top_core::cartridge::neogeo::z80_banking::Z80Banks>(),
        0xaec2_0805_f11b_6339
    );
    assert_eq!(
        (
            top_audio::NeoGeoMixer::CHUNK,
            top_audio::NeoGeoMixer::VERSION,
            layout::<top_audio::NeoGeoMixer>()
        ),
        (*b"NCMR", 1, 0x1198_5fe9_6a57_18da)
    );
    // I-NG-MVS1: the cabinet outputs (NGMV), the calendar chip (NGRT) and its
    // calendar field group. Append only, like the rows of schemas/*.lock.
    assert_eq!(
        layout::<top_core::neogeo::Calendar>(),
        0x68f3_05f0_8a0f_61af
    );
    assert_eq!(layout::<top_core::neogeo::Cabinet>(), 0x548b_3425_30f5_37e0);
    assert_eq!(
        layout::<top_core::neogeo::Upd4990a>(),
        0x9450_f7d9_f67c_fd97
    );
    neogeo_cart_device_chunk_layouts();
    // I-NG-OPNB2: the cartridge chip is OPNB v2 (it adds the ADPCM-B voice) and
    // the Neo Geo CD chunk is still v1 with its old layout digest.
    assert_eq!(
        (
            top_opnb::CartOpnb::CHUNK,
            top_opnb::CartOpnb::VERSION,
            layout::<top_opnb::CartOpnb>()
        ),
        (*b"OPNB", 2, 0x7053_376a_256d_84cb)
    );
    assert_eq!(
        (
            top_opnb::Opnb::CHUNK,
            top_opnb::Opnb::VERSION,
            layout::<top_opnb::Opnb>()
        ),
        (*b"OPNB", 1, 0x6ce7_7c88_dab2_80fc)
    );
}

fn neogeo_cart_device_chunk_layouts() {
    use top_state::file::layout;

    // I-NG-LINK1: the cartridge multi-play link window (NGCR v2).
    assert_eq!(
        layout::<top_core::neogeo::CartLink>(),
        0x5d48_b05d_66de_8786
    );
    assert_eq!(layout::<top_core::neogeo::ProCt0>(), 0xfa5e_5b48_ca3d_4118);
    assert_eq!(
        layout::<top_core::neogeo::Kof98Overlay>(),
        0xae34_51e6_4aa6_6a6a
    );
    assert_eq!(
        layout::<top_core::neogeo::MslugxSerial>(),
        0x0b57_7b0f_fa09_4b67
    );
    assert_eq!(
        layout::<top_core::neogeo::PvcDevice>(),
        0x4d97_ccd7_961f_fec5
    );
    assert_eq!(
        layout::<top_core::neogeo::SmaDevice>(),
        0xe993_cbec_2b3b_f551
    );
    assert_eq!(
        layout::<top_core::neogeo::ProtectionState>(),
        0xc62c_567e_a6b3_c743
    );
    assert_eq!(
        layout::<top_core::neogeo::VlinerIo>(),
        0xb97f_178f_3737_0480
    );
    assert_eq!(
        layout::<top_core::neogeo::slots::SlotDisplays>(),
        0xbe2b_e580_6a61_6a9d
    );
    assert_eq!(
        layout::<top_core::neogeo::Peripherals>(),
        0x0b3c_f286_1f14_6dfd
    );
}

#[test]
fn neogeo_cartridge_chunk_and_run_identity() {
    use top_core::neogeo::{Board, NeoGeo};

    neogeo_chunk_layouts();
    let mut run_identity = Vec::new();
    for board in [Board::Mvs, Board::Aes] {
        let runs = KINDS.map(|kind| {
            let mut system = neogeo_fixture(board);
            assert_eq!(system.behaviour_epoch(), 11);
            let mut trace = Inspect::trace(Trace::default(), kind);
            let at = Time {
                domain: board.domain(),
                edge: board.grid().field(),
            };
            assert_eq!(
                system.run_until(&mut trace, at, &mut system.slot()),
                RunOutcome::Reached(at)
            );
            let mut scratch = system.state_scratch();
            let (size, _) = system.neogeo_file_requirements(&mut scratch).unwrap();
            let mut file = vec![0; size];
            let len = system.save_neogeo_file(&mut file, &mut scratch).unwrap();
            (
                NeoGeo::table(kind).fingerprint(),
                trace.obs.digest,
                xxh64(0, &file[..len]),
            )
        });
        assert_eq!(runs[0], runs[1], "{board:?}");
        assert_eq!(runs[1], runs[2], "{board:?}");
        // The table fingerprint was derived by an independent XXH64 that first
        // reproduced the locked NGCD fingerprint 0xee55_c4ad_52ef_b11c.
        assert_eq!(runs[0].0, 0xde79_b410_3302_06fe, "{board:?} table");
        run_identity.push((board, runs[0].1, runs[0].2));
    }
    // Configuration fingerprints were derived from the fixture bytes with
    // SHA-256, in the boot order. The schema digest is the positional layout.
    // NGCT/NGCR continuity is checked by the boot-file round trip.
    let (mvs, aes) = (
        neogeo_fixture(Board::Mvs).neogeo_state_identity(),
        neogeo_fixture(Board::Aes).neogeo_state_identity(),
    );
    assert_ne!(mvs.0, aes.0);
    assert_eq!((mvs.1, aes.1), (11, 11));
    let boot_files = [Board::Mvs, Board::Aes].map(neogeo_boot_file);
    let runs: Vec<_> = run_identity
        .iter()
        .map(|(_, obs, file)| (*obs, *file))
        .collect();
    assert_eq!(
        (runs[0], runs[1], mvs.2, aes.2, boot_files[0], boot_files[1]),
        (
            (0xea83_4658_d3a9_00e7, 0x44ea_9f0e_362c_7d4a),
            (0xb640_0895_e01f_735d, 0xbb90_f8d3_b915_560f),
            0x2974_32aa_9d4e_6074,
            0x5291_3010_9576_0e1f,
            0x2e20_5764_22c2_37a9,
            0xad0e_2004_3329_3d01
        ),
        "GATE #1161 Neo Geo identity"
    );
}

/// I-NG-MVS1 continuity: a cabinet with non-default boot inputs (boot DIPs, a
/// sealed RTC seed, an initial backup image) is one identity; its File of a
/// fixture run restores to a machine that runs on to the same File, and the
/// same run is equal across Fast, Exact and Audit.
#[test]
fn neogeo_cabinet_boot_inputs_are_continuous_across_a_file() {
    use top_core::neogeo::{Board, Cabinet, CabinetBoot, Calendar, Fit, Upd4990a};

    let seed = Upd4990a::start(
        Calendar {
            year: 99,
            month: 12,
            weekday: 5,
            day: 31,
            hour: 23,
            minute: 59,
            second: 50,
        },
        12_345,
    );
    let boot = || CabinetBoot {
        fit: Fit::JAMMA,
        dips: 0xbf,
        rtc: seed,
        backup: Some(vec![0x5a; 0x1_0000].into_boxed_slice()),
    };
    let build = |boot: &CabinetBoot| {
        let (firmware, cartridge) = neogeo_parts(Board::Mvs);
        System::neogeo_boot_cabinet(Board::Mvs, firmware, Some(cartridge), boot, INSTANCE).unwrap()
    };
    let board = Board::Mvs;
    // Ten fields still cross the ~8-field watchdog period with margin on both
    // sides while keeping the unoptimized CI run well under two minutes.
    let end = Time {
        domain: board.domain(),
        edge: 10 * board.grid().field(),
    };
    let runs = KINDS.map(|kind| {
        let mut system = build(&boot());
        let mut trace = Inspect::trace(Trace::default(), kind);
        assert_eq!(
            system.run_until(&mut trace, end, &mut system.slot()),
            RunOutcome::Reached(end)
        );
        // The chip kept counting from its seed; the cabinet is inert.
        assert_eq!(system.neogeo_backup().unwrap()[0], 0x5a);
        assert_eq!(
            system.neogeo_cabinet().unwrap(),
            Cabinet::power_on(Fit::JAMMA)
        );
        let mut scratch = system.state_scratch();
        let (size, _) = system.neogeo_file_requirements(&mut scratch).unwrap();
        let mut file = vec![0; size];
        let len = system.save_neogeo_file(&mut file, &mut scratch).unwrap();
        (trace.obs.digest, xxh64(0, &file[..len]))
    });
    assert_eq!(runs[0], runs[1]);
    assert_eq!(runs[1], runs[2]);

    // A File restores into the same cabinet and into no other.
    let mut system = build(&boot());
    let mut scratch = system.state_scratch();
    assert_eq!(
        system.run_until(&mut Play, end, &mut system.slot()),
        RunOutcome::Reached(end)
    );
    let (size, _) = system.neogeo_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; size];
    let len = system.save_neogeo_file(&mut file, &mut scratch).unwrap();
    let mut same = build(&boot());
    same.load_neogeo_file(
        &file[..len],
        &mut scratch,
        &mut top_state::file::Directory::new(64),
    )
    .unwrap();
    assert_eq!(same.neogeo_rtc(), system.neogeo_rtc());
    let other_dips = CabinetBoot {
        dips: 0xbe,
        ..boot()
    };
    let mut other = build(&other_dips);
    assert!(
        other
            .load_neogeo_file(
                &file[..len],
                &mut scratch,
                &mut top_state::file::Directory::new(64),
            )
            .is_err(),
        "a boot-class DIP is part of identity"
    );
    assert_ne!(
        build(&boot()).neogeo_state_identity().0,
        build(&other_dips).neogeo_state_identity().0
    );
    // The seed and the initial backup are boot inputs, not identity.
    let reseeded = CabinetBoot {
        rtc: Upd4990a::start(Calendar::MIN, 7),
        backup: None,
        ..boot()
    };
    assert_eq!(
        build(&boot()).neogeo_state_identity().0,
        build(&reseeded).neogeo_state_identity().0
    );
}

/// I-NG-CARD1 continuity: a memory card's boot inputs (presence, write-protect
/// switch and initial 2 KiB image) are not part of machine identity on either
/// AES or MVS, so a File saved with a card restores into a machine booted
/// without one and runs identically across Fast, Exact and Audit.
#[test]
fn neogeo_card_boot_inputs_are_continuous_across_a_file() {
    use top_core::neogeo::{Board, CabinetBoot, CardBoot, MemoryCard};

    assert_eq!(
        top_state::file::layout::<MemoryCard>(),
        0x1d0b_ff9b_9e44_3c5e
    );

    for board in [Board::Mvs, Board::Aes] {
        let mut image = vec![0u8; top_core::neogeo::board::MEMCARD_BYTES];
        image[0] = 0x42;
        image[0x7ff] = 0x99;
        let with_card = CardBoot {
            inserted: true,
            write_protected: true,
            image: Some(image.into_boxed_slice()),
        };
        let build = |card: &CardBoot| {
            let (firmware, cartridge) = neogeo_parts(board);
            System::neogeo_boot_with(
                board,
                firmware,
                Some(cartridge),
                &CabinetBoot::default(),
                card,
                INSTANCE,
            )
            .unwrap()
        };
        // Card boot inputs never change the machine compatibility identity.
        assert_eq!(
            build(&CardBoot::default()).neogeo_state_identity().0,
            build(&with_card).neogeo_state_identity().0,
            "{board:?}"
        );
        let end = Time {
            domain: board.domain(),
            edge: board.grid().field(),
        };
        let runs = KINDS.map(|kind| {
            let mut system = build(&with_card);
            let mut trace = Inspect::trace(Trace::default(), kind);
            assert_eq!(
                system.run_until(&mut trace, end, &mut system.slot()),
                RunOutcome::Reached(end)
            );
            assert!(system.neogeo_card().inserted());
            assert!(system.neogeo_card().write_protected());
            assert_eq!(system.neogeo_card_bytes()[0], 0x42);
            assert_eq!(system.neogeo_card_bytes()[0x7ff], 0x99);
            let mut scratch = system.state_scratch();
            let (size, _) = system.neogeo_file_requirements(&mut scratch).unwrap();
            let mut file = vec![0; size];
            let len = system.save_neogeo_file(&mut file, &mut scratch).unwrap();
            (trace.obs.digest, xxh64(0, &file[..len]))
        });
        assert_eq!(runs[0], runs[1], "{board:?}");
        assert_eq!(runs[1], runs[2], "{board:?}");

        // A File saved with a card restores into a machine booted without one.
        let mut saved = build(&with_card);
        let mut scratch = saved.state_scratch();
        assert_eq!(
            saved.run_until(&mut Play, end, &mut saved.slot()),
            RunOutcome::Reached(end)
        );
        let (size, _) = saved.neogeo_file_requirements(&mut scratch).unwrap();
        let mut file = vec![0; size];
        let len = saved.save_neogeo_file(&mut file, &mut scratch).unwrap();
        let mut empty = build(&CardBoot::default());
        assert!(!empty.neogeo_card().inserted());
        empty
            .load_neogeo_file(
                &file[..len],
                &mut scratch,
                &mut top_state::file::Directory::new(64),
            )
            .unwrap();
        assert_eq!(empty.neogeo_card(), saved.neogeo_card(), "{board:?}");
        assert_eq!(
            empty.neogeo_card_bytes(),
            saved.neogeo_card_bytes(),
            "{board:?}"
        );
    }
}

#[test]
fn game_boy_cartridge_chunk_layout() {
    use top_core::gb::{
        GbBoardState, GbCart, GbCartScalars, GbDmaState, GbJoypadState, GbMixer, GbPpu,
        GbSerialState, GbTimerState, sgb::SgbCoreDevice, sgb::SgbScalars,
    };
    use top_gb_apu::Apu;
    use top_sm83::{Sm83, Snapshot};
    use top_state::{Stateful, file::layout};

    assert_eq!(GbCart::CHUNK, *b"GBCT");
    assert_eq!(GbCart::VERSION, 2);
    assert_eq!(layout::<GbBoardState>(), 0x5f2f_81da_e2b4_a44c);
    assert_eq!(Sm83::VERSION, 1);
    assert_eq!(layout::<Snapshot>(), 0xcccc_6bc0_c62c_8088);
    assert_eq!(GbPpu::VERSION, 2);
    assert_eq!(layout::<GbPpu>(), 0xfe20_364a_d275_11d5);
    assert_eq!(GbTimerState::VERSION, 1);
    assert_eq!(layout::<GbTimerState>(), 0xf3f0_781b_bd40_5b46);
    assert_eq!(GbJoypadState::VERSION, 1);
    assert_eq!(layout::<GbJoypadState>(), 0x824e_9558_aa06_ac4e);
    assert_eq!(GbSerialState::VERSION, 1);
    assert_eq!(layout::<GbSerialState>(), 0xc234_801d_bf1b_0795);
    assert_eq!(GbDmaState::VERSION, 2);
    assert_eq!(layout::<GbDmaState>(), 0x2d52_5a46_3c93_c5b1);
    assert_eq!(layout::<GbCartScalars>(), 0x4c03_8f7d_fc90_4484);
    assert_eq!(Apu::VERSION, 1);
    assert_eq!(layout::<Apu>(), 0x1346_50d4_fd30_ae88);
    assert_eq!(layout::<GbMixer>(), 0xcc53_72d1_ba2d_aa51);
    assert_eq!(SgbCoreDevice::VERSION, 1);
    assert_eq!(layout::<SgbScalars>(), 0x5350_d8a5_5065_8ae2);
}

#[test]
fn game_boy_pair_chunk_layout() {
    use top_state::file;

    let layouts = top_core::gb::pair::pair_layouts();
    assert_eq!(
        layouts,
        [
            (*b"GBPR", 2, 0x347b_9f11_ba2c_cb15),
            (*b"GBMA", 1, 0x4607_ed55_76a0_af51),
        ]
    );
    for (tag, version, layout) in layouts {
        file::assert_locked_layout(tag, version, layout);
    }
}

#[test]
fn snes_board_identity() {
    use top_core::snes::{
        Board, Machine, Scalars, SnesExt, SnesStateExt, board::PowerOnPolicy, cart::Mapper,
    };
    use top_state::Stateful;

    assert_eq!((Machine::CHUNK, Machine::VERSION), (*b"SNES", 2));
    assert_eq!(top_state::file::layout::<Scalars>(), 0xb2b1_d458_3ab4_7e51);
    assert_eq!(
        top_state::file::layout::<top_w65c816::Cpu>(),
        0xd33f_a0d1_bdce_da8c
    );

    let build = |board| {
        System::snes_boot(
            board,
            Mapper::HiRom,
            vec![0; 0x10000].into_boxed_slice(),
            0,
            PowerOnPolicy::Zeroed,
            INSTANCE,
        )
        .unwrap()
    };
    let ntsc = build(Board::Ntsc3Chip213).snes_state_identity();
    assert_eq!(ntsc.1, 3);
    assert_ne!(
        ntsc.0,
        build(Board::Ntsc3Chip21332040).snes_state_identity().0
    );
    assert_ne!(ntsc.0, build(Board::Pal3Chip213).snes_state_identity().0);
}

#[test]
fn nes_standalone_identity_and_file_round_trip() {
    use top_core::nes::prelude::*;
    use top_core::{
        RunOutcome, Time,
        nes::{
            DatachState, ExpansionAudioRouting, FamilyBasicState, JyCompanyState, NESC_CHUNK,
            NESC_VERSION, NOPL_CHUNK, NOPL_VERSION, NVRC_CHUNK, NVRC_VERSION, Nes, NesCartState,
            NesConfig, NesContinuation, NesHostEvent, NesMachine, PowerOnRamPattern,
            Vrc7AudioState, Ym2413AudioState,
        },
    };
    use top_state::{Stateful, file};

    assert_eq!(Nes::REFERENCE_DOMAIN, top_time::DomainId::Nes);
    assert_eq!((NesMachine::CHUNK, NesMachine::VERSION), (*b"NESB", 7));
    assert_eq!(file::layout::<NesContinuation>(), 0x9509_b36e_be55_8ff5);

    assert_eq!((NESC_CHUNK, NESC_VERSION), (*b"NESC", 13));
    assert_eq!(file::layout::<NesCartState>(), 0x5cd7_4390_2226_0545);

    assert_eq!((NVRC_CHUNK, NVRC_VERSION), (*b"NVRC", 1));
    assert_eq!(file::layout::<Vrc7AudioState>(), 0x123f_086e_6048_b62c);

    let datach_layout = file::layout::<DatachState>();
    assert_eq!(datach_layout, 0x2933_27ad_34ae_c3d7);
    file::assert_locked_layout(*b"NDAT", 1, datach_layout);

    let jy_layout = file::layout::<JyCompanyState>();
    assert_eq!(jy_layout, 0xe91e_c04b_b1f6_9a52);
    file::assert_locked_layout(*b"NJYC", 1, jy_layout);

    assert_eq!((NOPL_CHUNK, NOPL_VERSION), (*b"NOPL", 1));
    let ym2413_layout = file::layout::<Ym2413AudioState>();
    assert_eq!(ym2413_layout, 0x496c_74bf_c2bc_5c89);
    file::assert_locked_layout(*b"NOPL", 1, ym2413_layout);

    let family_basic_layout = file::layout::<FamilyBasicState>();
    assert_eq!(family_basic_layout, 0x8caa_a594_3ec4_246e);
    file::assert_locked_layout(*b"NESK", 1, family_basic_layout);

    let mut rom = vec![0xea; 16 + 0x4000];
    rom[..16].fill(0);
    rom[..4].copy_from_slice(b"NES\x1a");
    rom[4] = 1;
    rom[16..19].copy_from_slice(&[0x4c, 0x00, 0xc0]);
    rom[16 + 0x3ffc..16 + 0x3ffe].copy_from_slice(&[0x00, 0xc0]);
    let boot = |config| System::<Nes>::nes_power_on(config, &rom, INSTANCE).unwrap();

    let stock = NesConfig::ntsc();
    let modded = stock.with_expansion_routing(ExpansionAudioRouting::Nes001ExpAudioMod);
    let mut base = boot(modded);
    let identity = base.nes_state_identity();
    assert_ne!(identity, boot(stock).nes_state_identity());
    assert_eq!(identity.1, 20);
    let mut seeded = modded;
    seeded.ram_pattern = PowerOnRamPattern::DeterministicPattern(0x1234_5678_89ab_cdef);
    assert_ne!(identity, boot(seeded).nes_state_identity());

    base.nes_set_expansion_sample(7_500);
    let cut = Time::nes(1234);
    base.nes_push_event(
        Time::nes(1400),
        NesHostEvent::Pad {
            port: 1,
            buttons: 0x81,
        },
    )
    .unwrap();
    assert_eq!(
        base.nes_run_until_video(&mut top_core::Play, cut, &mut ()),
        RunOutcome::Reached(cut)
    );
    let mut tools = base.nes_file_tools().unwrap();
    let mut bytes = vec![0; tools.bound];
    let len = base.nes_save_file(&mut bytes, &mut tools).unwrap();
    let bus_frame = bytes[..len]
        .windows(19)
        .find(|header| header.starts_with(b"NESB\x00\x00\x00\x00\x01"))
        .unwrap();
    assert_eq!(bus_frame[9..11], NesMachine::VERSION.to_be_bytes());
    assert_eq!(bus_frame[11..19], 0xd652_8b32_b6bb_bd9eu64.to_be_bytes());
    let cart_frame = bytes[..len]
        .windows(19)
        .find(|header| header.starts_with(b"NESC\x03\x00\x00\x00\x01"))
        .unwrap();
    assert_eq!(cart_frame[9..11], NESC_VERSION.to_be_bytes());
    assert_eq!(
        cart_frame[11..19],
        file::layout::<NesCartState>().to_be_bytes()
    );

    let mut restored = boot(modded);
    restored.nes_load_file(&bytes[..len], &mut tools).unwrap();
    assert_eq!(restored.cut(), cut);
    assert_eq!(restored.nes_expansion_sample(), 7_500);
    let (mut scratch, mut cache) = restored.hash_tools();
    assert_eq!(
        restored.state_hash(&mut scratch, &mut cache).unwrap(),
        base.state_hash(&mut scratch, &mut cache).unwrap()
    );

    for mut other in [boot(stock), boot(NesConfig::pal())] {
        let mut other_tools = other.nes_file_tools().unwrap();
        assert_ne!(identity, other.nes_state_identity());
        assert!(
            other
                .nes_load_file(&bytes[..len], &mut other_tools)
                .is_err()
        );
        assert_eq!(other.cut(), Time::nes(0));
    }
}

#[test]
fn nes_mapper_148_standalone_identity_and_file_round_trip() {
    use top_core::nes::{Nes, NesConfig, NesMemory, prelude::*};

    // Legacy iNES, 32 KiB PRG and 16 KiB CHR with vertical mirroring.
    let mut rom = vec![0; 16 + 0x8000 + 0x4000];
    rom[..8].copy_from_slice(b"NES\x1a\x02\x02\x41\x90");
    rom[16..24].copy_from_slice(&[
        0xa9, 0x0f, // LDA #$0F
        0x8d, 0x00, 0x90, // STA $9000
        0x4c, 0x05, 0x80, // JMP $8005
    ]);
    rom[16 + 0x1000] = 0xff;
    rom[16 + 0x7ffd] = 0x80;
    rom[16 + 0x8000 + 0x2000] = 0x5a;
    let boot = |image: &[u8]| {
        System::<Nes>::nes_power_on_ines(NesConfig::ntsc(), image, INSTANCE).unwrap()
    };
    let mut source = boot(&rom);
    let identity = source.nes_state_identity();
    assert_eq!(identity.1, 20);
    assert_eq!(source.nes_debug_view().peek(NesMemory::PpuBus, 0), Some(0));
    let cut = Time::nes(1234);
    assert_eq!(
        source.nes_run_until_video(&mut Play, cut, &mut ()),
        RunOutcome::Reached(cut)
    );
    assert_eq!(
        source.nes_debug_view().peek(NesMemory::PpuBus, 0),
        Some(0x5a)
    );
    assert_eq!(source.nes_state_identity(), identity);

    let mut tools = source.nes_file_tools().unwrap();
    let mut bytes = vec![0; tools.bound];
    let len = source.nes_save_file(&mut bytes, &mut tools).unwrap();
    bytes.truncate(len);
    assert!(file_chunks(&bytes).contains(&(*b"NESC", 13, 0x5cd7_4390_2226_0545)));
    let mut restored = boot(&rom);
    restored.nes_load_file(&bytes, &mut tools).unwrap();
    assert_eq!(restored.cut(), cut);
    assert_eq!(
        restored.nes_debug_view().peek(NesMemory::PpuBus, 0),
        Some(0x5a)
    );

    // Same payload, different solder pads or mapper 79's low-address latch.
    for (flags6, flags7) in [(0x40, 0x90), (0xf1, 0x40)] {
        rom[6] = flags6;
        rom[7] = flags7;
        let mut other = boot(&rom);
        assert_ne!(other.nes_state_identity().0, identity.0);
        let mut other_tools = other.nes_file_tools().unwrap();
        assert!(other.nes_load_file(&bytes, &mut other_tools).is_err());
        assert_eq!(other.cut(), Time::nes(0));
    }
}

#[test]
fn nes_mapper_547_standalone_identity_and_file_round_trip() {
    use top_core::nes::{Nes, NesConfig, NesMemory, prelude::*};

    let mut image = vec![0; 16 + 768 * 1024];
    image[..12].copy_from_slice(b"NES\x1a\x28\x10\x32\x28\x02\x00\x77\x07");
    let last = 16 + 79 * 8192;
    image[last..last + 18].copy_from_slice(&[
        0xa9, 0x40, 0x8d, 0x00, 0xd2, // Select cartridge PRG at $8000.
        0xa9, 0x09, 0x8d, 0x00, 0xd0, // High adapter RAM at $6000.
        0xa9, 0x73, 0x8d, 0x00, 0x60, // Write a marker to volatile RAM.
        0x4c, 0x0f, 0xe0, // JMP $E00F.
    ]);
    image[last + 0x1ffd] = 0xe0;
    image[16 + 128 * 1024] = 0xad;
    let boot =
        |rom: &[u8]| System::<Nes>::nes_power_on_ines(NesConfig::ntsc(), rom, INSTANCE).unwrap();
    let mut source = boot(&image);
    let identity = source.nes_state_identity();
    assert_eq!(identity.1, 20);
    let cut = Time::nes(1234);
    assert_eq!(
        source.nes_run_until_video(&mut Play, cut, &mut ()),
        RunOutcome::Reached(cut)
    );
    assert_eq!(source.nes_state_identity(), identity);
    let mut tools = source.nes_file_tools().unwrap();
    let mut bytes = vec![0; tools.size_bound()];
    let len = source.nes_save_file(&mut bytes, &mut tools).unwrap();
    bytes.truncate(len);
    assert!(file_chunks(&bytes).contains(&(*b"NESC", 13, 0x5cd7_4390_2226_0545)));
    let mut restored = boot(&image);
    restored.nes_load_file(&bytes, &mut tools).unwrap();
    assert_eq!(restored.cut(), cut);
    assert_eq!(
        restored.nes_debug_view().peek(NesMemory::CpuBus, 0x8000),
        Some(0xad)
    );
    assert_eq!(
        restored.nes_debug_view().peek(NesMemory::CpuBus, 0x6000),
        Some(0x73)
    );
    assert_eq!(restored.nes_battery_ram().unwrap()[0], 0);

    // Every ROM chip participates in identity, including the adapter font.
    for offset in [0, 128 * 1024, 640 * 1024] {
        image[16 + offset] ^= 1;
        let mut other = boot(&image);
        assert_ne!(other.nes_state_identity().0, identity.0);
        let mut other_tools = other.nes_file_tools().unwrap();
        assert!(other.nes_load_file(&bytes, &mut other_tools).is_err());
        assert_eq!(other.cut(), Time::nes(0));
        image[16 + offset] ^= 1;
    }
}

#[test]
fn nes_jy_company_standalone_identity_and_file_round_trip() {
    use top_core::nes::{JyCompanyState, Nes, NesConfig, NesMemory, prelude::*};

    for mapper in [90u16, 209, 211] {
        // 32 KiB PRG (2 x 16 KiB), 8 KiB CHR (1 x 8 KiB).
        let mut rom = vec![0; 16 + 0x8000 + 0x2000];
        rom[..4].copy_from_slice(b"NES\x1a");
        rom[4] = 2;
        rom[5] = 1;
        let [lo, hi] = mapper.to_le_bytes();
        rom[6] = lo << 4;
        rom[7] = (lo & 0xf0) | 0x08;
        rom[8] = hi;
        // Write multiplier factors ($5800 = 6, $5801 = 7) and scratch ($5803 = $5A), then loop.
        rom[16..16 + 19].copy_from_slice(&[
            0xa9, 0x06, 0x8d, 0x00, 0x58, // LDA #$06; STA $5800
            0xa9, 0x07, 0x8d, 0x01, 0x58, // LDA #$07; STA $5801
            0xa9, 0x5a, 0x8d, 0x03, 0x58, // LDA #$5A; STA $5803
            0x4c, 0x0f, 0x80, // JMP $800F
            0xea,
        ]);
        // Reset vector at $FFFC -> $8000 (cold Mode 0 maps last 32 KiB at $8000-$FFFF).
        rom[16 + 0x7ffc..16 + 0x7ffe].copy_from_slice(&[0x00, 0x80]);

        let boot = |image: &[u8]| {
            System::<Nes>::nes_power_on_ines(NesConfig::ntsc(), image, INSTANCE).unwrap()
        };
        let mut source = boot(&rom);
        let identity = source.nes_state_identity();
        assert_eq!(identity.1, 20);
        let cut = Time::nes(1234);
        assert_eq!(
            source.nes_run_until_video(&mut Play, cut, &mut ()),
            RunOutcome::Reached(cut)
        );
        assert_eq!(source.nes_state_identity(), identity);

        let mut tools = source.nes_file_tools().unwrap();
        let mut bytes = vec![0; tools.size_bound()];
        let len = source.nes_save_file(&mut bytes, &mut tools).unwrap();
        bytes.truncate(len);
        let chunks = file_chunks(&bytes);
        assert!(chunks.contains(&(*b"NESC", 13, 0x5cd7_4390_2226_0545)));
        assert!(chunks.contains(&(*b"NJYC", 1, top_state::file::layout::<JyCompanyState>())));

        let mut restored = boot(&rom);
        restored.nes_load_file(&bytes, &mut tools).unwrap();
        assert_eq!(restored.cut(), cut);
        assert_eq!(
            restored.nes_debug_view().peek(NesMemory::CpuBus, 0x5800),
            Some(42)
        );
        assert_eq!(
            restored.nes_debug_view().peek(NesMemory::CpuBus, 0x5803),
            Some(0x5a)
        );
    }
}

#[test]
fn nes_noraebang_515_standalone_identity_and_file_round_trip() {
    use top_core::nes::{
        NOPL_CHUNK, NOPL_VERSION, Nes, NesConfig, NesConsoleProfile, NesMemory, Ym2413AudioState,
        prelude::*,
    };

    // 1024 KiB PRG (64 x 16 KiB internal banks), 8 KiB CHR-RAM, vertical mirroring.
    let mut rom = vec![0u8; 16 + 64 * 0x4000];
    rom[..4].copy_from_slice(b"NES\x1a");
    rom[4] = 64;
    rom[5] = 0;
    let [lo, hi] = 515u16.to_le_bytes();
    rom[6] = (lo << 4) | 1;
    rom[7] = (lo & 0xf0) | 0x08;
    rom[8] = hi;
    rom[11] = 7;
    // Tag internal bank 3 byte $8000 with $42.
    rom[16 + 3 * 0x4000] = 0x42;
    // Fixed last bank ($C000): select internal bank 3 ($83 -> $8000), write YM2413 $30/$10/$20, loop.
    let last = 16 + 63 * 0x4000;
    let code: &[u8] = &[
        0xa9, 0x83, 0x8d, 0x00, 0x80, // LDA #$83; STA $8000
        0xa9, 0x30, 0x8d, 0x00, 0x60, // LDA #$30; STA $6000
        0xea, 0xea, 0xea, 0xea, // wait
        0xa9, 0x30, 0x8d, 0x01, 0x60, // LDA #$30; STA $6001
        0x4c, 0x13, 0xc0, // JMP $C013
    ];
    rom[last..last + code.len()].copy_from_slice(code);
    rom[last + 0x3ffc..last + 0x3ffe].copy_from_slice(&[0x00, 0xc0]);

    let cfg = NesConfig::new(NesConsoleProfile::FamicomRf);
    let boot = |image: &[u8]| System::<Nes>::nes_power_on_ines(cfg, image, INSTANCE).unwrap();
    let mut source = boot(&rom);
    let identity = source.nes_state_identity();
    assert_eq!(identity.1, 20);
    let cut = Time::nes(4_000);
    assert_eq!(
        source.nes_run_until_video(&mut Play, cut, &mut ()),
        RunOutcome::Reached(cut)
    );
    assert_eq!(source.nes_state_identity(), identity);

    let mut tools = source.nes_file_tools().unwrap();
    let mut bytes = vec![0u8; tools.size_bound()];
    let len = source.nes_save_file(&mut bytes, &mut tools).unwrap();
    bytes.truncate(len);
    let chunks = file_chunks(&bytes);
    assert!(chunks.contains(&(*b"NESC", 13, 0x5cd7_4390_2226_0545)));
    assert!(chunks.contains(&(
        NOPL_CHUNK,
        NOPL_VERSION,
        top_state::file::layout::<Ym2413AudioState>()
    )));

    let mut restored = boot(&rom);
    restored.nes_load_file(&bytes, &mut tools).unwrap();
    assert_eq!(restored.cut(), cut);
    assert_eq!(
        restored.nes_debug_view().peek(NesMemory::CpuBus, 0x8000),
        Some(0x42)
    );
}

#[test]
fn nes_3d_block_355_standalone_identity_and_file_round_trip() {
    use top_core::nes::{
        NPIC_CHUNK, NPIC_VERSION, Nes, NesConfig, NesConsoleProfile, ThreeDBlockState, prelude::*,
    };

    assert_eq!((NPIC_CHUNK, NPIC_VERSION), (*b"NPIC", 1));
    let pic_layout = top_state::file::layout::<ThreeDBlockState>();
    assert_eq!(pic_layout, 0x5c30_8237_a140_3ac7);
    top_state::file::assert_locked_layout(*b"NPIC", 1, pic_layout);

    // 32 KiB PRG-ROM of NOPs, 8 KiB CHR-RAM and an erased 1 KiB microcontroller program.
    let mut rom = vec![0xea_u8; 16 + 0x8000];
    rom[..16].copy_from_slice(&[
        b'N', b'E', b'S', 0x1a, 2, 0, 0x31, 0x68, 1, 0, 0, 7, 0, 0, 1, 1,
    ]);
    rom[16 + 0x7ffc..16 + 0x7ffe].copy_from_slice(&[0x00, 0x80]);
    rom.resize(rom.len() + 1024, 0xff);

    let cfg = NesConfig::new(NesConsoleProfile::FamicomRf);
    let boot = |image: &[u8]| System::<Nes>::nes_power_on_ines(cfg, image, INSTANCE).unwrap();
    let mut source = boot(&rom);
    let cut = Time::nes(4_000);
    assert_eq!(
        source.nes_run_until_video(&mut Play, cut, &mut ()),
        RunOutcome::Reached(cut)
    );
    let mut tools = source.nes_file_tools().unwrap();
    let mut bytes = vec![0u8; tools.size_bound()];
    let len = source.nes_save_file(&mut bytes, &mut tools).unwrap();
    bytes.truncate(len);
    let chunks = file_chunks(&bytes);
    assert!(chunks.contains(&(*b"NESC", 13, 0x5cd7_4390_2226_0545)));
    assert!(chunks.contains(&(NPIC_CHUNK, NPIC_VERSION, pic_layout)));

    let mut restored = boot(&rom);
    restored.nes_load_file(&bytes, &mut tools).unwrap();
    assert_eq!(restored.cut(), cut);
}

fn file_chunks(bytes: &[u8]) -> Vec<([u8; 4], u16, u64)> {
    // Skip the 22-byte TOPS envelope (MAGIC:4, FORMAT:2, epoch:4, schema:8, reserved:4).
    let mut rest = &bytes[22..];
    let mut chunks = Vec::new();
    while rest.len() >= 23 {
        let tag: [u8; 4] = rest[..4].try_into().unwrap();
        let version = u16::from_be_bytes(rest[9..11].try_into().unwrap());
        let layout = u64::from_be_bytes(rest[11..19].try_into().unwrap());
        let payload_len = usize::try_from(u32::from_be_bytes(rest[19..23].try_into().unwrap()))
            .expect("chunk payload fits in usize");
        chunks.push((tag, version, layout));
        rest = &rest[23 + payload_len + 8..];
    }
    chunks
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The shared fixture witnesses both standalone and linked File layouts"
)]
fn lynx_standalone_and_link_identity() {
    use top_6502::Snapshot as Cpu65scSnapshot;
    use top_core::lynx::{
        Lynx, LynxBoot, LynxConfig, LynxExt, LynxModel, LynxStateExt, Machine as LynxMachine,
        link::{LynxLink, LynxLinkMachine},
    };
    use top_mikey::{
        AUDIO_CHUNK, AUDIO_VERSION, Audio, CHUNK as MIKEY_CHUNK, LCD_CHUNK, LCD_VERSION, Lcd,
        MikeyState, UART_CHUNK, UART_VERSION, Uart, VERSION as MIKEY_VERSION,
    };
    use top_state::{Stateful, file};
    use top_suzy::{CHUNK as SUZY_CHUNK, Suzy, VERSION as SUZY_VERSION};

    assert_eq!(Lynx::REFERENCE_DOMAIN, top_time::DomainId::Lynx);
    assert_eq!(LynxLink::REFERENCE_DOMAIN, top_time::DomainId::Lynx);
    assert_eq!((LynxMachine::CHUNK, LynxMachine::VERSION), (*b"LXBD", 1));
    assert_eq!(
        (LynxLinkMachine::CHUNK, LynxLinkMachine::VERSION),
        (*b"LXLK", 1)
    );

    let lynx_tables = KINDS.map(|kind| Lynx::table(kind).fingerprint());
    let link_tables = KINDS.map(|kind| LynxLink::table(kind).fingerprint());
    assert_eq!(
        lynx_tables,
        [
            0xa36e_281b_0925_eccd,
            0xa36e_281b_0925_eccd,
            0xb5cd_906f_750e_eaeb,
        ]
    );
    assert_eq!(link_tables, [0xea8c_ac3a_54e1_cb71; 3]);

    let public_chunks = [
        (*b"65SC", 1u16, file::layout::<Cpu65scSnapshot>()),
        (MIKEY_CHUNK, MIKEY_VERSION, file::layout::<MikeyState>()),
        (SUZY_CHUNK, SUZY_VERSION, file::layout::<Suzy>()),
        (LCD_CHUNK, LCD_VERSION, file::layout::<Lcd>()),
        (AUDIO_CHUNK, AUDIO_VERSION, file::layout::<Audio>()),
        (UART_CHUNK, UART_VERSION, file::layout::<Uart>()),
    ];
    assert_eq!(
        public_chunks,
        [
            (*b"65SC", 1, 0x0d08_9419_8535_c90f),
            (*b"MIKY", 1, 0xc694_ead5_83ab_8143),
            (*b"SUZY", 2, 0xf859_95d8_9179_c05e),
            (*b"LXLC", 1, 0x0a12_0fca_eccb_5218),
            (*b"LXAU", 1, 0x3b36_8837_cb4d_e2ef),
            (*b"LXUA", 1, 0x74b3_1c84_6cf6_81bb),
        ]
    );

    let expected_seat_chunks = [
        (*b"LXBD", 1u16, 0x8ad4_8cca_b386_5aed_u64),
        (*b"65SC", 1, 0x0d08_9419_8535_c90f),
        (*b"MIKY", 1, 0xc694_ead5_83ab_8143),
        (*b"SUZY", 2, 0xf859_95d8_9179_c05e),
        (*b"LXCT", 2, 0x5b33_b552_49a4_d36a),
        (*b"LXLC", 1, 0x0a12_0fca_eccb_5218),
        (*b"LXAU", 1, 0x3b36_8837_cb4d_e2ef),
        (*b"LMXR", 1, 0x664a_11ef_2e87_c83f),
        (*b"LXUA", 1, 0x74b3_1c84_6cf6_81bb),
    ];

    // Synthetic BLL fixture round-trip and identity checks.
    let bll_payload = [0xa9, 0x42, 0x85, 0x80, 0x80, 0xfe];
    let mut bll = vec![0x80, 0x08, 0x04, 0x00, 0x00, 16, b'B', b'S', b'9', b'3'];
    bll.extend_from_slice(&bll_payload);
    let mut bll_sys =
        System::<Lynx>::lynx_power_on_bll(LynxConfig::default(), &bll, INSTANCE).unwrap();
    let bll_cut = Time::lynx(120);
    assert_eq!(
        bll_sys.run_until(&mut Play, bll_cut, &mut bll_sys.slot()),
        RunOutcome::Reached(bll_cut)
    );
    let mut bll_tools = bll_sys.lynx_file_tools().unwrap();
    let mut bll_buf = vec![0u8; bll_tools.bound];
    let bll_len = bll_sys
        .lynx_save_file(&mut bll_buf, &mut bll_tools)
        .unwrap();
    let bll_chunks = file_chunks(&bll_buf[..bll_len]);
    for expected in expected_seat_chunks {
        assert!(
            bll_chunks.contains(&expected),
            "missing BLL chunk {expected:?} in {bll_chunks:?}"
        );
    }
    let mut bll_restored =
        System::<Lynx>::lynx_power_on_bll(LynxConfig::default(), &bll, INSTANCE).unwrap();
    bll_restored
        .lynx_load_file(&bll_buf[..bll_len], &mut bll_tools)
        .unwrap();
    let (mut scratch, mut cache) = bll_restored.hash_tools();
    assert_eq!(
        bll_restored.state_hash(&mut scratch, &mut cache).unwrap(),
        bll_sys.state_hash(&mut scratch, &mut cache).unwrap()
    );
    assert_ne!(
        bll_sys.lynx_replay_fingerprint(),
        System::<Lynx>::lynx_power_on_bll(
            LynxConfig {
                model: LynxModel::LynxI,
                ..LynxConfig::default()
            },
            &bll,
            INSTANCE,
        )
        .unwrap()
        .lynx_replay_fingerprint()
    );
    let mut other_seed = System::<Lynx>::lynx_power_on_bll(
        LynxConfig {
            seed: 42,
            ..LynxConfig::default()
        },
        &bll,
        INSTANCE,
    )
    .unwrap();
    let mut other_tools = other_seed.lynx_file_tools().unwrap();
    assert!(
        other_seed
            .lynx_load_file(&bll_buf[..bll_len], &mut other_tools)
            .is_err()
    );

    // Synthetic stock-boot cartridge fixture round-trip and identity checks.
    let mut bios = [0xea; 512];
    bios[..2].copy_from_slice(&[0x80, 0xfe]);
    bios[0x1fc..0x1fe].copy_from_slice(&0xfe00_u16.to_le_bytes());
    let cart = vec![0xa5; 65_536];
    let mut stock = System::<Lynx>::lynx_power_on(
        LynxConfig::default(),
        LynxBoot::synthetic(bios),
        &cart,
        INSTANCE,
    )
    .unwrap();
    let stock_cut = Time::lynx(160);
    assert_eq!(
        stock.run_until(&mut Play, stock_cut, &mut stock.slot()),
        RunOutcome::Reached(stock_cut)
    );
    let mut stock_tools = stock.lynx_file_tools().unwrap();
    let mut stock_buf = vec![0u8; stock_tools.bound];
    let stock_len = stock
        .lynx_save_file(&mut stock_buf, &mut stock_tools)
        .unwrap();
    let stock_chunks = file_chunks(&stock_buf[..stock_len]);
    for expected in expected_seat_chunks {
        assert!(
            stock_chunks.contains(&expected),
            "missing stock chunk {expected:?} in {stock_chunks:?}"
        );
    }
    let mut stock_restored = System::<Lynx>::lynx_power_on(
        LynxConfig::default(),
        LynxBoot::synthetic(bios),
        &cart,
        INSTANCE,
    )
    .unwrap();
    stock_restored
        .lynx_load_file(&stock_buf[..stock_len], &mut stock_tools)
        .unwrap();
    let (mut s_scratch, mut s_cache) = stock_restored.hash_tools();
    assert_eq!(
        stock_restored
            .state_hash(&mut s_scratch, &mut s_cache)
            .unwrap(),
        stock.state_hash(&mut s_scratch, &mut s_cache).unwrap()
    );
    let mut lynx_i = System::<Lynx>::lynx_power_on(
        LynxConfig {
            model: LynxModel::LynxI,
            ..LynxConfig::default()
        },
        LynxBoot::synthetic(bios),
        &cart,
        INSTANCE,
    )
    .unwrap();
    let mut lynx_i_tools = lynx_i.lynx_file_tools().unwrap();
    assert!(
        lynx_i
            .lynx_load_file(&stock_buf[..stock_len], &mut lynx_i_tools)
            .is_err()
    );

    // 2-seat ComLynx link File round-trip and LXLK v1 layout check.
    let make_link = || {
        let a = System::<Lynx>::lynx_power_on_bll(LynxConfig::default(), &bll, INSTANCE).unwrap();
        let b = System::<Lynx>::lynx_power_on_bll(LynxConfig::default(), &bll, INSTANCE).unwrap();
        System::<LynxLink>::lynx_link_from_seats([a, b], INSTANCE).unwrap()
    };
    let mut link = make_link();
    let link_cut = Time::lynx(120);
    assert_eq!(
        link.run_until(&mut Play, link_cut, &mut link.slot()),
        RunOutcome::Reached(link_cut)
    );
    let mut link_tools = link.lynx_link_file_tools().unwrap();
    let mut link_buf = vec![0u8; link_tools.bound];
    let link_len = link
        .lynx_link_save_file(&mut link_buf, &mut link_tools)
        .unwrap();
    let link_chunks = file_chunks(&link_buf[..link_len]);
    assert!(
        link_chunks.contains(&(*b"LXLK", 1, 0x51b8_d868_f433_1d52)),
        "missing LXLK v1 in {link_chunks:?}"
    );
    for expected in expected_seat_chunks {
        assert!(
            link_chunks.contains(&expected),
            "missing link seat chunk {expected:?} in {link_chunks:?}"
        );
    }
    let mut link_restored = make_link();
    link_restored
        .lynx_link_load_file(&link_buf[..link_len], &mut link_tools)
        .unwrap();
    let (mut l_scratch, mut l_cache) = link_restored.hash_tools();
    assert_eq!(
        link_restored
            .state_hash(&mut l_scratch, &mut l_cache)
            .unwrap(),
        link.state_hash(&mut l_scratch, &mut l_cache).unwrap()
    );
}

#[test]
fn tms34010_standalone_cpu_identity() {
    assert_eq!(locked_layout(*b"T340", 1), Some(0x7608_e6cc_8fa6_8800));
}

#[test]
fn arm920t_standalone_cpu_identity() {
    use top_arm::{Arm920T, ArmCore};
    use top_state::{Stateful, file};

    type Core = ArmCore<Arm920T>;
    let layout = file::layout::<<Core as Stateful>::Scalars>();
    assert_eq!(
        (Core::CHUNK, Core::VERSION, layout),
        (*b"A920", 2, 0x0df7_b02e_2dba_030a),
    );
    file::assert_locked_layout(Core::CHUNK, Core::VERSION, layout);
}

#[test]
fn armv6_standalone_cpu_identity() {
    use top_arm::{ArmCore, V6, v6::V6State};
    use top_state::{Stateful, file};

    type Core = ArmCore<V6>;
    let layout = file::layout::<V6State>();
    assert_eq!(
        (Core::CHUNK, Core::VERSION, layout),
        (*b"ARV6", 2, 0xc273_6145_5708_76fe),
    );
    file::assert_locked_layout(Core::CHUNK, Core::VERSION, layout);
}

#[test]
fn gba_arm7_cpu_identity() {
    use top_arm::gba::{GbaCpu, GbaState};
    use top_state::{Stateful, file};

    assert_eq!(
        (GbaCpu::CHUNK, GbaCpu::VERSION, file::layout::<GbaState>()),
        (*b"ARM7", 2, 0xac84_b58e_73f0_190d),
    );
}

#[test]
fn pokey_identity() {
    use top_pokey::{Pokey, PokeyState};
    use top_state::{Stateful, file};
    assert_eq!((Pokey::CHUNK, Pokey::VERSION), (*b"POKY", 1));
    let layout = file::layout::<PokeyState>();
    assert_eq!(layout, 0xa94e_d650_8a1a_27b8);
    file::assert_locked_layout(Pokey::CHUNK, Pokey::VERSION, layout);
}

#[test]
fn gba_video_pipeline_identity() {
    use top_agb_ppu::{AgbPpu, AgbPpuState};
    use top_state::{Stateful, file};

    assert_eq!((AgbPpu::CHUNK, AgbPpu::VERSION), (*b"GBAV", 2));
    file::assert_locked_layout(AgbPpu::CHUNK, 1, 0x3cd9_b053_d2ac_6b84);
    let layout = file::layout::<AgbPpuState>();
    assert_eq!(layout, 0x53ac_056f_a58a_ca2f);
    file::assert_locked_layout(AgbPpu::CHUNK, AgbPpu::VERSION, layout);
}

#[test]
fn gba_sensor_identity() {
    use top_core::gba::gba_sensor_layout;
    use top_state::file;

    let (tag, version, layout) = gba_sensor_layout();
    assert_eq!((tag, version), (*b"GBAN", 1));
    assert_eq!(layout, 0xef38_bd3c_896a_53ae);
    file::assert_locked_layout(tag, version, layout);
}

#[test]
fn gba_shared_tags_are_append_only() {
    use top_core::{
        av::SourceId,
        gba::{GBA_AUDIO_SOURCE, GBA_VIDEO_SOURCE, GbaCut},
    };
    use top_time::{DomainId, Time};

    assert_eq!(Time::from(GbaCut::new(0)).domain, DomainId::Gba);
    assert_eq!(DomainId::Gba as u8, 14);
    assert_eq!(GBA_VIDEO_SOURCE, SourceId::GbaLcd);
    assert_eq!(GBA_VIDEO_SOURCE as u8, 18);
    assert_eq!(GBA_AUDIO_SOURCE, SourceId::GbaSound);
    assert_eq!(GBA_AUDIO_SOURCE as u8, 19);
}

#[test]
fn gba_video_pak_identity() {
    use top_core::gba::gba_video_pak_layout;
    use top_state::file;

    let (tag, version, layout) = gba_video_pak_layout();
    assert_eq!((tag, version), (*b"GBAX", 1));
    assert_eq!(layout, 0x9116_bfab_9a1c_f8ef);
    file::assert_locked_layout(tag, version, layout);
}

#[test]
fn gba_log_ports_identity() {
    let (tag, version, layout) = top_core::gba::gba_log_ports_layout();
    assert_eq!((tag, version), (*b"GBAL", 1));
    assert_eq!(layout, 0x8ce0_c334_04ef_07c3);
    top_state::file::assert_locked_layout(tag, version, layout);
}

#[test]
fn gba_ereader_identity() {
    let (tag, version, layout) = top_core::gba::gba_ereader_layout();
    assert_eq!((tag, version), (*b"GBAE", 1));
    assert_eq!(layout, 0x572e_d697_21c3_9bd0);
    top_state::file::assert_locked_layout(tag, version, layout);
}

#[test]
fn gba_multiboot_identity() {
    use top_core::gba::gba_multiboot_layout;
    use top_state::file;

    let (tag, version, layout) = gba_multiboot_layout();
    assert_eq!((tag, version), (*b"GBAM", 1));
    assert_eq!(layout, 0x92ee_1bb5_3c53_5c9e);
    file::assert_locked_layout(tag, version, layout);
}

#[test]
fn gba_rtc_identity() {
    use top_core::gba::gba_rtc_layout;
    use top_state::file;

    let (tag, version, layout) = gba_rtc_layout();
    assert_eq!((tag, version), (*b"GBAK", 1));
    assert_eq!(layout, 0x3239_3e07_05a6_4400);
    file::assert_locked_layout(tag, version, layout);
}

#[test]
fn gba_standalone_board_identity() {
    use top_core::gba::{GBA_BEHAVIOR_EPOCH, GBA_MACHINE_TAG, gba_file_layouts};
    use top_state::file;

    assert_eq!((GBA_MACHINE_TAG, GBA_BEHAVIOR_EPOCH), (*b"GBA1", 8));
    let layouts = gba_file_layouts();
    assert_eq!(
        layouts[1..]
            .iter()
            .map(|(tag, version, _)| (*tag, *version))
            .collect::<Vec<_>>(),
        [
            (*b"GBAB", 6),
            (*b"GBAD", 1),
            (*b"GBAT", 1),
            (*b"GBAV", 2),
            (*b"GBAS", 1),
            (*b"AGBP", 1),
            (*b"GBAC", 2),
            (*b"GBAF", 1),
            (*b"GBAI", 2),
            (*b"GBAR", 2)
        ]
    );
    for (tag, version, layout) in layouts {
        file::assert_locked_layout(tag, version, layout);
    }
}

#[test]
fn gba_link_identity() {
    let (tag, version, digest) = top_core::gba::link::gba_link_layout();
    assert_eq!((tag, version), (*b"GBLK", 1));
    top_state::file::assert_locked_layout(tag, version, digest);
}

#[test]
fn gba_wireless_identity() {
    let (tag, version, digest) = top_core::gba::link::gba_wireless_layout();
    assert_eq!((tag, version), (*b"GRFU", 1));
    top_state::file::assert_locked_layout(tag, version, digest);
}

#[test]
fn king_chip_chunk_identity() {
    use top_huc6272::{CHUNK, KRAM_ID, KingState, SCHEMA, VERSION};
    use top_state::file;

    let digest = file::layout::<KingState>();
    assert_eq!(
        (CHUNK, VERSION, digest),
        (*b"KING", 2, 0x6539_f832_bd5b_8a43)
    );
    assert_eq!((SCHEMA.tag, SCHEMA.version), (CHUNK, VERSION));
    assert_eq!((KRAM_ID.path, KRAM_ID.key), (CHUNK, 1));
    file::assert_locked_layout(CHUNK, VERSION, digest);
}

#[test]
fn atari_5200_baseline_registration() {
    use top_core::a5200;

    assert_eq!(a5200::MACHINE_TAG, *b"A520");
    assert_eq!(a5200::BEHAVIOUR_EPOCH, 3);
    assert_eq!(a5200::TIE_REVISION, 1);
    assert_eq!(a5200::POSITIONAL_REVISION, 3);
    assert_eq!(a5200::DOMAIN, top_time::DomainId::Md);
    assert_eq!(a5200::TICKS_PER_SECOND, 161_079_525);
    assert_eq!(a5200::COLOUR_TICKS, 45);
    assert_eq!(a5200::SLOT_TICKS, 90);
    assert_eq!(a5200::LINE_TICKS, 10_260);
    assert_eq!(a5200::FIELD_TICKS, 2_688_120);
    assert_eq!(a5200::FIELD_MAX, 2_698_380);
    assert_eq!(a5200::FIRST_FIELD_CUT, 2_544_480);
}

#[test]
fn atari_5200_file_layout() {
    use top_core::a5200::{Config, FirmwareRole, prelude::*};
    use top_core::cartridge::a5200::Scheme;
    use top_state::file;

    let system = System::a5200_power_on(
        Config::default(),
        Scheme::Linear4,
        &[0; 4096],
        FirmwareRole::Testboot,
        Some(&[0; 2048]),
        INSTANCE,
    )
    .unwrap();
    let mut tools = system.a5200_file_tools().unwrap();
    let mut bytes = vec![0; tools.bound];
    let len = system.a5200_save_file(&mut bytes, &mut tools).unwrap();
    let chunks = file_chunks(&bytes[..len]);
    for (tag, version, layout) in [
        (*b"A5BD", 2, 0x9045_e9bb_b576_99a9),
        (*b"6502", 1, 0x0d08_9419_8535_c90f),
        (*b"ANTC", 1, 0xf112_b374_a108_93fc),
        (*b"POKY", 1, 0xa94e_d650_8a1a_27b8),
        (*b"GTIA", 1, 0x60f4_6ab2_0957_77cf),
        (*b"A5AV", 1, 0x63df_7f76_d79e_5591),
    ] {
        assert!(chunks.contains(&(tag, version, layout)));
        file::assert_locked_layout(tag, version, layout);
    }
}

#[test]
fn pce_core1_identity() {
    use top_core::pce::{Pce, PceProfile, prelude::*};

    let sys = System::new_pce_core1(PceProfile::default(), &[0; 8192], INSTANCE).unwrap();
    assert_eq!(Pce::REFERENCE_DOMAIN, top_time::DomainId::Pce);
    let tables = KINDS.map(|kind| Pce::table(kind).fingerprint());
    assert_eq!(tables, [0x0fd9_03a2_74b6_e875; 3]);
    assert_eq!(sys.pce_schema_digest(), 0x00ca_c136_561f_2c86);
    assert_eq!(
        sys.pce_fingerprint(),
        [
            0xde, 0xec, 0x86, 0xd1, 0x3e, 0x13, 0xbf, 0xb0, 0xa8, 0x25, 0x7a, 0x64, 0xee, 0xc6,
            0x55, 0x9e
        ]
    );
    let mut tools = sys.pce_file_tools().unwrap();
    let mut file = vec![0; tools.bound];
    let len = sys.pce_save_file(&mut file, &mut tools).unwrap();
    let chunks = file_chunks(&file[..len]);
    for expected in [
        (*b"PCCA", 2, 0xc0d8_58c9_9802_f473),
        (*b"6280", 1, 0x42bd_d9d4_2399_9c11),
        (*b"PCIO", 1, 0xc0d8_58c9_9802_f473),
        (*b"PCMX", 3, 0x1572_590b_359f_6fea),
        (*b"PCPS", 1, 0x8693_b688_7efa_c34a),
        (*b"PCEB", 1, 0xadd1_2aea_fcf9_8c25),
        (*b"PCVT", 1, 0x968a_694c_5909_0c09),
    ] {
        assert!(
            chunks.contains(&expected),
            "missing PCE instance {expected:?}"
        );
    }
}

#[test]
fn pce_single_video_identity() {
    use top_core::pce::{PceProfile, prelude::*};

    let sys = System::new_pce(PceProfile::default(), &[0; 8192], INSTANCE).unwrap();
    assert_eq!(
        sys.pce_fingerprint(),
        [
            0xda, 0x7d, 0x2f, 0xf6, 0xf4, 0x96, 0x07, 0xe0, 0x9d, 0x77, 0x67, 0xc1, 0x25, 0x29,
            0x74, 0x15
        ]
    );
    let mut tools = sys.pce_file_tools().unwrap();
    let mut image = vec![0; tools.bound];
    let len = sys.pce_save_file(&mut image, &mut tools).unwrap();
    let chunks = file_chunks(&image[..len]);
    for expected in [
        (*b"6260", 1, 0xfa8b_b4d9_a03c_c310),
        (*b"6270", 1, 0xcc12_951f_abd4_0b76),
        (*b"PCVT", 2, 0x61c7_a434_9647_908f),
    ] {
        assert!(
            chunks.contains(&expected),
            "missing PCE instance {expected:?}"
        );
    }
}

#[test]
fn pce_supergrafx_identity() {
    use top_core::pce::{PceProfile, prelude::*};

    let rom = [0; 8192];
    let mut base = System::new_pce(PceProfile::default(), &rom, INSTANCE).unwrap();
    let sgx = System::new_pce(PceProfile::supergrafx(), &rom, INSTANCE).unwrap();
    assert_ne!(sgx.pce_fingerprint(), base.pce_fingerprint());
    assert_ne!(sgx.pce_schema_digest(), base.pce_schema_digest());
    let mut tools = sgx.pce_file_tools().unwrap();
    let mut image = vec![0; tools.bound];
    let len = sgx.pce_save_file(&mut image, &mut tools).unwrap();
    let chunks = file_chunks(&image[..len]);
    assert_eq!(
        chunks
            .iter()
            .filter(|&&chunk| chunk == (*b"6270", 1, 0xcc12_951f_abd4_0b76))
            .count(),
        2
    );
    assert!(chunks.contains(&(*b"6202", 1, 0x0302_bd85_ce6a_fd2a)));
    let mut base_tools = base.pce_file_tools().unwrap();
    assert!(base.pce_load_file(&image[..len], &mut base_tools).is_err());
    assert!(base.pce_vdc(1).is_none());
}

#[test]
fn pce_cd2_identity() {
    use top_core::pce::{
        PceProfile,
        cd::{CdBoard, CdBoot, CdUnit, FirmwareRole},
        prelude::*,
    };

    use top_state::file;

    let rom = [0; 8192];
    let boot = CdBoot {
        board: CdBoard {
            unit: CdUnit::Ifu30,
            firmware: FirmwareRole::HuCard,
        },
        firmware: &rom,
        discs: Box::default(),
        bram: None,
    };
    let sys = System::new_pce_cd_core1(PceProfile::default(), boot, INSTANCE).unwrap();
    assert_eq!(
        sys.pce_fingerprint(),
        [
            0x3d, 0x4f, 0x18, 0x52, 0xc1, 0x02, 0x9e, 0xd2, 0x12, 0x6d, 0xf5, 0x66, 0x93, 0x04,
            0x28, 0x21
        ]
    );
    let mut tools = sys.pce_file_tools().unwrap();
    let mut file = vec![0; tools.bound];
    let len = sys.pce_save_file(&mut file, &mut tools).unwrap();
    let chunks = file_chunks(&file[..len]);
    for expected in [
        (*b"PCAD", 1, 0x7d51_0249_35ff_4a3a),
        (*b"PCBR", 1, 0x8f70_4395_17c2_91a3),
        (*b"PCCD", 1, 0xa851_d7bc_9c32_5434),
        (*b"PCMX", 3, 0x1572_590b_359f_6fea),
        (*b"PCPS", 1, 0x8693_b688_7efa_c34a),
    ] {
        assert!(
            chunks.contains(&expected),
            "missing PCE CD instance {expected:?}"
        );
    }
    file::assert_locked_layout(*b"PCAD", 1, 0x7d51_0249_35ff_4a3a);
    assert!(!chunks.iter().any(|&(tag, _, _)| tag == *b"PCSR"));

    let live_boot = CdBoot {
        board: CdBoard {
            unit: CdUnit::Ifu30,
            firmware: FirmwareRole::HuCard,
        },
        firmware: &rom,
        discs: Box::default(),
        bram: None,
    };
    let live = System::new_pce_cd(PceProfile::default(), live_boot, INSTANCE).unwrap();
    assert_ne!(sys.pce_fingerprint(), live.pce_fingerprint());
    assert!(live.pce_video().is_some());
    let mut live_tools = live.pce_file_tools().unwrap();
    let mut image = vec![0; live_tools.bound];
    let len = live.pce_save_file(&mut image, &mut live_tools).unwrap();
    let chunks = file_chunks(&image[..len]);
    assert!(chunks.contains(&(*b"PCAD", 1, 0x7d51_0249_35ff_4a3a)));
    assert!(chunks.contains(&(*b"PCCD", 1, 0xa851_d7bc_9c32_5434)));
    assert!(chunks.contains(&(*b"6270", 1, 0xcc12_951f_abd4_0b76)));

    let super_cd = System::new_pce_cd(
        PceProfile::default(),
        CdBoot {
            board: CdBoard {
                unit: CdUnit::Duo,
                firmware: FirmwareRole::IntegratedSystem3,
            },
            firmware: &vec![0; 0x4_0000],
            discs: Box::default(),
            bram: None,
        },
        INSTANCE,
    )
    .unwrap();
    let mut tools = super_cd.pce_file_tools().unwrap();
    let mut file = vec![0; tools.bound];
    let len = super_cd.pce_save_file(&mut file, &mut tools).unwrap();
    let chunks = file_chunks(&file[..len]);
    assert!(chunks.contains(&(*b"PCSR", 1, 0xbb07_c319_29b2_9a55)));
    assert!(chunks.contains(&(*b"6270", 1, 0xcc12_951f_abd4_0b76)));
    file::assert_locked_layout(*b"PCSR", 1, 0xbb07_c319_29b2_9a55);
}

#[test]
fn pce_arcade_identity() {
    use top_core::pce::{
        PceProfile,
        cd::{CdBoard, CdBoot, CdUnit, FirmwareRole},
        prelude::*,
    };
    use top_state::file;

    let boot = |firmware| {
        System::new_pce_cd(
            PceProfile::default(),
            CdBoot {
                board: CdBoard {
                    unit: CdUnit::Duo,
                    firmware,
                },
                firmware: &vec![0; 0x4_0000],
                discs: Box::default(),
                bram: None,
            },
            INSTANCE,
        )
        .unwrap()
    };
    let arcade = boot(FirmwareRole::ArcadeDuo);
    assert_ne!(
        arcade.pce_fingerprint(),
        boot(FirmwareRole::IntegratedSystem3).pce_fingerprint()
    );
    let mut tools = arcade.pce_file_tools().unwrap();
    let mut file = vec![0; tools.bound];
    let len = arcade.pce_save_file(&mut file, &mut tools).unwrap();
    assert!(file_chunks(&file[..len]).contains(&(*b"PCAE", 1, 0x29ee_841c_ff42_4e24)));
    file::assert_locked_layout(*b"PCAE", 1, 0x29ee_841c_ff42_4e24);
}

#[test]
fn pcfx_cd_target_chunk_identity() {
    use top_core::pcfx::{CD_BUFFER_ID as BUFFER_ID, CD_SCHEMA as SCHEMA, PcfxDriveState};
    use top_state::file;

    let digest = file::layout::<PcfxDriveState>();
    assert_eq!(
        (SCHEMA.tag, SCHEMA.version, digest),
        (*b"CD00", 2, 0x6c78_334a_1866_d9a4)
    );
    assert_eq!((BUFFER_ID.path, BUFFER_ID.key), (SCHEMA.tag, 1));
    file::assert_locked_layout(SCHEMA.tag, SCHEMA.version, digest);
}

#[path = "../../../testroms/pcfx/v810.rs"]
mod pcfx_fixture;

#[test]
fn pcfx_standalone_identity_selects_backup_geometry() {
    use top_core::pcfx::{Pcfx, PcfxBios, PcfxMachine, PcfxProfile};
    use top_state::{Stateful, file};

    let boot = |card| {
        let bios = PcfxBios::synthetic(pcfx_fixture::mailbox_image().into_boxed_slice()).unwrap();
        System::<Pcfx>::pcfx_power_on(PcfxProfile::console(&bios, card), bios, INSTANCE).unwrap()
    };
    let base = boot(false);
    let fitted = boot(true);
    assert_eq!(Pcfx::REFERENCE_DOMAIN, top_time::DomainId::Pcfx);
    assert_eq!((PcfxMachine::CHUNK, PcfxMachine::VERSION), (*b"PCFB", 2));
    file::assert_locked_layout(*b"V810", 1, file::layout::<top_v810::Snapshot>());
    assert_eq!(base.behaviour_epoch(), 6);
    assert_ne!(
        base.pcfx_replay_fingerprint(),
        fitted.pcfx_replay_fingerprint()
    );
    assert!(fitted.pcfx_positional_len() > base.pcfx_positional_len());
    let mut tools = base.pcfx_file_tools().unwrap();
    let mut wire = vec![0; tools.bound];
    let len = base.pcfx_save_file(&mut wire, &mut tools).unwrap();
    let chunks = file_chunks(&wire[..len]);
    for expected in [
        (*b"PCFB", 2, 0xae6d_1fd6_fa81_fd7c),
        (*b"KING", 2, 0x6539_f832_bd5b_8a43),
        (*b"CD00", 2, 0x6c78_334a_1866_d9a4),
        (*b"6261", 1, 0x6407_72e5_3ffe_bb57),
        (*b"FXVC", 1, 0x42dc_7fb4_2604_75db),
        (*b"RBOW", 1, 0x729d_200d_5427_cb48),
        (*b"6230", 1, 0xf95b_c6a0_6a13_fdfc),
        (*b"FXMX", 2, 0xf01d_4570_7299_0907),
        (*b"PCPS", 1, 0x8693_b688_7efa_c34a),
    ] {
        assert!(
            chunks.contains(&expected),
            "missing PC-FX instance {expected:?}"
        );
        file::assert_locked_layout(expected.0, expected.1, expected.2);
    }
    let vdc = (*b"6270", 1, 0xcc12_951f_abd4_0b76);
    assert_eq!(chunks.iter().filter(|&&chunk| chunk == vdc).count(), 2);
    file::assert_locked_layout(vdc.0, vdc.1, vdc.2);
    assert!(chunks.iter().all(|&(tag, _, _)| tag != *b"FXVT"));
    let mut other = boot(true);
    let mut other_tools = other.pcfx_file_tools().unwrap();
    assert!(
        other
            .pcfx_load_file(&wire[..len], &mut other_tools)
            .is_err()
    );
    assert_eq!(other.cut(), Time::pcfx(0));
}

#[test]
fn atari_7800_shared_registration() {
    use top_core::a7800::{MARIA_SOURCE, REFERENCE_DOMAIN};
    use top_time::{DomainId, Time};

    assert_eq!(REFERENCE_DOMAIN, DomainId::A7800);
    assert_eq!(REFERENCE_DOMAIN as u8, 17);
    assert_eq!(Time::a7800(4).domain, REFERENCE_DOMAIN);
    assert_eq!(MARIA_SOURCE as u8, 22);
}

#[test]
fn atari_7800_board_chunk_registration() {
    use top_core::a7800::{
        BEHAVIOUR_EPOCH, FRAME_CUT_REVISION, MACHINE_TAG, POSITIONAL_REVISION, TIE_REVISION,
        a7800_file_layouts,
    };

    assert_eq!(
        (
            MACHINE_TAG,
            BEHAVIOUR_EPOCH,
            TIE_REVISION,
            POSITIONAL_REVISION,
            FRAME_CUT_REVISION
        ),
        (*b"A780", 7, 2, 9, 3)
    );
    let layouts = a7800_file_layouts();
    assert_eq!(
        layouts.map(|(tag, version, _)| (tag, version)),
        [
            (*b"A7BD", 4),
            (*b"A7CP", 1),
            (*b"A7MA", 1),
            (*b"A7TI", 2),
            (*b"A7RI", 1),
            (*b"A7IO", 3),
            (*b"A7AU", 1),
            (*b"A7CT", 2),
            (*b"A7EX", 2),
            (*b"A7PK", 1),
            (*b"A7EX", 1),
            (*b"A7XM", 1),
            (*b"A7AC", 1),
            (*b"A7BC", 1),
        ]
    );
    for (tag, version, layout) in layouts {
        top_state::file::assert_locked_layout(tag, version, layout);
    }
}

#[test]
fn gba_sound_identity() {
    use top_core::gba::{Sound, SoundState};
    use top_gb_apu::AgbApu;
    use top_state::{Stateful, file};

    assert_eq!((Sound::CHUNK, Sound::VERSION), (*b"GBAS", 1));
    let board = file::layout::<SoundState>();
    assert_eq!(board, 0x41f7_e3e0_147d_68ea);
    file::assert_locked_layout(Sound::CHUNK, Sound::VERSION, board);
    assert_eq!((AgbApu::CHUNK, AgbApu::VERSION), (*b"AGBP", 1));
    let psg = file::layout::<AgbApu>();
    assert_eq!(psg, 0x1bcc_edc1_422a_0f1c);
    file::assert_locked_layout(AgbApu::CHUNK, AgbApu::VERSION, psg);
}

#[test]
fn pce_save_accessory_layouts() {
    use top_core::pce::{PceAccessories, PceMapper, PceProfile, prelude::*};
    use top_state::file;

    let profile = PceProfile {
        mapper: PceMapper::TennokoeBank,
        ..PceProfile::default()
    };
    let accessories = PceAccessories {
        tennokoe2: true,
        memory_base: true,
    };
    let sys = System::new_pce_with_accessories(profile, &[0; 8192], accessories, INSTANCE).unwrap();
    let mut tools = sys.pce_file_tools().unwrap();
    let mut file = vec![0; tools.bound];
    let len = sys.pce_save_file(&mut file, &mut tools).unwrap();
    let chunks = file_chunks(&file[..len]);
    for (tag, version, layout) in [
        (*b"PCBR", 1, 0x8f70_4395_17c2_91a3),
        (*b"PCCA", 3, 0xc0d8_58c9_9802_f473),
        (*b"PCMB", 1, 0x3cff_23ec_9b69_2634),
    ] {
        assert!(chunks.contains(&(tag, version, layout)));
        file::assert_locked_layout(tag, version, layout);
    }
}

#[test]
fn aurora_chunk_identity() {
    use top_huc6273::{AuroraState, CHUNK, HuC6273, SCHEMA, Straps, VERSION};
    use top_state::file;

    let digest = file::layout::<AuroraState>();
    assert_eq!(
        (CHUNK, VERSION, digest),
        (*b"AURA", 1, 0xff8a_7126_1c4f_0e15)
    );
    assert_eq!((SCHEMA.tag, SCHEMA.version), (CHUNK, VERSION));
    file::assert_locked_layout(CHUNK, VERSION, digest);

    let chip = HuC6273::new(Straps::default());
    let memories = chip.memory().map(|block| {
        let id = block.id();
        (id.path, id.key)
    });
    assert_eq!(memories, [(CHUNK, 1), (CHUNK, 2), (CHUNK, 3), (CHUNK, 4)]);
}

#[test]
fn pcfxga_standalone_identity_requires_aurora_and_parallel_state() {
    use top_core::pcfx::{Pcfx, PcfxBios, PcfxProfile};
    use top_state::file;

    let boot = |fxga| {
        let bios = PcfxBios::synthetic(pcfx_fixture::mailbox_image().into_boxed_slice()).unwrap();
        let profile = if fxga {
            PcfxProfile::fxga(&bios, false)
        } else {
            PcfxProfile::console(&bios, false)
        };
        System::<Pcfx>::pcfx_power_on(profile, bios, INSTANCE).unwrap()
    };
    let card = boot(true);
    let mut console = boot(false);
    assert_eq!(console.behaviour_epoch(), 6);
    assert_eq!(card.behaviour_epoch(), 2);
    assert_ne!(
        console.pcfx_replay_fingerprint(),
        card.pcfx_replay_fingerprint()
    );
    assert!(card.pcfx_positional_len() > console.pcfx_positional_len());
    let mut tools = card.pcfx_file_tools().unwrap();
    let mut wire = vec![0; tools.bound];
    let len = card.pcfx_save_file(&mut wire, &mut tools).unwrap();
    let chunks = file_chunks(&wire[..len]);
    for (tag, version, layout) in [
        (*b"FXGA", 1, 0xda85_2927_3d44_8dbc),
        (*b"AURA", 1, 0xff8a_7126_1c4f_0e15),
    ] {
        assert!(chunks.contains(&(tag, version, layout)));
        file::assert_locked_layout(tag, version, layout);
    }
    let mut console_tools = console.pcfx_file_tools().unwrap();
    assert!(
        console
            .pcfx_load_file(&wire[..len], &mut console_tools)
            .is_err()
    );
    let len = console
        .pcfx_save_file(&mut wire, &mut console_tools)
        .unwrap();
    let chunks = file_chunks(&wire[..len]);
    assert!(
        chunks
            .iter()
            .all(|(tag, _, _)| tag != b"AURA" && tag != b"FXGA")
    );
}

#[test]
fn pce_laseractive_rejects_unidentified_firmware() {
    use top_core::pce::{
        PceAccessories, PceError,
        ld::{LdBoot, LdBootMedia, NEC_PAC_BIOS_LEN},
        prelude::*,
    };

    for (firmware, expected) in [
        (None, PceError::LdFirmwareMissing),
        (Some(vec![0; NEC_PAC_BIOS_LEN]), PceError::LdFirmwareInvalid),
    ] {
        let boot = LdBoot {
            firmware: firmware.as_deref(),
            media: LdBootMedia::LaserDisc(Box::default()),
            hucard: None,
        };
        let result = System::new_pce_ld(boot, PceAccessories::default(), INSTANCE);
        assert_eq!(result.err(), Some(expected));
    }
}

#[test]
fn sg_tablet_file_layout_is_locked() {
    let layout = top_state::file::layout::<top_core::cartridge::sms::tablet::GraphicBoard>();
    assert_eq!(layout, 0x4779_3a16_3381_0c4a);
    assert_eq!(locked_layout(*b"SGBT", 1), Some(layout));
}
