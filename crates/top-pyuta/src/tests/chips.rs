// SPDX-License-Identifier: MPL-2.0
//! Chip integration using synthetic code and a test-only CLKOUT driver.
//! The VDP fixtures leave ample service time and avoid the frame race.
//! No assertion depends on Z80 timing being correct for a 9995 (U-5829).

use alloc::vec;
use top_psg::Psg;
use top_tms9995::{
    Access, Boundary, Config, Cycle, Interrupt, Lines, Phase, Reply, Tms9995, Width,
};
use top_vdp::ti::{PortAccess, TiVdp};

use super::{empty, held, read, start, write};
use crate::{
    Board, Button, CPU_TICKS, Cartridge, FIRMWARE_LEN, Firmware, Geometry, Key, LINE_TICKS, Player,
    SOUND, VIDEO,
};

struct Rig {
    board: Board,
    cpu: Tms9995,
    vdp: TiVdp,
    sound: Psg,
}

impl Rig {
    fn new(words: &[u16], cart: Option<Cartridge>) -> Self {
        let mut rom = [0; FIRMWARE_LEN];
        rom[..4].copy_from_slice(&[0xf0, 0, 2, 0]); // WP = F000, PC = 0200
        for (pair, word) in rom[0x200..].chunks_exact_mut(2).zip(words) {
            pair.copy_from_slice(&word.to_be_bytes());
        }
        Self {
            board: Board::new(Firmware::synthetic(&rom), cart),
            cpu: Tms9995::power_on(Config::default()),
            vdp: TiVdp::new(VIDEO),
            sound: Psg::power_on(SOUND),
        }
    }

    fn tick(&mut self) -> (Cycle, Reply, Option<Boundary>) {
        self.sound.advance_master_ticks(CPU_TICKS);
        let tick = self.sound.state().reached();
        self.vdp.advance_through(tick, |_| {}).unwrap();
        let mut pins = None;
        let boundary = self.cpu.clock(Lines::default(), |cycle| {
            let reply = self.board.respond(cycle, &mut self.sound, |port| {
                self.vdp.access(tick, port, |_| {}).unwrap()
            });
            pins = Some((cycle, reply));
            reply
        });
        let (cycle, reply) = pins.unwrap();
        (cycle, reply, boundary)
    }

    fn reg(&self, index: u16) -> u16 {
        let address = self.cpu.registers().workspace(index);
        self.cpu.peek(address, Width::Word).unwrap()
    }

    fn run(&mut self, mut observe: impl FnMut(&Self, Cycle, Reply)) {
        for _ in 0..60_000 {
            let (cycle, reply, boundary) = self.tick();
            observe(self, cycle, reply);
            if boundary == Some(Boundary::Instruction(0x0340)) {
                assert_eq!(self.tick().0, Cycle::Idle);
                return;
            }
        }
        panic!("did not reach IDLE at {:?}", self.cpu.registers());
    }
}

#[test]
fn reset_vectors_internal_context_and_first_iaq_take_eighteen_clocks() {
    let mut rig = Rig::new(&[0x0340], None);
    assert_eq!(rig.tick().0, Cycle::Release);
    for address in 0..4 {
        let (cycle, reply, _) = rig.tick();
        assert_eq!(cycle, start(read(address)));
        assert!(reply.ready);
    }
    for address in [0xf01a, 0xf01c, 0xf01e] {
        assert_eq!(
            rig.tick().0,
            start(Access::Internal {
                address,
                width: Width::Word,
                write: true,
                iaq: false
            })
        );
    }
    for _ in 0..8 {
        assert_eq!(rig.tick().0, Cycle::Compute);
    }
    for address in [0x0200, 0x0201] {
        let (cycle, _, boundary) = rig.tick();
        assert_eq!(cycle, start(Access::Read { address, iaq: true }));
        assert_eq!(boundary.is_some(), address == 0x0201);
        if let Some(done) = boundary {
            assert_eq!(done, Boundary::Interrupt(Interrupt::Reset));
        }
    }
    assert_eq!(rig.cpu.prefetched(), Some(0x0340));
    assert_eq!(rig.sound.state().reached(), 18 * CPU_TICKS);
}

#[test]
fn synthetic_reset_reads_pad_and_panel_words_and_each_slot_layout() {
    // MOV @row,R1..R4, MOV @window,R5..R7, IDLE.
    let words = [
        0xc060, 0xe800, 0xc0a0, 0xea00, 0xc0e0, 0xec00, 0xc120, 0xee00, 0xc160, 0x4000, 0xc1a0,
        0x8000, 0xc1e0, 0xa000, 0x0340,
    ];
    for (geometry, expected) in [
        (None, [0xffff, 0xffff, 0xffff]),
        (Some(Geometry::Rom8K), [0xffff, 0x1111, 0x1111]),
        (Some(Geometry::Rom16K), [0xffff, 0x1111, 0x2222]),
        (Some(Geometry::Rom32K), [0x1111, 0x3333, 0x4444]),
    ] {
        let cart = geometry.map(|kind| {
            let mut rom = vec![0; kind.bytes()];
            for (page, fill) in rom.chunks_mut(8192).zip([0x11, 0x22, 0x33, 0x44]) {
                page.fill(fill);
            }
            Cartridge::new(rom.into(), &[kind]).unwrap()
        });
        let mut rig = Rig::new(&words, cart);
        let inputs = &mut rig.board.inputs;
        inputs.set_button(Player::One, Button::Right, true);
        inputs.set_button(Player::Two, Button::Sl, true);
        inputs.set_key(Key::Pallet, true);
        inputs.set_key(Key::CursorDown, true);
        rig.run(|_, _, _| {});
        assert_eq!(
            [1, 2, 3, 4].map(|r| rig.reg(r)),
            [0x80ff, 0x08ff, 0x40ff, 0x04ff]
        );
        assert_eq!([5, 6, 7].map(|r| rig.reg(r)), expected);
    }
}

#[test]
fn word_strobes_set_up_video_wrap_prefetch_and_acknowledge_one_frame() {
    // LI R0,byte:00 then MOV R0,@port exercises both lanes. The low
    // byte of a word must never reach the same port or the next one.
    let mut words = vec![];
    for (high, port) in [
        (0xa000, 0xe002),
        (0x8100, 0xe002), // R1: 16 KiB, frame INT
        (0xff00, 0xe002),
        (0x7f00, 0xe002), // write at 3FFF
        (0xa500, 0xe000),
        (0x5a00, 0xe000),
        (0xff00, 0xe002),
        (0x3f00, 0xe002), // prefetch from 3FFF
    ] {
        words.extend([0x0200, high, 0xc800, port]);
    }
    words.extend([
        0x1000, 0x1000, 0xd060, 0xe000, // JMP +0 twice, MOVB @data,R1
        0x1000, 0x1000, 0xd0a0, 0xe000, // MOVB @data,R2
        0x020a, 4096, 0x060a, 0x16fe, // LI R10,4096 then DEC/JNE loop
        0xd0e0, 0xe002, 0x0340, // MOVB @status,R3 and IDLE
    ]);
    let mut rig = Rig::new(&words, None);
    let mut asserted = false;
    rig.run(|rig, _, _| asserted |= rig.vdp.irq_asserted());
    assert_eq!((rig.vdp.vram()[0x3fff], rig.vdp.vram()[0]), (0xa5, 0x5a));
    assert_eq!((rig.reg(1), rig.reg(2)), (0xa500, 0x5a00));
    assert!(asserted);
    assert_eq!(rig.cpu.flags() & 0x14, 0);
    assert_eq!(rig.reg(3) & 0x8000, 0x8000);
    assert!(!rig.vdp.irq_asserted());
}

#[test]
fn stretched_status_read_holds_the_sample_without_a_second_acknowledgement() {
    let mut board = empty();
    let mut vdp = TiVdp::new(VIDEO);
    let mut sound = Psg::power_on(SOUND);
    let tick = 193 * LINE_TICKS;
    sound.advance_master_ticks(tick);
    let status = read(0xe002);
    let first = board.respond(start(status), &mut sound, |port| {
        assert_eq!(port, PortAccess::ReadStatus);
        vdp.access(tick, port, |_| {}).unwrap()
    });
    assert_ne!(first.data & 0x80, 0);
    assert_eq!(vdp.peek_status() & 0x80, 0);
    let mut resumed = board.clone();
    for _ in 0..3 {
        sound.advance_master_ticks(CPU_TICKS);
        assert_eq!(
            resumed.respond(held(status), &mut sound, |_| unreachable!()),
            first
        );
    }
}

// Single-source MiSTer for the return path. Phase is provisional (U-5822).
#[test]
fn sampled_ready_tracks_all_three_psg_phases_without_replaying_writes() {
    for (initial, release, clocks) in [(0, 1440, 25), (60, 1485, 25), (120, 1530, 24)] {
        let mut board = empty();
        let mut sound = Psg::power_on(SOUND);
        let mut reference = Psg::power_on(SOUND);
        sound.advance_master_ticks(initial);
        reference.advance_master_ticks(initial);
        for data in [0x85, 0x12, 0x90, 0xe5, 0xf1] {
            let request = write(0xe200, data);
            reference.write(data);
            assert!(
                !board
                    .respond(start(request), &mut sound, |_| unreachable!())
                    .ready
            );
            let deadline = board.sound_release();
            if data == 0x85 {
                assert_eq!(deadline, release);
            }
            let mut accepted = false;
            for step in 1..=26 {
                sound.advance_master_ticks(CPU_TICKS);
                reference.advance_master_ticks(CPU_TICKS);
                let reply = board.respond(held(request), &mut sound, |_| unreachable!());
                assert_eq!(board.sound_release(), deadline);
                assert_eq!(sound.state(), reference.state());
                assert_eq!(sound.output_milli(), reference.output_milli());
                if reply.ready {
                    if data == 0x85 {
                        assert_eq!(step, clocks);
                    }
                    accepted = true;
                    break;
                }
            }
            assert!(accepted);
            sound.advance_master_ticks(CPU_TICKS);
            reference.advance_master_ticks(CPU_TICKS);
        }
        assert_eq!(sound.view().periods[0], 0x125);
        assert_eq!(sound.view().noise_ctrl, 5);
    }
}

#[test]
fn cpu_timer_and_raster_continue_while_the_sound_write_is_held() {
    let mut rig = Rig::new(
        &[
            0x020c, 0x1ee0, 0x1d01, // LI R12,>1EE0 and SBO 1 enable the timer
            0x0200, 0x0400, 0xc800, 0xfffa, // MOV R0,@decrementer
            0x0200, 0x8500, 0xd800, 0xe200, // PSG tone latch
            0x0200, 0x1200, 0xd800, 0xe200, // period high bits
            0x0200, 0x9000, 0xd800, 0xe200, // unmute
            0x0340,
        ],
        None,
    );
    let mut pending = None;
    let mut writes = 0;
    rig.run(|rig, cycle, reply| {
        if let Cycle::Bus {
            access:
                Access::Write {
                    address: 0xe200,
                    data,
                },
            phase,
        } = cycle
        {
            let timer = rig.cpu.peek(0xfffa, Width::Word).unwrap();
            let dot = rig.vdp.next_event();
            if phase == Phase::Start {
                assert!(!reply.ready && pending.is_none());
                assert_eq!(data, [0x85, 0x12, 0x90][writes]);
                pending = Some((timer, dot));
                writes += 1;
            } else if reply.ready {
                let (before, start_dot) = pending.take().unwrap();
                assert!((6..=7).contains(&(before - timer)));
                assert!([1440, 1500].contains(&(dot - start_dot)));
            }
        } else {
            assert!(pending.is_none(), "transfer split by {cycle:?}");
        }
    });
    assert_eq!(writes, 3);
    assert_eq!(rig.sound.view().periods[0], 0x125);
    assert_eq!(rig.sound.view().atten[0], 0);
}
