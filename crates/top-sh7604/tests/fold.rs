// SPDX-License-Identifier: MPL-2.0
use top_bus::{Access, AsyncIn, Bus, Cycle, CycleStatus, Finish, Limit, Master, SampleAt, Timing};
use top_sh7604::{
    Config, FetchMask, Inputs, ProcessorRequest, ProcessorTime, Sh7604,
    isa::{IsaHypotheses, Registers},
};
use top_state::{Pod, Put, Stateful, scalar_hash};
#[path = "fold/block.rs"]
mod block;
struct Bytes(Vec<u8>);
impl Put for Bytes {
    fn put(&mut self, data: &[u8]) {
        self.0.extend_from_slice(data);
    }
}
const CONFIG: Config = Config {
    master: 1,
    stopped_mac_reads: true,
    io_bus_wait: false,
    frt_access_clocks: [11; 4],
    standby_wake_clocks: [0; 8],
    isa: IsaHypotheses {
        reverse_mac_bus: false,
        macw_overflow_flag: false,
        untaken_slot: false,
    },
    load_source_stalls: false,
    early_mac: false,
    rte_id_stall: false,
    purge_resets_lru: false,
    purge_read: None,
    array_mirrors: false,
    prefetch: false,
    rte_overrun: false,
    no_branch_overrun: false,
    split_slot: false,
    squash_redirect_fetch: false,
    external_vectors: false,
    resample_vector: false,
    manual_reset: true,
    warm_restart_vectors: false,
    watchdog_pin: false,
    serial_link: true,
    external_break: false,
    odd_vectors: [64, 65, 66, 67, 68, 69, 70, 71],
    irl_samples: std::num::NonZeroU8::MIN,
    divide_floor: false,
    divide_partial: [0; 2],
};
const REGS: Registers = Registers {
    r: [0; 16],
    pc: 0,
    sr: 0,
    pr: 0,
    gbr: 0,
    vbr: 0,
    mach: 0,
    macl: 0,
};
const INPUTS: Inputs = Inputs {
    external_break: Inputs::BREAK_LOW,
    reset: AsyncIn {
        level: 0,
        edge_id: 0,
        since: 0,
        released: None,
    },
    nmi: Inputs::NMI_HIGH,
    irl: top_bus::Received {
        level: 15,
        since: 0,
        edge_id: 0,
    },
};
#[derive(Clone)]
struct Ram {
    bytes: [u8; 1024],
    defer: bool,
    pending: Option<ProcessorRequest>,
    cycles: usize,
}
impl Ram {
    fn program(words: &[u16], defer: bool) -> Self {
        let mut bus = Self {
            bytes: [0; 1024],
            defer,
            pending: None,
            cycles: 0,
        };
        bus.bytes[0..4].copy_from_slice(&128_u32.to_be_bytes());
        bus.bytes[4..8].copy_from_slice(&1024_u32.to_be_bytes());
        for (i, word) in words.iter().enumerate() {
            bus.bytes[128 + 2 * i..130 + 2 * i].copy_from_slice(&word.to_be_bytes());
        }
        bus
    }
    fn commit(&mut self, r: ProcessorRequest) -> Cycle {
        let mut data = 0;
        let val = r.data.to_be_bytes();
        let len = r.size as usize;
        for (i, byte) in val[4 - len..].iter().enumerate() {
            let addr = (r.addr as usize + i) & 1023;
            if r.kind.is_write() {
                self.bytes[addr] = *byte;
            }
            data = (data << 8) | u32::from(self.bytes[addr]);
        }
        self.cycles += 1;
        Cycle {
            grant: r.request.edge,
            effect: r.request.edge + 7,
            end: r.request.edge + 14,
            sample: SampleAt::None,
            data,
            status: CycleStatus::Ok,
        }
    }
}
impl Bus<ProcessorTime> for Ram {
    fn until(&self) -> u64 {
        u64::MAX
    }
    fn charge(&mut self, n: u16) -> u32 {
        u32::from(n)
    }
    fn abandon(&mut self, _: u8, at: u64) -> u64 {
        self.pending = None;
        at
    }
    fn dismiss(&mut self, _: u8, _: u64) {}
    fn granted(&self, _: u8, seq: u32) -> bool {
        self.pending.is_some_and(|r| r.seq == seq)
    }
    fn cycle(&mut self, r: &ProcessorRequest) -> Access {
        if self.defer {
            assert!(self.pending.replace(*r).is_none());
            Access::Granted(Timing {
                grant: r.request.edge,
                sample: SampleAt::None,
                effect: Some(r.request.edge + 7),
                end: Some(r.request.edge + 14),
            })
        } else {
            Access::Done(self.commit(*r))
        }
    }
    fn finish(&mut self, _: u8, seq: u32) -> Finish {
        let r = self.pending.take().unwrap();
        assert_eq!(r.seq, seq);
        Finish::Done(self.commit(r))
    }
}
fn chip(cache: bool) -> Sh7604 {
    chip_with(CONFIG, cache)
}
fn chip_with(config: Config, cache: bool) -> Sh7604 {
    let mut cpu = Sh7604::new(config, [0; 4], REGS);
    let mut s = *cpu.state();
    s.cache.configure(u8::from(cache));
    cpu.load_scalars(&s);
    cpu
}
fn step(cpu: &mut Sh7604, bus: &mut Ram, steps: u32) {
    cpu.run(
        bus,
        &INPUTS,
        Limit {
            until: u64::MAX,
            steps,
        },
    );
}
// The copy keeps the source's hypotheses.
fn copy_chip(cpu: &Sh7604) -> Sh7604 {
    let mut copy = Sh7604::new(*cpu.config(), [0; 4], REGS);
    let mut image = *cpu.state();
    cpu.save_scalars(&mut image);
    let mut wire = Bytes(Vec::new());
    image.put(&mut wire);
    let mut decoded = *copy.state();
    decoded.get(&mut wire.0.as_slice()).unwrap();
    image = decoded;
    Sh7604::validate(&image, cpu.config()).unwrap();
    copy.validate_attachments(&image).unwrap();
    copy.load_scalars(&image);
    copy.blocks_mut(|block| assert!(block.write(0, cpu.cache_data())));
    copy
}
/// A reloaded copy on the same board, which connects its mask again.
fn copy_masked(cpu: &Sh7604, mask: Option<FetchMask>) -> Sh7604 {
    let mut copy = copy_chip(cpu);
    copy.set_fetch_mask(mask);
    copy
}
/// The same, on the general loop.
fn general_copy(cpu: &Sh7604, mask: Option<FetchMask>) -> Sh7604 {
    let mut copy = copy_masked(cpu, mask);
    copy.set_fast_paths(false);
    copy
}
fn cipher(key: [u32; 2], addr: u32) -> u16 {
    ((addr ^ key[0]).wrapping_mul(key[1]) >> 16) as u16
}
/// Every bit of the address takes part.
const ADDRESS_MASK: FetchMask = FetchMask {
    key: [0x5a31_c7e4, 0x9e37_79b1],
    word: cipher,
};
/// The mask follows the word's place on the test bus, which wraps at 1 KiB. A
/// stored program is then the same program at each of its aliases.
const PLACE_MASK: FetchMask = FetchMask {
    key: [0x5a31_c7e4, 0x9e37_79b1],
    word: |key, addr| cipher(key, addr & 1023),
};
/// As `PLACE_MASK`, but address bit 10 flips bit 1 of each word, so that one
/// line of bytes holds two known programs.
const ALIAS_MASK: FetchMask = FetchMask {
    key: [0x5a31_c7e4, 0x9e37_79b1],
    word: |key, addr| cipher(key, addr & 1023) ^ ((addr >> 9) & 2) as u16,
};
fn enciphered(mask: FetchMask, addr: u32, code: u32) -> u32 {
    code ^ (u32::from((mask.word)(mask.key, addr)) * 0x1_0001)
}
/// Encipher the longwords in place. Zeros count as code too.
fn encipher(bus: &mut Ram, mask: FetchMask, places: std::ops::Range<u32>) {
    for addr in places.step_by(4) {
        let at = addr as usize;
        let code = u32::from_be_bytes(bus.bytes[at..at + 4].try_into().unwrap());
        bus.bytes[at..at + 4].copy_from_slice(&enciphered(mask, addr, code).to_be_bytes());
    }
}

#[test]
fn local_reset_fill_and_timer_match_after_each_restore() {
    for io_bus_wait in [false, true] {
        let config = Config {
            io_bus_wait,
            frt_access_clocks: [3, 5, 9, 12],
            ..CONFIG
        };
        let mut continuous = Sh7604::new(config, [0; 4], REGS);
        let mut reloaded = Sh7604::new(config, [0; 4], REGS);
        for cpu in [&mut continuous, &mut reloaded] {
            cpu.set_fast_paths(false);
            let mut s = *cpu.state();
            s.cache.configure(1);
            s.regs.r[1] = 0xffff_fe10; // TIER
            s.regs.r[2] = 8;
            cpu.load_scalars(&s);
        }
        // MOV.B R2,@R1 / MOV.B @R1,R3 / SLEEP
        let program = Ram::program(&[0x2120, 0x6310, 0x001b, 0x0009], true);
        let mut original = ProbedRam::new(program.clone(), 0);
        let mut resumed = ProbedRam::new(program, 0);
        let mut beats = Vec::new();
        let mut timer = Vec::new();
        let limit = Limit {
            steps: 1,
            until: 1024,
        };
        for _ in 0..128 {
            let stop = continuous.run(&mut original, &INPUTS, limit);
            assert_eq!(reloaded.run(&mut resumed, &INPUTS, limit), stop);
            assert_eq!(continuous.now(), reloaded.now());
            assert_eq!(original.probes, resumed.probes);
            assert_eq!(continuous.dormant_deadline(), reloaded.dormant_deadline());
            assert_eq!(continuous.cache_data(), reloaded.cache_data());
            let expected = original.ram.pending;
            assert_eq!(resumed.ram.pending, expected);
            if let Some(req) = expected {
                if let Some(beat) = reloaded.state().fill_beat() {
                    beats.push((req.addr, beat));
                }
                if req.addr == 0xffff_fe10 {
                    timer.push(req.kind);
                }
                assert_eq!(reloaded.state().pending_transfers()[0].unwrap().req, req);
                reloaded = copy_chip(&reloaded);
                reloaded.set_fast_paths(false);
            }
            if stop == top_bus::Stop::Dormant {
                break;
            }
        }
        assert_eq!(continuous.retired(), 3);
        assert_eq!(reloaded.state().regs.r[3], 9);
        assert_eq!(&beats[..4], &[(4, 0), (8, 1), (12, 2), (0, 3)]);
        assert_eq!(&beats[4..8], &[(132, 0), (136, 1), (140, 2), (128, 3)]);
        if io_bus_wait {
            assert_eq!(
                timer,
                [top_bus::CycleKind::IoWrite, top_bus::CycleKind::IoRead]
            );
        } else {
            assert!(timer.is_empty());
        }
        continuous.frt_capture(false, 1024);
        reloaded.frt_capture(false, 1024);
        for cpu in [&continuous, &reloaded] {
            assert_eq!(cpu.state().peripherals.frt_count_capture(), (18, 18));
        }
    }
}

#[test]
fn dma_preserves_grants_and_local_time_of_the_next_beat_after_restore() {
    // Load SAR0, DAR0, TCR0, CHCR0 and DMAOR, then sleep until a pin edge.
    let mut bus = Ram::program(&[0x2122, 0x2342, 0x2562, 0x2782, 0x2962, 0x001b], false);
    bus.bytes[256..260].copy_from_slice(&0x1357_9bdf_u32.to_be_bytes());
    let mut cpu = Sh7604::new(CONFIG, [0; 4], REGS);
    cpu.set_fast_paths(false);
    let mut s = *cpu.state();
    s.regs.r[1..=9].copy_from_slice(&[
        0xffff_ff80,
        256,
        0xffff_ff84,
        512,
        0xffff_ff88,
        1,
        0xffff_ff8c,
        0x861,
        0xffff_ffb0,
    ]);
    cpu.load_scalars(&s);
    let mut limit = Limit {
        steps: 128,
        until: 2048,
    };
    assert_eq!(cpu.run(&mut bus, &INPUTS, limit), top_bus::Stop::Dormant);
    bus.defer = true;
    cpu.sample_dreq(0, true, 2048);
    assert_eq!(cpu.next_dma_start(0), Some(2069));
    limit.steps = 1;
    limit.until = 2076;
    for (addr, edge) in [(256, 2076), (512, 2090)] {
        cpu.run_dma_at(&mut bus, 2, limit, 2076);
        assert_eq!(bus.pending, None);
        limit.until = edge + 1;
        cpu.run_dma_at(&mut bus, 2, limit, 2076);
        let req = bus.pending.unwrap();
        assert_eq!((req.addr, req.request), (addr, ProcessorTime { edge }));
        cpu = copy_chip(&cpu);
        let pending = cpu.state().pending_transfers()[1].unwrap();
        assert!(pending.granted);
        assert_eq!(pending.req, req);
        limit.until = edge + 14;
        cpu.run_dma_at(&mut bus, 2, limit, 2076);
    }
    assert_eq!(&bus.bytes[512..516], &[0x13, 0x57, 0x9b, 0xdf]);
    assert_eq!(cpu.next_dma_start(0), None);
}

#[test]
fn spec_derived_every_cut_resumes_same_stream_and_cache() {
    // MAC.L @R1+,@R1+ followed by a delayed loop. Cut every grant and result.
    let mut bus = Ram::program(&[0x011f, 0x7001, 0xaffc, 0x0009], true);
    let mut cpu = chip(true);
    let mut s = *cpu.state();
    s.regs.r[1] = 256;
    cpu.load_scalars(&s);
    for i in 256_usize..512 {
        bus.bytes[i] = i.to_le_bytes()[0];
    }
    for _ in 0..256 {
        let mut saved = copy_chip(&cpu);
        let mut restored_bus = bus.clone();
        step(&mut cpu, &mut bus, 1);
        step(&mut saved, &mut restored_bus, 1);
        assert_eq!(hash(&cpu), hash(&saved));
        assert_eq!(bus.pending, restored_bus.pending);
        assert_eq!(bus.bytes, restored_bus.bytes);
        assert_eq!(cpu.cache_data(), saved.cache_data());
    }
    assert!(cpu.state().regs.r[1] > 256);
    assert!(cpu.retired() > 12);
}
#[test]
fn manual_illegal_slot_stacks_latched_target_and_old_sr() {
    let mut bus = Ram::program(&[0xa002, 0xffff], true);
    bus.bytes[24..28].copy_from_slice(&256_u32.to_be_bytes());
    bus.bytes[256..258].copy_from_slice(&0x001b_u16.to_be_bytes());
    let mut cpu = chip(false);
    step(&mut cpu, &mut bus, 128);
    assert_eq!(cpu.state().regs.pc, 258);
    assert_eq!(&bus.bytes[1016..], &[0, 0, 0, 136, 0, 0, 0, 240]);
}
#[test]
fn spec_derived_random_stream_split_invariance() {
    for seed in 1..=32_u32 {
        let mut x = seed;
        let words = std::array::from_fn::<_, 128, _>(|_| {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            u16::from_be_bytes(x.to_be_bytes()[..2].try_into().unwrap())
        });
        let mut bus = Ram::program(&words, true);
        let mut cpu = chip(seed & 1 == 0);
        let mut s = *cpu.state();
        for reg in &mut s.regs.r {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            *reg = x;
        }
        s.regs.sr = x & 0x3f3;
        s.regs.gbr = x.rotate_left(5);
        s.regs.mach = x;
        s.regs.macl = !x;
        cpu.load_scalars(&s);
        let mut copy = copy_chip(&cpu);
        let mut peer = bus.clone();
        step(&mut cpu, &mut bus, 512);
        for _ in 0..512 {
            step(&mut copy, &mut peer, 1);
        }
        assert_eq!(hash(&cpu), hash(&copy));
        assert_eq!(cpu.cache_data(), copy.cache_data());
        assert_eq!(bus.bytes, peer.bytes);
    }
}
#[test]
fn fast_paths_match_at_random_cuts() {
    compare_random_programs(None);
}
#[test]
fn masked_fast_paths_match_at_random_cuts() {
    compare_random_programs(Some(ADDRESS_MASK));
}
fn compare_random_programs(mask: Option<FetchMask>) {
    let seeds: u32 = std::env::var("SH2_FUZZ_SEEDS")
        .map_or(32, |value| value.parse().expect("SH2_FUZZ_SEEDS count"));
    assert!(seeds > 0);
    for seed in 1..=seeds {
        let mut x = seed;
        let words = std::array::from_fn::<_, 128, _>(|_| {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            u16::from_be_bytes(x.to_be_bytes()[..2].try_into().unwrap())
        });
        let mut bus = Ram::program(&words, seed & 2 == 0);
        let mut cpu = chip(seed & 1 == 0);
        cpu.set_fetch_mask(mask);
        // Complete the reset vector pair before installing random registers.
        step(&mut cpu, &mut bus, 2);
        let mut s = *cpu.state();
        for reg in &mut s.regs.r {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            *reg = x;
        }
        s.regs.sr = x & 0x3f3;
        s.regs.gbr = x.rotate_left(5);
        s.regs.mach = x;
        s.regs.macl = !x;
        cpu.load_scalars(&s);
        let mut copy = general_copy(&cpu, mask);
        let mut peer = bus.clone();
        let mut nmi = INPUTS.nmi;
        for cut in 0..32 {
            if cut % 8 == 7 {
                copy = general_copy(&copy, mask);
            }
            for core in [&mut cpu, &mut copy] {
                core.frt_capture(cut & 1 == 0, core.now());
                core.serial_receive_bit(x.rotate_right(cut) & 1 != 0);
            }
            let high = seed & 4 == 0 || cut % 9 != 0;
            if nmi.level != u8::from(high) {
                nmi.level = u8::from(high);
                nmi.since = cpu.now();
                nmi.edge_id += u64::from(high == cpu.nmi_rising());
            }
            let inputs = Inputs {
                nmi,
                irl: top_bus::Received {
                    level: if seed & 8 == 0 {
                        15
                    } else {
                        (x.rotate_left(cut) & 15) as u8
                    },
                    since: cpu.now(),
                    edge_id: cut.into(),
                },
                ..INPUTS
            };
            let limit = Limit {
                until: u64::MAX,
                steps: 1 + x.rotate_right(cut) % 32,
            };
            let stop = cpu.run(&mut bus, &inputs, limit);
            assert_eq!(stop, copy.run(&mut peer, &inputs, limit));
            assert_eq!(hash(&cpu), hash(&copy));
            assert_eq!(cpu.cache_data(), copy.cache_data());
            assert_eq!(bus.bytes, peer.bytes);
            assert_eq!(bus.pending, peer.pending);
        }
    }
}
/// One step of the generator shared by the program and its registers.
fn lcg(x: &mut u32) -> u32 {
    *x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    *x >> 8
}
/// Mostly legal code that keeps running: register forms, loads and stores
/// through R8 to R11 (aligned pointers into the bus RAM, in several address
/// spaces), short branches with slots, the multiplier and SR, GBR and MAC
/// transfers. Random words alone fall into exception entry within a few
/// instructions and almost never reach the drained path.
#[allow(clippy::too_many_lines, clippy::many_single_char_names)]
fn legal_program(x: &mut u32) -> [u16; 128] {
    const REGISTER: [u16; 40] = [
        0x300c, 0x3008, 0x2009, 0x200b, 0x200a, 0x2008, 0x6007, 0x6003, 0x3000, 0x3002, 0x3003,
        0x3006, 0x3007, 0x4011, 0x4015, 0x4010, 0x4000, 0x4001, 0x4021, 0x4004, 0x4005, 0x4024,
        0x4025, 0x4008, 0x4018, 0x4028, 0x4009, 0x600c, 0x600f, 0x6009, 0x600b, 0x600a, 0x300e,
        0x300a, 0x300f, 0x3004, 0x2007, 0x0029, 0x200d, 0x600e,
    ];
    const FIXED: [u16; 5] = [0x0019, 0x0008, 0x0018, 0x0009, 0x0028];
    const LOAD: [u16; 4] = [0x6002, 0x6001, 0x6000, 0x6006];
    const STORE: [u16; 4] = [0x2002, 0x2001, 0x2000, 0x2006];
    const PRODUCT: [u16; 7] = [0x0007, 0x200f, 0x200e, 0x300d, 0x3005, 0x000f, 0x400f];
    const TRANSFER: [u16; 12] = [
        0x0002, 0x0012, 0x001a, 0x000a, 0x002a, 0x401a, 0x400a, 0x401e, 0x4022, 0x4026, 0x4012,
        0x4016,
    ];
    std::array::from_fn(|_| {
        let r = lcg(x);
        let n = ((r >> 4) & 7) as u16;
        let m = ((r >> 7) & 7) as u16;
        let p = 8 + ((r >> 10) & 3) as u16;
        let q = 8 + ((r >> 12) & 3) as u16;
        let pick = (r >> 14) as usize;
        let imm = ((r >> 16) & 255) as u16;
        match r % 100 {
            0..=39 => {
                let word = REGISTER[pick % 40];
                // Rn alone in the 0x4nnn shifts and compares, and in MOVT.
                let rm = if word >> 12 == 4 || word == 0x0029 {
                    0
                } else {
                    m << 4
                };
                word | (n << 8) | rm
            }
            40..=47 => [0x7000, 0xe000][pick % 2] | (n << 8) | imm,
            48..=49 => FIXED[pick % 5],
            50..=61 => LOAD[pick % 4] | (n << 8) | (p << 4),
            62..=64 => 0x5000 | (n << 8) | (p << 4) | (imm & 3),
            65..=67 => [0xd000, 0x9000][pick % 2] | (n << 8) | (imm & 15),
            68..=75 => STORE[pick % 4] | (p << 8) | (m << 4),
            76..=77 => 0x1000 | (p << 8) | (m << 4) | (imm & 3),
            78..=79 => [0xc600, 0xc200, 0xc500, 0xc100][pick % 4] | (imm & 3),
            // Short branches: forward over a few words, or back into a loop.
            80..=87 => {
                let disp = if imm & 0x80 == 0 {
                    imm & 3
                } else {
                    0xfc | (imm & 3)
                };
                [0x8900, 0x8b00, 0x8d00, 0x8f00][pick % 4] | disp
            }
            88..=89 => 0xa000 | (imm & 3),
            90 => [0xb001, 0x000b][pick % 2],
            91..=93 => {
                let word = PRODUCT[pick % 7];
                if word & 0xf00f == 0x000f || word == 0x400f {
                    word | (p << 8) | (q << 4)
                } else {
                    word | (n << 8) | (m << 4)
                }
            }
            94..=96 => {
                let word = TRANSFER[pick % 12];
                // The pointer forms of LDS and STS use R8 to R11.
                if word & 0xf00f == 0x4002 || word & 0xf00f == 0x4006 {
                    word | (p << 8)
                } else {
                    word | (n << 8)
                }
            }
            97 => [0x401b | (p << 8), 0xc300 | (imm & 0x1f), 0x400e | (n << 8)][pick % 3],
            _ => ((r >> 8) & 0xffff) as u16,
        }
    })
}
/// A legal program with its vectors and handlers on the bus, a core whose
/// registers point into it, and the generator state left after both.
fn legal_machine(seed: u32) -> (Sh7604, Ram, u32) {
    // Pointers: cached RAM, cache-through RAM, the data array, an alias
    // of the first code lines (the bus wraps at 1 KiB: same cache sets,
    // another tag, so data and fetch compete for one set's LRU) and two
    // on-chip registers (FRT control, CCR).
    const BASES: [u32; 9] = [
        0x0000_0340,
        0x0000_0360,
        0x2000_0380,
        0x0000_03c0,
        0xc000_0340,
        0x0000_03a0,
        0x0000_0480,
        0xffff_fe10,
        0xffff_fe92,
    ];
    let mut x = seed.wrapping_mul(0x9e37_79b9);
    let words = legal_program(&mut x);
    let mut bus = Ram::program(&words, seed & 2 == 0);
    // Exception vectors at VBR 0x200 lead to RTE with a NOP slot. The
    // illegal-instruction handler first steps its return address over
    // the instruction, which would otherwise be entered again for ever.
    for vector in 0..72 {
        let handler: u32 = if vector == 4 { 384 } else { 400 };
        bus.bytes[512 + 4 * vector..516 + 4 * vector].copy_from_slice(&handler.to_be_bytes());
    }
    for (i, word) in [0x60f2_u16, 0x7002, 0x2f02, 0x002b, 0x0009]
        .iter()
        .enumerate()
    {
        bus.bytes[384 + 2 * i..386 + 2 * i].copy_from_slice(&word.to_be_bytes());
    }
    bus.bytes[400..404].copy_from_slice(&[0x00, 0x2b, 0x00, 0x09]);
    // U-0180 NoBranchOverrun is a qualified set, and the drain reads it.
    // Lockstep never enters the drain, so the differentials run it too.
    let config = Config {
        no_branch_overrun: seed % 3 == 0,
        ..CONFIG
    };
    let mut cpu = chip_with(config, seed & 1 == 0);
    step(&mut cpu, &mut bus, 2);
    let mut s = *cpu.state();
    for reg in &mut s.regs.r[..8] {
        *reg = lcg(&mut x) << 8 | lcg(&mut x) & 255;
    }
    for reg in &mut s.regs.r[8..12] {
        let r = lcg(&mut x);
        // One program in eight points a register at the register file.
        let base = if seed & 0x100 != 0 && (r >> 16).trailing_zeros() >= 4 {
            0x4000_0080 // A long store purges a code line.
        } else {
            BASES[(r % if seed % 8 == 0 { 9 } else { 7 }) as usize]
        };
        *reg = base + if base >> 29 == 7 { 0 } else { (r >> 4) & 0x1c };
    }
    s.regs.r[15] = 0x400;
    s.regs.sr = lcg(&mut x) & 0x3f3;
    s.regs.gbr = 0x0000_03e0;
    s.regs.vbr = 0x200;
    s.regs.pr = 0x80 + ((lcg(&mut x) & 0x7f) << 1);
    s.regs.mach = lcg(&mut x);
    s.regs.macl = !lcg(&mut x);
    cpu.load_scalars(&s);
    (cpu, bus, x)
}
#[cfg(feature = "fold-coverage")]
fn collect_store_coverage(total: &mut top_sh7604::FoldCoverage, cpu: &mut Sh7604) {
    add_store_coverage(total, &cpu.take_fold_coverage());
}

#[cfg(feature = "fold-coverage")]
fn add_store_coverage(total: &mut top_sh7604::FoldCoverage, count: &top_sh7604::FoldCoverage) {
    total.store_idle += count.store_idle;
    total.store_resumed += count.store_resumed;
    total.store_chained += count.store_chained;
    total.store_hits += count.store_hits;
    total.store_misses += count.store_misses;
    total.store_through += count.store_through;
    total.store_code_line += count.store_code_line;
    total.store_code_set += count.store_code_set;
    total.store_slots += count.store_slots;
    total.store_slot_retired += count.store_slot_retired;
    total.store_load_hazards += count.store_load_hazards;
    total.store_posted += count.store_posted;
    total.store_granted += count.store_granted;
    total.store_open_wait += count.store_open_wait;
    total.store_done_cut += count.store_done_cut;
    total.store_retired += count.store_retired;
    total.store_if_miss += count.store_if_miss;
    total.store_lead_cut += count.store_lead_cut;
    total.store_unaligned += count.store_unaligned;
    for (total, count) in total.store_special.iter_mut().zip(count.store_special) {
        *total += count;
    }
}

#[cfg(feature = "fold-coverage")]
fn collect_coverage(total: &mut top_sh7604::FoldCoverage, cpu: &mut Sh7604) {
    let count = cpu.take_fold_coverage();
    total.kept_horizons += count.kept_horizons;
    total.recent_prefetches += count.recent_prefetches;
    total.decoded_lines += count.decoded_lines;
    total.drained_issues += count.drained_issues;
    total.elided_id_samples += count.elided_id_samples;
    total.resumed_drains += count.resumed_drains;
    total.entry_drains += count.entry_drains;
    total.entry_idle_cuts += count.entry_idle_cuts;
    total.frt_only_boundaries += count.frt_only_boundaries;
    total.uncached_fetch_inline += count.uncached_fetch_inline;
    total.uncached_fetch_posted += count.uncached_fetch_posted;
    total.uncached_fetch_granted += count.uncached_fetch_granted;
    total.uncached_fetch_open_wait += count.uncached_fetch_open_wait;
    total.uncached_fetch_through += count.uncached_fetch_through;
    total.uncached_fetch_ce_off += count.uncached_fetch_ce_off;
    total.uncached_fetch_retired += count.uncached_fetch_retired;
    total.drained_loads += count.drained_loads;
    total.drained_branches += count.drained_branches;
    total.drained_slots += count.drained_slots;
    total.drained_slot_loads += count.drained_slot_loads;
    total.drained_demands += count.drained_demands;
    total.drained_targets += count.drained_targets;
    total.discarded_branch_fetches += count.discarded_branch_fetches;
    total.purged_code_lines += count.purged_code_lines;
    total.load_fetch_conflicts += count.load_fetch_conflicts;
    total.fetch_load_conflicts += count.fetch_load_conflicts;
    total.reused_load_ways += count.reused_load_ways;
    add_store_coverage(total, &count);
}

#[cfg(feature = "fold-coverage")]
fn check_coverage(total: &top_sh7604::FoldCoverage, seeds: u32) {
    println!("{total:?}");
    let floor = u64::from(seeds);
    assert!(total.kept_horizons >= floor);
    assert!(total.decoded_lines >= floor);
    assert!(total.drained_issues >= floor);
    let rarer = (floor / 4).max(1);
    assert!(total.recent_prefetches >= rarer);
    assert!(total.elided_id_samples >= rarer);
    assert!(total.resumed_drains >= rarer);
    assert!(total.entry_drains > 0);
    assert!(total.entry_idle_cuts > 0);
    assert!(total.frt_only_boundaries > 0);
    assert!(total.drained_loads > 0);
    assert!(total.drained_branches > 0);
    assert!(total.drained_slots > 0);
    assert!(total.store_idle > 0);
    assert!(total.store_resumed > 0);
    assert!(total.store_chained > 0);
}

/// What the lockstep campaign qualifies is the fold run one step at a time
/// on an observed bus. A composition runs it in long stretches, where the
/// horizon and the drained path apply. This ties the second to the first.
#[test]
fn legal_programs_split_invariance() {
    let seeds: u32 = std::env::var("SH2_FUZZ_SEEDS")
        .map_or(32, |value| value.parse().expect("SH2_FUZZ_SEEDS count"));
    #[cfg(feature = "fold-coverage")]
    let mut coverage = top_sh7604::FoldCoverage::default();
    for seed in 1..=seeds {
        let (mut cpu, mut bus, x) = legal_machine(seed);
        let mut copy = copy_chip(&cpu);
        let mut peer = bus.clone();
        let steps = 64 + x % 512;
        step(&mut cpu, &mut bus, steps);
        for _ in 0..steps {
            step(&mut copy, &mut peer, 1);
        }
        assert_eq!(hash(&cpu), hash(&copy), "seed {seed}");
        assert_eq!(cpu.cache_data(), copy.cache_data(), "seed {seed}");
        assert_eq!(bus.bytes, peer.bytes, "seed {seed}");
        assert_eq!(bus.pending, peer.pending, "seed {seed}");
        #[cfg(feature = "fold-coverage")]
        {
            collect_coverage(&mut coverage, &mut cpu);
            collect_coverage(&mut coverage, &mut copy);
        }
    }
    #[cfg(feature = "fold-coverage")]
    check_coverage(&coverage, seeds);
}
#[test]
fn fast_paths_match_on_legal_programs() {
    compare_legal_programs(None);
}
#[test]
fn masked_fast_paths_match_on_legal_programs() {
    compare_legal_programs(Some(PLACE_MASK));
}
fn compare_legal_programs(mask: Option<FetchMask>) {
    let seeds: u32 = std::env::var("SH2_FUZZ_SEEDS")
        .map_or(32, |value| value.parse().expect("SH2_FUZZ_SEEDS count"));
    assert!(seeds > 0);
    let mut drained = 0_u64;
    #[cfg(feature = "fold-coverage")]
    let mut coverage = top_sh7604::FoldCoverage::default();
    for seed in 1..=seeds {
        let (mut cpu, mut bus, x) = legal_machine(seed);
        if let Some(mask) = mask {
            // The program and its handlers, up to the vectors.
            encipher(&mut bus, mask, 0x80..0x200);
            cpu.set_fetch_mask(Some(mask));
        }
        // Half of the programs run in long stretches, as a composition does.
        let long = x & 0x100 != 0;
        let mut copy = general_copy(&cpu, mask);
        let mut peer = bus.clone();
        let mut irl = INPUTS.irl;
        let mut nmi = INPUTS.nmi;
        for cut in 0..32 {
            if cut % 8 == 7 {
                copy = general_copy(&copy, mask);
                if seed & 16 != 0 {
                    cpu = copy_masked(&cpu, mask);
                }
            }
            if seed & 32 != 0 {
                for core in [&mut cpu, &mut copy] {
                    core.frt_capture(cut & 1 == 0, core.now());
                    core.serial_receive_bit(x.rotate_right(cut) & 1 != 0);
                }
            }
            // A level held through a cut is accepted again after every
            // RTE, so most cuts leave the pins idle.
            let level = if seed & 8 == 0 || cut % 4 != 1 {
                15
            } else {
                (x.rotate_left(cut) & 15) as u8
            };
            // Unchanged pins are equal inputs, so the fast core keeps its
            // interrupt horizon across the cut and the slow one cannot.
            if level != irl.level {
                irl = top_bus::Received {
                    level,
                    since: cpu.now(),
                    edge_id: cut.into(),
                };
            }
            let high = seed & 4 == 0 || cut % 9 != 0;
            if nmi.level != u8::from(high) {
                nmi.level = u8::from(high);
                nmi.since = cpu.now();
                nmi.edge_id += u64::from(high == cpu.nmi_rising());
            }
            let inputs = Inputs { nmi, irl, ..INPUTS };
            let limit = Limit {
                until: u64::MAX,
                steps: 1 + x.rotate_right(cut) % if long { 400 } else { 32 },
            };
            let before = cpu.retired();
            let stop = cpu.run(&mut bus, &inputs, limit);
            assert_eq!(
                stop,
                copy.run(&mut peer, &inputs, limit),
                "seed {seed} cut {cut}"
            );
            assert_eq!(hash(&cpu), hash(&copy), "seed {seed} cut {cut}");
            assert_eq!(cpu.cache_data(), copy.cache_data(), "seed {seed} cut {cut}");
            assert_eq!(bus.bytes, peer.bytes, "seed {seed} cut {cut}");
            assert_eq!(bus.pending, peer.pending, "seed {seed} cut {cut}");
            drained += cpu.retired() - before;
            #[cfg(feature = "fold-coverage")]
            collect_coverage(&mut coverage, &mut cpu);
        }
    }
    // The generator exists to keep programs running. Fewer than eight
    // retired instructions per cut means it has stopped doing so.
    assert!(drained > u64::from(seeds) * 32 * 8, "{drained}");
    #[cfg(feature = "fold-coverage")]
    check_coverage(&coverage, seeds);
}
#[test]
fn cached_loads_match_at_time_and_step_cuts() {
    // All load sizes and address modes, with same-register postincrement
    // suppression and an MA shared with the following second-half EX.
    let words = [
        0x0009, 0x6540, 0x6641, 0x6742, 0x6444, 0x6844, 0x7401, 0x6945, 0x6a46, 0x0b4c, 0x0c4d,
        0x0d4e, 0x8440, 0x8540, 0x5e40, 0xc400, 0xc500, 0xc600, 0x9b07, 0xdc03, 0xaffe, 0x0009,
    ];
    let mut initial_bus = Ram::program(&words, false);
    initial_bus.bytes[512..528].copy_from_slice(&[
        0x80, 0x91, 0xa2, 0xb3, 0xc4, 0xd5, 0xe6, 0xf7, 0x89, 0xab, 0xcd, 0xef, 0x12, 0x34, 0x56,
        0x78,
    ]);
    let mut initial = chip(true);
    let mut state = *initial.state();
    state.regs.r[4] = 512;
    state.regs.gbr = 512;
    let lines =
        [0x80, 0x90, 0xa0, 0xb0, 512].map(|addr| (state.cache.allocate(addr).unwrap(), addr));
    initial.load_scalars(&state);
    initial.blocks_mut(|data| {
        for (way, addr) in lines {
            let at = addr as usize;
            assert!(data.write(way * 1024 + at, &initial_bus.bytes[at..at + 16]));
        }
    });
    #[cfg(feature = "fold-coverage")]
    let mut hits = 0;
    for ticks in 0..50 {
        for steps in 1..=12 {
            let mut cpu = copy_chip(&initial);
            let mut reference = copy_chip(&initial);
            reference.set_fast_paths(false);
            let mut bus = initial_bus.clone();
            let mut peer = initial_bus.clone();
            let limit = Limit {
                until: 7 * ticks + ticks % 3,
                steps,
            };
            let stop = cpu.run(&mut bus, &INPUTS, limit);
            assert_eq!(stop, reference.run(&mut peer, &INPUTS, limit), "{limit:?}");
            assert_eq!(hash(&cpu), hash(&reference), "{limit:?}");
            assert_eq!(cpu.cache_data(), reference.cache_data(), "{limit:?}");
            assert_eq!(bus.cycles, peer.cycles, "{limit:?}");
            #[cfg(feature = "fold-coverage")]
            {
                hits += cpu.take_fold_coverage().drained_loads;
            }
            // Restore the exact continuation selected by each cut.
            cpu = copy_chip(&cpu);
            step(&mut cpu, &mut bus, 64);
            step(&mut reference, &mut peer, 64);
            assert_eq!(hash(&cpu), hash(&reference), "resumed {limit:?}");
            assert_eq!(
                cpu.cache_data(),
                reference.cache_data(),
                "resumed {limit:?}"
            );
            assert_eq!(bus.cycles, peer.cycles, "resumed {limit:?}");
        }
    }
    #[cfg(feature = "fold-coverage")]
    {
        println!("Cached loads retired in drain across directed cuts: {hits}");
        assert!(hits > 0);
    }
}

#[test]
#[allow(clippy::too_many_lines)]
fn branches_match_at_time_and_step_cuts() {
    // At 0x8c the overrun crosses a cache line. At 0x8e, ID has to
    // fetch the slot's pair before the branch can issue.
    #[cfg(feature = "fold-coverage")]
    let mut coverage = top_sh7604::FoldCoverage::default();
    let mut interrupted = 0;
    for pc in [0x8c_u32, 0x8e] {
        let disp = u16::try_from((0xa8 - pc - 4) / 2).unwrap();
        for (branch, slot, target, irq) in [
            (0xa000 | disp, 0x7101, 0xa8, false),
            (0xa000 | (disp + 1), 0x9240, 0xaa, false), // PC-relative load in slot
            (0xa000 | disp, 0x6026, 0xa8, false),       // postincrement load
            (0xa000 | disp, 0xffff, 0xa8, false),       // slot-illegal
            (0x422b, 0x7101, 0xab, false),              // odd JMP target
            (0x422b, 0x6026, 0xaa, false),              // misaligned slot load
            (0x8b00 | disp, 0x7101, 0xa8, false),       // taken BF, then untaken BT
            (0x8900 | disp, 0x7101, 0xa8, false),       // untaken BT
            (0x8f00 | disp, 0x7101, 0xa8, true),        // taken BF/S with IRL edge
            (0x8d00 | disp, 0x7101, 0xa8, false),       // untaken BT/S
        ] {
            for (target_hot, no_branch_overrun) in
                [(false, false), (true, false), (false, true), (true, true)]
            {
                let mut initial_bus = Ram::program(&[0x0009; 32], false);
                let mut put = |addr: u32, word: u16| {
                    let i = addr as usize;
                    initial_bus.bytes[i..i + 2].copy_from_slice(&word.to_be_bytes());
                };
                put(pc, branch);
                put(pc + 2, slot);
                put(0xa8, 0x8901); // The next IF must be kept despite BF's discard.
                put(0xaa, 0x7301);
                put(0xac, 0x001b);
                put(0xc0, 0x001b);
                for i in [9, 6, 67, 68] {
                    initial_bus.bytes[i * 4..i * 4 + 4].copy_from_slice(&0xc0_u32.to_be_bytes());
                }
                let config = Config {
                    no_branch_overrun,
                    ..CONFIG
                };
                let mut initial = chip_with(config, true);
                step(&mut initial, &mut initial_bus, 2);
                initial_bus.defer = !target_hot;
                let mut state = *initial.state();
                state.regs.r[2] = if branch == 0x422b { target } else { 0x100 };
                state.regs.sr = 0;
                let lines = [0x80, 0x90, 0x120, 0x100, 0xa0];
                let len = if target_hot {
                    lines.len()
                } else {
                    lines.len() - 1
                };
                let cached: Vec<_> = lines[..len]
                    .iter()
                    .map(|&addr| (state.cache.allocate(addr).unwrap(), addr))
                    .collect();
                initial.load_scalars(&state);
                initial.blocks_mut(|data| {
                    for &(way, addr) in &cached {
                        let at = addr as usize;
                        assert!(
                            data.write(way * 1024 + (at & 1023), &initial_bus.bytes[at..at + 16])
                        );
                    }
                });
                let inputs = if irq {
                    Inputs {
                        irl: top_bus::Received {
                            level: 8,
                            since: initial.now() + 35,
                            edge_id: 1,
                        },
                        ..INPUTS
                    }
                } else {
                    INPUTS
                };
                for ticks in 4..=36 {
                    for steps in [8, 12, 14, 16, 18, 19, 20, 21, 22, 23, 24, 32, 64] {
                        let mut cpu = copy_chip(&initial);
                        let mut reference = copy_chip(&initial);
                        reference.set_fast_paths(false);
                        let mut bus = initial_bus.clone();
                        let mut peer = initial_bus.clone();
                        let limit = Limit {
                            until: initial.now() + 7 * ticks + ticks % 3,
                            steps,
                        };
                        let context = (pc, branch, slot, target_hot, no_branch_overrun, limit);
                        assert_eq!(
                            cpu.run(&mut bus, &inputs, limit),
                            reference.run(&mut peer, &inputs, limit),
                            "{context:?}"
                        );
                        assert_eq!(hash(&cpu), hash(&reference), "{context:?}");
                        assert_eq!(cpu.cache_data(), reference.cache_data(), "{context:?}");
                        assert_eq!(bus.cycles, peer.cycles, "{context:?}");
                        assert_eq!(bus.pending, peer.pending, "{context:?}");
                        interrupted += u32::from(irq && cpu.last_interrupt().is_some());
                        #[cfg(feature = "fold-coverage")]
                        collect_coverage(&mut coverage, &mut cpu);

                        let mut cpu = copy_chip(&cpu);
                        step(&mut cpu, &mut bus, 64);
                        step(&mut reference, &mut peer, 64);
                        assert_eq!(hash(&cpu), hash(&reference), "{context:?} resumed");
                        assert_eq!(bus.bytes, peer.bytes, "{context:?} resumed");
                    }
                }
            }
        }
    }
    assert!(interrupted > 0);
    #[cfg(feature = "fold-coverage")]
    {
        println!("Directed branch cuts: {coverage:?}");
        assert!(coverage.drained_branches > 0);
        assert!(coverage.drained_slots > 0);
        assert!(coverage.drained_slot_loads > 0);
        assert!(coverage.drained_targets > 0);
        assert!(coverage.drained_demands > 0);
        assert!(coverage.discarded_branch_fetches > 0);
    }
}

#[test]
#[ignore = "driven by tools/sh2-bench.py on Linux"]
fn bench_workload() {
    use std::io::{self, Write};
    const SAMPLE_STEPS: u32 = 400_000;
    let workload = std::env::var("SH2_WORKLOAD").unwrap();
    let run_steps = std::env::var("SH2_BENCH_RUN_STEPS")
        .map_or(SAMPLE_STEPS, |value| value.parse::<u32>().unwrap());
    assert!(run_steps > 0 && SAMPLE_STEPS % run_steps == 0);
    let mut words = [0x7001; 32];
    match workload.as_str() {
        "alu" | "cache-off" => {
            for i in (1..30).step_by(2) {
                words[i] = 0x210a;
            }
        }
        "branch" => {
            for pair in words.chunks_exact_mut(2) {
                pair.copy_from_slice(&[0xa000, 0x7101]);
            }
        }
        "load" => words.fill(0x6022),  // MOV.L @R2,R0
        "store" => words.fill(0x2202), // MOV.L R0,@R2
        "store-hit" => {
            words.fill(0x2202);
            words[0] = 0x6322; // MOV.L @R2,R3 brings the stored line into the cache
        }
        "short-drain" => {
            for (i, word) in words[..30].iter_mut().enumerate() {
                *word = if i % 3 == 2 {
                    0x6022 // MOV.L @R2,R0
                } else if i % 2 == 0 {
                    0x7101 // ADD #1,R1
                } else {
                    0x7301 // ADD #1,R3
                };
            }
        }
        _ => panic!("unknown workload"),
    }
    words[30] = 0xafe0;
    words[31] = 0x7101;
    let mut bus = Ram::program(&words, false);
    let mut cpu = chip(workload != "cache-off");
    let mut state = *cpu.state();
    state.regs.r[2] = 512;
    cpu.load_scalars(&state);
    step(&mut cpu, &mut bus, 2048);
    let tid = std::fs::read_link("/proc/thread-self").unwrap();
    println!("READY {}", tid.file_name().unwrap().to_str().unwrap());
    io::stdout().flush().unwrap();
    loop {
        let mut line = String::new();
        if io::stdin().read_line(&mut line).unwrap() == 0 {
            break;
        }
        let before = cpu.retired();
        let cycles = bus.cycles;
        let start = std::time::Instant::now();
        for _ in 0..SAMPLE_STEPS / run_steps {
            step(&mut cpu, &mut bus, run_steps);
        }
        let elapsed = start.elapsed().as_nanos();
        if matches!(workload.as_str(), "alu" | "branch" | "load" | "short-drain") {
            assert_eq!(cycles, bus.cycles);
        } else {
            assert!(bus.cycles > cycles);
        }
        println!("SAMPLE {} {elapsed}", cpu.retired() - before);
        io::stdout().flush().unwrap();
    }
}
fn hash(cpu: &Sh7604) -> u64 {
    let mut s = *cpu.state();
    cpu.save_scalars(&mut s);
    scalar_hash([0; 4], *b"SH2 ", &s)
}
#[test]
fn fold_rejects_unimplemented_round_two_hypotheses() {
    for config in [
        Config {
            prefetch: true,
            ..CONFIG
        },
        Config {
            squash_redirect_fetch: true,
            ..CONFIG
        },
        Config {
            isa: IsaHypotheses {
                untaken_slot: true,
                ..CONFIG.isa
            },
            ..CONFIG
        },
        Config {
            load_source_stalls: true,
            ..CONFIG
        },
    ] {
        assert!(!config.supports_hypotheses());
        assert!(std::panic::catch_unwind(|| Sh7604::new(config, [0; 4], REGS)).is_err());
    }
}
#[test]
fn spec_derived_layout_lock() {
    top_state::file::assert_locked_layout(
        *b"SH2 ",
        Sh7604::VERSION,
        top_state::file::layout::<top_sh7604::Scalars>(),
    );
}
#[test]
fn manual_interrupt_deferred_after_ldc_and_across_delayed_pair() {
    let mut bus = Ram::program(&[0x410e, 0x7001, 0xa001, 0x7002, 0x7004, 0x001b], true);
    bus.bytes[268..272].copy_from_slice(&320_u32.to_be_bytes());
    bus.bytes[320..322].copy_from_slice(&0x001b_u16.to_be_bytes());
    let mut cpu = chip(false);
    let pins = Inputs {
        irl: top_bus::Received {
            level: 9,
            since: 0,
            edge_id: 1,
        },
        ..INPUTS
    };
    cpu.run(
        &mut bus,
        &pins,
        Limit {
            steps: 250,
            until: u64::MAX,
        },
    );
    assert_eq!(cpu.state().regs.r[0], 1);
    assert_eq!(cpu.state().regs.pc, 322);
    assert_eq!(&bus.bytes[1016..1020], &132_u32.to_be_bytes());
    let mut cpu = chip(false);
    let mut bus = Ram::program(&[0x410e, 0x7001, 0xa001, 0x7002, 0x7004, 0x001b], true);
    bus.bytes[268..272].copy_from_slice(&320_u32.to_be_bytes());
    bus.bytes[320..322].copy_from_slice(&0x001b_u16.to_be_bytes());
    while cpu.retired() < 3 {
        step(&mut cpu, &mut bus, 1);
    }
    cpu.run(
        &mut bus,
        &pins,
        Limit {
            steps: 200,
            until: u64::MAX,
        },
    );
    assert_eq!(cpu.state().regs.r[0], 3);
    assert_eq!(&bus.bytes[1016..1020], &138_u32.to_be_bytes());
}
#[test]
fn spec_derived_reset_revokes_grant_then_reads_manual_vector_pair() {
    let mut bus = Ram::program(&[0x7001], true);
    let mut cpu = chip(false);
    step(&mut cpu, &mut bus, 1);
    assert!(bus.pending.is_some());
    let mut pins = INPUTS;
    pins.nmi = top_bus::Received {
        level: 0,
        since: 0,
        edge_id: 1,
    };
    pins.reset = AsyncIn {
        edge_id: 1,
        level: 1,
        since: 0,
        released: None,
    };
    cpu.run(
        &mut bus,
        &pins,
        Limit {
            steps: 2,
            until: 100,
        },
    );
    assert!(bus.pending.is_none());
    assert_eq!(bus.cycles, 0);
    pins.reset.level = 0;
    pins.reset.released = Some(147);
    cpu.run(
        &mut bus,
        &pins,
        Limit {
            steps: 2,
            until: 147,
        },
    );
    assert!(bus.pending.is_none());
    cpu.run(
        &mut bus,
        &pins,
        Limit {
            steps: 2,
            until: 200,
        },
    );
    assert_eq!(bus.pending.unwrap().addr, 8);
    assert_eq!(bus.pending.unwrap().request.edge, 147);
}
#[test]
fn warm_restart_vectors_do_not_depend_on_power_on_edge_id() {
    let warm_cfg = Config {
        manual_reset: false,
        warm_restart_vectors: true,
        ..CONFIG
    };
    let make_bus = || {
        let mut bus = Ram::program(&[0x0009, 0x0009, 0xaffd, 0x0009], false);
        bus.bytes[8..12].copy_from_slice(&256_u32.to_be_bytes());
        bus.bytes[12..16].copy_from_slice(&768_u32.to_be_bytes());
        bus.bytes[256..264].copy_from_slice(&[0x00, 0x09, 0x00, 0x09, 0xaf, 0xfd, 0x00, 0x09]);
        bus
    };
    let pulse_reset = |cpu: &mut Sh7604, bus: &mut Ram, edge_id: u64, since: u64| {
        let mut pins = INPUTS;
        pins.reset = AsyncIn {
            level: 1,
            edge_id,
            since,
            released: None,
        };
        let hold_until = since + 100;
        cpu.run(
            bus,
            &pins,
            Limit {
                steps: 4,
                until: hold_until,
            },
        );
        let mut restored = copy_chip(cpu);
        pins.reset.level = 0;
        pins.reset.released = Some(hold_until);
        restored.run(
            bus,
            &pins,
            Limit {
                steps: 12,
                until: hold_until + 600,
            },
        );
        *cpu = restored;
    };

    // Case 1: power-on with no initial reset pulse (edge_id = 0), then first
    // external reset with edge_id = 1 takes warm vectors 8/12.
    {
        let mut bus = make_bus();
        let mut cpu = chip_with(warm_cfg, false);
        cpu.run(
            &mut bus,
            &INPUTS,
            Limit {
                steps: 12,
                until: 500,
            },
        );
        assert_eq!(cpu.state().regs.r[15], 1024);
        assert!((128..256).contains(&cpu.state().regs.pc));
        pulse_reset(&mut cpu, &mut bus, 1, 500);
        assert_eq!(cpu.state().regs.r[15], 768);
        assert!((256..300).contains(&cpu.state().regs.pc));
    }

    // Cases 2 & 3: power-on reset held at an arbitrary edge_id (5, or u64::MAX
    // wrapping to 0 on the subsequent reset) still takes cold vectors 0/4 on
    // first release and warm vectors 8/12 on the next reset, including across
    // savestate round-trips while held.
    for (cold_edge, warm_edge) in [(5_u64, 6_u64), (u64::MAX, 0_u64)] {
        let mut bus = make_bus();
        let mut cpu = chip_with(warm_cfg, false);
        pulse_reset(&mut cpu, &mut bus, cold_edge, 0);
        assert_eq!(cpu.state().regs.r[15], 1024, "cold edge {cold_edge}");
        assert!(
            (128..256).contains(&cpu.state().regs.pc),
            "cold edge {cold_edge}, pc={:#x}",
            cpu.state().regs.pc
        );
        pulse_reset(&mut cpu, &mut bus, warm_edge, 700);
        assert_eq!(cpu.state().regs.r[15], 768, "warm edge {warm_edge}");
        assert!(
            (256..300).contains(&cpu.state().regs.pc),
            "warm edge {warm_edge}, pc={:#x}",
            cpu.state().regs.pc
        );
    }
}
#[test]
fn reset_inside_a_run_observes_the_held_irl_level() {
    // Pins are observed once per run. Reset clears the IRL filter, so a
    // reset taken inside a long run must observe the held level again.
    // One-step runs observe it at every entry and give the reference.
    let bus = Ram::program(&[0x0009; 400], false);
    let mut pins = INPUTS;
    pins.irl = top_bus::Received {
        level: 8,
        since: 0,
        edge_id: 1,
    };
    pins.reset = AsyncIn {
        level: 0,
        edge_id: 1,
        since: 0,
        released: Some(70),
    };
    let mut long = chip(true);
    let mut split = copy_chip(&long);
    let (mut long_bus, mut split_bus) = (bus.clone(), bus);
    let limit = |steps| Limit {
        until: u64::MAX,
        steps,
    };
    long.run(&mut long_bus, &pins, limit(64));
    for _ in 0..64 {
        split.run(&mut split_bus, &pins, limit(1));
    }
    assert!(long.retired() > 8);
    assert_eq!(hash(&long), hash(&split));
    assert_eq!(long_bus.bytes, split_bus.bytes);
}
#[test]
fn spec_derived_redirect_refreshes_cached_instruction() {
    // The slot rewrites the branch in its own fetch pair as SLEEP, then
    // redirects back to it. Target IF precedes the slot's MA (P fig. 7.82),
    // so the already fetched branch runs once more before IF sees SLEEP.
    let mut bus = Ram::program(&[0xaffe, 0x2121], true);
    let mut cpu = chip(true);
    let mut s = *cpu.state();
    s.regs.r[1] = 0x80;
    s.regs.r[2] = 0x001b;
    cpu.load_scalars(&s);
    step(&mut cpu, &mut bus, 200);
    assert_eq!(cpu.retired(), 5);
    assert_eq!(cpu.state().regs.pc, 0x82);
}
#[test]
fn data_array_write_refreshes_predecode_on_the_recent_code_line() {
    // The first NOP fetches ahead in the line. MOV.L then replaces the
    // last pair through the data array, without changing its cache tag.
    let words = [
        0x0009, 0x0009, 0x2122, 0x0009, 0x0009, 0x0009, 0x7001, 0x001b,
    ];
    let mut bus = Ram::program(&words, false);
    let mut cpu = chip(true);
    let mut s = *cpu.state();
    s.regs.r[1] = 0xc000_0c8c; // The reset line fill selects way three.
    s.regs.r[2] = 0x001b_0009; // SLEEP, NOP.
    cpu.load_scalars(&s);
    let mut reference = copy_chip(&cpu);
    reference.set_fast_paths(false);
    let mut peer = bus.clone();
    step(&mut cpu, &mut bus, 64);
    step(&mut reference, &mut peer, 64);
    assert_eq!(cpu.state().regs.r[0], 0);
    assert_eq!(cpu.state().regs.pc, 0x8e);
    assert_eq!(hash(&cpu), hash(&reference));
    assert_eq!(cpu.cache_data(), reference.cache_data());
    assert_eq!(bus.cycles, peer.cycles);
}

#[test]
fn manual_peer_write_stays_stale_until_local_purge() {
    // R0 reads cacheable, R1 reads through. R2 points to the same line's
    // associative purge alias. A peer write between the reads changes RAM.
    let mut bus = Ram::program(&[0x6032, 0x6432, 0x6512, 0x2202, 0x6632, 0x001b], true);
    bus.bytes[512..516].copy_from_slice(&0x1122_3344_u32.to_be_bytes());
    let mut cpu = chip(true);
    let mut s = *cpu.state();
    s.regs.r[1] = 0x2000_0200;
    s.regs.r[2] = 0x4000_0200;
    s.regs.r[3] = 512;
    cpu.load_scalars(&s);
    while cpu.retired() == 0 {
        step(&mut cpu, &mut bus, 1);
    }
    // A second SH-2 writes the shared line through its store drain.
    // The consumer has a cached copy and must see the write only through
    // the uncached alias or after its own purge.
    let mut producer = chip_with(
        Config {
            master: 2,
            ..CONFIG
        },
        false,
    );
    bus.bytes[0x100..0x10a]
        .copy_from_slice(&[0x00, 0x09, 0x00, 0x09, 0x21, 0x22, 0x00, 0x1b, 0x00, 0x09]);
    let mut boot = Ram::program(&[0x0009; 8], false);
    boot.bytes[..4].copy_from_slice(&0x100_u32.to_be_bytes());
    step(&mut producer, &mut boot, 2);
    let mut regs = producer.state().regs;
    regs.r[1] = 512;
    regs.r[2] = 0x89ab_cdef;
    seed_store_cache(&mut producer, &bus, regs, &[0x100]);
    bus.defer = false;
    step(&mut producer, &mut bus, 32);
    bus.defer = true;
    #[cfg(feature = "fold-coverage")]
    assert_eq!(producer.take_fold_coverage().store_retired, 1);
    step(&mut cpu, &mut bus, 150);
    let r = cpu.state().regs.r;
    assert_eq!(
        (r[0], r[4], r[5], r[6]),
        (0x1122_3344, 0x1122_3344, 0x89ab_cdef, 0x89ab_cdef)
    );
}

#[test]
fn manual_user_break_compares_returned_load_data() {
    // Program channel B through the CPU, then load R0 from the watched long.
    let program = [0x2182, 0x2291, 0x23a2, 0x24b1, 0x6052, 0x001b];
    for (control, expected, result, stacked) in [
        (8, 0x1234, 0, Some(136_u32)),
        (12, 0x1234, 0x1234, Some(138)),
        (8, 0, 0x1234, None),
    ] {
        let mut bus = Ram::program(&program, true);
        bus.bytes[48..52].copy_from_slice(&320_u32.to_be_bytes());
        bus.bytes[320..322].copy_from_slice(&0x001b_u16.to_be_bytes());
        bus.bytes[512..516].copy_from_slice(&0x1234_u32.to_be_bytes());
        let mut regs = REGS;
        regs.r[1..6].copy_from_slice(&[0xffff_ff60, 0xffff_ff68, 0xffff_ff70, 0xffff_ff78, 512]);
        regs.r[8..12].copy_from_slice(&[512, 0x67, expected, control]);
        let mut cpu = Sh7604::new(CONFIG, [0; 4], regs);
        step(&mut cpu, &mut bus, 250);
        assert_eq!(cpu.state().regs.r[0], result);
        if let Some(pc) = stacked {
            assert_eq!(cpu.state().regs.pc, 322);
            assert_eq!(bus.bytes[1016..1020], pc.to_be_bytes());
        } else {
            assert_eq!(cpu.state().regs.pc, 140);
        }
    }
}

#[test]
fn hypothesis_stopped_multiplier_retains_product_until_ungated() {
    // Stop the clock, MAC.L @R2+,@R2+, read MACL, restart and MUL.L.
    let program = [0x2180, 0x022f, 0x051a, 0x2190, 0x0437, 0x001b];
    for reads in [false, true] {
        let mut bus = Ram::program(&program, true);
        let mut regs = REGS;
        regs.r[1] = 0xffff_fe91;
        regs.r[2] = 512;
        regs.r[3] = 3;
        regs.r[4] = 4;
        regs.r[8] = 8;
        regs.macl = 99;
        let mut cpu = Sh7604::new(
            Config {
                stopped_mac_reads: reads,
                ..CONFIG
            },
            [0; 4],
            regs,
        );
        step(&mut cpu, &mut bus, 200);
        assert_eq!(cpu.state().regs.r[2], if reads { 520 } else { 512 });
        assert_eq!(cpu.state().regs.r[5], 99);
        assert_eq!(cpu.state().regs.macl, 12);
    }
}

// Use the run-entry counter so even pin events that produce no immediate
// interrupt must invalidate the proof held by the previous CPU slice.
#[cfg(feature = "fold-coverage")]
fn assert_horizon_reset(event: impl FnOnce(&mut Sh7604, &mut Ram)) {
    let mut bus = Ram::program(&[0x0009, 0x0009, 0xaffc, 0x0009], false);
    let mut cpu = chip(true);
    step(&mut cpu, &mut bus, 128);
    assert!(cpu.retired() > 16);

    cpu.take_fold_coverage();
    step(&mut cpu, &mut bus, 2);
    assert_eq!(cpu.take_fold_coverage().kept_horizons, 1);

    event(&mut cpu, &mut bus);
    step(&mut cpu, &mut bus, 2);
    assert_eq!(cpu.take_fold_coverage().kept_horizons, 0);
}

#[cfg(feature = "fold-coverage")]
#[test]
fn horizon_reset_frt_capture() {
    assert_horizon_reset(|cpu, _| cpu.frt_capture(false, cpu.now()));
}

#[cfg(feature = "fold-coverage")]
#[test]
fn horizon_reset_frt_clock() {
    assert_horizon_reset(|cpu, _| cpu.frt_clock(cpu.now()));
}

#[cfg(feature = "fold-coverage")]
#[test]
fn horizon_reset_serial_clock() {
    assert_horizon_reset(|cpu, _| cpu.serial_clock(false));
}

#[cfg(feature = "fold-coverage")]
#[test]
fn horizon_reset_serial_receive_bit() {
    assert_horizon_reset(|cpu, _| cpu.serial_receive_bit(false));
}

#[cfg(feature = "fold-coverage")]
#[test]
fn horizon_reset_sample_dreq() {
    assert_horizon_reset(|cpu, _| cpu.sample_dreq(0, true, cpu.now()));
}

#[cfg(feature = "fold-coverage")]
#[test]
fn horizon_reset_run_dma() {
    assert_horizon_reset(|cpu, bus| {
        cpu.run_dma(
            bus,
            2,
            Limit {
                until: cpu.now() + 7,
                steps: 1,
            },
        );
    });
}

#[test]
fn frt_capture_invalidates_the_horizon_between_runs() {
    // Enable capture in TIER, give FRT priority one in IPRB, then unmask.
    let words = [0x2120, 0x2431, 0x450e, 0x0009, 0x0009, 0xaffd, 0x0009];
    let mut bus = Ram::program(&words, false);
    let mut cpu = chip(true);
    let mut s = *cpu.state();
    s.regs.r[1..5].copy_from_slice(&[0xffff_fe10, 0x80, 0x0100, 0xffff_fe60]);
    cpu.load_scalars(&s);
    step(&mut cpu, &mut bus, 128);
    assert!(cpu.retired() > 16);
    assert_eq!(cpu.last_interrupt(), None);

    let mut reference = copy_chip(&cpu);
    let mut peer = bus.clone();
    reference.set_fast_paths(false);
    cpu.frt_capture(false, cpu.now());
    reference.frt_capture(false, reference.now());
    step(&mut cpu, &mut bus, 128);
    step(&mut reference, &mut peer, 128);
    assert!(cpu.last_interrupt().is_some());
    assert_eq!(hash(&cpu), hash(&reference));
    assert_eq!(bus.bytes, peer.bytes);
}

#[test]
fn sleep_materializes_timer_on_each_side_of_a_clock_edge() {
    // MOV.B R2,@R1 enables the FRT compare interrupt, then SLEEP.
    let mut bus = Ram::program(&[0x2120, 0x001b], false);
    let mut cpu = chip(true);
    let mut s = *cpu.state();
    s.regs.r[1] = 0xffff_fe10;
    s.regs.r[2] = 8;
    cpu.load_scalars(&s);
    step(&mut cpu, &mut bus, 64);
    assert_eq!(cpu.retired(), 2);
    let start = cpu.now();
    for target in [start + 559, start + 560, start + 561] {
        let mut single = copy_chip(&cpu);
        let mut split = copy_chip(&cpu);
        single.skip_to(target);
        for at in (start..target).step_by(13) {
            split.skip_to(at);
            split.run(
                &mut bus,
                &INPUTS,
                Limit {
                    until: at.saturating_add(1),
                    steps: 1,
                },
            );
        }
        split.skip_to(target);
        assert_eq!(single.now(), target);
        assert_eq!(hash(&single), hash(&split));
    }
}

/// A `Ram` that keeps every probe.
struct ProbedRam {
    ram: Ram,
    probes: Vec<top_bus::ProbeEvent>,
    /// Clocks past the abandon at which the revoked occupancy ends.
    tail: u64,
}
impl ProbedRam {
    fn new(ram: Ram, tail: u64) -> Self {
        Self {
            ram,
            probes: Vec::new(),
            tail,
        }
    }
    /// The accepts so far, and whether an instruction ended just before.
    fn accepts(&self) -> Vec<(top_bus::InputKind, u64, bool)> {
        let mut after_end = false;
        let mut found = Vec::new();
        for probe in &self.probes {
            if let top_bus::ProbeEvent::Accept { master, kind, at } = *probe {
                assert_eq!(master, CONFIG.master);
                found.push((kind, at, after_end));
            }
            after_end = matches!(probe, top_bus::ProbeEvent::InsnEnd { .. });
        }
        found
    }
}
impl Bus<ProcessorTime> for ProbedRam {
    const OBSERVED: bool = true;
    fn until(&self) -> u64 {
        self.ram.until()
    }
    fn charge(&mut self, n: u16) -> u32 {
        self.ram.charge(n)
    }
    fn abandon(&mut self, master: u8, at: u64) -> u64 {
        self.ram.abandon(master, at) + self.tail
    }
    fn dismiss(&mut self, master: u8, at: u64) {
        self.ram.dismiss(master, at);
    }
    fn granted(&self, master: u8, seq: u32) -> bool {
        self.ram.granted(master, seq)
    }
    fn cycle(&mut self, r: &ProcessorRequest) -> Access {
        self.ram.cycle(r)
    }
    fn finish(&mut self, master: u8, seq: u32) -> Finish {
        self.ram.finish(master, seq)
    }
    fn probe(&mut self, event: &top_bus::ProbeEvent) {
        self.probes.push(*event);
    }
}

#[test]
fn a_released_edge_survives_reload_and_the_next_edge_precedes_the_first_grant() {
    use top_bus::InputKind::Interrupt;
    for (nmi, vector) in [(true, 11), (false, 12)] {
        let mut ram = Ram::program(&[0x001b, 0x0009, 0xaffe, 0x0009], true);
        ram.bytes[vector * 4..vector * 4 + 4].copy_from_slice(&132_u32.to_be_bytes());
        let mut bus = ProbedRam::new(ram, 0);
        let mut cpu = chip_with(
            Config {
                external_break: true,
                ..CONFIG
            },
            false,
        );
        let limit = Limit {
            until: u64::MAX,
            steps: 1,
        };
        for _ in 0..64 {
            cpu.run(&mut bus, &INPUTS, limit);
        }
        let mut pins = INPUTS;
        // Both pulses have already returned to idle at the sample. Stop
        // after each decision, before the first bus grant of its response.
        for edge_id in 1..=2 {
            let pin = if nmi {
                &mut pins.nmi
            } else {
                &mut pins.external_break
            };
            pin.edge_id = edge_id;
            pin.since = cpu.now();
            for _ in 0..64 {
                cpu.run(&mut bus, &pins, limit);
                if cpu.last_interrupt().is_some() {
                    break;
                }
            }
            assert!(cpu.last_interrupt().is_some());
            assert!(bus.ram.pending.is_none());
            cpu = copy_chip(&cpu);
        }
        for _ in 0..128 {
            cpu.run(&mut bus, &pins, limit);
        }
        let accepted = bus
            .accepts()
            .into_iter()
            .filter(|a| a.0 == Interrupt)
            .count();
        assert_eq!(accepted, 2);
        assert!((132..=138).contains(&cpu.state().regs.pc));
    }
}

#[test]
fn nmi_leaves_a_simultaneous_pin_break_pending_across_reload() {
    let mut ram = Ram::program(&[0x001b, 0x0009, 0xaffe, 0x0009], true);
    for vector in [11, 12] {
        ram.bytes[vector * 4..vector * 4 + 4].copy_from_slice(&132_u32.to_be_bytes());
    }
    let mut cpu = chip_with(
        Config {
            external_break: true,
            ..CONFIG
        },
        false,
    );
    step(&mut cpu, &mut ram, 64);
    let mut pins = INPUTS;
    pins.nmi.edge_id = 1;
    pins.nmi.since = cpu.now();
    cpu.observe_pins_at(&pins, cpu.now());
    // Break becomes pending exactly when the sleeping CPU can take NMI.
    let due = cpu.now() + 14;
    cpu.skip_to(due);
    pins.external_break.edge_id = 1;
    pins.external_break.since = due;
    let limit = Limit {
        until: u64::MAX,
        steps: 1,
    };
    cpu.run(&mut ram, &pins, limit);
    assert_eq!(cpu.last_interrupt(), Some(due));
    cpu = copy_chip(&cpu);
    let mut vectors = Vec::new();
    for _ in 0..128 {
        cpu.run(&mut ram, &pins, limit);
        if let Some(req) = ram.pending.filter(|r| r.addr < 128) {
            vectors.push(req.addr);
        }
    }
    assert_eq!(vectors, [11 * 4, 12 * 4]);
}

#[test]
fn reset_consumes_received_nmi_and_break_identities() {
    let mut bus = ProbedRam::new(Ram::program(&[0x001b], false), 0);
    let mut cpu = chip_with(
        Config {
            external_break: true,
            ..CONFIG
        },
        false,
    );
    let mut pins = INPUTS;
    pins.reset = AsyncIn {
        edge_id: 1,
        level: 1,
        since: 0,
        released: None,
    };
    pins.nmi.edge_id = 1;
    pins.external_break.edge_id = 2;
    let limit = Limit {
        until: u64::MAX,
        steps: 64,
    };
    cpu.run(&mut bus, &pins, limit);
    pins.reset.level = 0;
    pins.reset.released = Some(140);
    cpu = copy_chip(&cpu);
    assert_eq!(cpu.run(&mut bus, &pins, limit), top_bus::Stop::Dormant);
    assert_eq!(cpu.last_interrupt(), None);
    assert_eq!(cpu.state().nmi_seen(), 1);
}

#[test]
fn sleep_reset_and_release_are_probed_once_each() {
    use top_bus::InputKind::{Dormant, Reset, Wake};
    let mut bus = ProbedRam::new(Ram::program(&[0x001b], false), 21);
    let mut cpu = chip(true);
    let limit = Limit {
        until: u64::MAX,
        steps: 1,
    };
    // Many returns while asleep: still one entry.
    for _ in 0..64 {
        cpu.run(&mut bus, &INPUTS, limit);
    }
    let asleep = cpu.now();
    assert_eq!(bus.accepts(), [(Dormant, asleep, true)]);

    let captured = asleep + 700;
    let mut pins = INPUTS;
    pins.reset = AsyncIn {
        level: 1,
        since: captured,
        edge_id: 1,
        released: None,
    };
    for _ in 0..4 {
        cpu.run(&mut bus, &pins, limit);
    }
    // The decision edge, not the edge at which the bus is free.
    assert_eq!(cpu.now(), captured + 21);
    assert_eq!(bus.accepts()[1..], [(Reset, captured, false)]);

    let released = captured + 1400;
    pins.reset.level = 0;
    pins.reset.released = Some(released);
    cpu.run(&mut bus, &pins, limit);
    assert_eq!(bus.accepts()[2..], [(Wake, released, false)]);
}

#[test]
fn an_interrupt_wakes_sleep_and_a_running_core_reports_no_wake() {
    use top_bus::InputKind::{Dormant, Interrupt, Wake};
    let pins = Inputs {
        irl: top_bus::Received {
            level: 8,
            since: 0,
            edge_id: 1,
        },
        ..INPUTS
    };
    let limit = |steps| Limit {
        until: u64::MAX,
        steps,
    };
    for asleep in [true, false] {
        let word = if asleep { 0x001b } else { 0x0009 };
        let mut bus = ProbedRam::new(Ram::program(&[word, 0xaffe, 0x0009], false), 0);
        let mut cpu = chip(true);
        let mut s = *cpu.state();
        s.regs.sr = 0; // IMASK 0
        cpu.load_scalars(&s);
        cpu.run(&mut bus, &INPUTS, limit(64));
        let before = bus.accepts().len();
        assert_eq!(before, usize::from(asleep));
        for _ in 0..16 {
            cpu.run(&mut bus, &pins, limit(1));
        }
        let accepts: Vec<_> = bus.accepts().iter().map(|a| (a.0, a.1)).collect();
        if asleep {
            let [(first, _), (second, taken), (third, woke)] = accepts[..] else {
                panic!("{accepts:?}")
            };
            assert_eq!([first, second, third], [Dormant, Interrupt, Wake]);
            assert_eq!(taken, woke);
        } else {
            assert!(matches!(accepts[..], [(Interrupt, _)]), "{accepts:?}");
        }
    }
}

/// The address error takes its vector without an interrupt accept, so the
/// wake is the only event that says the sleep ended.
#[test]
fn a_dma_address_error_wakes_sleep_once() {
    use top_bus::InputKind::{Dormant, Wake};
    // SAR0, DAR0, TCR0, CHCR0 and DMAOR, then SLEEP and a handler loop at 140.
    let program = [
        0x2122, 0x2342, 0x2562, 0x2782, 0x2962, 0x001b, 0xaffe, 0x0009,
    ];
    let mut ram = Ram::program(&program, false);
    ram.bytes[40..44].copy_from_slice(&140_u32.to_be_bytes());
    let mut bus = ProbedRam::new(ram, 0);
    let mut cpu = chip(true);
    let mut s = *cpu.state();
    for (n, value) in [
        (1, 0xffff_ff80),
        (2, 1), // odd source for a word transfer
        (3, 0xffff_ff84),
        (4, 0x200),
        (5, 0xffff_ff88),
        (6, 1),
        (7, 0xffff_ff8c),
        (8, 0x4e1), // word, external rising edge, enabled
        (9, 0xffff_ffb0),
    ] {
        s.regs.r[n] = value;
    }
    cpu.load_scalars(&s);
    let limit = |steps| Limit {
        until: u64::MAX,
        steps,
    };
    cpu.run(&mut bus, &INPUTS, limit(128));
    assert_eq!(bus.accepts().len(), 1);
    let at = cpu.now() + 700;
    cpu.sample_dreq(0, true, at);
    cpu.run_dma(
        &mut bus,
        CONFIG.master + 1,
        Limit {
            until: at + 700,
            steps: 8,
        },
    );
    for _ in 0..64 {
        cpu.run(&mut bus, &INPUTS, limit(1));
    }
    let accepts: Vec<_> = bus.accepts().iter().map(|a| a.0).collect();
    assert_eq!(accepts, [Dormant, Wake]);
    assert!((140..=146).contains(&cpu.state().regs.pc));
}

/// Standby stops the oscillator. NMI is accepted at once, and the core runs
/// again when the clock has settled.
#[test]
fn a_standby_wake_is_probed_after_the_oscillator_settles() {
    use top_bus::InputKind::{Dormant, Interrupt, Wake};
    let mut config = CONFIG;
    config.standby_wake_clocks[0] = 100;
    // MOV.B R2,@R1 sets SBYCR.SBY, then SLEEP and a handler loop at 132.
    let mut ram = Ram::program(&[0x2120, 0x001b, 0xaffe, 0x0009], false);
    ram.bytes[44..48].copy_from_slice(&132_u32.to_be_bytes());
    let mut bus = ProbedRam::new(ram, 0);
    let mut cpu = chip_with(config, true);
    let mut s = *cpu.state();
    s.regs.r[1] = 0xffff_fe91;
    s.regs.r[2] = 0x80;
    cpu.load_scalars(&s);
    let limit = |steps| Limit {
        until: u64::MAX,
        steps,
    };
    cpu.run(&mut bus, &INPUTS, limit(64));
    assert_eq!(bus.accepts().len(), 1);
    let pins = Inputs {
        nmi: top_bus::Received {
            level: 0,
            since: cpu.now(),
            edge_id: 1,
        },
        ..INPUTS
    };
    for _ in 0..16 {
        cpu.run(&mut bus, &pins, limit(1));
    }
    let accepts: Vec<_> = bus.accepts().iter().map(|a| (a.0, a.1)).collect();
    let [(first, _), (second, taken), (third, woke)] = accepts[..] else {
        panic!("{accepts:?}")
    };
    assert_eq!([first, second, third], [Dormant, Interrupt, Wake]);
    assert_eq!(woke, taken + 100 * 7);
}

/// Probes observe only: the same program ends in the same state without them.
#[test]
fn run_state_probes_leave_the_state_alone() {
    let ram = Ram::program(&[0x7101, 0x001b], false);
    let mut probed = ProbedRam::new(ram.clone(), 0);
    let mut plain = ram;
    let (mut a, mut b) = (chip(true), chip(true));
    let mut pins = INPUTS;
    pins.reset = AsyncIn {
        level: 0,
        since: 2100,
        edge_id: 1,
        released: Some(2800),
    };
    for (inputs, until) in [(INPUTS, 2100), (pins, 4200)] {
        for steps in [1, 7, 64, 64] {
            let limit = Limit { until, steps };
            a.run(&mut probed, &inputs, limit);
            b.run(&mut plain, &inputs, limit);
            assert_eq!(a.now(), b.now());
            assert_eq!(hash(&a), hash(&b));
        }
    }
    assert!(probed.accepts().len() >= 3);
}

#[test]
fn reset_takes_an_intervening_grant_before_abandoning() {
    #[derive(Default)]
    struct PostedBus {
        posted: bool,
        abandoned: Option<u64>,
    }
    impl Bus<ProcessorTime> for PostedBus {
        fn until(&self) -> u64 {
            u64::MAX
        }
        fn charge(&mut self, n: u16) -> u32 {
            n.into()
        }
        fn granted(&self, _: u8, _: u32) -> bool {
            assert!(self.posted, "grant query on the ordinary start path");
            true
        }
        fn cycle(&mut self, _: &ProcessorRequest) -> Access {
            if std::mem::replace(&mut self.posted, true) {
                Access::Granted(Timing {
                    grant: 7,
                    effect: Some(21),
                    end: Some(28),
                    sample: SampleAt::None,
                })
            } else {
                Access::Posted
            }
        }
        fn abandon(&mut self, _: u8, at: u64) -> u64 {
            self.abandoned = Some(at);
            at.max(28)
        }
        fn dismiss(&mut self, _: u8, _: u64) {
            unreachable!()
        }
        fn finish(&mut self, _: u8, _: u32) -> Finish {
            panic!("reset bypassed grant receipt")
        }
    }
    let mut bus = PostedBus::default();
    let mut cpu = chip(false);
    let limit = Limit {
        until: 100,
        steps: 1,
    };
    cpu.run(&mut bus, &INPUTS, limit);
    let mut pins = INPUTS;
    pins.reset = AsyncIn {
        level: 1,
        since: 7,
        edge_id: 1,
        released: None,
    };
    cpu.run(&mut bus, &pins, limit);
    assert_eq!(bus.abandoned, None);
    assert_eq!(cpu.now(), 21);
    cpu.run(&mut bus, &pins, limit);
    assert_eq!(bus.abandoned, Some(21));
}

#[test]
fn redirect_overrun_line_by_opcode_alignment_and_hypothesis() {
    // S-SH2 "Fetch past a redirect". Only a real discarded IF at A+4
    // can bring the line at 0x90 into this initially empty cache.
    for pc in [0x8a_u16, 0x8c] {
        let disp = (0x100 - pc - 4) / 2;
        for (opcode, r1, t, conditional) in [
            (0xa000 | disp, 0, 0, false),
            (0xb000 | disp, 0, 0, false),
            (0x0123, u32::from(disp) * 2, 0, false),
            (0x0103, u32::from(disp) * 2, 0, false),
            (0x412b, 0x100, 0, false),
            (0x410b, 0x100, 0, false),
            (0x000b, 0, 0, false),
            (0x002b, 0, 0, false),
            (0x8900 | disp, 0, 1, true),
            (0x8b00 | disp, 0, 0, true),
            (0x8d00 | disp, 0, 1, true),
            (0x8f00 | disp, 0, 0, true),
        ] {
            for (rte_overrun, no_branch_overrun) in [(false, false), (true, false), (false, true)] {
                let mut bus = Ram::program(&[], false);
                bus.bytes[..4].copy_from_slice(&u32::from(pc).to_be_bytes());
                bus.bytes[4..8].copy_from_slice(&0x300_u32.to_be_bytes());
                bus.bytes[0x300..0x304].copy_from_slice(&0x100_u32.to_be_bytes());
                let i = usize::from(pc);
                bus.bytes[i..i + 2].copy_from_slice(&opcode.to_be_bytes());
                bus.bytes[i + 2..i + 4].copy_from_slice(&0x0009_u16.to_be_bytes());
                bus.bytes[0x100..0x102].copy_from_slice(&0x001b_u16.to_be_bytes());
                let mut regs = REGS;
                regs.r[1] = r1;
                regs.pr = 0x100;
                regs.sr = t;
                let mut cpu = Sh7604::new(
                    Config {
                        rte_overrun,
                        no_branch_overrun,
                        ..CONFIG
                    },
                    [0; 4],
                    regs,
                );
                let mut s = *cpu.state();
                s.cache.configure(1);
                cpu.load_scalars(&s);
                step(&mut cpu, &mut bus, 128);
                assert_eq!(cpu.state().regs.pc, 0x102, "{pc:x} {opcode:x}");
                let expected = pc == 0x8c
                    && (conditional && !no_branch_overrun || opcode == 0x002b && rte_overrun);
                assert_eq!(
                    cpu.state().cache.lookup(0x90).is_some(),
                    expected,
                    "pc={pc:x} op={opcode:x} rte={rte_overrun} no_overrun={no_branch_overrun}"
                );
            }
        }
    }
}

#[test]
fn watchdog_reset_inside_a_run_observes_held_irl() {
    // Configure a manual watchdog reset, set WTCNT to 255, then start the
    // watchdog. The manual-reset vector reaches an LDC that unmasks IRL.
    let mut bus = Ram::program(&[0x2121, 0x2341, 0x2351, 0xaffe, 0x0009], false);
    bus.bytes[8..12].copy_from_slice(&0xa0_u32.to_be_bytes());
    bus.bytes[12..16].copy_from_slice(&1024_u32.to_be_bytes());
    bus.bytes[0xa0..0xa8].copy_from_slice(&[0x46, 0x0e, 0x00, 0x09, 0xaf, 0xfe, 0x00, 0x09]);
    bus.bytes[67 * 4..68 * 4].copy_from_slice(&0x180_u32.to_be_bytes());
    bus.bytes[0x180..0x182].copy_from_slice(&0x001b_u16.to_be_bytes());
    let mut cpu = chip(true);
    let mut s = *cpu.state();
    s.regs.r[1..7].copy_from_slice(&[0xffff_fe82, 0x5a60, 0xffff_fe80, 0x5aff, 0xa560, 0]);
    cpu.load_scalars(&s);
    let mut reference = copy_chip(&cpu);
    let mut start = copy_chip(&cpu);
    let mut peer = bus.clone();
    let start_bus = bus.clone();
    let pins = Inputs {
        irl: top_bus::Received {
            level: 8,
            since: 0,
            edge_id: 1,
        },
        ..INPUTS
    };
    let limit = |steps| Limit {
        until: u64::MAX,
        steps,
    };
    cpu.run(&mut bus, &pins, limit(80));
    for _ in 0..80 {
        reference.run(&mut peer, &pins, limit(1));
    }
    assert!(cpu.now() >= 512 * 7);
    assert!(cpu.last_interrupt().is_some());
    assert_eq!(cpu.state().regs.pc, 0x182);
    assert_eq!(hash(&cpu), hash(&reference));
    assert_eq!(bus.bytes, peer.bytes);
    // The internal reset is probed at its decision edge, and has no wake.
    let mut probed = ProbedRam::new(start_bus, 0);
    for _ in 0..80 {
        start.run(&mut probed, &pins, limit(1));
    }
    assert_eq!(hash(&cpu), hash(&start));
    let resets: Vec<_> = probed
        .accepts()
        .into_iter()
        .filter(|a| a.0 == top_bus::InputKind::Reset)
        .collect();
    let [(_, at, _)] = resets[..] else {
        panic!("{resets:?}")
    };
    assert!(at < 512 * 7);
    let first = probed.accepts()[0].0;
    assert_eq!(first, top_bus::InputKind::Reset);
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum StoreDelivery {
    Inline,
    InlineClosesBound,
    Posted,
    Granted,
    OpenWait,
}

#[derive(Clone)]
struct StoreBus {
    ram: Ram,
    delivery: StoreDelivery,
    bound: u64,
    request: Option<ProcessorRequest>,
    stall: bool,
    completed: Vec<ProcessorRequest>,
    // Return the complement of written data, which no other fixture does.
    defer_fetches: bool,
    scramble_writes: bool,
}

impl StoreBus {
    fn new(ram: Ram, delivery: StoreDelivery) -> Self {
        Self {
            ram,
            delivery,
            bound: u64::MAX,
            request: None,
            stall: false,
            completed: Vec::new(),
            scramble_writes: false,
            defer_fetches: false,
        }
    }

    fn complete(&mut self, r: ProcessorRequest) -> Cycle {
        self.completed.push(r);
        let mut cycle = self.ram.commit(r);
        // Model write waits that are longer than the ordinary test RAM.
        if r.kind.is_write() {
            cycle.effect += 14;
            cycle.end += 14;
            if self.scramble_writes {
                cycle.data = !cycle.data;
            }
        }
        cycle
    }
}

impl Bus<ProcessorTime> for StoreBus {
    fn cycle(&mut self, r: &ProcessorRequest) -> Access {
        if !(r.kind.is_write() || self.defer_fetches && r.kind == top_bus::CycleKind::Fetch) {
            return Access::Done(self.complete(*r));
        }
        match self.delivery {
            StoreDelivery::Inline | StoreDelivery::InlineClosesBound => {
                let cycle = self.complete(*r);
                if self.delivery == StoreDelivery::InlineClosesBound {
                    self.bound = cycle.end;
                }
                Access::Done(cycle)
            }
            StoreDelivery::Posted if self.request.is_none() => {
                self.request = Some(*r);
                Access::Posted
            }
            StoreDelivery::Posted => {
                assert_eq!(self.request.take(), Some(*r));
                Access::Done(self.complete(*r))
            }
            StoreDelivery::Granted | StoreDelivery::OpenWait => {
                assert!(self.request.replace(*r).is_none());
                self.stall = self.delivery == StoreDelivery::OpenWait;
                let wait = if r.kind.is_write() { 14 } else { 0 };
                Access::Granted(Timing {
                    grant: r.request.edge,
                    sample: SampleAt::None,
                    effect: (!self.stall).then_some(r.request.edge + 7 + wait),
                    end: (!self.stall).then_some(r.request.edge + 14 + wait),
                })
            }
        }
    }

    fn finish(&mut self, _: u8, seq: u32) -> Finish {
        let r = self.request.unwrap();
        assert_eq!(r.seq, seq);
        if std::mem::take(&mut self.stall) {
            return Finish::Pending;
        }
        self.request = None;
        Finish::Done(self.complete(r))
    }

    fn abandon(&mut self, _: u8, at: u64) -> u64 {
        self.request = None;
        at
    }

    fn dismiss(&mut self, _: u8, _: u64) {}
    fn granted(&self, _: u8, seq: u32) -> bool {
        self.delivery != StoreDelivery::Posted && self.request.is_some_and(|r| r.seq == seq)
    }
    fn until(&self) -> u64 {
        self.bound
    }
    fn charge(&mut self, n: u16) -> u32 {
        u32::from(n)
    }
}

fn seed_store_cache(cpu: &mut Sh7604, ram: &Ram, regs: Registers, lines: &[u32]) {
    let mut state = *cpu.state();
    state.regs = regs;
    state.cache.configure(0xc1);
    let cached: Vec<_> = lines
        .iter()
        .map(|&addr| (state.cache.allocate(addr).unwrap(), addr))
        .collect();
    cpu.load_scalars(&state);
    cpu.blocks_mut(|data| {
        for &(way, addr) in &cached {
            let at = addr as usize & 1023;
            assert!(data.write(way * 1024 + at, &ram.bytes[at..at + 16]));
        }
    });
}

fn compare_store_cut(
    cpu: &mut Sh7604,
    reference: &mut Sh7604,
    bus: &mut StoreBus,
    other: &mut StoreBus,
    limit: Limit,
    context: impl std::fmt::Debug,
) {
    assert_eq!(
        cpu.run(bus, &INPUTS, limit),
        reference.run(other, &INPUTS, limit),
        "{context:?} {limit:?}"
    );
    assert_eq!(hash(cpu), hash(reference), "{context:?} {limit:?}");
    assert_eq!(
        cpu.cache_data(),
        reference.cache_data(),
        "{context:?} {limit:?}"
    );
    assert_eq!(bus.ram.bytes, other.ram.bytes, "{context:?} {limit:?}");
    assert_eq!(bus.completed, other.completed, "{context:?} {limit:?}");
    assert_eq!(bus.request, other.request, "{context:?} {limit:?}");
}

#[test]
fn warmed_register_runs_match_at_entry_and_exit() {
    let mut words = [0x7001; 32];
    words[30] = 0xafe0;
    words[31] = 0x7101;
    let mut bus = StoreBus::new(Ram::program(&words, false), StoreDelivery::Inline);
    bus.scramble_writes = true;
    let mut peer = bus.clone();
    let mut cpu = chip(true);
    let mut reference = chip(true);
    reference.set_fast_paths(false);
    compare_store_cut(
        &mut cpu,
        &mut reference,
        &mut bus,
        &mut peer,
        Limit {
            until: u64::MAX,
            steps: 2048,
        },
        "warmup",
    );
    #[cfg(feature = "fold-coverage")]
    cpu.take_fold_coverage();

    for pass in 0..64 {
        for (steps, span, local_span) in [
            (0, 7, 7),
            (8, 0, 7),
            (8, 7, 0),
            (1, 14, 14),
            (1, 1, 1),
            (2, 7, 14),
            (2, 14, 7),
            (16, 200, 200),
        ] {
            let at = cpu.now();
            bus.bound = at + local_span;
            peer.bound = bus.bound;
            compare_store_cut(
                &mut cpu,
                &mut reference,
                &mut bus,
                &mut peer,
                Limit {
                    until: at + span,
                    steps,
                },
                (pass, span, local_span),
            );
        }
    }
    #[cfg(feature = "fold-coverage")]
    {
        let hits = cpu.take_fold_coverage();
        println!(
            "Warmed register cuts: {} entry drains, {} idle cuts",
            hits.entry_drains, hits.entry_idle_cuts
        );
        assert!(hits.entry_drains > 0);
        assert!(hits.entry_idle_cuts > 0);
    }
}

#[test]
fn warmed_runs_observe_each_interrupt_pin_like_the_phase_loop() {
    let mut words = [0x7001; 32];
    words[30] = 0xafe0;
    words[31] = 0x7101;
    for vector in [11, 12, 71] {
        let mut bus = Ram::program(&words, false);
        bus.bytes[vector * 4..vector * 4 + 4].copy_from_slice(&128_u32.to_be_bytes());
        let mut cpu = chip_with(
            Config {
                external_break: true,
                ..CONFIG
            },
            true,
        );
        step(&mut cpu, &mut bus, 128);
        let mut state = *cpu.state();
        state.regs.sr = 0;
        cpu.load_scalars(&state);
        let mut reference = copy_chip(&cpu);
        reference.set_fast_paths(false);
        let mut peer = bus.clone();
        step(&mut cpu, &mut bus, 2048);
        step(&mut reference, &mut peer, 2048);
        assert_eq!(hash(&cpu), hash(&reference));
        assert_eq!(cpu.last_interrupt(), None);

        // NMI and break have returned to idle. IRL stays asserted long
        // enough to propagate through all five comparator stages.
        let mut pins = INPUTS;
        let pin = match vector {
            11 => &mut pins.nmi,
            12 => &mut pins.external_break,
            _ => {
                pins.irl.level = 0;
                &mut pins.irl
            }
        };
        pin.edge_id = 1;
        pin.since = cpu.now();
        for steps in [0, 1, 2, 4, 8, 16, 64, 128] {
            let limit = Limit {
                until: u64::MAX,
                steps,
            };
            assert_eq!(
                cpu.run(&mut bus, &pins, limit),
                reference.run(&mut peer, &pins, limit),
                "{vector} {steps}"
            );
            assert_eq!(hash(&cpu), hash(&reference), "{vector} {steps}");
            assert_eq!(cpu.last_interrupt(), reference.last_interrupt());
            assert_eq!(cpu.cache_data(), reference.cache_data());
            assert_eq!(bus.bytes, peer.bytes);
            assert_eq!(bus.pending, peer.pending);
            assert_eq!(bus.cycles, peer.cycles);
        }
        assert!(cpu.last_interrupt().is_some(), "{vector}");
        assert!((128..=192).contains(&cpu.state().regs.pc));
    }
}

#[test]
fn warmed_run_captures_a_reset_that_was_past_the_previous_bound() {
    let words = [0x0009, 0x0009, 0xaffc, 0x0009];
    let mut bus = StoreBus::new(Ram::program(&words, false), StoreDelivery::Inline);
    bus.scramble_writes = true;
    let mut peer = bus.clone();
    let mut cpu = chip(true);
    let mut reference = chip(true);
    reference.set_fast_paths(false);
    let full = Limit {
        until: u64::MAX,
        steps: 128,
    };
    compare_store_cut(
        &mut cpu,
        &mut reference,
        &mut bus,
        &mut peer,
        full,
        "warmup",
    );
    let since = cpu.now() + 256;
    let pins = Inputs {
        reset: AsyncIn {
            level: 1,
            edge_id: 1,
            since,
            released: None,
        },
        ..INPUTS
    };
    let early = Limit {
        until: since,
        steps: 8,
    };
    assert_eq!(
        cpu.run(&mut bus, &pins, early),
        reference.run(&mut peer, &pins, early),
    );
    assert!(cpu.now() < since);
    assert_eq!(hash(&cpu), hash(&reference));
    assert_eq!(cpu.run(&mut bus, &pins, full), top_bus::Stop::Dormant);
    assert_eq!(
        reference.run(&mut peer, &pins, full),
        top_bus::Stop::Dormant
    );
    assert_eq!(cpu.now(), since);
    assert_eq!(hash(&cpu), hash(&reference));
}

#[test]
fn warmed_run_finishes_a_granted_access_at_the_bound() {
    let words = [0x0009, 0x0009, 0x2122, 0x0009, 0x001b];
    let mut bus = StoreBus::new(Ram::program(&words, false), StoreDelivery::Granted);
    bus.scramble_writes = true;
    let mut peer = bus.clone();
    let mut cpu = chip(true);
    let mut reference = chip(true);
    reference.set_fast_paths(false);
    for core in [&mut cpu, &mut reference] {
        let mut state = *core.state();
        state.regs.r[1] = 0x340;
        state.regs.r[2] = 0x1234_5678;
        core.load_scalars(&state);
    }
    let one = Limit {
        until: u64::MAX,
        steps: 1,
    };
    for _ in 0..64 {
        compare_store_cut(&mut cpu, &mut reference, &mut bus, &mut peer, one, "grant");
        if bus.request.is_some() {
            break;
        }
    }
    assert!(bus.request.is_some());
    bus.bound = cpu.now();
    peer.bound = cpu.now();
    compare_store_cut(
        &mut cpu,
        &mut reference,
        &mut bus,
        &mut peer,
        one,
        "completion",
    );
    assert!(bus.request.is_none());
    assert!(cpu.now() > bus.bound);
}

#[test]
fn warmed_run_advances_a_clocked_watchdog() {
    let words = [0x2121, 0x0009, 0xaffd, 0x0009];
    let mut bus = StoreBus::new(Ram::program(&words, false), StoreDelivery::Inline);
    bus.scramble_writes = true;
    let mut peer = bus.clone();
    let mut cpu = chip(true);
    let mut reference = chip(true);
    reference.set_fast_paths(false);
    for core in [&mut cpu, &mut reference] {
        let mut state = *core.state();
        state.regs.r[1] = 0xffff_fe80;
        state.regs.r[2] = 0xa520;
        core.load_scalars(&state);
    }
    let limit = Limit {
        until: u64::MAX,
        steps: 16,
    };
    for cut in 0..8 {
        compare_store_cut(&mut cpu, &mut reference, &mut bus, &mut peer, limit, cut);
    }
    assert!(cpu.retired() > 16);
    #[cfg(feature = "fold-coverage")]
    {
        let hits = cpu.take_fold_coverage();
        assert!(hits.kept_horizons > 0);
    }
}

struct EntryBus<const OBSERVED: bool, const COUNT_STEPS: bool> {
    bus: StoreBus,
    insns: u64,
    steps: u64,
}

impl<const OBSERVED: bool, const COUNT_STEPS: bool> Bus<ProcessorTime>
    for EntryBus<OBSERVED, COUNT_STEPS>
{
    const OBSERVED: bool = OBSERVED;
    const COUNT_STEPS: bool = COUNT_STEPS;

    fn cycle(&mut self, r: &ProcessorRequest) -> Access {
        self.bus.cycle(r)
    }

    fn finish(&mut self, master: u8, seq: u32) -> Finish {
        self.bus.finish(master, seq)
    }

    fn until(&self) -> u64 {
        self.bus.until()
    }

    fn charge(&mut self, n: u16) -> u32 {
        self.bus.charge(n)
    }

    fn granted(&self, master: u8, seq: u32) -> bool {
        self.bus.granted(master, seq)
    }

    fn abandon(&mut self, master: u8, at: u64) -> u64 {
        self.bus.abandon(master, at)
    }

    fn dismiss(&mut self, master: u8, at: u64) {
        self.bus.dismiss(master, at);
    }

    fn step(&mut self) {
        self.steps += 1;
    }

    fn probe(&mut self, event: &top_bus::ProbeEvent) {
        self.insns += u64::from(matches!(event, top_bus::ProbeEvent::Insn { .. }));
    }
}

fn check_warm_entry_hooks<const OBSERVED: bool, const COUNT_STEPS: bool>(cache: bool) {
    let mut words = [0x7001; 32];
    words[30] = 0xafe0;
    let mut bus = EntryBus::<OBSERVED, COUNT_STEPS> {
        bus: StoreBus::new(Ram::program(&words, false), StoreDelivery::Inline),
        insns: 0,
        steps: 0,
    };
    bus.bus.scramble_writes = true;
    let mut cpu = chip(cache);
    let limit = Limit {
        until: u64::MAX,
        steps: 16,
    };
    for _ in 0..64 {
        assert_eq!(cpu.run(&mut bus, &INPUTS, limit), top_bus::Stop::Bound);
    }
    if OBSERVED {
        let retired = cpu.retired();
        assert!(retired > 16);
        assert!((retired..=retired + 1).contains(&bus.insns));
    }
    if COUNT_STEPS {
        assert_eq!(bus.steps, 64 * 16);
    }
    #[cfg(feature = "fold-coverage")]
    {
        let hits = cpu.take_fold_coverage();
        assert_eq!(hits.uncached_fetch_ce_off, 0);
    }
}

#[test]
fn warmed_register_runs_keep_observation_and_step_hooks() {
    for cache in [true, false] {
        check_warm_entry_hooks::<true, false>(cache);
        check_warm_entry_hooks::<false, true>(cache);
    }
}

#[cfg(feature = "fold-coverage")]
#[test]
fn live_uncached_fetches_keep_raw_queue_entries() {
    let words = [0x7001, 0x7101, 0xaffc, 0x7201];
    let mut bus = Ram::program(&words, false);
    let mut cpu = chip(false);
    for _ in 0..64 {
        step(&mut cpu, &mut bus, 16);
    }
    let hits = cpu.take_fold_coverage();
    assert!(hits.uncached_fetch_inline > 0);
    assert_eq!(hits.entry_drains, 0);
    assert_eq!(hits.drained_issues, 0);
    assert_eq!(hits.drained_branches, 0);
}

#[cfg(feature = "fold-coverage")]
#[test]
fn uncached_fetches_with_a_pending_reset_use_the_phase_loop() {
    let words = [0x7001, 0x7101, 0xaffc, 0x7201];
    let mut bus = Ram::program(&words, false);
    let mut cpu = chip(false);
    step(&mut cpu, &mut bus, 128);
    let before = cpu.retired();
    cpu.take_fold_coverage();
    let pins = Inputs {
        reset: AsyncIn {
            level: 1,
            edge_id: 1,
            since: cpu.now() + 10_000,
            released: None,
        },
        ..INPUTS
    };
    let limit = Limit {
        until: pins.reset.since,
        steps: 16,
    };
    for _ in 0..16 {
        assert_eq!(cpu.run(&mut bus, &pins, limit), top_bus::Stop::Bound);
    }
    assert!(cpu.now() < pins.reset.since);
    assert!(cpu.retired() > before + 16);
    assert_eq!(cpu.take_fold_coverage().uncached_fetch_ce_off, 0);
}

#[test]
fn data_array_fetches_remain_internal_with_ce_clear() {
    let words = [0x7001, 0x7101, 0xaffc, 0x7201];
    let mut bus = Ram::program(&words, false);
    bus.bytes[..4].copy_from_slice(&0xc000_0080_u32.to_be_bytes());
    let mut cpu = chip(false);
    cpu.blocks_mut(|data| assert!(data.write(0x80, &bus.bytes[0x80..0x88])));
    step(&mut cpu, &mut bus, 2);
    let cycles = bus.cycles;
    step(&mut cpu, &mut bus, 128);
    assert!(cpu.retired() > 16);
    assert_eq!(bus.cycles, cycles);
}

#[test]
fn uncached_fetches_match_across_bus_and_budget_cuts() {
    let words = [
        0x7501, 0x7001, 0x2122, 0x6542, 0x7601, 0x0009, 0xaff8, 0x7701,
    ];
    #[cfg(feature = "fold-coverage")]
    let mut coverage = top_sh7604::FoldCoverage::default();
    // The reference must stay on the phase loop, or this comparison
    // would check the inline fetch against itself.
    #[cfg(feature = "fold-coverage")]
    let mut reference_coverage = top_sh7604::FoldCoverage::default();
    for (prefix, ce, mask) in [
        (0_u32, false, None),
        (0x2000_0000, true, None),
        (0, false, Some(ADDRESS_MASK)),
        (0x2000_0000, true, Some(ADDRESS_MASK)),
    ] {
        for delivery in [
            StoreDelivery::Inline,
            StoreDelivery::InlineClosesBound,
            StoreDelivery::Posted,
            StoreDelivery::Granted,
            StoreDelivery::OpenWait,
        ] {
            let mut ram = Ram::program(&words, false);
            ram.bytes[..4].copy_from_slice(&(prefix | 0x80).to_be_bytes());
            if let Some(mask) = mask {
                for (at, pair) in (0x80_u32..).step_by(4).zip(words.chunks_exact(2)) {
                    let code = u32::from(pair[0]) << 16 | u32::from(pair[1]);
                    let code = enciphered(mask, prefix | at, code);
                    let at = at as usize;
                    ram.bytes[at..at + 4].copy_from_slice(&code.to_be_bytes());
                }
            }
            let mut bus = StoreBus::new(ram, delivery);
            bus.defer_fetches = true;
            bus.scramble_writes = true;
            let mut peer = bus.clone();
            let mut cpu = chip(ce);
            let mut reference = chip(ce);
            reference.set_fast_paths(false);
            for core in [&mut cpu, &mut reference] {
                core.set_fetch_mask(mask);
                let mut state = *core.state();
                state.regs.r[1] = 0x340;
                state.regs.r[2] = 0x1324_5768;
                state.regs.r[4] = 0x340;
                core.load_scalars(&state);
            }
            // A reload starts a new count.
            let mut retired = 0;
            for cut in 0..192 {
                if cut % 13 == 12 {
                    #[cfg(feature = "fold-coverage")]
                    {
                        collect_coverage(&mut coverage, &mut cpu);
                        collect_coverage(&mut reference_coverage, &mut reference);
                    }
                    retired += cpu.retired();
                    cpu = copy_masked(&cpu, mask);
                    reference = general_copy(&reference, mask);
                }
                let now = cpu.now();
                bus.bound = if cut % 7 == 0 { now } else { u64::MAX };
                peer.bound = bus.bound;
                let limit = Limit {
                    until: if cut % 5 == 0 { now + 7 } else { u64::MAX },
                    steps: 1 + cut % 9,
                };
                compare_store_cut(
                    &mut cpu,
                    &mut reference,
                    &mut bus,
                    &mut peer,
                    limit,
                    (prefix, delivery, cut),
                );
            }
            retired += cpu.retired();
            assert!(retired > 16, "{prefix:08x} {delivery:?}");
            #[cfg(feature = "fold-coverage")]
            {
                collect_coverage(&mut coverage, &mut cpu);
                collect_coverage(&mut reference_coverage, &mut reference);
            }
        }
    }
    #[cfg(feature = "fold-coverage")]
    {
        println!("Directed uncached fetch cuts: {coverage:?}");
        assert!(coverage.uncached_fetch_inline > 0);
        assert!(coverage.uncached_fetch_posted > 0);
        assert!(coverage.uncached_fetch_granted > 0);
        assert!(coverage.uncached_fetch_open_wait > 0);
        assert!(coverage.uncached_fetch_through > 0);
        assert!(coverage.uncached_fetch_ce_off > 0);
        assert!(coverage.uncached_fetch_retired > 0);
        assert_eq!(
            reference_coverage.uncached_fetch_through + reference_coverage.uncached_fetch_ce_off,
            0
        );
    }
}

#[test]
#[allow(clippy::too_many_lines)]
fn stores_match_at_issue_bus_and_retire_cuts() {
    // At 0x84 an ordinary store IFs 0x88, then writes 0x8c before the IF
    // for 0x8c. The slot version writes with a second-half redirect.
    let mut words = [0x0009; 32];
    words[2] = 0x2122; // MOV.L R2,@R1
    words[6] = 0x7001;
    words[7] = 0x001b;
    words[10] = 0x001b; // Address error handler at 0x94.
    words[17] = 0x7101;
    words[18] = 0x001b;
    #[cfg(feature = "fold-coverage")]
    let mut coverage = top_sh7604::FoldCoverage::default();
    for (addr, value, store, setup, delivery) in [
        (0x8c, 0x7002_001b, 0x2122, None, StoreDelivery::Inline),
        (0x48c, 0x7002_001b, 0x2122, None, StoreDelivery::Inline),
        (
            0x2000_008c,
            0x7002_001b,
            0x2122,
            None,
            StoreDelivery::Inline,
        ),
        (
            0x340,
            0x129a_3344,
            0x2122,
            None,
            StoreDelivery::InlineClosesBound,
        ),
        (0x8c, 0x7002_001b, 0x2122, None, StoreDelivery::Granted),
        (0x8c, 0x7002_001b, 0x2122, None, StoreDelivery::Posted),
        (0x8c, 0x7002_001b, 0x2122, None, StoreDelivery::OpenWait),
        (0x343, 0x129a_3344, 0x2122, None, StoreDelivery::Inline),
        (0x4000_0080, 0, 0x2122, None, StoreDelivery::Inline),
        (0x6000_0080, 0, 0x2122, None, StoreDelivery::Inline),
        (
            0x8000_0c8c,
            0x7002_001b,
            0x2122,
            None,
            StoreDelivery::Inline,
        ),
        (
            0xa000_008c,
            0x7002_001b,
            0x2122,
            None,
            StoreDelivery::Inline,
        ),
        (
            0xc000_0c8c,
            0x7002_001b,
            0x2122,
            None,
            StoreDelivery::Inline,
        ),
        (0xffff_fe92, 0x10, 0x2121, None, StoreDelivery::Inline),
        (0xffff_ff80, 0x340, 0x2122, None, StoreDelivery::Inline),
        (
            0xffff_ffe0,
            0xa55a_0012,
            0x2122,
            None,
            StoreDelivery::Inline,
        ),
        (
            0xffff_fe92,
            0x11,
            0x2121,
            Some(0x0009),
            StoreDelivery::Granted,
        ),
        (
            0x344,
            0x129a_3344,
            0x2126,
            Some(0xa00b),
            StoreDelivery::Inline,
        ),
        (
            0x344,
            0x129a_3344,
            0x2126,
            Some(0xa00b),
            StoreDelivery::Posted,
        ),
        (
            0x344,
            0x129a_3344,
            0x2126,
            Some(0xa00b),
            StoreDelivery::Granted,
        ),
        (
            0x344,
            0x129a_3344,
            0x2126,
            Some(0xa00b),
            StoreDelivery::OpenWait,
        ),
        // Second-half store in a slot with an IF to a cold target lead.
        (
            0x340,
            0x129a_3344,
            0x2122,
            Some(0xa013),
            StoreDelivery::Inline,
        ),
        (
            0x340,
            0x129a_3344,
            0x2122,
            Some(0xa00a),
            StoreDelivery::Inline,
        ),
        // A load to the predecrement register prevents sharing its MA with
        // the second-half store. Use a cached operand so the load drains too.
        (
            0x344,
            0x129a_3344,
            0x2126,
            Some(0x6132),
            StoreDelivery::Inline,
        ),
        // Clear CE but leave the already fetched second-half store intact.
        (0xffff_fe92, 0, 0x2121, Some(0x2322), StoreDelivery::Inline),
        // Operand IF crosses a cold line.
        (
            0x340,
            0x129a_3344,
            0x2122,
            Some(0x0008),
            StoreDelivery::Inline,
        ),
    ] {
        let mut program = words;
        let mut regs = REGS;
        regs.r[1] = addr;
        regs.r[2] = value;
        regs.r[3] = 0x340;
        regs.r[15] = 0x400;
        if let Some(word) = setup {
            match word {
                0xa00a => {
                    // The branch is in the second half, so its slot is first-half.
                    program[2] = 0x0009;
                    program[3] = word;
                    program[4] = store;
                }
                0xa00b | 0xa013 | 0x6132 => {
                    program[2] = word;
                    program[3] = store;
                }
                0x2322 => {
                    program[2] = store;
                    program[3] = word;
                }
                0x0008 => {
                    program[2] = 0x0009;
                    program[6] = store;
                    program[7] = 0x0009;
                }
                _ => program[2] = store,
            }
        } else {
            program[2] = store;
        }
        if matches!(addr, 0xffff_ff80 | 0xffff_ffe0) {
            program[3] = 0x6312; // MOV.L @R1,R3 reads the peripheral back.
        }
        let mut ram = Ram::program(&program, false);
        ram.bytes[9 * 4..10 * 4].copy_from_slice(&0x94_u32.to_be_bytes());
        if setup == Some(0x6132) {
            ram.bytes[0x340..0x344].copy_from_slice(&0x344_u32.to_be_bytes());
        }
        let config = Config {
            io_bus_wait: setup == Some(0x0009),
            array_mirrors: matches!(addr >> 29, 4 | 5),
            ..CONFIG
        };
        let mut initial = chip_with(config, false);
        step(&mut initial, &mut ram, 2);
        let mut lines = vec![0x80, 0x480];
        if matches!(setup, Some(0xa00a | 0xa00b)) {
            lines.push(0xa0);
        }
        if setup == Some(0x6132) {
            lines.push(0x340);
        }
        regs.pc = initial.state().regs.pc;
        seed_store_cache(&mut initial, &ram, regs, &lines);
        for ticks in 1..=22 {
            for steps in [1, 4, 6, 8, 10, 11, 12, 14, 20, 64] {
                let mut cpu = copy_chip(&initial);
                let mut reference = copy_chip(&initial);
                reference.set_fast_paths(false);
                let mut bus = StoreBus::new(ram.clone(), delivery);
                let mut other = bus.clone();
                let limit = Limit {
                    until: initial.now() + ticks * 7,
                    steps,
                };
                let context = (addr, store, setup, delivery);
                compare_store_cut(
                    &mut cpu,
                    &mut reference,
                    &mut bus,
                    &mut other,
                    limit,
                    context,
                );
                #[cfg(feature = "fold-coverage")]
                collect_store_coverage(&mut coverage, &mut cpu);
                cpu = copy_chip(&cpu);
                for _ in 0..4 {
                    bus.bound = u64::MAX;
                    other.bound = u64::MAX;
                    let limit = Limit {
                        until: u64::MAX,
                        steps: 32,
                    };
                    compare_store_cut(
                        &mut cpu,
                        &mut reference,
                        &mut bus,
                        &mut other,
                        limit,
                        context,
                    );
                }
                if addr == 0x8c {
                    assert_eq!(cpu.state().regs.r[0], 2, "{context:?}");
                } else if addr == 0x2000_008c {
                    assert_eq!(cpu.state().regs.r[0], 1, "{context:?}");
                    assert_eq!(&bus.ram.bytes[0x8c..0x90], &0x7002_001b_u32.to_be_bytes());
                }
                if addr == 0xffff_fe92 {
                    assert_eq!(cpu.state().cache.ccr, value.to_le_bytes()[0] & 0xcf);
                } else if addr == 0xffff_ff80 {
                    assert_eq!(cpu.state().regs.r[3], 0x340);
                } else if addr == 0xffff_ffe0 {
                    assert_eq!(cpu.state().regs.r[3], 0x12);
                }
                if addr == 0x340 && setup.is_none() {
                    assert!(cpu.state().cache.lookup(addr).is_none());
                }
                #[cfg(feature = "fold-coverage")]
                collect_store_coverage(&mut coverage, &mut cpu);
            }
        }
    }
    #[cfg(feature = "fold-coverage")]
    {
        println!("Directed store cuts: {coverage:?}");
        for (name, count) in [
            ("hits", coverage.store_hits),
            ("misses", coverage.store_misses),
            ("through", coverage.store_through),
            ("code line", coverage.store_code_line),
            ("code set", coverage.store_code_set),
            ("slots", coverage.store_slots),
            ("slot retired", coverage.store_slot_retired),
            ("shared EX load hazard", coverage.store_load_hazards),
            ("posted", coverage.store_posted),
            ("granted", coverage.store_granted),
            ("open wait", coverage.store_open_wait),
            ("done cut", coverage.store_done_cut),
            ("inline retired", coverage.store_retired),
            ("IF miss", coverage.store_if_miss),
            ("lead cut", coverage.store_lead_cut),
            ("unaligned", coverage.store_unaligned),
            ("purge", coverage.store_special[2]),
            ("address array", coverage.store_special[3]),
            ("data mirror", coverage.store_special[4]),
            ("through mirror", coverage.store_special[5]),
            ("data array", coverage.store_special[6]),
            ("on-chip I/O", coverage.store_special[7]),
        ] {
            assert!(count > 0, "{name}");
        }
    }
}

#[test]
fn store_forms_latch_exact_address_size_and_value() {
    use top_bus::Size::{Byte, Long, Word};

    // MOV direct, predecrement, indexed, displacement and GBR forms.
    // Hit the stage path too, since its operand calculation is shared.
    let cases = [
        (0x2120, 0x340, Byte, 0x78, 0x340),
        (0x2121, 0x340, Word, 0x5678, 0x340),
        (0x2122, 0x340, Long, 0x1234_5678, 0x340),
        (0x2124, 0x33f, Byte, 0x78, 0x33f),
        (0x2125, 0x33e, Word, 0x5678, 0x33e),
        (0x2126, 0x33c, Long, 0x1234_5678, 0x33c),
        (0x2116, 0x33c, Long, 0x340, 0x33c),
        (0x0124, 0x344, Byte, 0x78, 0x340),
        (0x0125, 0x344, Word, 0x5678, 0x340),
        (0x0126, 0x344, Long, 0x1234_5678, 0x340),
        (0x8013, 0x343, Byte, 4, 0x340),
        (0x8113, 0x346, Word, 4, 0x340),
        (0x1123, 0x34c, Long, 0x1234_5678, 0x340),
        (0xc005, 0x3c5, Byte, 4, 0x340),
        (0xc105, 0x3ca, Word, 4, 0x340),
        (0xc205, 0x3d4, Long, 4, 0x340),
        (0xc285, 0x5d4, Long, 4, 0x340),
    ];
    for (word, addr, size, data, r1) in cases {
        for fast in [true, false] {
            let words = [0x0009, 0x0009, word, 0x001b, 0x0009, 0x0009];
            let mut ram = Ram::program(&words, false);
            let mut cpu = chip(false);
            step(&mut cpu, &mut ram, 2);
            let mut regs = cpu.state().regs;
            regs.r[0..3].copy_from_slice(&[4, 0x340, 0x1234_5678]);
            regs.gbr = 0x3c0;
            seed_store_cache(&mut cpu, &ram, regs, &[0x80]);
            cpu.set_fast_paths(fast);
            let mut bus = StoreBus::new(ram, StoreDelivery::Inline);
            let limit = Limit {
                until: u64::MAX,
                steps: 32,
            };
            cpu.run(&mut bus, &INPUTS, limit);
            let writes: Vec<_> = bus
                .completed
                .iter()
                .filter(|req| req.kind.is_write())
                .collect();
            assert_eq!(writes.len(), 1, "{word:#06x} fast={fast}");
            assert_eq!(
                (writes[0].addr, writes[0].size, writes[0].data),
                (addr, size, data),
                "{word:#06x} fast={fast}"
            );
            assert_eq!(cpu.state().regs.r[1], r1, "{word:#06x} fast={fast}");
            #[cfg(feature = "fold-coverage")]
            if fast {
                assert_eq!(cpu.take_fold_coverage().store_retired, 1);
            }
        }
    }
}

#[test]
fn store_keeps_the_older_ma_irl_sample_when_ex_shares_its_slot() {
    // The second store's EX shares the older MA. IRL can change in the
    // intervening bus wait while both pin levels remain below the mask.
    let mut ram = Ram::program(&[0x0009, 0x0009, 0x2122, 0x2122, 0x001b, 0x0009], false);
    let mut initial = chip(false);
    step(&mut initial, &mut ram, 2);
    let mut regs = initial.state().regs;
    regs.sr = 0xf0;
    regs.r[1] = 0x340;
    seed_store_cache(&mut initial, &ram, regs, &[0x80]);
    for offset in 0..=10 {
        for steps in 5..=18 {
            let inputs = Inputs {
                irl: top_bus::Received {
                    level: 8,
                    since: initial.now() + offset * 7,
                    edge_id: 1,
                },
                ..INPUTS
            };
            let mut cpu = copy_chip(&initial);
            let mut reference = copy_chip(&initial);
            reference.set_fast_paths(false);
            let mut bus = StoreBus::new(ram.clone(), StoreDelivery::Inline);
            let mut peer = bus.clone();
            let limit = Limit {
                until: u64::MAX,
                steps,
            };
            assert_eq!(
                cpu.run(&mut bus, &inputs, limit),
                reference.run(&mut peer, &inputs, limit)
            );
            assert_eq!(
                hash(&cpu),
                hash(&reference),
                "IRL offset {offset}, {limit:?}"
            );
            assert_eq!(bus.completed, peer.completed);
        }
    }
}

/// Run one cached program with and without the fast paths, cut at every
/// step budget up to `cuts`, then to its end. Compare the stop, the scalar
/// state, the cache data array and memory.
fn fast_paths_agree_at_every_cut(words: &[u16], regs: Registers, lines: &[u32], cuts: u32) {
    let mut ram = Ram::program(words, false);
    ram.bytes[0x340..0x344].copy_from_slice(&0x0bad_cafe_u32.to_be_bytes());
    let mut initial = chip(false);
    step(&mut initial, &mut ram, 2);
    let regs = Registers {
        pc: initial.state().regs.pc,
        ..regs
    };
    seed_store_cache(&mut initial, &ram, regs, lines);
    for first in 1..=cuts {
        let mut cpu = copy_chip(&initial);
        let mut reference = copy_chip(&initial);
        reference.set_fast_paths(false);
        let mut bus = ram.clone();
        let mut other = ram.clone();
        for steps in [first, 64] {
            let limit = Limit {
                until: u64::MAX,
                steps,
            };
            assert_eq!(
                cpu.run(&mut bus, &INPUTS, limit),
                reference.run(&mut other, &INPUTS, limit),
                "cut {first}"
            );
            assert_eq!(hash(&cpu), hash(&reference), "cut {first}");
            assert_eq!(cpu.cache_data(), reference.cache_data(), "cut {first}");
            assert_eq!(bus.bytes, other.bytes, "cut {first}");
        }
        assert_eq!(&bus.bytes[0x340..0x344], &regs.r[2].to_be_bytes());
    }
}

#[test]
fn store_after_clearing_ce_leaves_a_valid_line_unchanged() {
    // 0x84 clears CCR.CE. Its operand IF had already brought 0x88, so the
    // second-half store at 0x8a still has a decoded pair and a successor.
    // The line at 0x340 keeps a valid tag, but with CE clear the store
    // must neither update its data nor touch its LRU.
    let words = [
        0x0009, 0x0009, 0x2100, 0x0009, 0x0009, 0x2322, 0x001b, 0x0009,
    ];
    let mut regs = REGS;
    regs.r[1] = 0xffff_fe92;
    regs.r[2] = 0x1234_5678;
    regs.r[3] = 0x340;
    fast_paths_agree_at_every_cut(&words, regs, &[0x80, 0x340], 24);
}

#[test]
fn taken_bt_to_a_second_half_store_keeps_its_id_fetch() {
    // BT at 0x82 is taken to 0x8e. The target IF brings only 0x8c, so the
    // store at 0x8e needs its own IF of 0x90 before it can issue. The
    // redirect refills through RefillId, which the store drain must not
    // take over.
    let words = [
        0x0018, 0x8904, 0x0009, 0x0009, 0x0009, 0x0009, 0x0009, 0x2122, 0x001b, 0x0009,
    ];
    let mut regs = REGS;
    regs.r[1] = 0x340;
    regs.r[2] = 0x1234_5678;
    for lines in [&[0x80, 0x90, 0x340][..], &[0x80, 0x340], &[0x80]] {
        fast_paths_agree_at_every_cut(&words, regs, lines, 24);
    }
}

#[test]
fn stores_stop_at_a_bus_bound_like_the_stage_machine() {
    // A peer's sync point arrives as the bus bound, not the run limit. It
    // can fall between a store's issue and its MA, or inside its write.
    // Neither path may start a bus cycle at or past it.
    let mut words = [0x0009; 32];
    words[2] = 0x2122; // 0x84: MOV.L R2,@R1, first half
    words[3] = 0x2122; // 0x86: chained second-half store
    words[5] = 0x2122; // 0x8a: second-half store after a register form
    words[7] = 0x001b;
    for (addr, lines) in [(0x8c, &[0x80, 0x480][..]), (0x340, &[0x80, 0x480])] {
        let mut ram = Ram::program(&words, false);
        let mut initial = chip(false);
        step(&mut initial, &mut ram, 2);
        let mut regs = REGS;
        regs.pc = initial.state().regs.pc;
        regs.r[1] = addr;
        regs.r[2] = 0x7002_001b;
        seed_store_cache(&mut initial, &ram, regs, lines);
        for ticks in 1..=40 {
            for steps in [3, 5, 64] {
                let mut cpu = copy_chip(&initial);
                let mut reference = copy_chip(&initial);
                reference.set_fast_paths(false);
                let mut bus = StoreBus::new(ram.clone(), StoreDelivery::Inline);
                bus.bound = initial.now() + ticks * 7;
                let mut other = bus.clone();
                let context = (addr, ticks);
                let limit = Limit {
                    until: u64::MAX,
                    steps,
                };
                compare_store_cut(
                    &mut cpu,
                    &mut reference,
                    &mut bus,
                    &mut other,
                    limit,
                    context,
                );
                bus.bound = u64::MAX;
                other.bound = u64::MAX;
                let limit = Limit {
                    until: u64::MAX,
                    steps: 64,
                };
                compare_store_cut(
                    &mut cpu,
                    &mut reference,
                    &mut bus,
                    &mut other,
                    limit,
                    context,
                );
            }
        }
    }
}

#[test]
fn store_keeps_the_bus_data_a_write_returns() {
    // With an unprescribed purge read, a long read of the purge space
    // returns the last bus data. After a store that is what the write
    // cycle returned, which this bus makes differ from the stored value.
    let mut words = [0x0009; 32];
    words[2] = 0x2122; // 0x84: MOV.L R2,@R1
    words[3] = 0x6542; // 0x86: MOV.L @R4,R5 from 0x40000080
    words[5] = 0x001b;
    for (addr, delivery) in [
        (0x8c, StoreDelivery::Inline),
        (0x340, StoreDelivery::Inline),
        (0x8c, StoreDelivery::Granted),
        (0x340, StoreDelivery::Posted),
    ] {
        let mut ram = Ram::program(&words, false);
        let mut initial = chip(false);
        step(&mut initial, &mut ram, 2);
        let mut regs = REGS;
        regs.pc = initial.state().regs.pc;
        regs.r[1] = addr;
        regs.r[2] = 0x7002_001b;
        regs.r[4] = 0x4000_0080;
        seed_store_cache(&mut initial, &ram, regs, &[0x80]);
        for steps in [1, 2, 3, 4, 5, 6, 64] {
            let mut cpu = copy_chip(&initial);
            let mut reference = copy_chip(&initial);
            reference.set_fast_paths(false);
            let mut bus = StoreBus::new(ram.clone(), delivery);
            bus.scramble_writes = true;
            let mut other = bus.clone();
            let context = (addr, delivery);
            for steps in [steps, 64, 64] {
                let limit = Limit {
                    until: u64::MAX,
                    steps,
                };
                compare_store_cut(
                    &mut cpu,
                    &mut reference,
                    &mut bus,
                    &mut other,
                    limit,
                    context,
                );
            }
            assert_eq!(cpu.state().regs.r[5], !0x7002_001b, "{context:?}");
        }
    }
}

#[test]
fn icr_low_byte_selects_external_acknowledge_in_both_bus_modes() {
    for io_bus_wait in [false, true] {
        for (initial, low, expected) in [(0, 1, 0x41), (1, 0, 0x47)] {
            let config = Config {
                io_bus_wait,
                external_vectors: true,
                ..CONFIG
            };
            let mut cpu = chip_with(config, false);
            let mut s = *cpu.state();
            s.regs.r[1] = 0xffff_fee0;
            s.regs.r[2] = initial;
            s.regs.r[3] = low;
            s.regs.r[4] = 0xffff_fee1;
            cpu.load_scalars(&s);
            let mut bus = Ram::program(
                &[
                    0x2121, // mov.w r2,@r1
                    0x2430, // mov.b r3,@r4 (VECMD)
                    0x2100, // mov.b r0,@r1 (NMIE)
                    0x400e, // ldc r0,sr
                    0x0009, 0x001b, 0x0009,
                ],
                true,
            );
            // The test bus indexes the IACK byte by level. At level 14
            // automatic vectoring instead fetches the entry for 47h.
            bus.bytes[14] = 0x41;
            for (vector, entry) in [(0x41, 0x180_u32), (0x47, 0x1a0)] {
                bus.bytes[4 * vector..4 * vector + 4].copy_from_slice(&entry.to_be_bytes());
                let pc = entry as usize;
                bus.bytes[pc..pc + 2].copy_from_slice(&0x001b_u16.to_be_bytes());
            }
            let mut inputs = INPUTS;
            inputs.irl.level = 1;
            cpu.run(
                &mut bus,
                &inputs,
                Limit {
                    until: 10_000,
                    steps: 128,
                },
            );
            let target = if expected == 0x41 { 0x180 } else { 0x1a0 };
            assert_eq!(
                cpu.state().regs.pc,
                target + 2,
                "bus wait {io_bus_wait}, VECMD {low}"
            );
            assert_eq!(cpu.state().regs.r[15], 1024 - 8);
        }
    }
}

/// Runs a program with `ALIAS_MASK` on the fast paths and on the general loop
/// until it sleeps, with reloads at several distances, and returns its
/// registers. Each word of `code` is a word of the program at 0x80 or of the
/// routine at 0x340, as the decoder has to see it at that address.
fn run_aliased(program: &[u16], routine: [u16; 8], regs: Registers, ccr: u8) -> [u32; 16] {
    const CUTS: u32 = 480;
    let mut ram = Ram::program(program, false);
    for (i, word) in routine.iter().enumerate() {
        ram.bytes[0x340 + 2 * i..0x342 + 2 * i].copy_from_slice(&word.to_be_bytes());
    }
    encipher(&mut ram, ALIAS_MASK, 0x80..0x100);
    encipher(&mut ram, ALIAS_MASK, 0x340..0x350);
    let mut initial = chip(false);
    step(&mut initial, &mut ram, 2);
    let mut state = *initial.state();
    state.regs = Registers {
        pc: state.regs.pc,
        ..regs
    };
    state.cache.configure(ccr);
    initial.load_scalars(&state);
    let mask = Some(ALIAS_MASK);
    let mut result = None;
    for defer in [false, true] {
        for reload in [1, 5, 17, CUTS + 1] {
            let context = (ccr, defer, reload);
            let mut cpu = copy_masked(&initial, mask);
            let mut reference = general_copy(&initial, mask);
            let mut bus = ram.clone();
            bus.defer = defer;
            let mut peer = bus.clone();
            for cut in 1..=CUTS {
                let limit = Limit {
                    until: u64::MAX,
                    steps: 1 + cut % 7,
                };
                assert_eq!(
                    cpu.run(&mut bus, &INPUTS, limit),
                    reference.run(&mut peer, &INPUTS, limit),
                    "{context:?} cut {cut}"
                );
                assert_eq!(hash(&cpu), hash(&reference), "{context:?} cut {cut}");
                assert_eq!(cpu.cache_data(), reference.cache_data(), "{context:?}");
                assert_eq!(bus.bytes, peer.bytes, "{context:?} cut {cut}");
                assert_eq!(bus.pending, peer.pending, "{context:?} cut {cut}");
                if cut % reload == 0 {
                    cpu = copy_masked(&cpu, mask);
                    reference = general_copy(&reference, mask);
                }
            }
            let registers = cpu.state().regs.r;
            assert_eq!(*result.get_or_insert(registers), registers, "{context:?}");
        }
    }
    result.unwrap()
}

/// At 0x340: RTS with ADD #1,R0 in its slot. Where address bit 10 is set the
/// same bytes read NOP; ADD #3,R0; RTS; NOP.
const ROUTINE: [u16; 8] = [
    0x000b, 0x7001, 0x0009, 0x000b, 0x0009, 0x0009, 0x0009, 0x0009,
];
/// Four-way and two-way replacement. Both fill way three first, and the
/// address array selects way three.
const WAY_MODES: [u8; 2] = [0xc1, 0xc9];

#[test]
fn a_masked_line_is_decoded_again_when_the_address_array_moves_it() {
    // JSR @R1; the address-array write gives the same line the address 0x740
    // without a write to its bytes; JSR @R4; SLEEP.
    let program = [
        0x410b, 0x0009, 0x2322, 0x440b, 0x0009, 0x001b, 0x0009, 0x0009,
    ];
    let mut regs = REGS;
    regs.r[1] = 0x340;
    regs.r[3] = 0x6000_0744;
    regs.r[4] = 0x740;
    for ccr in WAY_MODES {
        assert_eq!(run_aliased(&program, ROUTINE, regs, ccr)[0], 1 + 3);
    }
}

#[test]
fn masked_lines_of_one_set_keep_their_own_decoding_across_refills() {
    // Five addresses compete for the ways of one set, and the first returns.
    let program = [
        0x410b, 0x0009, 0x420b, 0x0009, 0x430b, 0x0009, 0x440b, 0x0009, 0x450b, 0x0009, 0x410b,
        0x0009, 0x001b, 0x0009,
    ];
    let mut regs = REGS;
    regs.r[1..6].copy_from_slice(&[0x340, 0x740, 0xb40, 0xf40, 0x1340]);
    for ccr in WAY_MODES {
        let registers = run_aliased(&program, ROUTINE, regs, ccr);
        assert_eq!(registers[0], 1 + 3 + 1 + 3 + 1 + 1);
    }
}

#[test]
fn a_masked_line_follows_a_purge_and_its_data_reads_stay_raw() {
    // Call; read the line as data; write another routine through the
    // cache-through alias; purge the line; call; read again; SLEEP.
    let program = [
        0x410b, 0x0009, 0x6712, 0x2322, 0x2522, 0x410b, 0x0009, 0x6612, 0x001b, 0x0009,
    ];
    let mut regs = REGS;
    regs.r[1] = 0x340;
    regs.r[2] = enciphered(ALIAS_MASK, 0x340, 0x000b_7010);
    regs.r[3] = 0x2000_0340;
    regs.r[5] = 0x4000_0340;
    for ccr in WAY_MODES {
        let registers = run_aliased(&program, ROUTINE, regs, ccr);
        assert_eq!(registers[0], 1 + 16);
        assert_eq!(registers[7], enciphered(ALIAS_MASK, 0x340, 0x000b_7001));
        assert_eq!(registers[6], regs.r[2]);
    }
}

#[test]
fn masked_code_written_through_the_data_array_is_decoded_again() {
    // Call; replace the first pair in way three; call; read it as data; then
    // call the array itself, whose own address has bit 10 set; SLEEP.
    let program = [
        0x410b, 0x0009, 0x2322, 0x410b, 0x0009, 0x6612, 0x430b, 0x0009, 0x001b, 0x0009,
    ];
    let mut regs = REGS;
    regs.r[1] = 0x340;
    regs.r[2] = enciphered(ALIAS_MASK, 0x340, 0x000b_7010);
    regs.r[3] = 0xc000_0f40;
    for ccr in WAY_MODES {
        let registers = run_aliased(&program, ROUTINE, regs, ccr);
        assert_eq!(registers[0], 1 + 16 + 18);
        assert_eq!(registers[6], regs.r[2]);
    }
}

#[test]
fn a_new_mask_drops_what_the_previous_one_decoded() {
    // A cached loop of ADD #1,R0 that the new mask turns into other words.
    let mut bus = Ram::program(&[0x7001, 0x0009, 0xaffc, 0x0009], false);
    let mut cpu = chip(true);
    step(&mut cpu, &mut bus, 128);
    assert!(cpu.state().regs.r[0] > 8);
    let mut reference = copy_chip(&cpu);
    reference.set_fast_paths(false);
    let mut peer = bus.clone();
    for core in [&mut cpu, &mut reference] {
        core.set_fetch_mask(Some(ADDRESS_MASK));
    }
    for cut in 0..64 {
        step(&mut cpu, &mut bus, 1 + cut % 5);
        step(&mut reference, &mut peer, 1 + cut % 5);
        assert_eq!(hash(&cpu), hash(&reference), "cut {cut}");
        assert_eq!(bus.bytes, peer.bytes, "cut {cut}");
    }
}

#[test]
#[should_panic(expected = "a processor with a fetch mask has no Play turns")]
fn a_masked_processor_has_no_play_line() {
    let mut cpu = chip(true);
    cpu.set_fetch_mask(Some(ADDRESS_MASK));
    let _ = cpu.play_line();
}

/// Records what the observer hears about the physical accesses.
struct OriginBus {
    ram: Ram,
    origins: Vec<String>,
    /// Data of each instruction fetch served by the cache array at 0x340.
    fetched: Vec<u32>,
}
impl Bus<ProcessorTime> for OriginBus {
    const OBSERVED: bool = true;
    fn until(&self) -> u64 {
        u64::MAX
    }
    fn charge(&mut self, n: u16) -> u32 {
        u32::from(n)
    }
    fn abandon(&mut self, master: u8, at: u64) -> u64 {
        self.ram.abandon(master, at)
    }
    fn dismiss(&mut self, master: u8, at: u64) {
        self.ram.dismiss(master, at);
    }
    fn granted(&self, master: u8, seq: u32) -> bool {
        self.ram.granted(master, seq)
    }
    fn cycle(&mut self, r: &ProcessorRequest) -> Access {
        self.ram.cycle(r)
    }
    fn finish(&mut self, master: u8, seq: u32) -> Finish {
        self.ram.finish(master, seq)
    }
    fn sh2_origin(&mut self, _: u8, origin: impl FnOnce() -> top_bus::observe::Sh2Origin) {
        let origin = origin();
        if let top_bus::observe::Sh2Origin::Array {
            address: 0x340,
            kind: top_bus::CycleKind::Fetch,
            data,
            ..
        } = origin
        {
            self.fetched.push(data);
        }
        self.origins.push(format!("{origin:?}"));
    }
}

#[test]
fn the_observer_hears_the_raw_word_of_a_masked_fetch_on_both_paths() {
    // Two calls of the routine at 0x340: a fill, then a hit.
    let mut ram = Ram::program(&[0x410b, 0x0009, 0x410b, 0x0009, 0x001b, 0x0009], false);
    for (i, word) in ROUTINE.iter().enumerate() {
        ram.bytes[0x340 + 2 * i..0x342 + 2 * i].copy_from_slice(&word.to_be_bytes());
    }
    encipher(&mut ram, ALIAS_MASK, 0x80..0x100);
    encipher(&mut ram, ALIAS_MASK, 0x340..0x350);
    let [fast, general] = [true, false].map(|fast| {
        let mut cpu = chip(true);
        cpu.set_fetch_mask(Some(ALIAS_MASK));
        cpu.set_fast_paths(fast);
        let mut state = *cpu.state();
        state.regs.r[1] = 0x340;
        cpu.load_scalars(&state);
        let mut bus = OriginBus {
            ram: ram.clone(),
            origins: Vec::new(),
            fetched: Vec::new(),
        };
        cpu.run(
            &mut bus,
            &INPUTS,
            Limit {
                until: u64::MAX,
                steps: 400,
            },
        );
        assert_eq!(cpu.state().regs.r[0], 2);
        bus
    });
    assert_eq!(fast.origins, general.origins);
    assert_eq!(fast.fetched, general.fetched);
    assert!(!fast.fetched.is_empty());
    let raw = enciphered(ALIAS_MASK, 0x340, 0x000b_7001);
    assert!(fast.fetched.iter().all(|&data| data == raw));
}
