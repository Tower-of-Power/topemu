<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0072 — `top-arm`: architecture levels, coprocessors and exits to the machine

- Status: Accepted, 2026-12-24, by the architecture guardian under the owner's delegation
- Date: 2026-12-24
- Deciders: the architecture guardian, under the owner's delegation
- Inputs: #3408, #3071, epic #3062; gap KG4 and decisions D3 and D6 of the
  [Zeebo plan](../research/zeebo/plan.md); gap 3, decisions D9 and D10 of the
  [N-Gage plan](../research/ngage/plan.md); [ADR-0062](0062-zeebo-family.md) §3,
  §5 and §8; [ADR-0060](0060-dreamcast-family.md);
  [U-1462](../unknowns/U-1462-arm7-fault-behaviour.md)

Code was read at `95d946386`. Nothing here was compiled or measured: every
signature, and every statement about speed, is **UNVERIFIED** until its step
lands.

## 0. Decision in brief

1. `top-arm` has three executors. **Only one of them, `Cpu`, gets architecture
   levels.** The executors of the GBA and of the ARM60 family keep their code, but for
   one line of the GBA in step 2 (§2.1).
2. A level is a type parameter, so a present user compiles to what it compiles to
   today. `Cpu` stays the name of the ARMv4T core.
3. A coprocessor belongs to the machine. The core asks its bus, and the default
   answer is "none there", which is the undefined trap of today.
4. A **gate** (Zeebo) needs no code in the instruction path: the machine asks the
   core for the next address between two instructions.
5. A **trap exit** (N-Gage) is a question to the bus before anything changes. It is
   designed here and is not built until that family starts.
6. Abort delivery waits for #3071. The Zeebo's first machine does not need it.

## 1. Context

### 1.1 The scenario that fails

*A game of the Zeebo calls a method of an interface. The method's address was read
from a table that our operating environment filled, and nothing is behind it: the
call has to come out of the interpreter. Before that, the game's compiler emitted
`UXTB`, `BLX` and `LDRD`, and the core took the undefined trap on the first of
them. On the N-Gage the system call is a software interrupt, and the core goes to
address 8, where this project has no code to put.*

The easy ways out are a second ARM core for each console, or a flag tested on
every instruction by the consoles that already work.

### 1.2 Who lives on this crate

| User | Executor | What it calls |
| --- | --- | --- |
| Atari 2600, DPC+ and CDF cartridges (`crates/top-a2600/src/cart/tier1/arm.rs`) | `Cpu` | `new`, `state`, `jump_to`, `step`, `thumb`; its own `Bus` |
| Lockstep test with `top-cortexm` (`crates/top-vectors/tests/cortexm_vs_arm_thumb.rs`) | `Cpu` | the same |
| Game Boy Advance (`top-gba`, `crates/top-core/src/gba`) | `gba::GbaCpu` | `boot`, `run`, `snapshot`, `bus_context`, the state chunk `ARM7`; the disassembler |
| 3DO (`top-machine-tdo`) | `armv3::Arm60` | `run_play`, the `Master` run, state, debugger decode |
| SNES ST018 (`crates/top-snes/src/chips/st018.rs`) | `armv3::Arm60` | `step_bus` with this crate's `Bus`, `from_st018_state` |
| Dreamcast sound processor (ARM7DI, little-endian) | `armv3::Arm60` | the configuration `arm7di::aica`; no machine yet |
| Zeebo | `Cpu` at the ARMv6 level | this document |
| N-Gage | `Cpu` as an ARM920T | this document, later |

`GbaCpu` has its own state machine on `top_bus::Bus`, because the GBA needs a cut
between any two bus cycles. Neither it nor `Arm60` calls `step`, but both borrow:

| From | `GbaCpu` | `Arm60` |
| --- | --- | --- |
| `alu.rs` | `add_with_carry`, `multiply_cycles`, `gba_multiply_carry` | `add_with_carry` |
| `arm.rs` | `shift_imm`, `shift_reg`, `dp_result`, `Block`, `Class`, `gba_class_of` with its own table | `shift_imm`, `shift_reg`, `Block` |
| `thumb.rs` | `thumb_alu_result`, `thumb_alu_writes` | nothing |
| `cpu.rs`, `bus.rs` | `State`, `Mode`, `Exception`, the flag masks; of `Cpu`: `condition`, `reg_in`, `set_reg_in`, `switch_mode`, `spsr`, `set_spsr` | `Cycle`, `Dir`, `Kind`, `Lines`, `Size`, the `Bus` of `step_bus` |

What these call in turn, such as the single shifts, counts as borrowed too. The
disassembler for the GBA also reads `Class`.

**So the two rows named as the speed bar, GBA and 3DO, do not run the executor that
changes.** They catch damage through shared functions and code layout, nothing
more. §7 adds a row that does run it.

### 1.3 What is there already

- `Bus::cycle_checked` in `crates/top-arm/src/bus.rs` returns a fault flag. `Cpu`
  never calls it. Its bus reports a bad address by a flag of its own, and the
  cartridge stops the program.
- `Bus::arm_swi` in `top-bus` tells an observer about a software interrupt on the
  GBA and the 3DO. It cannot stop it, and stays as it is.
- The cartridge board already does what D6 asks for: after each step it compares
  `r[15] - 8` with a few addresses that belong to the driver.
- `top-arm-v6` has the decode rows, the pure functions and the disassembler of
  ARMv5TE and ARMv6. No crate uses it. `top-arm920t` has the CP15 registers, the
  translation table formats and the cache geometry, is excluded from the workspace,
  and no crate uses it either.

## 2. Architecture levels

**2.1 The parameter.**

```rust
// top-arm, cpu.rs
pub struct ArmCore<L: Level> { pub state: State, extra: L::Extra }

/// The ARM7TDMI-S, as every present user knows it.
pub type Cpu = ArmCore<V4T>;

/// Sealed: a level is part of the core, not something a machine writes.
pub trait Level: sealed::Sealed + Copy + Eq + core::fmt::Debug + 'static {
    const ARCH: Arch;
    /// Whether the coprocessor space asks the bus (§3) or is undefined.
    const COPROCESSORS: bool;
    /// What the level adds, by bits 27:20 and 7:4 of an ARM opcode (§2.2).
    const ADDED: &'static [Added; 4096];
    /// What this level keeps beside `State`; `()` for ARMv4T.
    type Extra: Copy + Eq + core::fmt::Debug;
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Arch { V4T, V5T, V5TE, V5TEJ, V6, V6K }
```

- **L1.** A difference between levels is a test of `L::ARCH` or another constant of
  `L`. The compiler removes it. **No level is a value that is read while an
  instruction runs.**
- **L2.** `Cpu` is an alias and not a defaulted parameter. `Cpu::new()` would not
  compile with a default, because Rust does not use defaults for an expression. With
  the alias no other crate changes a line. The literal `Cpu { state }` stands in
  `gba/mod.rs` and in two tests of this crate; step 2 replaces it with
  `Cpu::from_state`.
- **L3.** `Arch` has every step of the architecture, because rows of the manual are
  marked with it. `Level` has a type only for a processor that a machine composes.

| Level type | Processor | State |
| --- | --- | --- |
| `V4T` | ARM7TDMI-S | exists as `Cpu` |
| `V6` | ARM1136, first revision: Zeebo | steps 4 to 6 |
| `V6K` | ARM1136 r1 and later | not written; one more type if [U-5401](../unknowns/U-5401-zeebo-core-revision.md) says so |
| `Arm920T` | ARMv4T with a coprocessor port and base-restored aborts: N-Gage | **named only**, not written before that family starts |

ARMv3 is not in the list. It has 26-bit modes and program status in R15, and its
executor is another one.

**2.2 Decode.** `Class` and its table stay as they are, for every level. All added
instructions sit in places that ARMv4T leaves undefined. So the arm of
`Class::Undefined` is the way to them: a level with additions looks in a second table
there, of the enum `Added`, which has one variant for each family of instructions
(about 25). In an ARMv4T build that arm is the undefined trap, decided by L1. An added
instruction pays one more load. `GbaCpu` and the disassembler match on `Class` and
never see an addition. The table of `V6` is computed at compile time from the rows of
`top-arm-v6`. A test walks all 4,096 places and proves that the order of the rows
decides nothing, and that no addition takes a place that ARMv4T has.

Three places are outside the table: the space with condition `1111`, which ARMv4T
never executes; the Thumb additions; and loads into R15, which change the
instruction set from ARMv5T on. Each is a test of `L::ARCH` where that case is
decided today.

*Changed on 2026-12-24, while step 2 was measured.* The first form gave `Class` one
variant for each family and the matches of the others a last arm. With the first new
variant `gba-heavy` rose by 0.24 %, over its limit in §7. This is the fallback that
this section named, without the extra variant it had. It measures +0.16 %, inside the
limit but not at the base: a later step has 0.04 points left in that row.

**2.3 State of a level.** The status word is already a whole `u32`, so Q, GE, J, E
and A need no field. `V6` adds the exclusive monitor: armed or not, address, size.

**2.4 Data accesses of ARMv6.** Unaligned words and halfwords, and big-endian data
under E, are read from the status word and from a setting the machine gives when it
builds the core. They exist only for `V6`. What the Zeebo's system software sets is
not known. The step that builds it files the unknown.

**2.5 Time.** ARMv4T describes its time as bus cycles, and the bus charges them.
ADR-0062 §3 gives the Zeebo a cost for each class of instruction instead. The bus
gets one more function, which ARMv4T never calls:

```rust
// top_arm::Bus
/// An instruction of a level without a bus cycle model has run.
/// `beats` is the number of registers of a block transfer, otherwise 1.
fn cost(&mut self, _class: CostClass, _beats: u32) {}
```

`CostClass` is a small public enum: not executed, ALU, ALU with a register shift,
multiply, long multiply, load, store, block transfer, taken branch, coprocessor.
The numbers and their version live in the machine. `V6` does not call `cycle` with
`Kind::I`. Whether the ARM920T uses this or bus cycles is decided with its ticket
A-02.

*Rejected:* **an own `top-arm11` crate.** It would copy the register banks, the
shifter, the block transfers and Thumb. *Rejected:* **a level field in the core.**
Every ARMv4T instruction would load it. *Rejected:* **levels in `GbaCpu` too.** No
console with a later level needs a cut inside an instruction, and that is the
executor whose speed matters most today. *Rejected:* **one `Cargo` feature per
level.** Features are joined across a workspace, so the desktop would build all.

## 3. Coprocessors

```rust
// top_arm::Bus
/// A coprocessor instruction whose condition passed. `None`: nobody answers, and
/// the core takes the undefined trap. Called only when `L::COPROCESSORS`.
fn coprocessor(&mut self, _call: CoprocessorCall) -> Option<[u32; 2]> { None }

pub struct CoprocessorCall {
    /// The instruction. Methods give the number, `CRn`, `CRm`, both operations and
    /// the direction.
    pub opcode: u32,
    /// What the core sends: `Rd` for MCR, `Rd` and `Rn` for MCRR, otherwise 0.
    pub sent: [u32; 2],
    pub privileged: bool,
}
```

- **C1.** It covers `CDP`, `MCR`, `MRC`, and from ARMv5 on `MCRR`, `MRRC` and the
  unconditional forms. The core writes the answer to the registers. `MRC` to R15
  writes the four flags.
- **C2.** The registers of a coprocessor are the machine's: in its state, in its
  chunk, behind its bus. `top-arm` offers register files as plain types, such as
  `cp15`, and the machine holds one if it wants it.
- **C3.** `LDC` and `STC` stay undefined. No coprocessor of the two consoles has a
  memory transfer: neither has VFP, and CP15 has none. A machine that needs them adds
  them with its own step.
- **C4.** ARMv4T without a coprocessor stays as it is: the trap, and no question.
- **C5.** The Zeebo's applet is taken to run unprivileged
  ([U-5400](../unknowns/U-5400-zeebo-applet-execution-environment.md)). The first
  machine answers the barrier and cache operations a user program may use, does
  nothing for them, and answers `None` to all others.

*Rejected:* a coprocessor as a second type parameter. It cannot reach the memory it
controls without borrowing the bus, and the bus is already there.

## 4. The gate: a branch into a reserved range

**4.1 There is no exit in the interpreter.** Between two instructions the core is a
plain value, and the address of the next instruction is a function of it. The
machine asks:

```rust
impl<L: Level> ArmCore<L> {
    /// The address of the instruction that runs next.
    pub const fn next_address(&self) -> u32;   // r[15] less two instructions
    /// Go to `target` as `BX` does: bit 0 chooses Thumb.
    pub fn branch_exchange<B: Bus>(&mut self, bus: &mut B, target: u32);
}
```

```rust
// the machine's loop, one step of ADR-0062 §5.1
let next = cpu.next_address();
if next >= GATE_FIRST && next <= GATE_LAST {
    self.call(slot_of(next));                          // reads r0..r3, sp; sets r0
    cpu.branch_exchange(&mut bus, cpu.state.r[14]);
} else {
    cpu.step(&mut bus, Lines::default());
}
```

**4.2 The contract.**

- **G1.** The range is a constant of the machine. The core does not know it.
- **G2.** The branch has happened: the two fetches of the refill ask the bus for
  addresses inside the range. The bus answers zero for them, charges nothing and
  reports no fault.
- **G3.** The last page before the range is not mapped, so a program cannot run into
  the range without a branch.
- **G4.** The gate is part of the state without a field. A state taken there has the
  gate's address in it, and the restored machine finds it again.
- **G5.** The machine looks for a gate **before** it calls `step`. So an interrupt
  waits until the call has returned, and no instruction is ever run from the range.
- **G6.** A table slot holds an even address, so a call from Thumb arrives in ARM
  state with bit 0 of the link register set, and `branch_exchange` goes back to
  Thumb. This works from ARMv4T on.
- **G7.** Calls that run guest code use the same thing (ADR-0062 §5.2): the
  link register given to the guest function is itself a gate.
- **G8.** A state can be taken while such a call has not returned. G4 covers the core
  and not the component behind the gate. Where that component keeps what it needs to
  go on is decided in ADR-0073 (#3417), all of it in guest memory or in plain tables.
  No step of this document may put it in the core.

**4.3 Traps of the Zeebo.** The first machine treats a software interrupt, an
undefined instruction and an access outside its memory as an error of the program:
it stops with a diagnostic. The eight vectors are a second reserved range for that.
The banked link register names the instruction. It does not need §5.

**4.4 Cost.** One subtraction and one comparison for each instruction of the
Zeebo, and nothing for anyone else. The cartridge board of the Atari 2600 has the
same comparison today and can use `next_address` when it is next changed. It does
not have to.

*Rejected:* **a test in the refill**, which every branch passes. The refill is deep
in the call, so it can only leave a flag, and the flag has to be tested for each
instruction anyway. *Rejected:* **a trapping instruction in guest
memory** (D6 of the plan): a game that reads its tables sees it, and it is one more
thing to keep stable in states.

## 5. The trap exit: before the vector (designed, not built)

For the N-Gage. A software interrupt there carries its number in the opcode and has
to leave the core in the caller's mode, with nothing banked. An abort has to be
repaired and run again.

```rust
// top_arm::Bus
/// The core is about to take this exception. Nothing has changed yet.
fn trap(&mut self, _trap: &Trap) -> TrapAnswer { TrapAnswer::Vector }

pub enum TrapAnswer { Vector, Leave }

pub struct Trap {
    pub kind: TrapKind,
    /// Address and word of the instruction.
    pub address: u32,
    pub opcode: u32,
}
pub enum TrapKind {
    SoftwareInterrupt,
    Undefined,
    PrefetchAbort,
    DataAbort { address: u32, write: bool },
}

impl<L: Level> ArmCore<L> {
    /// Go on behind the instruction that left: the machine has done its work.
    pub fn skip<B: Bus>(&mut self, bus: &mut B);
    /// Take the exception after all.
    pub fn deliver<B: Bus>(&mut self, bus: &mut B, trap: &Trap);
}
```

- **T1.** After `Leave`, `step` returns and the core is what it was **before** the
  instruction: registers, status, prefetched words. A data abort has done bus cycles,
  and its registers are put back (the ARM920T restores the base).
- **T2.** The bus remembers that it answered `Leave`, and the machine's loop reads
  that. `step` keeps its signature.
- **T3.** From there the machine does one of three things: `skip`, `deliver`, or
  `step` again, which runs the same instruction and repairs a page fault. A state
  taken at that point needs no field: the restored machine runs the instruction and
  gets the same question.
  *Changed on 2026-12-29, with step 9:* a prefetch abort is the exception. The refused
  word is not an opcode, and ADR-0087 §4 allows no implicit retry, so after a repair the
  machine calls `jump_to(trap.address)` before `step`. The mark of the refused word is in
  the state.
- **T4.** Interrupts are not asked. The machine drives those lines itself.
- **T5.** The default answer is a constant, so a bus that does not write the function
  has no question in its code. `GbaCpu` and `Arm60` do not have it.

It is built when the N-Gage starts, as step 8, and may be corrected there. Until
then no code of it exists, and no other system may rely on it.

*Rejected:* one mechanism for §4 and §5. A gate is reached **after** a branch with
the caller's registers intact, and a trap is met **before** an instruction whose
effects must not happen. Making the Zeebo ask at each branch, or the N-Gage look at
each next opcode, costs both of them something for each instruction.

## 6. Aborts, and how this relates to #3071

- `Bus::cycle_checked` is the place where a fault enters `ArmCore`. `Cpu` goes on
  calling `cycle`. A constant of the level says which one it calls, so ARMv4T does
  not pay.
- **The first Zeebo machine does not need abort delivery.** Memory is flat, a bad
  address is an error of the program (§4.3), and no guest handler exists. So nothing
  here waits for #3071.
- Delivery is step 9: it needs what #3071 decides about the kind of fault, restart
  and time. It covers the prefetch and data abort of `ArmCore`, with the base updated
  or restored, by level.
- The GBA has no abort source on its board, and `GbaCpu` gets none. `Arm60` already
  delivers aborts.
- *Step 9, 2026-12-29:* the constant is `Level::ABORTS`. `V6` and `Arm920T` restore the
  base. The updated base of the ARM7TDMI exists behind a level of the tests only, and
  `Cpu` still calls `cycle`. The refused fetches go into the chunks, `ARV6` and `A920`
  version 2. The header of `crates/top-arm/src/abort.rs` is the specification.
- U-1462 asks what a real cartridge chip does. Step 9 makes an answer possible. It
  does not give one, and the entry stays open.

## 7. Speed

**The bar: no present user gets slower.** Host instructions decide, not time.

| Row | Shows | Limit |
| --- | --- | --- |
| `gba-heavy` of `top-bench` | shared functions and layout, `GbaCpu` | +0.2 % |
| `tdo-dspp` of `top-bench` | the same for `Arm60` | +0.2 % |
| `arm-v4t` of `top-arm`, **new** | `Cpu` itself: a fixed ARM and Thumb program of this project on a flat memory | +0.5 % |

- The new row lands first, alone, so that before and after run the same program. It
  is a small bench target of `top-arm` itself, so its release build compiles this
  crate and the few it depends on, and not the emulator. A row of `top-bench` may
  wrap the same program later. The bar is the small one.
  *2026-12-24:* the program is the example `arm_v4t` of `top-vectors`. The
  architecture lint allows no external crate in a chip crate, not even for a bench,
  and the count needs one. `top-vectors` already tests this core and builds a dozen
  small crates.
- `arm-v4t` is measured in every step that §9 marks. `gba-heavy` and `tdo-dspp` need
  a release build of `top-bench`, so they are measured in steps 1, 2, 4 and 7, and
  in any other step that edits something `GbaCpu` or `Arm60` borrows (§1.2). A step
  that leaves all of that byte for byte says so in its body in place of the two
  counts.
- Before and after come from the same machine, tool chain and options, one after the
  other, and are written in the pull request.
- A step over a limit does not merge: it takes the fallback of §2.2 or goes back to
  design.
- Each release build asks the guardian for the release slot.
- The limits are a margin for layout and not a budget. A rise that repeats in the
  same row over two steps counts as one rise.

The Zeebo has no limit here. A 528 MHz processor on an interpreter is not expected
to run at full speed on every host. That is gap KG1 of its plan. A block engine later
takes the decode rows of §2, `next_address` as the place where a block has to end,
and `ArmCore` as its reference.

## 8. State identity

- `State`, the `ARM7` chunk (version 2) and `AR60` do not change. The lock rows of
  the GBA, the 3DO and the SNES stay. The cartridge board of the Atari 2600 saves
  registers of its own and not `State`.
- No file under `armv3/` changes, so `actions.txt` and its digests stay as they are.
- The processor at the `V6` level gets a standalone chunk, `ARV6`, version 1, with
  `State` and the monitor. Its row is appended to `schemas/shared.lock` by the step
  that writes it (ADR-0062 §4.3). It refuses an unknown mode, a bank that does not
  belong to the mode, and a monitor size that does not exist.
- An `Arm920T` gets its own chunk later. One chunk never holds two levels.

## 9. Steps

Each is one small pull request. A signature that a present user calls changes only
in a pull request that also changes every caller. None of these steps does.

| Step | Content | Measured |
| --- | --- | --- |
| 1 | The row `arm-v4t` and the base counts of the three rows | all three, base |
| 2 | `ArmCore<L>`, `Level`, `Arch`, `V4T`, the alias `Cpu`; the coprocessor question, with a test-only level that asks it | all three |
| 3 | `next_address`, `branch_exchange`, and tests of a gate from ARM and Thumb | no: no present user calls them |
| 4 | The files of `top-arm-v6` move into `top-arm`, and the crate and its place in the workspace go. `V6` with its table, the status word and the ARMv5TE instructions | all three |
| 5 | The ARMv6 instructions in ARM and Thumb state, unaligned and big-endian data | `arm-v4t` |
| 6 | The exclusive monitor, `cost`, the chunk `ARV6`, the disassembler joined to the present one | `arm-v4t` |
| 7 | CP15 for a user program of the ARM1136 as a register file | all three |
| 8 | [#4791](https://github.com/Tower-of-Power/topemu/issues/4791) · `Arm920T`: the files of `top-arm920t` move, the crate goes, `trap`, `skip`, `deliver` | `arm-v4t`; **with the N-Gage** |
| 9 | [#4792](https://github.com/Tower-of-Power/topemu/issues/4792) · Abort delivery | `arm-v4t`; **after #3071** |

- The first Zeebo machine needs steps 2 to 7.
- `tools/arm_v6_decode_compare.py` and the links to the crate move with step 4.
- Step 2 and step 5 can be split if they get large. The order stays.
- The speed thread of the 3DO works in `armv3/` and in its own machine crate. No step
  edits either. If one should have to, its author asks that thread first.
- #3408 closes with step 7. Its author then opens two issues and writes their
  numbers into the table: step 8 under the epic of the N-Gage, and step 9 with #3071
  as its blocker.

## Consequences

- One ARM core for every console with ARMv4T or later. The third console with an ARM
  processor adds a level type and its rows.
- `top_arm::Bus` grows by two functions with defaults now, and by one later. No
  implementation changes.
- `ArmCore` is compiled once for each level and bus, so the desktop grows by one copy
  of the interpreter.
- States, movies and results of present systems do not change. Determinism: the core
  has no new input.
- A family that wants to stop at an address pays for its own comparison.

## Alternatives considered

They stand with their sections: §2.5, §3, §4.4 and §5.

## Acceptance tests

- All present tests of `top-arm`, the GBA, the 3DO, the ST018 and the cartridges
  pass in every step, with no edit but the literal of L2.
- `Class`, `classify` and the two tables are those of before.
- Each decode row of ARMv5TE and ARMv6 is reached from the table of `V6`, and from no
  other place.
- A word that is undefined on ARMv4T takes the trap on `Cpu` in each step.
- With the test level, `MRC`, `MCR` and `CDP` reach the bus with the right fields, a
  refusal is the undefined trap, and `MRC` to R15 writes the flags only.
- A gate is found from `BX`, a load and a block load into R15, and from ARMv5 on
  `BLX`; from ARM and from Thumb; and after save and restore. The return arrives in
  the caller's state.
- An interrupt that is pending at a gate is taken after the return.
- A state of the `ARV6` chunk with an illegal value is refused.
- The three rows of §7 stay inside their limits.

## Unverified and open questions

- Why `gba-heavy` is 0.16 % above its base after step 2, with the text of its decoder
  unchanged. Probably the layout of the program; not looked into.
- No public test set for ARMv5TE and ARMv6 was found
  ([U-5403](../unknowns/U-5403-zeebo-armv6-instruction-tests.md)). The tests come from the
  manual, and LLVM was the second opinion for decode.
- [U-5401](../unknowns/U-5401-zeebo-core-revision.md): the revision. The first
  machine takes `V6`, and an instruction of ARMv6K stops it.
- §5 was not tried against a real call of the N-Gage's system.
