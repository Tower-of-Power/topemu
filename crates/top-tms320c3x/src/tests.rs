// SPDX-License-Identifier: MPL-2.0
//! Synthetic instruction streams. No dump, loader or cabinet image required.
use super::*;
use crate::BootSource;
use crate::float::Float;
use crate::regs::{BK, C, EDGE, IR0, IR1, LUF, LV, N, OVM, UF, V, Z};
use top_state::{Put, file};

const NOP: u32 = 0x0c80_0000;
const START: u32 = 100;
const RAM: u32 = 0x87_fe00;

#[derive(Clone, Debug, Eq, PartialEq)]
struct Board {
    words: [u32; 512],
    accepts: [u16; 512],
    stall: bool,
    last: Option<Beat>,
}

impl Tms320c3xBus for Board {
    fn ready(&mut self, beat: Beat) -> bool {
        !(self.stall && beat.phase == 1)
    }
    fn transfer(&mut self, beat: Beat) -> u32 {
        self.last = Some(beat);
        let index = beat.physical_word as usize & 511;
        self.accepts[index] += 1;
        let shift = 8 * beat.subaddress * beat.width;
        if let Some(value) = beat.write {
            let mut mask = 0;
            for lane in 0..4 {
                if beat.lanes & (1 << lane) != 0 {
                    mask |= 255 << (lane * 8);
                }
            }
            self.words[index] = (self.words[index] & !(mask << shift)) | ((value & mask) << shift);
        }
        self.words[index] >> shift
    }
    fn boot_word(&self, offset: u16) -> Option<u32> {
        Some(match offset {
            0 => 0x45,
            0x45 => 0x0860_0007,
            _ => NOP,
        })
    }
}

fn rig(code: &[u32]) -> (Tms320c3x, Board) {
    let mut cpu = Tms320c3x::power_on(Config { revision_2: true });
    cpu.state.ports.strobes = [0, 0x000f_0000, 0x000f_0000];
    let mut bus = Board {
        words: [NOP; 512],
        accepts: [0; 512],
        stall: false,
        last: None,
    };
    bus.words[0] = START;
    bus.words[100..100 + code.len()].copy_from_slice(code);
    assert_eq!(cpu.clock(&mut bus, Pins::default()), Some(Boundary::Reset));
    (cpu, bus)
}

fn step(cpu: &mut Tms320c3x, bus: &mut Board) -> u32 {
    for _ in 0..64 {
        match cpu.clock(bus, Pins::default()) {
            Some(Boundary::Instruction { pc, .. }) => return pc,
            None => {}
            other => panic!("unexpected boundary {other:?}"),
        }
    }
    panic!("stalled pipeline {:?}", cpu.pipeline())
}

fn write(cpu: &mut Tms320c3x, offset: u32, value: u32) {
    cpu.state
        .ports
        .access(Request::store(0x80_8000 + offset, Access::Integer, value));
}

#[test]
fn reset_overlay_and_pin_selection() {
    let (mut cpu, mut bus) = rig(&[]);
    let mut pins = Pins {
        reset: true,
        mcbl: true,
        int: 1,
        ..Pins::default()
    };
    cpu.clock(&mut bus, pins);
    pins.reset = false;
    assert_eq!(cpu.clock(&mut bus, pins), Some(Boundary::Reset));
    assert_eq!(step(&mut cpu, &mut bus), 0x45);
    assert_eq!(cpu.registers().low[0], 7);
    assert_eq!(bus.accepts[0], 1);
    for (int, address) in [(1, 0x1000), (2, 0x81_0000), (4, 0x90_0000)] {
        pins.int = int;
        assert_eq!(
            pins.boot_source(),
            Some(BootSource::Memory {
                address,
                handshake: false
            })
        );
        pins.int |= 8;
        assert_eq!(
            pins.boot_source(),
            Some(BootSource::Memory {
                address,
                handshake: true
            })
        );
    }
    for (int, address) in [(1, 0x1000), (2, 0x40_0000), (4, 0xff_f000)] {
        pins.int = int;
        assert_eq!(
            pins.c31_boot_source(),
            Some(BootSource::Memory {
                address,
                handshake: false
            })
        );
    }
    pins.int = 8;
    assert_eq!(pins.boot_source(), Some(BootSource::Serial));
}

#[test]
fn decode_matrix_and_reserved_neighbours() {
    for index in 0..55 {
        let fields = match index {
            15 | 17 | 28..=31 | 40..=43 | 54 => 0x0020_0000,
            35 | 36 => 0x0060_0001,
            37 | 38 => 0x0060_ffff,
            39 => 0x007b_0001,
            _ => 0,
        };
        assert!(decode(index << 23 | fields, false).is_some(), "{index}");
    }
    for index in 0..17 {
        for mode in 0..4 {
            let word = 0x2000_0000 | index << 23 | mode << 21;
            assert!(decode(word, false).is_some());
            assert!(decode(word | 0x001f_0000, false).is_none());
        }
    }
    for index in 0..24 {
        let word = 0xc000_c0c1 | index << 25;
        assert!(decode(word, false).is_some());
        assert!(decode(word | 0x10, false).is_none());
    }
    for code in 0..32 {
        let legal = code <= 20 && code != 11;
        for base in [0x4000_0000, 0x5000_0000] {
            assert_eq!(decode(base | code << 23, false).is_some(), legal);
        }
        for base in [
            0x6a00_0000,
            0x6e00_0000,
            0x7200_0000,
            0x7400_0020,
            0x7800_0000,
            0x7880_0000,
        ] {
            assert_eq!(decode(base | code << 16, false).is_some(), legal);
        }
    }
    assert!(decode(0x8000_e0e1, false).is_none());
    assert!(decode(0x8000_e0e1, true).is_some());
    for bad in [
        0x9000_0000,
        0xffff_ffff,
        0x0800_001c,
        0x6340_0000,
        0x0600_0002,
    ] {
        assert!(decode(bad, true).is_none());
    }
}

#[test]
fn indirect_modes_and_colliding_updates() {
    let mut r = Registers::reset(false);
    r.low[8] = 0x100;
    r.low[IR0] = 2;
    r.low[IR1] = 3;
    r.low[BK] = 7;
    for mode in 0_u8..24 {
        let d = 1 + u32::from(mode >> 3);
        let moved = if mode & 1 == 0 { 0x100 + d } else { 0x100 - d };
        let (address, change) = r.indirect(mode << 3, 1).unwrap();
        assert_eq!(address, if mode & 7 < 4 { moved } else { 0x100 });
        let wrapped = if mode & 7 == 7 { moved + 7 } else { moved };
        assert_eq!(change, (mode & 7 >= 2).then_some(wrapped));
    }
    r.low[8] = 0x106;
    assert_eq!(r.indirect(0x30, 1), Some((0x106, Some(0x100))));
    r.low[8] = 0;
    r.low[IR0] = 4;
    for expected in [0, 4, 2, 6, 1, 5, 3, 7] {
        let (address, next) = r.indirect(0xc8, 0).unwrap();
        assert_eq!(address, expected);
        r.low[8] = next.unwrap();
    }
    let (mut cpu, mut bus) = rig(&[0x2160_2028]);
    cpu.state.regs.low[8] = RAM;
    cpu.state.ram[0] = 9;
    step(&mut cpu, &mut bus);
    assert_eq!(cpu.registers().low[0], 18);
    assert_eq!(cpu.registers().low[8], RAM + 1);
}

#[test]
fn saturation_borrow_and_float_status() {
    let mut r = Registers::reset(false);
    r.low[ST] = OVM;
    r.exponent[1] = 0x55;
    r.alu(Op::Addi, 1, 0x7fff_ffff, 1, true);
    assert_eq!(r.low[1], 0x7fff_ffff);
    assert_eq!(r.exponent[1], 0x55);
    assert_eq!(r.low[ST], OVM | LV | V);
    r.alu(Op::Cmpi, 10, 0, 1, true);
    assert_eq!(r.low[ST], OVM | LV | C | N);
    r.alu(Op::Mpyi, 0, 0x00ff_ffff, 4, true);
    assert_eq!(r.low[0], (-4_i32) as u32);
    r.low[ST] = Z | C;
    r.alu(Op::Rnd, 0, 0, Float::ZERO.bits(), true);
    assert_eq!(r.low[ST], Z | C | UF | LUF);
    r.alu(Op::Fix, 1, 0, Float::MAX.bits(), true);
    assert_eq!(r.low[ST], C | V | LV | LUF);
    r.alu(Op::Float, 2, 0, 0xffff_fffe, true);
    assert_eq!(r.float(2).to_ti32(), 0x0080_0000);
    assert_eq!(r.low[ST], C | N | LV | LUF);
}

#[test]
fn delayed_control_uses_three_retirements() {
    for (word, target) in [
        (0x6100_006c, 108),
        (0x6a20_0005, 108),
        (0x6e20_0005, 108),
        (0x6a25_0005, 104),
    ] {
        let (mut cpu, mut bus) = rig(&[word, 0x0260_0001, 0x0260_0001, 0x0260_0001]);
        cpu.state.regs.low[8] = 0xaa00_0001;
        for expected in [100, 101, 102, 103, target] {
            assert_eq!(step(&mut cpu, &mut bus), expected);
        }
        assert_eq!(cpu.registers().low[0], 3);
        if word == 0x6e20_0005 {
            assert_eq!(cpu.registers().low[8], 0xaa00_0000);
        }
    }
    let (mut cpu, mut bus) = rig(&[0x6a00_0005]);
    assert_eq!(step(&mut cpu, &mut bus), 100);
    assert_eq!(step(&mut cpu, &mut bus), 106);
}

#[test]
fn repeats_are_inclusive_and_single_holds_the_opcode() {
    for count in 0..=2 {
        let (mut cpu, mut bus) = rig(&[0x13fb_0000 | count, 0x0260_0001]);
        step(&mut cpu, &mut bus);
        let reads_before = bus.accepts[101];
        for _ in 0..=count {
            assert_eq!(step(&mut cpu, &mut bus), 101);
            bus.words[101] = NOP;
        }
        assert_eq!(bus.accepts[101], reads_before + 1);
        assert_eq!(cpu.registers().low[0], count + 1);
        assert_eq!(cpu.registers().low[RC], u32::MAX);
        assert_eq!(cpu.registers().low[ST] & RM, 0);
        let (mut cpu, mut bus) = rig(&[0x6400_0066, 0x0260_0001, 0x0261_0001]);
        cpu.state.regs.low[RC] = count;
        step(&mut cpu, &mut bus);
        for _ in 0..=count {
            assert_eq!(step(&mut cpu, &mut bus), 101);
            assert_eq!(step(&mut cpu, &mut bus), 102);
        }
        assert_eq!(step(&mut cpu, &mut bus), 103);
        assert_eq!(cpu.registers().low[1], count + 1);
    }
}

#[test]
fn parallel_load_multiply_and_old_destination_store() {
    let (mut cpu, mut bus) = rig(&[0xc440_c0c1, 0x8001_c0c1, 0xcc00_c2c1]);
    cpu.state.regs.low[8..11].copy_from_slice(&[RAM, RAM + 1, RAM + 2]);
    cpu.state.ram[0] = Float::from_i32(2).to_ti32();
    cpu.state.ram[1] = Float::from_i32(3).to_ti32();
    step(&mut cpu, &mut bus);
    assert_eq!(cpu.registers().float(0), Float::from_i32(2));
    assert_eq!(cpu.registers().float(1), Float::from_i32(3));
    step(&mut cpu, &mut bus);
    assert_eq!(cpu.registers().float(0), Float::from_i32(6));
    assert_eq!(cpu.registers().float(2), Float::from_i32(5));
    step(&mut cpu, &mut bus);
    assert_eq!(cpu.registers().float(0), Float::from_i32(9));
    assert_eq!(cpu.inspect(RAM + 2), Some(Float::from_i32(6).to_ti32()));
}

#[test]
fn timer_hold_restart_wrap_and_zero_period() {
    let (mut cpu, mut bus) = rig(&[]);
    write(&mut cpu, 0x28, 2);
    write(&mut cpu, 0x20, 0x2c0);
    cpu.clock(&mut bus, Pins::default());
    write(&mut cpu, 0x20, 0x240);
    for _ in 0..5 {
        cpu.clock(&mut bus, Pins::default());
    }
    assert_eq!(cpu.inspect(0x80_8024), Some(0));
    write(&mut cpu, 0x20, 0x2c0);
    for _ in 0..3 {
        cpu.clock(&mut bus, Pins::default());
    }
    assert_eq!(cpu.registers().low[IF] & 256, 256);
    assert_eq!(cpu.inspect(0x80_8024), Some(0));
    write(&mut cpu, 0x34, u32::MAX);
    write(&mut cpu, 0x30, 0x81);
    cpu.clock(
        &mut bus,
        Pins {
            tclk: 2,
            ..Pins::default()
        },
    );
    assert_eq!(cpu.inspect(0x80_8034), Some(0));
    assert_eq!(cpu.registers().low[IF] & 512, 512);
    for _ in 0..4 {
        cpu.clock(&mut bus, Pins::default());
        assert_ne!(cpu.inspect(0x80_8030).unwrap() & 0x800, 0);
    }
}

#[test]
fn dual_dma_bursts_and_separate_sync_edges() {
    let (mut cpu, mut bus) = rig(&[]);
    cpu.state.ram[..4].copy_from_slice(&[11, 22, 33, 44]);
    for channel in 0..2 {
        let base = channel * 16;
        write(&mut cpu, base + 4, RAM + 2 * channel);
        write(&mut cpu, base + 6, RAM + 256 + 2 * channel);
        write(&mut cpu, base + 8, 2);
        write(&mut cpu, base, 0xc53);
    }
    for _ in 0..8 {
        cpu.clock(&mut bus, Pins::default());
    }
    assert_eq!(&cpu.state.ram[256..260], &[11, 22, 33, 44]);
    assert_eq!(cpu.registers().low[IF] & 0xc00, 0xc00);
    assert!(
        cpu.dma()
            .iter()
            .all(|d| d.count == 0 && d.buffered.is_none())
    );
    cpu.state.regs.low[IE] = 1 << 16;
    write(&mut cpu, 0, 0xf53);
    write(&mut cpu, 8, 1);
    cpu.clock(&mut bus, Pins::default());
    assert_eq!(cpu.dma()[0].buffered, None);
    let pulse = Pins {
        int: 1,
        ..Pins::default()
    };
    cpu.clock(&mut bus, pulse);
    assert_eq!(cpu.dma()[0].buffered, Some(33));
    cpu.clock(&mut bus, Pins::default());
    assert_eq!(cpu.dma()[0].count, 1);
    cpu.clock(&mut bus, pulse);
    assert_eq!(cpu.dma()[0].count, 0);
}

#[test]
fn serial_shift_and_ready_edges() {
    let (mut cpu, mut bus) = rig(&[]);
    write(&mut cpu, 0x40, 0x0e80_0004);
    write(&mut cpu, 0x48, 0xa5);
    let mut tx = 0;
    for bit in (0..8).rev() {
        let pins = Pins {
            tx_clock: true,
            rx_clock: true,
            rx_data: 0x96 & (1 << bit) != 0,
            frame: 2,
            ..Pins::default()
        };
        cpu.clock(&mut bus, pins);
        tx = (tx << 1) | u32::from(cpu.serial_output());
    }
    assert_eq!(tx, 0xa5);
    assert_eq!(cpu.registers().low[IF] & 0x30, 0x10);
    for _ in 0..3 {
        cpu.clock(&mut bus, Pins::default());
    }
    assert_eq!(cpu.registers().low[IF] & 0x30, 0x30);
    assert_eq!(cpu.inspect(0x80_804c), Some(0x96));
    assert_eq!(cpu.inspect(0x80_8040).unwrap() & 3, 3);
}

#[test]
fn interrupt_issue_masks_an_older_status_load_before_the_handler() {
    // U-6345 covers the difference between this model and TI table 7-10.
    let (mut cpu, mut bus) = rig(&[0x0875_2000]); // LDI #GIE, ST
    cpu.state.regs.low[ST] = GIE | EDGE;
    cpu.state.regs.low[IE] = 3;
    cpu.state.regs.low[SP] = RAM;
    bus.words[1] = 200;
    bus.words[2] = 300;

    for cycle in 1..=5 {
        let pins = Pins {
            int: u8::from(cycle == 2),
            ..Pins::default()
        };
        let event = cpu.clock(&mut bus, pins);
        match cycle {
            3 => {
                assert_eq!(cpu.registers().low[ST], GIE | EDGE);
                assert_eq!(cpu.registers().low[IF], 1);
            }
            4 => {
                assert_eq!(
                    event,
                    Some(Boundary::Instruction {
                        pc: START,
                        word: 0x0875_2000
                    })
                );
                assert_eq!(cpu.registers().low[IF], 0);
            }
            5 => assert_eq!(event, Some(Boundary::Interrupt(1))),
            _ => assert_eq!(event, None),
        }
    }
    assert_eq!(cpu.registers().low[ST] & GIE, 0);
    assert_eq!(cpu.inspect(RAM + 1), Some(START + 1));
    cpu.clock(
        &mut bus,
        Pins {
            int: 2,
            ..Pins::default()
        },
    );
    for pc in 200..204 {
        assert_eq!(step(&mut cpu, &mut bus), pc);
    }
    assert_eq!(cpu.registers().low[IF], 2);
    assert_eq!(cpu.registers().low[SP], RAM + 1);
    assert_eq!(bus.accepts[2], 0);
}

#[test]
fn resumed_vector_read_preserves_a_second_edge_on_the_same_pin() {
    let (mut cpu, mut bus) = rig(&[]);
    cpu.state.regs.low[ST] = GIE | EDGE;
    cpu.state.regs.low[IE] = 1;
    cpu.state.regs.low[SP] = RAM;
    bus.words[1] = 200;
    write(&mut cpu, 0x64, 0x000f_0048); // Two software wait states.
    let pulse = Pins {
        int: 1,
        ..Pins::default()
    };
    cpu.clock(&mut bus, pulse);
    for _ in 0..2 {
        cpu.clock(&mut bus, Pins::default());
    }
    assert_eq!(cpu.registers().low[IF], 0);
    assert_eq!(cpu.pipeline().external.unwrap().access, Access::Vector);
    cpu.clock(&mut bus, pulse);
    cpu = round_trip(&cpu);
    cpu.clock(&mut bus, Pins::default());
    assert_eq!(
        cpu.clock(&mut bus, Pins::default()),
        Some(Boundary::Interrupt(1))
    );
    assert_eq!(cpu.registers().low[IF], 1);
    assert_eq!(bus.accepts[1], 1);
}

#[test]
fn interrupt_is_deferred_across_each_delay_slot_and_reti_restores_pc() {
    for arrival in 0..3 {
        let (mut cpu, mut bus) = rig(&[0x6100_006c, NOP, NOP, NOP]);
        cpu.state.regs.low[ST] = GIE | EDGE;
        cpu.state.regs.low[IE] = 1;
        cpu.state.regs.low[SP] = RAM;
        cpu.state.regs.low[IF] = 0x0001_0000;
        bus.words[257] = 200;
        bus.words[200] = 0x7800_0000;
        step(&mut cpu, &mut bus);
        for slot in 0..3 {
            let pins = Pins {
                int: u8::from(slot == arrival),
                ..Pins::default()
            };
            assert_eq!(
                cpu.clock(&mut bus, pins),
                Some(Boundary::Instruction {
                    pc: 101 + slot,
                    word: NOP
                })
            );
        }
        let mut entered = false;
        for _ in 0..10 {
            if cpu.clock(&mut bus, Pins::default()) == Some(Boundary::Interrupt(1)) {
                entered = true;
                break;
            }
        }
        assert!(entered);
        let resume = cpu.inspect(RAM + 1).unwrap();
        assert_eq!(resume, 110);
        assert_eq!(cpu.registers().low[ST] & GIE, 0);
        assert_eq!(step(&mut cpu, &mut bus), 200);
        assert_eq!(cpu.registers().low[SP], RAM);
        assert_ne!(cpu.registers().low[ST] & GIE, 0);
        assert_eq!(step(&mut cpu, &mut bus), resume);
    }
}

#[test]
fn cache_hits_freeze_and_clear() {
    let (mut cpu, mut bus) = rig(&[0x0260_0001, 0x6000_0064]);
    cpu.state.regs.low[ST] = CE;
    for _ in 0..2 {
        step(&mut cpu, &mut bus);
    }
    cpu.state.regs.low[ST] |= CF;
    bus.words[100] = 0x0260_0002;
    for _ in 0..2 {
        step(&mut cpu, &mut bus);
    }
    assert_eq!(bus.accepts[100], 1);
    assert_eq!(cpu.registers().low[0], 2);
    cpu.state.regs.low[ST] |= CC;
    for _ in 0..3 {
        step(&mut cpu, &mut bus);
    }
    assert_eq!(bus.accepts[100], 2);
    assert_eq!(cpu.registers().low[0], 5);
    assert_eq!(cpu.state.cache.present, [0, 0]);
}

struct Wire {
    data: [u8; Scalars::FILE_LEN],
    len: usize,
}
impl Put for Wire {
    fn put(&mut self, bytes: &[u8]) {
        self.data[self.len..self.len + bytes.len()].copy_from_slice(bytes);
        self.len += bytes.len();
    }
}

fn round_trip(cpu: &Tms320c3x) -> Tms320c3x {
    let mut wire = Wire {
        data: [0; Scalars::FILE_LEN],
        len: 0,
    };
    cpu.scalars().put_file(&mut wire);
    assert_eq!(wire.len, Scalars::FILE_LEN);
    let mut restored = Tms320c3x::power_on(*cpu.config());
    let mut scalars = restored.scalars();
    let mut bytes = wire.data.as_slice();
    scalars.get_file(&mut bytes).unwrap();
    assert!(bytes.is_empty());
    Tms320c3x::validate(&scalars, cpu.config()).unwrap();
    restored.load_scalars(&scalars);
    assert_eq!(&restored, cpu);
    restored
}

#[test]
fn restore_requires_a_matching_external_operation() {
    let (cpu, mut bus) = rig(&[]);
    let mut invalid = cpu.scalars();
    invalid.external = Some(Transfer::new(
        Requester::Cpu,
        Request::read(16, Access::Integer),
        0x000f_0000,
        false,
        false,
    ));
    assert_eq!(
        Tms320c3x::validate(&invalid, cpu.config()),
        Err(StateError::InvalidScalar)
    );

    // Power-on strobe waits allow snapshots during both the vector and
    // the first program read, before any instruction reaches decode.
    let mut cpu = Tms320c3x::power_on(Config::default());
    assert_eq!(cpu.clock(&mut bus, Pins::default()), None);
    assert_eq!(cpu.pipeline().external.unwrap().access, Access::Vector);
    cpu = round_trip(&cpu);
    for _ in 0..7 {
        cpu.clock(&mut bus, Pins::default());
    }
    assert_eq!(cpu.clock(&mut bus, Pins::default()), None);
    assert_eq!(cpu.pipeline().external.unwrap().access, Access::Program);
    cpu = round_trip(&cpu);
    let mut invalid = cpu.scalars();
    invalid.external.as_mut().unwrap().request.address = START + 1;
    assert_eq!(
        Tms320c3x::validate(&invalid, cpu.config()),
        Err(StateError::InvalidScalar)
    );
}

#[test]
fn restore_checks_pending_store_data() {
    let (mut cpu, mut bus) = rig(&[0x1520_0010]); // STI R0, @16
    cpu.state.regs.low[0] = 123;
    for _ in 0..4 {
        cpu.clock(&mut bus, Pins::default());
    }
    assert_eq!(cpu.pipeline().external.unwrap().write, Some(123));
    cpu = round_trip(&cpu);
    let mut invalid = cpu.scalars();
    invalid.external.as_mut().unwrap().request.write = Some(456);
    assert_eq!(
        Tms320c3x::validate(&invalid, cpu.config()),
        Err(StateError::InvalidScalar)
    );
    assert_eq!(step(&mut cpu, &mut bus), START);
    assert_eq!(bus.words[16], 123);
}

#[test]
fn state_layout_and_refused_second_beat() {
    file::assert_locked_layout(
        Tms320c3x::CHUNK,
        Tms320c3x::VERSION,
        file::layout::<Scalars>(),
    );
    let (mut cpu, mut bus) = rig(&[0x0820_0010, 0x6100_006c]);
    write(&mut cpu, 0x64, 0x0007_0000);
    bus.words[16] = 0xaabb_ccdd;
    bus.stall = true;
    for _ in 0..8 {
        cpu.clock(&mut bus, Pins::default());
    }
    let beat = cpu.pipeline().external.unwrap();
    assert_eq!((beat.address, beat.phase, beat.width), (16, 1, 2));
    assert_eq!(bus.accepts[16], 1);
    let mut copy = round_trip(&cpu);
    bus.stall = false;
    let mut other = bus.clone();
    for _ in 0..12 {
        assert_eq!(
            cpu.clock(&mut bus, Pins::default()),
            copy.clock(&mut other, Pins::default())
        );
        assert_eq!(cpu, copy);
        assert_eq!(bus, other);
        copy = round_trip(&copy);
    }
    assert_eq!(bus.accepts[16], 2);
    assert_eq!(cpu.registers().low[0], 0xaabb_ccdd);
}

#[test]
fn packed_lane_extension_and_program_width() {
    let (_, mut bus) = rig(&[]);
    bus.words[2] = 0x8090_1020;
    for (kind, control, expected) in [
        (Access::Integer, 0x000c_0000, 0xffff_ff80),
        (Access::Integer, 0x001c_0000, 0x80),
        (Access::Floating, 0x000d_0000, 0x8090_0000),
    ] {
        let address = if kind == Access::Floating { 5 } else { 11 };
        let mut transfer = Transfer::new(
            Requester::Cpu,
            Request::read(address, kind),
            control,
            false,
            false,
        );
        assert_eq!(transfer.clock(&mut bus), Some(expected));
    }
    let mut fetch = Transfer::new(
        Requester::Fetch,
        Request::read(2, Access::Program),
        0,
        true,
        false,
    );
    assert_eq!(fetch.clock(&mut bus), None);
    assert_eq!(fetch.clock(&mut bus), Some(0x8090_1020));
}

#[test]
fn dma_source_reload_preserves_the_partial_read() {
    let (mut cpu, mut bus) = rig(&[]);
    cpu.state.idle = 1;
    bus.words[12] = 0x1234_abcd;
    bus.words[20] = 0x5678_ef90;
    write(&mut cpu, 0x64, 0x0007_0000);
    write(&mut cpu, 4, 12);
    write(&mut cpu, 6, RAM);
    write(&mut cpu, 8, 2);
    write(&mut cpu, 0, 0x453);
    bus.stall = true;
    for _ in 0..3 {
        cpu.clock(&mut bus, Pins::default());
    }
    assert_eq!(bus.accepts[12], 1);
    write(&mut cpu, 4, 18);
    write(&mut cpu, 4, 20);
    write(&mut cpu, 0x64, 0x000f_0000);
    assert_eq!(cpu.inspect(0x80_8004), Some(20));
    let beat = cpu.pipeline().external.unwrap();
    assert_eq!((beat.address, beat.phase, beat.width), (12, 1, 2));
    cpu = round_trip(&cpu);
    let mut invalid = cpu.scalars();
    invalid.external.as_mut().unwrap().request.address = 20;
    assert_eq!(
        Tms320c3x::validate(&invalid, cpu.config()),
        Err(StateError::InvalidScalar)
    );
    bus.stall = false;
    for _ in 0..8 {
        cpu.clock(&mut bus, Pins::default());
    }
    assert_eq!(&cpu.state.ram[..2], &[bus.words[12], bus.words[20]]);
    assert_eq!(
        (bus.accepts[12], bus.accepts[18], bus.accepts[20]),
        (2, 0, 1)
    );
    assert_eq!(cpu.dma()[0].source, 21);
}

#[test]
fn dma_destination_reload_preserves_the_partial_write() {
    let (mut cpu, mut bus) = rig(&[]);
    cpu.state.idle = 1;
    cpu.state.ram[0] = 0x1234_abcd;
    cpu.state.ram[1] = 0x5678_ef90;
    write(&mut cpu, 0x64, 0x0007_0000);
    write(&mut cpu, 0x14, RAM);
    write(&mut cpu, 0x16, 12);
    write(&mut cpu, 0x18, 2);
    write(&mut cpu, 0x10, 0x453);
    bus.stall = true;
    for _ in 0..6 {
        cpu.clock(&mut bus, Pins::default());
    }
    assert_eq!(bus.accepts[12], 1);
    write(&mut cpu, 0x16, 20);
    write(&mut cpu, 0x64, 0x000f_0000);
    assert_eq!(cpu.inspect(0x80_8016), Some(20));
    let beat = cpu.pipeline().external.unwrap();
    assert_eq!((beat.address, beat.phase, beat.width), (12, 1, 2));
    cpu = round_trip(&cpu);
    let mut invalid = cpu.scalars();
    invalid.external.as_mut().unwrap().owner = Requester::Dma0;
    assert_eq!(
        Tms320c3x::validate(&invalid, cpu.config()),
        Err(StateError::InvalidScalar)
    );
    bus.stall = false;
    for _ in 0..8 {
        cpu.clock(&mut bus, Pins::default());
    }
    assert_eq!(bus.words[12], 0x1234_abcd);
    assert_eq!(bus.words[20], 0x5678_ef90);
    assert_eq!((bus.accepts[12], bus.accepts[20]), (2, 1));
    assert_eq!(cpu.dma()[1].destination, 21);
}

#[test]
fn dma_terminal_irq_waits_for_the_last_external_write() {
    let (mut cpu, mut bus) = rig(&[]);
    cpu.state.idle = 1;
    cpu.state.ram[0] = 0x1234_abcd;
    write(&mut cpu, 0x64, 0x0007_0000);
    write(&mut cpu, 4, RAM);
    write(&mut cpu, 6, 12);
    write(&mut cpu, 8, 1);
    write(&mut cpu, 0, 0xc03);
    bus.stall = true;
    for _ in 0..7 {
        cpu.clock(&mut bus, Pins::default());
    }
    assert_eq!(cpu.dma()[0].count, 0);
    assert!(cpu.dma()[0].active);
    assert_eq!(bus.accepts[12], 1);
    assert_eq!(cpu.registers().low[IF] & 0x400, 0);
    cpu = round_trip(&cpu);
    bus.stall = false;
    cpu.clock(&mut bus, Pins::default());
    assert_eq!(bus.words[12], 0x1234_abcd);
    assert_eq!(bus.accepts[12], 2);
    assert_eq!(cpu.registers().low[IF] & 0x400, 0x400);
    assert!(!cpu.dma()[0].active);
}

#[test]
fn external_interlock_waits_for_xf1_then_releases_on_store() {
    let (mut cpu, mut bus) = rig(&[0x08a0_000a, 0x15a0_000b]);
    cpu.state.regs.low[IOF] = 6;
    bus.words[10] = 0x1020_3040;
    for _ in 0..6 {
        cpu.clock(
            &mut bus,
            Pins {
                xf: 2,
                ..Pins::default()
            },
        );
    }
    assert_eq!(bus.accepts[10], 0);
    assert_eq!(cpu.registers().low[IOF] & 4, 0);
    assert_eq!(step(&mut cpu, &mut bus), 100);
    assert_eq!(step(&mut cpu, &mut bus), 101);
    assert_eq!(bus.words[11], 0x1020_3040);
    assert_eq!(bus.accepts[10], 1);
    assert_eq!(bus.accepts[11], 1);
    assert_eq!(cpu.registers().low[IOF] & 4, 4);
}

#[test]
fn instruction_latency_and_call_return() {
    let (mut cpu, mut bus) = rig(&[0x6200_00c8, 0x0260_0001]);
    cpu.state.regs.low[SP] = RAM;
    bus.words[200] = 0x7880_0000;
    for expected in [100, 200, 101] {
        for _ in 0..3 {
            assert_eq!(cpu.clock(&mut bus, Pins::default()), None);
        }
        let event = cpu.clock(&mut bus, Pins::default());
        assert!(matches!(event,Some(Boundary::Instruction{pc,..}) if pc==expected));
    }
    assert_eq!(cpu.inspect(RAM + 1), Some(101));
    assert_eq!(cpu.registers().low[SP], RAM);
    assert_eq!(cpu.registers().low[0], 1);
}

#[test]
fn repeat_block_survives_interrupt_and_return() {
    let (mut cpu, mut bus) = rig(&[0x6400_0066, 0x0260_0001, 0x0261_0001]);
    cpu.state.regs.low[RC] = 1;
    cpu.state.regs.low[ST] = GIE | EDGE;
    cpu.state.regs.low[IE] = 1;
    cpu.state.regs.low[SP] = RAM;
    bus.words[1] = 200;
    bus.words[200] = 0x7800_0000;
    step(&mut cpu, &mut bus);
    cpu.clock(
        &mut bus,
        Pins {
            int: 1,
            ..Pins::default()
        },
    );
    for _ in 0..2 {
        cpu.clock(&mut bus, Pins::default());
    }
    assert_eq!(
        cpu.clock(&mut bus, Pins::default()),
        Some(Boundary::Interrupt(1))
    );
    assert_eq!(cpu.inspect(RAM + 1), Some(101));
    cpu = round_trip(&cpu);
    for expected in [200, 101, 102, 101, 102, 103] {
        assert_eq!(step(&mut cpu, &mut bus), expected);
    }
    assert_eq!(&cpu.registers().low[..2], &[2, 2]);
}

#[test]
fn reti_rebuilds_outer_repeat_after_handler_runs_its_own_block() {
    let (mut cpu, mut bus) = rig(&[0x6400_0066, 0x0260_0001, 0x0261_0001]);
    cpu.state.regs.low[RC] = 2;
    cpu.state.regs.low[ST] = GIE | EDGE;
    cpu.state.regs.low[IE] = 1;
    cpu.state.regs.low[SP] = RAM;
    bus.words[1] = 200;
    bus.words[200..212].copy_from_slice(&[
        0x0f35_0000,
        0x0f39_0000,
        0x0f3a_0000,
        0x0f3b_0000, // PUSH ST, RS, RE, RC
        0x087b_0000, // LDI 0, RC
        0x6400_00ce, // RPTB 206
        0x0262_0001, // ADDI 1, R2
        0x0e3b_0000,
        0x0e3a_0000,
        0x0e39_0000,
        0x0e35_0000, // POP RC, RE, RS, ST
        0x7800_0000, // RETI
    ]);
    assert_eq!(step(&mut cpu, &mut bus), START);
    cpu.clock(&mut bus, Pins::default());
    cpu.clock(
        &mut bus,
        Pins {
            int: 1,
            ..Pins::default()
        },
    );
    cpu.clock(&mut bus, Pins::default());
    assert_eq!(step(&mut cpu, &mut bus), 101);
    assert_eq!(
        cpu.clock(&mut bus, Pins::default()),
        Some(Boundary::Interrupt(1))
    );
    assert_eq!(cpu.inspect(RAM + 1), Some(102));
    for pc in 200..212 {
        assert_eq!(step(&mut cpu, &mut bus), pc);
    }
    assert_eq!(&cpu.registers().low[RS..=RC], &[101, 102, 2]);
    assert_ne!(cpu.registers().low[ST] & RM, 0);
    cpu = round_trip(&cpu);
    for expected in [102, 101, 102, 101, 102, 103] {
        assert_eq!(step(&mut cpu, &mut bus), expected);
    }
    assert_eq!(&cpu.registers().low[..3], &[3, 3, 1]);
    assert_eq!(cpu.registers().low[ST] & RM, 0);
    assert_eq!(cpu.registers().low[RC], u32::MAX);
}

#[test]
fn reserved_words_and_illegal_delay_slots_stop_before_execution() {
    for code in [[0xffff_ffff, NOP], [0x6100_006c, 0x6200_0010]] {
        let (mut cpu, mut bus) = rig(&code);
        let mut diagnostic = None;
        for _ in 0..8 {
            if let Some(event @ Boundary::Undefined { .. }) = cpu.clock(&mut bus, Pins::default()) {
                diagnostic = Some(event);
                break;
            }
        }
        assert!(diagnostic.is_some());
        assert_eq!(cpu.registers().low[SP], 0);
    }
}

// Exercise every accepted dispatch arm with valid register and address
// combinations. Result and pin assertions live in the focused tests above.
#[test]
fn legal_encodings_reach_writeback() {
    let regs = Registers::reset(false);
    let exercise = |word: u32| {
        if let Some((op, form)) = decode(word, true) {
            let mut issue = Issue::new(
                Slot {
                    word,
                    pc: START,
                    irq: 0,
                },
                &regs,
                op,
                form,
            );
            assert!(issue.valid(), "{word:08x}");
            issue.accept(0, 0x0040_0000);
            issue.accept(1, 0x0080_0000);
            let mut out = regs;
            issue.commit(&mut out, op, form);
        }
    };
    for index in 0..55 {
        for dst in 0..28 {
            for mode in 0..4 {
                for src in [0, 1, 7, 8, 27, 0xc001, 0xffff] {
                    exercise((index << 23) | (mode << 21) | (dst << 16) | src);
                }
            }
        }
    }
    for index in 0..17 {
        for mode in 0..4 {
            for src in 0..28 {
                exercise(0x2000_0000 | (index << 23) | (mode << 21) | (src << 8) | src);
            }
        }
    }
    for prefix in (0x80..=0x8f).chain(0xc0..=0xef) {
        for a in [0x20, 0xc1, 0xe2, 0xfb] {
            for b in [0x30, 0xc2, 0xe3, 0xfa] {
                exercise((prefix << 24) | (a << 8) | b);
            }
        }
    }
}
