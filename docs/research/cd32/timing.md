<!-- SPDX-License-Identifier: MPL-2.0 -->
# CD32: 68EC020 timing specification

This is the specification for plan ticket C-21. It says how many clocks an instruction takes, how two instructions overlap, and how an access to Chip RAM stretches. What stays open is [U-4908](../../unknowns/U-4908-cd32-ec020-timing-on-chip-bus.md).

## Sources

- **[UM]** Motorola, *MC68020 / MC68EC020 Microprocessors User's Manual*, first edition, 1992. Section numbers below are of this manual. The copy read has SHA-256 `9c5c531d9b43cf8984aaa0509dd96690d37b657a2b7d1d3207ae643446a25146`.
- **[WU]** WinUAE at `07491870b61a20a4b6febf977dacbc2bec25437e`: `custom.cpp`, `newcpu.cpp`, `memory.cpp`, `gencpu.cpp`. Behaviour read; no code taken.

Confidence: *official* is [UM]; *single source* is [WU]; *derived* is worked out here from the official numbers, with the check stated.

## 1. Units

One processor clock is 2 crystal periods and one colour clock is 8, so a colour clock is 4 processor clocks (ADR-0057 section 2).

## 2. Two units that work at the same time

The processor has a bus controller and a sequencer. The bus controller makes every external transfer. The sequencer computes addresses and results. Each can work while the other does. If the sequencer asks for a transfer while one is running, the request waits in a queue. (Official, 8.1.3.)

- A read stops the sequencer until the data arrives.
- A write at the end of an instruction does not: the sequencer starts the next instruction. This is where overlap comes from. (Official, 8.1.4 and figures 8-3 to 8-6.)
- An instruction word that hits the cache costs no bus time. A miss reads the aligned long word, so the word next to it needs no second transfer. (Official, 8.1.1.)

## 3. The tables

The tables give three numbers for each case: best case (`BC`), cache case (`CC`) and worst case (`WC`), each with its reads, instruction accesses and writes. They assume aligned long-word operands, a 32-bit bus and transfers of 3 clocks. (Official, 8.2.)

| Section | Content |
|---|---|
| 8.2.1 | Fetch effective address |
| 8.2.2 | Fetch immediate effective address |
| 8.2.3 | Calculate effective address |
| 8.2.4 | Calculate immediate effective address |
| 8.2.5 | Jump effective address |
| 8.2.6 | `MOVE`, `MOVEA`: complete, nothing to add |
| 8.2.7 | `MOVEC`, `MOVEM`, `MOVEP`, `MOVES`, `EXG`, `SWAP`, moves of the status registers |
| 8.2.8 | Arithmetic and logic, multiply, divide |
| 8.2.9 | Immediate arithmetic and logic |
| 8.2.10 | Decimal and extended arithmetic, `CMPM`, `PACK`, `UNPK`: complete |
| 8.2.11 | Single operand |
| 8.2.12 | Shift and rotate; the count does not matter |
| 8.2.13 | Bit manipulation |
| 8.2.14 | Bit fields; memory cases by the bytes the field touches |
| 8.2.15 | Conditional branches: complete |
| 8.2.16 | Control: `BSR`, `JMP`, `JSR`, `LEA`, `LINK`, `CAS`, `CHK`, `RTS` and others |
| 8.2.17 | Exceptions, `TRAP`, `STOP`, `RESET` |
| 8.2.18 | `RTE` and bus faults |

A mark in front of a row says which address table to add: `*` 8.2.1, `**` 8.2.2, `†` 8.2.3, `‡` 8.2.4, `%` 8.2.5. For an instruction with a second word (`MULU.L`, `DIVS.L`, bit fields) the address table row is the one for `#<data>.W` with the operand's mode. Example from 8.2: `BFCLR $6000{0:8}` is printed as 5 (`#<data>.W,xxx.W`) plus 16. Table 8.2.4 has 4 for that row, and C-21 uses 4 plus 16 (section 7).

Multiply and divide times are maxima. (Official, note on page 8-11.) The dependence on the operands is not published; the engine uses the maximum.

## 4. The rule for overlap

The manual says that the tables only bound the time of a program. The rule below reproduces its cached examples exactly.

For each instruction, with its address rows added:

- `head`: the clocks at its start that can run while the previous instruction still writes. It is 0 when `CC` and `BC` are equal, `CC - BC` when the instruction makes data transfers, and all of `CC` when it makes none. (Derived. The best case never hides more than 3 clocks, because a write without waits lasts no longer; an instruction that does not need the bus has no such limit when the write is stretched.)
- `tail`: the clocks of its last write that remain when the sequencer is done with it. It is 0 for an instruction that does not end with a write.
- `wait`: the clocks its transfers take beyond 3 each.

One saved number, `pending`, holds what is left of the last write. For the next instruction:

```text
hidden  = min(head, pending)
time    = CC + wait - hidden
pending = pending - hidden            if it makes no transfers and head is not 0
        = tail + wait of its last write   if it ends with a write
        = 0                           otherwise
```

`NOP` has head 0, so it waits for the write, as 8.1.4 requires.

Check against table 8-1. `MOVE.L D4,(A1)+` has head 0 and tail 2, `ADD.L Dn,Dn` head 2, `MOVE.L (A1),-(A2)` head 1 and tail 1:

| Instruction | CC | Example 3: rule | Manual | Example 4 (one wait): rule | Manual |
|---|---|---|---|---|---|
| `MOVE.L D4,(A1)+` | 4 | 4 | 4 | 4 + 1 = 5, pending 3 | 5 |
| `ADD.L D4,D5` | 2 | 2 - 2 = 0, pending 0 | 0 | 0, pending 1 | 0 |
| `MOVE.L (A1),-(A2)` | 7 | 7 | 7 | 7 + 2 - 1 = 8, pending 2 | 8 |
| `ADD.L D5,D6` | 2 | 2 - 1 = 1 | 1 | 0 | 0 |
| Total | | 12 | 12 | 13 | 13 |

The two tails in this check were chosen to fit example 3. Example 4 then follows without a further choice, which is the evidence for the rule. [UM] has no tail column. For the other instructions that end with a write, C-21 uses tail 2 when the source is a register or an immediate and tail 1 when the instruction reads memory first; this extends the two known cases and is a guess (`U-4908`).

## 5. Without a cache hit

`WC` is not used: it is a bound for one instruction, not a cost. The time is `CC` by the rule of section 4, and each instruction fetch that misses is a transfer in the queue of the bus controller:

- The pipeline holds three words. A word leaves when the sequencer takes it; the fetch of the next long word is requested when the pipeline has room. (Official for the length; single source for the moment of the request, `newcpu.cpp:8647-8670`.)
- The sequencer waits only when the word it needs has not arrived, or when it needs a data transfer and a fetch occupies the bus.
- A taken branch, a jump, a return and an exception empty the pipeline. The refill reads the long word of the target and the next one. (Official: the two instruction accesses in the `WC` column of these rows.) The refill clocks come from the queue; none are added.

Examples 1 and 2 of 8.1.5 are the acceptance test for this part: the four instructions above, without the cache, take 16 clocks at both alignments, divided 6, 0, 9, 1 and 4, 3, 6, 3. The rule has not been run against them yet; C-21 must do it, and must report on `U-4908` if they do not fit.

## 6. Length of a transfer on this board

A transfer takes 3 clocks, and longer in steps of 1 clock until the board answers. (Official, 5.2.6 and 5.2.7.) An operand that crosses a long word, or that is wider than the port, takes one transfer per piece. (Official, 5.2.1 and 5.2.3.)

| Target | Port | Clocks per transfer | Source |
|---|---|---|---|
| Chip RAM | 32 bits | to the next colour clock boundary, then 4, then 4 for each denied colour clock, then 4 | single source, `custom.cpp:12952-13013`, `memory.cpp:2815-2819` |
| Custom registers | 16 bits | as Chip RAM | single source, `memory.cpp:2820-2822` |
| ROM | 16 bits | 3 | single source, `memory.cpp:2832-2838`; the word is "CD32 ROM is 16-bit" |
| CIA | 16 bits for the pair, 8 for each | synchronised with the `E` clock, `U-4964` | single source, `cia.cpp:2740-2793`; see `crates/top-cia8520` for the clocks |

So a Chip RAM transfer that is never denied takes 8 to 11 clocks, not 3. This project's DMA slot allocator ([`slot.rs`](../../../crates/top-aga/src/slot.rs)) and the processor's side of it ([`access.rs`](../../../crates/top-aga/src/access.rs)) follow from that: the processor's request is active from the second colour clock of the transfer, and the colour clock it is granted is the last one.

- The limit after which the Blitter yields (`PROCESSOR_PATIENCE` in the allocator, a name of this project) counts these denied colour clocks.
- A long word at an address that is a multiple of 4 is one transfer; at any other address it is two.
- A write that is the last transfer of an instruction stretches `pending`, not the instruction, so code that alternates one write and long register work loses little.
- A read-modify-write transfer (`TAS`, `CAS`, `CAS2`) keeps the processor's bus between its transfers. (Official, 5.3.3.) Whether Alice keeps slots free for it is not known; it asks for each slot like the others.

## 7. Entries that look like printing errors

Found in the copy read. C-21 uses the value in the last column.

| Place | Printed | Reason to doubt | Use |
|---|---|---|---|
| 8.2 example, `BFCLR $6000{0:8}` | 5 for `#<data>.W,xxx.W` | 8.2.4 prints 4 in `CC`; 8.2.2 prints 5, but `BFCLR` is marked `‡` | 4 |
| 8.2.6 worst, register or word immediate to `(An)` | `(0/1/0)` | the best and cache cases have one write | one write |
| 8.2.6 worst, word immediate to `(An)+` | 8 | 5 for a register source, and the same number in every other column | not used (`WC`) |
| 8.2.6 best, `([d16,B],I,d32)` to `([d32,B],I,d32)` | `(0/0/1)` | the row has three reads everywhere else | three reads |
| 8.2.6 cache, `(d16,An)` to `(d16,An,Xn)` | `(2/0/1)` | the other cells of the column have at most one read, and so do the best and worst cases of the same move | one read |
| 8.2.8 `CMP2` | one read | `CHK2` in 8.2.16 makes two for the same operand | two reads |

The transfer counts matter only for `wait`: the engine counts the transfers it makes.
