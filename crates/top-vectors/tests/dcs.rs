// SPDX-License-Identifier: MPL-2.0
//! Wire both independent chip crates as a family would. Single-source
//! board observations from the Midway MK study §4.4 and KI study §5.
use top_adsp21xx::{Adsp21xx, Adsp21xxBus, Cycle, Model};
use top_dcs::{CLOCK_HZ, DcsBoard, SAMPLE_HZ, Variant};
use top_state::MemId;

struct Wiring<'a>(&'a mut DcsBoard);

impl Adsp21xxBus for Wiring<'_> {
    fn read_pm(&mut self, a: u16) -> u32 {
        self.0.read_pm(a)
    }
    fn write_pm(&mut self, a: u16, value: u32) {
        self.0.write_pm(a, value);
    }
    fn read_dm(&mut self, a: u16) -> u16 {
        self.0.read_dm(a)
    }
    fn write_dm(&mut self, a: u16, value: u16) {
        self.0.write_dm(a, value);
    }
    fn boot_rom_read(&mut self, offset: u16) -> u8 {
        self.0.boot_rom_read(offset)
    }
    fn sport_tx_bit(&mut self, port: u8, data: bool, last: bool) {
        assert_eq!(port, 1);
        self.0.clock_dac_bit(data, last);
    }
    fn external_period(&self, _: u8) -> u32 {
        CLOCK_HZ / SAMPLE_HZ
    }
}
impl Wiring<'_> {
    fn tick(&mut self, cpu: &mut Adsp21xx) -> Cycle {
        cpu.reset_line(self.0.reset_asserted());
        cpu.set_irq2(self.0.irq2());
        cpu.step(self)
    }
}

fn program() -> Vec<u8> {
    let mut body = vec![
        0x18_008f_u32,
        0,
        0,
        0, // jump past IRQ2
        0x83_4001,
        0x93_4001,
        0x0a_001f,
        0, // echo AX1, RTI
    ];
    // Clear waits. Set an I0/M0/L0 ring and fill it using immediate stores.
    body.extend([0x40_0000, 0x93_ffe0, 0x37_8000, 0x34_0014, 0x34_0048]);
    body.extend([0xa8_0000, 0xaf_fff0, 0xa0_0000, 0xa7_fff0]);
    for (a, value) in [(0x3fef, 2), (0x3ff1, 9), (0x3ff2, 0x400f), (0x3fff, 0xc00)] {
        body.extend([0x40_0000 | (value << 4), 0x90_0000 | (a << 4)]);
    }
    // Seed TX1 from DM(I0,M0), enable IRQ2 and sleep.
    body.extend([0x60_0000, 0x0d_0cb0, 0x3c_0203, 0x02_8000, 0x18_01cf]);
    body.resize(32, 0);
    let mut rom = vec![0xff; 8192];
    for (dst, word) in rom.chunks_mut(8).zip(body) {
        let [_, hi, mid, lo] = word.to_be_bytes();
        [dst[0], dst[2], dst[4], dst[6]] = [hi, mid, lo, 3];
    }
    rom
}

#[test]
fn reset_to_irq_echo_and_exact_native_pcm() {
    for v in [Variant::Dcs2K, Variant::Dcs8K] {
        let mut bus = Wiring(&mut DcsBoard::new(
            v,
            MemId {
                path: *b"DCS0",
                key: 1,
            },
            program().into(),
        ));
        let mut cpu = Adsp21xx::new(
            Model::Adsp2105,
            MemId {
                path: *b"AD21",
                key: 1,
            },
        );
        bus.0.reset_line(true);
        assert_eq!(bus.tick(&mut cpu), Cycle::Reset);
        bus.0.reset_line(false);
        for _ in 0..128 {
            assert_eq!(bus.tick(&mut cpu), Cycle::Boot);
        }
        assert_eq!(bus.tick(&mut cpu), Cycle::Instruction(0));
        for pc in 8..=26 {
            assert_eq!(bus.tick(&mut cpu), Cycle::Instruction(pc));
        }
        for tick in 1..=320 * 12 {
            if tick == 123 {
                bus.0.post_command(0x5a31);
            }
            let cycle = bus.tick(&mut cpu);
            match tick {
                123 => {
                    assert_eq!(cycle, Cycle::Instruction(4));
                    assert!(!bus.0.irq2());
                }
                124 => assert_eq!(bus.0.take_reply(), Some(0x5a31)),
                125 => assert_eq!(cycle, Cycle::Instruction(6)),
                _ => {}
            }
            if tick % 320 == 0 {
                assert_eq!(
                    bus.0.pop_sample(),
                    Some([i16::MIN, -1, 0, i16::MAX][(tick / 320 - 1) % 4])
                );
            }
            assert_eq!(bus.0.pop_sample(), None);
        }
    }
}

#[test]
fn software_boot_uses_selected_rom_page() {
    let mut image = program();
    image.resize(16384, 0xff);
    // One bank-change and reboot sequence in page zero.
    for (i, word) in [0x40_0010_u32, 0x93_0000, 0x40_2000, 0x93_fff0]
        .into_iter()
        .enumerate()
    {
        let [_, hi, mid, lo] = word.to_be_bytes();
        let base = i * 8;
        image[base..base + 8].copy_from_slice(&[hi, 255, mid, 255, lo, 255, 0, 255]);
    }
    image[8192..8200].copy_from_slice(&[0x4a, 255, 0xbc, 255, 0xd0, 255, 0, 255]);
    let mut bus = Wiring(&mut DcsBoard::new(
        Variant::Dcs8K,
        MemId {
            path: *b"DCS0",
            key: 1,
        },
        image.into(),
    ));
    let mut cpu = Adsp21xx::new(
        Model::Adsp2105,
        MemId {
            path: *b"AD21",
            key: 1,
        },
    );
    for _ in 0..32 {
        assert_eq!(bus.tick(&mut cpu), Cycle::Boot);
    }
    for pc in 0..4 {
        if pc == 2 {
            for _ in 0..7 {
                assert_eq!(bus.tick(&mut cpu), Cycle::Wait);
            }
        }
        assert_eq!(bus.tick(&mut cpu), Cycle::Instruction(pc));
    }
    assert_eq!(bus.0.bank(), 1);
    for _ in 0..32 {
        assert_eq!(bus.tick(&mut cpu), Cycle::Boot);
    }
    assert_eq!(bus.tick(&mut cpu), Cycle::Instruction(0));
    assert_eq!(cpu.read_reg(0, 0), 0xabcd);
}

#[test]
fn paired_restore_during_tx_with_unacknowledged_command() {
    use std::num::NonZeroU64;
    use top_state::{MachineIdentity, Slot, Synced, hash_slot, load, save};

    let identity = MachineIdentity {
        fingerprint: [0; 16],
        behaviour_epoch: 1,
        tables: 0,
        continuations: &[],
        host_event_capacity: 0,
    };
    let mut board = Synced::new(
        DcsBoard::new(
            Variant::Dcs8K,
            MemId {
                path: *b"DCS0",
                key: 1,
            },
            program().into(),
        ),
        NonZeroU64::MIN,
        &identity,
    )
    .unwrap();
    let mut cpu = Synced::new(
        Adsp21xx::new(
            Model::Adsp2105,
            MemId {
                path: *b"AD21",
                key: 1,
            },
        ),
        NonZeroU64::new(2).unwrap(),
        &identity,
    )
    .unwrap();
    let mut board_cut = Slot::new(&board, top_dcs::State::power_on());
    let mut cpu_cut = Slot::new(&cpu, top_adsp21xx::State::power_on());

    // Boot, execute through TX1 and clock the first seven of sixteen bits.
    for _ in 0..128 + 20 + 151 {
        Wiring(&mut board.sys).tick(&mut cpu.sys);
    }
    board.sys.post_command(0x7142);
    save(&mut board, &mut board_cut).unwrap();
    save(&mut cpu, &mut cpu_cut).unwrap();
    let mut expected = None;
    for run in 0..2 {
        if run == 1 {
            board.sys.reset_line(true);
            cpu.sys.reset_line(true);
            load(&mut board, &mut board_cut).unwrap();
            load(&mut cpu, &mut cpu_cut).unwrap();
        }
        assert!(board.sys.irq2());
        for _ in 0..1600 {
            Wiring(&mut board.sys).tick(&mut cpu.sys);
        }
        assert_eq!(board.sys.take_reply(), Some(0x7142));
        for sample in [i16::MIN, -1, 0, i16::MAX, i16::MIN] {
            assert_eq!(board.sys.pop_sample(), Some(sample));
        }
        assert_eq!(board.sys.pop_sample(), None);
        let mut board_end = Slot::new(&board, top_dcs::State::power_on());
        let mut cpu_end = Slot::new(&cpu, top_adsp21xx::State::power_on());
        save(&mut board, &mut board_end).unwrap();
        save(&mut cpu, &mut cpu_end).unwrap();
        let hashes = (
            hash_slot(&board_end).unwrap().root,
            hash_slot(&cpu_end).unwrap().root,
        );
        if let Some(first) = expected {
            assert_eq!(first, hashes);
        }
        expected = Some(hashes);
    }
}
