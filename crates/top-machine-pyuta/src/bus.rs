// SPDX-License-Identifier: MPL-2.0
//! One transaction per external byte, bit or control strobe. The CPU
//! supplies the pins, the board supplies data and the sampled READY line.

use top_bus::{
    Apply, Class, CycleKind, CycleReq, CycleStatus, Event, ProbeEvent, RecordPhase, Reservation,
    SampleAt, SourceId, Timing, Transaction,
};
use top_core::{ArbiterId, Exec, Execution};
use top_pyuta::Select;
use top_time::Time;
use top_tms9995::{Access, Boundary, Cycle, Lines, Phase, Tms9995};

use crate::{Board, CPU_TICKS, Machine, PSG_TICKS};

const MEMORY: u16 = 1;
/// The target of external CRU strobes in the observer's apply stream.
pub const CRU: u16 = 2;
const CONTROL: u16 = 3;
const VIDEO_INT: u16 = 4;
const MASTER: u8 = 0;

fn external(access: Access) -> bool {
    !matches!(
        access,
        Access::Internal { .. } | Access::Cru { internal: true, .. }
    )
}

fn acceptance(release: u64) -> u64 {
    (release + CPU_TICKS / 2).next_multiple_of(CPU_TICKS)
}

fn grant(access: Access, at: u64) -> Transaction {
    let effect = at + CPU_TICKS;
    let (target, kind, addr, data) = match access {
        Access::Read { address, iaq } => (
            MEMORY,
            if iaq {
                CycleKind::Fetch
            } else {
                CycleKind::Read
            },
            address,
            0,
        ),
        Access::Write { address, data } => (MEMORY, CycleKind::Write, address, data),
        Access::Cru { bit, output, .. } => (
            CRU,
            if output.is_some() {
                CycleKind::IoWrite
            } else {
                CycleKind::IoRead
            },
            bit,
            u8::from(output.unwrap_or(false)),
        ),
        Access::External(code) => (CONTROL, CycleKind::IoWrite, 0, code as u8),
        Access::Internal { .. } => unreachable!(),
    };
    let end = match access {
        Access::Write {
            address: 0xe200, ..
        } => acceptance(Board::ready_deadline(effect)),
        Access::Cru { .. } | Access::External(_) => effect + CPU_TICKS,
        _ => effect,
    };
    let [a, b, c, d, ..] = (at / CPU_TICKS).to_le_bytes();
    let mut record = Transaction::posted(CycleReq {
        master: MASTER,
        seq: u32::from_le_bytes([a, b, c, d]),
        kind,
        addr: u32::from(addr),
        data: u32::from(data),
        request: Time::md(at),
        ..CycleReq::default()
    });
    let timing = Timing {
        grant: at,
        sample: SampleAt::None,
        effect: Some(effect),
        end: Some(end),
    };
    let charge = u32::try_from((end - at) / CPU_TICKS).expect("one strobe");
    assert!(record.grant(target, timing, charge));
    record
}

impl Machine {
    pub(crate) fn trace_int<X: Exec>(&self, exec: &mut Execution<'_, X>, before: bool, at: u64) {
        let asserted = self.video.irq_asserted();
        if X::OBSERVED && asserted != before {
            exec.apply(
                VIDEO_INT,
                &Apply {
                    source: SourceId::Device(VIDEO_INT),
                    class: Class::Change,
                    at: Time::md(at),
                    order: 0,
                    addr: 0,
                    written: u32::from(asserted),
                    sampled: 0,
                    status: CycleStatus::Ok,
                },
            );
        }
    }

    pub(crate) fn clock<X: Exec>(&mut self, exec: &mut Execution<'_, X>) {
        let at = self.next_clock;
        if X::OBSERVED && self.cpu.starting_instruction() {
            exec.probe(&ProbeEvent::Insn {
                master: MASTER,
                pc: u32::from(self.cpu.registers().pc),
                at,
            });
        }
        let int = self.video.irq_asserted();
        let record = &mut self.transaction;
        let boundary = self.cpu.clock(Lines::default(), |cycle| {
            let reply = self.board.respond(cycle, &mut self.sound, |port| {
                self.video
                    .access(at, port, |_| {})
                    .expect("raster at CLKOUT")
            });
            if let Cycle::Bus {
                access,
                phase: Phase::Start,
            } = cycle
                && external(access)
            {
                let status = if matches!(
                    self.board.decode(access),
                    Select::OpenBus | Select::ExternalCru
                ) {
                    CycleStatus::OpenBus
                } else {
                    CycleStatus::Ok
                };
                apply(exec, record, at, reply.data, status);
            }
            reply
        });
        self.trace_int(exec, int, at);
        if self.transaction.timing().end == Some(at) {
            retire(exec, &mut self.transaction);
        }
        if let Some(done) = boundary {
            exec.note_commit(MASTER, at);
            exec.count(|c| c.masters[usize::from(MASTER)].steps += 1);
            if X::OBSERVED {
                let event = match done {
                    Boundary::Instruction(_) => ProbeEvent::InsnEnd { master: MASTER, at },
                    Boundary::Interrupt(_) => ProbeEvent::HandlerEntry {
                        master: MASTER,
                        pc: u32::from(self.cpu.registers().pc),
                        at,
                    },
                };
                exec.probe(&event);
            }
        }
        if let Some((access, Phase::Start)) = self.cpu.next_transfer()
            && external(access)
        {
            debug_assert_eq!(self.transaction.phase(), RecordPhase::Idle);
            self.transaction = grant(access, at);
            exec.reserve(
                0,
                &Reservation {
                    master: MASTER,
                    seq: self.transaction.req().seq,
                    grant: Time::md(at),
                    end: self.transaction.timing().end.map(Time::md),
                },
            );
            exec.count(|c| {
                c.masters[usize::from(MASTER)].cycles += 1;
                c.masters[usize::from(MASTER)].grants += 1;
                c.buses[ArbiterId::Main as usize].grants += 1;
            });
        }
        self.next_clock += CPU_TICKS;
    }
}

fn apply<X: Exec>(
    exec: &mut Execution<'_, X>,
    record: &mut Transaction,
    at: u64,
    data: u8,
    status: CycleStatus,
) {
    let req = *record.req();
    let write = req.kind.is_write();
    let sampled = if write { req.data } else { u32::from(data) };
    debug_assert_eq!(record.pending_effect(), Some(at));
    assert!(record.apply_effect(sampled, status));
    if X::OBSERVED {
        exec.apply(
            record.target(),
            &Apply {
                source: SourceId::Master(MASTER),
                class: if write { Class::Change } else { Class::Sample },
                at: Time::md(at),
                order: MASTER,
                addr: req.addr,
                written: req.data,
                sampled,
                status,
            },
        );
        exec.probe(&ProbeEvent::AfterWithStatus {
            master: MASTER,
            addr: req.addr,
            size: req.size,
            pc: None,
            data: sampled,
            kind: req.kind,
            status,
            at,
        });
    }
}

fn retire<X: Exec>(exec: &mut Execution<'_, X>, record: &mut Transaction) {
    let req = *record.req();
    let target = record.target();
    let cycle = record.retire().expect("one effect before retirement");
    exec.event(
        MASTER,
        &Event::Cycle {
            seq: req.seq,
            target,
            kind: req.kind,
            addr: req.addr,
            data: cycle.data,
            status: cycle.status,
            request: req.request.edge,
            grant: cycle.grant,
            effect: cycle.effect,
            end: cycle.end,
        },
    );
}

/// Reconstruct the exact grant and (only on a continued strobe) receipt.
/// The saved transaction is never trusted to supply a new deadline.
pub(crate) fn valid(
    cpu: &Tms9995,
    clock: u64,
    record: &Transaction,
    release: u64,
    data: u8,
) -> bool {
    let last = clock - CPU_TICKS;
    if last == 0 {
        return cpu == &Tms9995::power_on(crate::CPU)
            && *record == Transaction::default()
            && release == 0
            && data == 0;
    }
    if cpu.automatic_wait() || release > last + 32 * PSG_TICKS {
        return false;
    }
    let sound_start = release
        .saturating_sub(32 * PSG_TICKS)
        .next_multiple_of(CPU_TICKS);
    if release != 0
        && (sound_start == 0 || sound_start > last || Board::ready_deadline(sound_start) != release)
    {
        return false;
    }
    let pins = cpu.next_transfer().filter(|(access, _)| external(*access));
    let busy = acceptance(release) >= clock && release != 0;
    match pins {
        None => !busy && *record == Transaction::default(),
        Some((access, Phase::Start)) => !busy && *record == grant(access, last),
        Some((access, Phase::Continue)) => {
            let (effect, status) = match access {
                Access::Write {
                    address: 0xe200, ..
                } if busy => (sound_start, CycleStatus::Ok),
                Access::Cru { .. } if !busy => (last, CycleStatus::OpenBus),
                Access::External(_) if !busy => (last, CycleStatus::Ok),
                _ => return false,
            };
            if effect < CPU_TICKS || data != 0 {
                return false;
            }
            let mut expected = grant(access, effect - CPU_TICKS);
            expected.apply_effect(expected.req().data, status) && expected == *record
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_tms9995::Reply;

    #[test]
    fn no_data_or_reset_vector_grant_before_first_clock() {
        let mut cpu = Tms9995::power_on(crate::CPU);
        assert!(valid(&cpu, CPU_TICKS, &Transaction::default(), 0, 0));
        assert!(!valid(&cpu, CPU_TICKS, &Transaction::default(), 0, 1));
        let boundary = cpu.clock(Lines::default(), |cycle| {
            assert_eq!(cycle, Cycle::Release);
            Reply {
                ready: false,
                data: 0,
            }
        });
        assert_eq!(boundary, None);
        let (access, _) = cpu.next_transfer().unwrap();
        assert!(!valid(&cpu, CPU_TICKS, &grant(access, 0), 0, 0));
        assert!(valid(&cpu, 2 * CPU_TICKS, &grant(access, CPU_TICKS), 0, 0));
    }
}
