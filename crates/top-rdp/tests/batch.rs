// SPDX-License-Identifier: MPL-2.0
//! Horizontal-band batching of RDP lines over [`Workers`] (ADR-0068 §3.5, §5.2).

use core::sync::atomic::{AtomicUsize, Ordering::Relaxed};

use top_bus::work::{Job, Serial, Shuffled, Workers};
use top_rdp::{BandMemory, BatchQueue, Dram, Opcode, Pipeline, Prepared, TextureSource};

/// 64 KiB direct memory with per-halfword hidden bits.
#[derive(Clone, Eq, PartialEq)]
struct Mem {
    bytes: Vec<u8>,
    ninth: Vec<u8>,
}

impl Mem {
    fn new(size: usize) -> Self {
        Self {
            bytes: vec![0; size],
            ninth: vec![0; size / 2],
        }
    }
}

impl TextureSource for Mem {
    fn read(&mut self, address: u32) -> [u8; 8] {
        let mut out = [0u8; 8];
        let at = (address & 0xff_ffff) as usize;
        for (i, byte) in out.iter_mut().enumerate() {
            if let Some(&b) = self.bytes.get(at + i) {
                *byte = b;
            }
        }
        out
    }
}

impl Dram for Mem {
    fn read_half(&mut self, address: u32) -> (u16, u8) {
        let at = (address & 0xff_fffe) as usize;
        let word = u16::from_be_bytes([self.bytes[at], self.bytes[at + 1]]);
        (word, self.ninth[at >> 1])
    }

    fn write_half(&mut self, address: u32, value: u16, hidden: u8) {
        let at = (address & 0xff_fffe) as usize;
        self.bytes[at..at + 2].copy_from_slice(&value.to_be_bytes());
        self.ninth[at >> 1] = hidden & 3;
    }

    fn write_byte(&mut self, address: u32, value: u8, hidden: bool) {
        let at = (address & 0xff_ffff) as usize;
        self.bytes[at] = value;
        let bit = u8::from(hidden) << (1 - (at & 1));
        let mask = 1u8 << (1 - (at & 1));
        self.ninth[at >> 1] = (self.ninth[at >> 1] & !mask) | bit;
    }
}

impl BandMemory for Mem {
    fn can_slice(&self, start: u32, end: u32) -> bool {
        start <= end && (end as usize) <= self.bytes.len() && start & 1 == 0 && end & 1 == 0
    }

    fn read_band(&self, start: u32, bytes: &mut [u8], ninth: &mut [u8]) {
        let start = start as usize;
        bytes.copy_from_slice(&self.bytes[start..start + bytes.len()]);
        ninth.copy_from_slice(&self.ninth[start >> 1..(start >> 1) + ninth.len()]);
    }

    fn write_band(&mut self, start: u32, bytes: &[u8], ninth: &[u8]) {
        let start = start as usize;
        self.bytes[start..start + bytes.len()].copy_from_slice(bytes);
        self.ninth[start >> 1..(start >> 1) + ninth.len()].copy_from_slice(ninth);
    }
}

struct Counted {
    inner: Shuffled,
    batches: AtomicUsize,
    most: AtomicUsize,
}

impl Workers for Counted {
    fn width(&self) -> usize {
        self.inner.width()
    }

    fn run(&self, jobs: &mut [&mut Job<'_>]) {
        self.batches.fetch_add(1, Relaxed);
        self.most.fetch_max(jobs.len(), Relaxed);
        self.inner.run(jobs);
    }
}

/// Runs a command list line-by-line with the serial path.
fn run_serial(list: &[u64], init: &Mem) -> (Pipeline, Mem, u32) {
    let mut mem = init.clone();
    let mut pipe = Pipeline::default();
    let mut prepared = Prepared::default();
    let mut clocks = 0;
    let mut rest = list;
    while let Some(&word) = rest.first() {
        let len = Opcode::decode(word).words();
        let (words, next) = rest.split_at(len);
        clocks += pipe.begin(words, &mut mem);
        while let Some(c) = pipe.line(&mut mem, &mut prepared) {
            clocks += c;
        }
        rest = next;
    }
    (pipe, mem, clocks)
}

/// Runs a command list line-by-line through [`BatchQueue`], optionally
/// settling at `cut_lines` lines to check mid-primitive cuts.
fn run_batched(
    list: &[u64],
    init: &Mem,
    workers: &dyn Workers,
    cut_lines: Option<usize>,
) -> (Pipeline, Mem, u32) {
    let mut mem = init.clone();
    let mut pipe = Pipeline::default();
    let mut prepared = Prepared::default();
    let mut batch = BatchQueue::new();
    let mut clocks = 0;
    let mut drawn = 0usize;
    let mut rest = list;
    while let Some(&word) = rest.first() {
        let len = Opcode::decode(word).words();
        let (words, next) = rest.split_at(len);
        clocks += pipe.begin_queued(words, &mut mem, &mut batch, workers);
        while let Some(c) = pipe.line_queued(&mut mem, &mut prepared, &mut batch, workers) {
            clocks += c;
            drawn += 1;
            if cut_lines == Some(drawn) {
                batch.flush(&mut pipe.rasterizer, &mut mem, workers);
            }
        }
        rest = next;
    }
    batch.flush(&mut pipe.rasterizer, &mut mem, workers);
    (pipe, mem, clocks)
}

const fn fill_rect(left: u64, top: u64, right: u64, bottom: u64) -> u64 {
    0x36 << 56 | right << 44 | bottom << 32 | left << 12 | top
}

/// Builds a command list exercising Fill, `OneCycle` (with Z, alpha dither,
/// noise, AA, blending), `TwoCycle` (fog), TMEM reload mid-batch, and an
/// in-order fallback (carried combiner).
fn mixed_list() -> Vec<u64> {
    // 64x64 16-bit colour image at 0x0000 (8 KiB) and 16-bit depth at 0x2000 (8 KiB).
    let color_img = 0x3f << 56 | 2 << 51 | 63 << 32;
    let depth_img = 0x3e << 56 | 0x2000;
    let tex_img = 0x3d << 56 | 2 << 51 | 15 << 32 | 0x4000;
    let scissor = 0x2d << 56 | (64 << 2) << 12 | (64 << 2);
    let fill_mode = 0x2f << 56 | 3 << 52;
    let fill_color_z = 0x37 << 56 | 0xfffc_fffc;
    let fill_color_bg = 0x37 << 56 | 0x001f_001f;
    let prim_color = 0x3a << 56 | 0xe040_20c0;
    let env_color = 0x3b << 56 | 0x20c0_e0ff;
    let blend_color = 0x39 << 56 | 0x8080_8040;
    let fog_color = 0x38 << 56 | 0x3050_70a0;
    let prim_depth = 0x2e << 56 | 0x1000 << 16 | 0x0020;

    // One-cycle mode: AA + IMAGE_READ + Z_COMPARE + Z_UPDATE + FORCE_BLEND + Z_SOURCE + noise dither.
    let one_cycle_mode = 0x2f << 56
        | (1 << 40) // noise colour dither
        | (1 << 36) // noise alpha dither
        | (1 << 22) // blend0: P*A + M*(1-A)
        | (1 << 14) // FORCE_BLEND
        | (1 << 6)  // IMAGE_READ
        | (1 << 5)  // Z_UPDATE
        | (1 << 4)  // Z_COMPARE
        | (1 << 3)  // ANTIALIAS
        | (1 << 2); // Z_SOURCE
    // Combiner: (NOISE - ENV) * PRIM_ALPHA + PRIM, alpha = PRIM.
    // 1-cycle uses cycle-1 selectors: color_a1=7(noise), color_b1=5(env), color_c1=10(prim_a), color_d1=3(prim)
    let combine_one = 0x3c << 56
        | (7u64 << 37) // COLOR_A_1 = NOISE
        | (5u64 << 24) // COLOR_B_1 = ENV
        | (10u64 << 32) // COLOR_C_1 = PRIM_ALPHA
        | (3u64 << 6) // COLOR_D_1 = PRIM
        | 3u64; // ALPHA_D_1 = PRIM

    // Two-cycle mode: cycle0 fog (P*fog_a + fog*(1-fog_a)), cycle1 blend (P*A + M*(1-A)).
    let two_cycle_mode = 0x2f << 56
        | (1 << 52) // TwoCycle
        | (1 << 26) | (3 << 22) // blend0: P*fog_a + fog*(1-fog_a) (no memory!)
        | (1 << 20) // blend1: P*A + M*(1-A)
        | (1 << 14) // FORCE_BLEND
        | (1 << 6)  // IMAGE_READ
        | (1 << 5)  // Z_UPDATE
        | (1 << 4)  // Z_COMPARE
        | (1 << 3)  // ANTIALIAS
        | (1 << 2); // Z_SOURCE
    // Two-cycle combiner: cycle0 = PRIM (no COMBINED!), cycle1 = COMBINED + ENV.
    let combine_two = 0x3c << 56
        | (3u64 << 15) // COLOR_D_0 = PRIM
        | (3u64 << 9)  // ALPHA_D_0 = PRIM
        | (5u64 << 6); // COLOR_D_1 = ENV (COLOR_A_1 = 0 = COMBINED, ALPHA_D_1 = 0 = COMBINED)

    // Carried combiner (forces in-order fallback mid-list): cycle1 reads COMBINED in 1-cycle!
    let combine_carried = 0x3c << 56;

    // SetTile + LoadTile (loads from 0x4000, outside colour/depth).
    let set_tile = 0x35 << 56 | (2 << 51) | (2 << 41);
    let load_tile = 0x34 << 56 | (15 << 2) << 12 | (15 << 2);

    vec![
        // Clear Z buffer via Fill mode on depth address.
        0x3f << 56 | 2 << 51 | 63 << 32 | 0x2000,
        scissor,
        fill_mode,
        fill_color_z,
        fill_rect(0, 0, 63 << 2, 63 << 2),
        // Switch to colour buffer and fill background.
        color_img,
        depth_img,
        fill_color_bg,
        fill_rect(0, 0, 63 << 2, 63 << 2),
        // Load texture mid-batch.
        tex_img,
        set_tile,
        load_tile,
        // Draw 1-cycle blended + Z rectangle covering 48x48 = 2304 pixels (>= MIN_SPLIT_PIXELS).
        prim_color,
        env_color,
        blend_color,
        fog_color,
        prim_depth,
        one_cycle_mode,
        combine_one,
        fill_rect(4 << 2, 4 << 2, 52 << 2, 52 << 2),
        // Draw 2-cycle fogged rectangle overlapping the first one.
        two_cycle_mode,
        combine_two,
        fill_rect(10 << 2, 10 << 2, 58 << 2, 58 << 2),
        // In-order fallback (combiner reads carried COMBINED in 1-cycle).
        one_cycle_mode,
        combine_carried,
        fill_rect(12 << 2, 12 << 2, 30 << 2, 30 << 2),
        // Another parallel primitive after the in-order fallback.
        combine_one,
        fill_rect(8 << 2, 8 << 2, 56 << 2, 56 << 2),
        // SyncFull settles.
        0x29 << 56,
    ]
}

#[test]
fn bands_match_serial_for_1_2_and_16_shuffled_jobs() {
    let mut init = Mem::new(64 * 1024);
    for (i, b) in init.bytes[0x4000..0x5000].iter_mut().enumerate() {
        *b = u8::try_from(i & 0xff)
            .unwrap()
            .wrapping_mul(37)
            .wrapping_add(11);
    }
    let list = mixed_list();
    let (exp_pipe, exp_mem, exp_clocks) = run_serial(&list, &init);

    // Serial through BatchQueue.
    let (pipe, mem, clocks) = run_batched(&list, &init, &Serial, None);
    assert_eq!(clocks, exp_clocks);
    assert!(
        mem == exp_mem,
        "Serial through BatchQueue differed in memory"
    );
    assert_eq!(
        pipe, exp_pipe,
        "Serial through BatchQueue differed in pipeline"
    );

    for width in [1, 2, 16] {
        let workers = Counted {
            inner: Shuffled { seed: 5, width },
            batches: AtomicUsize::new(0),
            most: AtomicUsize::new(0),
        };
        let (pipe, mem, clocks) = run_batched(&list, &init, &workers, None);
        assert_eq!(clocks, exp_clocks, "width {width}");
        assert!(mem == exp_mem, "width {width} memory differed");
        assert_eq!(pipe, exp_pipe, "width {width} pipeline differed");
        assert!(workers.batches.into_inner() >= 2, "width {width}");
        assert_eq!(workers.most.into_inner(), width, "width {width}");
    }
}

#[test]
fn mid_primitive_cut_matches_serial_byte_for_byte() {
    let init = Mem::new(64 * 1024);
    let list = mixed_list();
    let (exp_pipe, exp_mem, exp_clocks) = run_serial(&list, &init);

    let workers = Shuffled { seed: 17, width: 8 };
    for cut in [1, 15, 75, 130, 175] {
        let (pipe, mem, clocks) = run_batched(&list, &init, &workers, Some(cut));
        assert_eq!(clocks, exp_clocks, "cut {cut}");
        assert!(mem == exp_mem, "cut {cut} memory differed");
        assert_eq!(pipe, exp_pipe, "cut {cut} pipeline differed");
    }
}

#[test]
fn tmem_load_reading_queued_framebuffer_settles_first() {
    let init = Mem::new(64 * 1024);
    // Draw into 0x0000, then LoadTile FROM 0x0000 into TMEM — must settle first!
    let list = [
        0x3f << 56 | 2 << 51 | 63 << 32, // SetColorImage 0x0000
        0x2d << 56 | (64 << 2) << 12 | (64 << 2),
        0x2f << 56 | 3 << 52, // Fill
        0x37 << 56 | 0x1234_5678,
        fill_rect(0, 0, 63 << 2, 63 << 2),
        0x3d << 56 | 2 << 51 | 63 << 32,    // SetTextureImage 0x0000!
        0x35 << 56 | (2 << 51) | (4 << 41), // SetTile
        0x34 << 56 | (15 << 2) << 12 | (15 << 2), // LoadTile from 0x0000!
    ];
    let (exp_pipe, exp_mem, _) = run_serial(&list, &init);
    let workers = Shuffled { seed: 9, width: 4 };
    let (pipe, mem, _) = run_batched(&list, &init, &workers, None);
    assert!(mem == exp_mem, "memory differed");
    assert_eq!(pipe, exp_pipe, "tmem must see settled framebuffer bytes");
    // Verify TMEM actually received the fill pattern, not zeroes.
    assert!(pipe.tmem.bytes.iter().any(|&b| b != 0));
}
