# CPU timing extracts, version 1

The two UTF-8 JSON documents in `md/` are the spec-author input to
ADR-0004 §5.2 check 2. Compare **expanded ordered events**, including
samples, on each feasible path. Equal totals alone cannot distinguish a
reversed long write or a poll moved past an idle. Units are local CPU
clocks or T-states, with zero external waits. Convert to scheduler ticks
at the composition boundary (ADR-0002 §3.1).

## Records

| JSON key | Type and interpretation |
|---|---|
| `version`, `cpu` | Integer 1 and either `m68000` or `z80`. |
| `source`, `confidence` | Default citation and confidence for all rows. The claim-specific qualifications below and in the cited spec take precedence. |
| `forms` | Object keyed by stable form ID. Each value has `pattern`, `size`, `paths`. |
| `pattern` | MSB-first string or union of strings, 16 or 8 bits. 0/1 fix a bit. Lowercase letters are free bits. Concatenate occurrences of a letter MSB first to extract its field. Each bit varies independently. Optional `nonzero` excludes zero for the named field. No precedence or implicit fallback. |
| `size` | B/W/L (8/16/32-bit operand or result form), or “-” for unsized/control forms. Bus width is specified by the event. |
| `ea`, `dst` | Optional MC68000 source/target EA restrictions. Each is a singleton mode mask, in §4.1 order: Dn, An, ind, post, pre, disp, idx, absW, absL, pcDisp, pcIdx, imm. `ea` denotes the encoded low-six-bit EA, including a write destination. MOVE's separate destination mask is `dst`. Fixed register operands follow the form ID and bit fields. |
| `space`, `instruction`, `operands` | Z80 space, mnemonic and ordered operand strings. Each operand string fixes its addressing mode (§5 and Table A). |
| `paths` | Map from condition/outcome to sequence string. `normal` is unconditional. Outcome names refer to the tests in the instruction's spec row. Evaluate conditions on architecture state (e.g. condition codes 0/1 are always true/false). |
| `entries` | Named out-of-band entry paths referencing the same sequences. |
| `sequences` | Map keyed by the sequence itself. Values are [clocks, reads, writes] or [T-states, M-cycles]. Each component is an integer or a string of the form `B+A*k` with nonnegative decimal coefficients. |
| `count`, `counts` | Optional form counter name and top-level dictionary of [inclusive minimum, inclusive maximum, definition]. For MOVEM each set bit contributes one iteration. For divides k is the number of two-clock idles before prefetch, after EA and excluding it. §5.3.1 gives its operand algorithm including early overflow. |
| `iack` | MC68000 termination alternatives, vector selection, cycle length and competing VPA duration bounds (U-0085). |
| `signals` | CPU-specific sampling rules below. |
| `privileged`, `exits` | Optional bool on 68000 rows and shared exit map. User-mode privilege violation substitutes the entire privilege entry at decode. Synchronous CHK/divide/TRAPV paths already include their frame. |
| `next`, `im0` | Optional Z80 prefix transition and top-level IM 0 fetch substitution below. |

## MC68000 sequence grammar

Split on spaces. A term is `[!]atom[+atom...][*N]`, where brackets denote
optional syntax. Replay its ordered body N times (default 1, integer or
`k`). The zero-based index of a flagged sample is the index of its `!`
atom in the expanded path. An idle is a two-clock microcycle. Other atoms
are whole bus operations. Function codes below use the S bit at access
time. Word cycles assert both strobes. Byte cycles assert UDS on even
addresses, LDS on odd addresses (§2.3, official).

| Atom | Clocks | Kind, size and FC |
|---|---:|---|
| i | 2 | Internal idle, neither strobe. |
| p, ps | 4 | Word program fetch, current or supervisor program. In TRAPV, ps is the discarded supervisor program read. |
| rb/rw/rh/rl, wb/ww/wh/wl | 4 | Current-data read or write, byte/word/high word/low word. Includes normal stack accesses. |
| fb/fw/fh/fl | 4 | PC-relative operand read, current program FC, same sizes. |
| rs | 4 | Supervisor-data stack word read (RTE). |
| wPCl, wSR, wPCh, wIR, wAL, wSSW, wAH | 4 | Supervisor-data frame word writes of PC low, saved SR, PC high, IRD, fault address low, SSW, fault address high respectively. |
| vh, vl, vs | 4 | Supervisor-data vector high/low. vs reads successive reset vector words in supervisor program space. |
| a | 4 nominal | IACK, CPU space (111). Both strobes, one byte returned on D7–D0 (MC68000UM Fig. 5-11, official). |
| tas | 10 | One locked current-data byte read/modify/write, 4+2+4 clocks. AS remains asserted through modify. One read and one write. |

Current/supervisor program are FC 010/110, current data is 001/101
depending on S, supervisor data is 101. Every transfer may exit on
BERR. Word accesses may address-error before completion, including
either half of a long. IACK BERR instead selects vector 24. Fault paths
consist of the completed prefix, the faulting cycle per §6.2.4, then
the entry. A second Group-0 fault terminates in HALT. The 54 clocks of
address/bus error are **after** the fault transaction (oracle boundary,
U-0092). Interrupt with VPA replaces the four clocks of `a` by its
E-phase-dependent length, total 40 + IACK clocks (§6.2.3, U-0085).
The reset entry gives the six reads in order. Its two idle groups express
the 16-clock budget. Placement of startup/synchronizer idle is unknown
(§1.2), so their adjacent representation is only an accounting convention.

`!` selects the §6.1/§6.2.3 operation. Clock offset is JSON null
(confidence unknown, U-0091). ADR-0004's first-edge fallback is a core
choice. STOP polls once per clock while stopped, after the two entry
idles. Double-fault HALT has no poll. Trace and interrupt entries at
instruction completion are separate from the printed instruction totals.
For RESET and the terminal reset refill the marked prefetch follows
ADR-0004 §3.5's sample contract.

## Z80 sequence grammar

Each space-separated token is **one** M-cycle. Its first letter denotes
the operation, the decimal suffix is the entire M-cycle length in T-states.
All transfers are bytes. m is an M1 opcode read with refresh, f an operand
read at PC, r/w memory read/write, u/v port read/write, i an internal
cycle, a an interrupt acknowledge with refresh, h an ignored M1 read with
refresh (HALT or NMI). Refresh is a phase of the same cycle. Excess T
beyond nominal bus activity extend that cycle. A separate i token has its
own BUSREQ boundary. The internal-cycle partition and evidence are in §9.2.

Use zero-based cycle index j. BUSREQ samples on the rising edge of the
last T of **each** j. At the terminal cycle of an instruction/iteration
that sample also tests INT and the latched NMI edge, subject to EI/prefix
state (§7.3, ADR-0004 §4). A fetched prefix alone has no interrupt
boundary. WAIT is sampled on the bus-cycle phases named in `signals`,
never on a trailing internal extension or an i cycle. Additional waits
move later samples. T2/T3/T4 denote named bus phases, not absolute
elapsed T after inserting waits (UM008011-0816 Figs. 5–10).

Rows include their canonical prefixes. A transition row totals only the
prefixes through that byte. When dispatching its continuation, consume
the shared prefix **once**. DD/FD chains retain the last index prefix,
each discarded prefix adding one m4. DD/FD before ED is discarded.
Indexed CB operands appear in bus order (index prefix, CB, displacement,
final opcode, data). No interrupt acceptance between prefix bytes.
For repeating block forms store one repeating and one terminal iteration.
For N iterations the total is (N−1) × repeat + final, componentwise,
bounded by `counts`. Interrupts can end the run at each iteration.
HALT repeats the HALT entry until release and has no finite count bound.

For general IM 0, dispatch the externally supplied byte in base space.
Replace its first m cycle by an acknowledge of the same length + 2 T,
preserving any internal extension and omitting that byte's PC increment.
Subsequent bytes use normal memory cycles (§7.1, UM008011-0816 IM 0).
M count is unchanged. IM0-RST gives the MD case. NMI and IM 1/2 have
dedicated paths. External service time, HALT dwell and arbitrary chains
of prefixes are outside single-form totals.

Run `python3 tools/spec_extract_check.py` from any working directory
using the script's path. JSON object keys must be unique.

## Reproduce the X1b corpus comparison

Run `TOP_CORPUS_DIR=/path/to/corpus python3 tools/extract_vs_vectors.py`.
The checker verifies each file against the repository SHA-256 manifest,
including quarantined files. It prints one TSV row per form, even for
forms with zero vectors, plus CPU totals. The pinned run
contains counts and first witnesses. Use `--differences FILE` for each
failing vector, or `--cpu z80` to run one processor. File-relative vector
indices and difference positions start at zero. MC68000 positions count
expanded events (each two-clock idle counts once). Z80 positions count
T-states. An unexpected difference fails the command. `--strict` also
fails on the documented split TAS lock. CI uses `--skip-absent` to allow
running without a local corpus.

The MC68000 comparison starts at IRD, evaluates path conditions and
counts from entry registers, IRC and sparse RAM, and compares direction,
duration, FC, byte lanes, and transfer order. A recorded address error
selects the fault suffix after the attempted transfer. For operand EAs
the checker also verifies transfer alignment. Long-word pairs and stack
frame slots distinguish otherwise identical bus events. The Z80 decoder
starts at PC, follows prefix transitions, and selects the branch or
block-iteration path from initial state. Each M-cycle expands into the
corpus pin convention, with checks on instruction-stream, operand and port addresses
and an IR address check during M1 refresh. Both comparisons require the end
of the sequence at the end of the trace.

These are transaction-level comparisons with one generator per CPU.
The Z80 rows cannot distinguish boundaries within a stretch of quiet
T-states, and neither corpus records interrupt-sample edges. Register
results and general data-bus values belong to the CPU execution gate.

## EXTRACT-FORMAT v2 proposal

Opt in with `(version, cpu) = (2, "tlcs900h")`. Version 1, its two
grammars and its checkers stay unchanged. Reject unrecognised pairs.
[NGP input](ngp/tlcs900h.extract.json) uses local **states**. The
[CPU header](../../crates/top-tlcs900/src/lib.rs) §§2–8 defines fields,
effects, evidence and physical expansion. Require unique keys, disjoint
(lead, second-byte) selectors across spaces and disjoint opcode selectors
within each space. For example, F3 13 selects `relative`, while F3 03
selects `dst`. An unconstrained second byte matches all values.

- Match either a `base` form's `opcode` or a `prefixes` triple
  `[selector, mode, sequence]` followed by a form in that space. A selector
  is a hex byte or inclusive hex range, optionally followed after a space
  by a second hex byte or eight MSB-first bits with dots free. That second
  byte is **part of** the prefix data. Consume exactly the bytes in the
  prefix sequence, then test the next byte as `opcode`. Unmatched lead,
  selector or opcode consumes through the failing byte only, retains
  completed prefix work and takes `entries[fallback]`. Optional `canonical`
  lists documented lead bytes/ranges separated by spaces. Other matching
  prefixes use the aliases in §6.
- Form keys are stable family IDs. Append mode to distinguish addressing
  variants. `size` names the encoded operation width. `paths` values
  and `entries` are `[nominal states, sequence]`. Add prefix states once.
  For IRQ or NMI select `irqSxV` for narrow regions (stack S, vector V
  in bits), otherwise use the 16/16 row. Split the transfers before
  checking that total. The 8/8 internal reduction is provisional (U-1307).
  SWI and illegal-instruction entry have no printed narrow-stack total.
  Split their beats normally without applying an IRQ budget adjustment.
  A null total leaves elapsed time unqualified. Choose `normal`, condition
  `taken/fallthrough` (DJNZ tests the decremented result), EI
  `enable/disable` (disable iff low three bits are seven), or A-indexed
  byte `valid/high` (high iff A bit 3 set). Expand `3+k` with `counts.k`.
  For n elements use n−1 `repeat` bodies then `final`, stripping the prefix
  and leading `f` on all but the first. Each body is interruptible at its end.
  For an XBC alias, check one iteration and its exit conditions (CPU §5).
- Split on spaces. `f` consumes one opcode byte, `dN` N stream bytes.
  `iN` offers N internal states for prefetch, `ik` offers k (omit zero).
  Treat adjacent internal tokens as one refill window. With
  `demand: "next-window"`, a miss on the first `f` adds a full beat.
  For each later miss in `dN` or a suffix `f`, fetch immediately and
  subtract the quoted beat cost from the next window of this instruction
  before speculative refill. Floor the remaining budget at zero and discard
  any excess charge at that window. Excess time and dynamic holds delay
  subsequent events (§8.1).
  `idle` costs one state without refill. `rB/W/L`, `wB/W/L` are operand
  transfers, `rDE rHL` ordered word reads, `push`/`pop` plus B/W/L/SR/PC
  stack transfers, `v` and `vReset` vector reads. `x` redirects and flushes,
  `halt` enters standby. Use §8 to expand queue hits, misses, split beats
  and waits before comparing ordered events, lanes, durations and samples.
  `signals.default` marks the final state, also on repeat. `sample: defer`
  and exception/reset entries suppress that poll. `haltRun` uses its own
  rising-edge poll. A null edge denotes the §8 fallback, never a missing poll.
