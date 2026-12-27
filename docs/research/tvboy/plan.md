<!-- SPDX-License-Identifier: MPL-2.0 -->
# Gakken Compact Vision TV Boy implementation plan

- **Date** 2026-12-27
- **Status** Proposal for an epic. Ticket keys below are local. No ADR,
  wire tags, unknown range or issues reserved.
- **Slug** `tvboy`. Proposed system key `gakken.tvboy`.
- **Input** [Hardware inventory](README.md). Section and Q numbers refer
  to that note. Its references give the confidence of the hardware claims.

## 1. Goal and scope

Boot and play the six Japanese retail cartridges with the MCU that each
one contains. Model the memory cycles, display fetches, physical controls
and one-bit output on one deterministic clock. Make a run reproducible
from its media identities and timestamped inputs, including a save taken
between the address and data phases of a transfer.

| Milestone | What ships | Exit test |
|---|---|---|
| M1 | `top-m6801`, `top-mc6847`, `top-tvboy`, retail image support and test sources | Both MCU profiles run an original diagnostic on the board. The tests distinguish the RAM limits and timers, scan the controls and draw in CG2 |
| M2 | `top-machine-tvboy`, saved state, session, runtime, desktop and differential tests | Launch a synthetic cartridge through the runtime. One run, split runs and restored runs give identical state, picture and audio on each profile |
| M3 | Debugger, reviewed catalogue, compatibility report and polish | Exercise every inventory row, report external coverage by hash and verify that inspecting a running board changes no result |

A later proposal can cover the MC6803 homebrew board. Other computers
using this VDG, PAL adaptations, unverified cartridge revisions, larger
memories and speculative banking are outside this epic. Keep the slot
boundary so that a later board can supply its own processor and memory.

## 2. Decisions

| ID | Proposed decision | Reason |
|---|---|---|
| D1 | Adopt the reference row in §6 through REF0. Keep differences from the data sheets visible in tests | MAME covers the released set. Its one MCU configuration misses the Hitachi variant. yaTVBOY differs on decode, reset and input |
| D2 | Put the CPU and its program on the cartridge. Select U4 or V0P at construction and freeze the choice | A replacement cartridge changes the CPU's internal map. No game-specific code, BIOS entry point or bank switch is needed |
| D3 | One `top-m6801` chip with a common instruction engine, part-specific registers and pin behaviour | Neither a base 6800 chip nor a second 6801 wrapper exists. Chip-to-chip dependencies are forbidden. Split out only pure library work if another consumer needs it |
| D4 | Give `top-mc6847` pin inputs and timed address requests. The family owns RAM arbitration, mode latch and INV wiring | A second VDG user can change address translation, colour routing or clock without inheriting the TV Boy |
| D5 | Propose the existing NTSC `A7800` grid, 22 ticks/dot, 176 ticks/E, 2,628,384 ticks/field, and exclusive cuts | The nominal clock ratio is integral at every display position. The chosen frequency differs slightly from the rounded emulator clock (§4) |
| D6 | Choose hardware facts once during launch. Validate an exact 4,096-byte program. Resolve the six known hashes before first retail launch. For unrecognised data require explicit family and board | Length alone cannot distinguish unrelated 4 KiB files or distinguish the two MCUs. Retain the winning evidence under ADR-0077 |
| D7 | Keep the MC6847 character mask separate from the cartridge and the absent boot BIOS. Require a validated user-supplied mask for complete retail operation, provide synthetic patterns for tests | Even a game that shows CG2 may enter text. The character mask and its identity belong to the VDG. Q4 covers the fitted mask |
| D8 | Give the host one integral stick with A and Start/B and a separate console Pause switch. Keep all seven contacts independently timeable | Two players alternate. The program must be able to read Pause while it runs |
| D9 | Emit native VDG colour and blanking codes and a mono signal integrated to 48 kHz. Keep display crop, TV conversion and output gain outside the chip | Border timing, colour transitions and sound edges remain observable even when the presentation changes |
| D10 | Exact only, one schedule for play, inspection and replay | No evidence calls for a fast path. Tag provisional behaviours and compare again when hardware results arrive |

## 3. Crate map

Dependencies follow [CONTRIBUTING.md](../../../CONTRIBUTING.md#registering-family-chip-library-and-os-crates).
All new hardware crates declare their layer. Use the existing workspace
globs and put any non-layer lint entries in the family fragment.

| Unit | Layer | Owns and may depend on |
|---|---|---|
| `top-m6801` | chip | Instruction continuation, external cycle description, on-chip peripherals and RAM. Foundation only |
| `top-mc6847` | chip | Fetch and pin timing, shift registers, glyph input, signal codes. Foundation only |
| `top-cart` | existing chip | Raw image validation, identification facts and board description. No MCU or VDG dependency |
| `top-tvboy` | family | Board and slot, wiring, memory, sound envelope, controls. Composes the above chips without kernel or host dependencies |
| `top-machine-tvboy` | machine | `top-core` composition, run loop, cuts, state and outputs with the family, `top-audio` and foundation crates |
| `top-systems` | facade | Re-export the assembly. Consumers use this facade, including imports under the `top-core` alias |
| `top-families`, `top-content`, `top-session`, `top-runtime`, `top-app` | data and host | Declaration, facts and media identity, session, family start, optional family-specific desktop presentation |
| `top-host-api`, debugger consumers | host | Family inspection and commands, using the existing shared debugger capabilities |

## 4. Foundations needed from the shared architecture

**No new scheduling primitive identified.** The new family still needs an
[accepted ADR](../../adr/README.md), permanent identifiers and the ordinary
assembly and host registrations. This research allocates none of them.

| Contract | Existing support and action | Ticket |
|---|---|---|
| Time and event order | Confirm the profile-local domain reuse with the guardian. Use checked deadlines and reject other domains and rates. If reuse is refused, request one new time-domain tag with the same periods | ARCH0, MACH1 |
| Output | ADR-0063 single-view progressive field, native layout, timed spans, existing mixer. Append a VDG source and its layout and wire tests. Preserve blanking separately from black | ARCH0, AV1 |
| State | ADR-0003, per-device instances and memory blocks as in §4. Assign machine and chunk tags, scope new layouts to the right locks | ARCH0, STATE1 |
| Media and launch | ADR-0064 to ADR-0066 and ADR-0077 supply declaration, controls, ordered media and fact precedence. Use one cartridge and one VDG firmware attachment. No writable medium evidenced | CART1, HOST1, DESK1 |
| Debugger | Register the family extension and route shared CPU, trace and search facilities through existing hooks | DBG1 |

### Cut and ordering contract to take to ARCH0

1. A run from A to B consumes events at A and strictly before B. At B,
   retain the pending event and any partial transaction. Validate the
   domain, direction and horizon before executing. A zero-length run
   consumes nothing.
2. At a shared tick apply host contact changes first. Advance sync and
   the IRQ pulse, latch a due display fetch, then complete a coincident
   CPU data transfer. Commit output pin changes for subsequent samples.
   Preserve the old value for a fetch exactly on a CPU store. This last
   tie is a **proposal** for Q7, with one ordering test on each side.
3. Keep timer edges, status side effects and interrupt sampling in the
   MCU. One E cycle has visible subphases. Port reads use the current
   resolved pins. A pending IRQ can expire during an instruction. The
   board must never invoke an interrupt handler directly.
4. Integrate the prior sound level up to a change, including decay steps.
   A new gate assertion restores full gain even on a decay deadline.
   Save the fractional sample phase and unfinished area. Rejoining at a
   field boundary must neither repeat nor discard a sample.

## 5. Work breakdown

One row per proposed issue. S is up to a day, M two to three days and L
about a week. Each chip or board ticket brings its own specifications in
the module header, source and line references, confidence tags, affected
unknowns and focused tests. Pure chip work can proceed independently
after REF0. The accepted ADR precedes permanent identities and assembly.

### M1. Chips and console board

| Ticket | Size | Depends on | Work and acceptance |
|---|---|---|---|
| REF0 | S | — | Review §6's reference row with the matching similarity manifest change. Preserve unrelated pins. Reserve a free `tvboy` range in `RANGES.md` and file Q1–Q9 as individual ledger entries with impact, evidence, experiment and working choice. Leave the generated index alone |
| ARCH0 | M | REF0 | Family ADR for D1–D10, grid, cuts, event ties, ROM identities, source and machine tags, instance paths and lock ownership. Obtain independent review and acceptance. Confirm no shared scheduler change |
| CPU1 | L | REF0 | Build the 6801 cycle engine from [U] Tables 8–14 and [H] Tables 12–13. Test every documented opcode and addressing mode, flags, stack order, bus direction and cycle totals with original vectors. Include wait, software interrupt and return |
| CPU2 | M | CPU1 | Implement mode-6 reset, internal decode, RAM control, multiplexed P3, P4 enables, DDRs, IRQ1 and NMI. Verify vectors, AS and E ordering, early NMI on U4, both RAM boundaries and disabled RAM |
| CPU3 | L | CPU2 | Timer and SCI variants. Test capture and compare priority, suppression after high-byte writes, flag clearing, counter wrap, pin takeover, wait wake-up and the U4-only registers. Assert V0P has no second capture or extra 64 bytes |
| VDG1 | M | REF0 | Model the NTSC base MC6847. Check 228 clocks per line, 262 lines, border extents, HS, FS, address release, fetch lead and transitions in and out of blanking. Identify the 227.5-clock discrepancy in the tests |
| VDG2 | M | VDG1 | Exercise §2's four wired graphics formats, two SG modes, text, INV and CSS with synthetic patterns. Check byte order, repeated lines, border colour and the first affected element after a pin change. Give external text an explicit pin/data interface |
| CART1 | S | REF0 | Raw program loader and board selection for both parts. Record the six verified media identities from §5 with their source pin. Test wrong lengths, ambiguous files and explicit synthetic boards. Resolve before constructing chips |
| BOARD1 | M | ARCH0, CPU2, VDG2, CART1 | Wire the cartridge, 6116, mode latch, display data, HS and timed FS interrupt. Test VRAM endpoints, unmapped space, swapped GM bit order, disabled output pins, simultaneous read/write and pulse expiry |
| IO1 | M | BOARD1, CPU3 | Connect both active-low rows, Pause, P15/P16 and decay. Verify neither, either and both rows, switch changes between reads, interaction with timer pins, retrigger, and uninterrupted decay across a field |
| TEST1 | M | IO1 | Generate the four diagnostics of §6 under `testroms/tvboy/`. Boot both MCU variants on the board. Record original source revision, program and synthetic-mask digests, expected events and first/last CG2 pixels. No external files required |

### M2. Machine, session and desktop

| Ticket | Size | Depends on | Work and acceptance |
|---|---|---|---|
| MACH1 | M | TEST1 | Assemble `top-machine-tvboy`, its resource table, reset and exclusive run loop. Re-export through `top-systems`. Test wrong domain, reverse run, zero-length run, horizon and splitting at each phase around AS, E, HS, FS and IRQ expiry |
| AV1 | M | MACH1 | Add the agreed source and canonical field, preserving the 256 × 192 image, border and blanking. Check all 456 × 262 dot slots, 372 × 243 default visible aperture and 48 kHz integration. Compare long runs to irregular pieces |
| STATE1 | M | AV1 | Implement §4's state layout, version 1 lock rows and standalone identity witnesses for both parts. Test resume mid-instruction, mid-fetch, mid-pulse, after a flag read and during decay. Reject wrong cartridge, mask, variant and corrupt phase atomically |
| HOST1 | M | STATE1 | Family data row, identity and media list, session and `FamilyRuntime`. Check timestamped controls, reset, deterministic replay, typed errors for missing or bad attachments and explicit launch of an unknown synthetic cartridge |
| DESK1 | S | HOST1 | Open through the shared library and launch path with controls, firmware guidance and defaults. Test start at the runtime boundary. Verify no second controller, distinct Pause, no battery file and no profile selector |
| ORACLE1 | M | AV1 | Pin the comparison setup of §6, run original diagnostics headlessly with the device mask where available, and publish counts, digests and first differences only. Separate untestable V0P features from failures. Keep all external material off CI |
| TEST2 | M | STATE1, DESK1, ORACLE1 | Exercise launch through input, picture, audio, state and replay on both profiles. Require equal state and output digests through arbitrary splits. A missing external comparison is a named skip with follow-up, never evidence of agreement |

### M3. Debugger, catalogue and polish

| Ticket | Size | Depends on | Work and acceptance |
|---|---|---|---|
| DBG1 | M | TEST2 | Family debugger extension, disassembly, stepping and bus trace. Inspect timer and SCI status without clearing flags. Check peeking and tracing against an unobserved run |
| DBG2 | M | DBG1 | VDG beam, pins, byte source, VRAM and decoded picture, row selects and returns, IRQ pulse and sound gate/level views. Stop on a `2000` write and a VRAM transfer. Resume with identical audio and video |
| CAT1 | S | TEST2 | Publish the six reviewed catalogue records, serials, spelling aliases and MCU evidence using CART1's one inventory. Check collisions, unknown raw images, override precedence and identical identity for a renamed file |
| COMPAT1 | M | CAT1, DBG2 | Run the six external hashes wherever available. Report boot, input, play, picture, sound, reset and resume per hash and revision. Include both masks, record missing coverage explicitly and file every unexplained difference |
| FIN1 | S | COMPAT1 | Close the epic with measured Exact throughput on the synthetic diagnostic, links to results, current Q-to-ledger mapping, known limitations and remaining lab tasks. Claim full library coverage only with six recorded passes |

## 6. Execution profiles

Declare only Exact under [ADR-0076](../../adr/0076-execution-profiles-and-downgrade.md).
Keep the same device schedule with observation enabled or disabled. A
reference-derived answer to an unsettled hardware question carries its
confidence tag. A later change affecting continuation raises the behaviour
epoch. A performance shortcut would require a separate
[fast path review](../../process/FAST-PATHS.md).

## 7. Debugger and desktop

Use `crates/top-host-api/src/debug/family/tvboy.rs` for family methods and
commands. No TV Boy methods on `Probe` or `WorkspaceCommand`. Distinguish
debug inspection from guest bus cycles. In particular, reading the timer
status for display must not arm a flag clear. Present the cartridge CPU
variant, PC, D, X, SP, flags, mode, DDRs, timer channels, serial status,
beam and most recent fetch together at a cut.

Use the collected files `crates/top-families/src/family/tvboy.rs` and
`crates/top-runtime/src/family/tvboy.rs`. Add
`apps/top-app/src/family/tvboy.rs` only for family-specific presentation.
Use `FamilyRuntime::prepare` and the standard family launch. Put any
family strings in `locales/<lang>/tvboy.ftl` and sync and lint them under
ADR-0023 when implementing. Bind a D-pad, A, Start/B and console Pause.
Display Start/B as one physical action even if several host bindings
drive it.

## 8. Risks and evidence of completion

| Risk | Earliest test that can expose it |
|---|---|
| One U4 for every game makes a misleading green comparison | CPU2 and CPU3 distinguish the lower RAM boundary and second capture before using any retail image |
| A frame-at-once renderer hides the result of a store just before fetch | BOARD1 and MACH1 step a store across the latch edge, then STATE1 restores there |
| A timing loop reads the wrong HS level or sees an IRQ that has ended | VDG1 counts the low interval, IO1 and TEST1 scan the inputs across sync, ORACLE1 compares elapsed E cycles |
| Volume resets on every write or loses fractional samples | IO1 holds the gate low across multiple waveform changes. AV1 compares retriggered tails at every split |
| A missing character mask or external cartridge looks like a pass | HOST1 reports the missing attachment. COMPAT1 distinguishes untested, divergent and passed by hash |

Use [the merge gate](../../process/MERGE-GATE.md) for each future pull
request. The repeatable tests need only project-authored material. Keep
private media, reference outputs and captures outside the repository.
Hardware answers update the device headers, tests and individual ledger
files together.
