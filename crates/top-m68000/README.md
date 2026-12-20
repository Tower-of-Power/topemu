# MC68000 micro-program tables

`microprogram.json` is the chip description. The independent timing reference is
[the MC68000 extract](../../docs/specs/md/m68000.extract.json). The tablegen
validator walks the description's compiled graph before writing `src/tables.rs`.
Source EA, destination EA and execute run in that order for each opcode. A form's
numeric `id` is its saved identity. Its index in `ENTRIES` is derived.

## Editing a form

Each form supplies opcode patterns and operand modes, then provides an execute
path per outcome. The `@` forms are out-of-band entries. Optional `source` and
`destination` keys refer to reusable EA segments. For the purpose of those
segments, an operand read is a source even when the operand's address is reused
for a later write.

A path contains its sample contract, code and nominal `[clocks, reads, writes]`.
Code uses the extract's bus tokens, with each step written
`event/stage/live/commit`. The stage, event and family select the action name.
`live` describes the latch or operand roles used by the step. Commit stages
attach documented effects to the phase as `before:` or `after:`. A `result:`
annotation identifies the result when the spec gives the successful path
without fixing register visibility at a fault. A dash denotes no declaration.

- `!` marks the pre-cycle IPL sample. A class B write samples IPL with
  no queue shift. Ordinary prefetches address AU, shift IR, load IRC and
  advance AU. `:t` addresses a refill target, loads IRC and
  advances AU. `:d` discards a read at AU. `:x` discards a read at a target.
- `+` joins successive steps. `*N` repeats a fixed body. `*k` repeats one
  whole body under the form's counter bound. `*k-N` accounts for iterations
  already spent, as in the shared divide decision idle.
- `tr ti tw` is the locked TAS read, modify idle and write. Each `pin` step
  spends two clocks and issues one RESET pin transaction. The actions set
  the level to assert or release. `stop` marks entry to the dormant STOP state.

The graph shares matching path prefixes. The previous action selects a branch
by returning a declared `Cond`. A bounded loop has a count-more edge and an exit.
A loop whose counter can be zero also has a bypass edge. TRAPV has a decode
selector because its two outcomes begin with different bus kinds and only the
non-trapping outcome samples before that first cycle. The selector runs before
the first timed step. Privilege substitution uses the separate privilege entry.

Ordinary fault prefixes follow the validated path up to the faulting cycle.
Word alignment faults branch before calling the bus. Transfer BERR branches to
the bus-error frame, IACK BERR continues with vector 24, and a fault in Group 0
exits to HALT. The extract gives the frame after the fault and leaves IACK VPA
duration to the composition. The engine will implement the sample and bus
contracts, including the STOP sampling grid and the first-edge IPL placeholder.

## Regeneration

Run `cargo run --locked -p tablegen` to regenerate or add `-- --check` to verify
the checked-in bytes. `-- --list-actions` lists the action names and their
required return conditions so edits to the description can be reconciled
with `actions.txt`. Use `-- --update-locks` for a reviewed change to the
continuation definitions.

`actions.lock` uses pending digests until the Rust arms exist. In
`src/actions.rs`, put `// tablegen: ActionName` before each matching
`Act::ActionName =>` arm and `// tablegen: end` after the last one. An arm edit
requires a revised action number or an appended new digest and
same-continuation reason on that action's row in `actions.txt`.

`continuations.lock` records the ordered steps, flags, edges, latch roles,
commit stages and action revisions in each form digest. It distinguishes
development records from released continuations. This step defines no File-form state chunks and adds no rows to
`schemas/shared.lock`.

Tablegen also generates the Group 0 address-error lookup from the specification's
`m68000-fault-paths.tsv`. The lookup uses the instruction form and the ordinal
and direction of the attempted access. Register updates stay in the instruction
actions. The lookup supplies the fault PC and the MOVE status stage.

## Running the core

`M68000` implements `top_bus::Master` and `top_state::Stateful`. A
composition supplies its clock, master ID, filtered IPL and captured external
reset (`Inputs::reset: AsyncIn`). The core takes any outstanding grant receipt
before deciding the capture. It calls `Bus::abandon` for an accepted reset
and starts the reset sequence once the pin is released and bus occupancy
has ended (ADR-0007 §5).
It schedules bus effects and owns TAS write-back routing by target, IACK
timing and one serialized E-clock origin per 68000. The engine holds the
request operands, sample position and continuation at every yield. It drives
`RESET_PIN` with two timed `Pin` transactions and masks external reset
between their commits. At the first stop point after the pulse, it accepts a
still-asserted capture and reports a released capture through `Bus::dismiss`.
The composition routes the pin to board lines without
bus arbitration or occupancy. The vector rig logs the two effects separately
and includes their clocks in the oracle's 128-clock idle interval. Where the
pulse sits in the 128 idle clocks is `placeholder` (crates/top-m68000/src/engine.rs §7.2): the
pin steps are the second and the 64th micro-op, so the effects fall at
clocks 4 and 128 with the effect at each step's end, 124 clocks apart. The
rig's E-clock model is also `placeholder`: the spec's interim 9–18-clock
autovector window (crates/top-m68000/src/lib.rs §9 item 1), ending on the first falling E
edge at least nine clocks after grant, and a divider origin that a reset
does not move. Both remain open in U-0085 and U-0059.

Run the pinned corpus from the workspace root with
`TOP_CORPUS_DIR=/path/to/corpus cargo run --release -p top-vectors --example m68000`.
An optional filename substring selects files. Put `--bench` before that
substring to time passing instructions on a flat bus with hooks disabled.
The runner reports the three pass counts and the number of exempted vectors
per file. The corpus exception manifest names the file quarantines, the five
Group 0 generator divergences and the field-level comparison rules.
