// SPDX-License-Identifier: MPL-2.0
//! Integration of the optional HLE BIOS enhancement into `System<Ngp>`
//! (ADR-0005, ADR-0019, S-NGP-SYS §§5–10).
//!
//! Pure data and algorithms (synthetic ROM layout, trap classification,
//! system-call decoders, serial ring buffers, font bitmap and `NHLE` state)
//! live in `top_ngp::hle`. This module wires them to the live TLCS-900/H,
//! TMP95C061 MCU, RTC, K1GE/K2GE and cartridge NOR flash.

use super::{Config, Exec, Model, Source, board::MainPort};
use alloc::vec::Vec;
use top_cart::ngp::Density;
use top_ngp::hle::{
    ALARM_NONE, ALARM_RUNNING, ALARM_WAKE, BOOT_TRAP, COMPAT_PALETTE, DEFAULT_RETI,
    DEFAULT_SHADE_LUTS, Hle, IntSource, RAM_HOOK_ALARM, RAM_HOOK_BASE, RAM_HOOK_SLOTS,
    RAM_HOOK_VBLANK, SHUTDOWN_HALT, SysCall, Trap, render_sysfont, return_pc, trap_at, valid_alarm,
};
use top_tlcs900::{Cpu, DebugRegister};

const ADDR_MASK: u32 = 0x00ff_ffff;
const STACK_TOP: u32 = 0x0000_6c00;
const STATUS_OK: u8 = 0x00;
const STATUS_EMPTY: u8 = 0x01;
const STATUS_ERR: u8 = 0xff;

/// Dispatch an HLE BIOS trap when the CPU is quiescent at a trap PC.
pub(super) fn dispatch<X: Exec, P>(
    cpu: &mut Cpu,
    hle: &mut Hle,
    port: &mut MainPort<'_, '_, X, P>,
    config: &Config,
    at: u64,
) {
    if !config.hle || !cpu.debug_quiescent() {
        return;
    }
    let Some(trap) = trap_at(cpu.registers().pc) else {
        return;
    };
    match trap {
        Trap::Boot => boot(cpu, hle, port, config, at),
        Trap::Nmi => shutdown(cpu, port, at),
        Trap::VBlank => vblank(cpu, hle, port),
        Trap::Alarm => alarm(cpu, hle, port),
        Trap::Hook(slot) => jump_hook(cpu, port, slot),
        Trap::Swi1 => {
            let id = ((cpu.registers().banks[3][0] >> 8) & 0xff).to_le_bytes()[0];
            if call(id, cpu, hle, port, config, at) {
                set_pc(cpu, return_pc(trap));
            }
        }
        Trap::Call(id) => {
            if call(id, cpu, hle, port, config, at) {
                set_pc(cpu, return_pc(trap));
            }
        }
    }
}

/// Cold reset / boot handoff: configure board, video, MCU and BIOS work RAM,
/// then enter the cartridge at its header entry address (S-NGP-SYS §§2, 6–10).
fn boot<X: Exec, P>(
    cpu: &mut Cpu,
    hle: &mut Hle,
    port: &mut MainPort<'_, '_, X, P>,
    config: &Config,
    at: u64,
) {
    hle.state = top_ngp::hle::HleState::NEW;

    // Chip selects (S-NGP-SYS §2): CS0 at $200000..$3FFFFF, CS1 at $800000..$9FFFFF.
    for (addr, value) in [
        (0x3c, 0x20),
        (0x3d, 0xff),
        (0x3e, 0x80),
        (0x3f, 0x7f),
        (0x5c, 0xff),
        (0x5d, 0xff),
        (0x68, 0x17),
        (0x69, 0x17),
        (0x6a, 0x10),
    ] {
        port.board.selects.write(addr, value);
    }

    // Clock gear 0 (6.144 MHz), disable watchdog, enable prescaler, INT4 falling edge.
    port.mcu.write(0x80, 0x00);
    cpu.set_gear(0);
    port.mcu.write(0x6e, 0x00);
    port.mcu.write(0x6f, 0xb1);
    port.mcu.write(0x20, 0x80);
    port.mcu.write(0x38, 0x30);
    port.mcu.write(0x7b, 0x04);
    port.mcu.set_priority(Source::Int4, 4);
    port.mcu.clear(Source::Int4);

    // Console I/O and wake marker (ADR-0019 shutdown tracking).
    port.board.io[0] = 0x00; // $B2 RTS low
    port.board.io[1] = 0x04; // $B3 Power NMI gate enabled
    port.board.io[4] = 0x05; // $B6 wake marker
    port.off.b6(0x05, at, true);
    port.board.mailbox = 0x00;
    port.audio
        .main_write(0xb8, 0x55, at, port.exec.policy().hooks());
    port.board.gate(port.mcu, port.sound, 0xaa, at);

    // Video registers, shade LUTs, K2GE compatibility palette and default system font.
    let cart_mode = config.cart.get(0x23).copied().unwrap_or(0x00);
    let compat_mode = boot_video(port, config.model, cart_mode, at);

    // BIOS work RAM ($6C00..=$6FFF): header cache, chip types, status and hook table.
    boot_work_ram(port, config, cart_mode, compat_mode);

    // Hand off to the cartridge entry point with XSP = $6C00 and SR = $F800 (IFF=7).
    let _ = cpu.debug_poke(DebugRegister::Index(3), STACK_TOP);
    let _ = cpu.debug_poke(DebugRegister::Sr, 0xf800);
    let entry = config
        .cart
        .get(0x1c..0x20)
        .and_then(|s| <[u8; 4]>::try_from(s).ok())
        .map_or(0, |b| u32::from_le_bytes(b) & ADDR_MASK);
    if entry != 0 {
        set_pc(cpu, entry);
    } else {
        set_pc(cpu, BOOT_TRAP + 1);
    }
}

fn boot_video<X: Exec, P>(
    port: &mut MainPort<'_, '_, X, P>,
    model: Model,
    cart_mode: u8,
    at: u64,
) -> u8 {
    for (off, value) in [
        (0x002, 0x00),
        (0x003, 0x00),
        (0x004, 0xa0),
        (0x005, 0x98),
        (0x006, 0xc6),
        (0x012, 0x00),
        (0x020, 0x00),
        (0x021, 0x00),
        (0x030, 0x00),
        (0x032, 0x00),
        (0x033, 0x00),
        (0x034, 0x00),
        (0x035, 0x00),
        (0x118, 0x00),
    ] {
        port.hle_video_write(off, value, at);
    }
    for (i, &shade) in DEFAULT_SHADE_LUTS.iter().enumerate() {
        port.hle_video_write(0x100 + i, shade, at);
    }
    let compat_mode = if model == Model::Ngpc {
        for bank in 0..8usize {
            let base = 0x380 + bank * 16;
            for (shade, &rgb) in COMPAT_PALETTE.iter().enumerate() {
                let [lo, hi] = rgb.to_le_bytes();
                port.hle_video_write(base + shade * 2, lo, at);
                port.hle_video_write(base + shade * 2 + 1, hi, at);
            }
        }
        if cart_mode < 0x10 {
            port.hle_video_write(0x7e2, 0x80, at);
            0x00
        } else {
            port.hle_video_write(0x7e2, 0x00, at);
            0x10
        }
    } else {
        0x00
    };
    load_sysfont(port, 0x03, at);
    // Enable VINT and HINT ($8000 = $C0) after register setup.
    port.hle_video_write(0x000, 0xc0, at);
    compat_mode
}

fn boot_work_ram<X: Exec, P>(
    port: &mut MainPort<'_, '_, X, P>,
    config: &Config,
    cart_mode: u8,
    compat_mode: u8,
) {
    let _ = port.memory.work.fill(0x2c00, 0x400, 0x00);
    if config.cart.len() >= 0x30 {
        let _ = port.memory.work.write(0x2c00, &config.cart[0x1c..0x23]);
        let _ = port.memory.work.write(0x2c08, &config.cart[0x24..0x30]);
    }
    let chip_code = |select: usize| match config.profile.chip(select).map(|c| c.density) {
        None => 0,
        Some(Density::Mbit4) => 1,
        Some(Density::Mbit8) => 2,
        Some(Density::Mbit16) => 3,
    };
    write_work_byte(port, 0x6c58, chip_code(0));
    write_work_byte(port, 0x6c59, chip_code(1));
    // Main battery ADC (1023 = full), pad copy, boot/shutdown flags, language (English), OS version.
    write_work_byte(port, 0x6f80, 0xff);
    write_work_byte(port, 0x6f81, 0x03);
    write_work_byte(port, 0x6f82, port.board.pad);
    write_work_byte(port, 0x6f87, 0x01);
    write_work_byte(port, 0x6f90, cart_mode);
    write_work_byte(
        port,
        0x6f91,
        match config.model {
            Model::Ngp => 0x00,
            Model::Ngpc => 0x10,
        },
    );
    write_work_byte(port, 0x6f95, compat_mode);

    // Populate all 18 RAM interrupt hooks ($6FB8..=$6FFF) with DEFAULT_RETI.
    let default_bytes = DEFAULT_RETI.to_le_bytes();
    for slot in 0..RAM_HOOK_SLOTS {
        let off = (RAM_HOOK_BASE as usize - 0x4000) + slot * 4;
        let _ = port.memory.work.write(off, &default_bytes);
    }
}

/// Complete the HLE shutdown sequence (`$B6 = $50` + STOP-mode HALT in BIOS space).
fn shutdown<X: Exec, P>(cpu: &mut Cpu, port: &mut MainPort<'_, '_, X, P>, at: u64) {
    port.board.io[4] = 0x50;
    port.off.b6(0x50, at, true);
    // Disable watchdog and select STOP standby mode (WDMOD HALTM = 01).
    port.mcu.write(0x6e, 0x04);
    port.mcu.write(0x6f, 0xb1);
    // Mask ordinary interrupts so the STOP HALT completes cleanly.
    let sr = (cpu.registers().sr | 0x7000) & 0x73d7 | 0x8800;
    let _ = cpu.debug_poke(DebugRegister::Sr, u32::from(sr));
    set_pc(cpu, SHUTDOWN_HALT);
}

/// `VBlank` (`INT4`) BIOS preamble: service watchdog, refresh `$6F82` pad copy,
/// honour clock-gear auto-restore on panel input, then jump to `$6FCC`.
fn vblank<X: Exec, P>(cpu: &mut Cpu, hle: &mut Hle, port: &mut MainPort<'_, '_, X, P>) {
    port.mcu.write(0x6f, 0x4e);
    let pad = port.board.pad;
    write_work_byte(port, 0x6f82, pad);
    if hle.state.gear_auto_restore && pad != 0 {
        port.mcu.write(0x80, 0x00);
        cpu.set_gear(0);
    }
    jump_hook(cpu, port, RAM_HOOK_VBLANK);
}

/// RTC alarm (`INT0`) BIOS preamble: disarm the alarm line, and if a running
/// alarm was armed via `VECT_ALARMSET`, dispatch to `$6FC8`.
fn alarm<X: Exec, P>(cpu: &mut Cpu, hle: &mut Hle, port: &mut MainPort<'_, '_, X, P>) {
    let ctrl = port.rtc.read(0x90) & !0x02;
    port.rtc.write(0x90, ctrl);
    port.mcu.pin(Source::Int0, port.rtc.line());
    if hle.state.alarm_mode == ALARM_RUNNING {
        hle.state.alarm_mode = ALARM_NONE;
        let flags = port.memory.work.bytes()[0x6f83 - 0x4000] & !0x40;
        write_work_byte(port, 0x6f83, flags);
        jump_hook(cpu, port, RAM_HOOK_ALARM);
    } else {
        set_pc(cpu, DEFAULT_RETI);
    }
}

/// Read a 24-bit handler pointer from work RAM `slot` (`$6FB8..=$6FFC`) and
/// jump there, falling back to `DEFAULT_RETI` if null or pointing at an HLE trap.
fn jump_hook<X: Exec, P>(cpu: &mut Cpu, port: &MainPort<'_, '_, X, P>, slot: u32) {
    let off = (slot - 0x4000) as usize;
    let bytes: [u8; 4] = port.memory.work.bytes()[off..off + 4]
        .try_into()
        .unwrap_or([0; 4]);
    let target = u32::from_le_bytes(bytes) & ADDR_MASK;
    if target == 0 || trap_at(target).is_some() {
        set_pc(cpu, DEFAULT_RETI);
    } else {
        set_pc(cpu, target);
    }
}

/// Execute BIOS system call `id` (S-NGP-SYS §8). Returns `true` if the caller
/// should proceed to its `RET`/`RETI` stub, or `false` if control transferred
/// away (such as `VECT_SHUTDOWN`).
fn call<X: Exec, P>(
    id: u8,
    cpu: &mut Cpu,
    hle: &mut Hle,
    port: &mut MainPort<'_, '_, X, P>,
    config: &Config,
    at: u64,
) -> bool {
    let bank = cpu.registers().banks[3];
    let [xwa3, xbc3, xde3, xhl3] = bank;
    let [ra3, _, _, _] = xwa3.to_le_bytes();
    let [rc3, rb3, qc3, _] = xbc3.to_le_bytes();
    let units = u16::from_le_bytes([rc3, rb3]);
    let [_, rd3, _, _] = xde3.to_le_bytes();

    match SysCall::from_id(id) {
        SysCall::Shutdown => {
            shutdown(cpu, port, at);
            return false;
        }
        SysCall::ClockGearSet => {
            if rb3 <= 4 {
                port.mcu.write(0x80, rb3);
                cpu.set_gear(rb3);
            }
            hle.state.gear_auto_restore = rc3 != 0;
        }
        SysCall::RtcGet => {
            let cal = port.rtc.calendar();
            for (i, byte) in cal.into_iter().enumerate() {
                let off = u32::try_from(i).unwrap_or(0);
                port.hle_write_byte(xhl3.wrapping_add(off) & ADDR_MASK, byte, at);
            }
        }
        SysCall::IntLvSet => set_int_level(port, rc3, rb3),
        SysCall::SysFontSet => load_sysfont(port, ra3, at),
        SysCall::FlashWrite => {
            let status = flash_write(cpu, port, config, ra3, units, xhl3, xde3, at);
            set_ra3(cpu, status);
        }
        SysCall::FlashAllErs => {
            let ok = usize::from(ra3) < 2
                && port.memory.flash[usize::from(ra3)]
                    .as_mut()
                    .is_some_and(|block| {
                        port.flash
                            .hle_erase_all(&port.profile, usize::from(ra3), block)
                    });
            set_ra3(cpu, if ok { STATUS_OK } else { STATUS_ERR });
        }
        SysCall::FlashErs => {
            let ok = usize::from(ra3) < 2
                && port.memory.flash[usize::from(ra3)]
                    .as_mut()
                    .is_some_and(|block| {
                        port.flash
                            .hle_erase_block(&port.profile, usize::from(ra3), block, rb3)
                    });
            set_ra3(cpu, if ok { STATUS_OK } else { STATUS_ERR });
        }
        SysCall::AlarmSet => {
            set_ra3(cpu, set_alarm(hle, port, qc3, rb3, rc3, ALARM_RUNNING));
        }
        SysCall::AlarmDownSet => {
            set_ra3(cpu, set_alarm(hle, port, qc3, rb3, rc3, ALARM_WAKE));
        }
        SysCall::FlashProtect => {
            let expected_density = match rc3 {
                0 => Some(Density::Mbit4),
                1 => Some(Density::Mbit8),
                2 => Some(Density::Mbit16),
                _ => None,
            };
            let ok = ra3 == 1
                && expected_density.is_some()
                && port.profile.chip(1).map(|c| c.density) == expected_density
                && port.flash.hle_protect(&port.profile, 1, rb3, rd3);
            set_ra3(cpu, if ok { STATUS_OK } else { STATUS_ERR });
        }
        SysCall::GeModeSet => {
            if config.model == Model::Ngpc {
                if ra3 == 0x00 {
                    port.hle_video_write(0x7e2, 0x80, at);
                    write_work_byte(port, 0x6f95, 0x00);
                } else {
                    port.hle_video_write(0x7e2, 0x00, at);
                    write_work_byte(port, 0x6f95, 0x10);
                }
            }
        }
        com @ (SysCall::ComInit
        | SysCall::ComSendStart
        | SysCall::ComReceiveStart
        | SysCall::ComCreateData
        | SysCall::ComGetData
        | SysCall::ComOnRts
        | SysCall::ComOffRts
        | SysCall::ComSendStatus
        | SysCall::ComReceiveStatus
        | SysCall::ComCreateBufData
        | SysCall::ComGetBufData) => com_call(com, cpu, hle, port, config, rb3, xhl3, at),
        SysCall::Unnamed(_) => {}
    }
    true
}

fn set_int_level<X: Exec, P>(port: &mut MainPort<'_, '_, X, P>, rc3: u8, rb3: u8) {
    if let Some(src) = IntSource::from_rc3(rc3) {
        let mcu_src = match src {
            IntSource::Alarm => Source::Int0,
            IntSource::Z80 => Source::Int5,
            IntSource::Timer0 => Source::T0,
            IntSource::Timer1 => Source::T1,
            IntSource::Timer2 => Source::T2,
            IntSource::Timer3 => Source::T3,
            IntSource::Dma0 => Source::Tc0,
            IntSource::Dma1 => Source::Tc1,
            IntSource::Dma2 => Source::Tc2,
            IntSource::Dma3 => Source::Tc3,
        };
        let level = if rb3 >= 7 { 0 } else { rb3 };
        port.mcu.set_priority(mcu_src, level);
    }
}

#[allow(clippy::too_many_arguments)]
fn com_call<X: Exec, P>(
    call: SysCall,
    cpu: &mut Cpu,
    hle: &mut Hle,
    port: &mut MainPort<'_, '_, X, P>,
    config: &Config,
    rb3: u8,
    xhl3: u32,
    at: u64,
) {
    match call {
        SysCall::ComInit => {
            hle.state.com_init();
            port.board.io[0] = 0x00;
        }
        SysCall::ComSendStart => hle.state.com_send_start(),
        SysCall::ComReceiveStart => hle.state.com_receive_start(),
        SysCall::ComCreateData => set_ra3(cpu, hle.state.com_create_data(rb3)),
        SysCall::ComGetData => {
            if let Some(byte) = hle.state.com_get_data() {
                set_ra3(cpu, STATUS_OK);
                set_rb3(cpu, byte);
            } else {
                set_ra3(cpu, STATUS_EMPTY);
            }
        }
        SysCall::ComOnRts => port.board.io[0] = 0x00,
        SysCall::ComOffRts => port.board.io[0] = 0x01,
        SysCall::ComSendStatus => set_rwa3(cpu, hle.state.com_send_status()),
        SysCall::ComReceiveStatus => set_rwa3(cpu, hle.state.com_receive_status()),
        SysCall::ComCreateBufData => {
            let mut src = xhl3;
            let mut rem = rb3;
            while rem > 0 {
                let byte = port.hle_read_byte(config, src & ADDR_MASK, at);
                if hle.state.com_create_data(byte) != STATUS_OK {
                    break;
                }
                src = src.wrapping_add(1);
                rem -= 1;
            }
            set_xhl3(cpu, src);
            set_rb3(cpu, rem);
        }
        SysCall::ComGetBufData => {
            let mut dst = xhl3;
            let mut rem = rb3;
            while rem > 0 {
                let Some(byte) = hle.state.com_get_data() else {
                    break;
                };
                port.hle_write_byte(dst & ADDR_MASK, byte, at);
                dst = dst.wrapping_add(1);
                rem -= 1;
            }
            set_xhl3(cpu, dst);
            set_rb3(cpu, rem);
        }
        _ => {}
    }
}

#[allow(clippy::too_many_arguments)]
fn flash_write<X: Exec, P>(
    cpu: &mut Cpu,
    port: &mut MainPort<'_, '_, X, P>,
    config: &Config,
    chip: u8,
    units: u16,
    src: u32,
    dest: u32,
    at: u64,
) -> u8 {
    let select = usize::from(chip);
    if select >= 2 {
        return STATUS_ERR;
    }
    if units == 0 {
        return STATUS_OK;
    }
    let total = u32::from(units) * 256;
    let mut buf = Vec::with_capacity(total as usize);
    for i in 0..total {
        buf.push(port.hle_read_byte(config, src.wrapping_add(i) & ADDR_MASK, at));
    }
    let dest_off = dest & ADDR_MASK;
    let ok = port.memory.flash[select].as_mut().is_some_and(|block| {
        port.flash
            .hle_program(&port.profile, select, block, dest_off, &buf)
    });
    if ok {
        set_xhl3(cpu, src.wrapping_add(total));
        set_xde3(cpu, dest.wrapping_add(total));
        set_rbc3(cpu, 0);
        STATUS_OK
    } else {
        STATUS_ERR
    }
}

fn set_alarm<X: Exec, P>(
    hle: &mut Hle,
    port: &mut MainPort<'_, '_, X, P>,
    day: u8,
    hour: u8,
    minute: u8,
    mode: u8,
) -> u8 {
    if !valid_alarm(day, hour, minute) {
        return STATUS_ERR;
    }
    let ctrl = port.rtc.read(0x90) & !0x02;
    port.rtc.write(0x90, ctrl);
    if day != 0xff {
        port.rtc.write(0x98, day);
    }
    if hour != 0xff {
        port.rtc.write(0x99, hour);
    }
    if minute != 0xff {
        port.rtc.write(0x9a, minute);
    }
    port.rtc.write(0x90, ctrl | 0x03);
    port.mcu.pin(Source::Int0, port.rtc.line());
    port.mcu.write(0x7b, port.mcu.iimc() | 0x04);
    hle.state.alarm_mode = mode;
    let mut flags = port.memory.work.bytes()[0x6f83 - 0x4000];
    if mode == ALARM_RUNNING {
        flags |= 0x40;
    } else {
        flags &= !0x40;
    }
    write_work_byte(port, 0x6f83, flags);
    STATUS_OK
}

fn load_sysfont<X: Exec, P>(port: &mut MainPort<'_, '_, X, P>, colors: u8, at: u64) {
    let mut tiles = [0u8; 0x1000];
    render_sysfont(colors, &mut tiles);
    // Pattern RAM tiles 0..256 sit at $A000..=$AFFF (video block offset $2000).
    for (i, &byte) in tiles.iter().enumerate() {
        port.hle_video_write(0x2000 + i, byte, at);
    }
}

fn write_work_byte<X: Exec, P>(port: &mut MainPort<'_, '_, X, P>, addr: u32, value: u8) {
    let _ = port.memory.work.write((addr - 0x4000) as usize, &[value]);
}

fn set_pc(cpu: &mut Cpu, pc: u32) {
    let _ = cpu.debug_poke(DebugRegister::Pc, pc & ADDR_MASK);
}

fn set_ra3(cpu: &mut Cpu, value: u8) {
    let old = cpu.registers().banks[3][0];
    let _ = cpu.debug_poke(
        DebugRegister::Bank { bank: 3, reg: 0 },
        (old & !0xff) | u32::from(value),
    );
}

fn set_rwa3(cpu: &mut Cpu, value: u16) {
    let old = cpu.registers().banks[3][0];
    let _ = cpu.debug_poke(
        DebugRegister::Bank { bank: 3, reg: 0 },
        (old & !0xffff) | u32::from(value),
    );
}

fn set_rb3(cpu: &mut Cpu, value: u8) {
    let old = cpu.registers().banks[3][1];
    let _ = cpu.debug_poke(
        DebugRegister::Bank { bank: 3, reg: 1 },
        (old & !0xff00) | (u32::from(value) << 8),
    );
}

fn set_rbc3(cpu: &mut Cpu, value: u16) {
    let old = cpu.registers().banks[3][1];
    let _ = cpu.debug_poke(
        DebugRegister::Bank { bank: 3, reg: 1 },
        (old & !0xffff) | u32::from(value),
    );
}

fn set_xde3(cpu: &mut Cpu, value: u32) {
    let _ = cpu.debug_poke(DebugRegister::Bank { bank: 3, reg: 2 }, value);
}

fn set_xhl3(cpu: &mut Cpu, value: u32) {
    let _ = cpu.debug_poke(DebugRegister::Bank { bank: 3, reg: 3 }, value);
}
