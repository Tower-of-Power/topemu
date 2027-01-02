// SPDX-License-Identifier: MPL-2.0
//! Project-authored SH-2 firmware. All observations are from CPU stores,
//! physical strobes, peripheral events, RAM or the final video output.
//! Single-source expectations follow docs/research/cps3/README.md §§2–9.

use super::*;
use alloc::vec;
use core::num::NonZeroU64;
use top_state::{
    MachineIdentity, Scratch, Slot, Stateful, Synced, file, load, save, scalar_hash, xxh64,
};
use top_time::Time;

mod beats;
mod cartridge;
mod disc;
mod display;
mod edges;
mod sound;
mod storage;

const RAM: u32 = 0x0200_0000;
const THROUGH: u32 = 0x2000_0000;
const LIST: u32 = 0x0400_0000;
const COLOUR: u32 = 0x0408_0000;
const PPU: u32 = 0x040c_0000;
const PCM: u32 = 0x040e_0000;
const TILE: u32 = 0x0410_0000;
const INPUT: u32 = 0x0500_0000;
const TIMING: Timing = Timing {
    ports: [Port {
        width: 4,
        waits: [0; 4],
        idle: [0; 4],
        undriven: [255; 4],
    }; 4],
    flash_cycles: [256, 512, 1024],
    dma_cycles: 2,
    list_cycles: 100,
};

fn test_cart() -> Cartridge {
    Cartridge {
        profile: *b"test plain bytes",
        key: [0; 2],
        decode: |_, _, _, byte| byte,
        fetch: None,
    }
}

struct Program {
    image: Box<[u8]>,
    pc: usize,
    pool: Vec<(usize, u32)>,
}

impl Program {
    fn new() -> Self {
        let mut p = Self {
            image: vec![0; BOOT_BYTES].into_boxed_slice(),
            pc: 0x200,
            pool: Vec::new(),
        };
        p.vector(0, 0x200);
        p.vector(1, RAM + 0x80000);
        p
    }

    fn vector(&mut self, n: usize, value: u32) {
        self.image[n * 4..n * 4 + 4].copy_from_slice(&value.to_be_bytes());
    }

    fn op(&mut self, insn: u16) {
        self.image[self.pc..self.pc + 2].copy_from_slice(&insn.to_be_bytes());
        self.pc += 2;
    }

    // MOV.L @(disp,PC),Rn. Branch around pools before disp exceeds eight bits.
    fn literal(&mut self, reg: u16, value: u32) {
        if self.pool.len() == 64 {
            self.flush();
        }
        self.pool.push((self.pc, value));
        self.op(0xd000 | reg << 8);
    }

    fn flush(&mut self) {
        if self.pool.is_empty() {
            return;
        }
        let branch = self.pc;
        let begin = (branch + 7) & !3;
        let end = begin + self.pool.len() * 4;
        self.op(0xa000 | u16::try_from((end - branch - 4) / 2).unwrap());
        self.op(9);
        for (i, (pc, value)) in self.pool.drain(..).enumerate() {
            let at = begin + i * 4;
            self.image[pc + 1] = u8::try_from((at - ((pc + 4) & !3)) / 4).unwrap();
            self.image[at..at + 4].copy_from_slice(&value.to_be_bytes());
        }
        self.pc = end;
    }

    fn write(&mut self, address: u32, value: u32, size: u16) {
        self.literal(1, address);
        self.literal(2, value);
        self.op(0x2120 | size); // MOV.B/W/L R2,@R1
    }
    fn byte(&mut self, address: u32, value: u8) {
        self.write(address, u32::from(value), 0);
    }
    fn word(&mut self, address: u32, value: u16) {
        self.write(address, u32::from(value), 1);
    }
    fn long(&mut self, address: u32, value: u32) {
        self.write(address, value, 2);
    }
    fn read(&mut self, address: u32, size: u16, result: u32) {
        self.literal(1, address);
        self.op(0x6210 | size); // MOV.B/W/L @R1,R2
        self.literal(1, RAM + THROUGH + result);
        self.op(0x2122);
    }

    fn pause(&mut self, n: usize) {
        self.flush();
        for _ in 0..n {
            self.op(9);
        }
    }

    fn finish(mut self) -> Box<[u8]> {
        self.op(0x001b); // SLEEP
        self.op(0xaffe); // BRA .
        self.op(9);
        self.flush();
        self.image
    }

    fn board(self, chips: Vec<Chip>) -> Board {
        Board::new(self.finish(), chips, Some(test_cart()), TIMING, true).unwrap()
    }
}

fn chip(slot: u8, n: u8) -> Chip {
    Chip {
        slot,
        chip: n,
        bytes: vec![255; CHIP_BYTES].into_boxed_slice(),
    }
}

fn pair(bytes: &[u8]) -> Vec<Chip> {
    let mut chips = vec![chip(3, 0), chip(3, 1)];
    for (i, &v) in bytes.iter().enumerate() {
        chips[i & 1].bytes[i >> 1] = v;
    }
    chips
}

fn result(board: &Board, offset: usize) -> u32 {
    u32::from_be_bytes(board.work_ram()[offset..offset + 4].try_into().unwrap())
}

fn trace(board: &mut Board, ticks: u64) -> Vec<(u64, Event)> {
    let mut events = Vec::new();
    board.advance(ticks, |at, e| events.push((at, e)));
    events
}

/// Reference for the event loop: visit the board at every tick.
fn every_tick(board: &mut Board, ticks: u64) -> Vec<(u64, Event)> {
    let mut events = Vec::new();
    board.video.begin();
    for _ in 0..ticks {
        board.step(&mut |at, e| events.push((at, e)));
    }
    board.video.draw();
    events
}

fn silent(board: &mut Board, ticks: u64) {
    board.advance(ticks, |_, _| {});
}

fn synced(board: Board) -> Synced<Board> {
    let mut m = Synced::new(
        board,
        NonZeroU64::MIN,
        &MachineIdentity {
            fingerprint: [1; 16],
            behaviour_epoch: 1,
            tables: 0,
            continuations: &[],
            host_event_capacity: 0,
        },
    )
    .unwrap();
    m.set_cut(Time::arcade(m.sys.tick()));
    m
}

fn digest(b: &Board) -> u64 {
    let mut hash = Xxh64::new(scalar_hash([1, 0, 0, 0], *b"AC3B", &b.scalars()));
    b.blocks(|block| hash.put(block.bytes()));
    hash.finish()
}

// Compare every timestamp and observable effect, then every scalar and RAM
// byte, with two distinct sets of caller boundaries, a silent replay,
// the loop that visits every tick and the Proved paths of the processor.
fn replay(board: Board, ticks: u64) -> Board {
    let mut m = synced(board);
    let mut slot = Slot::new(&m, m.sys.scalars());
    save(&mut m, &mut slot).unwrap();
    let reference = trace(&mut m.sys, ticks);
    let expected = digest(&m.sys);
    load(&mut m, &mut slot).unwrap();
    let mut events = Vec::new();
    for n in [1, ticks / 3, ticks - 1 - ticks / 3] {
        m.sys.advance(n, |at, e| events.push((at, e)));
    }
    assert_eq!(events, reference);
    assert_eq!(digest(&m.sys), expected);
    load(&mut m, &mut slot).unwrap();
    assert_eq!(every_tick(&mut m.sys, ticks), reference);
    assert_eq!(digest(&m.sys), expected);
    load(&mut m, &mut slot).unwrap();
    m.sys.set_balanced(true);
    assert_eq!(trace(&mut m.sys, ticks), reference);
    assert_eq!(digest(&m.sys), expected);
    m.sys.set_balanced(false);
    load(&mut m, &mut slot).unwrap();
    silent(&mut m.sys, ticks);
    assert_eq!(digest(&m.sys), expected);
    m.sys
}

#[test]
fn reset_vectors_split_into_waited_big_endian_strobes_and_resume_mid_read() {
    let mut p = Program::new();
    p.long(RAM, 0x1234_5678);
    p.byte(RAM + THROUGH + 1, 0xab);
    p.read(RAM, 2, 4);
    let mut timing = TIMING;
    timing.ports[0] = Port {
        width: 2,
        waits: [0, 1, 2, 3],
        idle: [0; 4],
        undriven: [255; 4],
    };
    let mut b = Board::new(p.finish(), vec![], Some(test_cart()), timing, false).unwrap();
    assert!(trace(&mut b, 35).is_empty());
    assert_eq!(
        trace(&mut b, 1),
        [(
            35,
            Event::Strobe {
                master: 0,
                kind: CycleKind::Read,
                address: 0,
                size: Size::Word,
                data: 0
            }
        )]
    );
    let b = replay(b, 5000);
    assert_eq!(result(&b, 4), 0x12ab_5678);
    assert_eq!(b.cpu().state().regs.r[15], RAM + 0x80000);
}

#[test]
fn bsc_width_and_wait_fields_change_the_physical_beats_without_mirroring() {
    let mut p = Program::new();
    p.long(0xffff_ffe4, 0xa55a_00f4); // BCR2 area 1, eight bits
    p.long(0xffff_ffe8, 0xa55a_0004); // WCR area 1, wait selector 1
    p.long(RAM, 0x1122_3344);
    p.read(0x0a00_0000, 2, 4);
    let mut timing = TIMING;
    timing.ports[1].waits = [0, 2, 4, 6];
    timing.ports[1].undriven = [9, 8, 7, 6];
    let mut b = Board::new(p.finish(), vec![], Some(test_cart()), timing, false).unwrap();
    let mut beats = Vec::new();
    b.advance(10_000, |at, e| {
        if let Event::Strobe {
            address,
            size,
            kind: CycleKind::Write,
            data,
            ..
        } = e
            && (RAM..RAM + 4).contains(&address)
        {
            beats.push((at, address, size, data));
        }
    });
    assert_eq!(beats.len(), 4);
    for (i, &(at, address, size, data)) in beats.iter().enumerate() {
        let lane = u32::try_from(i).unwrap();
        assert_eq!(
            (at - beats[0].0, address, size, data),
            (
                u64::from(lane) * 4 * CLOCK,
                RAM + lane,
                Size::Byte,
                17 * (lane + 1)
            )
        );
    }
    assert_eq!(result(&b, 4), 0x0908_0706);
}

#[test]
fn keyed_cartridge_distinguishes_vectors_instructions_operands_and_dma() {
    let mut p = Program::new();
    p.read(0x0600_0000, 2, 0);
    p.long(0xffff_ff80, 0x0600_0000);
    p.long(0xffff_ff84, RAM + 4);
    p.long(0xffff_ff88, 1);
    p.long(0xffff_ff8c, 0xa01);
    p.long(0xffff_ffb0, 1);
    let mut boot = p.finish();
    // Different test labels for the reset bytes and first opcode pair.
    for byte in &mut boot[..8] {
        *byte ^= 1;
    }
    for byte in &mut boot[0x200..0x204] {
        *byte ^= 2;
    }
    let cart = Cartridge {
        key: [1, 2],
        decode: |words, class, a, byte| {
            let label = match class {
                AccessClass::Reset => words[0].to_le_bytes()[0],
                AccessClass::Instruction if (0x200..0x204).contains(&a) => {
                    words[1].to_le_bytes()[0]
                }
                AccessClass::Operand if a >= 0x0600_0000 => 3,
                AccessClass::Dma => 4,
                _ => 0,
            };
            byte ^ label
        },
        ..test_cart()
    };
    let mut b = Board::new(boot, vec![chip(1, 0)], Some(cart), TIMING, false).unwrap();
    let events = trace(&mut b, 8000);
    assert!(events.iter().any(|(_, e)| matches!(
        e,
        Event::Strobe {
            master: 1,
            kind: CycleKind::Read,
            ..
        }
    )));
    assert_eq!(result(&b, 0), 0xfcff_ffff);
    assert_eq!(result(&b, 4), 0xfbff_ffff);
}

#[test]
fn cache_fill_restore_dmac_staleness_purge_and_direct_array_execution() {
    let mut p = Program::new();
    let target = RAM + 0x140;
    p.long(target, 1);
    p.long(RAM + 0x180, 2);
    p.byte(0xffff_fe92, 1);
    p.read(target, 2, 0);
    p.long(0xffff_ff80, RAM + 0x180);
    p.long(0xffff_ff84, target);
    p.long(0xffff_ff88, 1);
    p.long(0xffff_ff8c, 0xa01);
    p.long(0xffff_ffb0, 1);
    p.read(target, 2, 4);
    p.read(target + THROUGH, 2, 8);
    p.long(target + 0x4000_0000, 0);
    p.read(target, 2, 12);
    // Execute MOV #42,R3 and SLEEP inside the direct data array.
    p.byte(0xffff_fe92, 0);
    p.long(0xc000_0000, 0xe32a_001b);
    p.literal(1, 0xc000_0000);
    p.op(0x412b); // JMP @R1
    p.op(9);
    let mut b = p.board(vec![]);
    for _ in 0..2000 {
        silent(&mut b, CLOCK);
        if b.cpu().state().fill_beat() == Some(2) {
            break;
        }
    }
    assert_eq!(b.cpu().state().fill_beat(), Some(2));
    let b = replay(b, 20_000);
    assert_eq!([0, 4, 8, 12].map(|i| result(&b, i)), [1, 1, 2, 2]);
    assert_eq!(b.cpu().state().regs.r[3], 42);
}

#[test]
fn timer_compare_and_interval_watchdog_are_visible_to_firmware() {
    let mut p = Program::new();
    p.byte(0xffff_fe14, 0);
    p.byte(0xffff_fe15, 16);
    p.byte(0xffff_fe12, 0);
    p.byte(0xffff_fe13, 0);
    p.word(0xffff_fe80, 0xa520);
    p.word(0xffff_fe80, 0x5af8);
    p.pause(200);
    p.read(0xffff_fe11, 0, 0);
    p.read(0xffff_fe80, 0, 4);
    let mut b = p.board(vec![]);
    silent(&mut b, 30_000);
    assert_eq!(result(&b, 0) & 8, 8);
    assert_eq!(result(&b, 4) & 0x80, 0x80);
}

#[test]
fn restore_rejects_an_edge_on_the_tied_high_nmi_pin() {
    let mut board = Program::new().board(vec![]);
    silent(&mut board, CLOCK);
    assert!(Board::validate(&board.scalars(), board.config()).is_ok());
    let pins = top_sh7604::Inputs {
        reset: top_bus::AsyncIn::default(),
        irl: top_bus::Received {
            level: 15,
            ..top_bus::Received::default()
        },
        nmi: top_bus::Received {
            edge_id: 1,
            ..top_sh7604::Inputs::NMI_HIGH
        },
        external_break: top_sh7604::Inputs::BREAK_LOW,
    };
    board.cpu.observe_pins_at(&pins, CLOCK);
    assert!(Board::validate(&board.scalars(), board.config()).is_err());
}

#[test]
fn cps3_v1_file_keeps_a_partial_bus_grant_without_inventing_a_reset() {
    let mut m = synced(Program::new().board(vec![]));
    silent(&mut m.sys, 8);
    m.set_cut(Time::arcade(8));
    let expected = digest(&m.sys);
    let id = file::Identity {
        major: 1,
        release: 1,
        power: file::PowerOn::default(),
        fields: &[],
        manifest: &[],
    };
    let mut scratch = Scratch::new(m.sys.scalars());
    let (len, count) = file::buffer_requirements(&m, &id, &mut scratch).unwrap();
    let mut bytes = vec![0; len];
    let used = file::encode(&m, &id, &mut bytes, &mut scratch).unwrap();
    bytes.truncate(used);

    // File §3. The v1 AC3B payload ends after the coin meters. Drop the
    // seven-byte field header and u64 pulse, then reseal that chunk alone.
    let start = bytes
        .windows(9)
        .position(|w| w == b"AC3B\x01\0\0\0\x01")
        .unwrap();
    let chunk = &mut bytes[start..];
    let len = u32::from_be_bytes(chunk[19..23].try_into().unwrap()) - 15;
    let end = 23 + usize::try_from(len).unwrap();
    assert_eq!(&chunk[end..end + 7], &[0, 14, 4, 0, 0, 0, 8]);
    chunk[9..11].copy_from_slice(&1_u16.to_be_bytes());
    chunk[11..19].copy_from_slice(&0xf824_4962_d18b_424e_u64.to_be_bytes());
    chunk[19..23].copy_from_slice(&len.to_be_bytes());
    let seal = xxh64(0, &chunk[..end]);
    chunk[end..end + 8].copy_from_slice(&seal.to_be_bytes());
    bytes.drain(start + end + 8..start + end + 8 + 15);

    m.sys.reset();
    assert_ne!(digest(&m.sys), expected);
    let report = file::decode(
        &mut m,
        &id,
        &bytes,
        &mut scratch,
        &mut file::Directory::new(count),
        file::MediaPolicy::Require,
    )
    .unwrap();
    assert_eq!(report.compatibility, file::Compatibility::Migrated);
    assert_eq!(digest(&m.sys), expected);
}

#[test]
fn portable_state_rejects_a_foreign_mount_and_restores_an_arcade_cut() {
    let mut p = Program::new();
    p.long(RAM, 0x1234_5678);
    let mut m = synced(p.board(vec![chip(1, 1)]));
    silent(&mut m.sys, 8);
    m.set_cut(Time::arcade(8));
    let state = m.sys.scalars();
    let mut bad = state;
    bad.board.phase += 1;
    assert!(Board::validate(&bad, m.sys.config()).is_err());
    bad = state;
    bad.board.slots[0] = bus::Slot::EMPTY;
    assert!(Board::validate(&bad, m.sys.config()).is_err());
    bad = state;
    bad.board.free += CLOCK;
    assert!(Board::validate(&bad, m.sys.config()).is_err());
    assert!(Board::validate_cut(&state, m.sys.config(), Time::md(8)).is_err());
    let id = file::Identity {
        major: 1,
        release: 1,
        power: file::PowerOn::default(),
        fields: &[],
        manifest: &[],
    };
    let mut scratch = Scratch::new(state);
    let (len, count) = file::buffer_requirements(&m, &id, &mut scratch).unwrap();
    let mut bytes = vec![0; len];
    let len = file::encode(&m, &id, &mut bytes, &mut scratch).unwrap();
    let mut directory = file::Directory::new(count);
    let mut other = synced(Program::new().board(vec![chip(1, 2)]));
    let before = digest(&other.sys);
    assert!(
        file::decode(
            &mut other,
            &id,
            &bytes[..len],
            &mut scratch,
            &mut directory,
            file::MediaPolicy::Require
        )
        .is_err()
    );
    assert_eq!(digest(&other.sys), before);
    silent(&mut m.sys, 5000);
    let after = digest(&m.sys);
    file::decode(
        &mut m,
        &id,
        &bytes[..len],
        &mut scratch,
        &mut directory,
        file::MediaPolicy::Require,
    )
    .unwrap();
    assert_eq!(m.sys.tick(), 8);
    silent(&mut m.sys, 5000);
    assert_eq!(digest(&m.sys), after);
}
