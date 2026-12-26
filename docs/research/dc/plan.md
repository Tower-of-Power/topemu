<!-- SPDX-License-Identifier: MPL-2.0 -->
# Sega Dreamcast: plan

Status: epic #2829, with one issue per ticket of the first milestone that
needs no kernel change. The skeleton crates of phase 3 are merged; phase 4
brings them into the workspace one by one. It follows
[the research page](README.md).

## Goal and scope

A Sega Dreamcast family for TopEmu: the three console regions, GD-ROM and
MIL-CD discs, the boot ROM and flash ROM, the Maple devices games need, the
three video cable types, an Exact profile that is the reference and a Play
profile that reaches full speed on a desktop. With the Nintendo 64 this is one
of the two planned systems where Play needs a recompiler; the exact
interpreter is written first and stays the reference.

Out of scope at first, each a later ticket group: the modem and the network
adapters, the standalone Visual Memory computer and its screen, the
microphone, camera and racing wheel, the console-to-console serial cable.
Out of scope for good under the owner's consoles-only rule: the arcade boards
built from the same chips (the chip crates do not prevent them) and the
development units.

## Decisions

| # | Decision | Alternative rejected, and why |
|---|---|---|
| D1 | The contract reference is Flycast, including its exact software renderer for pictures (corrected 2026-12-24: Flycast's current tree has no software renderer, so the reference for pictures is `refsw-offline`, read only; where it contradicts the Sega document the document wins, and [U-5223](../../unknowns/U-5223-dc-isp-tsp-internal-precision.md) says where); MAME's console driver is the second opinion for the drive and the AICA; WashingtonDC is the divergence arbiter where it runs the title. To be read in later sessions; whoever reads them may also implement. | redream or Demul: closed. MAME as the contract: incomplete and far from real time, so behaviour of whole titles cannot be compared. |
| D2 | The SH-4 is a new chip crate, `top-sh7750`, named after the manual's part group as `top-sh7604` is. It carries its own decode table and semantics written from the SH-4 manual. Sharing the integer subset with `top-sh7604` is a later ticket (SH4-26) that lands only if it changes neither the behaviour nor the speed of the SH-2. | A generic `top-superh` that both processors instantiate now: it would rewrite a crate that is under active speed work for the 32X, for about 140 small functions of saving. Extending `top-sh7604`: the pipeline, exceptions, FPU, MMU and on-chip modules are all different. |
| D3 | Exact executes one instruction at a time with the manual's issue-rate and latency figures summed into a cycle count per instruction (no pipeline simulation, no cache model at first). The cache is modelled only where programs can see it: the store queues, the operand-cache RAM mode, MOVCA.L and the cache-block instructions as functional operations. | A pipeline- and cache-exact SH-4: no public test shows a title needs it; it would cost the reference its usability. Left open by unknown U-5204. |
| D4 | The MMU is complete in Exact from the first cut: UTLB, ITLB, ASID, the four page sizes, the miss, protection and initial-write exceptions, LDTLB, and the store-queue translation. | Adding it when a title needs it: Windows CE titles and several others need it, and the fast engines must be designed around translation from the start. |
| D5 | Time: one domain for processor, picture and sound, at 402,192,000,000 ticks per second ([ADR-0060](../../adr/0060-dreamcast-family.md) §2). All three clocks fall on whole ticks: 199.5 MHz for the processor (inferred, U-5280), 27 MHz and 33.8688 MHz. | Three domains related by rationals, the first form of this decision: it assumed that a common rate does not fit a session in 64 bits. It does, with 530 days. |
| D6 | Holly is two chip crates over a format-only one. `top-pvr2-format` holds the parameter, region, object list and texture formats, with no behaviour. `top-holly` holds what the SH-4 sees: registers, the tile accelerator, the sync generator, the system bus. `top-pvr2` holds the renderer. The renderer's input is a frozen snapshot, so it can run on another thread and a GPU renderer can take the same input. | One crate: the GPU renderer and the comparison tool would depend on the bus-facing half. Formats in either crate: neither may depend on the other. The format crate is a `library` in the architecture lint: pure code below the chips, which chips may name. |
| D7 | The exact renderer is software, written from the specification, tile by tile; its pixels are part of the deterministic state (they are read back by programs: render to texture, frame-buffer reads). Worker threads compute the same pixels early behind a join the core controls. | GPU first: per-pixel translucent sorting, modifier volumes and the frame-buffer formats cannot be matched bit for bit by a GPU pipeline; it comes later and must match (owner decision). |
| D8 | The GPU renderer is an option of Play, starts on Metal, and is exact: its pixels must equal those of `top-pvr2`, checked by picture comparison on a corpus of captured frames (owner decision). A feature that does not match is not accepted. An exception needs an entry in `docs/process/HACKS.md`; a note in this plan does not permit one. | An approximate GPU renderer with a documented difference: there would be two pictures and no rule to choose between them. |
| D9 | The tile accelerator is modelled at parameter level: each 32-byte write is consumed when it arrives, the object lists and the parameter buffer are built in texture memory in the documented format (programs and the renderer read them), and the list-end interrupts are raised at the documented point. | Capturing display lists high-level and bypassing the object lists: titles that build or patch the region array and lists themselves would break, and the software renderer needs the real structures. |
| D10 | The AICA is exact per output sample (44 100 Hz): slots, envelopes, DSP in documented order. Its processor is the little-endian `ARMv3` variant of `top-arm`, clocked in the audio domain. The family composes the two: `top-aica` names no processor crate. | A new ARM core: the variant exists in `top-arm`'s `armv3` module. A cycle-level AICA: nothing documented needs it. |
| D11 | The boot ROM is required, identified by SHA-1 per revision; no high-level system calls in any profile. The flash ROM is **generated** by the family for the chosen region and language from the documented layout, and kept as save data afterwards; a user's dump is accepted but never required. | High-level boot and system calls: not hardware, and a second behaviour to maintain. Requiring a flash dump: it holds no code, only settings, and blank images do not boot. |
| D12 | The GD-ROM drive is modelled at its packet-command interface on `top-disc`, with timing from the reference; the disc check is answered at command level. `top-disc` gains density areas. | A low-level drive (its controller and firmware): not documented. |
| D13 | Maple is a transport in `top-holly` (the DMA command table walk and frame timing) and a separate crate `top-maple` with the frame codec, the device trait and the device models. A device is a part; a controller is a part that hosts two parts. | Devices inside the family crate: not pluggable, against the owner's parts rule. |
| D14 | The Visual Memory is delivered in two steps. First a protocol-level part (storage, LCD image, clock, beeper) that answers Maple from the function specifications. Later the real computer (`top-lc86k` processor, its ROM by SHA-1, screen, buttons, unit-to-unit link) as a part that owns the same flash image and can also run undocked as a small system with its own view. | The real computer first: every save would wait for a new processor and a second firmware. Never doing it: the owner asked for the part with its screen. |
| D15 | Region and broadcast standard are properties of the console profile, written into the generated flash. Choosing them from the disc's area symbols is a host convenience on top. The video cable is a profile setting (VGA, RGB, composite) with a per-title default taken from the disc's boot sector flags. | Region patching in the core. |
| D16 | Play is built in three steps, each compared with Exact by lockstep: block-timed scheduling with the exact interpreter; a cached (pre-decoded block) interpreter; a recompiler for x86-64 and ARM64. Idle-loop detection is part of the first step. The AICA's ARM runs in blocks from the first step. | Recompiler first: nothing to compare it with, and two host back-ends before the system boots. |
| D17 | Savestate identity (machine tag, chunk tags, domain ids) is assigned by the guardian at integration; the skeleton declares state structures without registering them. Recompiler caches and renderer worker state are never serialised. | Picking numbers now: the parallel plans collide. |
| D18 | Debugger support is a family extension (`top-host-api/src/debug/family/dc.rs`): SH-4 view with FPU banks and TLB, ARM view, tile accelerator list and region array inspector, texture viewer, AICA slots, Maple frame log, GD-ROM command log. | Methods on the shared probe. |
| D19 | The serial connector is a connection point of the board wired to the SCIF of `top-sh7750`; link cables are bench connections (ADR-0040) between two machines' serial endpoints. | A Dreamcast-specific link inside the Pocket family or the other way round. |

## Crate map

| Crate | Layer | Contents | State |
|---|---|---|---|
| `top-sh7750` | chip | SH-4: register model with FPU banks, decode table, interpreter, exceptions, MMU, store queues, TMU, DMAC, SCIF, SCI, INTC, BSC / CPG / RTC registers. | new |
| `top-holly` | chip | CORE register block, tile accelerator, sync generator, system bus (interrupt controller, channel-2 / sort / G1 / G2 / PVR DMA), Maple transport. | new |
| `top-pvr2-format` | library | Parameter, region array, object list and texture formats. Types and field access only. | new |
| `top-pvr2` | chip | Renderer: region array walk, ISP, TSP, texture decode, fog, frame-buffer write and read-out, scaler. Snapshot input. | new |
| `top-aica` | chip | 64 slots, envelopes, LFO, DSP, timers, interrupts, RTC. The family wires it to `top-arm`. | new |
| `top-arm` (`armv3` module) | chip | Existing. Little-endian `ARMv3` variant for the ARM7DI. Additive. | exists |
| `top-gdrom` | chip | ATA task file, packet commands, drive state and timing, on `top-disc`. | new |
| `top-disc` | shared | Existing. Density areas, GD-ROM media kind. Additive. | exists |
| `top-maple` | chip | Frame codec, device trait, controller, protocol-level Visual Memory, vibration, keyboard, mouse, gun, special controllers. | new |
| `top-lc86k` | chip | Sanyo LC86K87 processor and on-chip peripherals (later group VMU). | later |
| `top-dc` | family | Board: memory decode, boot and flash ROM, flash generator, clocks, cable sense, serial connection point, console profiles and regions, timing constants. | new |
| `top-machine-dc` | machine | Assembly, run loops (Exact, Play), session, state, video and audio output, input. | new |
| `top-gfx` and a Metal backend | shared | 3D draw path for the GPU renderer (KERNEL-GAP G3). | gap |
| network crates | chip | Modem data pump, RTL8139 and its bridge (later group NET). | later |

Dependencies follow the lint: chip crates depend on foundation and library crates only;
`top-dc` on the chip crates; `top-machine-dc` on all of them and on
`top-core`.

The format-only crate settles the open point of D6 (guardian decision,
2026-12-23): both `top-holly` and `top-pvr2` depend on it, and on nothing of
each other. HOL-02 moved the formats out of `top-holly` (`param`, `region`,
`texture`).

### Skeleton state after the run of 2026-12-23

Merged, never compiled, none a workspace member: `top-sh7750` (register
model, exception model, decode table, register-only semantics, on-chip
register map: SH4-01..03 and part of SH4-04, SH4-05), `top-holly` (HOL-01,
HOL-02, the data half of HOL-03), `top-maple` (MPL-01, MPL-03, data half of
MPL-04), `top-gdrom` (GD-01), `top-aica` (AICA-01), `top-dc` (BRD-01). Not
started: `top-pvr2`, `top-machine-dc`. Each crate's first ticket after
integration is a compile-and-clippy pass and the re-read of its "recalled"
tables (R-01, R-02, R-04, R-05, R-06).

### State at the pause of 2026-12-25

The family was run for the first time with a real boot ROM (revision 1.01d)
and one retail disc (US, CHD SHA-1
`991ba4a4b7eebdca178833e6daf380a23c67e28b`), headless. Nothing here was seen
on a screen or heard; pictures were looked at as files.

Works:

- The boot ROM up to its main menu, with the date and the moving icons. A
  pad moves the cursor and opens the settings page.
- The boot animation. The short one is what the ROM does without a disc and
  is no fault; with a disc it plays the long one.
- The boot jingle, judged by its samples and spectrum only.
- The disc up to its licence screen, with the branch `feat/dc-disc-check`.

Does not work:

- **The game does not start.** About three seconds after the licence screen
  the machine is back in the menu of the ROM. The last request seen is the
  ROM's own: a DMA read of seven sectors from frame 45,150, which completed.
  The trace ended about half a second after it, before the fallback, so what
  the game asks last is not known.
- **The date page** comes up at every start, because the time in the settings
  block of the flash ROM does not follow the clock. With a block corrected by
  hand the ROM goes straight to its menu.
- **The button on the date page** is a tilted green ellipse without its
  letter. The display list already has it so; the fault is before the
  renderer, in the processor or in what the ROM reads. The library routine at
  `8C097858` that draws polygons from an array of points and one of colours is
  a candidate for the place where it is sent; its caller was not found.
- **Speed.** About 30 seconds of host time for one second of the console, one
  thread, on a busy machine. Not measured properly.

Branches, none of them merged. Each commit message says what was run.

| Branch | Topic | State |
|---|---|---|
| `feat/dc-first-boot` | The boot ROM revision by its hash (#4303) | reviewed; not checked on its own head |
| `feat/dc-boot-clock` | The time in the flash settings | to be rewritten on ADR-0069 clause S12 |
| `feat/dc-dither` | Dithering of the 16-bit frame buffer | a test was corrected and not run again |
| `feat/dc-disc-check` | Version text of the drive, the two disc check packets | the tests of `top-gdrom` were not run |

The last three start from `feat/dc-first-boot`.

Unknowns touched on those branches: U-5260 (narrowed to the data a real
drive returns for the second packet). The initial all-zero reply failed
on a later `GDCC_INIT` call (see [U-5260](../../unknowns/U-5260-dc-gdrom-disc-check-packets.md)).
The other questions were U-5262, U-5227,
U-5281, U-5282.

Order of work for the resume:

1. Run the checks of `top-dc`, `top-gdrom`, `top-pvr2`, `top-machine-dc` and
   the `dc::` tests of `top-session`; merge #4303, then the disc check and the
   dithering. Look at the logo again with dithering.
2. Rewrite the clock fix on the kernel hook of ADR-0069 clause S12. The flash
   family declares the time field of block 5 and its check value.
3. The return to the menu: trace the drive registers and the calls into the
   ROM from 10.2 seconds after power on, when the licence code starts.
4. The button of the date page.
5. The desktop entry, by the path of ADR-0064 that is current then.

The headless runner used for this was a scratch program and is gone. It loaded
the ROM, a flash image and an uncompressed CHD into `Machine`, ran to a time,
wrote the frame buffer as a picture, and logged accesses to a range of
addresses. A copy of the process at a chosen moment (fork) would have saved
most of the waiting. One step of the processor can cover several
instructions, so a log by instruction misses some.

## Foundations needed from the shared architecture

Each is marked KERNEL-GAP and is a question for the architecture guardian
before the ticket that depends on it starts.

| # | KERNEL-GAP | Needed by | Note |
|---|---|---|---|
| G1 | **Foundation B: block time, cached interpreter, recompiler (x86-64 and ARM64).** A shared contract for fast engines beside an exact interpreter: block discovery and invalidation (self-modifying code, translated addresses), a deadline the block must stop at, lockstep comparison with Exact, an executable-memory provider for both host architectures (including the write-xor-execute rule on Apple platforms). | D16; tickets K-02..K-05, PERF | Shared with the Nintendo 64 plan and useful to the 32X speed work. |
| G2 | **An exact software renderer on worker threads outside the determinism boundary.** Work whose result is deterministic but computed early on other threads, with a join the core controls. | D7; tickets K-06, PVR-20 | Same gap as the Saturn plan's G4; here tiles are the natural unit. |
| G3 | **A GPU renderer that must equal the software one, Metal first.** A 3D draw path in the presentation layer (today it presents finished frames), a Metal backend, and a frame comparison tool that names every pixel that differs. | D8; tickets K-07, GPU | Shared with every later 3D system. |
| G4 | **Pluggable Maple parts, nested.** The ADR-0041 connection model for a new family: four ports, a part that hosts two parts, hot plug while running. | D13; tickets K-08, MPL | Same shape as the Saturn plan's G7. |
| G5 | **A part that has its own screen (and sound, and buttons).** A second video surface owned by a part, shown as an optional view; later the part runs as a small system when undocked. | D14; tickets K-09, VMU | New for the product. |
| G6 | **Bus faults and address translation in the bus contract.** A CPU access that can end in an exception (TLB miss, protection, address error) decided before the device is touched. | D4; ticket K-10 | `top-arm` already records the missing fault path (U-1462). |
| G7 | **Disc: density areas in `top-disc` and a shared drive part.** | D12; tickets K-11, GD | Second half shared with the Saturn plan's G9. |
| G8 | **A seeded real-time clock.** The AICA clock must be deterministic: a start value in the session, advancing with emulated time. | ticket AICA-15 | Same as the Saturn plan's G8. |
| G9 | **Generated firmware-like media as save data.** The flash image is built by the family and then persists per console profile; several save media per machine (flash, up to eight memory units). | D11; tickets K-12, BRD-06 | |
| G10 | **A serial connection between two machines on the bench.** Byte-and-handshake endpoints on emulated time across two machines of different families. | D19; ticket LINK-01 | ADR-0040 has the bench; the cross-family serial contract is the open part (#1194). |
| G11 | **A network peer for a machine** (modem line, Ethernet frames) outside the determinism boundary. | NET (later) | Not needed for the first version. |
| G12 | **Pointer, keyboard and analogue input kinds** for the gun, mouse, keyboard, triggers and special controllers. | MPL-08..14 | Check what the existing families already added; probably small. |

## Execution profiles

- **Exact** (reference): the SH-4 interpreter, one instruction at a time with
  the manual's cycle figures; device events at their instants; the tile
  accelerator per parameter; the software renderer; the ARM interleaved with
  the SH-4 at each AICA register access and at each sample; the AICA per
  sample; the drive per sector.
- **Play**: block-timed SH-4 (G1) in three steps (exact interpreter in
  blocks, cached interpreter, recompiler); the ARM in blocks; the software
  renderer on worker threads (G2) or the GPU renderer (G3); the same AICA and
  drive. Every difference from Exact is a defect or a registered hack.

Full speed is expected only with the recompiler: 200 million instructions per
second through an exact interpreter is outside what a desktop does in real
time. Exact is still usable for tests, traces and lockstep.

## Work breakdown

Sizes: S up to half a day, M up to two days, L up to a week, XL more (must be
split when it starts). "Dep" names the tickets that must be merged first.
188 tickets in the counted groups: 166 for the family (the guardian's estimate
was 140 to 180), 8 of research and 14 of kernel foundations. The later groups
at the end are not counted.

### R: research (documentation and reference reading)

| Id | Ticket | Size | Dep |
|---|---|---|---|
| R-01 | Re-read every `recalled` table of the research page against its document; correct the page | M | - |
| R-02 | SH-4: instruction timing table and the exception priority table, as data | M | - |
| R-03 | PowerVR2: the reference's rounding and sorting rules, in our words (U-5220..U-5228) | L | - |
| R-04 | AICA: envelope, filter and ADPCM rules; the ARM clock (U-5250, U-5252) | M | - |
| R-05 | GD-ROM: command replies, status phases, drive timing, the disc check ([findings](../../../crates/top-gdrom/src/lib.rs), U-5260..U-5265) | M | - |
| R-06 | Maple: frame timing, device replies per function, special controllers (U-5270..U-5272) | M | - |
| R-07 | Boot ROM revisions and hashes from the firmware pool; flash layout (U-5281, U-5282) | S | - |
| R-08 | Test programs: licences, what each proves, how results are recorded | S | - |

### K: kernel and shared foundations

| Id | Ticket | Size | Dep |
|---|---|---|---|
| K-01 | ADR: the Dreamcast family (crates, domains, tags, profiles) | M | R-01 |
| K-02 | G1: ADR for foundation B (block time, block cache, lockstep, executable memory) | L | K-01 |
| K-03 | G1: block scheduler contract and lockstep tool, processor-neutral | L | K-02 |
| K-04 | G1: recompiler back-end, x86-64 (emitter, register allocation contract, executable memory) | XL | K-02 |
| K-05 | G1: recompiler back-end, ARM64 (same contract; write-xor-execute) | XL | K-04 |
| K-06 | G2: worker-thread contract for deterministic rendering | L | K-01 |
| K-07 | G3: 3D draw path, Metal backend, frame comparison tool | XL | K-01 |
| K-08 | G4: nested pluggable parts for a new family | M | K-01 |
| K-09 | G5: a part with its own screen | M | K-08 |
| K-10 | G6: faults and translation in the bus contract | M | K-01 |
| K-11 | G7: `top-disc` density areas and media kind; importers for GDI, GD-ROM CHD, CDI | L | K-01 |
| K-12 | G9: generated media as save data; several save media per machine | M | K-01 |
| K-13 | G8: seeded real-time clock rule | S | K-01 |
| K-14 | Integration: workspace members, domain ids, machine tag, schema lock files, lint tables | M | K-01 |

### SH4: `top-sh7750`

| Id | Ticket | Size | Dep |
|---|---|---|---|
| SH4-01 | Skeleton: register model with banks and FPU banks, reset values (phase 3 of this run) | M | - |
| SH4-02 | Decode table from the manual, with privilege and delay-slot flags (phase 3 of this run) | M | - |
| SH4-03 | Exception model: codes, vectors, priorities (phase 3 of this run) | M | - |
| SH4-04 | Interpreter: data transfer and arithmetic group | M | SH4-02 |
| SH4-05 | Interpreter: logic, shift, MAC and divide-step group | M | SH4-02 |
| SH4-06 | Interpreter: branches and delay slots, slot-illegal rule | M | SH4-03 |
| SH4-07 | Interpreter: system control, bank switching, SR write rules, SLEEP | M | SH4-03 |
| SH4-08 | FPU: single precision arithmetic, compare, conversion, FPSCR flags and enables | L | SH4-02 |
| SH4-09 | FPU: double precision, FCNVSD / FCNVDS, FSCHG, FRCHG, 64-bit FMOV | L | SH4-08 |
| SH4-10 | FPU: FIPR, FTRV, FSCA, FSRRA, FMAC; denormals (U-5201, U-5205) | L | SH4-08, R-02 |
| SH4-11 | FPU exceptions and the disabled-FPU exceptions | M | SH4-08 |
| SH4-12 | Exception entry and RTE; interrupts with IMASK and BL; reset kinds | M | SH4-03 |
| SH4-13 | MMU: TLB structures, translation, ASID, page sizes | L | K-10 |
| SH4-14 | MMU: miss, protection and initial-write exceptions; LDTLB; memory-mapped TLB arrays | L | SH4-13 |
| SH4-15 | Store queues, PREF, QACR, translation of the queue area | M | SH4-13 |
| SH4-16 | Cache control: CCR, RAM mode, MOVCA.L, OCBI / OCBP / OCBWB as functional operations | M | SH4-04 |
| SH4-17 | INTC: IRL encoding, priority registers, on-chip sources | M | SH4-12 |
| SH4-18 | TMU: three channels, underflow interrupts, input capture register | M | SH4-17 |
| SH4-19 | DMAC: four channels, request modes, the DDT path used for channel 2 | L | SH4-17 |
| SH4-20 | SCIF: FIFOs, baud rate, interrupts, modem lines; a byte endpoint | M | SH4-17 |
| SH4-21 | SCI, RTC, BSC, CPG, watchdog, general port: registers with the documented side effects | M | SH4-17 |
| SH4-22 | UBC: break channels (used by the boot ROM and by debuggers) | S | SH4-12 |
| SH4-23 | Timing: issue-rate and latency figures into cycles per instruction (R-02) | M | SH4-04..07 |
| SH4-24 | Disassembler | M | SH4-02 |
| SH4-25 | Vectors: single-step suite runner; our FPU and decode vectors | L | SH4-11, R-08 |
| SH4-26 | Share the integer subset with `top-sh7604` if neutral for it (D2) | M | SH4-25 |
| SH4-27 | Resumable step: one part per call, with a saved continuation (ADR-0060 §4) | L | SH4-12, SH4-17 |

### HOL: `top-holly` (registers, sync, system bus, tile accelerator)

| Id | Ticket | Size | Dep |
|---|---|---|---|
| HOL-01 | Skeleton: CORE register map and bit fields (phase 3 of this run) | M | - |
| HOL-02 | Skeleton: tile accelerator parameter structures, region and object-list formats (phase 3 of this run) | M | - |
| HOL-03 | System bus: interrupt status and the three mask sets; routing to the IRL levels | M | HOL-01 |
| HOL-04 | Sync generator: counters from SPG registers, H / V-blank interrupts, status, interlace fields | M | HOL-01 |
| HOL-05 | Video output: display window, border, pixel doubling, the three cable timings | M | HOL-04 |
| HOL-06 | Texture memory: the 64-bit and 32-bit address paths | S | HOL-01 |
| HOL-07 | Tile accelerator: input state machine, list types, list-end interrupts | L | HOL-02 |
| HOL-08 | Tile accelerator: strip binning into tile object lists, block allocation and linking, limits | L | HOL-07 |
| HOL-09 | Tile accelerator: clipping to the global and user tile clip; sprites; modifier volumes | M | HOL-08 |
| HOL-10 | Tile accelerator: list continuation, list initialisation, error interrupts (U-5224) | M | HOL-08 |
| HOL-11 | YUV converter input | M | HOL-07 |
| HOL-12 | Direct texture path and PVR DMA | M | HOL-06 |
| HOL-13 | Channel-2 DMA and sort DMA | M | SH4-19, HOL-07 |
| HOL-14 | Start-render: snapshot hand-over, render time, end-of-render interrupts (U-5228) | M | HOL-08, PVR-01 |
| HOL-15 | G1 and G2 control blocks: DMA channels, protection ranges, timing registers | M | HOL-03 |
| HOL-16 | Light-gun latch (SPG_TRIGGER_POS) | S | HOL-04 |
| HOL-17 | Fixtures: parameter streams built from the specification, expected object lists | M | HOL-08 |

### PVR: `top-pvr2` (exact software renderer)

| Id | Ticket | Size | Dep |
|---|---|---|---|
| PVR-01 | Skeleton: snapshot type, region array walk, object-list reader | M | HOL-02 |
| PVR-02 | Parameter reader: ISP / TSP words, vertex formats, two-volume parameters, sprites | M | PVR-01 |
| PVR-03 | Triangle setup: plane equations, culling modes, perpendicular test | M | PVR-02 |
| PVR-04 | ISP: depth buffer per tile, depth compare modes, opaque pass | L | PVR-03 |
| PVR-05 | Background plane | S | PVR-04 |
| PVR-06 | Punch-through pass with alpha test | M | PVR-04 |
| PVR-07 | Translucent pass in submission order | M | PVR-04 |
| PVR-08 | Translucent pass with per-pixel sorting (layer peeling as specified) | L | PVR-07, R-03 |
| PVR-09 | Modifier volumes: inclusion, exclusion, the cheap shadow mode | L | PVR-04 |
| PVR-10 | Two-volume polygons | M | PVR-09 |
| PVR-11 | TSP: colour interpolation, flat and Gouraud, base and offset colour | M | PVR-04 |
| PVR-12 | TSP: perspective-correct texture coordinates, clamp and flip | M | PVR-11 |
| PVR-13 | Textures: direct formats, twiddled addressing | M | PVR-12 |
| PVR-14 | Textures: palette formats and palette RAM | S | PVR-13 |
| PVR-15 | Textures: vector quantisation, mip maps, stride textures | M | PVR-13 |
| PVR-16 | Textures: YUV422 and bump maps | M | PVR-13 |
| PVR-17 | Filtering: point, bilinear, trilinear passes, mip level selection | L | PVR-15, R-03 |
| PVR-18 | Shading modes and the blend unit: source / destination factors, accumulation buffers, colour clamp | L | PVR-11 |
| PVR-19 | Fog: table, vertex, second pass | M | PVR-18 |
| PVR-20 | Tiles on worker threads (G2) | L | K-06, PVR-07 |
| PVR-21 | Frame-buffer write: formats, dither, alpha threshold, clip, render to texture | M | PVR-04 |
| PVR-22 | Frame-buffer read-out, scaler and flicker filter, interlace | M | HOL-05 |
| PVR-23 | Texture cache with invalidation by texture-memory writes | M | PVR-13 |
| PVR-24 | Picture fixtures from the specification; comparison harness against recorded reference frames | L | PVR-19, R-08 |

### GPU: GPU renderer (Play option)

| Id | Ticket | Size | Dep |
|---|---|---|---|
| GPU-01 | Snapshot to draw calls: opaque and punch-through | L | K-07, PVR-24 |
| GPU-02 | Textures and palette on the GPU | M | GPU-01 |
| GPU-03 | Translucent: submission order; per-pixel sorting by layers | XL | GPU-01 |
| GPU-04 | Modifier volumes with stencil | L | GPU-01 |
| GPU-05 | Fog, blend modes, colour clamp | M | GPU-01 |
| GPU-06 | Render to texture and frame-buffer read-back for programs that need it | L | GPU-02 |
| GPU-07 | Internal resolution option (an enhancement; never Exact) | M | GPU-03 |
| GPU-08 | Pixel equality check against `top-pvr2` on the frame corpus, per feature | M | GPU-05 |

### AICA: `top-aica`

| Id | Ticket | Size | Dep |
|---|---|---|---|
| AICA-01 | Skeleton: register map (per-slot and common), state | M | - |
| AICA-02 | `top-arm`: little-endian `ARMv3` variant for the ARM7DI; reset by register bit | M | - |
| AICA-03 | ARM bus: wave memory and register window; clock in the audio domain (U-5250) | M | AICA-02 |
| AICA-04 | Slot: address generator, loops, pitch | M | AICA-01 |
| AICA-05 | Slot: PCM 16, PCM 8 | S | AICA-04 |
| AICA-06 | Slot: ADPCM and the long-stream mode | M | AICA-04, R-04 |
| AICA-07 | Amplitude envelope | M | AICA-04, R-04 |
| AICA-08 | Filter envelope and low-pass filter | M | AICA-07 |
| AICA-09 | LFO | S | AICA-04 |
| AICA-10 | Mixer: pan, direct and effect sends, master volume, DAC width | M | AICA-05 |
| AICA-11 | DSP: program, coefficient and address tables, ring buffer | L | AICA-10 |
| AICA-12 | Timers and both interrupt paths (ARM and SH-4) | M | AICA-03 |
| AICA-13 | CD-DA input from the drive | S | AICA-10, GD-06 |
| AICA-14 | G2 DMA to wave memory | M | HOL-15 |
| AICA-15 | Real-time clock (G8) | S | K-13 |
| AICA-16 | Channel status read-back registers | S | AICA-07 |
| AICA-17 | Fixtures from the register description; the ARM instruction test | M | AICA-11, R-08 |
| AICA-18 | Block execution of the ARM for Play | M | K-03, AICA-12 |

### GD: `top-gdrom`

| Id | Ticket | Size | Dep |
|---|---|---|---|
| GD-01 | Skeleton: task file registers, packet command table, drive state | M | - |
| GD-02 | ATA layer: commands, status phases, interrupt, soft reset | M | GD-01 |
| GD-03 | Packet layer: PIO data in and out | M | GD-02 |
| GD-04 | Status, mode, error and session commands | M | GD-03, R-05 |
| GD-05 | TOC for both areas | M | K-11, GD-03 |
| GD-06 | Read commands: sector selection, data by PIO and by G1 DMA | L | GD-05, HOL-15 |
| GD-07 | Audio play, seek, scan, subcode | M | GD-06 |
| GD-08 | Drive timing: spin-up, seek, read rate (U-5261) | M | GD-06, R-05 |
| GD-09 | Disc check commands (U-5260) | M | GD-04, R-05 |
| GD-10 | Tray: open, close, disc change while running | S | GD-04 |
| GD-11 | MIL-CD: multi-session layout as the drive reports it | M | GD-05 |
| GD-12 | Fixtures: synthetic disc images with both areas | M | GD-06 |

### MPL: `top-maple` and the transport

| Id | Ticket | Size | Dep |
|---|---|---|---|
| MPL-01 | Skeleton: frame codec, addresses, commands, function codes, device trait | M | - |
| MPL-02 | Transport in `top-holly`: command table walk, triggers, timing, timeouts, interrupts (U-5271) | L | HOL-03, MPL-01 |
| MPL-03 | Device status block and the function definition words | S | MPL-01 |
| MPL-04 | Controller | M | MPL-03 |
| MPL-05 | Expansion sockets: a controller hosts two parts (G4) | M | K-08, MPL-04 |
| MPL-06 | Visual Memory at protocol level: storage function, media information, block read / write | L | MPL-05, K-12 |
| MPL-07 | Visual Memory at protocol level: LCD function, clock function, beeper | M | MPL-06 |
| MPL-08 | Vibration pack | M | MPL-05 |
| MPL-09 | Keyboard | M | MPL-03 |
| MPL-10 | Mouse | S | MPL-03 |
| MPL-11 | Light gun (with HOL-16) | M | MPL-03, HOL-16 |
| MPL-12 | Arcade stick and twin stick | S | MPL-04 |
| MPL-13 | Fishing controller | S | MPL-04, R-06 |
| MPL-14 | Maracas controller (U-5272) | M | MPL-04, R-06 |
| MPL-15 | Hot plug and port scan behaviour | S | MPL-02 |
| MPL-16 | Fixtures: frames from the specification | M | MPL-04 |

### BRD: `top-dc` and MCH: `top-machine-dc`

| Id | Ticket | Size | Dep |
|---|---|---|---|
| BRD-01 | Skeleton: memory map constants, area decode, console profiles | M | - |
| BRD-02 | Area decode with mirrors and the P0..P4 regions | M | SH4-13 |
| BRD-03 | Boot ROM by SHA-1 per revision (R-07) | S | BRD-01 |
| BRD-04 | Flash ROM device: command sequences, program, erase | M | BRD-01 |
| BRD-05 | Flash generator: partitions, region, language, broadcast, settings blocks | M | BRD-04, R-07 |
| BRD-06 | Flash and memory units as save data (G9) | M | K-12 |
| BRD-07 | Clocks: the three domains and their rationals (U-5280) | M | K-01 |
| BRD-08 | Cable sense on the general port; video standard from the profile | S | SH4-21 |
| BRD-09 | Serial connection point on the SCIF | S | SH4-20 |
| BRD-10 | Expansion (G2) connection point: empty, modem, network adapter | S | HOL-15 |
| MCH-01 | Skeleton: assembly and the kernel traits | M | BRD-01, K-14 |
| MCH-02 | Exact run loop: SH-4, devices, ARM interleave | L | SH4-12, HOL-04, AICA-03 |
| MCH-03 | First milestone: the boot ROM reaches its menu without a disc | L | MCH-02, PVR-13, MPL-04, BRD-05 |
| MCH-04 | Second milestone: a homebrew MIL-CD image boots | M | MCH-03, GD-11 |
| MCH-05 | Third milestone: a GD-ROM image boots to gameplay | L | MCH-04, GD-09, AICA-10 |
| MCH-06 | Video output to the host: frame pacing per cable type, interlace | M | PVR-22 |
| MCH-07 | Audio output to the host | S | AICA-10 |
| MCH-08 | Input mapping: controllers, triggers, stick; port and socket configuration | M | MPL-05 |
| MCH-09 | Savestates: every chip, the renderer's pixels, exclusion of caches | L | MCH-05 |
| MCH-10 | Session: disc change, reset kinds, region and cable choice | M | MCH-05 |
| MCH-11 | Windows CE boot as an MMU acceptance case | M | MCH-05, SH4-14 |

### PERF: Play

| Id | Ticket | Size | Dep |
|---|---|---|---|
| PERF-01 | Block-timed SH-4 with the exact interpreter; idle-loop detection | L | K-03, MCH-05 |
| PERF-02 | Lockstep Exact against Play on recorded sessions | M | PERF-01 |
| PERF-03 | Cached interpreter: pre-decoded blocks, invalidation, translated addresses | L | PERF-01 |
| PERF-04 | Fast memory path: direct RAM access with the area map and store queues | M | PERF-03 |
| PERF-05 | Recompiler front end: SH-4 blocks to the shared intermediate form, FPU mode tracking | XL | K-04, PERF-03 |
| PERF-06 | Recompiler on x86-64: acceptance by lockstep | L | PERF-05 |
| PERF-07 | Recompiler on ARM64: acceptance by lockstep | L | K-05, PERF-05 |
| PERF-08 | MMU-aware blocks (Windows CE titles) | L | PERF-05 |
| PERF-09 | Renderer cost: tile worker scaling, texture cache, measured budget | M | PVR-20 |
| PERF-10 | Speed census entry and the per-title budget report | S | PERF-06 |

### DBG, DESK, TST

| Id | Ticket | Size | Dep |
|---|---|---|---|
| DBG-01 | Family debugger extension: SH-4 registers, FPU banks, TLB, breakpoints | M | MCH-02 |
| DBG-02 | ARM and AICA slot views | M | AICA-10 |
| DBG-03 | Tile accelerator list and region array inspector; per-polygon highlight | L | PVR-07 |
| DBG-04 | Texture and palette viewer | M | PVR-14 |
| DBG-05 | Maple frame log and GD-ROM command log | M | MPL-02, GD-04 |
| DBG-06 | Trace log and memory views for both processors | M | DBG-01 |
| DESK-01 | Desktop: system entry, firmware check, disc import (GDI, CHD, CDI) | M | MCH-05, K-11 |
| DESK-02 | Desktop: region, cable type and 50 / 60 Hz settings | S | MCH-10 |
| DESK-03 | Desktop: port and socket configuration, memory unit management | M | MCH-08 |
| DESK-04 | Desktop: renderer choice and internal resolution (Play) | S | GPU-07 |
| DESK-05 | Locale strings for the family | S | DESK-01 |
| TST-01 | Test-program runner with recorded results (R-08) | M | MCH-04 |
| TST-02 | Video test program checks per cable type | S | TST-01 |
| TST-03 | Compatibility list entry format for the family | S | MCH-05 |

### Later groups (not counted)

- **VMU**: `top-lc86k` processor, its on-chip peripherals, the unit's ROM by
  SHA-1, the LCD as a part screen (G5), buttons, sounder, undocked run as a
  small system, the unit-to-unit link. About 12 tickets.
- **LINK**: LINK-01 cross-family serial contract (G10), LINK-02 the handheld
  link cable with the Neo Geo Pocket family (#1194), LINK-03 the
  console-to-console cable on the bench.
- **NET**: modem data pump and a line peer, the broadband adapter (RTL8139
  and its bridge), the Japanese LAN adapter, a host bridge (G11). About 10
  tickets.
- Microphone, camera, racing wheel, the karaoke unit.

## Order

1. R-01, R-02, K-01 and the skeletons (SH4-01..03, HOL-01, HOL-02, AICA-01,
   GD-01, MPL-01, BRD-01), which depend on nothing.
2. The SH-4 interpreter without the FPU vector group, the bus-fault gap
   (K-10), the system bus and sync generator.
3. Tile accelerator, the renderer up to textured opaque polygons, Maple
   transport and the controller, the flash generator, then MCH-03: the boot
   ROM reaches its menu. First milestone.
4. The drive and `top-disc` areas, the AICA slots and mixer, then MCH-04 and
   MCH-05: discs boot. Second and third milestones.
5. The rest of the renderer, the AICA and the Maple devices in parallel.
6. Savestates, debugger, desktop.
7. Play: block time and the cached interpreter first, the recompiler when
   foundation B exists, the GPU renderer last.

## Debugger and desktop needs

Covered by the DBG and DESK groups. The points that are new for the product:
a display-list debugger (lists, tiles, the polygon under the cursor), a
texture viewer that understands twiddling, palettes and vector quantisation,
a processor view with a TLB and two FPU banks, nested controller parts
(a controller with two sockets), memory unit management, the cable type as a
user setting, and later a part with its own screen.

## Risks

1. **Speed.** The exact interpreter cannot be real time; Play depends on
   foundation B (G1), which does not exist and is shared with other plans.
   Until then the system is correct but slow. Mitigation: block time and the
   cached interpreter are processor-local and come first; the recompiler
   contract is an ADR before any back-end.
2. **Renderer exactness.** The specification leaves rounding, sorting ties
   and render timing open (U-5220..U-5228); the contract becomes the
   reference's software renderer, which a research ticket must describe in our
   words before the TSP tickets. The GPU renderer must equal it pixel for
   pixel (D8), so per-pixel sorting, modifier volumes and rounding probably
   have to be computed in shaders instead of by fixed-function hardware.
3. **Size and the number of kernel gaps.** 188 tickets and twelve gaps, three
   of them (G1, G2, G3) large and shared with other 3D systems. Mitigation:
   the first three milestones need only G6, G7 and G9 plus the family's own
   crates.
4. The research page was written largely from recollection in a short run:
   R-01 must correct it before code depends on any table.
5. The firmware pool has no Dreamcast boot ROM yet: no milestone can be
   checked until the owner provides one (hash recorded then).
6. Windows CE titles and MMU-aware blocks make the recompiler harder than the
   usual design that ignores translation.
