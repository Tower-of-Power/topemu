// SPDX-License-Identifier: MPL-2.0
//! Community NES CPU / timing / interrupt test-ROM integration suite gated on
//! `$TOP_CORPUS_DIR`.
//!
//! References pinned SHA-256 digests from `corpus/testroms/nes.sha256`.
//! Zero copyrighted ROM or log bytes are committed in this repository.
//! Run with:
//! `TOP_CORPUS_DIR=/path/to/corpus cargo test -p top-core --test nes_corpus -- --ignored --nocapture`

use std::{num::NonZeroU64, path::PathBuf};

use sha2::{Digest, Sha256};
use top_6502::DebugRegister;
use top_core::{
    Apply, Event, Flow, Inspect, Observer, Play, ProbeEvent, Rewind, RunOutcome, System, TableKind,
    Time,
    nes::{Nes, NesConfig, NesConsoleProfile, NromPrgRamPolicy},
};
use top_time::NesTimebase;

const INSTANCE: NonZeroU64 = NonZeroU64::MIN;
const NTSC_CPU_TICKS: u64 = NesTimebase::NTSC_CPU_TICKS;
const NTSC_FRAME_TICKS: u64 = NesTimebase::NTSC_FULL_FRAME_TICKS;

const NESTEST_ROM_PATH: &str = "testroms/nes/nes-test-roms/other/nestest.nes";
const NESTEST_ROM_SHA256: &str = "f67d55fd6b3cf0bad1cc85f1df0d739c65b53e79cecb7fea8f77ec0eadab0004";
const NESTEST_LOG_PATH: &str = "testroms/nes/nes-test-roms/other/nestest.log";
const NESTEST_LOG_SHA256: &str = "442c4dd5539c7e88b3fd73c7b732a7eadbd22b47c2cd9e58397ef147f64f6f8f";

#[derive(Clone, Copy, Debug)]
struct BlarggCase {
    path: &'static str,
    sha256: &'static str,
    timeout_frames: u64,
}

/// Core1 NROM Blargg `$6000` status-protocol suites (`corpus/testroms/nes.sha256`).
const BLARGG_NROM_CASES: &[BlarggCase] = &[
    BlarggCase {
        path: "testroms/nes/nes-test-roms/instr_test-v5/rom_singles/01-basics.nes",
        sha256: "4dd1cdd406bc3f747972e7da314ce8ca89321eb7a836c1ced569ee54ae44a384",
        timeout_frames: 600,
    },
    BlarggCase {
        path: "testroms/nes/nes-test-roms/instr_test-v5/rom_singles/02-implied.nes",
        sha256: "1c4d4fa130cf6feebc072543a5cd3627ae71063b56b08642bf43e9a6c6f44996",
        timeout_frames: 600,
    },
    BlarggCase {
        path: "testroms/nes/nes-test-roms/instr_test-v5/rom_singles/03-immediate.nes",
        sha256: "6f7ad8ff31c762c37deaee0f323df03eb94025cf1f3b0343ebe6fe567da0e943",
        timeout_frames: 600,
    },
    BlarggCase {
        path: "testroms/nes/nes-test-roms/instr_test-v5/rom_singles/04-zero_page.nes",
        sha256: "7a8feada4bb4460250c8f05401e5d728878bbe71956756d0b11d488e57eb12fd",
        timeout_frames: 600,
    },
    BlarggCase {
        path: "testroms/nes/nes-test-roms/instr_test-v5/rom_singles/05-zp_xy.nes",
        sha256: "767f422dc4e651e331456b207f7c6d60d19329fde0c0827e83591dbd91ae5e23",
        timeout_frames: 600,
    },
    BlarggCase {
        path: "testroms/nes/nes-test-roms/instr_test-v5/rom_singles/06-absolute.nes",
        sha256: "98df36dc4fcc4f37d9eb0539c71283020776b1e5dc6a6ce58671739a8d6534af",
        timeout_frames: 600,
    },
    BlarggCase {
        path: "testroms/nes/nes-test-roms/instr_test-v5/rom_singles/07-abs_xy.nes",
        sha256: "9ff58d77d8d384cc918fcd3ed877898c5e7330cd475ed2dafb11cbe80ff32eff",
        timeout_frames: 600,
    },
    BlarggCase {
        path: "testroms/nes/nes-test-roms/instr_test-v5/rom_singles/08-ind_x.nes",
        sha256: "2ec6f5d4a8caee5d8295cebe563f203c26ea9bc05f1dbc967feb88f5dc4f261f",
        timeout_frames: 600,
    },
    BlarggCase {
        path: "testroms/nes/nes-test-roms/instr_test-v5/rom_singles/09-ind_y.nes",
        sha256: "0fbc8b228d5daa83a4a083bf87ae3a61b5247ebdd91a6b91c8cf8c42784804ac",
        timeout_frames: 600,
    },
    BlarggCase {
        path: "testroms/nes/nes-test-roms/instr_test-v5/rom_singles/10-branches.nes",
        sha256: "63ab768e88931db6f7dfcfafe43d5e29ebc3dcb80da8fc7fcda8c930f34aef54",
        timeout_frames: 600,
    },
    BlarggCase {
        path: "testroms/nes/nes-test-roms/instr_test-v5/rom_singles/11-stack.nes",
        sha256: "c534191fe3ea4c8940944fda98dd58eb42710268d453f97e8e2c4ae7f15f9cdb",
        timeout_frames: 600,
    },
    BlarggCase {
        path: "testroms/nes/nes-test-roms/instr_test-v5/rom_singles/12-jmp_jsr.nes",
        sha256: "f5b4652690fc04e6b573a2b3b54a29407ad0615d3c264e7cb618b6694b50de55",
        timeout_frames: 600,
    },
    BlarggCase {
        path: "testroms/nes/nes-test-roms/instr_test-v5/rom_singles/13-rts.nes",
        sha256: "b711d25bc55585c252046a1304a0bc64c13cacce7c96a1bac5c8e91f9fc2597f",
        timeout_frames: 600,
    },
    BlarggCase {
        path: "testroms/nes/nes-test-roms/instr_test-v5/rom_singles/14-rti.nes",
        sha256: "f084b00605be1840946b53935032581e68abe1bb24479942751cfe46ddfcb280",
        timeout_frames: 600,
    },
    BlarggCase {
        path: "testroms/nes/nes-test-roms/instr_test-v5/rom_singles/15-brk.nes",
        sha256: "da7ae9a191c4483b540771e15b1f6f18df68f1d1ecd717b59ea8b1ee3596ec3e",
        timeout_frames: 600,
    },
    BlarggCase {
        path: "testroms/nes/nes-test-roms/instr_test-v5/rom_singles/16-special.nes",
        sha256: "7d03410b61784e49920901e84b00a4f31a19078391f20005c6fac9036d2190f7",
        timeout_frames: 600,
    },
    BlarggCase {
        path: "testroms/nes/nes-test-roms/cpu_timing_test6/cpu_timing_test.nes",
        sha256: "6ab4fe8af23b12ca0dfccfc030de3d4069bf2498e3ef20ddcf1ca75555065b85",
        timeout_frames: 900,
    },
    BlarggCase {
        path: "testroms/nes/nes-test-roms/cpu_interrupts_v2/rom_singles/1-cli_latency.nes",
        sha256: "e402d36118f77dcbbe8ddca90c15fc76a46bcb30b25cb028c383e4a621de5fc0",
        timeout_frames: 600,
    },
    BlarggCase {
        path: "testroms/nes/nes-test-roms/cpu_interrupts_v2/rom_singles/2-nmi_and_brk.nes",
        sha256: "6e6bf6205930afcfebdc213c583df53986a688a8b36f8856b805ef4c1853e6eb",
        timeout_frames: 600,
    },
    BlarggCase {
        path: "testroms/nes/nes-test-roms/cpu_interrupts_v2/rom_singles/3-nmi_and_irq.nes",
        sha256: "3008a9524d174a8aca562ff0361eba81da53e38cf1ebb5125322fe151f14d945",
        timeout_frames: 600,
    },
    BlarggCase {
        path: "testroms/nes/nes-test-roms/cpu_interrupts_v2/rom_singles/5-branch_delays_irq.nes",
        sha256: "f9e10b4a24d8f3cd3e51fb7457c72858aab96a6467fdbbd806d0661c2d32fdc7",
        timeout_frames: 600,
    },
    BlarggCase {
        path: "testroms/nes/nes-test-roms/cpu_dummy_reads/cpu_dummy_reads.nes",
        sha256: "db4f91b80c5fbc123e7dcb420fb7fea9b8a18613edf4de7f3d1e3ed95e3117c9",
        timeout_frames: 600,
    },
    BlarggCase {
        path: "testroms/nes/nes-test-roms/cpu_dummy_writes/cpu_dummy_writes_oam.nes",
        sha256: "7c1d71a38b2e873d0874add8b823ff39b99151bb29f50096d8021787020c566c",
        timeout_frames: 600,
    },
    BlarggCase {
        path: "testroms/nes/nes-test-roms/cpu_dummy_writes/cpu_dummy_writes_ppumem.nes",
        sha256: "f59ac329f4872277ccbeff9dd595b901d861af8d53e8a43dcca93bb86752a6b3",
        timeout_frames: 600,
    },
    BlarggCase {
        path: "testroms/nes/nes-test-roms/instr_misc/rom_singles/01-abs_x_wrap.nes",
        sha256: "892e892b3b5d3526913b5491252f628d987baf44509dd28a7d109efc8a16bacc",
        timeout_frames: 600,
    },
    BlarggCase {
        path: "testroms/nes/nes-test-roms/instr_misc/rom_singles/02-branch_wrap.nes",
        sha256: "2e535f572a16ab0e27bf6e076de6aaa2a9885c9ae1b02acda7853810529b24c5",
        timeout_frames: 600,
    },
    BlarggCase {
        path: "testroms/nes/nes-test-roms/instr_misc/rom_singles/03-dummy_reads.nes",
        sha256: "9210b8a274c060e0abf9cf7a9f4a140598a8fa01ce852b0a9aef500c9728e822",
        timeout_frames: 600,
    },
    BlarggCase {
        path: "testroms/nes/nes-test-roms/instr_misc/rom_singles/04-dummy_reads_apu.nes",
        sha256: "3e4e974a57b82247861576bc855b589fa6d00291ec159f79795c9e3f50c39fef",
        timeout_frames: 600,
    },
];

/// OAM DMA & OAM readback suites wired by `#591` (`corpus/testroms/nes.sha256`).
const BLARGG_OAM_DMA_CASES: &[BlarggCase] = &[
    BlarggCase {
        path: "testroms/nes/nes-test-roms/oam_read/oam_read.nes",
        sha256: "f298973dabeb61ca35007445f7a615f77e87703c958c870986af83b1aabde926",
        timeout_frames: 600,
    },
    BlarggCase {
        path: "testroms/nes/nes-test-roms/oam_stress/oam_stress.nes",
        sha256: "95882d72a7acabe928fd277e3b3e0372f21ef3d41e36d7d8fb17fc017a356f70",
        timeout_frames: 1_800,
    },
];

/// Overlapping OAM + DMC DMA timing suites (`corpus/testroms/nes.sha256`).
///
/// Wired in `#591`; execution requires real APU `$4010–$4015` DMC playback (`#610`).
const BLARGG_SPRDMA_AND_DMC_DMA_CASES: &[BlarggCase] = &[
    BlarggCase {
        path: "testroms/nes/nes-test-roms/sprdma_and_dmc_dma/sprdma_and_dmc_dma.nes",
        sha256: "db3199bc1b0bdc07a316b3ab999d8fd8bb361456d2154e364c132cb06a26a10f",
        timeout_frames: 1_200,
    },
    BlarggCase {
        path: "testroms/nes/nes-test-roms/sprdma_and_dmc_dma/sprdma_and_dmc_dma_512.nes",
        sha256: "3789f5134b0561b4344e3f4ce08b4d2a416f67435e083917a80d87fdb9d3583c",
        timeout_frames: 1_200,
    },
];

/// DMC DMA repeated-read & `$2007`/`$4016` collision suites (`corpus/testroms/nes.sha256`).
///
/// Wired in `#591`; execution requires real APU `$4010–$4015` DMC playback (`#610`).
const BLARGG_DMC_DMA_DURING_READ4_CASES: &[BlarggCase] = &[
    BlarggCase {
        path: "testroms/nes/nes-test-roms/dmc_dma_during_read4/dma_2007_read.nes",
        sha256: "a2e0fa3f6f155cbe0b8c9517b2f6a57f1fd68f13711c11d6d2fe5676c522d7b2",
        timeout_frames: 1_200,
    },
    BlarggCase {
        path: "testroms/nes/nes-test-roms/dmc_dma_during_read4/dma_2007_write.nes",
        sha256: "54c75d491c685fb4cfff281bcf3e199a41e95f6c523e2b0607d67ba039f19f84",
        timeout_frames: 1_200,
    },
    BlarggCase {
        path: "testroms/nes/nes-test-roms/dmc_dma_during_read4/dma_4016_read.nes",
        sha256: "c6af72e11c197b449129921a9992db2351d9121bb593b3d0ab71895b646b0ebe",
        timeout_frames: 1_200,
    },
    BlarggCase {
        path: "testroms/nes/nes-test-roms/dmc_dma_during_read4/double_2007_read.nes",
        sha256: "779e6e7db863a7405a3dda8723b8517a23d271e78ce4802970fb0a7d3039ce6b",
        timeout_frames: 1_200,
    },
    BlarggCase {
        path: "testroms/nes/nes-test-roms/dmc_dma_during_read4/read_write_2007.nes",
        sha256: "bc5281ca3f12a6d0ac9fe1a5e727ecc3cac5fc6a47f45ac130d644f0dbd522cf",
        timeout_frames: 1_200,
    },
];

const APU_CASES: &[BlarggCase] = &[
    BlarggCase {
        path: "testroms/nes/nes-test-roms/apu_test/apu_test.nes",
        sha256: "00d4722bae1c82a14528dd3220462d3fb9ce4b14b8cec996619dea23e07fef0a",
        timeout_frames: 1_200,
    },
    BlarggCase {
        path: "testroms/nes/nes-test-roms/apu_test/rom_singles/1-len_ctr.nes",
        sha256: "aacf86c1d773badd11392e54506a43a06a3dd0b67a4c255909d1daf770a4a1e2",
        timeout_frames: 1_200,
    },
    BlarggCase {
        path: "testroms/nes/nes-test-roms/apu_test/rom_singles/2-len_table.nes",
        sha256: "c002ff1483b4dfb36a6eb004d49739cd58a2dff16e0bac167d5a7c12235caeeb",
        timeout_frames: 1_200,
    },
    BlarggCase {
        path: "testroms/nes/nes-test-roms/apu_test/rom_singles/3-irq_flag.nes",
        sha256: "dd888551665937391a2d691b1f96d1858316dbfce4951306146e9e396367f079",
        timeout_frames: 1_200,
    },
    BlarggCase {
        path: "testroms/nes/nes-test-roms/apu_test/rom_singles/4-jitter.nes",
        sha256: "bff573d72d0f134fe307f0bb8b968b8d2ffdb85e8aadad9c152839068d6db32a",
        timeout_frames: 1_200,
    },
    BlarggCase {
        path: "testroms/nes/nes-test-roms/apu_test/rom_singles/5-len_timing.nes",
        sha256: "4d88f8cc0b21303dc151af4d0f4169d79284634a73082d7ea1ae5cfafedd1e46",
        timeout_frames: 1_200,
    },
    BlarggCase {
        path: "testroms/nes/nes-test-roms/apu_test/rom_singles/6-irq_flag_timing.nes",
        sha256: "fc1daff82dd1a49c7c1242392ffbf1c6f44fb70156868582117f2a844cc4dffd",
        timeout_frames: 1_200,
    },
    BlarggCase {
        path: "testroms/nes/nes-test-roms/apu_test/rom_singles/7-dmc_basics.nes",
        sha256: "547324867ee0ba2aa11401001d8d1288530aa4e0ecaaac1667ce79980a388ec1",
        timeout_frames: 1_200,
    },
    BlarggCase {
        path: "testroms/nes/nes-test-roms/apu_test/rom_singles/8-dmc_rates.nes",
        sha256: "5d9a79a505b37fa277cacc95a362f7e2a56e59ace7a698213d78432cc06a8867",
        timeout_frames: 1_200,
    },
];

const DMC_CASES: &[BlarggCase] = &[
    BlarggCase {
        path: "testroms/nes/nes-test-roms/dmc_tests/buffer_retained.nes",
        sha256: "32aaccfa2fda811d1127feeaf4dcf36cf1803cca866800c71815dfb86254daae",
        timeout_frames: 1_200,
    },
    BlarggCase {
        path: "testroms/nes/nes-test-roms/dmc_tests/latency.nes",
        sha256: "346c182ce408280a4fb14513f18ae519b135136a250ed3738abc295a6a1b2208",
        timeout_frames: 1_200,
    },
    BlarggCase {
        path: "testroms/nes/nes-test-roms/dmc_tests/status.nes",
        sha256: "ef18582e0625dfe522bdf2f8b0b16cd221c630940fbc97c52c8cf23832ce92bd",
        timeout_frames: 1_200,
    },
    BlarggCase {
        path: "testroms/nes/nes-test-roms/dmc_tests/status_irq.nes",
        sha256: "81013c38721e966f037969aae7c66a5f904fc706f96437910b93f7262cb77a70",
        timeout_frames: 1_200,
    },
];

// These cases require reading on-screen results. Use the same hash-checked
// media in the integrated emulator for the manual portion of the epic check.
const INTERACTIVE_APU_CASES: &[(&str, &str)] = &[
    (
        "testroms/nes/AccuracyCoin/AccuracyCoin.nes",
        "a4af6a36a575df33e0c7e5f8e96c271b90b1e495bdf5368013748a779c08a4d8",
    ),
    (
        "testroms/nes/nes-test-roms/read_joy3/count_errors.nes",
        "3cfa68394b8202d5fb84b8b0bea9994de70ed7b12ce2f70117edb1e4332cf2ea",
    ),
    (
        "testroms/nes/nes-test-roms/read_joy3/count_errors_fast.nes",
        "6f2899711449e126e0804898c28bc97f993d7802cece30c12e60ee12bd3b0d6e",
    ),
    (
        "testroms/nes/nes-test-roms/read_joy3/test_buttons.nes",
        "15f53317fd2adf8454256fdafb4ea6c5fb27940166adcdadd17e9e6fb94fdfac",
    ),
    (
        "testroms/nes/nes-test-roms/read_joy3/thorough_test.nes",
        "e59de3d542043acd1dbca1e499ea9987b581f8be168ba88603e6e90826f87cf9",
    ),
];

fn corpus_root() -> PathBuf {
    PathBuf::from(std::env::var_os("TOP_CORPUS_DIR").expect("TOP_CORPUS_DIR must be set"))
}

fn load_verified(rel_path: &str, expected_sha256: &str) -> Vec<u8> {
    let full = corpus_root().join(rel_path);
    let bytes = std::fs::read(&full).unwrap_or_else(|e| panic!("read {}: {e}", full.display()));
    let got = format!("{:x}", Sha256::digest(&bytes));
    assert_eq!(got, expected_sha256, "SHA-256 mismatch for {rel_path}");
    bytes
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct NestestExpected {
    pc: u16,
    a: u8,
    x: u8,
    y: u8,
    p: u8,
    sp: u8,
    cyc: u64,
}

fn parse_nestest_line(line: &str) -> NestestExpected {
    let pc = u16::from_str_radix(&line[0..4], 16).expect("PC hex");
    let parse_field = |tag: &str| -> u8 {
        let pos = line.find(tag).expect(tag) + tag.len();
        u8::from_str_radix(&line[pos..pos + 2], 16).expect("reg hex")
    };
    let a = parse_field("A:");
    let x = parse_field("X:");
    let y = parse_field("Y:");
    let p = parse_field("P:");
    let sp = parse_field("SP:");
    let cyc_pos = line.find("CYC:").expect("CYC:") + 4;
    let cyc = line[cyc_pos..].trim().parse::<u64>().expect("CYC decimal");
    NestestExpected {
        pc,
        a,
        x,
        y,
        p,
        sp,
        cyc,
    }
}

#[derive(Clone, Default)]
struct InsnBoundaryCollector {
    seen_insn: bool,
}

impl Rewind for InsnBoundaryCollector {
    type Mark = bool;

    fn mark(&mut self) -> Self::Mark {
        self.seen_insn
    }

    fn rewind(&mut self, &mark: &Self::Mark) {
        self.seen_insn = mark;
    }
}

impl Observer for InsnBoundaryCollector {
    type Reason = ();
    const ENABLED: bool = true;

    fn event(&mut self, _: u8, _: &Event) {}
    fn apply(&mut self, _: u16, _: &Apply) {}

    fn probe(&mut self, event: &ProbeEvent, _: bool) -> Flow<()> {
        if matches!(event, ProbeEvent::Insn { .. }) {
            self.seen_insn = true;
        }
        Flow::Continue
    }
}

fn read_blargg_message(sys: &System<Nes>) -> String {
    let mut out = Vec::new();
    for offset in 0..2048u16 {
        let byte = sys.peek_cpu(0x6004 + offset);
        if byte == 0 {
            break;
        }
        out.push(byte);
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[test]
#[ignore = "requires $TOP_CORPUS_DIR/testroms/nes/nes-test-roms/other/nestest.nes"]
fn nestest_automation_log_matches_cycle_for_cycle() {
    let rom = load_verified(NESTEST_ROM_PATH, NESTEST_ROM_SHA256);
    let log_bytes = load_verified(NESTEST_LOG_PATH, NESTEST_LOG_SHA256);
    let log_text = String::from_utf8(log_bytes).expect("UTF-8 nestest.log");

    let mut config = NesConfig::new(NesConsoleProfile::Nes001);
    config.nrom_prg_ram = NromPrgRamPolicy::Always8KiB;
    let mut sys = System::<Nes>::nes_power_on(config, &rom, INSTANCE).expect("nestest power on");
    let mut slot = sys.slot();

    // Advance past the 7-cycle reset sequence so CPU is between instructions at CYC:7.
    let reset_done = NTSC_CPU_TICKS * 7 + 1;
    assert_eq!(
        sys.run_until(&mut Play, Time::nes(reset_done), &mut slot),
        RunOutcome::Reached(Time::nes(reset_done))
    );
    assert!(sys.cpu_between_instructions());
    sys.nes_debug_poke(DebugRegister::Pc, 0xc000)
        .expect("redirect PC to $C000");

    let mut now = reset_done;
    let mut exec = Inspect::trace(InsnBoundaryCollector::default(), TableKind::Exact);

    for (index, line) in log_text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let expected = parse_nestest_line(line);
        let r = sys.registers();
        let actual_p = r.p | 0x20;
        let actual_cyc = sys.m2_cycle();
        assert_eq!(
            (r.pc, r.a, r.x, r.y, actual_p, r.s, actual_cyc),
            (
                expected.pc,
                expected.a,
                expected.x,
                expected.y,
                expected.p,
                expected.sp,
                expected.cyc
            ),
            "nestest divergence at line {}: {line}",
            index + 1
        );

        // Step one CPU cycle at a time until the next instruction boundary.
        exec.obs.seen_insn = false;
        let mut guard = 0u32;
        while !exec.obs.seen_insn {
            now += NTSC_CPU_TICKS;
            assert_eq!(
                sys.run_until(&mut exec, Time::nes(now), &mut slot),
                RunOutcome::Reached(Time::nes(now))
            );
            guard += 1;
            assert!(guard <= 16, "nestest hung at line {}", index + 1);
        }
    }

    assert_eq!(sys.peek_cpu(0x0002), 0x00, "nestest official opcode result");
    assert_eq!(
        sys.peek_cpu(0x0003),
        0x00,
        "nestest unofficial opcode result"
    );
}

fn run_blargg_6000_suite(cases: &[BlarggCase]) {
    for case in cases {
        let rom = load_verified(case.path, case.sha256);
        let mut config = NesConfig::new(NesConsoleProfile::Nes001);
        config.nrom_prg_ram = NromPrgRamPolicy::Always8KiB;
        let mut sys = System::<Nes>::nes_power_on(config, &rom, INSTANCE)
            .unwrap_or_else(|e| panic!("{}: power_on failed: {e}", case.path));
        let mut slot = sys.slot();

        let mut now = 0u64;
        let mut reset_countdown: Option<u64> = None;
        let mut result_code: Option<u8> = None;

        for _ in 0..case.timeout_frames {
            now += NTSC_FRAME_TICKS;
            assert_eq!(
                sys.run_until(&mut Play, Time::nes(now), &mut slot),
                RunOutcome::Reached(Time::nes(now))
            );

            let sig = [
                sys.peek_cpu(0x6001),
                sys.peek_cpu(0x6002),
                sys.peek_cpu(0x6003),
            ];
            if sig != [0xde, 0xb0, 0x61] {
                continue;
            }
            let status = sys.peek_cpu(0x6000);
            if status == 0x81 {
                match reset_countdown {
                    None => reset_countdown = Some(6), // ~100 ms before reset
                    Some(0) => {
                        sys.nes_reset();
                        reset_countdown = None;
                    }
                    Some(rem) => reset_countdown = Some(rem - 1),
                }
            } else if status < 0x80 {
                result_code = Some(status);
                break;
            }
        }

        let message = read_blargg_message(&sys);
        assert_eq!(
            result_code,
            Some(0x00),
            "{} failed (code={result_code:?}):\n{message}",
            case.path
        );
    }
}

#[test]
#[ignore = "requires $TOP_CORPUS_DIR/testroms/nes/nes-test-roms"]
fn blargg_core1_nrom_suites_pass_via_6000_protocol() {
    run_blargg_6000_suite(BLARGG_NROM_CASES);
}

#[test]
#[ignore = "requires $TOP_CORPUS_DIR/testroms/nes/nes-test-roms (oam_read, oam_stress)"]
fn blargg_oam_dma_suites_pass_via_6000_protocol() {
    run_blargg_6000_suite(BLARGG_OAM_DMA_CASES);
}

#[test]
#[ignore = "requires $TOP_CORPUS_DIR/testroms/nes/nes-test-roms and real APU DMC playback (#610)"]
fn blargg_sprdma_and_dmc_dma_suites_pass_via_6000_protocol() {
    run_blargg_6000_suite(BLARGG_SPRDMA_AND_DMC_DMA_CASES);
}

#[test]
#[ignore = "requires $TOP_CORPUS_DIR/testroms/nes/nes-test-roms and real APU DMC playback (#610)"]
fn blargg_dmc_dma_during_read4_suites_pass_via_6000_protocol() {
    run_blargg_6000_suite(BLARGG_DMC_DMA_DURING_READ4_CASES);
}

#[test]
#[ignore = "requires $TOP_CORPUS_DIR/testroms/nes/nes-test-roms (apu_test)"]
fn blargg_apu_suites_pass_via_6000_protocol() {
    run_blargg_6000_suite(APU_CASES);
}

#[test]
#[ignore = "requires $TOP_CORPUS_DIR/testroms/nes/nes-test-roms (dmc_tests)"]
fn blargg_dmc_suites_pass_via_6000_protocol() {
    run_blargg_6000_suite(DMC_CASES);
}

/// Verify the inputs for the interactive portion of the APU acceptance check.
///
/// For AccuracyCoin, run its APU/DMA rows and record the displayed results
/// for initial and reload DMA, DMA abort, DMA overlap, and frame/DMC IRQ.
/// Also check the one-byte duplication row against the selected APU revision.
/// For read_joy3, follow the pad prompts and record the displayed outcomes.
/// Media verification alone provides no result for those rows.
#[test]
#[ignore = "requires $TOP_CORPUS_DIR/testroms/nes (read_joy3, AccuracyCoin)"]
fn verify_interactive_apu_suite_media() {
    for &(path, digest) in INTERACTIVE_APU_CASES {
        let _rom = load_verified(path, digest);
    }
}
