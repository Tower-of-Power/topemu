// SPDX-License-Identifier: MPL-2.0
//! Synthetic tests for passive Sega Saturn machine inspection (DBG-01).

use alloc::vec;
use alloc::vec::Vec;

use top_saturn::map::BOOT_ROM_BYTES;
use top_saturn::profile::Profile;
use top_scu::dsp::control as dsp_control;
use top_scu::reg as scu_reg;
use top_smpc::Area;
use top_smpc::rtc::Start;
use top_state::{Pod, Put};
use top_time::civil::CivilTime;
use top_time::{SaturnClock, Time};
use top_vdp2::{reg as vdp2_reg, tvstat};

use crate::machine::Machine;

const START: Start = Start {
    now: CivilTime::Y2000,
    away: None,
    kept: None,
};

struct Bytes(Vec<u8>);

impl Put for Bytes {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

fn scalar_bytes(machine: &Machine) -> Vec<u8> {
    let mut out = Bytes(Vec::new());
    machine.scalars().put(&mut out);
    out.0
}

fn boot_image(code: &[u16], pool: &[u32]) -> Vec<u8> {
    let mut rom = vec![0_u8; BOOT_ROM_BYTES as usize];
    // Master power-on PC = 0x0000_0400, SP = 0x0600_2000.
    rom[0..4].copy_from_slice(&0x0000_0400_u32.to_be_bytes());
    rom[4..8].copy_from_slice(&0x0600_2000_u32.to_be_bytes());
    for (dst, &word) in rom[0x400..].chunks_exact_mut(2).zip(code) {
        dst.copy_from_slice(&word.to_be_bytes());
    }
    for (dst, &word) in rom[0x440..].chunks_exact_mut(4).zip(pool) {
        dst.copy_from_slice(&word.to_be_bytes());
    }
    rom
}

#[test]
fn physical_memory_slices_and_bus_peeks_agree_without_mutating_state() {
    let rom = boot_image(&[0xAFFE, 0x0009], &[]);
    let mut machine = Machine::new(Profile { area: Area::Japan }, &rom, START).unwrap();
    // Seed distinct bytes across every physical memory region directly.
    assert!(
        machine
            .devices
            .hw
            .ram_low
            .write(0x10, &[0x11, 0x22, 0x33, 0x44])
    );
    assert!(
        machine
            .devices
            .hw
            .ram_high
            .write(0x20, &[0x55, 0x66, 0x77, 0x88])
    );
    assert!(machine.devices.hw.backup.write(0x03, &[0xA5]));
    assert!(machine.devices.hw.scsp.write_sound_ram(0x40, &[0x9A, 0xBC]));
    assert!(machine.devices.hw.vdp1.write_vram(0x50, &[0xDE, 0xAD]));
    assert!(
        machine
            .devices
            .hw
            .vdp1
            .write_draw_buffer(0x60, &[0xBE, 0xEF])
    );
    assert!(machine.devices.hw.vdp2.write_vram(0x70, &[0xCA, 0xFE]));
    assert!(machine.devices.hw.vdp2.write_colour_ram(0x80, 0x7C1F));

    // Arm side-effecting SCU, VDP2 and CD block registers.
    machine
        .devices
        .scu
        .write(scu_reg::PPAF, dsp_control::LOAD | 0x09);
    machine.devices.scu.write(scu_reg::PDA, 0x04);
    machine.devices.scu.write(scu_reg::PDD, 0x1357_2468);
    machine.devices.scu.write(scu_reg::PDA, 0x04);
    machine.devices.scu.dsp_mut().flags |= dsp_control::V | dsp_control::E;
    machine.devices.hw.vdp2.write(vdp2_reg::EXTEN, 0x0200);
    machine.devices.hw.vdp2.external_latch();
    let mut advance = 25;
    let _ = machine.devices.hw.vdp2.advance(&mut advance);
    machine.devices.hw.board.data = 0xAA55_1234;

    let before = scalar_bytes(&machine);

    assert_eq!(machine.profile().area, Area::Japan);
    assert_eq!(machine.clock_setting(), SaturnClock::Dots320);
    assert_eq!(machine.boot_rom().len(), BOOT_ROM_BYTES as usize);
    assert_eq!(machine.work_ram_low().len(), 0x10_0000);
    assert_eq!(machine.work_ram_high().len(), 0x10_0000);
    assert_eq!(machine.backup().len(), 0x8000);
    assert_eq!(machine.sound_ram().len(), 0x8_0000);
    assert_eq!(machine.vdp1_vram().len(), 0x8_0000);
    assert_eq!(machine.vdp1_draw_buffer().len(), 0x4_0000);
    assert_eq!(machine.vdp1_display_buffer().len(), 0x4_0000);
    assert_eq!(machine.vdp2_vram().len(), 0x8_0000);
    assert_eq!(machine.vdp2_colour_ram().len(), 0x1000);
    assert_eq!(machine.sh2_cache_ram(false).len(), 0x1000);
    assert_eq!(machine.sh2_cache_ram(true).len(), 0x1000);

    // Physical regions match logical SH-2 cache-through reads.
    let mut buf = [0_u8; 4];
    machine.peek_sh2_bus(false, 0x2000_0000, &mut buf);
    assert_eq!(buf, 0x0000_0400_u32.to_be_bytes());
    machine.peek_sh2_bus(false, 0x2020_0010, &mut buf);
    assert_eq!(buf, [0x11, 0x22, 0x33, 0x44]);
    machine.peek_sh2_bus(false, 0x2600_0020, &mut buf);
    assert_eq!(buf, [0x55, 0x66, 0x77, 0x88]);
    // Backup RAM lives on odd bytes; even bytes read 0xFF.
    assert_eq!(machine.peek_sh2_byte(false, 0x2018_0006), 0xFF);
    assert_eq!(machine.peek_sh2_byte(false, 0x2018_0007), 0xA5);
    assert_eq!(machine.peek_sh2_byte(false, 0x25A0_0040), 0x9A);
    assert_eq!(machine.peek_sh2_byte(false, 0x25A0_0041), 0xBC);
    assert_eq!(machine.peek_sh2_byte(false, 0x25C0_0050), 0xDE);
    assert_eq!(machine.peek_sh2_byte(false, 0x25C8_0060), 0xBE);
    assert_eq!(machine.peek_sh2_byte(false, 0x25E0_0070), 0xCA);
    assert_eq!(machine.peek_sh2_byte(false, 0x25F0_0080), 0x7C);
    assert_eq!(machine.peek_sh2_byte(false, 0x25F0_0081), 0x1F);
    // Open A-bus CS0/CS1/dummy return 0xFF; work RAM low gap returns 0xFF.
    assert_eq!(machine.peek_sh2_byte(false, 0x2200_0000), 0xFF);
    assert_eq!(machine.peek_sh2_byte(false, 0x24FF_FFFF), 0xFF);
    assert_eq!(machine.peek_sh2_byte(false, 0x2030_0000), 0xFF);

    // Side-effecting registers return their live values without mutating latches.
    machine.peek_sh2_bus(false, 0x25FE_0080, &mut buf);
    assert_eq!(
        u32::from_be_bytes(buf),
        dsp_control::V | dsp_control::E | 0x09
    );
    machine.peek_sh2_bus(false, 0x25FE_008C, &mut buf);
    assert_eq!(u32::from_be_bytes(buf), 0x1357_2468);
    let mut tvstat_bytes = [0_u8; 2];
    machine.peek_sh2_bus(false, 0x25F8_0004, &mut tvstat_bytes);
    assert_ne!(u16::from_be_bytes(tvstat_bytes) & tvstat::EXLTFG, 0);
    let _ = machine.peek_sh2_byte(false, 0x25F8_0002); // EXTEN
    let _ = machine.peek_sh2_byte(false, 0x2589_0024); // CD CR4

    // Sound 68EC000 logical bus: sound RAM, unpopulated gap, SCSP registers, silence.
    let mut snd = [0_u8; 2];
    machine.peek_sound_bus(0x00_0040, &mut snd);
    assert_eq!(snd, [0x9A, 0xBC]);
    assert_eq!(machine.peek_sound_byte(0x08_0000), 0);
    assert_eq!(machine.peek_sound_byte(0x20_0000), 0);
    assert_eq!(machine.peek_sound_byte(0xFF_FFFF), 0);

    // Zero state mutation across every peek.
    assert_eq!(scalar_bytes(&machine), before);
    assert_eq!(machine.scu().state().dsp.data_address, 0x04);
    assert_ne!(
        machine.vdp2().peek(vdp2_reg::TVSTAT).unwrap() & tvstat::EXLTFG,
        0
    );
}

#[test]
fn special_bus_peeks_cover_scsp_mirror_cd_repeat_and_rgb888_cram() {
    let rom = boot_image(&[0xAFFE, 0x0009], &[]);
    let mut machine = Machine::new(Profile { area: Area::Japan }, &rom, START).unwrap();
    machine.devices.hw.scsp.write(0x41E, 0x05A5); // SCIEB (readable)
    machine.devices.hw.vdp2.write(vdp2_reg::RAMCTL, 0x2000);
    assert!(machine.devices.hw.vdp2.write_colour_ram(0x00, 0x8012));
    assert!(machine.devices.hw.vdp2.write_colour_ram(0x02, 0x3456));
    let before = scalar_bytes(&machine);

    // Sound bus mirrors SCSP registers every 0x1000 bytes across 0x10_0000..=0x1F_FFFF.
    let mut scsp = [0_u8; 2];
    let mut mirror = [0_u8; 2];
    machine.peek_sound_bus(0x10_041E, &mut scsp);
    machine.peek_sound_bus(0x10_141E, &mut mirror);
    assert_eq!(scsp, 0x05A5_u16.to_be_bytes());
    assert_eq!(mirror, scsp);

    // CD block second halfword repeats the first halfword on a 32-bit read.
    let mut cd_word = [0_u8; 4];
    machine.peek_sh2_bus(false, 0x2589_0008, &mut cd_word);
    assert_eq!(cd_word[0..2], cd_word[2..4]);

    // VDP2 colour RAM in RGB888 mode decodes across the two halves.
    assert_eq!(machine.peek_sh2_byte(false, 0x25F0_0000), 0x80);
    assert_eq!(machine.peek_sh2_byte(false, 0x25F0_0001), 0x12);
    assert_eq!(machine.peek_sh2_byte(false, 0x25F0_0002), 0x34);
    assert_eq!(machine.peek_sh2_byte(false, 0x25F0_0003), 0x56);

    assert_eq!(scalar_bytes(&machine), before);
}

#[test]
fn sh2_logical_peek_distinguishes_cached_ram_from_cache_through_and_exposes_cache_ram() {
    // Enable master SH-2 cache (CCR = 0x11: purge + enable), fill a cache line
    // from work RAM high (0x0600_0100 == 0x42), then overwrite SDRAM via the
    // cache-through alias (0x2600_0100 = 0x99). Because SH7604 cache-through
    // writes leave cached line data unchanged, cached and cache-through peeks
    // diverge. Also write 0xAB directly to cache data RAM at 0xC000_0010.
    let code: [u16; 13] = [
        0xD10F, // mov.l @(60,pc),r1 -> pool[0] at 0x440 (0xFFFF_FE92, CCR)
        0xE011, // mov #$11,r0 (CP | CE)
        0x2100, // mov.b r0,@r1
        0xD20F, // mov.l @(60,pc),r2 -> pool[1] at 0x444 (0x0600_0100, cached)
        0x6020, // mov.b @r2,r0 (allocating cache miss loads 0x42)
        0xD30F, // mov.l @(60,pc),r3 -> pool[2] at 0x448 (0x2600_0100, cache-through)
        0xE099, // mov #$99,r0
        0x2300, // mov.b r0,@r3 (writes SDRAM, leaves cached line stale)
        0xD40E, // mov.l @(56,pc),r4 -> pool[3] at 0x44C (0xC000_0010, cache data array)
        0xE0AB, // mov #$AB,r0
        0x2400, // mov.b r0,@r4
        0xAFFE, // bra self (0x416)
        0x0009, // nop
    ];

    let pool = [0xFFFF_FE92, 0x0600_0100, 0x2600_0100, 0xC000_0010];
    let rom = boot_image(&code, &pool);
    let mut machine = Machine::new(Profile { area: Area::Japan }, &rom, START).unwrap();
    assert!(machine.devices.hw.ram_high.write(0x100, &[0x42]));

    let target = Time::saturn(machine.ticks_per_system_clock() * 2000);
    machine.run_until(target).unwrap();
    assert!(
        (0x416..=0x418).contains(&machine.sh2(false).state().regs.pc),
        "master SH-2 should reach the bra-self loop"
    );

    let before = scalar_bytes(&machine);
    assert_eq!(machine.peek_sh2_byte(false, 0xFFFF_FE92) & 1, 1);
    assert_eq!(machine.peek_sh2_byte(false, 0x0600_0100), 0x42);
    assert_eq!(machine.peek_sh2_byte(false, 0x2600_0100), 0x99);
    assert_eq!(machine.work_ram_high()[0x100], 0x99);
    assert_eq!(machine.peek_sh2_byte(false, 0xC000_0010), 0xAB);
    assert_eq!(machine.sh2_cache_ram(false)[0x10], 0xAB);
    // Slave cache is independent and still reset-held.
    assert!(machine.sh2_reset_held(true));
    assert_eq!(machine.peek_sh2_byte(true, 0x0600_0100), 0x99);
    assert!(machine.sound_reset_held());
    assert_eq!(machine.sound_cpu_pc(), None);
    assert_eq!(scalar_bytes(&machine), before);
}
