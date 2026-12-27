<!-- SPDX-License-Identifier: MPL-2.0 -->
# Tomy Pyūta Jr. implementation plan

- **Date** 2026-12-27
- **Status** Proposal for an epic. Ticket keys below are local to this plan.
- **Input** [Hardware research](README.md), especially §§3–6 for behaviour, §7 for reuse, §8 for pins and §9 for the open questions. Their citations and confidence levels apply here.
- **Target** Family `pyuta`, system `tomy.pyuta_jr`, Japan, NTSC. Three new crates. No implementation or performance result is claimed.

## 1. Goal and scope

Boot the stock Jr. system ROM with the slot empty, draw and edit a sprite
with the console keys, then cold-start each retail cartridge geometry and
play with either controller. Stop on any tick, inspect the bus without
changing it, save, resume and reproduce the picture, sound and input trace.

The first milestone proves the shared CPU without Tomy dependencies.
The second proves the board with direct bus requests. The third joins
them on the kernel and delivers a playable system. The computers, Data
Recorder Interface, special RAM and banked boards have separate follow-up
criteria. No computer profile is needed to finish this epic.

## 2. Decisions for the family ADR

| Key | Proposal | Reason and test |
|---|---|---|
| D1 | One family with an explicit Jr. profile. | Its system image, cartridge select and panel are distinct. A Tutor image in the Jr. socket must fail before reset. |
| D2 | Use the reference split in [§8](README.md#8-proposed-reference-rows). | MAME's Jr. has no active controller rows. Check both players against ePyuTa and MiSTer. Record all disputed expectations by source. |
| D3 | Use `DomainId::Md` at 161,079,525 Hz. | Integer periods of 15, 30, 45 and 60 ticks cover the crystal, dot, sound input and CPU. Require 2,688,120 ticks per field. |
| D4 | Model a resumable CPU and one board bus. | Expose each external byte, bit and READY sample. Internal RAM, prefetch and the timer belong to the CPU. Test a cut between the bytes of a word. |
| D5 | Reuse the TI discrete chips and make the VDP port timing reference explicit. | Select 9918A and SN76489A. The current VDP timestamps a Z80 access 18 quarter dots after T2 begins. AV1 must separate that convention from the 9995 bus. Keep interrupt routing, READY synchronization and PCM in the assembly. |
| D6 | Start with ROM boards of 8, 16 and 32 KiB and an empty slot. | Select by reviewed board evidence and unambiguous length. Preserve the digest of the original file across address mirroring. No per-title behaviour. |
| D7 | One execution profile, Exact. | Benchmark the complete machine before proposing a second profile under [ADR-0076](../../adr/0076-execution-profiles-and-downgrade.md) and [FAST-PATHS.md](../../process/FAST-PATHS.md). |

## 3. Crate map

| Layer | Owner | Boundary |
|---|---|---|
| Chip | `top-tms9995` | Processor, on-chip storage, timer, CRU, pin protocol and state. Foundation dependencies only. Future hosts supply clocks and external responses. |
| Family | `top-pyuta` | Profile, firmware validation, address and direction decode, cartridge boards, panel and controller contacts. Kernel-free. |
| Machine | `top-machine-pyuta` | Composes the above with `top-vdp`, `top-psg`, `top-audio`, foundation crates and `top-core`. Owns scheduling, transactions, output and identity. |
| Facade and host | `top-systems`, `top-session`, `top-host-api`, `top-families`, `top-content`, `top-runtime`, `top-app` | Re-export the assembly. Consumers use the facade. Keep paths, catalogue lookup, settings, bindings and translated text outside the hardware. |

Use [CONTRIBUTING.md](../../../CONTRIBUTING.md) for layer declarations,
the family file convention and debugger extensions. The precedent is
[ADR-0045](../../adr/0045-colecovision-family.md) §§1–4. There is no
`top-coleco` or Sega family dependency. Each device ticket includes its
`//!` hardware spec, numbered quirks, unknowns, source locations and confidence.
Keep the implementation and new tests in the project's own structure.

## 4. Work breakdown

One row is one proposed issue. **S** is a narrow change, **M** a component
with focused tests, **L** a state machine or integration with several
independent test groups. A dependency names the output needed to start.

### Prerequisite

| Key | Size | Needs | Deliverable and acceptance |
|---|---|---|---|
| R0 | M | — | Obtain an accepted [family ADR](../../adr/README.md) for scope, grid, layers, shared TI port timing, profile, state identity and event order. Review the proposed reference rows, check current allocations, reserve a [range](../../unknowns/RANGES.md) and file Q1–Q10 individually with owners and measurement plans. Update the policy and ledger only in that follow-up. Leave the generated index alone. |

This survey uses the requested console directory `docs/research/pyuta-jr/`.
When R0 adopts the family slug, move the dossier to `docs/research/pyuta/`
and update incoming links in that follow-up, before family registration.
Use `pyuta` for the file stem, family key, schema, locale and research
directory under [ADR-0064 §2.4](../../adr/0064-family-declaration.md#24-names-that-follow-from-key).
The permanent system key is separate.

### M1 — TMS9995 and instruction vectors

| Key | Size | Needs | Deliverable and acceptance |
|---|---|---|---|
| CPU1 | M | R0 | Create the chip, typed pin requests and a synthetic bus. Trace reset WP/PC and context writes, aligned and odd-directed words, external high byte first, internal single-cycle accesses and HOLD exclusion. Check every boundary from §3, including `$F0FB/$F0FC` and `$FFF9/$FFFA/$FFFC`. |
| VEC1 | M | CPU1 | Define project-authored vectors with initial WP/PC/ST, sparse words, line changes, expected transfers, cycle counts, changed memory and end state. Derive answers independently from TI tables 7–11. Cover the three addition placements in §3 with zero and one wait per byte. Make the harness report the first divergent tick. |
| CPU2 | L | VEC1 | Implement addressing, byte lanes, status, arithmetic, logic, comparisons, shifts, branches, immediate and single-operand operations. Check every mode, byte/word auto-increment, indexed wrap, carry, signed overflow and odd parity. Verify a workspace in external RAM as well as on chip. |
| CPU3 | L | CPU2 | Complete instruction coverage including signed multiply/divide, LST, LWP, BLWP, RTWP, X, XOP, IDLE, external instructions and MID encodings. Exercise divide overflow, nested workspace changes, prefetch across a branch and writing over the next instruction. Audit the opcode partition against TI §4.5. |
| CPU4 | M | VEC1 | Implement serial CRU and internal flags. Check negative displacements, address wrap, transfer counts 1/8/9/16, bit order and internal READY immunity. Test timer reload and zero stop, both byte lanes, INT4 event mode and a wait coincident with timer expiry. |
| CPU5 | L | CPU3, CPU4 | Close interrupt priority, inhibit windows, reset/hold/idle, dynamic READY and automatic waits. Exercise masked pulses, simultaneous MID/NMI, every vector and return mask, and the overflow caveat. Add the CPU state layout to `schemas/shared.lock`. Resume on each clock of representative instructions and waits. |

**Exit.** A chip-only synthetic program switches workspace, services a
decrementer interrupt, shifts a CRU field and returns. Its ordered transfers
and final state agree across uninterrupted, stepped and restored runs.
TI expectations and MAME comparison results remain separate. A discrepancy
gets a minimal reproducible vector and an evidence decision.

### M2 — Board, shared chips and cartridge boards

| Key | Size | Needs | Deliverable and acceptance |
|---|---|---|---|
| B1 | M | R0 | Add `top-pyuta` profile, clock constants, required 16 KiB socket, memory and CRU decode. Exhaust the 64 KiB address space in both directions. Check empty slot, holes, adjacent odd bytes and exclusions for CPU storage. Validate time conversions over many fields. |
| CART1 | M | B1 | Implement three ROM geometries. Use synthetic address patterns to check every seam and mirror in §6, unchanged reset vectors, read-only behaviour and fixed Jr. selection across `$E108/$E10C`. Reject truncated, unexpected and ambiguous media explicitly. |
| INPUT1 | M | B1 | Model one paired plug with independent players and a fixed 12-key panel. Check every one of the 24 closures, release, simultaneous players, both fires and diagonals. Reproduce the `$C4/$18` example from §5. Confirm that controller moves do not press panel keys. |
| AV1 | L | B1, CPU1 | Start the bus half of `top-machine-pyuta`. Parameterise the shared VDP's select, sample and release timing for `$E000/$E002` as in §7. Preserve the existing Z80 defaults and regression traces. Exercise a synthetic eight-quarter-dot byte cycle and stretched cycles. Check control pairs, prefetch, wrap, sprite flags, short access spacing and status reads across frame start. Label position assumptions Q10. Test VDP INT separately from CPU routing. |
| AV2 | M | AV1 | Drive the discrete PSG at `$E200` with synthetic bus clocks. Check one write per strobe, divider phase, noise, consecutive writes, the proposed READY waveform and continued video progress. Compare integrated PCM against the same timed writes to the shared chip. |
| B2 | M | CPU5, CART1, INPUT1, AV2 | Connect CPU requests to board responses. Execute synthetic firmware with and without a cartridge, sample four rows, fill VRAM, acknowledge a frame and sound a tone. Verify dynamic READY at the CPU pins and timer progress through a PSG stall. Compare first fetches, strobe order and lengths against the earlier unit vectors. |

**Exit.** Run each geometry from reset without a host UI. Log the first
difference against the selected references on an authored program. Record
the exact pins, model, input ticks and hashes used. A reference that needs
external firmware belongs in the optional media lane. CI needs no such file.

### M3 — Machine, session and desktop

| Key | Size | Needs | Deliverable and acceptance |
|---|---|---|---|
| MACH1 | L | B2 | Implement the [§7](README.md#7-what-topemu-already-has) state layout and timed input queue with the assembly. Register resources, identity and Exact execution through `top-systems`. Create `schemas/pyuta.lock` and `crates/top-systems/tests/standalone_ids/pyuta.rs`. Stop before events at the cut. Compare long runs, single clocks and irregular partitions through video and READY edges. |
| STATE1 | M | MACH1 | Verify the locked layouts and standalone identities with every board and the empty slot. Round-trip a partial command, pending VRAM transfer, mid-CRU, timer expiry, partial PCM area, queued button release and stalled PSG write. Reject mismatched media or impossible deadlines before mutation. |
| CAT1 | M | STATE1 | Declare `pyuta` in `crates/top-families/src/family/pyuta.rs` together with the locale files and family snapshots below. Resolve reviewed cartridge facts and media roles through the content layer. Distinguish sets, regions and clones. Keep unknown generic binary files ambiguous until the family is selected. Test supported sizes, duplicates, explicit overrides and empty media. |
| SESSION1 | M | CAT1 | Add `top-session` support, canonical fields, 48 kHz mono on both outputs, reset, deterministic input queue and movie replay. Use declared `Device` inputs for the handsets and `Keys` for the panel. Validate paths and simultaneous transitions. Compare state, field and sample hashes after restore. |
| FW1 | M | CAT1 | Register the required Jr. image from §6 in the current `top-content` firmware `Slot` enum, inventory, key, size and digest lookup, plus both sets of firmware snapshots. Test missing, short, computer-sized, unknown and matching images with synthetic data or metadata. Reject unlisted identities. Keep filenames out of identity and diagnostics structured. |
| RUN1 | M | SESSION1, FW1 | Implement `FamilyRuntime::starts`, `prepare` and `RuntimeSession` in `crates/top-runtime/src/family/pyuta.rs`. Exercise empty and populated starts, bad selections and `FirmwareFault::Missing` in runtime tests. Verify `top-run --family pyuta` and firmware discovery. |
| DESK1 | M | RUN1 | Launch via `Launch::Family`. Present firmware selection, independent bindings for both players and a 12-key panel matching the legends in §5. Verify key release on loss of focus and separate cursor and disc inputs. Add `apps/top-app/src/family/pyuta.rs` only for family-specific surfaces. Localise family text in `locales/<lang>/pyuta.ftl` and sync and lint it. |
| DBG1 | M | SESSION1 | Register `crates/top-host-api/src/debug/family/pyuta.rs` and the session extension. Show WP, PC, ST, workspace words, prefetch, flags, timer, memory versus CRU, pin levels, panel, cartridge windows, VDP and PSG. Test watchpoints on either byte and side-effect-free status and timer inspection. Keep family commands off the common probe and workspace enums. |
| QA1 | M | RUN1, DBG1, DESK1 | Add headless synthetic boot, input movie, output, restore and debugger regressions. Run the optional hash-only catalogue probes from §6 with `compat-sweep`. Record coverage and skips separately. Add a reproducible synthetic `top-bench` case and publish the Exact speed and workload. |

**CAT1 is one registration change.** Include `locales/<lang>/pyuta.ftl` in
every locale, run the translation lock and lint, and add both
`crates/top-runtime/tests/families/pyuta.txt` and
`apps/top-app/tests/families/pyuta.txt`. Include a synthetic `sample` row
recognised by the declared family evidence, for example a dedicated
`.pyuta` extension with a supported size. Verify the healthy cartridge
settings page. Keep existing families' rows stable. Refresh the new rows
as firmware, runtime options and desktop support land. At the surveyed
revision these files cover the relevant checks and registry.

- `crates/top-families/src/tests.rs:108–132`
- `crates/top-runtime/tests/family_tables.rs:125–171`
- `apps/top-app/src/desktop/family_tables_tests.rs:125–186`
- `apps/top-app/src/desktop/settings_ui_tests.rs:501–560`
- `crates/top-content/src/firmware.rs:354–378,469,520,577,731`

**Exit.** A synthetic program exercises the same launch, session, controls
and restore routes as a retail cartridge. On an authorised media host, boot
the empty machine and exercise the real editor, both players and each board
size. Report the first failing step per hash, including whether execution,
legibility or input failed. Until measured, retail compatibility remains
unverified even with a green synthetic suite.

## 5. Foundations and risks

No shared kernel change is presently required. The machine must implement
`Stateful` when it first joins `Composition`
(`crates/top-core/src/exec.rs:277–279`), so MACH1 owns the initial layouts.
MACH1 must demonstrate the bus contract
with two checks on the public transaction API. First, hold a write across
a cut after its one side effect and before retirement. Second, suspend a
multi-bit CRU access between bits while the timer and video continue. If
either fails, isolate the missing operation in a focused proposal before
changing a shared contract. See the [source survey](README.md#7-what-topemu-already-has).

For the provisional PSG delay, compute the release sample from the divider
phase at grant. Supply a closed transaction with grant before effect and
effect at or before end. A valid open wait has neither an effect nor an
end. If release is only known later, record the strobe separately on the
board and retain its applied flag across cuts. Close the transaction before
calling `apply_effect` and never send the byte twice. Exercise both sides
of the effect and the last READY sample. See
`crates/top-bus/src/record.rs:100–134,182–198,255–274,280–298`.

Proposed tie order for the ADR, subject to Q1–Q3. Advance the VDP and
sound clocks through the strobe tick, apply due host transitions in recorded
order, commit the decoded effect once, then settle line changes for the
next eligible CPU sample. Store any earlier sampled level separately.
Compare cuts one tick before, on and after a coincidence. Hardware evidence
can refine that order without a game-specific exception.

| Risk | Owner | Evidence that changes the decision |
|---|---|---|
| Q1, Q6. Reset timing or CPU revision changes instruction traces. | CPU5 | Measured fetch widths, vector order and count readback on an identified part. |
| Q2, Q3, Q9, Q10. VDP route or access phase, PSG wait or analogue levels differ. | AV1, AV2 | Pin trace with clocks and strobes, then a separate output measurement. |
| Q4, Q7. A program boots but the player cannot start. | INPUT1, QA1 | Raw switch samples and a repeatable prompt sequence on matching firmware. |
| Q5, Q8. A cartridge aliases differently or needs additional hardware. | CART1 | Address and chip-select capture by board revision. Add an explicit board only with its own tests. |

## 6. Host contracts and follow-ups

Use [ADR-0064](../../adr/0064-family-declaration.md) for family declaration,
[ADR-0065](../../adr/0065-controls-pointers-and-vibration.md) and
[ADR-0067](../../adr/0067-keypads-and-keyboards.md) for guest controls,
[ADR-0066](../../adr/0066-content-identity-and-media-list.md) and
[ADR-0077](../../adr/0077-content-facts.md) for the catalogue. At the survey
revision, `crates/top-host-api/src/lib.rs:381–406` supplies both input
events, `crates/top-host-api/src/debug/family.rs:2–20` describes registration
and `crates/top-runtime/src/family/odyssey2.rs:176–246,388–399` illustrates
runtime start and firmware handling.

A future Pyūta, Mk II or Tutor ticket must establish its own ROM identity,
keyboard and CRU decode, cassette routing and cartridge select. A TP 2501
ticket needs the interface pinout and load/save evidence. Third-party boards
need the specific RAM and bank decoder. Geneve and MP9537 work starts with
separate processor configurations and vectors. None of those candidates
expands the first console's advertised features.
