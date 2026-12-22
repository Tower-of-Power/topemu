// SPDX-License-Identifier: MPL-2.0
//! Passive Atari 5200 guest diagnostics (#558).
//!
//! ## Observations
//!
//! - **Display list.** Consecutive list bytes at offsets $3FF then $000 of
//!   the same 1 KiB page report a wrap. A DLIST write or a completed JMP/JVB
//!   operand clears the comparison. The first jump operand may itself wrap.
//! - **Screen data.** Consecutive memory-scan reads (name or bitmap) at
//!   offsets $FFF then $000 of the same 4 KiB page report a wrap. An LMS
//!   high-byte fetch clears the comparison. Glyph reads are not scan reads.
//! - **Base alignment.** A PMBASE write sets a bit discarded at the current
//!   DMACTL resolution ($07 single-line, $03 double-line), or a CHBASE
//!   write sets bit 0 (always ignored) or bit 1 in the observed mode 2–5.
//!
//! ## Faults
//!
//! - **DLI / VBI.** An asserted DLI edge while a DLI frame is still on the
//!   CPU stack, or a VBI handler still on the stack at the first event
//!   in the next field, which begins at (248,0). An RTI restoring that frame's S ends the handler, including
//!   when other interrupts are nested. RTS does not end an interrupt.
//! - **Vectors.** During hardware interrupt service, an executed JMP
//!   indirect through a BIOS vector at $0200–$021B reads a byte that has
//!   never been written. This checks the actual dispatch, including deferred
//!   VBI and individual IRQ sources. Enable at cold start to prove absence.
//! - **IRQ storm.** The same enabled POKEY IRQ bit is still pending on
//!   three consecutive IRQ entries. Remove a bit from the streak when
//!   sampled clear at a CPU transfer or when disabled by IRQEN. An IRQ
//!   confirmed only after observation started requires an observed IRQEN.
//! - **Pots.** Non-BIOS code writes POTGO and then reads a POT data register
//!   while that channel's ALLPOT bit still says it is tracking. A BIOS
//!   POTGO relinquishes ownership. Dummy reads and BIOS reads are excluded.
//! - **RAM.** The first purposeful SALLY read of $0000–$3FFF before any
//!   CPU write to that byte. Excludes dummy, stack and vector cycles and
//!   the BIOS vector dispatch above. Enable at cold start to prove absence.
//! - **Stack.** The 257th outstanding real push since reset or TXS, counting
//!   pulls against pushes. This overwrites a live stack byte. Crossing
//!   $0100 with a guest-selected starting S does not trigger on its own.
//! - **JAM.** An actual opcode transfer decodes to JAM on SALLY.
//! - **Hotspot.** An indexed absolute STA whose operand starts outside the
//!   mapper's write hotspots writes at a hotspot and changes the bank (the
//!   instruction's preliminary read at the same address may switch first).
//!   Also report a dummy write that itself changes the bank. Direct stores
//!   and explicitly indexed hotspot tables can deliberately select banks.
//!
//! Hardware contracts: ANTIC's list, memory-scan and base decoding
//! (top-antic/src/lib.rs, quirks 2, 4 and 5), BIOS vectors and POT service
//! (firmware/a5200-open/README.md, rules 9–13), POKEY IRQST, IRQEN and ALLPOT
//! (top-pokey/src/lib.rs), cartridge hotspots (top-cart/src/a5200/mod.rs,
//! quirks 2–3). The IRQ threshold and hotspot intent filter are debugger rules.

use alloc::{boxed::Box, vec::Vec};

use top_core::{
    CycleKind, ProbeEvent,
    a5200::debug_bus::{AccessRole, Chip, Context, Detail, Event, Interrupt, Owner, Position},
};
use top_host_api::{
    GuestFaultsView,
    guest::{
        GuestAccess, GuestCpu, GuestDetail, GuestDiagnostic, GuestDiagnosticKind as Kind,
        GuestLatch,
    },
};
use top_probe::mos6502;

#[derive(Clone, Copy)]
struct Handler {
    source: Interrupt,
    pc: u16,
    frame: u64,
    stack: u16,
}

#[derive(Clone)]
pub(super) struct Capture {
    written: Option<Box<[u64; 256]>>,
    hotspots: Vec<(u16, u16)>,
    latch: GuestLatch,
    found: Vec<GuestDiagnostic>,
    handlers: Vec<Handler>,
    irq_enable: Option<u8>,
    irq_streak: [u8; 8],
    guest_potgo: bool,
    depth: u16,
    pc: Option<u16>,
    opcode: Option<u8>,
    operand: [u8; 2],
    operands: usize,
    switched: Option<(u16, u64)>,
    cpu_effect: bool,
    list: Option<u16>,
    screen: Option<u16>,
    mode: Option<u8>,
    single_line: bool,
}

impl Capture {
    pub(super) fn new(cold: bool, hotspots: Vec<(u16, u16)>, single_line: bool) -> Self {
        Self {
            written: cold.then(|| Box::new([0; 256])),
            hotspots,
            latch: GuestLatch::default(),
            found: Vec::new(),
            handlers: Vec::new(),
            irq_enable: cold.then_some(0),
            irq_streak: [0; 8],
            guest_potgo: false,
            depth: 0,
            pc: None,
            opcode: None,
            operand: [0; 2],
            operands: 0,
            switched: None,
            cpu_effect: false,
            list: None,
            screen: None,
            mode: None,
            single_line,
        }
    }

    pub(super) fn clear(&mut self) {
        self.found.clear();
        self.latch = GuestLatch::default();
    }

    pub(super) fn invalidate(&mut self) {
        *self = Self::new(false, core::mem::take(&mut self.hotspots), self.single_line);
    }

    pub(super) fn forget_ram(&mut self) {
        self.written = None;
    }

    pub(super) fn view(&self) -> GuestFaultsView {
        GuestFaultsView {
            ram_armed: self.written.is_some(),
            found: self.found.clone(),
        }
    }

    fn fire(&mut self, kind: Kind, access: GuestAccess, address: u16, value: u8, event: Event) {
        if self.latch.fire(kind) {
            self.found.push(GuestDiagnostic {
                kind,
                cpu: GuestCpu::Sally,
                access,
                address: u32::from(address),
                at: event.at.edge,
                cause: None,
                detail: GuestDetail::A5200 {
                    pc: match kind {
                        Kind::A5200ListWrap | Kind::A5200ScreenWrap => None,
                        Kind::A5200DliOverlap | Kind::A5200VbiOverrun => Some(address),
                        _ => self.pc,
                    },
                    value,
                    frame: event.position.frame,
                    line: event.position.scanline,
                    slot: event.position.cycle,
                },
            });
        }
    }

    pub(super) fn event(&mut self, event: Event) {
        if let Some(handler) = self
            .handlers
            .iter()
            .rev()
            .find(|handler| {
                handler.source == Interrupt::Vbi && handler.frame != event.position.frame
            })
            .copied()
        {
            self.fire(
                Kind::A5200VbiOverrun,
                GuestAccess::Exception,
                handler.pc,
                0,
                event,
            );
        }
        match event.detail {
            Detail::Read {
                owner,
                address,
                value,
            } => {
                self.cpu_effect = owner == Owner::Cpu;
                self.dma(event, owner, address, value);
            }
            Detail::Write {
                address,
                register,
                value,
            } => {
                self.cpu_effect = true;
                if address < 0x4000
                    && let Some(written) = &mut self.written
                {
                    written[usize::from(address / 64)] |= 1 << (address % 64);
                }
                match register {
                    Some((Chip::Antic, reg)) => self.antic_write(event, reg, address, value),
                    Some((Chip::Pokey, 0x0b)) => {
                        self.guest_potgo = self.pc.is_some_and(|pc| pc < 0xf000);
                    }
                    Some((Chip::Pokey, 0x0e)) => {
                        self.irq_enable = Some(value);
                        self.sample_irq(value);
                    }
                    _ => {}
                }
            }
            Detail::NmiEdge {
                source: Interrupt::Dli,
                ..
            } => {
                if let Some(handler) = self
                    .handlers
                    .iter()
                    .rev()
                    .find(|h| h.source == Interrupt::Dli)
                {
                    self.fire(
                        Kind::A5200DliOverlap,
                        GuestAccess::Exception,
                        handler.pc,
                        0,
                        event,
                    );
                }
            }
            Detail::Bank { address, .. } if self.cpu_effect => {
                self.switched = Some((address, event.at.edge));
            }
            Detail::Reset => {
                self.handlers.clear();
                self.pc = None;
                self.opcode = None;
                self.depth = 0;
                // The console reset reaches SALLY and ANTIC, leaving POKEY IRQEN intact.
                self.irq_streak = [0; 8];
                self.guest_potgo = false;
                self.list = None;
                self.screen = None;
                self.mode = None;
                self.switched = None;
            }
            _ => {}
        }
    }

    fn antic_write(&mut self, event: Event, reg: u8, address: u16, value: u8) {
        let mask = match reg {
            0 => {
                self.single_line = value & 0x10 != 0;
                0
            }
            2 | 3 => {
                self.list = None;
                0
            }
            7 => {
                if self.single_line {
                    7
                } else {
                    3
                }
            }
            9 => {
                if matches!(self.mode, Some(2..=5)) {
                    3
                } else {
                    1
                }
            }
            _ => 0,
        };
        if value & mask != 0 {
            self.fire(
                Kind::A5200BaseBits,
                GuestAccess::Write,
                address,
                value,
                event,
            );
        }
    }

    fn dma(&mut self, event: Event, owner: Owner, address: u16, value: u8) {
        match owner {
            Owner::DisplayList | Owner::Lms => {
                let opcode = owner == Owner::DisplayList && event.position.cycle == 1;
                if opcode {
                    self.mode = Some(value & 15);
                }
                if self.list.is_some_and(|last| wrapped(last, address, 0x03ff)) {
                    self.fire(
                        Kind::A5200ListWrap,
                        GuestAccess::Read,
                        address,
                        value,
                        event,
                    );
                }
                let jump = owner == Owner::DisplayList && !opcode && event.position.cycle == 7;
                self.list = (!jump).then_some(address);
                if owner == Owner::Lms && event.position.cycle == 7 {
                    self.screen = None;
                }
            }
            Owner::CharacterName | Owner::CharacterNameAndData | Owner::Playfield => {
                if self
                    .screen
                    .is_some_and(|last| wrapped(last, address, 0x0fff))
                {
                    self.fire(
                        Kind::A5200ScreenWrap,
                        GuestAccess::Read,
                        address,
                        value,
                        event,
                    );
                }
                self.screen = Some(address);
            }
            _ => {}
        }
    }

    pub(super) fn probe<P: Fn(u16) -> u8>(
        &mut self,
        probe: &ProbeEvent,
        ctx: &Context<P>,
        interrupt: Option<Interrupt>,
    ) {
        match *probe {
            ProbeEvent::Insn { .. } => {
                self.opcode = None;
                self.operands = 0;
                self.switched = None;
            }
            ProbeEvent::InsnEnd { .. } => {
                if self.opcode == Some(0x9a) {
                    self.depth = 0;
                }
                if self.opcode == Some(0x40)
                    && ctx.returning
                    && let Some(i) = self.handlers.iter().rposition(|handler| {
                        handler.stack.wrapping_add(3) & 0xff == ctx.registers[4]
                    })
                {
                    self.handlers.truncate(i);
                }
            }
            ProbeEvent::HandlerEntry { pc, at, .. } => {
                if let (Some(source), Ok(pc)) = (interrupt, u16::try_from(pc)) {
                    self.entry(source, pc, at, ctx);
                }
            }
            ProbeEvent::After {
                addr,
                data,
                kind,
                at,
                ..
            } => {
                if let (Some(role), Ok(address), Ok(value)) =
                    (ctx.access_role, u16::try_from(addr), u8::try_from(data))
                {
                    let event = event_at(ctx.position, at);
                    let pending = self.pending_irq(ctx);
                    self.sample_irq(pending);
                    self.transfer(role, kind, address, value, event, ctx);
                }
            }
            _ => {}
        }
    }

    fn pending_irq<P: Fn(u16) -> u8>(&self, ctx: &Context<P>) -> u8 {
        self.irq_enable
            .map_or(0, |enable| enable & !(ctx.peek)(0xe80e))
    }

    fn sample_irq(&mut self, pending: u8) {
        for (i, streak) in self.irq_streak.iter_mut().enumerate() {
            if pending & (1 << i) == 0 {
                *streak = 0;
            }
        }
    }

    fn entry<P: Fn(u16) -> u8>(&mut self, source: Interrupt, pc: u16, at: u64, ctx: &Context<P>) {
        self.pc = Some(pc);
        self.opcode = None;
        self.operands = 0;
        self.switched = None;
        // A 256-byte stack cannot preserve two different live frames at
        // the same S. Keep this journal bounded even on a broken guest.
        self.handlers
            .retain(|frame| frame.stack != ctx.registers[4]);
        self.handlers.push(Handler {
            source,
            pc,
            frame: ctx.position.frame,
            stack: ctx.registers[4],
        });
        if source == Interrupt::Pokey {
            let pending = self.pending_irq(ctx);
            self.sample_irq(pending);
            let mut storm = 0;
            for (i, streak) in self.irq_streak.iter_mut().enumerate() {
                if pending & (1 << i) != 0 {
                    *streak = streak.saturating_add(1);
                    if *streak >= 3 {
                        storm |= 1 << i;
                    }
                }
            }
            if storm != 0 {
                self.fire(
                    Kind::A5200IrqStorm,
                    GuestAccess::Exception,
                    0xe80e,
                    storm,
                    event_at(ctx.position, at),
                );
            }
        }
    }

    #[allow(clippy::too_many_arguments)] // A transfer and its borrowed, same-edge CPU operands.
    fn transfer<P: Fn(u16) -> u8>(
        &mut self,
        role: AccessRole,
        kind: CycleKind,
        address: u16,
        value: u8,
        event: Event,
        ctx: &Context<P>,
    ) {
        match role {
            AccessRole::Opcode => {
                self.pc = Some(address);
                self.opcode = Some(value);
                if mos6502::flow(value) == mos6502::Flow::Jam {
                    self.fire(Kind::A5200Jam, GuestAccess::Fetch, address, value, event);
                }
            }
            AccessRole::Operand if self.operands < 2 => {
                self.operand[self.operands] = value;
                self.operands += 1;
            }
            AccessRole::StackPush => {
                self.depth = self.depth.saturating_add(1);
                if self.depth > 256 {
                    self.fire(
                        Kind::A5200StackOverflow,
                        GuestAccess::Write,
                        address,
                        value,
                        event,
                    );
                }
            }
            AccessRole::StackPull => self.depth = self.depth.saturating_sub(1),
            _ => {}
        }
        if kind == CycleKind::Write {
            self.hotspot_write(role, address, value, event);
        } else if matches!(
            role,
            AccessRole::Opcode | AccessRole::Operand | AccessRole::Data
        ) {
            self.read(role, address, value, event, (ctx.peek)(0xe808));
        }
    }

    fn read(&mut self, role: AccessRole, address: u16, value: u8, event: Event, allpot: u8) {
        let base = u16::from_le_bytes(self.operand);
        let vector = role == AccessRole::Data
            && self.opcode == Some(0x6c)
            && self.operands == 2
            && !self.handlers.is_empty()
            && matches!(base, 0x0200..=0x021a)
            && base & 1 == 0
            && (base..=base + 1).contains(&address);
        if address < 0x4000
            && self.written.as_ref().is_some_and(|written| {
                written[usize::from(address / 64)] & (1 << (address % 64)) == 0
            })
        {
            let kind = if vector {
                Kind::A5200UnwrittenVector
            } else {
                Kind::A5200UninitialisedRam
            };
            let access = if role == AccessRole::Opcode {
                GuestAccess::Fetch
            } else {
                GuestAccess::Read
            };
            self.fire(kind, access, address, value, event);
        }
        if role == AccessRole::Data
            && self.guest_potgo
            && self.pc.is_some_and(|pc| pc < 0xf000)
            && matches!(address, 0xe800..=0xefff)
            && address & 15 < 8
            && allpot & (1 << (address & 7)) != 0
        {
            self.fire(
                Kind::A5200EarlyPot,
                GuestAccess::Read,
                address,
                value,
                event,
            );
        }
    }

    fn hotspot_write(&mut self, role: AccessRole, address: u16, value: u8, event: Event) {
        let Some((switched, at)) = self.switched else {
            return;
        };
        let base = u16::from_le_bytes(self.operand);
        let indexed = matches!(self.opcode, Some(0x99 | 0x9d))
            && self.operands == 2
            && !self
                .hotspots
                .iter()
                .any(|&(first, last)| (first..=last).contains(&base));
        if address == switched && (indexed || role == AccessRole::Dummy && at == event.at.edge) {
            self.fire(
                Kind::A5200HotspotWrite,
                GuestAccess::Write,
                address,
                value,
                event,
            );
        }
    }
}

fn event_at(position: Position, at: u64) -> Event {
    Event {
        at: top_core::Time::md(at),
        position,
        detail: Detail::Slot { owner: Owner::Cpu },
    }
}

const fn wrapped(last: u16, address: u16, mask: u16) -> bool {
    last & mask == mask && address == last & !mask
}

#[cfg(test)]
mod tests;
