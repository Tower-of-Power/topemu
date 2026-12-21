// SPDX-License-Identifier: MPL-2.0
//! Atari Lynx guest diagnostic rules (#437, ADR-0027 §12.2).
//!
//! 1. After Phase 7, CPUSLEEP must still be active, Mikey's timer/UART IRQ
//!    enable mask must be zero, and both Suzy busy bits (SPRSYS.7/.0) clear.
//!    A CPUSLEEP strobe that Mikey declines does not count.
//! 2. Compare each actual Suzy pixel store with the live VIDBAS or COLLBAS
//!    selected by that store. Its physical address must be in the linear
//!    interval [base, base + 8160). An address wrapped through $FFFF lies
//!    outside that interval. SCB collision/EVERON depository writes are
//!    separate from pixel stores and have no draw-buffer bound.
//! 3. On the real Microwire pins report CS falling mid-command or mid-write,
//!    completion of a WRITE payload or ERASE command while EWDS-locked, or a
//!    DI-high rising CLK while CS is high and the idle parser is still busy.
//!    Leading zeroes, early termination of READ, Ready/Busy polls, and the
//!    model's unsupported WRAL/ERAL no-ops are not violations.
//! 4. A `StackPush` strobe at $0100 wraps S from $00 to $FF. A `StackPull` at the
//!    same address wraps S from $FF to $00. The microcycle role excludes
//!    ordinary page-one access, TXS and reset dummy cycles.
//! 5. A consumed CPU read of $FC52–$FC55, $FC60–$FC63 or $FC6C–$FC6F when
//!    mapped to Suzy and SPRSYS.7 is set at the transfer is premature.
//! 6. Starting at an observed SPRGO.0 strobe, count SCB begins, including
//!    skipped descriptors. Report the first repeated address or 1,025th
//!    begin within the run. Completion, cancellation or another SPRGO
//!    discards that run's visited set.
//! 7. Track each physical DRAM byte from a known power-on cut, counting BLL
//!    payload bytes and actual CPU, Suzy and host writes as initialisation.
//!    Report a consumed CPU, Suzy or LCD DMA byte before its first write.
//!    Discarded CPU reads, boot ROM reads, and refresh-only cycles do not
//!    count. Disable the rule after a history gap until the next power cycle.
//! 8. Report SERCTL.3 changing from clear to set on an actual UART transition
//!    (hardware or software baud clock). The RX pipeline has already lost a
//!    byte at that edge. Reading SERDAT or clearing errors later cannot undo it.
//!
//! Only retained passes publish findings. The write map, SCB identity and
//! report-once bits are observer state and never enter a machine save or hash.

use alloc::{boxed::Box, collections::BTreeSet, vec, vec::Vec};
use core::ops::Range;

use top_core::{
    Apply,
    lynx::{lynx_guest_trace as trace, lynx_scb_trace as scb},
};
use top_host_api::guest::{
    GuestAccess, GuestCpu, GuestDetail, GuestDiagnostic, GuestDiagnosticKind as Kind, GuestLatch,
    LynxEepromViolation as Eeprom, LynxEvidence as Evidence, LynxRamReader as Reader,
};

const DRAW_BYTES: u32 = 160 * 102 / 2;
const MAX_SCBS: u16 = 1024;

#[derive(Clone, Debug, Default)]
pub(super) struct LynxGuest {
    latch: GuestLatch,
    dram: Option<Box<[u64]>>,
    chain: Option<Chain>,
    found: Vec<GuestDiagnostic>,
    delivered: usize,
}

#[derive(Clone, Debug)]
struct Chain {
    first: u16,
    visited: BTreeSet<u16>,
}

impl LynxGuest {
    pub(super) const fn ram_armed(&self) -> bool {
        self.dram.is_some()
    }

    pub(super) fn power_on(&mut self, loaded: Range<usize>) {
        self.dram = Some(vec![0; 65_536 / 64].into_boxed_slice());
        self.chain = None;
        for address in loaded {
            self.write_dram(u16::try_from(address).expect("direct load range lies in DRAM"));
        }
    }

    pub(super) fn forget_timeline(&mut self) {
        *self = Self::default();
    }

    pub(super) fn write_dram(&mut self, address: u16) {
        if let Some(dram) = &mut self.dram {
            dram[usize::from(address / 64)] |= 1 << (address % 64);
        }
    }

    pub(super) fn found(&self) -> &[GuestDiagnostic] {
        &self.found
    }

    pub(super) fn take(&mut self) -> Vec<GuestDiagnostic> {
        let pending = self.found[self.delivered..].to_vec();
        self.delivered = self.found.len();
        pending
    }

    pub(super) fn clear(&mut self) {
        self.found.clear();
        self.delivered = 0;
        self.latch = GuestLatch::default();
    }

    pub(super) fn end_chain(&mut self) {
        self.chain = None;
    }

    pub(super) fn scb(&mut self, event: &Apply) {
        let [lo, hi, strobe, _] = event.addr.to_le_bytes();
        let address = u16::from_le_bytes([lo, hi]);
        if event.order == scb::SPRGO {
            self.chain = (strobe & 1 != 0 && address >= 0x100).then(|| Chain {
                first: address,
                visited: BTreeSet::new(),
            });
        } else if event.order == scb::BEGIN
            && let Some(chain) = &mut self.chain
        {
            let count = u16::try_from(chain.visited.len()).expect("SCB count is bounded") + 1;
            let repeated = !chain.visited.insert(address);
            if repeated || count > MAX_SCBS {
                let evidence = Evidence::Scb {
                    first: chain.first,
                    count,
                    repeated,
                };
                self.end_chain();
                self.emit(Kind::LynxScbChain, GuestAccess::Read, event, None, evidence);
            }
        }
    }

    fn read_dram(&mut self, event: &Apply, address: u16, pc: Option<u16>, value: u8) {
        if self
            .dram
            .as_ref()
            .is_none_or(|dram| dram[usize::from(address / 64)] & (1 << (address % 64)) != 0)
        {
            return;
        }
        let (source, pc) = match event.sampled {
            1 => (Reader::Suzy, None),
            2 => (Reader::Lcd, None),
            _ if event.order == trace::DRAM_FETCH => (Reader::Cpu, Some(address)),
            _ => (Reader::Cpu, pc),
        };
        let access = if event.order == trace::DRAM_FETCH {
            GuestAccess::Fetch
        } else {
            GuestAccess::Read
        };
        self.emit(
            Kind::LynxUninitialisedRam,
            access,
            event,
            pc,
            Evidence::Ram { source, value },
        );
    }

    #[allow(clippy::too_many_lines)] // Dispatch table covering all Lynx guest Apply trace tags.
    pub(super) fn apply(&mut self, event: &Apply, pc: Option<u16>) {
        let [lo, hi, _, _] = event.addr.to_le_bytes();
        let address = u16::from_le_bytes([lo, hi]);
        let value = event.written.to_le_bytes()[0];
        let (kind, access, pc, evidence) = match event.order {
            trace::POWER => {
                self.power_on(
                    usize::try_from(event.addr).expect("DRAM start")
                        ..usize::try_from(event.written).expect("DRAM end"),
                );
                return;
            }
            trace::SLEEP => (
                Kind::LynxSleepDeadlock,
                GuestAccess::Write,
                None,
                Evidence::Sleep,
            ),
            trace::VIDEO_WRITE | trace::COLLISION_WRITE => {
                if event.addr >= event.sampled && event.addr < event.sampled + DRAW_BYTES {
                    return;
                }
                let [lo, hi, ..] = event.sampled.to_le_bytes();
                let evidence = Evidence::Draw {
                    base: u16::from_le_bytes([lo, hi]),
                    collision: event.order == trace::COLLISION_WRITE,
                    value,
                };
                (
                    Kind::LynxDrawBufferOverrun,
                    GuestAccess::Write,
                    None,
                    evidence,
                )
            }
            trace::EEPROM => {
                let reason = match value {
                    0 => Eeprom::CommandAborted,
                    1 => Eeprom::WriteAborted,
                    2 => Eeprom::WriteProtected,
                    3 => Eeprom::BusyStart,
                    _ => return,
                };
                let [remaining, write, ..] = event.sampled.to_le_bytes();
                let access = if write == 0 {
                    GuestAccess::Read
                } else {
                    GuestAccess::Write
                };
                (
                    Kind::LynxEepromProtocol,
                    access,
                    pc,
                    Evidence::Eeprom { reason, remaining },
                )
            }
            trace::PUSH_WRAP | trace::PULL_WRAP => {
                let (access, before, after) = if event.order == trace::PUSH_WRAP {
                    (GuestAccess::Write, 0, 0xff)
                } else {
                    (GuestAccess::Read, 0xff, 0)
                };
                (
                    Kind::LynxStackWrap,
                    access,
                    pc,
                    Evidence::Stack { before, after },
                )
            }
            trace::MATH_READ => {
                let [lo, hi, status, _] = event.sampled.to_le_bytes();
                let evidence = Evidence::Math {
                    status,
                    remaining: u16::from_le_bytes([lo, hi]),
                    value,
                };
                (Kind::LynxMathResultBusy, GuestAccess::Read, pc, evidence)
            }
            trace::DRAM_WRITE => {
                self.write_dram(address);
                return;
            }
            trace::DRAM_READ | trace::DRAM_FETCH => {
                self.read_dram(event, address, pc, value);
                return;
            }
            trace::UART_OVERRUN => (
                Kind::LynxUartOverrun,
                GuestAccess::Read,
                pc.filter(|_| event.sampled != 0),
                Evidence::Uart { status: value },
            ),
            _ => return,
        };
        self.emit(kind, access, event, pc, evidence);
    }

    fn emit(
        &mut self,
        kind: Kind,
        access: GuestAccess,
        event: &Apply,
        pc: Option<u16>,
        evidence: Evidence,
    ) {
        if self.latch.fire(kind) {
            self.found.push(GuestDiagnostic {
                kind,
                cpu: GuestCpu::M65SC02,
                access,
                address: event.addr,
                at: event.at.edge,
                cause: None,
                detail: GuestDetail::Lynx { pc, evidence },
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::lynx::{LynxCollectorFlags, LynxSharedObserver};
    use super::*;
    use top_core::{ApplyClass, CycleStatus, Observer, Rewind, SourceId, Time};
    use top_host_api::guest::{PromptContext, notice, prompt};

    fn sleep_event() -> Apply {
        Apply {
            source: SourceId::Device(0),
            class: ApplyClass::Change,
            at: Time::lynx(123),
            order: trace::SLEEP,
            addr: 0xfd91,
            written: 0,
            sampled: 0,
            status: CycleStatus::Ok,
        }
    }

    #[test]
    fn sleep_deadlock_apply_produces_notice_prompt_and_latches_once() {
        let mut obs = LynxSharedObserver::new(false);
        obs.set_collectors(LynxCollectorFlags::GUEST_DIAGNOSTICS);
        let event = sleep_event();

        obs.apply(trace::RESOURCE, &event);
        let found = obs.take_guest();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].kind, Kind::LynxSleepDeadlock);
        assert_eq!(found[0].cpu, GuestCpu::M65SC02);
        assert_eq!(found[0].access, GuestAccess::Write);
        assert_eq!(found[0].address, 0xfd91);
        assert_eq!(found[0].at, 123);
        assert_eq!(
            found[0].detail,
            GuestDetail::Lynx {
                pc: None,
                evidence: Evidence::Sleep,
            }
        );
        assert_eq!(notice(&found[0]).title, "CPU asleep with no wake source");
        let text = prompt(
            &found[0],
            &PromptContext {
                rom_sha1: None,
                symbol: &|_, _| None,
            },
        );
        assert!(text.contains("lynx-sleep-deadlock"));
        assert!(text.contains("$FD91"));

        // Report-once latch suppresses duplicate SLEEP events.
        obs.apply(trace::RESOURCE, &event);
        assert!(obs.take_guest().is_empty());
    }

    #[test]
    fn sleep_deadlock_negative_non_sleep_and_rewind_rollback() {
        let mut obs = LynxSharedObserver::new(false);
        obs.set_collectors(LynxCollectorFlags::GUEST_DIAGNOSTICS);

        let non_sleep = Apply {
            source: SourceId::Device(0),
            class: ApplyClass::Change,
            at: Time::lynx(10),
            order: trace::POWER,
            addr: 0,
            written: 0x0200,
            sampled: 0,
            status: CycleStatus::Ok,
        };
        obs.apply(trace::RESOURCE, &non_sleep);
        assert!(obs.take_guest().is_empty());

        let mark = obs.mark();
        obs.apply(trace::RESOURCE, &sleep_event());
        obs.rewind(&mark);
        assert!(obs.take_guest().is_empty());
    }
}
