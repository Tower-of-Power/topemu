# Z80 core and micro-program tables

`microprogram.json` declares the opcode forms and paths. The generator walks
the compiled graph and compares its traces with the independent
[Z80 extract](../../docs/specs/md/z80.extract.json). Its checked-in output is
`src/tables.rs`. The [Z80 spec](../../docs/specs/md/z80.md) defines the
instruction effects implemented by the action families.

## Editing a form

A form has a stable numeric ID, space and opcode pattern, operand size and
roles, and an action family. Register fields can be decoded from the opcode
with the current prefix state. The phase roles name the latches and values
used at each step, in bus order. For example, `PushHigh` is the first
predecrement stack write in a push, and `ImmediateHigh` consumes the second
byte of a little-endian stream operand. The shared commit table declares the
PC increment, R increment and bus-result latch for each kind.

Each path names an outcome, a cycle profile and an exit. Profiles declare
nominal [T-states, M-cycles] and use the extract alphabet with the syntax
`kindLength/BUSREQ/WAIT/refresh`. In `m6/6/2/3-4`, BUSREQ is on the
last T-state, WAIT begins on the falling edge of T2, and refresh spans
T3–T4 after inserted waits. A dash omits a phase. `w1` and `w2` mean
the falling edges of the first and second automatic Tw. WAIT re-samples on
each inserted Tw. BUSREQ uses FromEnd(1) so waits shift the sample. The
selected edge flags INT and the NMI edge count at the same sample for
instruction boundaries, including each repeat iteration and HALT dummy read.

The generator merges identical paths until a cycle or exit differs. The
action at the shared cycle gets a `Select` suffix and returns the condition
that chooses the outgoing edge. For example, conditional CALL decides
while fetching the low immediate byte, before the high byte's cycle length
differs. CPIR decides during its compare cycle with the memory byte already
latched. A repeat exit rewinds and re-enters decode, so each iteration
fetches ED and the opcode again. The architectural counter bounds the
number of iterations. For N iterations the cost is (N−1) × repeat + final.

## Decode and continuations

`DECODE` indexes `ENTRIES` in base, CB, ED, DD, FD, DDCB, FDCB order.
Each program starts at the cycle that consumes its own opcode, with any
earlier prefix cycles already consumed. A prefix exit sets the next space.
For DDCB/FDCB it first runs the shared displacement entry, then decodes the
final opcode from its non-M1 fetch. The validator joins those emitted
preludes with the selected paths to check the extract's full sequences.
Register-only DD and FD forms can share the same micro-ops as their base
form because the prefix state selects the registers.

IM 0 uses the base entry selected by the acknowledged byte and its IM 0
segment. This substitutes the first M1 with an acknowledge two T-states
longer, keeps any cycle extension, and omits the PC increment. The engine
needs the opcode and the prescribed duration within that fetch or
acknowledge before its final BUSREQ sample.

For an in-flight state, the form ID and segment identify the code span.
The step is relative to that span. A shared uPC can belong to several
forms, so its dispatch context remains part of the continuation. The lock
digest covers both segments, edges, cycle phases, action revisions, and
operand and latch roles.

## Engine

Construct a Z80 at a known instruction boundary with `Z80::new`, or
start held in reset with `Z80::power_on`. The composition supplies the
clock period and silicon selection, and maps active-low pins to asserted
inputs. It supplies RESET as an `AsyncIn` with the captured assertion's ID
and clock edge, the current level and the first captured release edge.
The composition bounds each run at the next capture and offers clock edges
to a blocked or dormant receiver (ADR-0007 §5).

The core takes any outstanding grant receipt before classifying the capture.
RESET captured only at M1T2 lets the instruction finish and clears PC on the
following dummy M1. The core reports that decision through `Bus::dismiss`.
A normal reset calls `Bus::abandon`, which cancels a posted or open cycle or
discards the result of a committed cycle while its effect and occupancy stand.
The Z80 leaves reset at the later of the captured release and the edge
returned by the bus.
The hardware outcome of a normal RESET after a write strobe is asserted
remains [U-0240](../../docs/unknowns/U-0240-z80-reset-during-write.md).

The engine takes the result and the last-T sample in edge order. A
`Pending` finish preserves any sample already taken and the retry token.
A fixed extension rides on `CycleReq::extra_clocks`, including the
indexed-CB opcode read. An opcode M1 or IM 0 acknowledge starts with a
4 T or 6 T bus record, respectively. Its effect is due at or before the
reported sample. The engine selects the generated entry using that
result, charges its extension once, and moves the sample and M-cycle
end by the charged clocks. Bus occupancy ends with the record. A
continuation between the result and sample retains the byte and timing.
See [ADR-0007 §3](../../docs/adr/0007-amendments-from-first-implementation.md#3-one-cycle-in-edge-order-z1).

A known action's preparation sets up the phase and any path selection
that can be made at that point. Retirement applies effects that depend
on the just-read byte, including the first decoded action. Both use the
same generated action and phase, so a terminal read can write a register
without introducing a fictitious M-cycle. Internal cycles use the
partitions in the extract.

## Vector gate

```sh
TOP_CORPUS_DIR=/path/to/tower-of-power cargo run --release --locked -p top-vectors --bin z80-vectors
```

The runner prints attempted, Straight, EveryStopPoint and Random counts
for every hash-checked file. It reports the first difference per plan
for each failing file and exits unsuccessfully on any difference.
Supply `-- --sample` to run the first vector in each file. The
BUSREQ regression is `sampled_busreq_survives_pending_and_line_release`
in `top-vectors`. A scripted wait moves the operand-read sample to edge 8,
and BUSREQ releases after the first `Pending` result.

## Regeneration

`cargo run --locked -p tablegen` regenerates both CPUs.
`cargo run --locked -p tablegen -- --check` checks the generated bytes.
`--list-actions z80` lists action names and conditions for reconciling
`actions.txt`. `--update-locks` updates the CPU sections of the shared
revision and continuation locks after review.

The `// tablegen: ActionName` and `// tablegen: end` markers in
`src/actions.rs` identify the arms sealed by `actions.lock`. When changing
a shared helper, review the continuation semantics of every action
that uses it.
