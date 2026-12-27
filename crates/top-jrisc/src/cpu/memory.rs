// SPDX-License-Identifier: MPL-2.0
use super::{Cpu, DebugTick, Tick, Transfer};
use crate::decode::{Decoded, Op, quick};
use crate::state::{ADDRESS, DMAEN, Gateway, Memory, ResultLatch};
use crate::{Bus, Kind, Request, Variant, Width};

impl Cpu {
    pub(super) fn irq_stack_pending(&self) -> bool {
        self.st
            .local
            .as_ref()
            .is_some_and(|memory| memory.irq_stack)
            || self.st.external[0]
                .as_ref()
                .is_some_and(|memory| memory.irq_stack)
            || self.st.external[1]
                .as_ref()
                .is_some_and(|memory| memory.irq_stack)
            || self
                .st
                .gateway
                .as_ref()
                .and_then(|gateway| gateway.operand.as_ref())
                .is_some_and(|memory| memory.irq_stack)
    }

    pub(super) fn own_sram(&self, address: u32) -> bool {
        address.wrapping_sub(self.variant().sram_base()) < self.variant().sram_size()
    }

    /// Board devices on the core's own local bus: the blitter for the GPU,
    /// Jerry's audio registers and the wave ROM for the DSP.
    pub(super) fn local_device(&self, address: u32) -> bool {
        match self.variant() {
            Variant::Gpu => matches!(address, 0xf0_2200..=0xf0_229f),
            Variant::Dsp => matches!(address, 0xf1_a124..=0xf1_afff | 0xf1_d000..=0xf1_dfff),
        }
    }

    fn local_data(&self, address: u32) -> bool {
        self.own_sram(address)
            || self.control_offset(address).is_some()
            || self.local_device(address)
    }

    pub(super) fn normalize(&self, mut memory: Memory, indexed: bool) -> Memory {
        memory.address &= ADDRESS;
        let sram = self.own_sram(memory.address);
        let dsp = self.variant() == Variant::Dsp;
        let mask = match memory.width {
            Width::Phrase if sram || memory.kind == Kind::Write => !7,
            Width::Long if sram || dsp || (!indexed && memory.kind == Kind::Read) => !3,
            Width::Word if dsp && !sram => !1,
            Width::Byte | Width::Word if sram => !3,
            _ => u32::MAX,
        };
        memory.address &= mask;
        memory
    }

    pub(super) fn memory_for(
        &self,
        inst: Decoded,
        s: u32,
        d: u32,
        result: ResultLatch,
        slot: bool,
    ) -> Option<(Memory, u32)> {
        let (kind, width) = match inst.op {
            Op::Loadb => (Kind::Read, Width::Byte),
            Op::Loadw => (Kind::Read, Width::Word),
            Op::Load | Op::Load14 | Op::Load15 | Op::Load14q | Op::Load15q => {
                (Kind::Read, Width::Long)
            }
            Op::Loadp => (Kind::Read, Width::Phrase),
            Op::Storeb => (Kind::Write, Width::Byte),
            Op::Storew => (Kind::Write, Width::Word),
            Op::Store | Op::Store14 | Op::Store15 | Op::Store14q | Op::Store15q => {
                (Kind::Write, Width::Long)
            }
            Op::Storep => (Kind::Write, Width::Phrase),
            _ => return None,
        };
        let base = match inst.op {
            Op::Load14 | Op::Load14q | Op::Store14 | Op::Store14q => Some(14),
            Op::Load15 | Op::Load15q | Op::Store15 | Op::Store15q => Some(15),
            _ => None,
        };
        let offset = match inst.op {
            Op::Load14q | Op::Load15q | Op::Store14q | Op::Store15q => 4 * quick(inst.a),
            _ => s,
        };
        let address = base.map_or(offset, |index| {
            self.register((result.register & 32) | index)
                .wrapping_add(offset)
        });
        let data = match width {
            Width::Byte => u64::from(d & 0xff),
            Width::Word => u64::from(d & 0xffff),
            Width::Long => u64::from(d),
            Width::Phrase => (u64::from(self.st.hidata) << 32) | u64::from(d),
        };
        let delay = if base.is_some() { 3 } else { 1 };
        let memory = Memory {
            pc: result.pc,
            ready: self.now() + delay,
            address,
            width,
            kind,
            register: result.register,
            data,
            late_read: base.is_some() && kind == Kind::Write,
            slot,
            irq_stack: false,
        };
        Some((self.normalize(memory, base.is_some()), address & ADDRESS))
    }

    pub(super) fn can_enqueue(&self, memory: Memory) -> bool {
        // Note 8. Loads into one register finish in program order.
        if memory.kind == Kind::Read
            && (self.external_load_pending(memory.register, None)
                || self.st.local.is_some_and(|older| {
                    older.kind == Kind::Read && older.register == memory.register
                }))
        {
            return false;
        }
        let active = self.st.gateway.and_then(|gateway| gateway.operand);
        // Note 8. Every store drains the older external loads, wherever it goes.
        if memory.kind == Kind::Write
            && active
                .iter()
                .chain(self.st.external.iter().flatten())
                .any(|older| older.kind == Kind::Read)
        {
            return false;
        }
        if self.local_data(memory.address) {
            return self.st.local.is_none() && self.st.matrix.is_none();
        }
        if memory.kind == Kind::Write {
            return active.is_none() && self.st.external[0].is_none();
        }
        if let Some(active) = active {
            return active.kind == Kind::Read && self.st.external[0].is_none();
        }
        self.st.external[0]
            .is_none_or(|older| older.kind == Kind::Read && self.st.external[1].is_none())
    }

    pub(super) fn enqueue(&mut self, memory: Memory) {
        if self.local_data(memory.address) {
            self.st.local = Some(memory);
        } else if self.st.external[0].is_none() {
            self.st.external[0] = Some(memory);
        } else {
            self.st.external[1] = Some(memory);
        }
    }

    pub(super) fn read_indexed_store(&mut self, debug: Option<&mut super::DebugTick>) -> bool {
        let limit = self.now() + 2;
        let ready = |slot: Option<&Memory>| {
            slot.filter(|memory| memory.late_read && memory.ready <= limit)
                .copied()
        };
        let Some(memory) = ready(self.st.local.as_ref())
            .or_else(|| ready(self.st.external[0].as_ref()))
            .or_else(|| ready(self.st.external[1].as_ref()))
        else {
            return false;
        };
        // Note 10. At this edge the unprotected data read actually
        // sees an older value only if its producer is still pending.
        if let Some(debug) = debug.filter(|debug| debug.faults_enabled)
            && (self
                .st
                .divider
                .is_some_and(|div| div.result.register == memory.register)
                || self.external_load_pending(memory.register, None))
        {
            debug.faults.indexed_store = Some((memory.pc, memory.address));
        }
        let mut next = memory;
        next.late_read = false;
        next.data = u64::from(self.register(memory.register));
        if self.local_data(memory.address) {
            self.st.local = Some(next);
        } else if self.st.external[0] == Some(memory) {
            self.st.external[0] = Some(next);
        } else {
            self.st.external[1] = Some(next);
        }
        true
    }

    fn fetch_address(&self) -> Option<u32> {
        (self.running()
            && self.st.refill == 0
            && self.st.words_ready <= 2
            && !self.irq_stack_pending())
        .then(|| self.pc().wrapping_add(2 * u32::from(self.st.words_ready)) & ADDRESS)
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "a fetched long contains two 16-bit instructions"
    )]
    fn deliver_fetch_at(&mut self, address: u32, pair: u32) {
        let first = if self.st.endian & 4 == 0 {
            pair as u16
        } else {
            (pair >> 16) as u16
        };
        let second = if self.st.endian & 4 == 0 {
            (pair >> 16) as u16
        } else {
            pair as u16
        };
        let index = usize::from(self.st.words_ready);
        if address & 2 == 0 {
            self.st.words[index] = first;
            self.st.words_ready += 1;
        }
        self.st.words[usize::from(self.st.words_ready)] = second;
        self.st.words_ready += 1;
    }

    fn deliver_fetch(&mut self, pair: u32) {
        if let Some(address) = self.fetch_address() {
            self.deliver_fetch_at(address, pair);
        }
    }

    pub(super) fn fetch_local(&mut self, tick: &mut Tick) {
        if let Some(address) = self.fetch_address().filter(|a| self.own_sram(*a)) {
            let aligned = address & !3;
            let row = self.read_local(aligned).unwrap_or(0);
            self.deliver_fetch_at(address, row);
            tick.transfer = Some(Transfer {
                seq: None,
                kind: Kind::Fetch,
                width: Width::Long,
                address: aligned,
                data: u64::from(row),
            });
        }
    }

    fn request(&mut self, address: u32, kind: Kind, width: Width, data: u64) -> Request {
        let request = Request {
            master: self.variant(),
            seq: self.st.seq,
            width,
            kind,
            address,
            data,
            dma: kind != Kind::Fetch && self.flags() & DMAEN != 0,
            bus_hog: kind == Kind::Fetch && self.st.ctrl & (1 << 11) != 0,
        };
        self.st.seq = self.st.seq.wrapping_add(1);
        request
    }

    fn start_gateway<const DRAIN: bool>(&mut self) -> Option<Gateway> {
        let operand = self.st.external[0].filter(|m| m.ready <= self.now() && !m.late_read);
        let request = if let Some(m) = operand {
            self.st.external = [self.st.external[1], None];
            self.request(m.address, m.kind, m.width, m.data)
        } else {
            if DRAIN && !self.owes_instruction_word() {
                return None;
            }
            let address = self.fetch_address().filter(|a| !self.own_sram(*a))?;
            self.request(address & !3, Kind::Fetch, Width::Long, 0)
        };
        Some(Gateway {
            request,
            operand,
            discard: false,
            response: None,
        })
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "a phrase delivers its low word to the register file"
    )]
    fn finish_memory(&mut self, memory: Memory, data: u64) {
        if memory.kind == Kind::Read {
            if memory.width == Width::Phrase {
                self.st.hidata = (data >> 32) as u32;
            }
            self.schedule(ResultLatch {
                pc: memory.pc,
                ready: self.now() + 1,
                register: memory.register,
                value: data as u32,
                flag_mask: 0,
                flags: 0,
            });
        }
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "SRAM is addressed in 32-bit rows"
    )]
    pub(super) fn service_local(&mut self, memory: Memory) -> u64 {
        let address = memory.address;
        if memory.kind == Kind::Read {
            let high = u64::from(self.read_local(address).unwrap_or(0));
            if memory.width == Width::Phrase {
                (high << 32) | u64::from(self.read_local(address + 4).unwrap_or(0))
            } else if self.own_sram(address) {
                high
            } else {
                match memory.width {
                    Width::Byte => (high >> (8 * (3 - (address & 3)))) & 0xff,
                    Width::Word => (high >> (8 * (2 - (address & 2)))) & 0xffff,
                    _ => high,
                }
            }
        } else {
            if memory.width == Width::Phrase {
                self.write_local_inner(address, (memory.data >> 32) as u32, true, memory.slot);
                self.write_local_inner(address + 4, memory.data as u32, true, memory.slot);
            } else {
                let mut value = memory.data as u32;
                if !self.own_sram(address) {
                    let (mask, shift) = match memory.width {
                        Width::Byte => (0xff, 8 * (3 - (address & 3))),
                        Width::Word => (0xffff, 8 * (2 - (address & 2))),
                        _ => (u32::MAX, 0),
                    };
                    let prior = self.read_local(address).unwrap_or(0);
                    value = (prior & !(mask << shift)) | (value << shift);
                }
                self.write_local_inner(address, value, true, memory.slot);
            }
            memory.data
        }
    }

    /// A FLAGS transfer sees every result due by this tick (note 14), and a
    /// store to FLAGS is newer than all of them.
    fn settle_flags(&mut self) {
        let now = self.now();
        for result in self.st.results[..usize::from(self.results_end)]
            .iter_mut()
            .flatten()
        {
            if result.ready <= now {
                self.st.flags =
                    (self.st.flags & !u32::from(result.flag_mask)) | u32::from(result.flags);
                result.flag_mask = 0;
                result.flags = 0;
            }
        }
    }

    fn observe_memory(&self, memory: Memory, debug: &mut DebugTick) {
        if memory.irq_stack {
            debug.handler = Some(self.pc());
        } else {
            debug.transfer_pc = Some(memory.pc);
        }
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "paired instruction data occupies the low 32 bits"
    )]
    pub(super) fn advance_memory<const DEBUG: bool, const DRAIN: bool>(
        &mut self,
        bus: &mut impl Bus,
        host_busy: bool,
        tick: &mut Tick,
        debug: Option<&mut DebugTick>,
    ) -> bool {
        let gateway = self
            .st
            .gateway
            .take()
            .or_else(|| self.start_gateway::<DRAIN>());
        if let Some(mut gateway) = gateway {
            gateway.response = gateway
                .response
                .or_else(|| bus.access(self.now(), gateway.request));
            if let Some(data) = gateway.response.filter(|_| !host_busy) {
                let req = gateway.request;
                let data = match req.kind {
                    Kind::Write => req.data,
                    Kind::Fetch => data & 0xffff_ffff,
                    Kind::Read => match req.width {
                        Width::Byte => data & 0xff,
                        Width::Word => data & 0xffff,
                        Width::Long => data & 0xffff_ffff,
                        Width::Phrase => data,
                    },
                };
                if let Some(memory) = gateway.operand {
                    if DEBUG && let Some(debug) = debug {
                        self.observe_memory(memory, debug);
                    }
                    self.finish_memory(memory, data);
                } else if !gateway.discard {
                    self.deliver_fetch(data as u32);
                }
                tick.transfer = Some(Transfer {
                    seq: Some(req.seq),
                    kind: req.kind,
                    width: req.width,
                    address: req.address,
                    data,
                });
                return true;
            }
            self.st.gateway = Some(gateway);
        }
        if host_busy {
            return true;
        }
        if let Some(memory) = self
            .st
            .local
            .filter(|m| m.ready <= self.now() && !m.late_read)
        {
            self.st.local = None;
            if DEBUG && let Some(debug) = debug {
                self.observe_memory(memory, debug);
            }
            let data = if self.local_device(memory.address) {
                let request = self.request(memory.address, memory.kind, memory.width, memory.data);
                let data = bus.local(self.now(), request);
                if memory.kind == Kind::Read {
                    data
                } else {
                    memory.data
                }
            } else {
                if self.control_offset(memory.address) == Some(0) {
                    self.settle_flags();
                }
                self.service_local(memory)
            };
            self.finish_memory(memory, data);
            tick.transfer = Some(Transfer {
                seq: None,
                kind: memory.kind,
                width: memory.width,
                address: memory.address,
                data,
            });
            return true;
        }
        false
    }
}
