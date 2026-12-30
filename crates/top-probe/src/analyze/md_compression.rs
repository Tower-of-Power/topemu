// SPDX-License-Identifier: MPL-2.0
//! Mega Drive 68000 decompressor candidates (RE-MD-28).
//!
//! 1. Only decode instructions whose consumed bytes agree with one frozen
//!    cartridge mapping and generation. Never seed from fetches or data.
//!    Inspect contiguous fallthrough runs, including conditional branches.
//!    Split at observed call targets even if the previous opcode falls through.
//!    A loop needs a decoded branch back to an instruction in the run.
//! 2. Kosinski hypothesis: a byte-swapped input word feeds a low-bit-first
//!    descriptor loop. A second loop copies bytes relative to the advancing
//!    output cursor. Tests for zero (end) and one (resume) add support.
//! 3. Nemesis hypothesis: populate an indexed table, shift input bits into
//!    a lookup index, then repeatedly pack a masked nibble into a longword.
//!    A decoder may combine a row with an accumulator using XOR before storing it.
//! 4. `$C00000` and `$C00002` select VDP data. `$E00000..$FFFFFF` aliases Work RAM.
//!    A sampled DMA writer is supporting evidence only. Its PC lacks the
//!    code mapping and cannot identify an invocation.
//!
//! Confidence: high for decoded operands and mapped ports, heuristic for
//! codec identity. The rules target compact inline loops. Split helpers,
//! alternate encodings and paths missing from capture can be missed.
//!
//! References: RE-MD-28 (`Tower-of-Power/topemu#4946`), `MC68000PRM` (`MOVE`,
//! `ROR`, `LSR`, `LSL`, `DBcc`, `EOR`), `listing/m68k.rs:62-129,410-538`,
//! `docs/specs/md/m68000.extract.json:1206-1215,1379-1388,1415-1416,1538-1539,1580-1595,1749`,
//! `top-session/src/debug/md_evidence.rs:524-560`,
//! `top-session/src/debug/md_dma.rs:218-253`, `top-md/src/decode.rs:598-619`.

use super::{
    BTreeMap, BTreeSet, ControlFlow, InstructionFacts, Isa, ProducerId, StoreId, Target, Vec,
};
use crate::flow::{AccessRole, EffectiveAddress as Ea, Register, Update};
use alloc::vec;
use top_host_api::{
    MdCompressionCandidate as Candidate, MdCompressionReport, MdCompressionSignal as Signal,
    MdCompressionStage as Stage, MdDmaProvenance, MdEdgeCut,
    evidence::{EdgeKind, EvidenceBacking, EvidenceKind, ProducerKind},
    provenance::{ProvenanceView, TransferKind},
};

const MAX_RUN: usize = 96;
const MAX_CANDIDATES: usize = 64;

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
struct Site {
    store: StoreId,
    generation: u64,
    translation: u64,
    pc: u32,
}

impl Site {
    fn offset(self) -> u64 {
        u64::from(self.pc).wrapping_sub(self.translation)
    }
}

struct Instruction {
    site: Site,
    op: u16,
    facts: InstructionFacts,
}

impl Instruction {
    fn signal(&self, name: &'static str) -> Signal {
        Signal {
            name,
            pc: self.site.pc,
        }
    }

    fn source(&self) -> Option<Ea> {
        self.facts.operands.first().map(|operand| operand.ea)
    }

    fn dest(&self) -> Option<Ea> {
        self.facts.operands.get(1).map(|operand| operand.ea)
    }

    // Explicit writes include MOVEA and ADDQ/SUBQ. Predecrement and
    // postincrement also change the base, even on a memory read.
    fn modifies_address(&self, n: u16) -> bool {
        let reg = Register::Address(n);
        if self.facts.operands.iter().any(|operand| match operand.ea {
            Ea::Register(r) => {
                r == reg
                    && matches!(
                        operand.role,
                        AccessRole::Write | AccessRole::ReadModifyWrite
                    )
            }
            Ea::Indirect {
                register, update, ..
            } => register == reg && update != Update::None,
            _ => false,
        }) {
            return true;
        }

        // Register fields absent from operand facts. MOVEM loads omit
        // their register list, so invalidate every tracked address hint.
        let high = self.op >> 9 & 7;
        let low = self.op & 7;
        match self.op & 0xf1f8 {
            0xc148 => high == n || low == n, // EXG An,Am
            0xc188 => low == n,              // EXG Dn,Am
            _ => {
                let arithmetic =
                    matches!(self.op & 0xf1c0, 0x41c0 | 0x90c0 | 0x91c0 | 0xd0c0 | 0xd1c0); // LEA, SUBA, ADDA
                let frame = matches!(self.op & 0xfff8, 0x4e50 | 0x4e58 | 0x4e68); // LINK, UNLK, MOVE USP,An
                (arithmetic && high == n) || (frame && low == n) || self.op & 0xff80 == 0x4c80
            }
        }
    }

    fn follows(&self, previous: &Self) -> bool {
        self.site
            == Site {
                pc: previous.facts.next_pc,
                ..previous.site
            }
            && self.site.pc > previous.site.pc
            && matches!(
                previous.facts.control,
                ControlFlow::Fallthrough
                    | ControlFlow::Branch {
                        conditional: true,
                        ..
                    }
            )
    }
}

// Native cartridge fragments are one byte each. A bit per instruction
// position keeps a split mapping, stale image or missing extension from
// silently borrowing the rest of the instruction from the current bank.
fn instructions(cut: &MdEdgeCut<'_>, main: ProducerId) -> Vec<Instruction> {
    let mut consumed = BTreeMap::<Site, u16>::new();
    for (row, origin) in cut.view.records().iter().zip(&cut.origins) {
        if row.part.event.producer != main || !matches!(row.kind, EvidenceKind::Instruction { .. })
        {
            continue;
        }
        let (EvidenceBacking::Physical(span), Some(generation), Some(translation), Ok(pc)) = (
            row.backing,
            origin.generation,
            origin.mapping_revision,
            u32::try_from(row.logical),
        ) else {
            continue;
        };
        let site = Site {
            store: span.store,
            generation,
            translation,
            pc,
        };
        let Some(image) = cut
            .images
            .iter()
            .find(|i| i.store == site.store && i.generation == generation)
        else {
            continue;
        };
        let pos = row.part.byte;
        let Ok(start) = usize::try_from(span.start) else {
            continue;
        };
        if pc <= 0xff_ffff
            && pc & 1 == 0
            && pos < 10
            && site.offset().checked_add(u64::from(pos)) == Some(span.start)
            && image.bytes.get(start).copied().map(u32::from) == Some(row.data)
        {
            *consumed.entry(site).or_default() |= 1 << pos;
        }
    }
    consumed
        .into_iter()
        .filter_map(|(site, mask)| {
            let image = cut
                .images
                .iter()
                .find(|i| i.store == site.store && i.generation == site.generation)?;
            let bytes = image.bytes.get(usize::try_from(site.offset()).ok()?..)?;
            let bytes = bytes.get(..usize::try_from(mask.trailing_ones()).ok()?)?;
            let facts = Isa::M68k.decode_facts(site.pc, bytes).ok()?;
            if bytes.len() != facts.byte_len {
                return None;
            }
            let op = u16::from_be_bytes([*bytes.first()?, *bytes.get(1)?]);
            Some(Instruction { site, op, facts })
        })
        .collect()
}

fn stages(
    main: ProducerId,
    dma: &MdDmaProvenance,
    view: &ProvenanceView<'_>,
) -> BTreeMap<u32, Stage> {
    let mut by_pc = BTreeMap::new();
    let records = view.records();
    for row in &dma.records {
        let (Some(seq), Some(source)) =
            (row.staging.and_then(|s| s.writer_seq), row.transfer.source)
        else {
            continue;
        };
        let Ok(index) = records.binary_search_by_key(&seq, |r| r.seq) else {
            continue;
        };
        let writer = &records[index];
        if writer.producer != main
            || writer.kind != TransferKind::CpuWrite
            || writer.destination.span != source.span
            || seq >= row.transfer.seq
        {
            continue;
        }
        let Some(pc) = writer.context.pc.and_then(|v| u32::try_from(v).ok()) else {
            continue;
        };
        by_pc.entry(pc).or_insert(Stage {
            segment: dma.segment.0,
            writer_seq: seq,
            dma_seq: row.transfer.seq,
            work_ram_offset: source.span.start,
            target: row.target,
        });
    }
    by_pc
}

fn call_targets(cut: &MdEdgeCut<'_>, main: ProducerId) -> BTreeSet<Site> {
    cut.edges
        .iter()
        .filter_map(|edge| {
            let target = edge.key.destination;
            let scope = target.scope();
            if edge.key.kind != EdgeKind::Call || scope.plane().producer != main {
                return None;
            }
            Some(Site {
                store: scope.plane().store,
                generation: scope.occurrence().ordinal,
                translation: MdEdgeCut::translation(target.logical(), target.physical_offset()),
                pc: u32::try_from(target.logical()).ok()?,
            })
        })
        .collect()
}

/// Inspect the native MD cut without following an unobserved branch or
/// consulting the live address map. Order by store, generation, mapping and PC.
#[must_use]
pub fn detect(
    cut: &MdEdgeCut<'_>,
    main: ProducerId,
    history: Option<&(MdDmaProvenance, ProvenanceView<'_>)>,
) -> MdCompressionReport {
    let history = history.filter(|(dma, view)| {
        dma.cut == cut.cut && view.cut() == cut.cut && dma.segment == view.segment()
    });
    let staging = history
        .map(|(dma, view)| stages(main, dma, view))
        .unwrap_or_default();
    let code = if cut.view.producers().iter().any(|p| {
        p.id == main
            && matches!(p.kind, ProducerKind::Cpu { isa } if Isa::from_name(isa) == Some(Isa::M68k))
    }) {
        instructions(cut, main)
    } else {
        Vec::new()
    };
    let mut report = MdCompressionReport {
        cut: cut.cut,
        instructions: code.len(),
        dropped: cut.view.dropped,
        edge_evictions: cut.evicted,
        edge_losses: cut.lost,
        unavailable_edges: cut.unavailable,
        dma_available: history.is_some(),
        truncated: false,
        candidates: Vec::new(),
    };
    let calls = call_targets(cut, main);
    for run in code.chunk_by(|prev, next| next.follows(prev) && !calls.contains(&next.site)) {
        report.truncated |= run.len() > MAX_RUN;
        let run = &run[..run.len().min(MAX_RUN)];
        for mut candidate in [kosinski(run), nemesis(run)].into_iter().flatten() {
            if report.candidates.len() == MAX_CANDIDATES {
                report.truncated = true;
                return report;
            }
            if calls.contains(&run[0].site) {
                candidate
                    .signals
                    .push(run[0].signal("observed_call_target"));
            }
            if candidate.output_target != "vdp_data" {
                candidate.staging = staging.get(&candidate.output_pc).copied();
                if candidate.staging.is_some() {
                    candidate.output_target = "work_ram";
                    candidate
                        .caveats
                        .push("DMA writer PC has no code bank or invocation identity.");
                }
            }
            report.candidates.push(candidate);
        }
    }
    report
}

fn post(ea: Ea) -> Option<u16> {
    match ea {
        Ea::Indirect {
            register: Register::Address(n),
            update: Update::PostIncrement,
            ..
        } => Some(n),
        _ => None,
    }
}

fn indexed(ea: Ea) -> Option<(u16, Register)> {
    match ea {
        Ea::Indirect {
            register: Register::Address(n),
            index: Some(index),
            ..
        } => Some((n, index.register)),
        _ => None,
    }
}

// Require a backward branch to an actual instruction boundary, enclosing
// the operation. Bound the search so an unrelated outer loop cannot qualify.
fn loop_end(run: &[Instruction], at: usize) -> Option<usize> {
    let body = &run[at.saturating_sub(5)..=at];
    run.iter()
        .enumerate()
        .skip(at + 1)
        .take(6)
        .find_map(|(i, ins)| {
            let ControlFlow::Branch {
                target: Target::Direct(pc),
                conditional: true,
            } = ins.facts.control
            else {
                return None;
            };
            body.iter().any(|op| op.site.pc == pc).then_some(i)
        })
}

fn output_target(prefix: &[Instruction], dest: Ea) -> Option<&'static str> {
    let address = match dest {
        Ea::Absolute { address, .. } => address,
        Ea::Indirect {
            register: Register::Address(n),
            displacement: 0,
            index: None,
            update: Update::None | Update::PostIncrement,
        } if n != 7 => {
            let Some(setup) = prefix.iter().rev().find(|ins| ins.modifies_address(n)) else {
                return Some("indirect");
            };
            match (setup.op & 0xf1ff, setup.source()) {
                (0x207c, Some(Ea::Immediate(raw))) => raw & 0xff_ffff,
                (0x41f8 | 0x41f9, Some(Ea::Absolute { address, .. })) => address,
                _ => return Some("indirect"),
            }
        }
        _ => return None,
    };
    match address {
        0xc0_0000 | 0xc0_0002 => Some("vdp_data"),
        0xe0_0000..=0xff_ffff => Some("work_ram"),
        _ => None,
    }
}

fn candidate(
    run: &[Instruction],
    family: &'static str,
    signals: Vec<Signal>,
    output: usize,
) -> Option<Candidate> {
    let entry = run.first()?.site;
    let dest = run[output].dest()?;
    let target = output_target(&run[..output], dest)?;
    let mut caveats = vec![
        "Structural match only. Entry is the start of observed fallthrough, possibly inside a routine.",
    ];
    if target == "indirect" {
        caveats.push("Output address register unresolved.");
    } else if matches!(dest, Ea::Indirect { .. }) {
        caveats.push("Output hint uses a register setup, without runtime pointer values.");
    }
    Some(Candidate {
        entry_pc: entry.pc,
        store: entry.store,
        generation: entry.generation,
        offset: entry.offset(),
        family,
        confidence: "low",
        signals,
        output_pc: run[output].site.pc,
        output_target: target,
        staging: None,
        caveats,
    })
}

// MOVE.W (As)+,Dn followed by ROR.W or ROL.W #8,Dn normalizes the
// descriptor before LSR.W #1,Dn. A bare word load is insufficient.
fn descriptor(run: &[Instruction]) -> Option<(usize, usize, usize)> {
    run.windows(2).enumerate().find_map(|(load, pair)| {
        let reg = pair[0].op >> 9 & 7;
        if pair[0].op & 0xf1f8 != 0x3018 || pair[1].op & 0xfeff != (0xe058 | reg) {
            return None;
        }
        let bit = (load + 2..run.len())
            .take(4)
            .find(|&i| run[i].op == (0xe248 | reg))?;
        let branch = loop_end(run, bit)?;
        if !matches!(run[bit + 1].op >> 8, 0x64 | 0x65) {
            return None;
        }
        Some((load, bit, branch))
    })
}

fn back_reference(run: &[Instruction], at: usize) -> Option<usize> {
    let ins = &run[at];
    if ins.op >> 12 != 1 {
        return None;
    }
    let output = post(ins.dest()?)?;
    let src = ins.source()?;
    // Either address the history relative to the cursor directly, or
    // materialize that indexed address in a second advancing register.
    if indexed(src).is_some_and(|(base, _)| base == output) {
        return Some(at);
    }
    let cursor = post(src)?;
    if cursor == output {
        return None;
    }
    let setup = at.checked_sub(1)?;
    let lea = &run[setup];
    (lea.op == (0x41f0 | cursor << 9 | output)).then_some(setup)
}

fn marker_tests(run: &[Instruction], bit: u32, copy: u32) -> Option<[Signal; 2]> {
    run.windows(4).find_map(|group| {
        let [zero, exit, one, resume] = group else {
            return None;
        };
        let reg = zero.op & 7;
        let tests_zero = zero.op == (0x4a00 | reg)
            || (zero.op == (0x0c00 | reg) && zero.source() == Some(Ea::Immediate(0)));
        (tests_zero
            && exit.op >> 8 == 0x67
            && exit.source()?.address()? > copy
            && one.op == (0x0c00 | reg)
            && one.source() == Some(Ea::Immediate(1))
            && resume.op >> 8 == 0x67
            && resume.source()?.address()? == bit)
            .then(|| [zero.signal("zero_exit_test"), one.signal("one_resume_test")])
    })
}

fn kosinski(run: &[Instruction]) -> Option<Candidate> {
    let (load, bit, branch) = descriptor(run)?;
    let (copy, history, repeat) = (branch + 1..run.len())
        .find_map(|i| Some((i, back_reference(run, i)?, loop_end(run, i)?)))?;
    let mut signals = vec![
        run[load].signal("descriptor_word"),
        run[load + 1].signal("little_endian_swap"),
        run[bit].signal("lsb_shift"),
        run[bit + 1].signal("carry_branch"),
        run[branch].signal("descriptor_loop"),
        run[history].signal("output_relative_history"),
        run[copy].signal("byte_copy"),
        run[repeat].signal("copy_loop"),
    ];
    let markers = marker_tests(&run[branch + 1..copy], run[bit].site.pc, run[copy].site.pc);
    if let Some(tests) = markers {
        signals.extend(tests);
    }
    let mut found = candidate(run, "kosinski", signals, copy)?;
    if found.output_target == "vdp_data" {
        return None;
    }
    if markers.is_some() {
        found.confidence = "medium";
    } else {
        found
            .caveats
            .push("Zero and one length-code tests were not both identified.");
    }
    Some(found)
}

// Look for a loop filling the same table later indexed by a shifted
// bitstream register. Require a MOVE data load, not an address calculation.
fn table_lookup(run: &[Instruction]) -> Option<(usize, usize, usize, usize)> {
    for (write, ins) in run.iter().enumerate() {
        if !matches!(ins.op >> 12, 1 | 3) {
            continue;
        }
        let Some((table, _)) = ins.dest().and_then(indexed) else {
            continue;
        };
        let Some(end) = loop_end(run, write) else {
            continue;
        };
        for lookup in end + 1..run.len() {
            let read = &run[lookup];
            if !matches!(read.op & 0xf1c0, 0x1000 | 0x3000) {
                continue;
            }
            let Some((base, Register::Data(index))) = read.source().and_then(indexed) else {
                continue;
            };
            if base != table {
                continue;
            }
            let shift = (end + 1..lookup)
                .rev()
                .take(4)
                .find(|&i| matches!(run[i].op & 0xf0d8, 0xe048 | 0xe088) && run[i].op & 7 == index);
            let Some(shift) = shift else { continue };
            if run[end + 1..shift]
                .iter()
                .rev()
                .take(4)
                .any(|ins| matches!(ins.op & 0xf1f8, 0x1018 | 0x3018) && ins.op >> 9 & 7 == index)
            {
                return Some((write, end, shift, lookup));
            }
        }
    }
    None
}

fn nemesis(run: &[Instruction]) -> Option<Candidate> {
    let (write, end, shift, lookup) = table_lookup(run)?;
    let pixel = run[lookup].op >> 9 & 7;
    let mask = (lookup + 1..run.len()).take(5).find(|&i| {
        matches!(run[i].op & 0xfff8, 0x0200 | 0x0240 | 0x0280)
            && run[i].op & 7 == pixel
            && run[i].source() == Some(Ea::Immediate(15))
    })?;
    let pack = (mask + 1..run.len())
        .take(6)
        .find(|&i| run[i].op & 0xfff8 == 0xe988)?;
    let row = run[pack].op & 7;
    // LSL.L #4,Drow / OR.B,W,L Dpixel,Drow.
    let merge = run.get(pack + 1)?.op;
    if row == pixel || merge & 0xff3f != (0x8000 | row << 9 | pixel) || merge & 0xc0 == 0xc0 {
        return None;
    }
    let repeat = loop_end(run, pack)?;
    let mut signals = vec![
        run[write].signal("indexed_table_build"),
        run[end].signal("table_loop"),
        run[shift].signal("bitstream_shift"),
        run[lookup].signal("indexed_code_lookup"),
        run[mask].signal("nibble_mask"),
        run[pack].signal("pack_4bpp"),
        run[repeat].signal("nibble_repeat"),
    ];
    let mut output = repeat + 1;
    let mut accumulator = row;
    let op = run.get(output)?.op;
    if op & 0xfff8 == (0xb180 | row << 9) {
        signals.push(run[output].signal("xor_row"));
        accumulator = op & 7;
        output += 1;
    }
    let store = run.get(output)?;
    if store.op & 0xf03f != (0x2000 | accumulator) {
        return None;
    }
    signals.push(store.signal("longword_row_store"));
    let mut found = candidate(run, "nemesis", signals, output)?;
    if found.output_target != "indirect" {
        found.confidence = "medium";
    }
    found
        .caveats
        .push("Code lengths, decoded run counts and tile contents are unverified.");
    Some(found)
}

#[cfg(test)]
mod tests;
