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
use top_core::nes::prelude::*;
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

/// PPU `VBlank` / NMI / odd-frame timing NROM singles wired by `#604`
/// (`corpus/testroms/nes.sha256`, Blargg `$6000` status protocol).
const BLARGG_PPU_VBL_NMI_SINGLES: &[BlarggCase] = &[
    BlarggCase {
        path: "testroms/nes/nes-test-roms/ppu_vbl_nmi/rom_singles/01-vbl_basics.nes",
        sha256: "06aea5af4edab4e3141c939cd5ac9936f8758203b25dcaf84ae1a09db49e024a",
        timeout_frames: 600,
    },
    BlarggCase {
        path: "testroms/nes/nes-test-roms/ppu_vbl_nmi/rom_singles/02-vbl_set_time.nes",
        sha256: "dd98856130078844e3aa4bd95a9be8ab501ea84c089f1d8ad49a1b20af4b3a80",
        timeout_frames: 600,
    },
    BlarggCase {
        path: "testroms/nes/nes-test-roms/ppu_vbl_nmi/rom_singles/03-vbl_clear_time.nes",
        sha256: "787fdaa4dd6c5b6df5f4308fb6d55b57e2c2f69bd5ecdf8ad5c69735db4fcc72",
        timeout_frames: 600,
    },
    BlarggCase {
        path: "testroms/nes/nes-test-roms/ppu_vbl_nmi/rom_singles/04-nmi_control.nes",
        sha256: "84722c75b896c47c8642f83220230fe14f0a31e55e26ecb83c400e6a26d91b32",
        timeout_frames: 600,
    },
    BlarggCase {
        path: "testroms/nes/nes-test-roms/ppu_vbl_nmi/rom_singles/05-nmi_timing.nes",
        sha256: "72e515d689d7404ae5779b8c9c4c7b3563a755a94bd44864516f1b03df044482",
        timeout_frames: 600,
    },
    BlarggCase {
        path: "testroms/nes/nes-test-roms/ppu_vbl_nmi/rom_singles/06-suppression.nes",
        sha256: "811dd5997bbf48c2e5687ab06845f17ea76b2be472786596c334137582cc72aa",
        timeout_frames: 600,
    },
    BlarggCase {
        path: "testroms/nes/nes-test-roms/ppu_vbl_nmi/rom_singles/07-nmi_on_timing.nes",
        sha256: "1ed154363660b5775b112ae63ce9bb4e400ebde2afef4d0ac12fc433efda3702",
        timeout_frames: 600,
    },
    BlarggCase {
        path: "testroms/nes/nes-test-roms/ppu_vbl_nmi/rom_singles/08-nmi_off_timing.nes",
        sha256: "1d2a4093091c8e58a7f99d6a3531bbc6346b52cfc59bcb17ca04c1f2376cf2fc",
        timeout_frames: 600,
    },
    BlarggCase {
        path: "testroms/nes/nes-test-roms/ppu_vbl_nmi/rom_singles/09-even_odd_frames.nes",
        sha256: "1ac04283021ddd9294cc74ee709c55e20a350dc4815c15a8a93b3654837e858d",
        timeout_frames: 600,
    },
    BlarggCase {
        path: "testroms/nes/nes-test-roms/ppu_vbl_nmi/rom_singles/10-even_odd_timing.nes",
        sha256: "7217d2d172ce11ad45c4da40c2f22201cf0eb758bc2cd8dd39d2cf0a7d4ca83e",
        timeout_frames: 600,
    },
];

/// Combined multi-test `ppu_vbl_nmi.nes` ROM wired by `#604`
/// (`corpus/testroms/nes.sha256`, Blargg `$6000` status protocol; requires MMC1 `#637`).
const BLARGG_PPU_VBL_NMI_MULTI: &[BlarggCase] = &[BlarggCase {
    path: "testroms/nes/nes-test-roms/ppu_vbl_nmi/ppu_vbl_nmi.nes",
    sha256: "8dbab1be785585c399cf055ef02147b788ab75fd80e81cf9568a2feafc03fb7d",
    timeout_frames: 2_400,
}];

/// PPU I/O open-bus decay and `$2007` read-buffer / palette-refill suites wired by `#604`
/// (`corpus/testroms/nes.sha256`, Blargg `$6000` status protocol).
const BLARGG_PPU_BUS_AND_BUFFER_CASES: &[BlarggCase] = &[
    BlarggCase {
        path: "testroms/nes/nes-test-roms/ppu_open_bus/ppu_open_bus.nes",
        sha256: "d4208a3ff6340532dd0fced7f9d408d5b6585853a0ddc9c1f64ee1722ef08e67",
        timeout_frames: 900,
    },
    BlarggCase {
        path: "testroms/nes/nes-test-roms/ppu_read_buffer/test_ppu_read_buffer.nes",
        sha256: "230a52fc557c098eba163801d1b6bbf9f57fe8c5ff79a3f968c804dedb1290ba",
        timeout_frames: 1_200,
    },
];

/// Blargg 2005 sprite-zero hit suite wired by `#604` (`corpus/testroms/nes.sha256`).
///
/// Uses Blargg's 2005 nametable + `$00F8` result protocol (`$00F8 == $01` and
/// ASCII `"PASSED"` rendered into nametable `$2000..$23C0`; `$02..` / `"FAILED"` on error).
const BLARGG_SPRITE_HIT_2005_CASES: &[BlarggCase] = &[
    BlarggCase {
        path: "testroms/nes/nes-test-roms/sprite_hit_tests_2005.10.05/01.basics.nes",
        sha256: "51819e8e502bd88fe3b7244198a074dbeef2e848f66c587be04b04f1f0d4bb52",
        timeout_frames: 600,
    },
    BlarggCase {
        path: "testroms/nes/nes-test-roms/sprite_hit_tests_2005.10.05/02.alignment.nes",
        sha256: "125bbb3ce1e67370f1f4559c2ad3221e52a3e98880b9789400292b5f3a8b39e6",
        timeout_frames: 600,
    },
    BlarggCase {
        path: "testroms/nes/nes-test-roms/sprite_hit_tests_2005.10.05/03.corners.nes",
        sha256: "9dd57776bc6267fe6183c5521d67cbe3fccc6662ae545eb2c419949bf39644d3",
        timeout_frames: 600,
    },
    BlarggCase {
        path: "testroms/nes/nes-test-roms/sprite_hit_tests_2005.10.05/04.flip.nes",
        sha256: "5f7142bddb51b7577f93fa22f9f668efebbeea00346d7255089e1863acb9d46a",
        timeout_frames: 600,
    },
    BlarggCase {
        path: "testroms/nes/nes-test-roms/sprite_hit_tests_2005.10.05/05.left_clip.nes",
        sha256: "69b329658c17b953f149c2f0de77eb272089df22c815bd2fd3d6f43206791c13",
        timeout_frames: 600,
    },
    BlarggCase {
        path: "testroms/nes/nes-test-roms/sprite_hit_tests_2005.10.05/06.right_edge.nes",
        sha256: "8e6653fcb869e06873e29e5e4423122ea72ba0bf38f3ba9e39f471420db759a4",
        timeout_frames: 600,
    },
    BlarggCase {
        path: "testroms/nes/nes-test-roms/sprite_hit_tests_2005.10.05/07.screen_bottom.nes",
        sha256: "05849956f80267838c5b6556310266b794078a4300841cbb36339fd141905a0b",
        timeout_frames: 600,
    },
    BlarggCase {
        path: "testroms/nes/nes-test-roms/sprite_hit_tests_2005.10.05/08.double_height.nes",
        sha256: "127fd966b6b32d6d88a53c5f59d7e938827783c9ad056091f119be1c4ab21c71",
        timeout_frames: 600,
    },
    BlarggCase {
        path: "testroms/nes/nes-test-roms/sprite_hit_tests_2005.10.05/09.timing_basics.nes",
        sha256: "311698c717e50150edd0b5fd0016c41de686463205c20efb5630d6adb90859fd",
        timeout_frames: 600,
    },
    BlarggCase {
        path: "testroms/nes/nes-test-roms/sprite_hit_tests_2005.10.05/10.timing_order.nes",
        sha256: "0f36bc07bfe51c416e3cc1a5231053572aa6b15aa60e6d2fd0568be49b6dc2e9",
        timeout_frames: 600,
    },
    BlarggCase {
        path: "testroms/nes/nes-test-roms/sprite_hit_tests_2005.10.05/11.edge_timing.nes",
        sha256: "5a7c121f6e76617be88a0a7035c0e402293be5c685c95b97190a8d70835736ab",
        timeout_frames: 600,
    },
];

/// Blargg 2005 sprite-overflow suite wired by `#604` (`corpus/testroms/nes.sha256`).
///
/// Uses Blargg's 2005 nametable + `$00F8` result protocol (`$00F8 == $01` and
/// ASCII `"PASSED"` rendered into nametable `$2000..$23C0`; `$02..` / `"FAILED"` on error).
const BLARGG_SPRITE_OVERFLOW_CASES: &[BlarggCase] = &[
    BlarggCase {
        path: "testroms/nes/nes-test-roms/sprite_overflow_tests/1.Basics.nes",
        sha256: "1a6782f63ccb3a3dd1aa6a24272036c9c3aa232c2d1ff0b21e872741a3ee4fe2",
        timeout_frames: 600,
    },
    BlarggCase {
        path: "testroms/nes/nes-test-roms/sprite_overflow_tests/2.Details.nes",
        sha256: "6405a7ff1042fe7a50d9bfe521e43460a3251799425bd3e1863b29b67e7cd587",
        timeout_frames: 600,
    },
    BlarggCase {
        path: "testroms/nes/nes-test-roms/sprite_overflow_tests/3.Timing.nes",
        sha256: "2252ec8fc35932b408f409ef9b6863edf084aa871fc10ad180b0ac4c2468ef8c",
        timeout_frames: 600,
    },
    BlarggCase {
        path: "testroms/nes/nes-test-roms/sprite_overflow_tests/4.Obscure.nes",
        sha256: "aebf2199344321465ae0d8dcd81f6c528c7f661f31f1814711365b4e573a8263",
        timeout_frames: 600,
    },
    BlarggCase {
        path: "testroms/nes/nes-test-roms/sprite_overflow_tests/5.Emulator.nes",
        sha256: "cf994454219696de82794f0b84f2bd63458444d12a1171c85bba8697ab94acb4",
        timeout_frames: 600,
    },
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
/// For `AccuracyCoin`, run its APU/DMA rows and record the displayed results
/// for initial and reload DMA, DMA abort, DMA overlap, and frame/DMC IRQ.
/// Also check the one-byte duplication row against the selected APU revision.
/// For `read_joy3`, follow the pad prompts and record the displayed outcomes.
/// Media verification alone provides no result for those rows.
#[test]
#[ignore = "requires $TOP_CORPUS_DIR/testroms/nes (read_joy3, AccuracyCoin)"]
fn verify_interactive_apu_suite_media() {
    for &(path, digest) in INTERACTIVE_APU_CASES {
        let _rom = load_verified(path, digest);
    }
}

fn read_nametable_ascii(sys: &System<Nes>) -> String {
    let mut out = String::new();
    for row in 0..30u16 {
        let mut line = String::new();
        for col in 0..32u16 {
            let tile = sys.peek_ppu(0x2000 + row * 32 + col);
            let ch = if (0x20..=0x7e).contains(&tile) {
                char::from(tile)
            } else {
                ' '
            };
            line.push(ch);
        }
        let trimmed = line.trim_end();
        if !trimmed.is_empty() {
            out.push_str(trimmed);
            out.push('\n');
        }
    }
    out
}

/// Runner for Blargg's 2005 sprite-hit and sprite-overflow ROMs.
///
/// These suites predate the `$6000` status protocol: they render printable ASCII
/// status text (`"PASSED"` or `"FAILED #N"`) directly into nametable `$2000..$23BF`,
/// store the numeric result code at zero-page `$00F8` (`$01` = pass, `$02+` = fail),
/// and halt in a tight loop.
fn run_blargg_2005_nametable_suite(cases: &[BlarggCase]) {
    for case in cases {
        let rom = load_verified(case.path, case.sha256);
        let mut config = NesConfig::new(NesConsoleProfile::Nes001);
        config.nrom_prg_ram = NromPrgRamPolicy::Always8KiB;
        let mut sys = System::<Nes>::nes_power_on(config, &rom, INSTANCE)
            .unwrap_or_else(|e| panic!("{}: power_on failed: {e}", case.path));
        let mut slot = sys.slot();

        let mut now = 0u64;
        let mut passed = false;
        let mut failed_code: Option<u8> = None;

        for _ in 0..case.timeout_frames {
            now += NTSC_FRAME_TICKS;
            assert_eq!(
                sys.run_until(&mut Play, Time::nes(now), &mut slot),
                RunOutcome::Reached(Time::nes(now))
            );

            let screen = read_nametable_ascii(&sys);
            let code_f8 = sys.peek_cpu(0x00f8);
            if screen.contains("PASSED") || code_f8 == 0x01 {
                passed = true;
                break;
            }
            if screen.contains("FAILED") || code_f8 >= 0x02 {
                failed_code = Some(code_f8);
                break;
            }
        }

        let screen = read_nametable_ascii(&sys);
        assert!(
            passed,
            "{} failed ($00F8={failed_code:?}):\n{screen}",
            case.path
        );
    }
}

#[test]
#[ignore = "requires $TOP_CORPUS_DIR/testroms/nes/nes-test-roms (ppu_vbl_nmi/rom_singles)"]
fn blargg_ppu_vbl_nmi_singles_pass_via_6000_protocol() {
    run_blargg_6000_suite(BLARGG_PPU_VBL_NMI_SINGLES);
}

#[test]
#[ignore = "requires $TOP_CORPUS_DIR/testroms/nes/nes-test-roms (ppu_vbl_nmi.nes; requires MMC1 #637)"]
fn blargg_ppu_vbl_nmi_multi_passes_via_6000_protocol() {
    run_blargg_6000_suite(BLARGG_PPU_VBL_NMI_MULTI);
}

#[test]
#[ignore = "requires $TOP_CORPUS_DIR/testroms/nes/nes-test-roms (ppu_open_bus, ppu_read_buffer)"]
fn blargg_ppu_open_bus_and_read_buffer_pass_via_6000_protocol() {
    run_blargg_6000_suite(BLARGG_PPU_BUS_AND_BUFFER_CASES);
}

#[test]
#[ignore = "requires $TOP_CORPUS_DIR/testroms/nes/nes-test-roms (sprite_hit_tests_2005.10.05)"]
fn blargg_sprite_hit_2005_suites_pass_via_nametable_protocol() {
    run_blargg_2005_nametable_suite(BLARGG_SPRITE_HIT_2005_CASES);
}

#[test]
#[ignore = "requires $TOP_CORPUS_DIR/testroms/nes/nes-test-roms (sprite_overflow_tests)"]
fn blargg_sprite_overflow_suites_pass_via_nametable_protocol() {
    run_blargg_2005_nametable_suite(BLARGG_SPRITE_OVERFLOW_CASES);
}

const HOLY_MAPPEREL_DISCRETE_CASES: &[(&str, &str)] = &[
    (
        "testroms/nes/holy-mapperel/testroms/M11_P64K_C64K_V.nes",
        "ce96c35263788dec062aed329d951b351415a48bd1681cd7c6eb7328a342c321",
    ),
    (
        "testroms/nes/holy-mapperel/testroms/M11_P64K_CR32K_V.nes",
        "17a5e37065b314bbddd9ba934db723d39b559d993014caf6f2d6de0d59c5663f",
    ),
    (
        "testroms/nes/holy-mapperel/testroms/M2_P128K_CR8K_V.nes",
        "c7e83755bd9adbb7c705ea9f29535442af7390444632f9f824fcf4c00632069b",
    ),
    (
        "testroms/nes/holy-mapperel/testroms/M2_P128K_V.nes",
        "81bd36f2a0aa1ce80e0dfae5a44cc16a1c3ed230b5f2ffdcaf9ac19945687bae",
    ),
    (
        "testroms/nes/holy-mapperel/testroms/M34_P128K_CR8K_H.nes",
        "cb00e7b0092000b272f1c5bc341038da45031d44993d1a1abde864b5eafb1d85",
    ),
    (
        "testroms/nes/holy-mapperel/testroms/M34_P128K_H.nes",
        "1b9efae66c5cc34bba56a3eab2b3f95f17b558b871c7df631000a7715bb8cc0c",
    ),
    (
        "testroms/nes/holy-mapperel/testroms/M3_P32K_C32K_H.nes",
        "499891c6d8c7a1e7631bdc601d9d624938842735f92fe1fda7b19ef9fae514b7",
    ),
    (
        "testroms/nes/holy-mapperel/testroms/M66_P64K_C16K_V.nes",
        "e62c4e897063fbf71e5bd3901dfb39fe04082150d0fb9291cc6756e08a688496",
    ),
    (
        "testroms/nes/holy-mapperel/testroms/M7_P128K.nes",
        "e4a63a3e290e7cf3eb8539d7144a4a26cc448dcc4c06d4e865642f6f10c13afb",
    ),
    (
        "testroms/nes/holy-mapperel/testroms/M7_P128K_CR8K.nes",
        "4aa0050f36ae17e17701506821e5147df5b843bcdf2827468fa9c66e4b7ac1ba",
    ),
];

/// Boot the pinned mapper fixtures and execute the initialization frames.
/// Mapper result screens are assessed during the consolidated corpus check.
#[test]
#[ignore = "requires $TOP_CORPUS_DIR/testroms/nes/holy-mapperel/testroms"]
fn holy_mapperel_discrete_fixtures_boot() {
    boot_holy_mapperel_fixtures(HOLY_MAPPEREL_DISCRETE_CASES);
}

fn boot_holy_mapperel_fixtures(cases: &[(&str, &str)]) {
    for &(path, digest) in cases {
        let rom = load_verified(path, digest);
        let mut system = System::<Nes>::nes_power_on_ines(NesConfig::ntsc(), &rom, INSTANCE)
            .unwrap_or_else(|error| panic!("{path}: {error}"));
        let target = Time::nes(3 * NTSC_FRAME_TICKS);
        assert_eq!(
            system.nes_run_until_video(&mut Play, target, &mut ()),
            RunOutcome::Reached(target),
            "{path}"
        );
    }
}

const HOLY_MAPPEREL_MMC3_CASES: &[(&str, &str)] = &[
    (
        "testroms/nes/holy-mapperel/testroms/M4_P128K.nes",
        "b145558f6d301fd294e3e7641a7a1c414d9f743b1f89aace324c61b72c082e36",
    ),
    (
        "testroms/nes/holy-mapperel/testroms/M4_P128K_CR32K.nes",
        "428387f3178e1b594f9932af1138e1c5f60f1e0b30ec2f89f5f3c142db1af72d",
    ),
    (
        "testroms/nes/holy-mapperel/testroms/M4_P128K_CR8K.nes",
        "edb301630dae50a8470c1fb914f436434a150c886d9537d072275b751a9b4125",
    ),
    (
        "testroms/nes/holy-mapperel/testroms/M4_P256K_C256K.nes",
        "278041824af3a0530d6a1367fa1a1d3bb544d2dd1e97ad8372673f7fe0379b17",
    ),
];

const MMC3_IRQ_CASES: &[(&str, &str, u8)] = &[
    (
        "testroms/nes/nes-test-roms/mmc3_irq_tests/1.Clocking.nes",
        "699d0644bd2b6ff4c9ba598c9609f4a3da536594b6363585b2caf82cf337ac88",
        0,
    ),
    (
        "testroms/nes/nes-test-roms/mmc3_irq_tests/2.Details.nes",
        "0af95238b69806c072c28aed0fa8ad812157dfee928a6c9cea8d5420268baade",
        0,
    ),
    (
        "testroms/nes/nes-test-roms/mmc3_irq_tests/3.A12_clocking.nes",
        "3b936e1079f12bdc5e55aa82def017ddc76fd79e3879ff0478d41ca718302e7c",
        0,
    ),
    (
        "testroms/nes/nes-test-roms/mmc3_irq_tests/4.Scanline_timing.nes",
        "3369e8f73a96ec97918c6c9440804a369a19256c57df91e62881555f21528894",
        0,
    ),
    (
        "testroms/nes/nes-test-roms/mmc3_irq_tests/5.MMC3_rev_A.nes",
        "6b662c2d08ee4094d89b6d1ddde330e47f81929fb642dc217b6e4c33f8926944",
        4,
    ),
    (
        "testroms/nes/nes-test-roms/mmc3_irq_tests/6.MMC3_rev_B.nes",
        "d8a2af42cdafe8046b36109e6f6ff71ca0d7f5d62c7d5953e0aa1d1828a86088",
        0,
    ),
    (
        "testroms/nes/nes-test-roms/mmc3_test_2/rom_singles/1-clocking.nes",
        "b06d8a97f0ca672be92c841d6af7d1e650696e86e9cc0cf6eeb90d67a6ab499b",
        0,
    ),
    (
        "testroms/nes/nes-test-roms/mmc3_test_2/rom_singles/2-details.nes",
        "e7af16c764b119e60effb7b1cfeec3dd8e2e657041283693cdbbeedb4081f1e3",
        0,
    ),
    (
        "testroms/nes/nes-test-roms/mmc3_test_2/rom_singles/3-A12_clocking.nes",
        "b375f15b9f9d372c8084b9c50928be9e41a3ac48be831ce82d203c18891433ad",
        0,
    ),
    (
        "testroms/nes/nes-test-roms/mmc3_test_2/rom_singles/4-scanline_timing.nes",
        "14a220b9d1272acc7a820ab38e9762a7cdf2d54c65e753be87f23dfcaf1bb845",
        0,
    ),
    (
        "testroms/nes/nes-test-roms/mmc3_test_2/rom_singles/5-MMC3.nes",
        "e0824123d60b83868dac1189b28250f8e10376a01be468a5a74aa59937cb32ca",
        0,
    ),
    (
        "testroms/nes/nes-test-roms/mmc3_test_2/rom_singles/6-MMC3_alt.nes",
        "56698b6918453d161a8d4e51f66e363d6966b054939c8176c53c401a6b55269b",
        4,
    ),
];

#[test]
#[ignore = "requires $TOP_CORPUS_DIR/testroms/nes/holy-mapperel/testroms"]
fn holy_mapperel_mmc3_fixtures_boot() {
    for &(path, digest) in HOLY_MAPPEREL_MMC3_CASES {
        let rom = load_verified(path, digest);
        let mut system = System::<Nes>::nes_power_on_ines(NesConfig::ntsc(), &rom, INSTANCE)
            .unwrap_or_else(|error| panic!("{path}: {error}"));
        let target = Time::nes(3 * NTSC_FRAME_TICKS);
        assert_eq!(
            system.nes_run_until_video(&mut Play, target, &mut ()),
            RunOutcome::Reached(target),
            "{path}"
        );
    }
}

/// Apply the target revision to a hash-verified fixture before booting it.
fn select_mmc3_revision(rom: &mut [u8], submapper: u8) {
    if submapper == 0 {
        return;
    }
    if rom[7] & 0x0c != 8 {
        // Promote the legacy fixture to NES 2.0 without changing its ROM chips.
        let chr_ram_shift = if rom[5] == 0 { 7 } else { 0 };
        let timing = rom[9] & 1;
        rom[7] = (rom[7] & 0xf3) | 8;
        rom[8..16].copy_from_slice(&[0, 0, 7, chr_ram_shift, timing, 0, 0, 0]);
    }
    rom[8] = (rom[8] & 0x0f) | (submapper << 4);
}

#[test]
#[ignore = "requires $TOP_CORPUS_DIR/testroms/nes/nes-test-roms (mmc3_irq_tests and mmc3_test_2)"]
fn blargg_mmc3_irq_fixtures_report_pass() {
    for &(path, digest, submapper) in MMC3_IRQ_CASES {
        let mut rom = load_verified(path, digest);
        select_mmc3_revision(&mut rom, submapper);
        let mut system = System::<Nes>::nes_power_on_ines(NesConfig::ntsc(), &rom, INSTANCE)
            .unwrap_or_else(|error| panic!("{path}: {error}"));
        let mut passed = false;
        for frame in 1..=600 {
            let target = Time::nes(frame * NTSC_FRAME_TICKS);
            assert_eq!(
                system.nes_run_until_video(&mut Play, target, &mut ()),
                RunOutcome::Reached(target),
                "{path}"
            );
            let signature = [0x6001, 0x6002, 0x6003].map(|addr| system.peek_cpu(addr));
            if signature == [0xde, 0xb0, 0x61] {
                let status = system.peek_cpu(0x6000);
                if status < 0x80 {
                    assert_eq!(status, 0, "{path}: {}", read_blargg_message(&system));
                    passed = true;
                    break;
                }
            } else {
                let screen = read_nametable_ascii(&system).to_ascii_uppercase();
                if screen.contains("PASSED") {
                    passed = true;
                    break;
                }
                assert!(!screen.contains("FAILED"), "{path}:\n{screen}");
            }
        }
        assert!(
            passed,
            "{path}: timed out\n{}",
            read_nametable_ascii(&system)
        );
    }
}

const HOLY_MAPPEREL_MMC1_CASES: &[(&str, &str)] = &[
    (
        "testroms/nes/holy-mapperel/testroms/M1_P128K.nes",
        "d02b15ed43c87141f5cbd728ebdddb54332c9c74959ae78667f6012439f00834",
    ),
    (
        "testroms/nes/holy-mapperel/testroms/M1_P128K_C128K.nes",
        "a3f520601c1cc92842f02b415b803d6b8c95bbf0c34ff6baaca34a79b127765b",
    ),
    (
        "testroms/nes/holy-mapperel/testroms/M1_P128K_C128K_S8K.nes",
        "2263d212fe9c8e857f89c846962e7e78f3ba885e1413644b94e50cfff65ecd08",
    ),
    (
        "testroms/nes/holy-mapperel/testroms/M1_P128K_C128K_W8K.nes",
        "f1d76578b70617d49440c123a30b40f5c6b4a53836aa50fb078c734bac8e0868",
    ),
    (
        "testroms/nes/holy-mapperel/testroms/M1_P128K_C32K.nes",
        "77f77f779720741185bc07442d16dee6b99856ab8ccdb20762cde17570d0e88e",
    ),
    (
        "testroms/nes/holy-mapperel/testroms/M1_P128K_C32K_S8K.nes",
        "c6101b411ee99f6b0c8e6ec0abe32b9fcfa5c32cef8017dd728bb3c992d16efd",
    ),
    (
        "testroms/nes/holy-mapperel/testroms/M1_P128K_C32K_W8K.nes",
        "3d330d32bb45d41ce6c9666b80f580ff2912444b44f833ee89d062794abdfe32",
    ),
    (
        "testroms/nes/holy-mapperel/testroms/M1_P128K_CR8K.nes",
        "0595f0896d71d6e54ad19b00a2cdfb6d1665e3166167a06935c5971105ed5793",
    ),
    (
        "testroms/nes/holy-mapperel/testroms/M1_P512K_CR8K_S32K.nes",
        "7db5b5191ce842d44a5a8cb132a58d7116741053d4bd0f8a5def832be80e655a",
    ),
    (
        "testroms/nes/holy-mapperel/testroms/M1_P512K_CR8K_S8K.nes",
        "c3f239ea8f2fa1023a272b5e1b5add884b583e79ffd6487771cc53a1f4566b5c",
    ),
    (
        "testroms/nes/holy-mapperel/testroms/M1_P512K_S32K.nes",
        "0d86aa1a48ce6dfac4e71a858797f6ab4969776d7b5c6cd06208e64382f31977",
    ),
    (
        "testroms/nes/holy-mapperel/testroms/M1_P512K_S8K.nes",
        "d9ae34427b0c73033426c5310f1bfa66ababf00567c9aa83267f8b23ebac9fcf",
    ),
];

/// Verify the mapper 1 media and execute its initialization frames.
#[test]
#[ignore = "requires $TOP_CORPUS_DIR/testroms/nes/holy-mapperel/testroms"]
fn holy_mapperel_mmc1_fixtures_boot() {
    boot_holy_mapperel_fixtures(HOLY_MAPPEREL_MMC1_CASES);
}

const HOLY_MAPPEREL_FME7_CASES: &[(&str, &str)] = &[
    (
        "testroms/nes/holy-mapperel/testroms/M69_P128K_C64K_S8K.nes",
        "c913e1e1c27df0f2cff0d31a1b4310626a77894bb2fdb1e8623f35827ecd153c",
    ),
    (
        "testroms/nes/holy-mapperel/testroms/M69_P128K_C64K_W8K.nes",
        "212497a73e3164d27b7b43227bc71abb529c07dae09602068761f983e9696f5b",
    ),
];

/// Boot the pinned mapper 69 fixtures through their initialization frames.
#[test]
#[ignore = "requires $TOP_CORPUS_DIR/testroms/nes/holy-mapperel/testroms"]
fn holy_mapperel_fme7_fixtures_boot() {
    for &(path, digest) in HOLY_MAPPEREL_FME7_CASES {
        let rom = load_verified(path, digest);
        let mut system = System::<Nes>::nes_power_on_ines(NesConfig::ntsc(), &rom, INSTANCE)
            .unwrap_or_else(|error| panic!("{path}: {error}"));
        let target = Time::nes(3 * NTSC_FRAME_TICKS);
        assert_eq!(
            system.nes_run_until_video(&mut Play, target, &mut ()),
            RunOutcome::Reached(target),
            "{path}"
        );
    }
}

const HOLY_MAPPEREL_LATCH_CASES: &[(&str, &str)] = &[
    (
        "testroms/nes/holy-mapperel/testroms/M9_P128K_C64K.nes",
        "19ab7c11d4b68a88e37d76d83c9076785fa87e68da4b21ab5a8f5cd32dac7696",
    ),
    (
        "testroms/nes/holy-mapperel/testroms/M10_P128K_C64K_S8K.nes",
        "adcb2f6e4b67795a99ea0515cf71e3ef30f1b37e5a42643048342e19a14b33b7",
    ),
    (
        "testroms/nes/holy-mapperel/testroms/M10_P128K_C64K_W8K.nes",
        "8fd3397559d50f36823ec1b4a15d4795cfa5a43d5334a463e45480cf894e4898",
    ),
];

/// Verify the pinned images and execute their initialization frames.
#[test]
#[ignore = "requires $TOP_CORPUS_DIR/testroms/nes/holy-mapperel/testroms"]
fn holy_mapperel_latch_fixtures_boot() {
    boot_holy_mapperel_fixtures(HOLY_MAPPEREL_LATCH_CASES);
}
