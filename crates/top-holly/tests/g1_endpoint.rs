// SPDX-License-Identifier: MPL-2.0
//! Synthetic tests for Holly G1 endpoint readiness, retry deadlines,
//! post-commit advancement, `SB_GDAPRO` bounds, cycle registers and
//! parameterised reachability (NAOMI / Atomiswave M0).

use std::collections::BTreeMap;

use top_holly::bus_dma::{
    BusDma, Channel, G1Endpoint, G1Fault, G1Memory, G1Poll, G1Progress, G1Readiness, G1StepOutcome,
    G1Target, G1Timing, G1TransferState, GDAPRO_KEY, Move, ProtectionRange, Reachability, SB_G1CRC,
    SB_G1CRDYC, SB_G1CWC, SB_G1FRC, SB_G1FWC, SB_G1GDRC, SB_G1GDWC, SB_G1RRC, SB_G1RWC, SB_G1SYSM,
    SB_GDAPRO, SB_GDDIR, SB_GDEN, SB_GDLEN, SB_GDLEND, SB_GDST, SB_GDSTAR, SB_GDSTARD, UNIT_BYTES,
};
use top_holly::sb::{Interrupts, SB_ISTERR, SB_ISTNRM, SB_PDTNRM, error, external, normal};

const SENTINEL: u8 = 0xAA;

struct SparseMemory {
    bytes: BTreeMap<u32, u8>,
    fail_write: Option<G1Fault>,
    fail_read: Option<G1Fault>,
    writes: u32,
}

impl SparseMemory {
    fn new() -> Self {
        Self {
            bytes: BTreeMap::new(),
            fail_write: None,
            fail_read: None,
            writes: 0,
        }
    }

    fn fill(&mut self, base: u32, len: u32, byte: u8) {
        for offset in 0..len {
            self.bytes.insert(base.wrapping_add(offset), byte);
        }
    }

    fn slice(&self, base: u32, len: u32) -> Vec<u8> {
        (0..len)
            .map(|offset| {
                self.bytes
                    .get(&base.wrapping_add(offset))
                    .copied()
                    .unwrap_or(SENTINEL)
            })
            .collect()
    }
}

impl G1Memory for SparseMemory {
    fn read_g1_unit(&mut self, address: u32, out: &mut [u8; UNIT_BYTES]) -> Result<(), G1Fault> {
        if let Some(fault) = self.fail_read {
            return Err(fault);
        }
        for (offset, slot) in out.iter_mut().enumerate() {
            let offset = u32::try_from(offset).expect("unit offset fits in u32");
            *slot = self
                .bytes
                .get(&address.wrapping_add(offset))
                .copied()
                .unwrap_or(SENTINEL);
        }
        Ok(())
    }

    fn write_g1_unit(&mut self, address: u32, data: &[u8; UNIT_BYTES]) -> Result<(), G1Fault> {
        if let Some(fault) = self.fail_write {
            return Err(fault);
        }
        self.writes += 1;
        for (offset, &byte) in data.iter().enumerate() {
            let offset = u32::try_from(offset).expect("unit offset fits in u32");
            self.bytes.insert(address.wrapping_add(offset), byte);
        }
        Ok(())
    }
}

struct SyntheticEndpoint {
    stream: Vec<u8>,
    cursor: usize,
    written: Vec<u8>,
    allow_writes: bool,
    stall_until: Option<u64>,
    now: u64,
    transfer_ticks: u64,
    forced_fault: Option<G1Fault>,
    commit_calls: u32,
}

impl SyntheticEndpoint {
    fn new(stream: Vec<u8>, transfer_ticks: u64) -> Self {
        Self {
            stream,
            cursor: 0,
            written: Vec::new(),
            allow_writes: false,
            stall_until: None,
            now: 0,
            transfer_ticks,
            forced_fault: None,
            commit_calls: 0,
        }
    }

    fn remaining(&self) -> usize {
        self.stream.len().saturating_sub(self.cursor)
    }
}

impl G1Endpoint for SyntheticEndpoint {
    fn readiness(&self, request: Move) -> G1Readiness {
        if let Some(fault) = self.forced_fault {
            return G1Readiness::Error(fault);
        }
        if !request.to_memory && !self.allow_writes {
            return G1Readiness::Error(G1Fault::UnsupportedDirection);
        }
        if let Some(retry_at) = self.stall_until.filter(|&retry_at| self.now < retry_at) {
            return G1Readiness::Pending {
                retry_at: Some(retry_at),
            };
        }
        if !request.to_memory {
            return G1Readiness::Ready {
                transfer_ticks: self.transfer_ticks,
            };
        }
        let rem = self.remaining();
        if rem >= UNIT_BYTES {
            G1Readiness::Ready {
                transfer_ticks: self.transfer_ticks,
            }
        } else {
            G1Readiness::End {
                valid_bytes: u8::try_from(rem).expect("remaining < 32"),
                transfer_ticks: self.transfer_ticks,
            }
        }
    }

    fn peek_unit(&self, request: Move, out: &mut [u8; UNIT_BYTES]) -> u8 {
        if !request.to_memory {
            return 0;
        }
        let available = self.remaining().min(UNIT_BYTES);
        out[..available].copy_from_slice(&self.stream[self.cursor..self.cursor + available]);
        out[available..].fill(0);
        u8::try_from(available).expect("available <= 32")
    }

    fn commit_unit(&mut self, request: Move, data: &[u8; UNIT_BYTES], valid_bytes: u8) {
        self.commit_calls += 1;
        let len = usize::from(valid_bytes).min(UNIT_BYTES);
        if request.to_memory {
            self.cursor = self.cursor.saturating_add(len).min(self.stream.len());
        } else {
            self.written.extend_from_slice(&data[..len]);
        }
    }
}

const fn g1_move(memory: u32, to_memory: bool) -> Move {
    Move {
        device: 0,
        memory,
        to_memory,
    }
}

fn open_g1(dma: &mut BusDma, irq: &mut Interrupts, first_mib: u8, last_mib: u8) {
    dma.write(
        SB_GDAPRO,
        ProtectionRange::encode(GDAPRO_KEY, first_mib, last_mib),
        irq,
    );
}

fn start_g1(dma: &mut BusDma, irq: &mut Interrupts, memory: u32, length: u32, to_memory: bool) {
    dma.write(SB_GDSTAR, memory, irq);
    dma.write(SB_GDLEN, length, irq);
    dma.write(SB_GDDIR, u32::from(to_memory), irq);
    dma.write(SB_GDEN, 1, irq);
    dma.write(SB_GDST, 1, irq);
}

#[test]
fn stalled_endpoint_never_mutates_memory_or_consumes_on_probe() {
    let mut dma = BusDma::default();
    let mut irq = Interrupts::default();
    let mut mem = SparseMemory::new();
    let base = 0x0C00_1000;
    mem.fill(base, 96, SENTINEL);

    open_g1(&mut dma, &mut irq, 0x40, 0x7F);
    start_g1(&mut dma, &mut irq, base, 96, true);
    let mut endpoint = SyntheticEndpoint::new(vec![0x5A; 96], 864);
    endpoint.stall_until = Some(100);

    // Repeated probes (debugger peeks) and stalled steps must leave RAM,
    // endpoint cursor, and Holly counters untouched.
    for _ in 0..3 {
        assert_eq!(
            dma.g1_readiness(&endpoint),
            G1Poll::Pending {
                request: g1_move(base, true),
                retry_at: Some(100),
            }
        );
    }
    for _ in 0..2 {
        assert_eq!(
            dma.g1_step(&mut endpoint, &mut mem, &mut irq),
            G1StepOutcome::Pending {
                request: g1_move(base, true),
                retry_at: Some(100),
            }
        );
    }
    assert_eq!(mem.writes, 0);
    assert_eq!(mem.slice(base, 96), vec![SENTINEL; 96]);
    assert_eq!((endpoint.commit_calls, endpoint.cursor), (0, 0));
    assert_eq!(
        dma.g1_progress(),
        G1Progress {
            enabled: true,
            busy: true,
            to_memory: true,
            start_address: base,
            current_address: base,
            total_bytes: 96,
            moved_bytes: 0,
            remaining_bytes: 96,
        }
    );
    assert_eq!(irq.read(SB_ISTNRM), Some(0));

    // Becoming ready at tick 100 still must not consume data when probed.
    endpoint.now = 100;
    for _ in 0..3 {
        assert_eq!(
            dma.g1_readiness(&endpoint),
            G1Poll::Ready {
                request: g1_move(base, true),
                transfer_ticks: 864,
            }
        );
    }
    assert_eq!(
        (endpoint.commit_calls, endpoint.cursor, mem.writes),
        (0, 0, 0)
    );
}

#[test]
fn retry_commits_each_unit_exactly_once_and_completes_with_g1_irq() {
    let mut dma = BusDma::default();
    let mut irq = Interrupts::default();
    let mut mem = SparseMemory::new();
    let base = 0x0C00_1000;
    mem.fill(base, 128, SENTINEL);

    open_g1(&mut dma, &mut irq, 0x40, 0x7F);
    start_g1(&mut dma, &mut irq, base, 96, true);
    let payload: Vec<u8> = (0u8..96)
        .map(|i| i.wrapping_mul(3).wrapping_add(1))
        .collect();
    let mut endpoint = SyntheticEndpoint::new(payload.clone(), 864);

    // Unit 1 commits once.
    assert_eq!(
        dma.g1_step(&mut endpoint, &mut mem, &mut irq),
        G1StepOutcome::Committed {
            request: g1_move(base, true),
            valid_bytes: 32,
            transfer_ticks: 864,
            state: G1TransferState::InProgress,
        }
    );
    assert_eq!(
        (mem.writes, endpoint.commit_calls, endpoint.cursor),
        (1, 1, 32)
    );
    assert_eq!(mem.slice(base, 32), payload[0..32]);
    assert_eq!(mem.slice(base + 32, 64), vec![SENTINEL; 64]);
    assert_eq!(
        (dma.read(SB_GDSTARD), dma.read(SB_GDLEND)),
        (Some(base + 32), Some(32))
    );

    // Stall before unit 2, then unstall and finish units 2 and 3.
    endpoint.stall_until = Some(250);
    assert_eq!(
        dma.g1_step(&mut endpoint, &mut mem, &mut irq),
        G1StepOutcome::Pending {
            request: g1_move(base + 32, true),
            retry_at: Some(250),
        }
    );
    endpoint.now = 250;
    assert_eq!(
        dma.g1_step(&mut endpoint, &mut mem, &mut irq),
        G1StepOutcome::Committed {
            request: g1_move(base + 32, true),
            valid_bytes: 32,
            transfer_ticks: 864,
            state: G1TransferState::InProgress,
        }
    );
    assert_eq!(
        dma.g1_step(&mut endpoint, &mut mem, &mut irq),
        G1StepOutcome::Committed {
            request: g1_move(base + 64, true),
            valid_bytes: 32,
            transfer_ticks: 864,
            state: G1TransferState::Completed,
        }
    );

    assert_eq!(mem.slice(base, 96), payload);
    assert_eq!(mem.slice(base + 96, 32), vec![SENTINEL; 32]);
    assert_eq!((endpoint.commit_calls, endpoint.cursor), (3, 96));
    assert!(!dma.busy(Channel::Drive));
    assert_eq!(irq.read(SB_ISTNRM), Some(1 << normal::G1_DMA_DONE));
    assert!(!irq.external(external::G1_EXTERNAL));
    assert_eq!(dma.g1_readiness(&endpoint), G1Poll::Idle);
    assert_eq!(
        dma.g1_step(&mut endpoint, &mut mem, &mut irq),
        G1StepOutcome::Idle
    );
}

#[test]
fn partial_end_unit_zero_pads_and_empty_end_does_not_mutate() {
    let mut dma = BusDma::default();
    let mut irq = Interrupts::default();
    let mut mem = SparseMemory::new();
    let base = 0x0C01_0000;
    mem.fill(base, 96, SENTINEL);

    open_g1(&mut dma, &mut irq, 0x40, 0x7F);
    start_g1(&mut dma, &mut irq, base, 96, true);
    let payload: Vec<u8> = (1u8..=50).collect();
    let mut endpoint = SyntheticEndpoint::new(payload.clone(), 192);

    assert!(matches!(
        dma.g1_step(&mut endpoint, &mut mem, &mut irq),
        G1StepOutcome::Committed {
            valid_bytes: 32,
            state: G1TransferState::InProgress,
            ..
        }
    ));

    // Unit 2: final 18 bytes zero-padded to 32 bytes in RAM, cursor advances by 18.
    assert_eq!(
        dma.g1_readiness(&endpoint),
        G1Poll::End {
            request: g1_move(base + 32, true),
            valid_bytes: 18,
            transfer_ticks: 192,
        }
    );
    assert_eq!(
        dma.g1_step(&mut endpoint, &mut mem, &mut irq),
        G1StepOutcome::End {
            request: g1_move(base + 32, true),
            valid_bytes: 18,
            transfer_ticks: 192,
            state: Some(G1TransferState::InProgress),
        }
    );
    assert_eq!((endpoint.cursor, endpoint.commit_calls), (50, 2));
    let mut expected_unit2 = payload[32..50].to_vec();
    expected_unit2.extend_from_slice(&[0u8; 14]);
    assert_eq!(mem.slice(base + 32, 32), expected_unit2);

    // Unit 3: stream exhausted (0 valid bytes) -> zero mutation, zero consumption.
    assert_eq!(
        dma.g1_step(&mut endpoint, &mut mem, &mut irq),
        G1StepOutcome::End {
            request: g1_move(base + 64, true),
            valid_bytes: 0,
            transfer_ticks: 192,
            state: None,
        }
    );
    assert_eq!((mem.writes, endpoint.commit_calls), (2, 2));
    assert_eq!(mem.slice(base + 64, 32), vec![SENTINEL; 32]);
    assert!(dma.busy(Channel::Drive));
}

/// U-5842: a cartridge fills the last unit of an uneven length with its own
/// bytes, and the next transfer goes on after them.
#[test]
fn an_uneven_length_takes_whole_units_from_a_cartridge() {
    let base = 0x0C01_0000;
    let payload: Vec<u8> = (1u8..=96).collect();
    for (length, moved) in [(1, 32), (31, 32), (32, 32), (33, 64)] {
        let mut dma = BusDma::default();
        let mut irq = Interrupts::default();
        let mut mem = SparseMemory::new();
        let mut endpoint = SyntheticEndpoint::new(payload.clone(), 864);
        open_g1(&mut dma, &mut irq, 0x40, 0x7F);

        start_g1(&mut dma, &mut irq, base, length, true);
        assert_eq!(dma.g1_progress().total_bytes, moved, "{length}");
        while dma.busy(Channel::Drive) {
            assert!(matches!(
                dma.g1_step(&mut endpoint, &mut mem, &mut irq),
                G1StepOutcome::Committed {
                    valid_bytes: 32,
                    ..
                }
            ));
        }
        assert_eq!(irq.read(SB_ISTNRM), Some(1 << normal::G1_DMA_DONE));
        assert_eq!(dma.read(SB_GDLEN), Some(length));
        assert_eq!(dma.read(SB_GDLEND), Some(moved));
        let taken = endpoint.cursor;
        assert_eq!(u32::try_from(taken), Ok(moved), "{length}");
        assert_eq!(mem.slice(base, moved), payload[..taken], "{length}");
        assert_eq!(mem.slice(base + moved, 32), vec![SENTINEL; 32]);

        start_g1(&mut dma, &mut irq, base, 32, true);
        dma.g1_step(&mut endpoint, &mut mem, &mut irq);
        assert_eq!(mem.slice(base, 32), payload[taken..taken + 32]);
    }
}

#[test]
fn endpoint_faults_stop_transfer_before_memory_mutation() {
    let base = 0x0C02_0000;
    let mut dma = BusDma::default();
    let mut irq = Interrupts::default();
    let mut mem = SparseMemory::new();
    mem.fill(base, 64, SENTINEL);

    open_g1(&mut dma, &mut irq, 0x40, 0x7F);
    start_g1(&mut dma, &mut irq, base, 64, false);
    let mut endpoint = SyntheticEndpoint::new(vec![0x55; 64], 100);
    assert_eq!(
        dma.g1_readiness(&endpoint),
        G1Poll::Fault {
            request: g1_move(base, false),
            fault: G1Fault::UnsupportedDirection,
        }
    );
    assert_eq!(
        dma.g1_step(&mut endpoint, &mut mem, &mut irq),
        G1StepOutcome::Fault {
            request: g1_move(base, false),
            fault: G1Fault::UnsupportedDirection,
        }
    );
    assert_eq!((endpoint.commit_calls, mem.writes), (0, 0));
    assert!(!dma.busy(Channel::Drive));
    assert_eq!((dma.read(SB_GDEN), irq.read(SB_ISTNRM)), (Some(0), Some(0)));

    // Mid-transfer endpoint fault stops before mutating unit 2.
    start_g1(&mut dma, &mut irq, base, 64, true);
    assert!(matches!(
        dma.g1_step(&mut endpoint, &mut mem, &mut irq),
        G1StepOutcome::Committed { .. }
    ));
    endpoint.forced_fault = Some(G1Fault::EndpointFault);
    assert_eq!(
        dma.g1_step(&mut endpoint, &mut mem, &mut irq),
        G1StepOutcome::Fault {
            request: g1_move(base + 32, true),
            fault: G1Fault::EndpointFault,
        }
    );
    assert_eq!(endpoint.commit_calls, 1);
    assert_eq!(mem.slice(base + 32, 32), vec![SENTINEL; 32]);
    assert!(!dma.busy(Channel::Drive));
    assert_eq!(irq.read(SB_ISTNRM), Some(0));
}

#[test]
fn memory_fault_aborts_before_endpoint_commit_in_both_directions() {
    let base = 0x0C02_0000;
    let mut dma = BusDma::default();
    let mut irq = Interrupts::default();
    let mut mem = SparseMemory::new();
    open_g1(&mut dma, &mut irq, 0x40, 0x7F);

    // Device-to-memory write fault must not advance endpoint cursor.
    let mut endpoint = SyntheticEndpoint::new(vec![0x55; 64], 100);
    mem.fail_write = Some(G1Fault::MemoryFault);
    start_g1(&mut dma, &mut irq, base, 32, true);
    assert_eq!(
        dma.g1_step(&mut endpoint, &mut mem, &mut irq),
        G1StepOutcome::Fault {
            request: g1_move(base, true),
            fault: G1Fault::MemoryFault,
        }
    );
    assert_eq!((endpoint.commit_calls, endpoint.cursor), (0, 0));
    assert_eq!(dma.read(SB_GDLEND), Some(0));
    assert!(!dma.busy(Channel::Drive));

    // Memory-to-device read fault must not deliver data; retry succeeds once.
    mem.fail_write = None;
    mem.fill(base, 32, 0x3C);
    endpoint.allow_writes = true;
    mem.fail_read = Some(G1Fault::MemoryFault);
    start_g1(&mut dma, &mut irq, base, 32, false);
    assert_eq!(
        dma.g1_step(&mut endpoint, &mut mem, &mut irq),
        G1StepOutcome::Fault {
            request: g1_move(base, false),
            fault: G1Fault::MemoryFault,
        }
    );
    assert_eq!(endpoint.commit_calls, 0);
    assert!(endpoint.written.is_empty());

    mem.fail_read = None;
    start_g1(&mut dma, &mut irq, base, 32, false);
    assert_eq!(
        dma.g1_step(&mut endpoint, &mut mem, &mut irq),
        G1StepOutcome::Committed {
            request: g1_move(base, false),
            valid_bytes: 32,
            transfer_ticks: 100,
            state: G1TransferState::Completed,
        }
    );
    assert_eq!(endpoint.commit_calls, 1);
    assert_eq!(endpoint.written, vec![0x3C; 32]);
}

#[test]
fn gdapro_bounds_helpers_and_boundary_overrun() {
    let closed = ProtectionRange::CLOSED;
    assert!(closed.is_empty());
    assert!(!closed.contains_main(0x0C00_0000));

    let naomi_32m = ProtectionRange::from_raw(ProtectionRange::encode(GDAPRO_KEY, 0x40, 0x5F));
    assert!(!naomi_32m.is_empty());
    assert_eq!((naomi_32m.first_mib(), naomi_32m.last_mib()), (0x40, 0x5F));
    assert!(naomi_32m.contains_main(0x0C00_0000));
    assert!(naomi_32m.contains_main(0x0DFF_FFFF));
    assert!(naomi_32m.contains_main_unit(0x0DFF_FFE0));
    assert!(!naomi_32m.contains_main(0x0E00_0000));
    assert!(!naomi_32m.contains_main_span(0x0DFF_FFE0, 64));
    assert!(!naomi_32m.contains_main_span(0x0C00_0000, 0));

    // Crossing a 1 MiB boundary during progression raises G1_DMA_OVERRUN.
    let mut dma = BusDma::default();
    let mut irq = Interrupts::default();
    let mut mem = SparseMemory::new();
    let edge = 0x0C0F_FFE0;
    mem.fill(edge, 64, SENTINEL);
    open_g1(&mut dma, &mut irq, 0x40, 0x40);
    start_g1(&mut dma, &mut irq, edge, 64, true);
    let mut endpoint = SyntheticEndpoint::new(vec![0x77; 64], 50);
    assert_eq!(
        dma.g1_step(&mut endpoint, &mut mem, &mut irq),
        G1StepOutcome::Committed {
            request: g1_move(edge, true),
            valid_bytes: 32,
            transfer_ticks: 50,
            state: G1TransferState::Overrun,
        }
    );
    assert_eq!(irq.read(SB_ISTERR), Some(1 << error::G1_DMA_OVERRUN));
    assert!(!dma.busy(Channel::Drive));
    assert_eq!(mem.slice(edge + 32, 32), vec![SENTINEL; 32]);
}

#[test]
fn mid_transfer_gdapro_tightening_faults_before_mutation() {
    let mut dma = BusDma::default();
    let mut irq = Interrupts::default();
    let mut mem = SparseMemory::new();
    let base = 0x0C00_0000;
    mem.fill(base, 64, SENTINEL);

    // Wrong key must leave protection closed.
    dma.write(
        SB_GDAPRO,
        ProtectionRange::encode(0x1234, 0x40, 0x40),
        &mut irq,
    );
    assert_eq!(dma.protection(Channel::Drive), ProtectionRange::CLOSED);

    open_g1(&mut dma, &mut irq, 0x40, 0x40);
    start_g1(&mut dma, &mut irq, base, 64, true);
    let mut endpoint = SyntheticEndpoint::new(vec![0x77; 64], 50);
    assert!(matches!(
        dma.g1_step(&mut endpoint, &mut mem, &mut irq),
        G1StepOutcome::Committed {
            state: G1TransferState::InProgress,
            ..
        }
    ));

    // Close SB_GDAPRO before unit 2 runs.
    open_g1(&mut dma, &mut irq, 0x7F, 0x00);
    assert_eq!(
        dma.g1_readiness(&endpoint),
        G1Poll::Fault {
            request: g1_move(base + 32, true),
            fault: G1Fault::ProtectionOverrun,
        }
    );
    assert_eq!(
        dma.g1_step(&mut endpoint, &mut mem, &mut irq),
        G1StepOutcome::Fault {
            request: g1_move(base + 32, true),
            fault: G1Fault::ProtectionOverrun,
        }
    );
    assert_eq!(endpoint.commit_calls, 1);
    assert_eq!(mem.slice(base + 32, 32), vec![SENTINEL; 32]);
    assert_eq!(irq.read(SB_ISTERR), Some(1 << error::G1_DMA_OVERRUN));
    assert!(!dma.busy(Channel::Drive));
    assert_eq!(dma.read(SB_GDEN), Some(0));
}

#[test]
fn g1_cycle_registers_and_system_mode_semantics() {
    let mut timing = G1Timing::with_system_mode(0x0000_0005);
    assert_eq!(timing.read(SB_G1SYSM), Some(0x0000_0005));
    assert_eq!(timing.system_mode(), 0x0000_0005);

    // SB_G1SYSM is read-only: program writes are recognised and ignored.
    assert!(timing.write(SB_G1SYSM, 0xFFFF_FFFF));
    assert_eq!(timing.read(SB_G1SYSM), Some(0x0000_0005));
    timing.set_system_mode(0x0000_000A);
    assert_eq!(timing.read(SB_G1SYSM), Some(0x0000_000A));

    let cases = [
        (SB_G1RRC, G1Target::Rom, true, 0xDEAD_1122u32, 0x1122u16),
        (SB_G1RWC, G1Target::Rom, false, 0xBEEF_3344, 0x3344),
        (SB_G1FRC, G1Target::Flash, true, 0xCAFE_5566, 0x5566),
        (SB_G1FWC, G1Target::Flash, false, 0xFACE_7788, 0x7788),
        (SB_G1CRC, G1Target::Pio, true, 0x1234_99AA, 0x99AA),
        (SB_G1CWC, G1Target::Pio, false, 0x5678_BBCC, 0xBBCC),
        (SB_G1GDRC, G1Target::Dma, true, 0x9ABC_DDEE, 0xDDEE),
        (SB_G1GDWC, G1Target::Dma, false, 0xDEF0_FF01, 0xFF01),
    ];
    for (offset, target, is_read, raw, expected) in cases {
        assert!(timing.write(offset, raw));
        assert_eq!(timing.read(offset), None, "offset {offset:x} is write-only");
        let observed = if is_read {
            timing.read_cycle(target)
        } else {
            timing.write_cycle(target)
        };
        assert_eq!(observed, expected, "offset {offset:x}");
    }

    assert!(!timing.iordy_enabled());
    assert!(timing.write(SB_G1CRDYC, 0x0000_0003));
    assert_eq!(timing.read(SB_G1CRDYC), None);
    assert_eq!(timing.ready_control(), 0x0000_0003);
    assert!(timing.iordy_enabled());

    for other in [SB_GDSTAR, SB_GDAPRO, SB_GDSTARD, SB_GDLEND] {
        assert!(!timing.write(other, 0x1234_5678));
        assert_eq!(timing.read(other), None);
    }

    // BusDma itself still leaves 0x080..=0x0B4 unmapped, preserving DC behavior.
    let dma = BusDma::default();
    for offset in [
        SB_G1RRC, SB_G1RWC, SB_G1FRC, SB_G1FWC, SB_G1CRC, SB_G1CWC, SB_G1GDRC, SB_G1GDWC,
        SB_G1SYSM, SB_G1CRDYC,
    ] {
        assert_eq!(dma.read(offset), None);
    }
}

#[test]
fn parameterized_reachability_dreamcast_vs_naomi() {
    let mut dma = BusDma::default();
    let mut irq = Interrupts::default();

    assert!(dma.allows_memory(Channel::Drive, 0x009F_FFE0));
    assert!(!dma.allows_memory(Channel::Drive, 0x00A0_0000));
    assert!(dma.allows_memory(Channel::Drive, 0x047F_FFE0));
    assert!(!dma.allows_memory(Channel::Drive, 0x0480_0000));

    assert!(dma.allows_memory_with(Channel::Drive, 0x00FF_FFE0, &Reachability::NAOMI));
    assert!(dma.allows_memory_with(Channel::Drive, 0x04FF_FFE0, &Reachability::NAOMI));
    assert!(dma.allows_memory_with(Channel::Drive, 0x05FF_FFE0, &Reachability::NAOMI));
    assert!(!dma.allows_memory_with(Channel::Drive, 0x0800_0000, &Reachability::NAOMI));

    // Default Dreamcast write rejects 0x0480_0000; NAOMI reachability accepts it.
    dma.write(SB_GDSTAR, 0x0480_0000, &mut irq);
    assert_eq!(irq.read(SB_ISTERR), Some(1 << error::G1_ILLEGAL_ADDRESS));
    irq.write(SB_ISTERR, u32::MAX);
    dma.write_with_reachability(SB_GDSTAR, 0x0480_0000, &Reachability::NAOMI, &mut irq);
    assert_eq!(irq.read(SB_ISTERR), Some(0));

    // Interrupt-triggered Graphics DMA targeting upper 8 MiB of 16 MiB VRAM.
    for (offset, value) in [
        (0x880, 0x6702_405F),
        (0x804, 0x0C00_0000),
        (0x800, 0x04FF_FE00),
        (0x808, 0x40),
        (0x810, 1),
        (0x814, 1),
    ] {
        dma.write_with_reachability(offset, value, &Reachability::NAOMI, &mut irq);
    }
    assert_eq!(irq.read(SB_ISTERR), Some(0));
    assert!(dma.write_select(SB_PDTNRM, 1 << normal::VBLANK_IN));
    dma.interrupted_with_reachability([1 << normal::VBLANK_IN, 0], &Reachability::NAOMI, &mut irq);
    assert!(dma.busy(Channel::Graphics));
    assert_eq!(irq.read(SB_ISTERR), Some(0));
    assert!(dma.is_valid());
}

#[test]
fn non_main_reachability_is_rechecked_before_every_unit() {
    let mut dma = BusDma::default();
    let mut irq = Interrupts::default();
    let mut mem = SparseMemory::new();
    let edge = 0x07FF_FFE0;
    mem.fill(edge, 64, SENTINEL);

    for (offset, value) in [
        (SB_GDSTAR, edge),
        (SB_GDLEN, 64),
        (SB_GDDIR, 1),
        (SB_GDEN, 1),
        (SB_GDST, 1),
    ] {
        dma.write_with_reachability(offset, value, &Reachability::NAOMI, &mut irq);
    }
    assert_eq!(irq.read(SB_ISTERR), Some(0));
    let payload: Vec<u8> = (0u8..64).map(|i| i.wrapping_add(0x10)).collect();
    let mut endpoint = SyntheticEndpoint::new(payload.clone(), 64);

    // First unit at 0x07FF_FFE0 is legal under NAOMI and commits once.
    assert_eq!(
        dma.g1_step_with(&mut endpoint, &mut mem, &Reachability::NAOMI, &mut irq),
        G1StepOutcome::Committed {
            request: g1_move(edge, true),
            valid_bytes: 32,
            transfer_ticks: 64,
            state: G1TransferState::InProgress,
        }
    );
    assert_eq!(mem.slice(edge, 32), payload[0..32]);

    // Second unit at 0x0800_0000 leaves NAOMI reachability and faults before mutation.
    assert_eq!(
        dma.g1_readiness_with(&endpoint, &Reachability::NAOMI),
        G1Poll::Fault {
            request: g1_move(0x0800_0000, true),
            fault: G1Fault::IllegalAddress,
        }
    );
    assert_eq!(
        dma.g1_step_with(&mut endpoint, &mut mem, &Reachability::NAOMI, &mut irq),
        G1StepOutcome::Fault {
            request: g1_move(0x0800_0000, true),
            fault: G1Fault::IllegalAddress,
        }
    );
    assert_eq!(mem.slice(0x0800_0000, 32), vec![SENTINEL; 32]);
    assert_eq!((endpoint.commit_calls, endpoint.cursor), (1, 32));
    assert_eq!(irq.read(SB_ISTERR), Some(1 << error::G1_ILLEGAL_ADDRESS));
    assert!(!dma.busy(Channel::Drive));
    assert_eq!(dma.read(SB_GDEN), Some(0));
}

#[test]
fn g1_progress_retains_programmed_total_when_stopped_before_first_commit() {
    let mut dma = BusDma::default();
    let mut irq = Interrupts::default();
    let base = 0x0C00_2000;
    assert_eq!(dma.g1_progress().total_bytes, 0);

    open_g1(&mut dma, &mut irq, 0x40, 0x7F);
    start_g1(&mut dma, &mut irq, base, 64, true);
    assert_eq!(dma.g1_progress().total_bytes, 64);

    // Disable before any unit commits: total_bytes stays 64, remaining clears to 0.
    dma.write(SB_GDEN, 0, &mut irq);
    assert_eq!(
        dma.g1_progress(),
        G1Progress {
            enabled: false,
            busy: false,
            to_memory: true,
            start_address: base,
            current_address: base,
            total_bytes: 64,
            moved_bytes: 0,
            remaining_bytes: 0,
        }
    );
}
