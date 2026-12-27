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
| M3 | Debugger, published names, compatibility report and polish | Exercise every inventory row, report external coverage by hash and verify that inspecting a running board changes no result |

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
| D5 | Propose `DomainId::Pcfx` at 26,460,000,000 ticks/s, with TV Boy periods and exclusive cuts | Each dot, E cycle, 15 µs pulse, decay step and 48 kHz sample takes an integral number of ticks (§4) |
| D6 | Validate an exact 4,096-byte program. Compile the six SHA-1 and MCU pairs in CART1. Resolve the fitted part once in HOST1 before launch. Require explicit family and board if evidence is missing | Length alone cannot distinguish unrelated files or the two MCUs. Retain the winning evidence for diagnostics under ADR-0077 |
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
| `top-cart` | existing chip | Raw image validation, one compiled board inventory, detection and release queries. No file access, host, MCU or VDG dependency |
| `top-tvboy` | family | Board and slot, wiring, memory, sound envelope, controls. Composes the above chips without kernel or host dependencies |
| `top-machine-tvboy` | machine | `top-core` composition, run loop, cuts, state and outputs with the family, `top-audio` and foundation crates |
| `top-systems` | facade | Re-export the assembly. Consumers use this facade, including imports under the `top-core` alias |
| `top-families` | data | System and family declarations, including filename claims |
| `top-content`, `top-session`, `top-runtime`, `top-app` | host | Hardware facts and media identity, firmware validation, session, family start and desktop presentation |
| `top-host-api`, debugger consumers | host | Family inspection and commands, using the existing shared debugger capabilities |

## 4. Foundations needed from the shared architecture

**No new scheduling primitive identified.** The new family still needs an
[accepted ADR](../../adr/README.md), permanent identifiers and the ordinary
assembly and host registrations. This research allocates none of them.

| Contract | Existing support and action | Ticket |
|---|---|---|
| Time and event order | Confirm domain reuse with the guardian as in ADR-0046 §2. Use checked deadlines and reject other domains and rates. Keep the CPU and line periods local. If reuse is refused, request one new time-domain tag with the same periods | ARCH0, MACH1 |
| Output | ADR-0063 single-view progressive field, native layout, timed spans, existing mixer. Append a VDG source and its layout and wire tests. Preserve blanking separately from black | ARCH0, AV1 |
| State | ADR-0003, per-device instances and memory blocks as in §4. Assign machine and chunk tags, scope new layouts to the right locks | ARCH0, STATE1 |
| Media | ADR-0066 K4. One raw cartridge for content identity. State binds cartridge then VDG firmware. No writable medium evidenced | CART1, STATE1, HOST1 |
| Launch | Add detection and release queries, extend ADR-0077 tables, register a VDG firmware slot and wire the session and ADR-0065 controls. See the contract below | HOST1, DESK1 |
| Names | ADR-0066 §2.14 and ADR-0077 decision 7. Publish presentation data separately | CAT1 |
| Debugger | Register the family extension, label timestamps and route shared CPU, trace and search facilities through existing hooks | DBG1 |

### Cut and ordering contract to take to ARCH0

1. A run from A to B consumes events at A and strictly before B. At B,
   retain the pending event and any partial transaction. Validate the
   domain, direction and horizon before executing. Accept any live tick
   without snapping to a dot or bus phase. Advance to events and cuts.
   A zero-length run consumes nothing.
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
   Save the elapsed ticks and unfinished area of the 551,250-tick sample.
   Rejoining at a field boundary must neither repeat nor discard a sample.

### Launch contract for HOST1

The [workspace inventory](README.md#4-what-topemu-already-has) and
references [T][A] give the starting point for these shared changes.
Complete them before desktop launch.

1. Register the `tvboy` family and `gakken.tvboy` system. Give `Claims`
   the optional new `.ctvboy` extension, `Name::Yields` and database
   participation. Feed a complete 4,096-byte CART1 match to scan and
   Open as a database declaration. Preserve conflicts under ADR-0064
   §5.2. Wire `top-cart::releases` (`has_catalogue` and `listed`) to the
   same six rows. Test generic names, a competing mark or declaration,
   short prefixes, unrelated 4 KiB images and renaming. An extension
   cannot supply the MCU. Preserve the existing Atari 2600 mapper
   suffixes `.tvboy` and `.tvb`.
2. Extend the strict `top-content::facts` reader, index and projection
   with `[[tvboy]]` for reviewed and user files. Require a 20-byte SHA-1
   in hex, source, confidence and only `mcu` (`u4` or `v0p`) as a fact.
   Test rejection of duplicates, missing evidence, unknown fields and
   malformed rows. Test explicit selection over user row over compiled
   inventory over reviewed row, including removing an override. There is
   no header evidence or default MCU. Resolve before opening saves.
3. Use one `cartridge` medium, scheme 1, raw SHA-256, size 4,096 and
   the bare digest key. Keep firmware outside `ContentId`. Bind the MCU
   in the movie boot record and verify both immutable attachments and
   the fitted MCU against state and replay. Verify a rename preserves
   identity and changing the MCU or mask prevents incompatible replay.
4. Add a required 280-byte, hash-verified VDG slot for §5's mask.
   At [T], `FamilyDecl` has no firmware field. Extend the closed
   `top-content::firmware::Slot`, enumeration, keys, discovery, validation
   and exhaustive matches including `apps/top-app/src/bios.rs` together,
   following `Odyssey2Characters`. If ADR-0064 step 4 lands first, use
   `Slot::Own` and `FamilyDecl::firmware`. Test missing and wrong images
   as distinct typed faults. Inject the synthetic mask and its expected
   digest only in the test fixture. Keep retail validation strict.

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
| CART1 | S | ARCH0 | Raw program loader and compiled (length, SHA-1) to MCU inventory with §5's source pin. Test both parts, all six lookups by digest, unknown hashes and wrong lengths. Accept an explicit part for synthetic programs |
| BOARD1 | M | CPU2, VDG2, CART1 | Wire the cartridge, 6116, mode latch, display data, HS and timed FS interrupt. Test VRAM endpoints, unmapped space, swapped GM bit order, disabled output pins, simultaneous read/write and pulse expiry |
| IO1 | M | BOARD1, CPU3 | Connect both active-low rows, Pause, P15/P16 and decay. Verify neither, either and both rows, switch changes between reads, interaction with timer pins, retrigger, and uninterrupted decay across a field |
| TEST1 | M | IO1 | Generate the four diagnostics of §6 under `testroms/tvboy/`. Boot both MCU variants on the board. Record original source revision, program and synthetic-mask digests, expected events and first/last CG2 pixels. No external files required |

### M2. Machine, session and desktop

| Ticket | Size | Depends on | Work and acceptance |
|---|---|---|---|
| MACH1 | M | TEST1 | Assemble `top-machine-tvboy`, its resource table, reset and exclusive run loop. Re-export through `top-systems`. Test wrong domain, reverse run, zero-length run, horizon and splitting at each phase around AS, E, HS, FS and IRQ expiry |
| AV1 | M | MACH1 | Add the agreed source and canonical field, preserving the 256 × 192 image, border and blanking. Check all 456 × 262 dot slots, 372 × 243 default visible aperture and 48 kHz integration. Compare long runs to irregular pieces |
| STATE1 | M | AV1 | Implement §4's state layout, version 1 lock rows and standalone identity witnesses for both parts. Test resume mid-instruction, mid-fetch, mid-pulse, after a flag read and during decay. Reject wrong cartridge, mask, variant and corrupt phase atomically |
| HOST1 | L | STATE1 | Implement all four items of the launch contract above, session and `FamilyRuntime`. Test the hardware decision and overrides, firmware, timestamped controls, reset, deterministic replay and explicit launch of an unknown synthetic cartridge |
| DESK1 | S | HOST1 | Open through the shared library and launch path. Verify firmware status, guidance and the explicit board choice. Test start at the runtime boundary. Verify no second controller, distinct Pause, no battery file and no execution profile selector |
| ORACLE1 | M | AV1 | Pin the comparison setup of §6, run original diagnostics headlessly with the device mask where available, and publish counts, digests and first differences only. Separate untestable V0P features from failures. Keep all external material off CI |
| TEST2 | M | DESK1, ORACLE1 | Exercise launch through input, picture, audio, state and replay on both profiles. Require equal state and output digests through arbitrary splits. A missing external comparison is a named skip with follow-up, never evidence of agreement |

### M3. Debugger, catalogue and polish

| Ticket | Size | Depends on | Work and acceptance |
|---|---|---|---|
| DBG1 | M | TEST2 | Register the family extension and timestamp labels per §7. Add disassembly, stepping and bus trace. Inspect timer and SCI status without clearing flags. Check peeking and tracing against an unobserved run |
| DBG2 | M | DBG1 | VDG beam, pins, byte source, VRAM and decoded picture, row selects and returns, IRQ pulse and sound gate/level views. Stop on a `2000` write and a VRAM transfer. Resume with identical audio and video |
| CAT1 | S | TEST2 | Publish sourced display names, serials and spelling aliases for the six digests in the games database. Verify a name change affects only presentation |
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
commands. Add the sorted module declaration and `with_families!` row
in `crates/top-host-api/src/debug/family.rs`. In
`crates/top-ui/src/debugger/console.rs` use a neutral tick label for the
shared domain to avoid the current MD fallback [T].
No TV Boy methods on `Probe` or `WorkspaceCommand`. Distinguish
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
