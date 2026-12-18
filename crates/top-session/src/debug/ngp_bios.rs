// SPDX-License-Identifier: MPL-2.0
//! The BIOS system-call log for the Pocket (F-NGP-DBG3).
//!
//! The log is built on the retired instruction stream that already feeds the call history,
//! so it needs no hook in the core and cannot change what the machine does. It is off by
//! default, and while it is on every run takes the observed path. A call is decoded with the
//! system-call table of the `top-core::ngp` header (quirk 8): the selector is `RW3`, the
//! arguments sit in register bank 3, and each entry of the table is four bytes at
//! `$FFFE00 + 4 * id`, of which the low 24 bits are the BIOS routine.
//!
//! - **Call forms.** `SWI 1` is a call whose number is `RW3` at that moment. A `CALL` from
//!   outside the BIOS into a routine that a table slot names is the subroutine form, and the
//!   number is the slot. Two slots can alias one routine, so a target several slots name is
//!   taken as the slot `RW3` selects and is dropped when `RW3` selects none of them, rather
//!   than guessed. A `CALL` from inside the BIOS, or to an address no slot names, is an
//!   internal call and is not logged. Calls reached by a jump are not seen (U-1331).
//! - **Returns.** A call is matched with the first return to its fall-through address that
//!   leaves the stack below the stack pointer at the call. Its results are bank 3 at that
//!   return, read before the instruction runs. A call that never returns, such as
//!   `VECT_SHUTDOWN`, stays open.
//! - **Arguments.** The documented registers are decoded at the call and the documented
//!   results at the return. A slot with no known name is reported by number with no fields.
//! - **Bounds.** The log keeps the newest [`CAPACITY`] calls and counts the evicted ones.
//!   A rewound pass restores it with the rest of the observer, as the call history is.

use alloc::{collections::VecDeque, vec::Vec};
use top_core::ngp::Registers;
use top_host_api::{
    NgpBankReg, NgpBiosCall, NgpBiosForm, NgpBiosLogView, NgpBiosReturn, ngp_bios_signature,
    ngp_bios_values,
};

/// Calls retained.
pub(super) const CAPACITY: usize = 128;
/// The first address of the BIOS ROM.
const BIOS_BASE: u32 = 0xff_0000;
/// The start of the call table in the BIOS.
pub(super) const TABLE: u32 = 0xff_fe00;
/// Slots of the table before the interrupt vectors at `$FFFF00`.
pub(super) const SLOTS: usize = 64;
const ADDRESS_MASK: u32 = 0xff_ffff;

/// An instruction that just retired, as the observer sees it.
pub(super) struct Retiring<'a> {
    pub pc: u32,
    /// The stack pointer before the instruction.
    pub sp: u32,
    /// The tick at which decode consumed its first byte.
    pub at: u64,
    /// The address after the instruction.
    pub fall: u32,
    /// Where control went next.
    pub next_pc: u32,
    pub text: &'a str,
    /// The registers before the instruction.
    pub registers: &'a Registers,
}

#[derive(Clone)]
struct Record {
    call: NgpBiosCall,
    return_pc: u32,
    sp: u32,
}

#[derive(Clone)]
pub(super) struct BiosLog {
    epoch: u64,
    next: u64,
    dropped: u64,
    calls: VecDeque<Record>,
    /// The BIOS routine each slot names (low 24 bits), zero for a slot with none.
    table: [u32; SLOTS],
}

impl BiosLog {
    pub(super) const fn new(epoch: u64, table: [u32; SLOTS]) -> Self {
        Self {
            epoch,
            next: 0,
            dropped: 0,
            calls: VecDeque::new(),
            table,
        }
    }

    /// The routine a table entry names, from its four bytes.
    pub(super) const fn target(entry: [u8; 4]) -> u32 {
        u32::from_le_bytes(entry) & ADDRESS_MASK
    }

    pub(super) fn clear(&mut self, epoch: u64) {
        self.epoch = epoch;
        self.next = 0;
        self.dropped = 0;
        self.calls.clear();
    }

    pub(super) fn view(&self) -> NgpBiosLogView {
        NgpBiosLogView {
            epoch: self.epoch,
            calls: self.calls.iter().map(|r| r.call.clone()).collect(),
            dropped: self.dropped,
        }
    }

    /// Feed one retired instruction.
    pub(super) fn retire(&mut self, r: &Retiring<'_>) {
        let mnemonic = r.text.split(' ').next().unwrap_or("");
        match mnemonic {
            "SWI" if r.text == "SWI 1" => self.enter(r, NgpBiosForm::Swi, None),
            "CALL" | "CALR" if r.next_pc != r.fall => {
                if r.pc < BIOS_BASE
                    && r.next_pc >= BIOS_BASE
                    && let Some(id) = self.slot_of(r.next_pc, selector(r.registers))
                {
                    self.enter(r, NgpBiosForm::Call, Some(id));
                }
            }
            "RET" | "RETD" | "RETI" => self.leave(r),
            _ => {}
        }
    }

    /// The slot a call to `target` means, or `None` when no slot names it or it is ambiguous.
    fn slot_of(&self, target: u32, selected: u8) -> Option<u8> {
        let slots: Vec<u8> = (0..SLOTS)
            .filter(|&i| self.table[i] != 0 && self.table[i] == target)
            .filter_map(|i| u8::try_from(i).ok())
            .collect();
        match slots.as_slice() {
            [] => None,
            [only] => Some(*only),
            several => several.contains(&selected).then_some(selected),
        }
    }

    fn enter(&mut self, r: &Retiring<'_>, form: NgpBiosForm, slot: Option<u8>) {
        let bank = r.registers.banks[3];
        let id = slot.unwrap_or_else(|| selector(r.registers));
        let signature = ngp_bios_signature(id);
        let sequence = self.next;
        self.next += 1;
        if self.calls.len() == CAPACITY {
            self.calls.pop_front();
            self.dropped += 1;
        }
        self.calls.push_back(Record {
            call: NgpBiosCall {
                sequence,
                at: r.at,
                pc: r.pc,
                form,
                id,
                name: signature.name,
                bank,
                arguments: ngp_bios_values(signature.inputs, bank),
                returned: None,
            },
            return_pc: r.fall,
            sp: r.sp,
        });
    }

    fn leave(&mut self, r: &Retiring<'_>) {
        let open = self
            .calls
            .iter_mut()
            .rev()
            .find(|c| c.call.returned.is_none() && c.return_pc == r.next_pc && r.sp < c.sp);
        let Some(record) = open else {
            return;
        };
        let bank = r.registers.banks[3];
        let signature = ngp_bios_signature(record.call.id);
        record.call.returned = Some(NgpBiosReturn {
            at: r.at,
            bank,
            outputs: ngp_bios_values(signature.outputs, bank),
        });
    }
}

/// The call number a program put in `RW3`.
fn selector(registers: &Registers) -> u8 {
    u8::try_from(NgpBankReg::W.read(registers.banks[3])).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bank3(wa: u32, bc: u32, de: u32, hl: u32) -> Registers {
        let mut registers = Registers::COLD;
        registers.banks[3] = [wa, bc, de, hl];
        registers
    }

    const CALLER: u32 = 0x20_0100;
    const HANDLER: u32 = 0xff_1234;

    fn swi(log: &mut BiosLog, registers: &Registers, sp: u32) {
        log.retire(&Retiring {
            pc: CALLER,
            sp,
            at: 100,
            fall: CALLER + 2,
            next_pc: HANDLER,
            text: "SWI 1",
            registers,
        });
    }

    fn reti(log: &mut BiosLog, registers: &Registers, sp: u32, to: u32) {
        log.retire(&Retiring {
            pc: 0xff_1300,
            sp,
            at: 900,
            fall: 0xff_1301,
            next_pc: to,
            text: "RETI",
            registers,
        });
    }

    #[test]
    fn a_software_interrupt_is_a_call_decoded_with_the_selector_in_rw3() {
        let mut log = BiosLog::new(0, [0; SLOTS]);
        // Call `$0E`, VECT_GEMODESET, with mode `$10` in RA3.
        swi(&mut log, &bank3(0x0e10, 0, 0, 0), 0x6c00);
        let view = log.view();
        assert_eq!(view.calls.len(), 1);
        let call = &view.calls[0];
        assert_eq!((call.id, call.name), (0x0e, Some("VECT_GEMODESET")));
        assert_eq!(call.form, NgpBiosForm::Swi);
        assert_eq!((call.at, call.pc, call.sequence), (100, CALLER, 0));
        let args: Vec<_> = call.arguments.iter().map(|v| (v.name, v.value)).collect();
        assert_eq!(args, [("mode", 0x10)]);
        assert!(call.returned.is_none());
    }

    #[test]
    fn the_matching_return_records_the_results() {
        let mut log = BiosLog::new(0, [0; SLOTS]);
        // VECT_FLASHERS: chip 1, block 3. The handler leaves status 0 in RA3.
        swi(&mut log, &bank3(0x0801, 0x0300, 0, 0), 0x6c00);
        reti(&mut log, &bank3(0x0800, 0x0300, 0, 0), 0x6bfa, CALLER + 2);
        let call = &log.view().calls[0];
        assert_eq!(call.name, Some("VECT_FLASHERS"));
        let args: Vec<_> = call.arguments.iter().map(|v| (v.name, v.value)).collect();
        assert_eq!(args, [("chip", 1), ("block", 3)]);
        let returned = call.returned.as_ref().unwrap();
        assert_eq!(returned.at, 900);
        let outputs: Vec<_> = returned.outputs.iter().map(|v| (v.name, v.value)).collect();
        assert_eq!(outputs, [("status", 0)]);
    }

    #[test]
    fn a_return_elsewhere_or_at_the_same_depth_matches_nothing() {
        let mut log = BiosLog::new(0, [0; SLOTS]);
        swi(&mut log, &bank3(0x0800, 0, 0, 0), 0x6c00);
        // A return to another address.
        reti(&mut log, &bank3(0, 0, 0, 0), 0x6bfa, 0x20_0500);
        // A return to the right address from a stack that is not below the call.
        reti(&mut log, &bank3(0, 0, 0, 0), 0x6c00, CALLER + 2);
        assert!(log.view().calls[0].returned.is_none());
        // The right return finally closes it.
        reti(&mut log, &bank3(0, 0, 0, 0), 0x6bfa, CALLER + 2);
        assert!(log.view().calls[0].returned.is_some());
    }

    #[test]
    fn nested_calls_return_innermost_first() {
        let mut log = BiosLog::new(0, [0; SLOTS]);
        swi(&mut log, &bank3(0x0700, 0, 0, 0), 0x6c00); // outer, VECT_FLASHALLERS
        log.retire(&Retiring {
            pc: 0xff_1400,
            sp: 0x6bf0,
            at: 200,
            fall: 0xff_1402,
            next_pc: HANDLER,
            text: "SWI 1",
            registers: &bank3(0x0800, 0, 0, 0), // inner, VECT_FLASHERS
        });
        // Returns to the inner call's fall-through address.
        reti(&mut log, &bank3(0, 0, 0, 0), 0x6bea, 0xff_1402);
        let calls = log.view().calls;
        assert!(calls[0].returned.is_none());
        assert!(calls[1].returned.is_some());
        reti(&mut log, &bank3(0, 0, 0, 0), 0x6bfa, CALLER + 2);
        assert!(log.view().calls[0].returned.is_some());
    }

    fn call(log: &mut BiosLog, pc: u32, target: u32, text: &str, registers: &Registers) {
        log.retire(&Retiring {
            pc,
            sp: 0x6c00,
            at: 50,
            fall: pc + 4,
            next_pc: target,
            text,
            registers,
        });
    }

    #[test]
    fn a_call_into_a_table_routine_is_the_subroutine_form() {
        let mut table = [0; SLOTS];
        table[7] = 0xff_2000;
        let mut log = BiosLog::new(0, table);
        call(
            &mut log,
            CALLER,
            0xff_2000,
            "CALL FF2000h",
            &bank3(0x0700, 0, 0, 0),
        );
        let view = log.view();
        assert_eq!(view.calls.len(), 1);
        assert_eq!(view.calls[0].form, NgpBiosForm::Call);
        assert_eq!(
            (view.calls[0].id, view.calls[0].name),
            (7, Some("VECT_FLASHALLERS"))
        );
        // The return of a subroutine call is a RET to the next instruction.
        log.retire(&Retiring {
            pc: 0xff_2050,
            sp: 0x6bfc,
            at: 70,
            fall: 0xff_2051,
            next_pc: CALLER + 4,
            text: "RET",
            registers: &bank3(0x0700, 0, 0, 0),
        });
        assert!(log.view().calls[0].returned.is_some());
    }

    #[test]
    fn internal_and_unnamed_calls_are_not_logged() {
        let mut table = [0; SLOTS];
        table[7] = 0xff_2000;
        let mut log = BiosLog::new(0, table);
        let regs = bank3(0x0700, 0, 0, 0);
        // From inside the BIOS.
        call(&mut log, 0xff_0100, 0xff_2000, "CALL FF2000h", &regs);
        // To a routine no slot names.
        call(&mut log, CALLER, 0xff_3000, "CALL FF3000h", &regs);
        // To the cartridge.
        call(&mut log, CALLER, 0x20_3000, "CALL 203000h", &regs);
        // A conditional call that fell through.
        log.retire(&Retiring {
            pc: CALLER,
            sp: 0x6c00,
            at: 50,
            fall: CALLER + 4,
            next_pc: CALLER + 4,
            text: "CALL NZ,FF2000h",
            registers: &regs,
        });
        // Another software interrupt number.
        log.retire(&Retiring {
            pc: CALLER,
            sp: 0x6c00,
            at: 50,
            fall: CALLER + 2,
            next_pc: 0xff_0010,
            text: "SWI 7",
            registers: &regs,
        });
        assert!(log.view().calls.is_empty());
    }

    #[test]
    fn a_routine_two_slots_alias_follows_the_selector_or_is_dropped() {
        let mut table = [0; SLOTS];
        table[1] = 0xff_2100;
        table[2] = 0xff_2100;
        let mut log = BiosLog::new(0, table);
        call(
            &mut log,
            CALLER,
            0xff_2100,
            "CALL FF2100h",
            &bank3(0x0200, 0, 0, 0),
        );
        call(
            &mut log,
            CALLER,
            0xff_2100,
            "CALL FF2100h",
            &bank3(0x0100, 0, 0, 0),
        );
        // Neither slot is selected: the call is ambiguous and is not guessed.
        call(
            &mut log,
            CALLER,
            0xff_2100,
            "CALL FF2100h",
            &bank3(0x0900, 0, 0, 0),
        );
        let ids: Vec<_> = log.view().calls.iter().map(|c| c.id).collect();
        assert_eq!(ids, [2, 1]);
    }

    #[test]
    fn a_slot_without_a_name_is_reported_by_number_alone() {
        let mut log = BiosLog::new(0, [0; SLOTS]);
        swi(&mut log, &bank3(0x0300, 0xffff_ffff, 0, 0), 0x6c00);
        swi(&mut log, &bank3(0x4000, 0, 0, 0), 0x6c00);
        let calls = log.view().calls;
        assert_eq!((calls[0].id, calls[0].name), (3, None));
        assert!(calls[0].arguments.is_empty());
        assert_eq!((calls[1].id, calls[1].name), (0x40, None));
        assert!(calls[1].arguments.is_empty());
    }

    #[test]
    fn the_log_is_bounded_and_counts_what_it_evicted() {
        let mut log = BiosLog::new(4, [0; SLOTS]);
        for _ in 0..CAPACITY + 3 {
            swi(&mut log, &bank3(0x1000, 0, 0, 0), 0x6c00);
        }
        let view = log.view();
        assert_eq!(view.calls.len(), CAPACITY);
        assert_eq!(view.dropped, 3);
        assert_eq!(view.calls[0].sequence, 3);
        assert_eq!(view.epoch, 4);
        log.clear(5);
        let view = log.view();
        assert!(view.calls.is_empty());
        assert_eq!((view.epoch, view.dropped), (5, 0));
        swi(&mut log, &bank3(0x1000, 0, 0, 0), 0x6c00);
        assert_eq!(log.view().calls[0].sequence, 0);
    }

    #[test]
    fn a_table_entry_names_its_low_24_bits() {
        assert_eq!(BiosLog::target([0x34, 0x12, 0xff, 0x00]), 0xff_1234);
        assert_eq!(BiosLog::target([0x34, 0x12, 0xff, 0xaa]), 0xff_1234);
        assert_eq!(BiosLog::target([0; 4]), 0);
    }
}
