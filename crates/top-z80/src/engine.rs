// SPDX-License-Identifier: MPL-2.0
//! # Z80 engine timing: interrupts, HALT, BUSREQ sampling, R and machine cycles
//!
//! Spec sections 7, 8 and 9.1-9.2. Tables A and B are in the crate
//! header (`lib.rs`, sections 9.3-9.4).
//! ## 7. Interrupts, HALT, NMI, reset sequencing
//!
//! ### 7.1 Maskable interrupt (INT) — modes and timing
//!
//! INT is **level-sensitive, active low**: it is honoured at an instruction
//! boundary iff `IFF1=1` at sampling time (and no EI-delay is in force, and
//! the CPU is not in a bus-acknowledge state) \[A-19]. On acceptance: R is
//! incremented by 1 (in addition to the increments the response itself
//! causes — net effect is exactly +1 for the acknowledge as accounted in the
//! totals below), `IFF1←0`, `IFF2←0`, HALT latch cleared, `Q←0`, and if the
//! `P` latch is set the NMOS PF-clearing glitch applies (§3.5). For a response that pushes PC (IM 1, IM 2, or an injected RST/CALL), PC is pushed
//! exactly as it stands at the acceptance boundary (the address of the next
//! instruction; from HALT, the address after the HALT opcode — §7.4). No
//! additional increment is applied on interrupt exit, from HALT or otherwise:
//! the SST `76.json` vectors finish HALT with `PC = opcode address + 1` in
//! every case, and that stored value is what gets pushed.
//!
//! | Mode | Response | Total T (acceptance through handler entry) | Bus/vector behaviour |
//! |---|---|---|---|
//! | IM 0 | Execute the instruction placed on the data bus during the special M1+IORQ acknowledge cycle (which carries 2 automatic wait states). Usually `RST n`. | (executed instruction's T) + 2. For an RST: 13 T. For a multi-byte instruction (e.g. CALL): its normal T + 2, fetched from the bus/continuation bytes with continuation bytes read from memory (UM008011-0816, IM 0 instruction entry). | Upper address bits during acknowledge: I register is *not* used. Vector byte is entirely device-supplied. |
//! | IM 1 | `RST $38` regardless of bus value and I. | 13 T. | Bus value ignored. |
//! | IM 2 | Read 16-bit handler address from `(I<<8) \| bus_byte`, low byte first; jump there. | 19 T (7 acknowledge + 6 push + 6 vector-read in Zilog's accounting). | **The low bit of the table address is the bus byte's bit 0 as supplied — it is NOT forced to 0.** Zilog's manual (p. 20, Fig. 17) claims bit 0 must be 0; Sean Young §5.2 reports hardware tests with bus `$FF` reading from `…$FF`, not `…$FE`. Spec follows the hardware test \[A-20]. |
//!
//! Decomposition for a bus-cycle core (ares accounting, which reproduces
//! the totals): IM 0/1:
//! internal wait 6 T total around the executed RST's own push sequence
//! (push = two 3-T writes; RST internal 1 T) summing to 13 T; IM 2: wait
//! 7 T + push (6 T) + two vector reads (3 T each) = 19 T; NMI: wait 5 T +
//! push (6 T) = 11 T. A core that sums M-cycles (§9.1) with these added
//! internal cycles matches SST-adjacent interrupt expectations and Zilog's
//! published totals (Zilog manual pp. 19–20; Sean Young §5.1–5.2).
//!
//! What the interrupting device puts on the bus on the Mega Drive, per mode,
//! is specified in §15 (it is `$FF` from open bus, which is why IM 0 and
//! IM 1 coincide there).
//!
//! ### 7.2 Non-maskable interrupt (NMI)
//!
//! NMI is **negative-edge-sensitive**: a high→low transition is latched and
//! honoured at the next instruction boundary regardless of IFF1/IFF2/IM
//! \[A-21]. On acceptance: R+1 (netted in the 11 T total), PC pushed,
//! `PC←$0066`, `IFF1←0`, **`IFF2` is unchanged** (Zilog's manual and some
//! secondary docs imply IFF1 is first copied to IFF2; Sean Young §5.3
//! reports a direct hardware test — nested NMI with IFF2 sampled in the
//! inner handler — proving no copy occurs), HALT cleared, Q/P handling as
//! §7.1. `RETN` (and every ED RET-form, §5.6) pops PC and copies IFF2→IFF1.
//!
//! Total: 11 T. NMI has priority over INT if both are pending at the same
//! boundary. BUSREQ has priority over NMI (Zilog manual, BUSREQ pin
//! description): a bus request at the boundary is granted first and the
//! latched NMI is taken after the bus is released (§7.5).
//!
//! **Mega Drive: NMI is not wired.** See §15.2 for the confirmation evidence;
//! the core must still implement NMI for generic-core reuse (other hosts may
//! wire it). Note the SST/z80 v1 vectors do **not** exercise interrupts at
//! all — the schema has no INT/NMI input and no file triggers one — so
//! interrupt acceptance is covered only by the T-3 custom vectors (§21).
//!
//! ### 7.3 Acceptance points and the EI/DI shadow
//!
//! \[A-22]
//!
//! - Interrupts are sampled only at instruction boundaries: after the final
//!   M-cycle of an instruction retires, before the next opcode fetch. Never
//!   mid-instruction, never mid-prefix-run (§5.4), and — for repeating block
//!   instructions — after *each iteration* (§3.6).
//! - After `EI`: the boundary immediately following EI does **not** accept a
//!   maskable interrupt; the next boundary does. (This is what makes
//!   `EI; RET` safe.) The delay is one *instruction*, not one M-cycle, and
//!   applies through prefix runs: `EI; DD 21 …` still defers past the whole
//!   `LD IX,nn`. `DI` takes effect immediately at its own boundary
//!   (IFFs already clear when the next boundary samples).
//! - INT must still be low at the sampling edge. Because the MD interrupt
//!   source holds INT low for ≈171–177 T (§15), a one-instruction EI
//!   shadow never loses the interrupt there; on a generic host with a short
//!   INT pulse it can, correctly.
//! - HALT exit uses the same rules (§7.4).
//!
//! ### 7.4 HALT
//!
//! Executing `HALT` (4 T) sets the HALT latch; PC has already advanced past
//! the HALT opcode. While halted the CPU repeats a 4-T M1 dummy cycle
//! (data read and ignored, refresh address driven, R incremented once per
//! dummy M1) with the HALT output active \[A-23]. Exit conditions, sampled
//! at each dummy M1's final T-state:
//!
//! - INT low with IFF1=1 (and no EI shadow — EI cannot execute while
//!   halted, so the shadow is whatever it was when HALT executed; HALT
//!   after EI: the first dummy boundary is subject to the shadow, in
//!   practice the interrupt arrives later anyway);
//! - an NMI edge;
//! - RESET (clears HALT without pushing PC or jumping to a handler).
//!
//! On interrupt exit, the PC as it stands — already past the HALT opcode —
//! is pushed unchanged, so the handler returns to the instruction after
//! HALT. (An earlier draft of this section also said PC is "incremented once
//! more before being pushed"; that sentence contradicted the stored-PC model
//! and the vectors, and is withdrawn: pushing HALT+2 would return one byte
//! past the next instruction.) If IFF1=0 and no NMI ever arrives, HALT never
//! exits — on the Mega Drive with NMI unwired, `DI; HALT` hangs the sound
//! CPU until a Z80 reset or bus request; that hang is correct behaviour, not
//! a core bug. ares accounts HALT as 1 T per dummy iteration in its
//! instruction-stepped scheduler (`instruction()` returns `wait(1)` when
//! halted, `instruction.cpp:5-7`) while jgenesis/GPGX count a 4-T NOP per
//! iteration; the *architectural* contract is the 4-T M1 repeat with R
//! incrementing per repeat — implementations must keep R and bus refresh
//! visible per dummy M1 even if their scheduler quantises time differently.
//!
//! ### 7.5 BUSREQ from the CPU's side
//!
//! (Generic Z80 behaviour; MD wiring in §14.) BUSREQ (active low) is sampled
//! at the rising edge of the last T-state of *any* M-cycle. If active, the
//! CPU tri-states address/data/control at the next clock edge and asserts
//! BUSACK; the grant latency is therefore bounded by the M-cycle in progress, including
//! its waits (4 T for an ordinary unstretched M1, 7 T for IM 1 acknowledge).
//! While BUSACK is asserted the CPU executes nothing, R does not increment,
//! refresh stops, and neither INT nor NMI is accepted (a pending NMI edge
//! stays latched). On BUSREQ release the CPU resumes with the next M-cycle
//! (Zilog manual pp. 11–12, Fig. 8) \[A-24].
//!
//! ## 8. The R register and refresh
//!
//! \[A-25] (Sean Young §6.1; Zilog manual p. 9: refresh occupies T3/T4 of
//! every M1, with `I` on the high address byte and `R` on the low 7 bits):
//!
//! - R bits 6–0 increment by 1 at every M1 cycle; bit 7 is never changed by
//!   incrementing. `LD R,A` loads all 8 bits; `LD A,R` reads the current
//!   value (i.e. after the increment caused by its own M1 fetches — an
//!   `LD A,R` is two M1 cycles, so the value read reflects both increments;
//!   in instruction terms: the instruction increments R by 2 before the read
//!   completes, and tests must use final-state R).
//! - Increment count per executed instruction = number of opcode-fetch M1
//!   cycles: 1 for base instructions; 2 for any instruction with exactly one
//!   of {CB, ED, DD, FD} involved or two prefix bytes consumed (including
//!   DDCB/FDCB, which is exactly 2 despite being 4 bytes); +1 per additional
//!   chained DD/FD byte; +1 when an interrupt (INT any mode, or NMI) is
//!   accepted; repeating block instructions add 2 per iteration.
//! - During HALT, each dummy M1 adds 1. During BUSACK, 0.
//! - Reset forces R←0 (all 8 bits). Power-on R is undefined (implementations
//!   §1.2).
//!
//! Note the asymmetry that traps implementers: a *stray* prefix byte that is
//! immediately consumed by a non-HL instruction (e.g. `DD 00`) still counts
//! its M1 — R rises by 2 for the pair and time rises by 8 T.
//!
//! ## 9. Timing model — building a bus-cycle core
//!
//! ### 9.1 Machine-cycle alphabet
//!
//! Every instruction is a sequence of these M-cycles; a bus-cycle core steps
//! exactly this alphabet and charges external wait states per bus cycle.
//! T-counts include no external WAIT (on the Mega Drive there is no WAIT
//! source for Z80 RAM; external-bus accesses are handled by the Part B
//! penalty/stall rules instead, §12, §14) [A-26]:
//!
//! | M-cycle kind | T | Bus activity | Notes |
//! |---|---|---|---|
//! | Opcode fetch (M1) | 4 | Read at PC, PC++; refresh (IR on address bus, RFSH) during T3–T4 | Every opcode/prefix byte fetch is one M1. Interrupt-acknowledge replaces the data-read with IORQ+M1 and adds 2 automatic TW (accounted in §7 totals). |
//! | Operand fetch | 3 | Read at PC, PC++ | Immediate and displacement bytes, and the final DDCB/FDCB opcode. CB and ED second opcode bytes are M1 fetches (§§5, 8). |
//! | Memory read | 3 | Read at address | Data reads incl. (HL), stack pops (each byte), vector reads. |
//! | Memory write | 3 | Write at address | Data writes incl. stack pushes (each byte). |
//! | I/O read / write | 4 | Access at 16-bit port address | Includes the 1 automatic TW Zilog inserts in every I/O cycle (manual p. 10, Fig. 7). |
//! | Internal operation | 3, 4, or 5 as a separate M-cycle (§9.2) | No bus | Address computation, 16-bit ALU halves and condition evaluation. Other internal T-states extend a bus M-cycle (§9.2). |
//!
//! Worked decomposition (validates the alphabet against Table B totals):
//! `LD (IX+d),n` = M1(DD) 4 + M1(op) 4 + operand(d) 3 + operand(n) 3 +
//! internal 2 + write 3 = 19 T. `IN A,(n)` = M1 4 + operand 3 + I/O read
//! 4 = 11 T. `CALL nn` = M1 4 + operand 3 + operand 3 + internal 1 +
//! push 3 + push 3 = 17 T. `LDIR` iteration that repeats = ED M1 4 +
//! opcode M1 4 + read 3 + write 3 + internal 2 + repeat-internal 5 = 21 T;
//! final iteration omits the 5 = 16 T.
//!
//! ### 9.2 Internal-cycle additions (per instruction, beyond bus cycles)
//!
//! These are the non-bus T counts a bus-cycle core must insert (taken from
//! the reference cores' `wait()` accounting, cross-checked so that
//! alphabet sums equal Table B; "—" = none):
//!
//! | Instruction | Internal T | Where |
//! |---|---|---|
//! | `INC/DEC rr` (16-bit, incl. IX/IY/SP) | 2 | after M1 |
//! | `LD SP,HL/IX/IY` | 2 (prefixed total 10 = 4+4+2) | after M1 |
//! | `ADD/ADC/SBC HL,rr` (16-bit ALU) | 4 + 3 in two internal M-cycles (7 total) | between M1 and completion |
//! | `CALL nn` taken; `CALL cc` taken | 1 | after operand fetch, before pushes |
//! | `RET cc` | 1 | before condition test completes (paid taken or not) |
//! | `JR cc,e` / `JR e` taken; `DJNZ` taken | 5 | after displacement fetch |
//! | `DJNZ` (always) | 1 | B decrement, before displacement use |
//! | `RST n` | 1 | before pushes |
//! | `PUSH qq` | 1 | before the two writes |
//! | `EX (SP),rr` | 1 + 2 around the writes (reads 3+3, internal 1, writes 3+3, trailing 2) | totals 19/23 T |
//! | `(IX+d)` displacement address computation | 5 (indexed loads/ALU) — folded into the 19 T indexed totals; `LD (IX+d),n` uses 2 instead (deferral: displacement internal overlaps the `n` fetch; net totals identical) | after displacement fetch |
//! | `INC/DEC (HL)`, `INC/DEC (IX+d)`, CB `(HL)`/`(IX+d)` read-modify-write | 1 | between read and write |
//! | `RLD/RRD` | 4 | between read and write |
//! | Block single-step (`LDI` family) | 2 (transfer), 5 (compare) | after the write for transfer, after the read for compare |
//! | Block repeat extra (taken) / `INIR` etc. | 5 | before PC−=2 re-fetch; total repeating iteration 21 T |
//! | `IN r,(C)` / `OUT (C),r` transfer setup | **none** — 12 T = M1 4 + M1 4 + I/O 4 exactly (SST pin traces for `ED 40/41` show no internal T; do not insert one) |
//! | Block I/O transfer setup | 1 | `INI/IND`: between the opcode fetches and the I/O read; `OUTI/OUTD`: before the `(HL)` memory read |
//! | `LD A,I / LD A,R / LD I,A / LD R,A` | 1 | the 9th T (2 M1 = 8 + 1) |
//! | Interrupt acceptance | §7.1 decomposition | — |
//!
//! #### Machine-cycle boundaries for the internal runs
//!
//! Each item between commas is one M-cycle. BUSREQ samples on its last T
//! (§7.5). These partitions follow the instruction timing boxes in Zilog
//! UM008011-0816, *Z80 Instruction Description* (`official` for documented
//! encodings). Index-half and SLL aliases inherit the corresponding register
//! or memory partition (§5, `consensus` for total time, `single-source` for
//! the inferred partition). In the indexed CB family the five-T cycle reads
//! the final opcode and contains two internal T. The four-T cycle after it
//! reads the operand and contains one internal T.
//!
//! | Family | Internal T and BUSREQ boundary |
//! |---|---|
//! | INC/DEC rr, LD SP,rr | Extend opcode M1 to 6 T. |
//! | LD I/R transfers, PUSH, RST, RET cc, DJNZ, block I/O | Extend opcode M1 to 5 T. BUSREQ can intervene before the following operand or stack access. |
//! | ADD/ADC/SBC rr,ss | Separate internal cycles of 4, 3 T after opcode M1. |
//! | Taken JR/DJNZ | Separate 5-T cycle after displacement read. |
//! | Taken CALL | High immediate-byte read extends to 4 T. |
//! | EX (SP),rr | Second read extends to 4 T and last write extends to 5 T. Writes are high address then low address (below). |
//! | Indexed memory address calculation | Separate 5-T cycle after displacement, except immediate store (immediate read extends to 5 T) and indexed CB (above). |
//! | Memory INC/DEC and CB memory operations including BIT | Operand read extends to 4 T. |
//! | RLD/RRD | Separate 4-T cycle between operand read and write. |
//! | Block transfer / compare | Transfer write extends to 5 T. Compare has a separate 5-T internal cycle after its read. |
//! | Block repeat | Separate 5-T cycle after the single-step sequence, including repeated block I/O. Each iteration ends at an interrupt boundary. |
//! | Ordinary port IN/OUT | I/O cycle is 4 T including automatic wait. No separate internal cycle. |
//!
//! INI/IND use M1(4), M1(5), port read(4), memory write(3). The Zilog
//! timing box for INI prints 4,5,3,4 despite describing the port read
//! first. Bus order and port duration follow §3.6 and the manual's Fig. 7
//! (`consensus`). OUTI/OUTD use 4,5,3,4 in memory-read/port-write order.
//! For interrupt entry and HALT see §7 and the response rows in the extract.
//!
//! #### `EX (SP),rr` bus order
//!
//! Unprefixed `EX (SP),HL` is five M-cycles, 19 T, with no external waits
//! (Zilog UM008007-0715 and the instruction-description timing box,
//! `official`). Zilog's lumping is M1 of 4, a 3 T read, a 4 T second read,
//! a 3 T write and a 5 T last write. The external strobes inside that
//! lumping, from the visual6502 half-cycle trace published by Floh on
//! 6 December 2021
//! (<https://floooh.github.io/2021/12/06/z80-instruction-timing.html>,
//! section "EX (SP),HL"), are:
//!
//! | T | Bus |
//! |---|---|
//! | 1–4 | Opcode fetch of `E3`. |
//! | 5–7 | Memory read at `SP`. `WZL` takes that byte at the end of T7. |
//! | 8–10 | Memory read at `SP+1`. `WZH` takes that byte at the end of T10. `WZ` is then the word that was on the stack. |
//! | 11 | No `/MREQ`. On that trace, `SP` becomes `SP+1` in the second half of T11. |
//! | 12–14 | Memory write of the register pair's high byte to `SP+1`. `/WR` is active in T13. On that trace, `SP` returns to its original value on that write edge. |
//! | 15–17 | Memory write of the low byte to the original `SP`. `/WR` is active in T16. |
//! | 18–19 | No `/MREQ`. The register pair is replaced by `WZ` during T18. |
//!
//! Reads are low address then high address. Writes are high address and
//! high byte first, then low address and low byte. Retired `SP` equals the
//! `SP` at the start. `WZ` at retirement is the word that was read (§4).
//!
//! `DD E3` and `FD E3` are the same body after one extra 4 T prefix M1,
//! 23 T total, with `IX` or `IY` in place of `HL`.
//!
//! Confidence of the M-cycle lengths: `official`. Confidence of the address
//! order and of which byte moves on which write: `hw-measured` (die
//! analysis of the visual6502 netlist; Floh notes the decapped die may be a
//! Z8400 and that the netlist disagrees with production parts on other
//! undocumented corners). The same high-then-low write order is in all
//! 1,000 vectors of each of `e3.json`, `dd e3.json` and `fd e3.json` at
//! SingleStepTests/z80@ebe1875. Those vectors agree with the die trace, so
//! they are not exceptions (CLEAN-ROOM: an exception is for a die model
//! that disagrees with generated vectors). One ares revision inserts the
//! internal waits in the same places but writes the low address first.
//! That call order is not the pin order. A core follows the trace above.
//!
//! The intermediate `SP` bump is visible on that one published trace and
//! is not a separate final-state field (retirement `SP` is unchanged). A
//! cycle-exact core that can be observed mid-instruction uses this bump.
//! It was not re-measured on a Mega Drive logic analyser.
//!
//! #### Opcode length before the last-T sample
//!
//! Some M1 cycles are 5 T or 6 T because of internal work after the opcode
//! byte is known (§9.2 rows that extend opcode M1). BUSREQ is sampled on
//! the last T of the M-cycle, and that edge moves when the M-cycle grows
//! (ADR-0004, `FromEnd(1)`; ADR-0002 §4.2, the sample is its own phase and
//! is not retaken). The composition therefore has to know the opcode byte
//! before it publishes that sample. The byte is on the data bus by the end
//! of T2 of an M1 fetch (Floh's opcode-fetch trace: the instruction
//! register loads in the second half of T2), which is before the last T of
//! a 4, 5 or 6 T M1.
//!
//! Under ADR-0007 §3,
//! the composition supplies the byte at the bus effect and the sample edge
//! for the unextended cycle. The core decodes the byte, charges the
//! extension as internal clocks, and moves the sample and M-cycle end by
//! those clocks. The core therefore supplies the final sample edge for
//! scheduling. Retries retain the result and its timing, and the bus
//! becomes free at the end of the unextended record.
use top_bus::{
    Access, Bus, Cycle, CycleKind, CycleReq, Finish, InputKind, Limit, Master, ProbeEvent,
    SampleAt, SampleState, Sampled, Size, Stop, Timing,
};
use top_time::Time;

use crate::{
    Commit, Cond, DECODE, EDGE_LIST, ENTRIES, Edge, Kind, MICRO_OPS, NODE_EDGES, SPECIAL, Segment,
    Silicon, Space, TIMINGS, Target, Z80, Z80Inputs,
    alu::PV,
    operands::pair,
    state::{Decode, Pos, ResetFetch, ResultLatch, SampleInputs},
    tables::INDEXED_OPCODE_EXTRA_CLOCKS,
};

fn decode_uop(space: Space, opcode: u8, decode: Decode) -> (u16, Segment, u16) {
    let entry = DECODE[space as usize][usize::from(opcode)];
    let form = ENTRIES[usize::from(entry)];
    if decode == Decode::Im0 {
        (
            entry,
            Segment::Im0,
            form.im0_start.expect("generated IM 0 entry"),
        )
    } else {
        (entry, Segment::Normal, form.start)
    }
}

pub(crate) fn edge_for(upc: u16, cond: Cond) -> Option<Edge> {
    let span = NODE_EDGES[usize::from(upc)];
    span.get(&EDGE_LIST)
        .expect("generated Z80 edge span")
        .iter()
        .find(|edge| edge.cond.raw() == cond.raw())
        .copied()
}

/// Trial only: clocks per fetch address and data reads per address and
/// fetch address, written to `Z80_HIST`.
#[allow(clippy::pedantic)]
fn trial(kind: CycleKind, addr: u32, clock: u64) {
    extern crate std;
    use core::sync::atomic::{AtomicU64, Ordering::Relaxed};
    use std::io::Write;
    static CLOCKS: [AtomicU64; 0x1_0000] = [const { AtomicU64::new(0) }; 0x1_0000];
    static READS: std::sync::Mutex<std::collections::BTreeMap<(u64, u32), u64>> =
        std::sync::Mutex::new(std::collections::BTreeMap::new());
    static LAST: AtomicU64 = AtomicU64::new(0);
    static PC: AtomicU64 = AtomicU64::new(0);
    static TOTAL: AtomicU64 = AtomicU64::new(0);
    let addr = addr & 0xffff;
    if kind != CycleKind::Fetch {
        if (kind == CycleKind::Read && addr >= 0xc000) || kind == CycleKind::IoRead {
            let port = if kind == CycleKind::IoRead { 0x1_0000 } else { 0 };
            let key = (PC.load(Relaxed), addr | port);
            *READS.lock().unwrap().entry(key).or_insert(0) += 1;
        }
        return;
    }
    let spent = clock.wrapping_sub(LAST.swap(clock, Relaxed));
    let pc = PC.swap(u64::from(addr), Relaxed);
    // A loaded state moves the clock.
    if spent < 4096 {
        CLOCKS[pc as usize].fetch_add(spent, Relaxed);
    }
    if (TOTAL.fetch_add(1, Relaxed) + 1) % 1_000_000 == 0 {
        if let Some(path) = std::env::var_os("Z80_HIST") {
            let mut out = std::string::String::new();
            for (pc, n) in CLOCKS.iter().enumerate() {
                let n = n.load(Relaxed);
                if n != 0 {
                    out += &std::format!("c {pc:04x} {n}\n");
                }
            }
            for ((pc, at), n) in READS.lock().unwrap().iter() {
                out += &std::format!("r {pc:04x} {at:05x} {n}\n");
            }
            let _ = std::fs::File::create(path).map(|mut f| f.write_all(out.as_bytes()));
        }
    }
}

const fn next_r(r: u8) -> u8 {
    (r & 0x80) | (r.wrapping_add(1) & 0x7f)
}

pub(crate) const fn bus_kind(kind: Kind) -> Option<CycleKind> {
    match kind {
        Kind::Opcode | Kind::DummyM1 => Some(CycleKind::Fetch),
        Kind::Operand | Kind::Read => Some(CycleKind::Read),
        Kind::Write => Some(CycleKind::Write),
        Kind::PortRead => Some(CycleKind::IoRead),
        Kind::PortWrite => Some(CycleKind::IoWrite),
        Kind::Acknowledge => Some(CycleKind::Iack),
        Kind::Internal | Kind::Reset => None,
    }
}

enum ResetPhase {
    Proceed,
    Spent,
    Open,
    Stop(Stop),
}

impl Master for Z80 {
    type Inputs = Z80Inputs;

    fn now(&self) -> u64 {
        self.st.now
    }

    #[allow(clippy::too_many_lines)] // One exhaustive, ordered phase dispatch.
    fn run<B: Bus>(&mut self, bus: &mut B, inputs: &Z80Inputs, limit: Limit) -> Stop {
        for _ in 0..limit.steps {
            #[cfg(feature = "phase-measurement")]
            let phase_edge = self.st.now;
            let bound = limit.until.min(bus.until());
            if inputs.reset.edge_id != self.st.reset_seen {
                match self.reset_before_phase(bus, inputs, bound) {
                    ResetPhase::Spent => {
                        #[cfg(feature = "phase-measurement")]
                        bus.phase_step(phase_edge);
                        if B::COUNT_STEPS {
                            bus.step();
                        }
                        continue;
                    }
                    ResetPhase::Stop(stop) => {
                        #[cfg(feature = "phase-measurement")]
                        if stop == Stop::Dormant {
                            bus.phase_step(phase_edge);
                        }
                        if B::COUNT_STEPS && stop == Stop::Dormant {
                            bus.step();
                        }
                        return stop;
                    }
                    ResetPhase::Open if self.st.now < bound => return Stop::Blocked,
                    ResetPhase::Proceed | ResetPhase::Open => {}
                }
            }
            let early = self.st.now >= bound;
            if early
                && (self.st.pos != Pos::Finish
                    || self.st.effect_at.is_none()
                    || inputs.reset.edge_id != self.st.reset_seen)
            {
                return Stop::Bound;
            }
            match self.st.pos {
                Pos::Boundary => {
                    if self.st.busack {
                        if !self.release_bus(bus, inputs) {
                            return Stop::Dormant;
                        }
                        #[cfg(feature = "phase-measurement")]
                        bus.phase_step(phase_edge);
                        if B::COUNT_STEPS {
                            bus.step();
                        }
                        continue;
                    }
                    self.begin_fetch(bus);
                }
                Pos::Pre => {
                    if self.st.busack {
                        if !self.release_bus(bus, inputs) {
                            return Stop::Dormant;
                        }
                        #[cfg(feature = "phase-measurement")]
                        bus.phase_step(phase_edge);
                        if B::COUNT_STEPS {
                            bus.step();
                        }
                        continue;
                    }
                    if !self.start_phase(bus) {
                        return Stop::Blocked;
                    }
                }
                Pos::Start | Pos::Open => {
                    if let Some(stop) = self.request(bus, limit.until) {
                        #[cfg(feature = "phase-measurement")]
                        if stop == Stop::Dormant {
                            bus.phase_step(phase_edge);
                        }
                        if B::COUNT_STEPS && stop == Stop::Dormant {
                            bus.step();
                        }
                        return stop;
                    }
                }
                Pos::InCycle => {
                    self.st.sample.state = SampleState::Taken;
                    self.st.sample.seen = inputs.sampled();
                    if self.st.result.is_some() || self.internal_cycle() {
                        if let Some(stop) = self.commit_cycle(bus) {
                            #[cfg(feature = "phase-measurement")]
                            bus.phase_step(phase_edge);
                            if B::COUNT_STEPS {
                                bus.step();
                            }
                            return stop;
                        }
                    } else {
                        self.await_result();
                    }
                }
                Pos::Finish => {
                    if let Some(stop) = self.finish_result(bus) {
                        if early && stop == Stop::Blocked {
                            return Stop::Bound;
                        }
                        if stop == Stop::Blocked
                            && inputs.reset.edge_id != self.st.reset_seen
                            && self.check_reset(bus, inputs, bound, true)
                        {
                            #[cfg(feature = "phase-measurement")]
                            bus.phase_step(phase_edge);
                            if B::COUNT_STEPS {
                                bus.step();
                            }
                            continue;
                        }
                        #[cfg(feature = "phase-measurement")]
                        if stop == Stop::Dormant {
                            bus.phase_step(phase_edge);
                        }
                        if B::COUNT_STEPS && stop == Stop::Dormant {
                            bus.step();
                        }
                        return stop;
                    }
                }
                Pos::EndBoundary => {
                    let sample = core::mem::take(&mut self.st.sample);
                    self.st.pos = Pos::Boundary;
                    self.end_boundary(bus, sample.seen, false, sample.edge);
                }
                Pos::Reset => {
                    if !self.exit_reset(bus, inputs, bound) {
                        return Stop::Dormant;
                    }
                }
                Pos::HaltSample => {
                    let at = self.st.now;
                    if !self.st.special_reset_pending
                        && inputs.busreq.level == 0
                        && !self.interrupt_pending(&inputs.sampled())
                    {
                        return Stop::Dormant;
                    }
                    self.st.now = at.saturating_add(self.period());
                    self.st.regs.r = next_r(self.st.regs.r);
                    self.st.seq = self.st.seq.wrapping_add(1);
                    self.st.pos = Pos::Boundary;
                    self.st.busack = inputs.busreq.level != 0;
                    self.resume_halt_for_special_reset();
                    self.end_boundary(bus, inputs.sampled(), self.st.busack, at);
                    if self.st.busack {
                        self.signal(bus, InputKind::Dormant, self.st.now);
                        #[cfg(feature = "phase-measurement")]
                        bus.phase_step(phase_edge);
                        if B::COUNT_STEPS {
                            bus.step();
                        }
                        return Stop::Dormant;
                    }
                }
            }
            #[cfg(feature = "phase-measurement")]
            bus.phase_step(phase_edge);
            if B::COUNT_STEPS {
                bus.step();
            }
        }
        Stop::Bound
    }

    fn skip_to(&mut self, edge: u64) {
        let delta = edge.saturating_sub(self.st.now);
        if self.st.pos == Pos::HaltSample {
            let stride = 4 * self.period();
            let cycles = delta / stride;
            self.st.now += cycles * stride;
            let advance = cycles.to_le_bytes()[0];
            let r = self.st.regs.r;
            self.st.regs.r = (r & 0x80) | (r.wrapping_add(advance) & 0x7f);
            let [low, mid_low, mid_high, high, ..] = cycles.to_le_bytes();
            self.st.seq = self
                .st
                .seq
                .wrapping_add(u32::from_le_bytes([low, mid_low, mid_high, high]));
        } else if self.st.busack || self.st.pos == Pos::Reset {
            self.st.now += delta - delta % self.period();
        }
    }
}

impl Z80 {
    /// Whether a board-level hold may pause this phase without dropping a
    /// granted bus access, an in-cycle sample or an owed retirement.
    #[must_use]
    pub const fn can_suspend_execution(&self) -> bool {
        matches!(
            self.st.pos,
            Pos::Boundary | Pos::Pre | Pos::Start | Pos::HaltSample
        )
    }

    /// Resume an ungranted phase on a legal T-state after a board-level hold.
    ///
    /// # Panics
    /// A granted or internally timed phase must finish before this call.
    pub fn resume_suspended(&mut self, edge: u64) {
        assert!(self.can_suspend_execution());
        if self.st.now < edge {
            self.st.now = edge;
            if self.st.pos == Pos::Start {
                self.st.req.request.edge = edge;
                self.st.before_probed = false;
            }
        }
    }

    /// Clock after a dormant span; refresh and sequence counters are committed
    /// by `Master::skip_to` before the next CPU entry or canonical cut.
    #[must_use]
    pub fn skipped_now(&self, edge: u64) -> u64 {
        let stride = if self.st.pos == Pos::HaltSample {
            4 * self.period()
        } else if self.st.busack || self.st.pos == Pos::Reset {
            self.period()
        } else {
            return self.st.now;
        };
        self.st.now + edge.saturating_sub(self.st.now) / stride * stride
    }

    /// Validate the board's receipt and return the next phase edge of the CPU.
    /// `decided` is the reset capture the composition last settled with this
    /// CPU. The CPU records a capture as seen in the step that calls
    /// `abandon` or `dismiss`, so the two agree at every cut.
    ///
    /// # Errors
    /// The continuation cannot consume the board's request or timing, or
    /// the two sides disagree on the last reset capture they settled.
    pub fn validate_transaction(
        s: &crate::Z80State,
        record: &top_bus::Transaction,
        decided: u64,
    ) -> Result<u64, top_state::StateError> {
        use top_bus::RecordPhase;
        if s.reset_seen != decided {
            return Err(top_state::StateError::InvalidScalar);
        }
        let phase_kind = match s.decode {
            Decode::None => MICRO_OPS
                .get(usize::from(s.upc))
                .and_then(|op| bus_kind(op.kind)),
            Decode::M1 => Some(CycleKind::Fetch),
            Decode::Indexed => Some(CycleKind::Read),
            Decode::Im0 => Some(CycleKind::Iack),
        };
        let receipt = matches!(s.pos, Pos::Open | Pos::Finish | Pos::InCycle);
        let live = record.phase() != RecordPhase::Idle && !record.is_abandoned();
        if s.pos == Pos::Start && (phase_kind != Some(s.req.kind) || s.req.request.edge != s.now) {
            return Err(top_state::StateError::InvalidScalar);
        }
        if live {
            let timing = record.timing();
            // Every granted Z80 M-cycle has a sample. finish() can
            // acknowledge an early sample, but only after the CPU took it.
            if record.phase() != RecordPhase::Posted
                && (timing.sample == SampleAt::None && s.sample.state != SampleState::Taken
                    || matches!(s.req.kind, CycleKind::Fetch | CycleKind::Iack)
                        && timing.sample != SampleAt::Open
                        && !timing.result_first())
            {
                return Err(top_state::StateError::InvalidScalar);
            }
            // The CPU takes an in-cycle sample at its own edge. At Finish it
            // therefore holds the sample exactly when the record's sample
            // edge came before the effect; a later sample is still owed and
            // arrives with the result.
            if s.pos == Pos::Finish
                && let (SampleAt::At(sample), Some(effect)) = (timing.sample, timing.effect)
                && (s.sample.state == SampleState::Taken) != (sample < effect)
            {
                return Err(top_state::StateError::InvalidScalar);
            }
            if !(receipt || s.pos == Pos::Start)
                || receipt == (record.phase() == RecordPhase::Posted)
                || s.result.is_some()
                || record.req() != &s.req
                || phase_kind != Some(s.req.kind)
                || receipt
                    && (timing.grant != s.grant_at
                        || s.effect_at.is_some() && timing.effect != s.effect_at
                        // Only a wait the CPU saw open (Pos::Open) learns its
                        // effect after the grant.
                        || s.effect_at.is_none()
                            && timing.effect.is_some()
                            && s.pos != Pos::Open
                        || s.pos == Pos::InCycle && timing.sample != SampleAt::At(s.sample.edge))
            {
                return Err(top_state::StateError::InvalidScalar);
            }
        } else if matches!(s.pos, Pos::Open | Pos::Finish)
            || s.pos == Pos::InCycle && phase_kind.is_some() && s.result.is_none()
        {
            return Err(top_state::StateError::InvalidScalar);
        }
        Ok(s.now)
    }

    fn period(&self) -> u64 {
        u64::from(self.cfg.period.get())
    }

    fn signal<B: Bus>(&self, bus: &mut B, kind: InputKind, at: u64) {
        if B::OBSERVED {
            bus.probe(&ProbeEvent::Accept {
                master: self.cfg.master,
                kind,
                at,
            });
        }
    }

    fn set_entry(&mut self, entry: u16) {
        if let Some(form) = ENTRIES.get(usize::from(entry)) {
            self.st.entry = entry;
            self.st.segment = Segment::Normal;
            self.st.upc = form.start;
            self.st.decode = Decode::None;
            self.st.pos = Pos::Pre;
        }
    }

    fn reset_before_phase<B: Bus>(
        &mut self,
        bus: &mut B,
        inputs: &Z80Inputs,
        bound: u64,
    ) -> ResetPhase {
        if self.st.pos == Pos::Start && bus.granted(self.cfg.master, self.st.seq) {
            self.request(bus, bound);
            return ResetPhase::Spent;
        }
        let open = self.st.pos == Pos::Open;
        if open
            || (self.st.pos == Pos::InCycle
                && self.st.effect_at.is_none()
                && self.st.result.is_none()
                && !self.internal_cycle())
        {
            // A reissue starts nothing for a granted record; it returns where
            // the record stands (ADR-0007 §5). Take any change before deciding.
            match bus.cycle(&self.st.req) {
                Access::Granted(timing) if timing.effect.is_some() => {
                    self.accept_timing(timing, false);
                    return ResetPhase::Spent;
                }
                Access::Done(cycle) => {
                    self.note_grant(cycle.grant);
                    return self
                        .take_result(bus, cycle)
                        .map_or(ResetPhase::Spent, ResetPhase::Stop);
                }
                Access::Granted(_) | Access::Posted => {}
            }
        }
        if self.check_reset(bus, inputs, bound, open) {
            ResetPhase::Spent
        } else if open {
            ResetPhase::Open
        } else {
            ResetPhase::Proceed
        }
    }

    fn check_reset<B: Bus>(
        &mut self,
        bus: &mut B,
        inputs: &Z80Inputs,
        bound: u64,
        refused: bool,
    ) -> bool {
        let reset = inputs.reset;
        let halted = self.st.pos == Pos::HaltSample;
        let t2 = if halted && reset.since > self.st.now {
            // HaltSample is T4 of a dummy M1. A dormant core has begun the
            // next one, so a later capture is read against its T2.
            Some(self.st.now.saturating_add(2 * self.period()))
        } else if halted {
            self.st.now.checked_sub(2 * self.period())
        } else {
            self.st.m1_t2
        };
        let at_t2 = t2 == Some(reset.since);
        let decision = reset
            .since
            .saturating_add(if at_t2 { self.period() } else { 0 });
        let at = self.st.now.max(decision);
        if at >= bound
            || (at_t2 && self.st.now < decision && !refused && self.st.pos != Pos::HaltSample)
        {
            return false;
        }

        if at_t2 && reset.released == Some(decision) {
            bus.dismiss(self.cfg.master, at);
            self.st.reset_seen = reset.edge_id;
            self.st.special_reset_pending = true;
            if halted && at > self.st.now {
                // §1.2: the dummy M1 that saw the pulse completes. Its own
                // HaltSample, after the decision, takes the special reset.
                let stride = 4 * self.period();
                let ahead = (at - self.st.now).div_ceil(stride) * stride;
                self.skip_to(self.st.now.saturating_add(ahead));
            }
        } else {
            let free = bus.abandon(self.cfg.master, at);
            let seq = self.st.seq.wrapping_add(1);
            self.st = Self::new(self.cfg, self.st.regs, free).st;
            self.st.seq = seq;
            self.st.reset_seen = reset.edge_id;
            self.st.nmi_accepted = inputs.nmi.edge_id;
            let reset = ENTRIES[usize::from(SPECIAL.reset)].start;
            self.prepare(MICRO_OPS[usize::from(reset)].act.into());
            self.st.pos = Pos::Reset;
            bus.interrupt_at(None);
            if B::OBSERVED {
                bus.probe_reset(self.cfg.master, at, free);
            }
        }
        true
    }

    fn exit_reset<B: Bus>(&mut self, bus: &mut B, inputs: &Z80Inputs, bound: u64) -> bool {
        let exit = self.st.now.max(inputs.reset.released.unwrap_or(0));
        if inputs.reset.level != 0 || exit >= bound {
            return false;
        }
        bus.exit_reset(self.cfg.master, exit);
        self.st.now = exit;
        self.st.nmi_accepted = inputs.nmi.edge_id;
        self.signal(bus, InputKind::Wake, exit);
        self.st.busack = inputs.busreq.level != 0;
        self.st.pos = Pos::Boundary;
        if self.st.busack {
            self.signal(bus, InputKind::Dormant, exit);
        }
        true
    }

    fn begin_fetch<B: Bus>(&mut self, bus: &mut B) {
        if self.st.special_reset_pending && self.st.reset_fetch != ResetFetch::HaltOpcode {
            self.st.special_reset_pending = false;
            self.st.halt = false;
            self.st.reset_fetch = ResetFetch::Dummy;
            self.set_entry(SPECIAL.halt);
        } else if self.st.halt {
            if self.cfg.private_ram_halt && self.st.regs.pc < 0x4000 {
                self.st.now = self.st.now.saturating_add(3 * self.period());
                self.st.pos = Pos::HaltSample;
            } else {
                self.set_entry(SPECIAL.halt);
            }
        } else {
            if !self.st.instruction_active {
                self.st.instruction_active = true;
                self.st.instruction_pc = u32::from(self.st.regs.pc);
                if B::OBSERVED {
                    if B::RULE_REGISTERS
                        && bus.wants_pc_registers(self.cfg.master, u32::from(self.st.regs.pc))
                    {
                        bus.pc_registers(self.st.regs.sample());
                    }
                    bus.probe(&ProbeEvent::Insn {
                        master: self.cfg.master,
                        pc: u32::from(self.st.regs.pc),
                        at: self.st.now,
                    });
                }
            }
            self.st.pos = Pos::Pre;
            self.st.space = Space::Base;
            self.st.decode = Decode::M1;
        }
    }

    fn start_phase<B: Bus>(&mut self, bus: &mut B) -> bool {
        self.st.cond = Cond::Next.raw();
        self.st.result = None;
        self.st.effect_at = None;
        self.st.sample = Sampled::default();
        self.st.before_probed = false;
        let (kind, extra) = match self.st.decode {
            Decode::M1 => (Kind::Opcode, 0),
            Decode::Indexed => (Kind::Operand, INDEXED_OPCODE_EXTRA_CLOCKS),
            Decode::Im0 => (Kind::Acknowledge, 0),
            Decode::None => {
                let Some(uop) = MICRO_OPS.get(usize::from(self.st.upc)) else {
                    return false;
                };
                let timing = TIMINGS[usize::from(uop.timing)];
                self.st.cond = self.prepare(uop.act.into()).raw();
                if bus_kind(uop.kind).is_none() {
                    // Reset pin qualification belongs to the physical clock grid.
                    let clocks = u64::from(if uop.kind.is_reset() {
                        u32::from(timing.t)
                    } else {
                        bus.charge(u16::from(timing.t))
                    });
                    self.st.next_edge = self.st.now.saturating_add(clocks * self.period());
                    if timing.busreq_t.is_some() {
                        self.sample_due(self.st.next_edge.saturating_sub(self.period()));
                    } else {
                        self.st.now = self.st.next_edge;
                        self.st.pos = Pos::Reset;
                    }
                    return true;
                }
                (uop.kind, timing.extra_clocks)
            }
        };
        let Some(cycle_kind) = bus_kind(kind) else {
            return false;
        };
        let addr = if kind.uses_pc() {
            self.st.regs.pc
        } else {
            self.st.addr
        };
        // R is incremented at commit (ADR-0004 §4). Only its low seven bits drive refresh.
        let refresh = kind
            .refreshes()
            .then(|| pair(self.st.regs.i, self.st.regs.r & 0x7f));
        self.st.req = CycleReq {
            master: self.cfg.master,
            seq: self.st.seq,
            kind: cycle_kind,
            addr: u32::from(addr),
            size: Size::Byte,
            data: if cycle_kind.is_write() {
                u32::from(self.st.write)
            } else {
                0
            },
            request: Time {
                domain: self.cfg.domain,
                edge: self.st.now,
            },
            fc: 0,
            refresh,
            extra_clocks: extra,
        };
        self.st.pos = Pos::Start;
        true
    }

    fn request<B: Bus>(&mut self, bus: &mut B, until: u64) -> Option<Stop> {
        let req = self.st.req;
        if !self.st.before_probed {
            if B::ACCESS_PROBES {
                bus.probe(&ProbeEvent::Before {
                    master: req.master,
                    addr: req.addr,
                    kind: req.kind,
                    at: req.request.edge,
                });
                if self.st.now >= until.min(bus.until()) {
                    return Some(Stop::Bound);
                }
            }
            self.st.before_probed = true;
        }
        let was_open = self.st.pos == Pos::Open;
        match bus.cycle(&req) {
            Access::Posted => Some(Stop::Blocked),
            Access::Granted(timing) => self.accept_timing(timing, was_open),
            Access::Done(cycle) => {
                self.note_grant(cycle.grant);
                self.take_result(bus, cycle)
            }
        }
    }

    fn accept_timing(&mut self, timing: Timing, was_open: bool) -> Option<Stop> {
        self.note_grant(timing.grant);
        self.st.grant_at = timing.grant;
        self.st.effect_at = timing.effect;
        if self.st.sample.state != SampleState::Taken {
            self.check_cycle_sample(timing);
            if let SampleAt::At(at) = timing.sample {
                if !timing.result_first() {
                    self.sample_due(at);
                    return None;
                }
            } else if timing.effect.is_none() {
                self.st.now = timing.grant;
                self.st.pos = Pos::Open;
                return was_open.then_some(Stop::Blocked);
            }
        } else if timing.effect.is_none() {
            return Some(Stop::Blocked);
        }
        self.await_result();
        None
    }

    fn note_grant(&mut self, grant: u64) {
        trial(self.st.req.kind, self.st.req.addr, grant / self.period().max(1));
        if self.st.req.kind == CycleKind::Fetch {
            self.st.m1_t2 = Some(grant.saturating_add(self.period()));
            if self.st.reset_fetch == ResetFetch::Dummy {
                // The request has already latched the pre-reset PC.
                self.st.regs.pc = 0;
            }
        }
    }

    fn check_cycle_sample(&self, timing: Timing) {
        debug_assert!(
            timing.sample != SampleAt::None,
            "Z80 bus cycle needs a sample"
        );
        if matches!(self.st.req.kind, CycleKind::Fetch | CycleKind::Iack) {
            debug_assert!(
                timing.sample == SampleAt::Open || timing.result_first(),
                "data-timed Z80 cycle needs its result before its sample"
            );
        }
    }

    fn await_result(&mut self) {
        self.st.now = self.st.effect_at.unwrap_or(self.st.grant_at);
        self.st.pos = Pos::Finish;
    }

    fn sample_due(&mut self, edge: u64) {
        self.st.now = edge;
        self.st.sample = Sampled {
            state: SampleState::Due,
            edge,
            seen: SampleInputs::default(),
        };
        self.st.pos = Pos::InCycle;
    }

    fn finish_result<B: Bus>(&mut self, bus: &mut B) -> Option<Stop> {
        match bus.finish(self.cfg.master, self.st.seq) {
            Finish::Done(cycle) => self.take_result(bus, cycle),
            Finish::Pending => {
                if self.st.effect_at.is_none() {
                    self.st.pos = Pos::Open;
                }
                Some(Stop::Blocked)
            }
        }
    }

    fn take_result<B: Bus>(&mut self, bus: &mut B, cycle: Cycle) -> Option<Stop> {
        let res = result(cycle);
        if B::OBSERVED
            && B::INSTRUCTION_BYTES
            && self.st.instruction_active
            && ((match self.st.decode {
                Decode::M1 | Decode::Indexed => true,
                Decode::None | Decode::Im0 => false,
            }) || self.st.decode == Decode::None
                && (match MICRO_OPS[usize::from(self.st.upc)].kind {
                    Kind::Operand => true,
                    Kind::Opcode
                    | Kind::Read
                    | Kind::Write
                    | Kind::PortRead
                    | Kind::PortWrite
                    | Kind::Internal
                    | Kind::Acknowledge
                    | Kind::DummyM1
                    | Kind::Reset => false,
                }))
        {
            bus.instruction_bytes(self.st.req.addr, &[res.data]);
        }
        if B::ACCESS_PROBES {
            let event = ProbeEvent::After {
                master: self.cfg.master,
                addr: self.st.req.addr,
                size: self.st.req.size,
                pc: self
                    .st
                    .instruction_active
                    .then(|| self.debug_location(false))
                    .flatten()
                    .map(u32::from),
                data: if self.st.req.kind.is_write() {
                    self.st.req.data
                } else {
                    u32::from(res.data)
                },
                kind: self.st.req.kind,
                at: res.effect,
            };
            if B::ACCESS_PROBE_STATUS {
                bus.completed_probe(event, res.status);
            } else {
                bus.probe(&event);
            }
        }
        self.st.grant_at = cycle.grant;
        self.st.effect_at = Some(cycle.effect);
        self.st.result = Some(res);
        self.st.next_edge = cycle.end;
        let decode = self.st.decode;
        let mut extension = 0;
        if decode != Decode::None {
            let (entry, segment, start) = decode_uop(self.st.space, res.data, decode);
            self.st.opcode = res.data;
            self.st.entry = entry;
            self.st.segment = segment;
            self.st.upc = start;
            if decode != Decode::Indexed {
                let timing = MICRO_OPS[usize::from(start)].timing;
                let extra = TIMINGS[usize::from(timing)].extra_clocks;
                if extra != 0 {
                    extension = u64::from(bus.charge(extra)) * self.period();
                    self.st.next_edge = cycle.end.saturating_add(extension);
                }
            }
        }
        if let SampleAt::At(sample) = cycle.sample {
            debug_assert!(cycle.effect <= sample && self.st.sample.state != SampleState::Taken);
            self.sample_due(sample.saturating_add(extension));
            return None;
        }
        debug_assert_eq!(cycle.sample, SampleAt::None);
        debug_assert_eq!(
            self.st.sample.state,
            SampleState::Taken,
            "missing Z80 bus sample"
        );
        self.commit_cycle(bus)
    }

    fn internal_cycle(&self) -> bool {
        self.st.decode == Decode::None && MICRO_OPS[usize::from(self.st.upc)].kind.is_internal()
    }

    fn commit_cycle<B: Bus>(&mut self, bus: &mut B) -> Option<Stop> {
        let commit = if B::OBSERVED {
            self.st
                .now
                .max(self.st.result.map_or(0, |result| result.effect))
        } else {
            0
        };
        if B::OBSERVED {
            bus.committed(commit);
        }
        self.st.now = self.st.next_edge;
        let data = self.st.result.take().map_or(0, |res| {
            self.st.seq = self.st.seq.wrapping_add(1);
            res.data
        });
        let sampled = core::mem::take(&mut self.st.sample);
        self.st.m1_t2 = None;
        if self.st.reset_fetch == ResetFetch::Dummy {
            self.st.reset_fetch = ResetFetch::None;
            self.st.pos = Pos::Boundary;
            self.st.busack = sampled.seen.busreq.level != 0;
            self.end_boundary(bus, sampled.seen, self.st.busack, sampled.edge);
            return self.stop_for_busack(bus);
        }
        let was_decoding = self.st.decode;
        self.st.decode = Decode::None;
        let uop = MICRO_OPS[usize::from(self.st.upc)];
        self.commit_byte(uop.kind.commit(), data);
        if uop.kind.is_dummy_m1() {
            self.resume_halt_for_special_reset();
        }
        if was_decoding == Decode::Im0 {
            self.st.regs.wz = u16::from(data);
        }
        let prepared = Cond::from_raw(self.st.cond).expect("validated Z80 condition");
        // A taken CALL/RST replaces the live return PC on its last push.
        let return_pc = self.st.regs.pc;
        let cond = self.complete(uop.act.into(), data).unwrap_or(prepared);
        self.st.cond = cond.raw();
        let edge = edge_for(self.st.upc, cond)
            .expect("generated outcome for Z80 action or validated continuation");
        self.st.pos = Pos::Pre;
        self.st.busack = sampled.seen.busreq.level != 0;
        match edge.target {
            Target::Pc(index) => self.st.upc = index,
            Target::Prefix(space) => {
                self.st.space = space;
                if matches!(space, Space::Ddcb | Space::Fdcb) {
                    self.set_entry(SPECIAL.index_displacement);
                } else {
                    self.st.decode = Decode::M1;
                }
            }
            Target::IndexedOpcode => self.st.decode = Decode::Indexed,
            Target::Boundary | Target::Repeat | Target::Halt | Target::Handler => {
                let was_halted = self.st.halt;
                self.st.halt =
                    edge.target.is_halt() && self.st.reset_fetch != ResetFetch::HaltOpcode;
                self.st.pos = Pos::Boundary;
                self.st.space = Space::Base;
                let announce = B::OBSERVED || self.st.now > bus.boundary_horizon();
                let entry = edge.target.is_handler() || self.st.segment == Segment::Im0;
                if B::STACK_BOUNDARIES && (entry || self.st.instruction_active) {
                    bus.stack_boundary(self.stack_boundary(uop.act, entry, return_pc));
                }
                self.st.segment = Segment::Normal;
                if announce && entry {
                    bus.boundary(
                        self.cfg.master,
                        self.st.now,
                        Some(u32::from(self.st.regs.pc)),
                        commit,
                    );
                }
                let retired = core::mem::take(&mut self.st.instruction_active);
                if retired {
                    bus.instruction_retired(self.st.now);
                }
                if retired && announce {
                    bus.boundary(self.cfg.master, self.st.now, None, commit);
                }
                if edge.interrupts {
                    self.st.boundary_owed = self.st.busack;
                    if !self.st.busack
                        && !self.st.special_reset_pending
                        && self.interrupt_pending(&sampled.seen)
                    {
                        self.st.sample = sampled;
                        self.st.pos = Pos::EndBoundary;
                    }
                }
                // ADR-0007 §10: `Halted` is a Z80 that has executed HALT.
                if self.st.halt && !was_halted && self.st.pos != Pos::EndBoundary {
                    self.signal(bus, InputKind::Halted, self.st.now);
                }
            }
            Target::ResetHeld => self.st.pos = Pos::Reset,
        }
        self.stop_for_busack(bus)
    }

    // Classify the action that actually retired, so an untaken conditional
    // call or return is ordinary, and ignored prefixes need no special case.
    // The Ordinary arm lists every remaining Act variant (ADR-0007 §12.2).
    #[allow(clippy::too_many_lines)]
    fn stack_boundary(
        &self,
        act: crate::Act,
        entry: bool,
        return_pc: u16,
    ) -> top_bus::observe::StackBoundary {
        use crate::Act;
        use top_bus::observe::{StackBoundary, StackFlow, StackLevel};
        let regs = &self.st.regs;
        let level = StackLevel {
            sp: u32::from(regs.sp),
            supervisor: false,
        };
        let caller = StackLevel {
            sp: u32::from(regs.sp.wrapping_add(2)),
            ..level
        };
        let return_pc = u32::from(return_pc);
        // The second value says whether the step completes a return-address
        // push. IM 0 can supply an opcode that does not push one.
        let (flow, pushed) = match act {
            Act::CallPushLowStep5 | Act::RstPushLowStep3 => {
                (StackFlow::Call { return_pc, caller }, true)
            }
            Act::Im0RstPushLowStep3
            | Act::Im1PushLowStep3
            | Act::Im2VectorHighStep5
            | Act::NmiPushLowStep3 => (StackFlow::Ordinary, true),
            Act::RetStackHighStep3
            | Act::RetConditionalStackHighStep3
            | Act::ReturnInterruptStackHighStep3 => (StackFlow::Return { popped: level }, false),
            Act::AdcByteDataStep2
            | Act::AdcByteDataStep4
            | Act::AdcByteDisplacementStep2
            | Act::AdcByteImmediateStep2
            | Act::AdcByteIndexAddressStep3
            | Act::AdcByteOpcodeStep1
            | Act::AdcWordAluHighStep3
            | Act::AdcWordAluLowStep2
            | Act::AdcWordOpcodeStep1
            | Act::AddByteDataStep2
            | Act::AddByteDataStep4
            | Act::AddByteDisplacementStep2
            | Act::AddByteImmediateStep2
            | Act::AddByteIndexAddressStep3
            | Act::AddByteOpcodeStep1
            | Act::AddWordAluHighStep3
            | Act::AddWordAluLowStep2
            | Act::AddWordOpcodeStep1
            | Act::AndByteDataStep2
            | Act::AndByteDataStep4
            | Act::AndByteDisplacementStep2
            | Act::AndByteImmediateStep2
            | Act::AndByteIndexAddressStep3
            | Act::AndByteOpcodeStep1
            | Act::BitDataStep2
            | Act::BitIndexedOpcodeStep1
            | Act::BitOpcodeStep1
            | Act::BlockCompareBlockSourceStep2
            | Act::BlockCompareCompareStep3
            | Act::BlockCompareCompareStep3Select
            | Act::BlockCompareOpcodeStep1
            | Act::BlockCompareRewindStep4
            | Act::BlockInputBlockDestinationStep3
            | Act::BlockInputBlockDestinationStep3Select
            | Act::BlockInputOpcodeStep1
            | Act::BlockInputPortDataStep2
            | Act::BlockInputRewindStep4
            | Act::BlockOutputBlockSourceStep2
            | Act::BlockOutputOpcodeStep1
            | Act::BlockOutputPortStoreStep3
            | Act::BlockOutputPortStoreStep3Select
            | Act::BlockOutputRewindStep4
            | Act::BlockTransferBlockDestinationStep3
            | Act::BlockTransferBlockDestinationStep3Select
            | Act::BlockTransferBlockSourceStep2
            | Act::BlockTransferOpcodeStep1
            | Act::BlockTransferRewindStep4
            | Act::CallImmediateHighStep3
            | Act::CallImmediateLowStep2
            | Act::CallImmediateLowStep2Select
            | Act::CallOpcodeStep1
            | Act::CallPushHighStep4
            | Act::CcfOpcodeStep1
            | Act::CpByteDataStep2
            | Act::CpByteDataStep4
            | Act::CpByteDisplacementStep2
            | Act::CpByteImmediateStep2
            | Act::CpByteIndexAddressStep3
            | Act::CpByteOpcodeStep1
            | Act::CplOpcodeStep1
            | Act::DaaOpcodeStep1
            | Act::DecByteDataStep2
            | Act::DecByteDataStep4
            | Act::DecByteDisplacementStep2
            | Act::DecByteIndexAddressStep3
            | Act::DecByteOpcodeStep1
            | Act::DecByteStoreStep3
            | Act::DecByteStoreStep5
            | Act::DecWordOpcodeStep1
            | Act::DiOpcodeStep1
            | Act::DjnzOpcodeStep1
            | Act::DjnzRelativeOffsetStep2Select
            | Act::DjnzRelativeTargetStep3
            | Act::EiOpcodeStep1
            | Act::ExchangeAfOpcodeStep1
            | Act::ExchangeDeHlOpcodeStep1
            | Act::ExchangeStackExchangeWriteFirstStep4
            | Act::ExchangeStackExchangeWriteSecondStep5
            | Act::ExchangeStackOpcodeStep1
            | Act::ExchangeStackStackHighStep3
            | Act::ExchangeStackStackLowStep2
            | Act::ExxOpcodeStep1
            | Act::HaltIdleDummyOpcodeStep1
            | Act::HaltOpcodeStep1
            | Act::Im0RstPushHighStep2
            | Act::Im0RstVectorByteStep1
            | Act::Im1IgnoreVectorStep1
            | Act::Im1PushHighStep2
            | Act::Im2PushHighStep2
            | Act::Im2PushLowStep3
            | Act::Im2VectorByteStep1
            | Act::Im2VectorLowStep4
            | Act::ImOpcodeStep1
            | Act::InBcOpcodeStep1
            | Act::InBcPortDataStep2
            | Act::InImmediateImmediateStep2
            | Act::InImmediateOpcodeStep1
            | Act::InImmediatePortDataStep3
            | Act::IncByteDataStep2
            | Act::IncByteDataStep4
            | Act::IncByteDisplacementStep2
            | Act::IncByteIndexAddressStep3
            | Act::IncByteOpcodeStep1
            | Act::IncByteStoreStep3
            | Act::IncByteStoreStep5
            | Act::IncWordOpcodeStep1
            | Act::IndexCbDisplacementStep1
            | Act::JpImmediateHighStep3
            | Act::JpImmediateLowStep2
            | Act::JpOpcodeStep1
            | Act::JrOpcodeStep1
            | Act::JrRelativeOffsetStep2
            | Act::JrRelativeOffsetStep2Select
            | Act::JrRelativeTargetStep3
            | Act::LoadAToSpecialOpcodeStep1
            | Act::LoadByteDataStep2
            | Act::LoadByteDataStep4
            | Act::LoadByteDisplacementStep2
            | Act::LoadByteImmediateHighStep3
            | Act::LoadByteImmediateLowStep2
            | Act::LoadByteImmediateStep2
            | Act::LoadByteImmediateStep3
            | Act::LoadByteIndexAddressStep3
            | Act::LoadByteOpcodeStep1
            | Act::LoadByteStoreStep2
            | Act::LoadByteStoreStep3
            | Act::LoadByteStoreStep4
            | Act::LoadSpecialToAOpcodeStep1
            | Act::LoadStackPointerDataStep4
            | Act::LoadStackPointerDataStep5
            | Act::LoadStackPointerImmediateHighStep3
            | Act::LoadStackPointerImmediateLowStep2
            | Act::LoadStackPointerOpcodeStep1
            | Act::LoadWordDataHighStep5
            | Act::LoadWordDataLowStep4
            | Act::LoadWordImmediateHighStep3
            | Act::LoadWordImmediateLowStep2
            | Act::LoadWordOpcodeStep1
            | Act::LoadWordStoreHighStep5
            | Act::LoadWordStoreLowStep4
            | Act::NegOpcodeStep1
            | Act::NmiDummyOpcodeStep1
            | Act::NmiPushHighStep2
            | Act::NopOpcodeStep1
            | Act::OrByteDataStep2
            | Act::OrByteDataStep4
            | Act::OrByteDisplacementStep2
            | Act::OrByteImmediateStep2
            | Act::OrByteIndexAddressStep3
            | Act::OrByteOpcodeStep1
            | Act::OutBcOpcodeStep1
            | Act::OutBcPortStoreStep2
            | Act::OutImmediateImmediateStep2
            | Act::OutImmediateOpcodeStep1
            | Act::OutImmediatePortStoreStep3
            | Act::PopOpcodeStep1
            | Act::PopStackHighStep3
            | Act::PopStackLowStep2
            | Act::PrefixPrefixByteStep1
            | Act::PushOpcodeStep1
            | Act::PushPushHighStep2
            | Act::PushPushLowStep3
            | Act::ResDataStep2
            | Act::ResIndexedOpcodeStep1
            | Act::ResOpcodeStep1
            | Act::ResStoreStep3
            | Act::ResetAssertStep1
            | Act::RetConditionalOpcodeStep1Select
            | Act::RetConditionalStackLowStep2
            | Act::RetOpcodeStep1
            | Act::RetStackLowStep2
            | Act::ReturnInterruptOpcodeStep1
            | Act::ReturnInterruptStackLowStep2
            | Act::RlDataStep2
            | Act::RlIndexedOpcodeStep1
            | Act::RlOpcodeStep1
            | Act::RlStoreStep3
            | Act::RlaOpcodeStep1
            | Act::RlcDataStep2
            | Act::RlcIndexedOpcodeStep1
            | Act::RlcOpcodeStep1
            | Act::RlcStoreStep3
            | Act::RlcaOpcodeStep1
            | Act::RldDataStep2
            | Act::RldOpcodeStep1
            | Act::RldRotateDigitsStep3
            | Act::RldStoreStep4
            | Act::RrDataStep2
            | Act::RrIndexedOpcodeStep1
            | Act::RrOpcodeStep1
            | Act::RrStoreStep3
            | Act::RraOpcodeStep1
            | Act::RrcDataStep2
            | Act::RrcIndexedOpcodeStep1
            | Act::RrcOpcodeStep1
            | Act::RrcStoreStep3
            | Act::RrcaOpcodeStep1
            | Act::RrdDataStep2
            | Act::RrdOpcodeStep1
            | Act::RrdRotateDigitsStep3
            | Act::RrdStoreStep4
            | Act::RstOpcodeStep1
            | Act::RstPushHighStep2
            | Act::SbcByteDataStep2
            | Act::SbcByteDataStep4
            | Act::SbcByteDisplacementStep2
            | Act::SbcByteImmediateStep2
            | Act::SbcByteIndexAddressStep3
            | Act::SbcByteOpcodeStep1
            | Act::SbcWordAluHighStep3
            | Act::SbcWordAluLowStep2
            | Act::SbcWordOpcodeStep1
            | Act::ScfOpcodeStep1
            | Act::SetDataStep2
            | Act::SetIndexedOpcodeStep1
            | Act::SetOpcodeStep1
            | Act::SetStoreStep3
            | Act::SlaDataStep2
            | Act::SlaIndexedOpcodeStep1
            | Act::SlaOpcodeStep1
            | Act::SlaStoreStep3
            | Act::SllDataStep2
            | Act::SllIndexedOpcodeStep1
            | Act::SllOpcodeStep1
            | Act::SllStoreStep3
            | Act::SraDataStep2
            | Act::SraIndexedOpcodeStep1
            | Act::SraOpcodeStep1
            | Act::SraStoreStep3
            | Act::SrlDataStep2
            | Act::SrlIndexedOpcodeStep1
            | Act::SrlOpcodeStep1
            | Act::SrlStoreStep3
            | Act::SubByteDataStep2
            | Act::SubByteDataStep4
            | Act::SubByteDisplacementStep2
            | Act::SubByteImmediateStep2
            | Act::SubByteIndexAddressStep3
            | Act::SubByteOpcodeStep1
            | Act::XorByteDataStep2
            | Act::XorByteDataStep4
            | Act::XorByteDisplacementStep2
            | Act::XorByteImmediateStep2
            | Act::XorByteIndexAddressStep3
            | Act::XorByteOpcodeStep1 => (StackFlow::Ordinary, false),
        };
        let (flow, interrupt_frame) = if entry {
            (StackFlow::Interrupt, pushed.then_some((return_pc, caller)))
        } else {
            (flow, None)
        };
        StackBoundary {
            at: self.st.now,
            pc: u32::from(regs.pc),
            level,
            flow,
            interrupt_frame,
        }
    }

    fn stop_for_busack<B: Bus>(&self, bus: &mut B) -> Option<Stop> {
        if self.st.busack {
            self.signal(bus, InputKind::Dormant, self.st.now);
            return Some(Stop::Dormant);
        }
        None
    }

    fn commit_byte(&mut self, stage: Commit, data: u8) {
        let r = &mut self.st.regs;
        match stage {
            Commit::OpcodePcR => {
                if self.st.reset_fetch == ResetFetch::HaltOpcode {
                    self.st.reset_fetch = ResetFetch::None;
                } else {
                    r.pc = r.pc.wrapping_add(1);
                }
                r.r = next_r(r.r);
            }
            Commit::OperandPc => {
                r.pc = r.pc.wrapping_add(1);
                self.st.byte = data;
            }
            Commit::AcknowledgeR => {
                r.r = next_r(r.r);
                self.st.byte = data;
            }
            Commit::ReadData => self.st.byte = data,
            Commit::DummyR => r.r = next_r(r.r),
            Commit::None => {}
        }
    }

    fn resume_halt_for_special_reset(&mut self) {
        if self.st.halt && self.st.special_reset_pending {
            // §1.2: run the post-HALT opcode with its PC increment inhibited,
            // then take the dummy fetch when that instruction completes.
            self.st.halt = false;
            self.st.reset_fetch = ResetFetch::HaltOpcode;
        }
    }

    fn release_bus<B: Bus>(&mut self, bus: &mut B, inputs: &Z80Inputs) -> bool {
        if inputs.busreq.level != 0 {
            return false;
        }
        self.st.busack = false;
        self.signal(bus, InputKind::Wake, self.st.now);
        if self.st.boundary_owed {
            self.end_boundary(bus, inputs.sampled(), false, self.st.now);
        }
        true
    }

    fn interrupt_pending(&self, inputs: &SampleInputs) -> bool {
        inputs.nmi.edge_id != self.st.nmi_accepted
            || (inputs.int.level != 0 && self.st.regs.iff1 && !self.st.regs.ei)
    }

    fn end_boundary<B: Bus>(&mut self, bus: &mut B, inputs: SampleInputs, busack: bool, at: u64) {
        self.st.boundary_owed = busack;
        if busack || self.st.special_reset_pending || !self.interrupt_pending(&inputs) {
            return;
        }

        bus.interrupt_accepted(at, 1);
        self.signal(bus, InputKind::Interrupt, at);
        self.st.halt = false;
        let r = &mut self.st.regs;
        r.iff1 = false;
        r.ei = false;
        r.q = 0;
        if r.p && self.cfg.silicon != Silicon::Cmos {
            r.f &= !PV;
        }
        r.p = false;
        if inputs.nmi.edge_id != self.st.nmi_accepted {
            self.st.nmi_accepted = inputs.nmi.edge_id;
            if B::OBSERVED {
                bus.z80_nmi_accepted(at, inputs.nmi.edge_id);
            }
            self.set_entry(SPECIAL.nmi);
            return;
        }
        r.iff2 = false;
        match r.im {
            1 => self.set_entry(SPECIAL.im1),
            2 => self.set_entry(SPECIAL.im2),
            _ => {
                self.st.space = Space::Base;
                self.st.decode = Decode::Im0;
                self.st.pos = Pos::Pre;
            }
        }
    }
}

fn result(cycle: Cycle) -> ResultLatch {
    ResultLatch {
        effect: cycle.effect,
        data: cycle.data.to_le_bytes()[0],
        status: cycle.status,
    }
}

impl crate::Z80State {
    /// Restore a resolved address in the File decoder's scratch image.
    pub(crate) fn restore_file_indices(&mut self, entry: u16, pc: u16) {
        self.entry = entry;
        self.upc = pc;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Registers, Z80Config};
    use core::num::NonZeroU32;
    use top_state::Stateful;
    use top_time::DomainId;

    #[test]
    fn debug_poke_admissibility_and_semantics() {
        use crate::state::{DebugPokeError, DebugRegister, Pos};
        let cfg = Z80Config {
            master: 0,
            domain: DomainId::Md,
            period: NonZeroU32::new(45).unwrap(),
            silicon: Silicon::Nmos,
            private_ram_halt: false,
        };
        let plain = Z80::new(cfg, Registers::power_on(), 0);
        let bc = [(DebugRegister::Bc, 0x1234u64)];
        let pc = [(DebugRegister::Pc, 0x8000u64)];
        assert_eq!(plain.debug_validate_registers(&bc), Ok(()));
        assert_eq!(plain.debug_validate_registers(&pc), Ok(()));
        for internal in [
            DebugRegister::Wz,
            DebugRegister::Q,
            DebugRegister::Ei,
            DebugRegister::P,
        ] {
            assert_eq!(
                plain.debug_validate_registers(&[(internal, 1)]),
                Err(DebugPokeError::Refused),
                "{internal:?}"
            );
        }
        assert_eq!(
            plain.debug_validate_registers(&[(DebugRegister::Im, 3)]),
            Err(DebugPokeError::InvalidTarget)
        );
        // Refusals at every non-boundary position and overlays.
        for pos in [
            Pos::Pre,
            Pos::Start,
            Pos::Open,
            Pos::InCycle,
            Pos::Finish,
            Pos::EndBoundary,
            Pos::Reset,
        ] {
            let mut cpu = Z80::new(cfg, Registers::power_on(), 0);
            cpu.st.pos = pos;
            assert_eq!(
                cpu.debug_validate_registers(&bc),
                Err(DebugPokeError::Unavailable),
                "{pos:?}"
            );
        }
        for mutate in [
            (|c: &mut Z80| c.st.instruction_active = true) as fn(&mut Z80),
            (|c: &mut Z80| c.st.boundary_owed = true),
            (|c: &mut Z80| c.st.busack = true),
            (|c: &mut Z80| c.st.special_reset_pending = true),
        ] {
            let mut cpu = Z80::new(cfg, Registers::power_on(), 0);
            mutate(&mut cpu);
            assert_eq!(
                cpu.debug_validate_registers(&bc),
                Err(DebugPokeError::Unavailable)
            );
            assert_eq!(
                cpu.debug_validate_registers(&pc),
                Err(DebugPokeError::Unavailable)
            );
        }
        // Halted boundary and HaltSample admit architectural pokes, not PC.
        for halted in [true, false] {
            let mut cpu = Z80::new(cfg, Registers::power_on(), 0);
            if halted {
                cpu.st.halt = true;
            } else {
                cpu.st.pos = Pos::HaltSample;
                cpu.st.halt = true;
            }
            assert_eq!(cpu.debug_validate_registers(&bc), Ok(()), "halted={halted}");
            assert_eq!(
                cpu.debug_validate_registers(&pc),
                Err(DebugPokeError::Unavailable)
            );
        }
        // Semantics: R keeps bit 7, IFF1 poke never sets ei, PC poke is clean.
        let mut cpu = Z80::new(cfg, Registers::power_on(), 0);
        cpu.st.regs.wz = 0xabcd;
        cpu.st.regs.q = 0x42;
        cpu.debug_apply_registers(&[
            (DebugRegister::R, 0x80),
            (DebugRegister::Iff1, 1),
            (DebugRegister::Pc, 0x8000),
            (DebugRegister::AfAlt, 0xbeef),
            (DebugRegister::Im, 2),
        ]);
        let regs = cpu.state().regs;
        assert_eq!(regs.r, 0x80);
        assert!(regs.iff1 && !regs.ei, "IFF1 poke must not set the ei latch");
        assert_eq!(regs.pc, 0x8000);
        assert_eq!(cpu.state().instruction_pc, 0x8000);
        assert_eq!(
            (regs.wz, regs.q),
            (0xabcd, 0x42),
            "PC poke leaves wz/q alone"
        );
        assert_eq!(regs.af_alt, 0xbeef);
        assert_eq!(regs.im, 2);
        assert_eq!(next_r(regs.r), 0x81, "refresh increments preserve bit 7");
    }

    #[test]
    fn dormant_span_preserves_clock_refresh_and_sequence_carries() {
        let cfg = Z80Config {
            master: 0,
            domain: DomainId::Md,
            period: NonZeroU32::new(45).unwrap(),
            silicon: Silicon::Nmos,
            private_ram_halt: false,
        };
        for (pos, ack) in [
            (Pos::HaltSample, false),
            (Pos::Reset, false),
            (Pos::Reset, true),
        ] {
            let mut eager = Z80::new(cfg, Registers::power_on(), 17);
            eager.st.pos = pos;
            eager.st.busack = ack;
            eager.st.regs.r = 0xfe;
            eager.st.seq = u32::MAX - 2;
            let mut span = Z80::new(cfg, Registers::power_on(), 17);
            span.st = eager.st;
            for cut in [
                16,
                17,
                18,
                61,
                62,
                196,
                197,
                198,
                180 * (u64::from(u32::MAX) + 129),
                u64::MAX,
            ] {
                let expected = eager.skipped_now(cut);
                eager.skip_to(cut);
                assert_eq!(eager.st.now, expected);
            }
            span.skip_to(u64::MAX);
            assert_eq!(span.st.now, eager.st.now);
            assert_eq!(span.st.seq, eager.st.seq);
            assert_eq!(span.st.regs.r, eager.st.regs.r);
        }
    }

    #[test]
    fn validates_the_saved_condition_before_commit() {
        let cfg = Z80Config {
            master: 0,
            domain: DomainId::Md,
            period: NonZeroU32::MIN,
            silicon: Silicon::Nmos,
            private_ram_halt: false,
        };
        let mut st = Z80::new(cfg, Registers::power_on(), 0).st;
        st.pos = Pos::Open;

        // NOP already has its sole outcome. RET NZ substitutes its
        // taken/fallthrough result at commit.
        for opcode in [0x00_u8, 0xc0] {
            st.entry = DECODE[0][usize::from(opcode)];
            st.upc = ENTRIES[usize::from(st.entry)].start;
            st.cond = Cond::Next.raw();
            assert!(Z80::validate(&st, &cfg).is_ok());
            st.cond = Cond::Taken.raw();
            assert!(Z80::validate(&st, &cfg).is_err());
        }
    }

    #[test]
    fn a_decoded_fetch_stands_at_the_start_of_its_form() {
        let cfg = Z80Config {
            master: 0,
            domain: DomainId::Md,
            period: NonZeroU32::MIN,
            silicon: Silicon::Nmos,
            private_ram_halt: false,
        };
        // The opcode byte of RET NZ has arrived and its sample is still due.
        let mut st = Z80::new(cfg, Registers::power_on(), 0).st;
        let (entry, segment, start) = decode_uop(Space::Base, 0xc0, Decode::M1);
        st.pos = Pos::InCycle;
        st.decode = Decode::M1;
        st.opcode = 0xc0;
        st.entry = entry;
        st.segment = segment;
        st.upc = start;
        st.cond = Cond::Next.raw();
        st.result = Some(crate::state::ResultLatch {
            effect: 0,
            data: 0xc0,
            status: top_bus::CycleStatus::Ok,
        });
        st.effect_at = Some(0);
        st.sample = top_bus::Sampled {
            state: SampleState::Due,
            edge: st.now,
            seen: crate::state::SampleInputs::default(),
        };
        st.next_edge = st.now;
        assert!(Z80::validate(&st, &cfg).is_ok());
        // One micro-op further on, the commit finds no edge for its outcome.
        let mut moved = st;
        moved.upc += 1;
        assert!(ENTRIES[usize::from(entry)].code(segment).unwrap().len > 1);
        assert!(Z80::validate(&moved, &cfg).is_err());
        // Another byte selects another form.
        let mut other = st;
        other.result.as_mut().unwrap().data = 0x00;
        assert!(Z80::validate(&other, &cfg).is_err());
    }

    #[test]
    fn a_reset_capture_is_settled_on_both_sides() {
        let cfg = Z80Config {
            master: 0,
            domain: DomainId::Md,
            period: NonZeroU32::MIN,
            silicon: Silicon::Nmos,
            private_ram_halt: false,
        };
        let mut st = Z80::new(cfg, Registers::power_on(), 0).st;
        let idle = top_bus::Transaction::default();
        assert!(Z80::validate_transaction(&st, &idle, 0).is_ok());
        // The board still offers a capture this CPU has already taken.
        st.reset_seen = 1;
        assert!(Z80::validate_transaction(&st, &idle, 0).is_err());
        assert!(Z80::validate_transaction(&st, &idle, 1).is_ok());
    }
}
