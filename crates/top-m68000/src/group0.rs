// SPDX-License-Identifier: MPL-2.0
use crate::alu::{self, N, Z};
use crate::state::{SUPERVISOR, TRACE};
use crate::{Act, DECODE, ENTRIES, EXCEPTIONS, MICRO_OPS, Mode, Scalars, Size, Uop, UopFlags};
use top_bus::CycleReq;

// tablegen: selector
#[derive(Clone, Copy)]
pub(crate) enum FaultPc {
    Target,
    InstructionPlus(u8),
}

// tablegen: selector
#[derive(Clone, Copy)]
pub(crate) enum FaultSr {
    Unchanged,
    Move,
    MoveLow,
    MovePartial,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FaultDivergence {
    None,
    Postincrement,
    Dbcc,
    Jsr,
    Movem,
    MoveWordIrd,
}

#[derive(Clone, Copy)]
pub(crate) struct FaultPath {
    pub pc: FaultPc,
    pub sr: FaultSr,
    pub advance_ird: bool,
    pub divergence: FaultDivergence,
}

fn path(entry: u16, access: u8, write: bool) -> Option<FaultPath> {
    let rows = &crate::tables::FAULT_PATHS;
    let index = rows
        .binary_search_by_key(&(entry, access, write), |row| row.0)
        .ok()?;
    Some(rows[index].1)
}

fn group1_decode(opcode: u16, sr: u16) -> bool {
    let entry = &ENTRIES[usize::from(DECODE[usize::from(opcode)])];
    if sr & SUPERVISOR == 0 && entry.privileged {
        return true;
    }
    let Some(pc) = entry.segments[2].pc(0) else {
        return false;
    };
    MICRO_OPS[usize::from(pc)].act.at_site(&[
        Act::IllegalStep1Idle,
        Act::LineaStep1Idle,
        Act::LinefStep1Idle,
    ])
}

/// Compare the pinned generator against the documented die-derived fault path.
#[must_use]
pub fn address_error_divergence(
    opcode: u16,
    next_opcode: u16,
    sr: u16,
    access: u8,
    write: bool,
) -> FaultDivergence {
    let entry = DECODE[usize::from(opcode)];
    path(entry, access, write).map_or(FaultDivergence::None, |path| {
        if path.advance_ird && (sr & TRACE != 0 || group1_decode(next_opcode, sr)) {
            FaultDivergence::MoveWordIrd
        } else {
            path.divergence
        }
    })
}

impl Scalars {
    pub(crate) fn capture_fault(&mut self, req: CycleReq, uop: Uop, odd: bool) {
        let write = req.kind.is_write();
        let mut not_instruction = self.exception
            && (self.entry == EXCEPTIONS.interrupt || !matches!(self.vector, 5..=7 | 32..=47));
        self.fault_ir = self.ird;
        // SPEC-QUESTION: 1 (U-0250). Transfers without a specified PC retain
        // the address-unit fallback.
        self.frame_pc = if self.exception && uop.flags.contains(UopFlags::ADDR_T) {
            u32::from(self.vector) * 4
        } else if uop.flags.contains(UopFlags::ADDR_T) {
            self.target
        } else if uop.flags.contains(UopFlags::ADDR_AU) {
            self.au
        } else {
            self.au.wrapping_sub(2)
        };
        if !self.exception {
            if odd {
                not_instruction = self.odd_fault(uop, write);
            } else {
                not_instruction = self.external_fault(uop);
            }
        }
        self.fault_ssw = self.fault_ir & 0xffe0
            | u16::from(!write) << 4
            | u16::from(not_instruction) << 3
            | u16::from(req.fc);
    }

    fn odd_fault(&mut self, uop: Uop, write: bool) -> bool {
        if let Some(path) = path(self.entry, self.accesses.saturating_add(1), write) {
            self.frame_pc = match path.pc {
                FaultPc::Target => self.target,
                FaultPc::InstructionPlus(offset) => self.instr_pc.wrapping_add(u32::from(offset)),
            };
            self.fault_status(path.sr);
            if path.advance_ird {
                self.fault_ir = self.ir;
                if let Some(commit) = self.commit_reg {
                    self.write_reg(commit.reg, commit.value);
                }
                return self.advanced_ird_has_exception(self.ir);
            }
        } else if uop.flags.contains(UopFlags::ADDR_T)
            && uop.act.at_site(&[Act::BraStep2Fetch, Act::BccStep2Fetch])
        {
            // §6.2.4 also covers taken word branches absent from the TSV.
            self.frame_pc = self.instr_pc.wrapping_add(2);
        } else if self.sr & SUPERVISOR == 0 {
            self.odd_user_stack(uop);
        }
        false
    }

    fn odd_user_stack(&mut self, uop: Uop) {
        let entry = &ENTRIES[usize::from(self.entry)];
        let ext_bytes = match entry.ea {
            Some(Mode::AbsoluteLong) => 4,
            Some(Mode::Indirect) | None => 0,
            _ => 2,
        };
        let sp = self.fault_addr;
        let offset = if uop.kind.is_write_high() {
            match self.ird {
                0x6100..=0x61ff => {
                    self.a[7] = sp;
                    2
                }
                0x4e80..=0x4ebf => {
                    self.a[7] = sp;
                    2 + ext_bytes
                }
                0x4840..=0x487f => {
                    self.a[7] = sp;
                    if matches!(entry.ea, Some(Mode::Indirect | Mode::AbsoluteWord)) {
                        4
                    } else {
                        6
                    }
                }
                0x4e50..=0x4e57 => {
                    self.write_reg(self.low_reg() | 8, sp);
                    6
                }
                _ => return,
            }
        } else if uop
            .act
            .at_site(&[Act::RtsStep1ReadHigh, Act::RtrStep1ReadWord])
        {
            2
        } else {
            return;
        };
        self.frame_pc = self.instr_pc.wrapping_add(offset);
    }

    fn external_fault(&mut self, uop: Uop) -> bool {
        let entry = &ENTRIES[usize::from(self.entry)];
        let mut advanced = None;
        let offset = match self.ird {
            // MOVEM.L to -(An), or from (An)+ (§6.2.4 aligned probes).
            0x48e0..=0x48e7 | 0x4cd8..=0x4cdf => {
                if uop.flags.contains(UopFlags::POLL) {
                    advanced = Some(self.irc);
                }
                if self.accesses == 0 && entry.ea == Some(Mode::Postincrement) {
                    2
                } else {
                    6
                }
            }
            // MOVE.L Dn,-(An)
            op if op & 0xf1f8 == 0x2100 => {
                if self.accesses == 0 {
                    self.set_sr(alu::logic(self.sr, self.temp, Size::Word));
                } else {
                    self.fault_status(FaultSr::Move);
                    if let Some(commit) = self.commit_reg {
                        self.write_reg(commit.reg, commit.value);
                        advanced = Some(self.ir);
                    }
                }
                4
            }
            // MOVE.L Dn,(An)
            op if op & 0xf1f8 == 0x2080 => {
                if self.accesses == 1 {
                    self.set_sr(alu::logic(self.sr, self.source(entry), Size::Word));
                } else if self.accesses == 2 {
                    self.fault_status(FaultSr::Move);
                    advanced = Some(self.irc);
                }
                4
            }
            // MOVE.L (An)/(An)+,Dn and MOVE.W (An),Dn
            op if matches!(op & 0xf1f8, 0x2010 | 0x2018 | 0x3010) => {
                if self.accesses == 2 && op & 0xf1f8 == 0x2018 {
                    if let Some(result) = self.result_reg {
                        self.write_reg(result.reg, result.value);
                    }
                    self.fault_status(FaultSr::Move);
                    advanced = Some(self.irc);
                    4
                } else if !uop.kind.is_fetch() {
                    2
                } else {
                    return false;
                }
            }
            _ => return false,
        };
        self.frame_pc = self.instr_pc.wrapping_add(offset);
        if let Some(opcode) = advanced {
            self.fault_ir = opcode;
            self.advanced_ird_has_exception(opcode)
        } else {
            false
        }
    }

    fn advanced_ird_has_exception(&self, opcode: u16) -> bool {
        self.trace || self.pending != 0 || group1_decode(opcode, self.sr)
    }

    fn fault_status(&mut self, sr: FaultSr) {
        let status = match sr {
            FaultSr::Unchanged => return,
            FaultSr::Move => self.result_flags.unwrap_or(self.sr),
            FaultSr::MoveLow => alu::logic(self.sr, self.operand, Size::Word),
            FaultSr::MovePartial => {
                let high = self.source(&ENTRIES[usize::from(self.entry)]) >> 16;
                (self.sr & !(N | Z))
                    | if high & 0x8000 != 0 { N } else { 0 }
                    | if high == 0 { self.sr & Z } else { 0 }
            }
        };
        self.set_sr(status);
    }
}

// These action ids are positions in the generated microprogram. Fault
// recovery uses them as keys for the affected continuation sites.
impl Act {
    fn at_site(self, sites: &[Self]) -> bool {
        sites.iter().any(|site| site.raw() == self.raw())
    }
}
