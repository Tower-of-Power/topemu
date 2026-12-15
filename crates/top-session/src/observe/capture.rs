// SPDX-License-Identifier: MPL-2.0
//! Run-scoped capture and reversible instruction, interrupt and raster receipts.
use super::{CapturedBytes, Observation, ObservationFact, ObservationMark};

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Instruction {
    expected: Option<u8>,
    start: Option<top_core::observe::InstructionStart>,
    bytes: CapturedBytes,
}

impl Observation {
    pub(crate) fn seed_rules(&self, rules: &mut top_probe::rules::ConditionalRules) {
        rules.seed_capture(
            self.partial_id().unwrap_or(0),
            self.correlations,
            self.cpu.map(|i| i.start),
        );
    }
}

/// Lent to Inspect for a run. Rewind covers both admission and CPU latches.
pub(crate) struct CaptureJournal<'a, O>(
    pub(crate) core::cell::RefCell<&'a mut Observation>,
    pub(crate) &'a mut O,
);
impl<O: top_core::Rewind> top_core::Rewind for CaptureJournal<'_, O> {
    type Mark = (ObservationMark, O::Mark);
    fn mark(&mut self) -> Self::Mark {
        (self.0.get_mut().capture_mark(), self.1.mark())
    }
    fn rewind(&mut self, mark: &Self::Mark) {
        self.0.get_mut().rewind(&mark.0);
        self.1.rewind(&mark.1);
    }
}
impl<O: top_core::Observer> top_core::Observer for CaptureJournal<'_, O> {
    type Reason = O::Reason;
    const ENABLED: bool = true;
    const STACK_BOUNDARIES: bool = O::STACK_BOUNDARIES;
    fn md_stack(&mut self, master: u8, event: top_core::observe::StackBoundary, bank: u16) {
        self.1.md_stack(master, event, bank);
    }
    const MD_RAM_WRITES: bool = O::MD_RAM_WRITES;
    fn md_ram_write(&mut self, write: top_core::MdRamWrite) {
        self.1.md_ram_write(write);
    }
    const BUS_PROBES: u8 = O::BUS_PROBES;
    const BUS_STREAMS: bool = O::BUS_STREAMS;
    const VDP_DMA_FIFO: bool = O::VDP_DMA_FIFO;
    fn wants_vdp_fifo(&self) -> bool {
        self.1.wants_vdp_fifo()
    }
    const VDP_RASTER: bool = O::VDP_RASTER;
    fn wants_vdp_raster(&self) -> bool {
        self.1.wants_vdp_raster()
    }
    fn md_vdp_raster(&self, event: top_core::av::md_raster::MdRasterEvent) {
        self.1.md_vdp_raster(event);
    }
    const BUS_IRQ_TELEMETRY: bool = O::BUS_IRQ_TELEMETRY;
    fn md_vdp_fifo(&self, event: top_core::VdpFifoEvent) {
        self.1.md_vdp_fifo(event);
    }
    fn wants_bus_irq(&self) -> bool {
        self.1.wants_bus_irq()
    }
    fn md_bus_irq(&self, event: top_core::BusIrqEvent) {
        self.1.md_bus_irq(event);
    }
    const MD_EVENTS: bool = true;
    fn apply(&mut self, _: u16, _: &top_core::Apply) {}
    fn event(&mut self, _: u8, _: &top_core::Event) {}
    fn probe(
        &mut self,
        event: &top_core::ProbeEvent,
        resumed: bool,
    ) -> top_core::Flow<Self::Reason> {
        use top_core::{ProbeEvent, observe::InputKind};
        if let ProbeEvent::Accept {
            master,
            kind: InputKind::Interrupt | InputKind::Reset,
            ..
        }
        | ProbeEvent::InsnEnd { master, .. } = *event
        {
            self.0.get_mut().cpu[usize::from(master)] = Instruction::default();
        }
        self.1.probe(event, resumed)
    }
    fn md_instruction(&self, master: u8, start: top_core::observe::InstructionStart) {
        let mut j = self.0.borrow_mut();
        j.cpu[usize::from(master)] = Instruction {
            expected: None,
            start: Some(start),
            bytes: CapturedBytes::default(),
        };
    }
    fn md_bytes(&self, master: u8, address: u32, bytes: &[u8]) {
        use top_core::observe::ByteTag;
        let mut j = self.0.borrow_mut();
        let cpu = &mut j.cpu[usize::from(master)];
        let Some(start) = cpu.start else { return };
        let mask = if master == 0 { 0xff_ffff } else { 0xffff };
        if master == 0
            && cpu.bytes.len == 0
            && address & mask == start.pc & mask
            && let [hi, lo] = *bytes
        {
            cpu.expected = Some(top_probe::listing::m68k_bytes(u16::from_be_bytes([hi, lo])));
        }
        let prefix = &mut cpu.bytes;
        if cpu.expected == Some(prefix.len) {
            return;
        }
        if address & mask != start.pc.wrapping_add(u32::from(prefix.len)) & mask {
            return;
        }
        let used = usize::from(prefix.len);
        let copied = bytes.len().min(prefix.bytes.len() - used);
        prefix.bytes[used..used + copied].copy_from_slice(&bytes[..copied]);
        prefix.len += u8::try_from(copied).expect("bounded instruction prefix");
        prefix.tag = if copied == bytes.len() {
            ByteTag::Complete
        } else {
            ByteTag::Truncated
        };
    }
    fn md_fact(&self, mut fact: ObservationFact) {
        let mut j = self.0.borrow_mut();
        if matches!(
            fact.kind,
            top_core::observe::KIND_YM_PORT
                | top_core::observe::KIND_PSG_PORT
                | top_core::observe::KIND_VDP_DATA
                | top_core::observe::KIND_VDP_CONTROL
                | top_core::observe::KIND_Z80_BUS_REQUEST
        ) && let Some(beat) = fact.context.beat
            && let Some(cpu) = j.cpu.get(usize::from(beat.request.master))
        {
            fact.context.start = cpu.start;
            fact.instruction = cpu.bytes;
            if cpu.expected.is_some_and(|len| cpu.bytes.len < len) {
                fact.instruction.tag = top_core::observe::ByteTag::Unavailable;
            }
        }
        j.correlations.apply(&mut fact);
        j.admit(fact);
    }
}

/// A CPU may announce its future handler boundary before the raster has
/// reached that dot. Resolve intervening anchors on the ordered owned packet.
pub(super) fn resolve_anchors(records: &mut [top_host_api::observe::ObservationRecord]) {
    let mut latest: Option<top_core::observe::Anchor> = None;
    for record in records {
        if let Some(anchor) = record.context.anchor
            && latest.is_none_or(|old| anchor.at.edge > old.at.edge)
        {
            latest = Some(anchor);
        }
        record.context.anchor = latest;
    }
}
