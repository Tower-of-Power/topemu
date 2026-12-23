// SPDX-License-Identifier: MPL-2.0
//! Guest-fault detector of the Neo Geo Pocket and Pocket Color.
//!
//! Host-only metadata fed by the debugger's observer. It exists only while the detectors
//! run, reads the machine only between runs and never changes it, so it is outside
//! savestates, state hashes and the Play path.
//!
//! # Rule: the watchdog ran out
//!
//! 1. The TMP95C061 raises `INTWD` when the program does not write `$4E` to `WDCR` (`$6F`)
//!    within the period that `WDMOD` (`$6E`) selects, and also resets the console when
//!    `WDMOD` bit 1 is set (`crates/top-core/src/ngp/mcu.rs`, item 13, `official`). The exact
//!    length of the periods on the console is U-1316.
//! 2. The collector takes the deadline from the machine before each run and follows the
//!    writes to both registers inside it. A write on the deadline is too late, as in the
//!    controller.
//! 3. A passed deadline alone is not reported, because a standby mode stops the count and the
//!    observer does not see that. The finding needs the CPU to arrive at the handler that
//!    entry `$FFFF24` (`INTWD`) or `$FFFF00` (reset) of the interrupt table names.

use alloc::vec::Vec;
use top_core::{CycleKind, ProbeEvent, ngp::mcu::view::McuView};
use top_host_api::{
    GuestFaultsView,
    guest::{GuestAccess, GuestCause, GuestCpu, GuestDetail, GuestDiagnostic, GuestDiagnosticKind},
};

const WDMOD: u32 = 0x6e;
const WDCR: u32 = 0x6f;
const ENABLE: u8 = 0x80;
const RESET_DRIVE: u8 = 2;
const RESTART: u8 = 0x4e;
const DISABLE: u8 = 0xb1;

/// A deadline that passed. The CPU has yet to arrive at the handler.
#[derive(Clone, Copy)]
struct Expiry {
    at: u64,
    reset: bool,
}

#[derive(Clone, Copy)]
pub(super) struct Faults {
    reset_entry: u32,
    watchdog_entry: u32,
    wdmod: u8,
    due: Option<u64>,
    expired: Option<Expiry>,
    /// The last write to either register.
    write: Option<GuestCause>,
    found: Option<GuestDiagnostic>,
}

/// The watchdog period in master ticks.
const fn period(wdmod: u8) -> u64 {
    1 << (17 + 2 * (wdmod >> 5 & 3))
}

impl Faults {
    pub(super) const fn new(reset_entry: u32, watchdog_entry: u32) -> Self {
        Self {
            reset_entry,
            watchdog_entry,
            wdmod: 0,
            due: None,
            expired: None,
            write: None,
            found: None,
        }
    }

    /// Let the rule report again.
    pub(super) const fn clear(&mut self) {
        self.found = None;
    }

    /// The machine moved to another point of its history.
    pub(super) const fn restart(&mut self) {
        *self = Self::new(self.reset_entry, self.watchdog_entry);
    }

    pub(super) fn view(&self) -> GuestFaultsView {
        GuestFaultsView {
            found: self.found.into_iter().collect::<Vec<_>>(),
            ram_armed: false,
        }
    }

    /// Take the watchdog's state from the machine before a run.
    pub(super) fn begin(&mut self, mcu: &McuView) {
        if let Some(due) = mcu.watchdog_due {
            self.settle(due - 1);
        }
        // A different deadline means that a standby stopped the count, so what looked like an
        // expiry was not one.
        if self.due != mcu.watchdog_due {
            self.expired = None;
        }
        self.wdmod = mcu.wdmod;
        self.due = mcu.watchdog_due;
    }

    /// Follow the program's writes to the two registers.
    pub(super) fn access(&mut self, event: &ProbeEvent) {
        let ProbeEvent::After {
            addr,
            size,
            pc,
            data,
            kind: CycleKind::Write,
            at,
            ..
        } = *event
        else {
            return;
        };
        if addr > WDCR {
            return;
        }
        for (address, value) in (addr..).zip(data.to_le_bytes()).take(size as usize) {
            if !matches!(address, WDMOD | WDCR) {
                continue;
            }
            self.settle(at);
            self.write = Some(GuestCause {
                pc,
                address,
                value: value.into(),
                at,
            });
            if address == WDMOD {
                self.mode(value, at);
            } else if value == RESTART {
                self.due = self.due.map(|_| at + period(self.wdmod));
            } else if value == DISABLE && self.wdmod & ENABLE == 0 {
                self.due = None;
            }
        }
    }

    /// A new `WDMOD` keeps the elapsed time modulo the new period.
    fn mode(&mut self, value: u8, at: u64) {
        let elapsed = self
            .due
            .map(|due| (at + period(self.wdmod)).saturating_sub(due))
            .or((value & ENABLE != 0).then_some(0));
        self.wdmod = value;
        self.due = elapsed.map(|elapsed| at + period(value) - elapsed % period(value));
    }

    /// Record a deadline at or before `at`.
    fn settle(&mut self, at: u64) {
        while let Some(due) = self.due.filter(|due| *due <= at) {
            let reset = self.wdmod & RESET_DRIVE != 0;
            self.expired = self.expired.or(Some(Expiry { at: due, reset }));
            if reset {
                self.wdmod = ENABLE;
            }
            self.due = Some(due + period(self.wdmod));
        }
    }

    /// An instruction starts at `pc`, after the one at `from`.
    pub(super) fn arrive(&mut self, pc: u32, at: u64, from: Option<u32>) {
        self.settle(at);
        let Some(expired) = self.expired else {
            return;
        };
        let entry = if expired.reset {
            self.reset_entry
        } else {
            self.watchdog_entry
        };
        if pc != entry {
            return;
        }
        self.expired = None;
        self.found = self.found.or(Some(GuestDiagnostic {
            kind: GuestDiagnosticKind::NgpWatchdogExpired,
            cpu: GuestCpu::Tlcs900h,
            access: GuestAccess::Exception,
            address: WDCR,
            at: expired.at,
            cause: self.write,
            detail: GuestDetail::Ngp {
                pc: from,
                reset: expired.reset,
            },
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::super::ngp::{NgpDebugSession, NgpRun, TLCS900H};
    use alloc::vec;
    use core::num::NonZeroU64;
    use top_core::{
        System, Time,
        ngp::{BIOS_LEN, Model, NgpExt},
    };
    use top_host_api::{
        DebugError, NgpProbeExt, Probe,
        guest::{GuestDetail, GuestDiagnosticKind},
    };

    const START: u32 = 0xff_0000;
    const HANDLER: u32 = 0xff_0040;
    const PERIOD: u64 = 131_072;

    /// Never restarts the watchdog, which is on after reset.
    const IDLE: &[u8] = &[
        0x47, 0x00, 0x60, 0x00, 0x00, // LD XSP,6000h
        0x68, 0xfe, // JR T,$
    ];
    /// The same with the reset output on.
    const RESETTING: &[u8] = &[
        0x47, 0x00, 0x60, 0x00, 0x00, // LD XSP,6000h
        0xf0, 0x6e, 0x00, 0x82, // LD (6Eh),#82h
        0x68, 0xfe, // JR T,$
    ];
    /// Restarts it for ever.
    const KICKING: &[u8] = &[
        0x47, 0x00, 0x60, 0x00, 0x00, // LD XSP,6000h
        0xf0, 0x6f, 0x00, 0x4e, // LD (6Fh),#4Eh
        0x68, 0xfa, // JR T,$-4
    ];

    fn session(program: &[u8]) -> NgpDebugSession {
        let mut bios = vec![0; BIOS_LEN];
        bios[..program.len()].copy_from_slice(program);
        bios[(HANDLER & 0xffff) as usize] = 0x07; // RETI
        bios[0xff00..0xff04].copy_from_slice(&START.to_le_bytes());
        bios[0xff24..0xff28].copy_from_slice(&HANDLER.to_le_bytes());
        let mut cart = vec![0; 0x8_0000];
        cart[..28].copy_from_slice(b" LICENSED BY SNK CORPORATION");
        cart[28..32].copy_from_slice(&0x20_0040u32.to_le_bytes());
        cart[35] = 16;
        cart[36..48].copy_from_slice(b"TOPEMU DEBUG");
        NgpDebugSession::new(
            System::ngp_testboot(Model::Ngpc, bios.into(), cart.into(), NonZeroU64::MIN).unwrap(),
        )
    }

    fn run(session: &mut NgpDebugSession, until: u64) {
        let run = session.run_until(Time::ngp(until));
        assert!(matches!(run, NgpRun::Reached(_)), "{run:?}");
    }

    #[test]
    fn a_watchdog_that_runs_out_is_reported_with_the_running_instruction() {
        let mut session = session(IDLE);
        assert_eq!(session.ngp_faults_tracking(), Some(false));
        assert_eq!(session.ngp_faults_view(), Err(DebugError::Unavailable));
        assert_eq!(session.clear_ngp_faults(), Err(DebugError::Unavailable));
        session.set_ngp_faults(true).unwrap();
        run(&mut session, PERIOD - 1);
        assert!(session.ngp_faults_view().unwrap().found.is_empty());
        // Short runs, so that the deadline and the handler can fall in different ones.
        for step in 0..40 {
            run(&mut session, PERIOD + step * 7);
        }
        run(&mut session, PERIOD + 4096);
        let found = session.ngp_faults_view().unwrap().found;
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].kind, GuestDiagnosticKind::NgpWatchdogExpired);
        assert_eq!(found[0].cause, None);
        assert_eq!(
            found[0].detail,
            GuestDetail::Ngp {
                pc: Some(START + 5),
                reset: false
            }
        );
        // It reports again only after a clear.
        session.clear_ngp_faults().unwrap();
        assert!(session.ngp_faults_view().unwrap().found.is_empty());
        run(&mut session, 2 * PERIOD + 4096);
        assert_eq!(session.ngp_faults_view().unwrap().found.len(), 1);
        session.set_ngp_faults(false).unwrap();
        assert_eq!(session.ngp_faults_view(), Err(DebugError::Unavailable));
    }

    #[test]
    fn a_watchdog_reset_is_reported_with_the_last_register_write() {
        let mut session = session(RESETTING);
        session.set_ngp_faults(true).unwrap();
        run(&mut session, PERIOD + 8192);
        let found = session.ngp_faults_view().unwrap().found;
        assert_eq!(found.len(), 1);
        assert_eq!(
            found[0].detail,
            GuestDetail::Ngp {
                pc: Some(START + 9),
                reset: true
            }
        );
        let cause = found[0].cause.unwrap();
        assert_eq!((cause.address, cause.value), (0x6e, 0x82));
        assert_eq!(cause.pc, Some(START + 5));
    }

    #[test]
    fn a_program_that_restarts_the_watchdog_is_not_reported_and_runs_the_same() {
        let mut watched = session(KICKING);
        let mut plain = session(KICKING);
        watched.set_ngp_faults(true).unwrap();
        run(&mut watched, 3 * PERIOD);
        run(&mut plain, 3 * PERIOD);
        assert!(watched.ngp_faults_view().unwrap().found.is_empty());
        assert_eq!(watched.cut(), plain.cut());
        assert_eq!(
            watched.registers(TLCS900H).unwrap(),
            plain.registers(TLCS900H).unwrap()
        );
    }
}
