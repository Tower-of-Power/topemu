// SPDX-License-Identifier: MPL-2.0
//! Side-effect-free Atari Lynx debugger peek APIs and observation resource tags
//! (`#414`, ADR-0027 §12.2).
//!
//! Every inspection helper in this module takes `&self` on [`System<Lynx>`] and
//! never mutates DRAM, `MAPCTL`, the `74HC4040` cartridge ripple counter, the
//! 100-poll Microwire EEPROM busy counter, the `ComLynx` UART RX queue (`SERDAT`),
//! Mikey timer/prescaler/IRQ latches, or Suzy's `UNSAFE` hazard flag.

use top_6502::Registers;
use top_cart::lynx::{Bank, Eeprom};
use top_mikey::{AudioDebugView, MikeyDebugView, UartDebugView};
use top_suzy::SuzyDebugView;

use super::{Lynx, LynxModel, board::Target};
use crate::System;

/// `Apply` resource ID: Mikey LCD DMA burst or standalone DRAM refresh in Phase 5.
pub const LYNX_APPLY_LCD_DMA: u16 = 0x4c01;
/// `Apply` resource ID: `VBlank` line 0 field edge in Phase 3.
pub const LYNX_APPLY_FIELD_EDGE: u16 = 0x4c02;
/// `Apply` resource ID: Suzy sprite run completion in Phase 7.
pub const LYNX_APPLY_SUZY_DONE: u16 = 0x4c03;
/// `Apply` resource ID: Mikey IRQ waking a sleeping CPU in Phase 6.
pub const LYNX_APPLY_IRQ_WAKE: u16 = 0x4c04;
/// `Apply` resource ID: `ComLynx` UART Timer 4 borrow tick in Phase 4.
pub const LYNX_APPLY_UART_TICK: u16 = 0x4c05;
/// `Apply` resource ID: Mikey audio stem transition after tick integration.
pub const LYNX_APPLY_AUDIO_STEMS: u16 = 0x4c06;
/// Phase 3 or CPU CTLB clock. Written bytes are the clock and borrow masks,
/// sampled is the prescaler phase, and order 1 marks a software clock.
pub const LYNX_APPLY_MIKEY_TIMER: u16 = 0x4c21;
/// CPU palette change. Order is the pen index, address packs line:pixel,
/// written is the new GBR value, and sampled is the old GBR value.
pub const LYNX_APPLY_PALETTE_WRITE: u16 = 0x4c22;
/// `Apply` resource ID: Lynx event viewer bus-ownership, line-start, and sleep transitions (`#424`).
pub const LYNX_APPLY_EVENT_BUS: u16 = 0x4c24;
/// `Apply` resource ID: Lynx event viewer per-timer and `ComLynx` UART IRQ latches (`#424`).
pub const LYNX_APPLY_EVENT_IRQ: u16 = 0x4c25;

/// Apply resource and record tags for passive Lynx event viewer & frame budget capture (`#424`).
#[doc(hidden)]
pub mod lynx_event_trace {
    pub const RESOURCE_BUS: u16 = super::LYNX_APPLY_EVENT_BUS;
    pub const RESOURCE_IRQ: u16 = super::LYNX_APPLY_EVENT_IRQ;
    pub const LINE_START: u8 = 0;
    pub const BUS_CLAIM: u8 = 1;
    pub const SLEEP_ENTER: u8 = 2;
    pub const SUZY_LCD_GRANT: u8 = 3;
    pub const POWER_CHANGE: u8 = 4;

    pub const TARGET_RAM: u16 = super::super::board::Target::Ram as u16;
    pub const TARGET_ROM: u16 = super::super::board::Target::Rom as u16;
    pub const TARGET_MAP: u16 = super::super::board::Target::Map as u16;
    pub const TARGET_MIKEY: u16 = super::super::board::Target::Mikey as u16;
    pub const TARGET_SUZY: u16 = super::super::board::Target::Suzy as u16;
}
/// Post-tick audio levels for the Lynx monitor, held starting at the event edge.
/// Written packs four signed stem bytes. Sampled packs four left then four
/// right weight nibbles, least significant nibble first.
pub const LYNX_APPLY_AUDIO_MONITOR: u16 = 0x4c26;
/// `Apply` resource ID: 65SC02 bus cycle classification for CDL, trace, last writer,
/// and per-function profiling (`#429`).
///
/// - `order`: [`top_6502::AccessKind`] discriminant (`0..=9`).
/// - `addr`: 16-bit logical/pin bus address.
/// - `written`: `byte | (target << 8)` where `target` is the live `MAPCTL` decode
///   (`0=DRAM, 1=BootRom, 2=MapCtl, 3=Mikey, 4=Suzy`).
/// - `sampled`: elapsed wait ticks (`effect - grant`).
pub const LYNX_APPLY_CPU_CYCLE: u16 = 0x4c28;
/// `Apply` resource ID: cartridge ROM, Bank-1 NVRAM, or Microwire EEPROM access
/// triggered through `RCART0`/`RCART1` (`#429`).
///
/// - `order`: `space_tag | (u8::from(is_write) << 4)` where `space_tag` is
///   `0` (`CART_ROM`), `1` (`CART_NVRAM`), or `2` (`EEPROM`).
/// - `addr`: physical byte offset in the target space.
/// - `written`: transferred byte value.
/// - `sampled`: bank index (`0..=3`) for ROM/NVRAM, or `0` for EEPROM.
pub const LYNX_APPLY_CART_ACCESS: u16 = 0x4c29;

/// Passive guest-diagnostic facts. Only the opted-in Lynx observer consumes these.
#[doc(hidden)]
pub mod lynx_guest_trace {
    pub const RESOURCE: u16 = 0x4c2a;
    pub const POWER: u8 = 0;
    pub const SLEEP: u8 = 1;
    pub const VIDEO_WRITE: u8 = 2;
    pub const COLLISION_WRITE: u8 = 3;
    pub const EEPROM: u8 = 4;
    pub const PUSH_WRAP: u8 = 5;
    pub const PULL_WRAP: u8 = 6;
    pub const MATH_READ: u8 = 7;
    pub const DRAM_READ: u8 = 8;
    pub const DRAM_FETCH: u8 = 9;
    pub const DRAM_WRITE: u8 = 10;
    pub const UART_OVERRUN: u8 = 11;
}

/// Apply resource and record tags for passive Suzy SCB inspection.
#[doc(hidden)]
pub mod lynx_scb_trace {
    pub const RESOURCE: u16 = 0x4c07;
    pub const SPRGO: u8 = 0;
    pub const BEGIN: u8 = 1;
    pub const SETUP: u8 = 2;
    pub const PENS: u8 = 3;
    pub const PIXEL: u8 = 4;
    pub const CHARGE: u8 = 5;
    pub const SPENT: u8 = 6;
    pub const END: u8 = 7;

    // CPU-cycle targets in the board's physical decode.
    pub const DRAM_TARGET: u16 = super::super::board::Target::Ram as u16;
}

/// Decoded target behind a 16-bit logical 65SC02 bus address under live `MAPCTL`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LynxMappedTarget {
    Dram,
    BootRom,
    MapCtl,
    Mikey,
    Suzy,
}

/// Side-effect-free 65SC02 CPU state snapshot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LynxCpuDebugView {
    pub model: LynxModel,
    pub registers: Registers,
    pub held: bool,
    pub in_flight_address: Option<u16>,
    pub sleeping: bool,
    pub irq_low: bool,
}

/// Side-effect-free `MAPCTL` and board bus-arbitration snapshot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LynxMapDebugView {
    pub mapctl_latch: u8,
    pub mapctl_readback: u8,
    pub map_written: bool,
    pub page_row: Option<u16>,
    pub next_fetch: u16,
    pub bus_until: u64,
    pub fields: u64,
}

/// Side-effect-free exact rational 48 kHz mixer snapshot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LynxMixerDebugView {
    pub index: u64,
    pub at: u64,
    pub phase_rem: u16,
    pub partial_area: [i64; 2],
    pub stems: [i8; 4],
    pub weights: [[u8; 4]; 2],
}

/// Side-effect-free cartridge bus (`74HC164`/`74HC4040`), NVRAM, and Microwire EEPROM snapshot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)] // Independent cartridge and EEPROM pin latches.
pub struct LynxCartDebugView {
    pub block: u8,
    pub offset: u16,
    pub strobe: bool,
    pub audin: bool,
    pub eeprom_kind: Eeprom,
    pub eeprom_phase: u8,
    pub eeprom_readonly: bool,
    pub eeprom_output_high: bool,
    pub eeprom_busy_polls: u8,
    pub eeprom_address: u16,
    pub rom_len: usize,
    pub nvram_len: usize,
    pub eeprom_len: usize,
    pub banks: [Bank; 4],
}

impl System<Lynx> {
    /// Physical DRAM range populated by the direct loader at power-on.
    #[must_use]
    pub fn lynx_bll_dram_range(&self) -> core::ops::Range<usize> {
        self.machine.sys.bus.bll_dram_range()
    }

    /// Side-effect-free 65SC02 CPU registers, hold/sleep status, and IRQ line snapshot.
    #[must_use]
    pub fn lynx_cpu_debug(&self) -> LynxCpuDebugView {
        let machine = &self.machine.sys;
        LynxCpuDebugView {
            model: machine.parameters.config.model,
            registers: machine.cpu.registers(),
            held: machine.cpu.was_held(),
            in_flight_address: machine.cpu.in_flight_address(),
            sleeping: machine.bus.mikey.sleeping(),
            irq_low: machine.bus.mikey.irq(),
        }
    }

    /// Grant tick of the currently in-flight 65SC02 bus cycle, if any, without side effects.
    #[must_use]
    pub fn lynx_in_flight_grant(&self) -> Option<u64> {
        self.machine.sys.cpu.in_flight_grant()
    }

    /// Side-effect-free view of the full 64 KiB physical DRAM (`$0000..=$FFFF`),
    /// bypassing `MAPCTL` overlays.
    #[must_use]
    pub fn lynx_dram(&self) -> &[u8] {
        self.machine.sys.bus.dram.bytes()
    }

    /// Read one physical DRAM byte (`$0000..=$FFFF`) without side effects.
    #[must_use]
    pub fn lynx_peek_dram(&self, address: u16) -> u8 {
        self.machine.sys.bus.dram.bytes()[usize::from(address)]
    }

    /// Copy physical DRAM bytes starting at `start` (wrapping at 16 bits) without side effects.
    pub fn lynx_peek_dram_slice(&self, start: u16, out: &mut [u8]) {
        let dram = self.machine.sys.bus.dram.bytes();
        let mut addr = start;
        for slot in out {
            *slot = dram[usize::from(addr)];
            addr = addr.wrapping_add(1);
        }
    }

    /// Resolve which hardware target `MAPCTL` currently maps at `address`.
    #[must_use]
    pub const fn lynx_decode_address(&self, address: u16) -> LynxMappedTarget {
        match self.machine.sys.bus.board.decode(address) {
            Target::Ram => LynxMappedTarget::Dram,
            Target::Rom => LynxMappedTarget::BootRom,
            Target::Map => LynxMappedTarget::MapCtl,
            Target::Mikey => LynxMappedTarget::Mikey,
            Target::Suzy => LynxMappedTarget::Suzy,
        }
    }

    /// Side-effect-free `MAPCTL` and bus-arbitration snapshot.
    #[must_use]
    pub const fn lynx_map_debug(&self) -> LynxMapDebugView {
        let bus = &self.machine.sys.bus;
        let map = bus.board.map;
        let readback = if bus.model.lynx_ii() {
            (map | 0x70) ^ 0x80
        } else {
            map
        };
        LynxMapDebugView {
            mapctl_latch: map,
            mapctl_readback: readback,
            map_written: bus.board.map_written,
            page_row: bus.board.row,
            next_fetch: bus.board.next_fetch,
            bus_until: bus.board.bus_until,
            fields: bus.board.fields,
        }
    }

    /// Side-effect-free Mikey register peek (`$FD00 + reg`) regardless of `MAPCTL`.
    /// Never pops `SERDAT`, never decrements the EEPROM busy counter, and never
    /// advances timer or prescaler phase.
    #[must_use]
    pub fn lynx_peek_mikey(&self, reg: u8) -> u8 {
        let bus = &self.machine.sys.bus;
        if matches!(reg, 0x20..=0x50) {
            bus.audio.read(reg)
        } else {
            bus.mikey.read(reg, true, bus.cart.audin_out())
        }
    }

    /// Side-effect-free Suzy register peek (`$FC00 + reg`) regardless of `MAPCTL`.
    /// Never latches `UNSAFE` and never advances the `74HC4040` cartridge ripple counter.
    #[must_use]
    pub fn lynx_peek_suzy(&self, reg: u8) -> u8 {
        let bus = &self.machine.sys.bus;
        if matches!(reg, 0xb2 | 0xb3) {
            bus.cart.peek(reg - 0xb2)
        } else {
            bus.suzy.peek(reg)
        }
    }

    /// Side-effect-free read of the 512-byte boot ROM image, when mounted.
    #[must_use]
    pub fn lynx_peek_boot_rom(&self) -> Option<&[u8; 512]> {
        self.machine.sys.bus.boot.as_ref().map(|boot| &boot.bytes)
    }

    /// Side-effect-free Mikey timers, prescaler, IRQs, GPIO, LCD, and UART snapshot.
    #[must_use]
    pub fn lynx_mikey_debug(&self) -> MikeyDebugView {
        self.machine.sys.bus.mikey.debug_view()
    }

    /// Side-effect-free Mikey LFSR audio channels and Lynx II stereo mixer snapshot.
    #[must_use]
    pub fn lynx_audio_debug(&self) -> AudioDebugView {
        self.machine.sys.bus.audio.debug_view()
    }

    /// Side-effect-free `ComLynx` UART snapshot (never pops `SERDAT`).
    #[must_use]
    pub fn lynx_uart_debug(&self) -> UartDebugView {
        self.machine.sys.bus.mikey.uart_debug_view()
    }

    /// Side-effect-free exact rational 48 kHz mixer state snapshot.
    #[must_use]
    pub const fn lynx_mixer_debug(&self) -> LynxMixerDebugView {
        let mixer = &self.machine.sys.bus.mixer;
        LynxMixerDebugView {
            index: mixer.index(),
            at: mixer.at(),
            phase_rem: mixer.phase_rem(),
            partial_area: mixer.partial_area(),
            stems: mixer.stems(),
            weights: mixer.weights(),
        }
    }

    /// Side-effect-free Suzy registers, math unit, sprite engine, and pen table snapshot.
    /// Never latches `UNSAFE`.
    #[must_use]
    pub fn lynx_suzy_debug(&self) -> SuzyDebugView {
        self.machine.sys.bus.suzy.debug_view()
    }

    /// Side-effect-free cartridge bus (`74HC164`/`74HC4040`) and EEPROM snapshot.
    #[must_use]
    pub fn lynx_cart_debug(&self) -> LynxCartDebugView {
        let cart = &self.machine.sys.bus.cart;
        let state = cart.state();
        LynxCartDebugView {
            block: state.counter.block,
            offset: state.counter.offset,
            strobe: state.counter.strobe,
            audin: state.counter.audin,
            eeprom_kind: cart.eeprom_kind(),
            eeprom_phase: state.eeprom.phase as u8,
            eeprom_readonly: state.eeprom.readonly,
            eeprom_output_high: state.eeprom.output_high,
            eeprom_busy_polls: state.eeprom.busy_polls,
            eeprom_address: state.eeprom.address,
            rom_len: cart.payload().len(),
            nvram_len: cart.nvram_len(),
            eeprom_len: cart.eeprom_bytes().map_or(0, <[u8]>::len),
            banks: cart.banks(),
        }
    }

    /// Side-effect-free read-only slice of the cartridge ROM payload bytes.
    #[must_use]
    pub fn lynx_cart_rom_bytes(&self) -> &[u8] {
        self.machine.sys.bus.cart.payload()
    }

    /// BLL load address and immutable program bytes, before guest DRAM writes.
    #[must_use]
    pub fn lynx_bll_program(&self) -> Option<(u16, &[u8])> {
        let program = self.machine.sys.bus.bll.as_ref()?;
        Some((program.load_addr, &program.payload))
    }

    /// Byte offsets into [`Self::lynx_cart_rom_bytes`] for each cartridge bank
    /// (`Bank0`, `Bank0A`, `Bank1`, `Bank1A`).
    #[must_use]
    pub const fn lynx_cart_rom_offsets(&self) -> [usize; 4] {
        self.machine.sys.bus.cart.rom_offsets()
    }

    /// Side-effect-free read of cartridge ROM or bank RAM by bank (`0..4`),
    /// page (`0..bank.blocks`), and byte offset within that page.
    ///
    /// Never advances the `74HC4040` ripple counter or clocks EEPROM pins.
    /// Returns the number of bytes copied into `out`, or `None` when the bank
    /// is unused or coordinates are out of range.
    #[must_use]
    pub fn lynx_peek_cart_page(
        &self,
        bank: u8,
        page: u16,
        offset: u16,
        out: &mut [u8],
    ) -> Option<usize> {
        self.machine
            .sys
            .bus
            .cart
            .peek_bank_page(usize::from(bank), page, offset, out)
    }

    /// Side-effect-free read-only slice of cartridge bank RAM / persistent NVRAM (`bank` in `0..4`).
    #[must_use]
    pub fn lynx_cart_bank_ram_bytes(&self, bank: usize) -> Option<&[u8]> {
        self.machine.sys.bus.cart.bank_ram_bytes(bank)
    }

    /// Side-effect-free peek of cartridge port `0` (`RCART0`) or `1` (`RCART1`).
    /// Never advances the `74HC4040` ripple counter or clocks EEPROM pins.
    #[must_use]
    pub fn lynx_peek_cart_port(&self, port: u8) -> u8 {
        if port <= 1 {
            self.machine.sys.bus.cart.peek(port)
        } else {
            0xff
        }
    }
}

#[cfg(test)]
mod tests {
    use alloc::{vec, vec::Vec};
    use core::num::NonZeroU64;

    use top_cart::lynx::{Eeprom, EepromChip, EepromOrg, ResolveOptions, resolve};
    use top_suzy::CartAccess;

    use super::*;
    use crate::lynx::{LynxBoot, LynxConfig, LynxModel, tests::positional};

    fn eeprom_system() -> System<Lynx> {
        let mut rom = [0xea; 512];
        rom[..3].copy_from_slice(&[0x4c, 0x00, 0xfe]);
        rom[0x1fc..0x1fe].copy_from_slice(&0xfe00_u16.to_le_bytes());
        let mut cart_bytes = vec![0u8; 65_536];
        for (i, byte) in cart_bytes.iter_mut().enumerate() {
            *byte = u8::try_from((i * 37 + 11) & 0xff).unwrap();
        }
        let options = ResolveOptions {
            eeprom: Some(Eeprom::Microwire(EepromChip::C46, EepromOrg::X16)),
            ..ResolveOptions::default()
        };
        let resolved = resolve(&cart_bytes, options).unwrap();
        System::lynx_power_on_resolved(
            LynxConfig {
                model: LynxModel::LynxII,
                seed: 0x414,
                bll_direct_load: true,
            },
            LynxBoot::synthetic(rom),
            &resolved,
            NonZeroU64::MIN,
        )
        .unwrap()
    }

    fn clock_eeprom_bits(system: &mut System<Lynx>, pattern: u32, count: u32) {
        let bus = &mut system.machine.sys.bus;
        // Reset ripple counter via SYSCTL1 strobe and release it.
        bus.mikey.write(0x87, 0x03, false);
        bus.cart.pins(bus.mikey.cart_pins());
        bus.mikey.write(0x87, 0x02, false);
        bus.cart.pins(bus.mikey.cart_pins());
        // Raise CS (offset bit 7 = 0x80) by 128 RCART0 reads.
        for _ in 0..128 {
            let _ = bus.cart.access(0, CartAccess::Read);
        }
        for bit in (0..count).rev() {
            let iodat = if pattern & (1 << bit) != 0 { 0x10 } else { 0 };
            bus.mikey.write(0x8b, iodat, false);
            bus.cart.pins(bus.mikey.cart_pins());
            // Four RCART0 reads produce one full CLK low->high->low cycle on bit 1.
            for _ in 0..4 {
                let _ = bus.cart.access(0, CartAccess::Read);
            }
        }
    }

    #[test]
    #[allow(clippy::too_many_lines)] // Covers all five side-effect-sensitive registers in one state.
    fn lynx_debug_peek_side_effect_free() {
        let mut system = eeprom_system();

        // 1. Arm Timer 0 (1 us, count = 77) and advance prescaler phase.
        {
            let bus = &mut system.machine.sys.bus;
            bus.mikey.write(0x00, 158, false);
            bus.mikey.write(0x02, 77, false);
            bus.mikey.write(0x01, 0x18, false);
            // 2. Populate UART RX queue with 0x5A via turbo local loopback.
            bus.mikey.write(0x9c, 0x10, false);
            bus.mikey.write(0x8c, 0x04, false); // TXOPEN
            bus.mikey.write(0x8d, 0x5a, false);
            for _ in 0..256 {
                let wire = bus.mikey.tx_pin_drive();
                let edges = bus.mikey.tick_timers();
                bus.mikey.tick_uart(wire, edges.timer4);
            }
            // 3. Drive EEPROM EWEN + WRITE cell 0 so busy_polls == 100 and counter offset != 0.
            bus.mikey.write(0x8a, 0x10, false); // IODIR.4 = output
        }
        clock_eeprom_bits(&mut system, 0b100_110000, 9);
        clock_eeprom_bits(&mut system, 0b1_0100_0000_1010_0101_0011_1100, 25);
        {
            let bus = &mut system.machine.sys.bus;
            // Release CS so EEPROM enters busy state, then switch IODIR.4 to input (poll mode).
            bus.mikey.write(0x87, 0x03, false);
            bus.cart.pins(bus.mikey.cart_pins());
            bus.mikey.write(0x87, 0x02, false);
            bus.cart.pins(bus.mikey.cart_pins());
            // Advance 74HC4040 ripple counter to a non-zero offset (5).
            for _ in 0..5 {
                let _ = bus.cart.access(0, CartAccess::Read);
            }
            bus.mikey.write(0x8a, 0x00, false); // IODIR.4 = input
            bus.cart.pins(bus.mikey.cart_pins());
            // 4. Trigger Suzy multiply (44 ticks), then clear UNSAFE via SPRSYS write so
            //    any non-peek read of $FC00..=$FC83 would immediately re-latch UNSAFE.
            bus.suzy.write(0x52, 7, |_, _| 0xff);
            bus.suzy.write(0x53, 0, |_, _| 0xff);
            bus.suzy.write(0x54, 6, |_, _| 0xff);
            bus.suzy.write(0x55, 0, |_, _| 0xff);
            bus.suzy.write(0x92, 0x04, |_, _| 0xff); // Clear UNSAFE while math is still busy.
        }

        // Verify preconditions before any peek.
        let before_bytes: Vec<u8> = positional(&system);
        let cart_before = system.lynx_cart_debug();
        let uart_before = system.lynx_uart_debug();
        let mikey_before = system.lynx_mikey_debug();
        let suzy_before = system.lynx_suzy_debug();
        assert_eq!(cart_before.offset, 5);
        assert_eq!(cart_before.eeprom_busy_polls, 100);
        assert_eq!(uart_before.rx_len, 1);
        assert_eq!(uart_before.rx_head_data, 0x5a);
        assert!(suzy_before.math_remaining > 0);
        assert!(!suzy_before.unsafe_access);

        // Perform repeated peeks across every side-effect-sensitive register and view.
        for _ in 0..16 {
            let rcart0 = system.lynx_peek(0xfcb2);
            assert_eq!(rcart0, system.lynx_peek_suzy(0xb2));
            assert_eq!(rcart0, system.lynx_peek_cart_port(0));
            let _ = system.lynx_peek(0xfcb3);
            assert_eq!(system.lynx_peek(0xfd8d), 0x5a); // SERDAT
            assert_eq!(system.lynx_peek_mikey(0x8d), 0x5a);
            let _ = system.lynx_peek(0xfd02); // TIM0CNT
            let _ = system.lynx_peek_mikey(0x02);
            let iodat = system.lynx_peek(0xfd8b); // IODAT (EEPROM busy DO = 0)
            assert_eq!(iodat & 0x10, 0);
            assert_eq!(system.lynx_peek_mikey(0x8b), iodat);
            let sprsys = system.lynx_peek(0xfc92); // SPRSYS
            assert_eq!(sprsys & 0x04, 0); // UNSAFE still clear
            assert_ne!(sprsys & 0x80, 0); // Math still busy
            let _ = system.lynx_peek(0xfc52); // Suzy math register while busy
            let _ = system.lynx_peek_suzy(0x60);
            let _ = system.lynx_peek(0xfff9);
            let _ = system.lynx_cpu_debug();
            let _ = system.lynx_map_debug();
            let _ = system.lynx_mikey_debug();
            let _ = system.lynx_audio_debug();
            let _ = system.lynx_uart_debug();
            let _ = system.lynx_mixer_debug();
            let _ = system.lynx_suzy_debug();
            let _ = system.lynx_cart_debug();
            assert_eq!(system.lynx_dram().len(), 65_536);
            assert_eq!(system.lynx_cart_rom_bytes().len(), 65_536);
            assert_eq!(system.lynx_eeprom_bytes().unwrap().len(), 128);
        }

        // Assert ZERO mutation to every hardware counter, queue, phase, and latch.
        let cart_after = system.lynx_cart_debug();
        let uart_after = system.lynx_uart_debug();
        let mikey_after = system.lynx_mikey_debug();
        let suzy_after = system.lynx_suzy_debug();
        assert_eq!(cart_after.offset, cart_before.offset);
        assert_eq!(cart_after.eeprom_busy_polls, cart_before.eeprom_busy_polls);
        assert_eq!(uart_after.rx_len, uart_before.rx_len);
        assert_eq!(uart_after.rx_head_data, uart_before.rx_head_data);
        assert_eq!(mikey_after.prescaler_phase, mikey_before.prescaler_phase);
        assert_eq!(mikey_after.timers[0].count, mikey_before.timers[0].count);
        assert_eq!(mikey_after.irq_pending, mikey_before.irq_pending);
        assert!(!suzy_after.unsafe_access);
        assert_eq!(suzy_after.math_remaining, suzy_before.math_remaining);
        assert_eq!(positional(&system), before_bytes);
    }
}
