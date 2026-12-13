// SPDX-License-Identifier: MPL-2.0
//! # MC68000 Group 0 fault-time state
//!
//! Spec section 6.2.4, second half: the per-instruction, per-access fault
//! PC, status and register rules. The data is the fault-path table named
//! in the text (`docs/specs/md/m68000-fault-paths.tsv`, kept as a data
//! file tooling reads); `tables.rs` holds its generated form. The generic
//! Group 0 frame order is in `engine.rs` (section 6.2.3).
//! #### Fault-time state by instruction and attempted access
//!
//! Use the fault-path table (`docs/specs/md/m68000-fault-paths.tsv`) at the faulting transfer, before entering the seven-write sequence. It covers every address error in the pinned corpus. The key is the extract form ID, direction and **one-based non-idle access ordinal since instruction entry**. Count program fetches, successful reads and writes, and the attempted transfer. Exclude the two words already in the initial queue. A longword counts as two word accesses. For example, `CMPM.L` faults on access 1 for an odd source and access 3 for an odd destination. A word sequence stepping by two preserves parity, so an address error cannot first arise on the second half of an otherwise successful longword at the same EA.
//!
//! **Reading a row.** `P` is the executing opcode address (initial corpus PC minus four). `target` is the full 32-bit destination of the attempted control transfer, including bit zero. `EA` is the form's memory EA. `src` and `dst` distinguish the two operands, with the destination evaluated after completed source side effects. For predecrement these denote the final operand base (entry An less the full operand size). Thus `dst+2` on a reversed long store is the low-word address. `Ay` selects opcode bits 2–0 and `Ax` bits 11–9. Apply both deltas to the same register if they alias. `SP` names the stack bank used by the instruction. Register columns give **all** Dn/An/USP/SSP changes relative to entry, before subtracting 14 from the fault-time SSP. A dash means no change. An equals sign repeats the SST column. A dot means the pinned corpus has no case. The frame always carries the full internal access address. The corresponding SST trace uses the aligned external address (low 24 bits, bit zero cleared).
//!
//! **Stacked status.** `entry` preserves the entire entry SR. `popped` uses the restored SR masked by $A71F for RTE or replaces only XNZVC for RTR. `MOVE` keeps X and the upper SR, clears VC and sets NZ for the full operand. `low` does the same using only source bits 15–0. `partial` keeps XVC and the upper SR, sets N from source bit 31 and leaves Z set only if entry Z was set and source bits 31–16 are zero. These partial states apply to the first faulting store. For example, `MOVE.L Dn,(An)` still has entry flags, while `MOVE.L Dn,d16(An)` has partial flags. A memory source to `(An)` has already set flags from the low word. These cases share the same architectural flags upon successful retirement.
//!
//! **IRD and SSW.** In all corpus paths the frame contains the executing opcode, except the 120 `MOVE.W <ea>,-(An)` write faults. Those contain the **next opcode**, the word queued before the last sequential prefetch. That prefetch shifts the queue and the store begins after IRD advances. The analogous long store faults one transfer earlier, still carrying the executing opcode. Both models preserve bits 15–5 of the *stacked* IRD in SSW. Bit 4 is one for a read. Bits 2–0 are the FC of the attempted transfer taken before the exception changes mode. Target fetches and PC-relative operand reads are program space, stack/ordinary operands are data space. RTE uses the restored S bit for the target fetch. All corpus SSWs have bit 3 clear. FX sets bit 3 on 83 of those 120 advanced-IRD writes: it uses the Group 0/1 exception selection latched at the IR-to-IRD boundary (including pending trace or an exception decoded from the new IR), even though the *store* belongs to MOVE. Program FC alone never determines I/N. References for these latches: fx68k.sv lines 601–630 and 2115–2166 at the revision below.
//!
//! **Faulting write data.** MOVE.W presents the transferred word. MOVE.L presents the high word first except at predecrement, which presents the low word first at entry An minus two. MOVEM presents the first selected register in §5 transfer order, using its entry value (including the base register), the low word for word size or predecrement long, the high word for forward long. These rules apply even though no store completes. Neither model commits the MOVEM base register or a loaded register on these odd addresses. All 1,180 MOVEM write faults have nonempty masks. A zero register mask produces no store. A memory-to-register empty mask still attempts its trailing read (§9 item 5).
//!
//! **Divergences relevant to the gate.** Of 55,606 replays, 49,378 agree on every frame word, every stack-write address and the 17 general/stack registers. The following differences account for the remaining 6,228. Prefer the FX column as the die-derived model prediction where they differ. Retain both for diagnostics. None has a named-hardware run at this revision.
//!
//! | Path and observed cases | FX | SST (MAME generator) |
//! |---|---|---|
//! | 4,445 postincrement operand reads, including first-operand CMPM.W and CMPM.L | No increment of the faulting register | Already advanced by **two** bytes |
//! | 632 `DBcc` speculative target reads | PC = P+2, counter unchanged | PC = P+4, counter unchanged |
//! | 762 JSR target reads with An/PC displacement or index | PC = P+2, no push | PC = P+4, no push |
//! | 306 indexed An/PC MOVEM loads | PC = P+4 | PC = P+8 |
//! | 83 predecrement MOVE.W stores described above | I/N = 1 | I/N = 0 |
//!
//! Absolute-address JSR and indexed MOVEM **stores** do not share those PC disagreements. BSR has already pushed its return address at an odd target and stacks the target PC. BRA/Bcc stack P+2. JMP stacks P+2 even for absolute long. An odd target after RTS/RTR/RTE has already consumed the return frame but stacks P+2. §9 item 2 independently records the pin-level /AS disagreement.
//!
//! **Evidence and confidence for the table and rules above.** FQ replay used [SingleStepTests/m68000 at 64b2531](https://github.com/SingleStepTests/m68000/tree/64b253116a3de04aaac4346c43680960dc9b67e5) and [fx68k at 0602ee4](https://github.com/ijor/fx68k/tree/0602ee4627b10f301298f2673d826cdd6baa9327), including its micro- and nanocode. For each case reset FX, supply the initial opcode and queue word on the reset target reads, initialize D0–A6, both stack banks and SR at the first opcode fetch, serve sparse memory and observe through vector 3 entry. Compare the seven chronological address/value pairs and register file. A second FX sweep varied word/long MOVE source and destination modes and faulted each memory operand separately with distinct base registers. This added 41 rows absent from SST. The 882 nonempty rows account for 53,160 reads and 2,446 writes. Agreement means corroborated **model behaviour**; these sources share microcode ancestry. Treat hardware values as `single-source` in that sense, including FX-only rows, and conflicting silicon outcomes as `unknown` ([U-0088], [U-0093]). The MAME reference for the frame and MOVE flag stages is [m68000-sip.cpp at 5ff84d2](https://github.com/mamedev/mame/blob/5ff84d249b5071b7c01b06abd24f66b9c83399fb/src/devices/cpu/m68000/m68000-sip.cpp), in particular lines 197–435, `move_l_ds_dad_ip`, `move_l_ds_paid_ip` and `move_w_ds_paid_ip`. This is a source cross-check; the corpus does not identify its generator's exact MAME commit.
//!
//! **Odd user stack, even supervisor stack.** Additional FX probes (same revision, `single-source`) give these cases outside the SST stack distribution. In each row IRD is the entry opcode, SR is unchanged, FC is user data, I/N is zero, R/W follows the attempted access. Only the listed registers change before frame entry. A fault while stacking Group 0 itself halts as specified above.
//!
//! | First odd stack access | PC saved | Address and commits |
//! |---|---|---|
//! | BSR.B/W return-address store | P+2 | Write at USP−4, USP already reduced by 4 |
//! | JSR return-address store after successful target fetch | P + instruction length | Write at USP−4, USP already reduced by 4 |
//! | PEA push | P+4 for indirect and absolute short, P+6 for displacement, index (An or PC), and absolute long | Write at USP−4, USP already reduced by 4 |
//! | LINK An first store | P+6 | Write at old USP−4, An already holds old USP−4. USP is unchanged unless An aliases USP |
//! | RTS/RTR first pop | P+2 | Read at entry USP, no increment |
//! | UNLK first pop | P+4 | Read at entry An, no register change |
//!
//! **Fault during handler fetch.** With an even SSP and odd handler address, FX probes for TRAP, TRAPV, CHK, divide-by-zero, illegal, privilege and line A all stacked the **vector-table byte address** as PC and the odd handler address as access address. The previous six-byte frame survives, IRD is the faulting instruction's opcode, and stacked SR is the supervisor status at the handler fetch (including the instruction's flag changes). FC is supervisor program, R/W is read. I/N was one for illegal, privilege and line A, zero for the four Group 2 probes. This qualifies the shorthand description of bit 3 in §6.2.3. Evidence is the FX revision above, `single-source`.
//!
//! **External bus error.** Vector 2 uses the same seven slots and word order. Capture the address and FC of the *individual bus transfer that received BERR*, retain earlier completed transfers and take the SR/IRD/register snapshot at that transfer. BERR can terminate an aligned transfer, a byte transfer or the second word of a long operand. For example, at P=$1000 with supervisor SR=$2700 and A0=$2000, FX stacked PC=$1002, IRD=$2010, SR=$2700, SSW=$2015 and address=$2002 for BERR on the second read of `MOVE.L (A0),D0`; D0 and A0 retained their entry values. First-read BERR on `MOVE.W (A0),D0` produced PC=$1002, IRD=$3010, SSW=$3015 and address=$2000. Both fetched vector 2. These are `single-source` FX probes. The pinned corpus contains no external BERR injection. Its 54-clock boundary excludes the logged odd-address attempt and does not establish BERR recognition latency or later-transfer state. See [U-0250].
//!
//! The following aligned BERR probes use the same FX revision (`single-source`). Each numbered transfer was faulted in a separate reset run. Here `next` means the already prefetched next opcode. The PC column gives the stacked PC. These probes used supervisor mode, no pending interrupt or trace, and a legal next opcode (I/N=0).
//!
//! | Form | BERR on transfer | PC | IRD, address-register and data-register state |
//! |---|---|---|---|
//! | MOVEM.L D0–D1,−(A0) | 1: fetch at P+4. 2–5: stores at A0−2, −4, −6, −8 | P+6 throughout | Executing IRD, entry A0 through **all four** stores. On transfer 6 (fetch at P+6), IRD=next and A0=entry−8. SR unchanged throughout. |
//! | MOVEM.L (A0)+,D0–D1 | 1: fetch at P+4 | P+2 | Executing IRD, entry registers and SR. |
//! | Same load | 2–5: reads at A0, +2, +4, +6. 6: trailing read at +8 | P+6 throughout | Executing IRD and entry A0. Each *previously read half* is already installed in its destination. Thus a fault on transfer 3 leaves new D0 high and old D0 low. Both registers are complete at the trailing read. SR unchanged. |
//! | Same load | 7: fetch at P+6 | P+6 | IRD=next, A0=entry+8, both Dn complete, SR unchanged. |
//! | MOVE.L D0,−(A0) | 1: prefetch, 2: low-word store at A0−2, 3: high-word store at A0−4 | P+4 throughout | Executing IRD and entry A0 for transfers 1–2. On transfer 3 IRD=next and A0=entry−4. Transfer 1 has low-word flags, transfers 2–3 have full MOVE flags (MAME cross-check at `move_l_ds_paid_ip`). |
//! | MOVE.L D0,(A0) | 1: high-word store, 2: low-word store, 3: prefetch | P+4 throughout | Executing IRD on both stores, next IRD on fetch. SR progresses from entry to low-word to full MOVE flags; A0 unchanged (MAME cross-check at `move_l_ds_aid_ip`). |
//! | MOVE.L (A0)+,D0 | 1: high-word read, 2: low-word read, 3: prefetch | P+2, P+2, P+4 | On transfer 1 all registers retain entry values. On transfer 2 A0 is already entry+4 but D0 and SR still retain entry values. On transfer 3 D0 and flags are complete, IRD=next. |
//!
//! **Aborted read data.** The `re` record describes an attempt. Neither byte lane qualifies a slave read in FX, and no read result is delivered to the instruction. MAME's generated access routine obtains a word from the aligned-address callback before testing the internal odd bit (e.g. `move_w_ais_dd_ip` in the source above). SST serializes a data field for that attempt. Its value is a generator observation, not a specified driven or latched hardware word. Actual undriven pin levels depend on the board. For this corpus compare direction, time, FC, address and attempted lanes on `re`, and ignore **only its data value**. Keep every `we` datum, ordinary read, frame word and final state comparison. See the corpus exception and the [upstream format notes](https://github.com/SingleStepTests/m68000/blob/64b253116a3de04aaac4346c43680960dc9b67e5/README.md). Confidence: `single-source` for generator provenance, supported independently for absence of a qualified read by FX bus control.
//!
//! [U-0088]: archived source
//! [U-0093]: archived source
//! [U-0250]: archived source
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
