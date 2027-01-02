// SPDX-License-Identifier: MPL-2.0
//! Direct port for the demand interpreter. Every callback is one admitted
//! word or a zero-wait SDRAM operation. A long can span two different maps.
use super::{Comm, CycleReq, MemBlock, SDRAM_BASE, Sh2Pair, Size, master, sdram_data};
use crate::profile::{Hooks, Stage};
use crate::x32::cooperative::{Board, Host, Probes};
use crate::x32::map::CartridgeSlot;
use top_sh7604::{Admission, Direct, FetchLine, PlayPort, PlayState, Ram, Rom, isa::Operand};

struct Port<'a, 'b, H, P, M> {
    probes: &'a mut P,
    board: &'a mut Board<'b, H, M>,
    sdram: &'a mut MemBlock,
    comm: &'a mut Comm,
    rom: [Rom<'a>; 1],
    chip: usize,
    fast_cartridge_rom: bool,
}
/// The boot ROM of one CPU, as a stretch reads it: what [`Port::admit`] and
/// [`Port::external_fill_tail`] charge for the same words.
fn boot_rom(bytes: &[u8]) -> [Rom<'_>; 1] {
    [Rom {
        base: 0,
        bytes,
        word: 1,
        fill: 8 + 12,
    }]
}
/// Clocks that one SH may run ahead of the other. See the rules of the
/// schedule in [`crate::x32::cooperative`].
pub(in crate::x32) const PEER: u16 = 200;
const CARTRIDGE: core::ops::RangeInclusive<u32> = 0x0200_0000..=0x03ff_ffff;

fn request(chip: usize, op: Operand, at: u64) -> CycleReq {
    CycleReq {
        addr: op.address,
        size: op.size,
        kind: op.kind,
        data: op.data,
        master: master(chip),
        request: top_time::Time::md(at),
        ..CycleReq::default()
    }
}
impl<H: Host, P: Probes, M: Hooks> PlayPort for Port<'_, '_, H, P, M> {
    const STRETCH: u16 = PEER;
    const OBSERVED: bool = P::ENABLED;
    const DATA: bool = P::DATA;
    const SH2_TRACE: bool = P::SH2_TRACE;
    fn sh2_trace(&mut self, master: u8, build: impl FnOnce() -> top_bus::observe::Sh2TraceEvent) {
        self.probes.sh2_trace(master, build);
    }
    const PRO_CART: bool = matches!(H::CARTRIDGE_SLOT, CartridgeSlot::Pro);
    fn instruction(&mut self, pc: u32, at: u64) {
        if P::ENABLED {
            self.probes.probe(&top_bus::ProbeEvent::Insn {
                master: master(self.chip),
                pc,
                at,
            });
        }
    }
    fn retired(&mut self, at: u64) {
        // ADR-0013 §3: the event stays at the commit tick. Only the
        // exclusive cut moves to the successor, with no pending resume key.
        if P::ENABLED {
            self.probes.probe_committed(
                &top_bus::ProbeEvent::InsnEnd {
                    master: master(self.chip),
                    at,
                },
                at,
            );
        }
    }
    fn retain_interrupt(&mut self, accepted: Option<u64>) {
        self.probes.retain_interrupt(master(self.chip), accepted);
    }
    fn accepted(&mut self, at: u64) {
        if P::ENABLED {
            self.probes.probe(&top_bus::ProbeEvent::Accept {
                master: master(self.chip),
                kind: top_bus::InputKind::Interrupt,
                at,
            });
        }
    }
    fn handler_entry(&mut self, pc: u32, at: u64) {
        if P::ENABLED {
            // The vector read committed at this edge. Replay includes it
            // and the issue charge, but leaves the handler fetch pending.
            self.probes.probe_committed(
                &top_bus::ProbeEvent::HandlerEntry {
                    master: master(self.chip),
                    pc,
                    at,
                },
                at,
            );
        }
    }
    fn accessed(&mut self, op: Operand, data: u32, at: u64) {
        if P::ENABLED && P::DATA {
            self.probes.probe(&top_bus::ProbeEvent::After {
                master: master(self.chip),
                addr: op.address,
                size: op.size,
                pc: None,
                data,
                kind: op.kind,
                at,
            });
        }
    }
    #[inline]
    fn interrupt(&mut self, at: u64) -> u8 {
        self.board.clock(at);
        self.board.map.irq.level(self.chip)
    }
    #[inline]
    fn quiet_until(&self) -> u64 {
        self.board.quiet_until()
    }
    fn direct(&mut self) -> Direct<'_> {
        Direct {
            ram: Some(Ram {
                base: SDRAM_BASE,
                block: self.sdram,
                fill: 12,
            }),
            rom: &self.rom,
        }
    }
    fn acknowledge_reset(&mut self) {
        self.board.map.irq.acknowledge_reset(self.chip);
    }
    fn requests(&self) -> [bool; 2] {
        self.board.dreq(self.chip)
    }
    fn release_pwm(&mut self) {
        self.board.dev.dreq1[self.chip] = false;
    }
    fn admit(&mut self, op: Operand, at: u64, entered: bool, retry: bool, dma: bool) -> Admission {
        let write = op.kind.is_write();
        match op.address {
            0..=0x3fff if !write => Admission::Word(1),
            0x4000..=0x41ff => Admission::Word(1),
            0x4200..=0x43ff => {
                if !entered {
                    return Admission::PaletteEntry;
                }
                if !retry && !self.board.map.irq.fm {
                    return Admission::Denied;
                }
                if self
                    .board
                    .video
                    .earliest(&request(self.chip, op, at), true, true, at)
                    > at
                {
                    Admission::RetryBoth
                } else {
                    Admission::Word(4)
                }
            }
            0x0200_0000..=0x03ff_ffff if !write => {
                if H::CARTRIDGE_SLOT == CartridgeSlot::Empty {
                    Admission::Denied
                } else if self.board.map.rv {
                    if H::CARTRIDGE_SLOT == CartridgeSlot::Pro {
                        Admission::InvalidCartridge
                    } else {
                        Admission::RetryMd
                    }
                } else {
                    Admission::Word(if !dma && self.fast_cartridge_rom {
                        0
                    } else {
                        6
                    })
                }
            }
            0x0400_0000..=0x05ff_ffff => {
                self.board.debit(at);
                self.board.clock(at);
                if !self.board.map.irq.fm
                    || self.board.video.page_engaged()
                    || write
                        && op.address & 0x2_0000 == 0
                        && op.size == Size::Byte
                        && op.data.to_le_bytes()[0] == 0
                {
                    Admission::Denied
                } else {
                    Admission::Word(if write { 4 } else { 5 })
                }
            }
            _ => Admission::Denied,
        }
    }
    fn shared(&self, address: u32) -> bool {
        // Interrupt and DREQ registers, COMM, PWM, VDP registers and palette.
        (0x4000..=0x43ff).contains(&address)
    }
    fn external_fill_tail(&self, address: u32) -> u8 {
        if self.fast_cartridge_rom && CARTRIDGE.contains(&address) {
            0
        } else {
            12
        }
    }
    fn free_line(&self, base: u32) -> Option<[u32; 4]> {
        // HACK-0027 waives both the word charge and the fill tail. RV makes
        // every word wait, so it keeps the word path.
        if !self.fast_cartridge_rom || !CARTRIDGE.contains(&base) || self.board.map.rv {
            return None;
        }
        let line = self.board.host.cart_line(base & 0x3f_ffff)?;
        Some(core::array::from_fn(|i| {
            u32::from_be_bytes(core::array::from_fn(|j| line[4 * i + j]))
        }))
    }
    fn effect(&mut self, op: Operand, at: u64, dma: bool) -> u32 {
        #[cfg(test)]
        if op.kind.is_write() && (0x4020..=0x402f).contains(&op.address) {
            crate::x32cd::differential::record("comm", at, op.address, op.data);
        }
        let mut q = request(self.chip + if dma { 2 } else { 0 }, op, at);
        match op.address {
            0..=0x3fff => {
                let i = op.address as usize;
                self.rom[0]
                    .bytes
                    .get(i..i + op.size as usize)
                    .map_or(0, |data| {
                        data.iter().fold(0, |v, b| (v << 8) | u32::from(*b))
                    })
            }
            0x0200_0000..=0x03ff_ffff => {
                if H::CARTRIDGE_SLOT == CartridgeSlot::Empty {
                    0
                } else {
                    self.board.host.cart(&q, op.address & 0x3f_ffff, at)
                }
            }
            0x4020..=0x402f => self.comm.access(&q, (op.address & 15) as usize),
            _ => {
                if op.address >= 0x0400_0000 {
                    q.addr &= 0x0403_ffff;
                }
                self.board.access(&q, at)
            }
        }
    }
    fn sdram(&mut self, op: Operand, at: u64, dma: bool) -> u32 {
        #[cfg(not(test))]
        let _ = (at, dma);
        let value = sdram_data(
            self.sdram,
            request(self.chip, op, 0),
            (op.address - SDRAM_BASE) as usize,
        );
        #[cfg(test)]
        if dma && op.kind.is_write() {
            crate::x32cd::differential::store(self.chip, at, op);
        }
        value
    }
    fn capture(&self, base: u32) -> [u32; 4] {
        let i = (base - SDRAM_BASE) as usize;
        let line = &self.sdram.bytes()[i..i + 16];
        core::array::from_fn(|j| u32::from_be_bytes(line[4 * j..4 * j + 4].try_into().unwrap()))
    }
}

impl Sh2Pair {
    /// The fetch lines of both CPUs at the start of a series of turns.
    pub(in crate::x32) fn play_lines(&self) -> [FetchLine; super::CHIP] {
        core::array::from_fn(|chip| self.cpu[chip].play_line())
    }
    pub(in crate::x32) fn direct_end(&mut self, at: u64) {
        self.edge = at;
    }
    #[allow(clippy::too_many_arguments)] // The per-turn state, hint and window are independent.
    #[inline(never)]
    pub(in crate::x32) fn direct_turn<H: Host, P: Hooks>(
        &mut self,
        chip: usize,
        state: &mut PlayState,
        line: &mut FetchLine,
        start: u64,
        end: u64,
        board: &mut Board<'_, H, P>,
        probes: &mut impl Probes,
    ) -> u64 {
        let released = board.map.released;
        let hooks = board.hooks;
        debug_assert_eq!(H::CARTRIDGE_SLOT, self.cartridge_slot);
        let fast_cartridge_rom =
            self.fast_cartridge_rom && H::CARTRIDGE_SLOT == CartridgeSlot::Inserted;
        let mut port = Port {
            probes,
            board,
            sdram: &mut self.sdram,
            comm: &mut self.comm,
            rom: boot_rom(&self.boot[chip]),
            chip,
            fast_cartridge_rom,
        };
        let bucket = if P::SPLIT_SH {
            [Stage::ShMaster, Stage::ShSlave][chip]
        } else {
            Stage::XChip
        };
        let _kernel = hooks.scope(bucket);
        self.cpu[chip].play_turn(state, &mut port, line, start, end, released)
    }
}

impl super::PairState {
    pub(in crate::x32) fn validate_direct(
        &self,
        turns: &crate::x32::turn::Turns,
    ) -> Result<(), top_state::StateError> {
        use top_state::StateError;
        for (chip, cpu) in self.cpu.iter().enumerate() {
            self.validate_cpu(chip)?;
            if !turns.cpu[chip].matches_cpu(cpu, self.edge)
                || cpu.pending_transfers().iter().any(Option::is_some)
                || [chip, chip + 2]
                    .into_iter()
                    .any(|slot| self.records[slot].phase() != top_bus::RecordPhase::Idle)
            {
                return Err(StateError::InvalidScalar);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::x32::{cooperative::Devices, map::Map, pwm::Pwm, video::Video};
    use alloc::boxed::Box;
    use top_bus::ProbeEvent;
    use top_time::SH2_TICKS;

    struct Cartridge<const PRESENT: bool>;
    impl<const PRESENT: bool> Host for Cartridge<PRESENT> {
        const CARTRIDGE_SLOT: CartridgeSlot = if PRESENT {
            CartridgeSlot::Inserted
        } else {
            CartridgeSlot::Empty
        };

        fn cart(&mut self, _: &CycleReq, _: u32, _: u64) -> u32 {
            assert!(PRESENT, "vacant slot must not sample a cartridge");
            0
        }

        fn pwm_config(&mut self, _: u64, _: u16, _: [i16; 2], _: Option<u64>) {}
        fn pwm_sample(&mut self, _: u64, _: u16, _: [i16; 2]) {}
    }

    #[derive(Default)]
    struct LoopTrace(alloc::vec::Vec<u64>);
    impl Probes for LoopTrace {
        const ENABLED: bool = true;
        fn probe(&mut self, event: &ProbeEvent) {
            self.0.extend(match *event {
                ProbeEvent::Insn { pc, at, .. } => (pc == 0x2600_0008).then_some(at),
                _ => None,
            });
        }
    }

    fn loop_clocks(address: u32, fast_cartridge_rom: bool) -> u64 {
        let mut pair = Sh2Pair::new(false, CartridgeSlot::Inserted);
        pair.fast_cartridge_rom = fast_cartridge_rom;
        pair.cold_boot([Box::new([0x26, 0, 0, 0, 6, 3, 0xff, 0xfc]), Box::new([])]);
        let mut program = alloc::vec::Vec::new();
        for word in [
            0xd103_u16, // MOV.L data,R1
            0xd204,     // MOV.L ccr,R2
            0xe001,     // MOV #1,R0
            0x2200,     // MOV.B R0,@R2 (enable the cache)
            0x6011,     // loop: MOV.W @R1,R0
            0x7110,     // ADD #16,R1 (new line each time)
            0xaffc,     // BRA loop
            0x0009,     // NOP
        ] {
            program.extend(word.to_be_bytes());
        }
        program.extend(address.to_be_bytes());
        program.extend(0xffff_fe92_u32.to_be_bytes());
        assert!(pair.sdram.write(0, &program));
        let mut map = Map::POWER;
        map.released = true;
        let mut pwm = Pwm::POWER;
        let mut board = Board {
            hooks: (),
            host: &mut Cartridge::<true>,
            map: &mut map,
            video: &mut Video::new(false),
            pwm: &mut pwm,
            dev: &mut Devices::default(),
        };
        let mut state = PlayState::default();
        let mut line = pair.cpu[0].play_line();
        let mut trace = LoopTrace::default();
        let mut at = 0;
        let end = 300 * u64::from(SH2_TICKS);
        while at < end && trace.0.len() < 3 {
            at = pair.direct_turn(0, &mut state, &mut line, at, end, &mut board, &mut trace);
        }
        let clocks = (trace.0[1] - trace.0[0]) / u64::from(SH2_TICKS);
        assert_eq!(trace.0[2] - trace.0[1], clocks * u64::from(SH2_TICKS));
        clocks
    }

    #[test]
    fn fast_cartridge_rom_only_waives_cpu_rom_words_and_fill_tails() {
        for (address, normal, fast) in [
            (0x2200_1000, 10, 4),  // Through cartridge, one word.
            (0x0200_1000, 64, 4),  // Cached cartridge, eight words and a fill tail.
            (0x2600_1000, 4, 4),   // Through SDRAM.
            (0x0600_1000, 16, 16), // Cached SDRAM.
            (0x0000_1000, 24, 24), // Cached boot ROM.
        ] {
            assert_eq!(loop_clocks(address, false), normal, "{address:08x}");
            assert_eq!(loop_clocks(address, true), fast, "{address:08x}");
        }
    }

    #[test]
    fn fast_cartridge_rom_preserves_dma_charges_and_rv_admission() {
        let mut map = Map::POWER;
        let mut pair = Sh2Pair::new(false, CartridgeSlot::Inserted);
        let mut pwm = Pwm::POWER;
        let mut board = Board {
            hooks: (),
            host: &mut Cartridge::<true>,
            map: &mut map,
            video: &mut Video::new(false),
            pwm: &mut pwm,
            dev: &mut Devices::default(),
        };
        let mut port = Port {
            probes: &mut (),
            board: &mut board,
            sdram: &mut pair.sdram,
            comm: &mut pair.comm,
            rom: boot_rom(&[]),
            chip: 0,
            fast_cartridge_rom: true,
        };
        let rom = Operand {
            address: 0x0200_0000,
            size: Size::Word,
            kind: top_bus::CycleKind::Read,
            data: 0,
        };
        assert!(matches!(
            port.admit(rom, 0, false, false, true),
            Admission::Word(6)
        ));
        port.board.map.rv = true;
        for dma in [false, true] {
            assert!(matches!(
                port.admit(rom, 0, false, false, dma),
                Admission::RetryMd
            ));
        }
    }

    #[test]
    fn empty_slot_denies_direct_sh_rom_without_waiting_for_rv() {
        let mut pair = Sh2Pair::new(false, CartridgeSlot::Empty);
        let mut map = Map::POWER;
        let mut pwm = Pwm::POWER;
        let mut board = Board {
            hooks: (),
            host: &mut Cartridge::<false>,
            map: &mut map,
            video: &mut Video::new(false),
            pwm: &mut pwm,
            dev: &mut Devices::default(),
        };
        let mut port = Port {
            probes: &mut (),
            board: &mut board,
            sdram: &mut pair.sdram,
            comm: &mut pair.comm,
            rom: boot_rom(&[]),
            chip: 0,
            fast_cartridge_rom: false,
        };
        let control = Operand {
            address: 0x4000,
            size: Size::Word,
            kind: top_bus::CycleKind::Read,
            data: 0,
        };
        for aden in [false, true] {
            port.board.map.aden = aden;
            assert_eq!(
                port.effect(control, 0, false),
                0x100 | (u32::from(aden) << 9)
            );
            for rv in [false, true] {
                port.board.map.rv = rv;
                let rom = Operand {
                    address: 0x0200_0000,
                    ..control
                };
                for dma in [false, true] {
                    assert!(matches!(
                        port.admit(rom, 0, false, false, dma),
                        Admission::Denied
                    ));
                    assert_eq!(port.effect(rom, 0, dma), 0);
                }
            }
        }
    }
}
