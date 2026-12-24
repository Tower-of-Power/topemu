<!-- SPDX-License-Identifier: MPL-2.0 -->
# Zeebo: plan

- **Date:** 2026-12-23
- **Slug:** `zeebo`. Unknown range: U-5400..U-5499.
- **Input:** [the research note](README.md). Section numbers below (§) refer to it.
- **Status:** the epic is #2817. Issues exist for milestone 1 only (§4, last table): the parts that serve other systems too or wait for no answer. The skeleton crates are `top-gles1`, `top-brew` and `top-zeebo`; `top-arm-v6` is now the module `v6` of `top-arm`. All 35 are done. Q-B is answered (§1). Q-A and Q-C are with the owner, and Q-A gates checkpoint C0. **Paused on 2026-12-24:** ADR-0072 has its steps 1 to 4, and step 5 (the ARMv6 instructions) is the next one. ADR-0073 (#3417) is not started. No machine crate exists, and no Zeebo program has run.

**Read this first.** This is the hardest system on the list, and most of it is not hardware emulation. The console is a phone chipset running a closed operating environment; its games are native ARM programs that call that environment and OpenGL ES through tables of function pointers (§3). Nothing below the application interface is publicly documented (§5), no open reference emulator exists (§8), no test suite exists (§9), and the library has no public, verifiable inventory (§11). The plan is therefore ordered as research gates with go / no-go checkpoints, and for a long time the deliverables are specifications, tables and test applets, not a playable machine.

## 1. Decisions

| # | Decision | Alternative rejected |
|---|---|---|
| D1 | **Boundary: the application interface.** The machine runs a game's ARM code on the exact interpreter and re-implements the BREW interfaces, EGL and OpenGL ES 1.x ("model 2", §5). | Booting the console's system software on an emulated chipset ("model 1"): blocked on two undocumented DSPs, an undocumented graphics command stream and a modem (§5). It stays a recorded research track, opened only if documentation appears; the interface tables are built so that a firmware-backed provider could replace a re-implemented one. |
| D2 | **The contract is public specification plus our own numbered models.** Where a specification exists (ARM architecture manual, OpenGL ES, EGL, audio formats) it binds. Where none exists, the behaviour is a stated model with a number, a version and an unknown file. The one running emulator is closed: it may be observed as a black box, never treated as a contract. | "The reference emulator's behaviour is the contract": there is no open reference to bind to (§8). |
| D3 | **ARMv5TE and ARMv6 are added to `top-arm` as architecture levels**, selected by a parameter that picks the decode tables; ARMv4T users keep their tables and their speed. | A separate `top-arm11` crate: it would copy the ARMv4T core. Rejected unless the guardian finds the shared crate cannot take a level parameter without cost to the Game Boy Advance path. |
| D4 | **No VFP for this machine.** The chip's core has no hardware floating point and games are soft-float (§2.1). | Building VFP11 now because "ARM11 has VFP": true of other ARM11 parts, not of this one. |
| D5 | **Time is a deterministic instruction-cost model**, not a cycle model: each instruction class and each interface call has a cost in a table with a version; the millisecond clock a game reads is derived from it. The table starts from the manual's documented cycle counts and is corrected only by hardware measurements. | A cache- and bus-accurate ARM1136 model: the memory system's costs are not documented (§6). Host wall-clock time: forbidden inside the determinism boundary. |
| D6 | **Interface calls enter the host through gates**: every slot of every interface table holds an address in a reserved guest range; a branch into that range leaves the interpreter with the procedure-call registers and returns to the link register. | Stub code with a trapping instruction placed in guest memory: equivalent, but visible to a game that reads its tables' targets and costlier to keep stable in savestates. |
| D7 | **Substitutions are declared.** System fonts and the MIDI wavetable come from free replacements; the home screen and store are not re-created; each substitution is listed in the integrity modes. | Requiring files extracted from a console: needs a firmware analysis nobody may publish and blocks every user. |
| D8 | **OpenGL ES 1.x is a machine component in its own crate** (`top-gles1`): the state machine as written in the specification, an exact software rasteriser that is the truth, and draw-list emission (ADR-0044) for a GPU renderer that must match it later, Metal first. Rules the specification leaves open are numbered in the crate header (U-5431). | Translating calls straight to a host graphics API: not deterministic across hosts, and the owner's rule is exact software first. |
| D9 | **The frame is what the game posts**: a 16-bit 5:6:5 image of the surface size, with the scale rectangles as metadata. It becomes visible on a 60000/1001 Hz field grid (U-5430). | Emulating the TV encoder's resampling inside the machine: that is presentation. |
| D10 | **A title is a directory, imported into one package file** with a manifest of hashes. No title database ships and no title is named in the repository. | Loading loose directories at run time: identity, savestate binding and movies need one stable medium. |
| D11 | **Audio decoders are separate crates for specified formats; sequenced music uses our own synthesiser** (declared by D7). | Waiting for sample-exact DSP behaviour: U-5440 may never be settled. |
| D12 | **The network is absent, deterministically.** Socket, web and SMS interfaces exist and report "no service". | Emulating the store or a carrier: the service ended in 2011 and nothing documents it. |
| D13 | **Controllers are USB HID parts in a tree** (three host ports → devices), in the vocabulary of ADR-0041; the default key mapping of §2.7 is the system's own behaviour and is modelled. | Fixed pad slots. |
| D14 | **All runtime state lives in guest memory or in plain host tables with no host pointers**, and carries a personality version in the savestate. | Host objects referenced from guest memory: not serialisable. |
| D15 | **Two execution profiles.** Exact: the interpreter with the cost model of D5. Play: a block engine (foundation B) that must produce the same architectural state at every gate and every frame post. | One profile: an interpreter for a 528 MHz processor will not reach full speed on small hosts. |
| D16 | **Rights checks are not re-created**; what the licence interface answers is an owner decision (Q-A below) before any code depends on it. | Deciding it silently in an interface table. |

Owner questions: **Q-A** the posture on the licence interface and signature files (D16, U-5412). **Q-B**, answered: the project keeps using the developer guide that carries a confidentiality notice. By the owner's rule of 2026-12-23 the source of a fact does not matter, and nobody's code or text is copied. The guide is cited by title and version, everything is said in our own words, no passage or table of it is reproduced, and no hosted copy is linked. **Q-C** whether a real console and a development-enabled unit can be reached through volunteers: every measurement-shaped unknown depends on it.

## 2. Crate map

| Crate | Layer | Contents |
|---|---|---|
| `top-arm` (extended) | chip | architecture levels v5TE and v6: decode tables, Q / GE / J / E / A in the status register, saturating and parallel arithmetic, extension and reversal, extra multiplies, exclusive access, coprocessor dispatch, gate call-out. Shared with the N-Gage work, which needs the coprocessor and abort parts for ARMv4T. |
| `top-gles1` | chip | OpenGL ES 1.0 / 1.1 Common and Common-Lite state, matrix stacks, lighting, fog, texture environment and combiners, the listed extensions, EGL surfaces and contexts, texture formats and the vendor compressed format, the exact rasteriser, draw-list emission. No knowledge of BREW. |
| `top-brew` | os | the operating environment: module and information-file loader, object model and gates, class registry, event loop, timers and callbacks, cooperative threads, heap, file system view and save-data rules, display and bitmaps, media and sound front ends, HID, the absent network, the interface tables as data. |
| `top-ima-adpcm`, `top-mp3`, `top-qcelp`, `top-gm-synth` | chip | one decoder or synthesiser each; pure functions of their input. `top-mpeg1` is checked first for a reusable audio layer. |
| `top-zeebo` | family | the hardware: inventory, clocks, surface, the gamepad. It never names the operating environment. |
| `top-machine-zeebo` | machine | the only crate that names both `top-zeebo` and `top-brew`: maps pad controls to key events, checks the limits of one against the other, holds the package format and the substitutions list; assembly on the kernel: scheduling, state, session hooks, video and audio out, package and peripheral attachment. |

The family record is [ADR-0062](../../adr/0062-zeebo-family.md). Its first decision is the split above (hardware family, operating-system component, machine crate that joins them).

Pattern sources: `top-a8` and `top-machine-a8` for the family and machine split; the kernel public API plan and ADR-0041 for assembly and pluggable parts; ADR-0044 for the draw list. Integration (workspace members, `DomainId`, the `top-systems` facade, schemas, locales, the arch lint table, the desktop) is a separate step with numbers the guardian assigns.

## 3. Foundations needed from the shared architecture

Each is marked KERNEL-GAP: the Zeebo cannot be complete without it, and it is not Zeebo work.

| # | KERNEL-GAP | Needed by | Until it exists |
|---|---|---|---|
| KG1 | **Foundation B: fast ARM execution.** A block engine (cached interpreter or recompiler) beside the exact interpreter, with parity checks at defined points. A 528 MHz processor is far beyond an instruction-at-a-time interpreter on modest hosts. | Play profile, P-tickets | Exact only; real-time speed not promised |
| KG2 | **Foundation J: a re-implemented operating system as a machine.** Deterministic, versioned in savestates ("personality version"), honest in the integrity modes about what is re-implemented and what is substituted. Shared with the N-Gage. | every B- and Z-ticket | the machine crate carries its own ad-hoc version field |
| KG3 | **OpenGL ES 1.x fixed-function pipeline as a machine component**: exact software renderer first, GPU renderer matching it later (Metal first), enhancement through the draw list. | G-tickets | software renderer inside `top-gles1`, presentation of a finished frame only |
| KG4 | **ARM call-out and architecture levels in the shared core**: a level parameter, a coprocessor dispatch point, and a way to leave the interpreter on a branch into a reserved range (the N-Gage asks for the same on the software interrupt). | A-tickets, D6 | nothing: this is a prerequisite |
| KG5 | **Directory-shaped media.** A title that is a set of files, identified by a hash manifest, with writable save data that is a medium of its own. | Z-tickets, importer | none |
| KG6 | **Post-driven frames.** A machine with no raster whose frames arrive when the guest posts them, mapped to a fixed field grid for movies, run-ahead and frame stepping. | D9, Z-tickets | one emulated frame per field, repeated if nothing was posted |
| KG7 | **Integrity category "substituted system component"** (fonts, wavetable, shell), and "no firmware by design". | D7 | none |
| KG8 | **Shared audio decoders** as components other systems can use (MP3, IMA ADPCM, a General MIDI class synthesiser). | S-tickets | private crates |
| KG9 | **Peripheral tree for USB HID** with hot plug as machine input. | D13 | one fixed gamepad |

## 4. Work breakdown

Sizes: S (a day), M (a few days), L (a week or two), XL (more). A range such as `R-10..R-13` is one ticket per listed item. Order is dependency order; a phase starts when the checkpoint before it passes.

### Phase R: research gates (26 tickets)

| Ticket | Title | Size | Depends |
|---|---|---|---|
| R-01 | Owner answers Q-A and Q-C (Q-B is answered) | S | — |
| R-02 | Re-read the public BREW API reference; list every interface of the supported list with its documentation section | M | — |
| R-03..R-08 | Transcribe method order and class identifiers (U-5420), one ticket per group: base and module; shell; file and file manager; display, bitmap and 2D renderer; media and sound; HID, signal and thread | M each | R-02 |
| R-09 | Module binary layout (U-5410) from public tool documentation | M | R-02 |
| R-10 | Module information file layout (U-5411) | M | R-02 |
| R-11 | Signature and licence coverage (U-5412), documentation only | M | R-01 |
| R-12 | Applet execution environment (U-5400) | M | R-09 |
| R-13 | ARMv5TE and ARMv6 decode specification from the architecture manual, as source headers | L | — |
| R-14 | Instruction test sources (U-5403) | M | — |
| R-15 | OpenGL ES 1.0 / 1.1 state tables as a specification header; list of rules left open (U-5431) | L | — |
| R-16 | EGL as bound through the wrapper interfaces | S | R-02 |
| R-17 | Vendor compressed texture format from public documentation | M | — |
| R-18 | Audio formats: IMA ADPCM, QCELP, the CMX / PMD container (public specifications only) | L | — |
| R-19 | Frame post and pacing model v1 (U-5430, U-5460, U-5461) | M | — |
| R-20 | HID report of the gamepad and the default key mapping | S | R-02 |
| R-21 | Preservation survey: inventory by hash with preservation groups (U-5450); no media in the repository | L | R-01 |
| R-22 | Which interfaces real titles import: a structure survey of module headers and import tables, published as a table of interface names and counts | L | R-21 |
| R-23 | Free toolchain route for our own test applets, with our own headers | M | R-03 |
| R-24 | Black-box observation notes of the existing emulator's published compatibility information | S | — |
| R-25 | Model 1 feasibility record: what documentation would reopen it | S | — |
| R-26 | Family ADR (boundary, determinism, substitutions, integrity) | M | R-01..R-25 |

**Checkpoint C0 (go / no-go).** Go only if R-09, R-10, R-03 and R-22 are answered from sources and Q-A is decided. If titles turn out to be unusable without a rights analysis the project will not do, the system stops here as a research record. The first machine of ADR-0062 §8 does not wait for this checkpoint: it runs an applet of this project. Q-A gates importing and starting a title of a user.

### Phase A: processor (34 tickets)

| Ticket | Title | Size | Depends |
|---|---|---|---|
| A-01 | Architecture level parameter in `top-arm`; ARMv4T tables unchanged (KG4) | L | R-13 |
| A-02 | Status register: Q, GE, J, E, A; savestate layout appended | M | A-01 |
| A-03..A-08 | ARMv5T: `BLX` both forms; `CLZ`; `BKPT`; interworking loads; Thumb `BLX`; undefined-space changes | S each | A-01 |
| A-09..A-13 | ARMv5TE: saturating add and subtract; 16 × 16 multiplies; 32 × 16 multiplies; `LDRD` / `STRD`; `PLD`, `MCRR`, `MRRC` | S..M | A-02 |
| A-14 | `BXJ` without Java byte-code support | S | A-02 |
| A-15..A-20 | ARMv6 integer: byte reversal; extension family; pack halfword; saturate family; `SEL` and `UMAAL`; most-significant-word multiplies | S..M | A-02 |
| A-21..A-23 | ARMv6: dual 16-bit multiplies; sum of absolute differences; the 36 parallel add and subtract forms with GE | M each | A-02 |
| A-24 | Exclusive access monitor (`LDREX`, `STREX`) | M | A-01 |
| A-25 | `CPS`, `SETEND`, `SRS`, `RFE`; big-endian data access under E | M | A-02 |
| A-26 | ARMv6 Thumb additions | M | A-15 |
| A-27 | ARMv6K additions behind a profile switch (U-5401) | M | A-24 |
| A-28 | Coprocessor dispatch point; CP15 identification and control for an unprivileged guest | M | A-01 |
| A-29 | Gate call-out: leave the interpreter on a branch into a reserved range (D6) | M | A-01 |
| A-30 | Unaligned access rules of ARMv6 | M | A-28 |
| A-31 | Disassembler for the new levels | M | A-03..A-27 |
| A-32 | Instruction cost table v1 (D5) | M | R-19 |
| A-33 | Hand-written tests per family; vectors if R-14 finds a set | L | A-03..A-27 |
| A-34 | Abort delivery to the runtime (shared with the N-Gage, U-1462) | M | A-01 |

### Phase L and B: loader and BREW core (26 tickets)

| Ticket | Title | Size | Depends |
|---|---|---|---|
| L-01..L-04 | Package format and importer; module loader; information-file parser; resource-file reader | M each | R-09, R-10, C0 |
| L-05 | Guest address space: heap, stack, gate range, limits of §2.2 | M | R-12 |
| L-06 | Hash manifest and identity | S | L-01 |
| B-01 | Object model: interface instances in guest memory, reference counts, gate tables | L | A-29, L-05 |
| B-02 | Class registry and instance creation | M | B-01 |
| B-03 | Event loop: applet life-cycle events, key events, suspend and resume | L | B-02 |
| B-04 | Timers, `Resume` callbacks, the millisecond clocks | M | B-03 |
| B-05 | Cooperative threads on callbacks | L | B-04 |
| B-06 | Heap manager and the helper functions handed to a module at load | L | B-01 |
| B-07 | Standard library helpers exported to modules (strings, memory, formatted print), one audited list | L | B-06 |
| B-08 | Signals and signal factory | M | B-04 |
| B-09..B-12 | File manager; file; directory enumeration and save-data rules; database and record store | M each | B-02 |
| B-13..B-16 | Display; bitmaps and device bitmaps; fonts with the substituted font; 2D renderer | L each | B-02 |
| B-17 | Image decoders the runtime offers | L | B-13 |
| B-18 | Diagnostics: a call to an untranscribed slot stops with interface and slot | S | B-01 |
| B-19 | Personality version and savestate of every runtime table (D14) | L | B-01..B-08 |
| B-20 | The absent network: sockets, web, SMS answer "no service" (D12) | M | B-02 |

### Phase BI: one ticket per remaining supported interface (≈ 45 tickets)

`BI-01..BI-45`, size S or M each, depends on B-02 and on its R-03..R-08 table: application history, alarm manager, clipboard, notifiers, registry, local storage, resource pool, controls (clock, date, dialog, image, menu, static, text, time), unzip and memory streams, cipher, hash, RSA and certificate chain (specified algorithms only), logger, port, battery, flip, licence (after Q-A), download and query stubs, ringer manager, the web utility family, top-visible control, and the system library helpers of the console (suspend and resume, virtual keyboard, controller discovery). Ordered by the import survey R-22: the interfaces most titles need come first.

**Checkpoint C1.** Our own test applet starts, draws 2D, reads a file, saves, and reacts to the gamepad, with a savestate round trip.

### Phase G: graphics (46 tickets)

| Ticket | Title | Size | Depends |
|---|---|---|---|
| G-01 | State structures and error model | M | R-15 |
| G-02..G-05 | Matrix stacks; fixed-point and float entry points; vertex arrays; buffer objects | M each | G-01 |
| G-06..G-10 | Transform; lighting and materials; per-vertex fog; clipping; viewport and depth range | M..L | G-02 |
| G-11..G-16 | Rasteriser: triangles; lines; points and point sprites; interpolation; fill rules as numbered rules; polygon offset | L each | G-06 |
| G-17..G-22 | Texture objects and formats; mipmaps and level of detail; filtering; two units and the crossbar; combine and dot3; compressed formats | M..L | G-11 |
| G-23..G-28 | Fragment operations: scissor; alpha test; stencil (4-bit); depth (16-bit); blend; dither and logic operations | M each | G-11 |
| G-29..G-32 | Draw texture; matrix palette; point size array; copy-texture and read-pixels | M each | G-17 |
| G-33..G-36 | EGL: display and configs; window surface and swap; the scale extension; single-context rule | M each | G-01 |
| G-37 | The two wrapper interfaces as gate tables | M | B-01, G-33 |
| G-38 | Frame post onto the field grid (D9, KG6) | M | G-34 |
| G-39 | Draw-list emission (ADR-0044) | L | G-11 |
| G-40..G-42 | Tests: per-stage unit tests from the specification; reference images produced by our own renderer under review; determinism across hosts | L each | G-11..G-28 |
| G-43 | Worker threads outside the determinism boundary | L | G-40 |
| G-44..G-46 | GPU renderer: Metal first; parity suite against the software renderer; other back ends | XL | KG3, G-39 |

### Phase S: audio (18 tickets)

`S-01..S-04` decoders (IMA ADPCM, MP3, QCELP, PCM paths), L each; `S-05..S-08` media interface: object life cycle, the concurrency limits and the allocation rule of §2.6, callbacks, volume and pan, M each; `S-09` sound and sound-player interfaces, M; `S-10..S-13` sequenced music: standard MIDI file reader, the synthesiser, the free wavetable, the CMX / PMD container, L each; `S-14` MIDI message sending, M; `S-15` 3D audio effects as a stated model, L; `S-16` mixer and output to `top-audio`, M; `S-17` savestate of all players, M; `S-18` tests, L.

### Phase Z: console, machine, desktop, debugger (32 tickets)

`Z-01..Z-06` `top-zeebo` and `top-machine-zeebo`: profile constants, gamepad and key mapping, storage layout, substitutions list, pacing table, package identity (S..M each). `Z-07..Z-14` `top-machine-zeebo`: assembly, scheduling on the cost clock, state, session, video out, audio out, package attach, HID tree (M..L each). `Z-15..Z-20` desktop: library entry for package titles, import flow, save-data management, controller mapping with two analogue sticks, integrity display of substitutions, a minimal start screen in place of the home screen. `Z-21..Z-28` debugger (in `crates/top-host-api/src/debug/family/zeebo.rs`): ARM state for the new levels, gate call trace with interface and method names, object and reference-count browser, heap view, event queue, OpenGL ES state inspector, draw-call stepping with the frame built so far, audio object list. `Z-29..Z-32` integration with numbers from the guardian: `DomainId`, schemas, locales, facade.

### Phase P and T: speed and proof (16 tickets)

`P-01..P-06`: instruction census of real workloads; block engine for the ARMv6 level (KG1); parity harness at gates and frame posts; rasteriser speed; Play profile gate; small-host target. `T-01..T-10`: our own test applets (processor, timers, files, 2D, each OpenGL ES stage, audio), a volunteer protocol for running them on a console, capture comparison tooling, and the compatibility report per imported title (by hash, no names in the repository).

**Total: about 245 tickets** (W 2, R 26, A 34, L+B 26, BI 45, G 46, S 18, Z 32, P+T 16; rounded because BI depends on R-22).

### Milestone 1: what needs no answer from the owner

Two tickets are new, both size S: **W-01** brings `top-arm-v6` into the workspace and **W-02** does the same for `top-gles1`. `top-brew` and `top-zeebo` follow as plain pull requests. The phase G rows of this milestone are the state machine and the software rasteriser as `top-gles1` defines them; no ticket here touches a runtime interface, a title or the kernel.

| Phase | Tickets and issues |
|---|---|
| Workspace | W-01 #2823, W-02 #2827 |
| Research and specification | R-13 #2835, R-14 #2844, R-15 #2853, R-17 #2866, R-18 #2877 |
| Processor | A-10 #2905, A-11 #2916, A-21 #2927, A-31 #2939, A-33 #2950 |
| Graphics | G-01 #2961, G-02 #2976, G-03 #2990, G-04 #3003, G-05 #3011, G-06 #3022, G-07 #3031, G-08 #3041, G-09 #3050, G-10 #3061, G-11 #3077, G-14 #3087, G-17 #3098, G-22 #3108, G-19 #3118, G-20 #3128, G-23 #3139, G-25 #3148, G-27 #3156, G-33 #3164 |
| Audio | S-01 #3172, S-02 #3179, S-10 #3183 |

The additions of D3 were written first as the separate crate `top-arm-v6`, which holds only what ARMv5TE and ARMv6 add (decode rows and pure functions), so that `top-arm` stayed untouched until ticket A-01. ADR-0072 step 4 moved it into `top-arm` as the module `v6` and connected the two.

## 5. Execution profiles

- **Exact:** the interpreter at the selected architecture level, the cost table of D5, the software renderer, every runtime model at its current version. It is the reference and always exists.
- **Play:** the block engine of KG1 and worker threads in the rasteriser; later the GPU renderer. Selected only after parity with Exact at every gate and every frame post on the test applets and on the imported titles available.

Because the game observes time in milliseconds and event-loop turns (§4), Play and Exact can agree exactly on what a game sees as long as both use the same cost table. That is the property the parity harness checks.

## 6. Feasibility and order, honestly

1. **Certain:** the processor work (specified), OpenGL ES to the specification, specified audio formats, our own test applets.
2. **Likely but unproven:** loading real titles (depends on R-09, R-10, R-11) and covering the interfaces they import (R-22).
3. **Not achievable from public knowledge:** pixel identity and sample identity with the console; the real cost of system calls; the home screen and store; model 1.
4. **Outside engineering:** the library's survival. The emulator can be correct and still have few titles anyone can lawfully supply.

Expected course: phases R and A, and the specification parts of G, can proceed now and are useful to other systems (ARM11-class processors, OpenGL ES 1.x). Everything after checkpoint C0 waits for the research answers. A first imported title drawing a frame is a long way off; a calendar date would be a guess and is not given.

## 7. Debugger and desktop needs

Listed as Z-15..Z-28. The two that matter most for bring-up are the gate call trace (which interface and method a game called, with arguments and result) and the OpenGL ES state inspector with draw-call stepping; without them every incompatibility is a black box.

## 8. Risks

| # | Risk | Mitigation |
|---|---|---|
| 1 | **No runnable library.** Titles may be few, unverifiable, or unusable without a rights analysis the project will not do. | Checkpoint C0 before any runtime code; inventory by hash with preservation groups; our own test applets keep the work provable without titles. |
| 2 | **No contract and no oracle.** No open reference, no hardware documentation below the interface, no test suite; behaviours games lean on are found one title at a time. | D2: specification first, numbered models, unknown files; volunteer measurements on a real console; the gate trace as the main tool. |
| 3 | **Size and speed.** About 130 interfaces, a full fixed-function pipeline, four audio paths, and a 528 MHz processor that needs foundation B. | Order interfaces by the import survey; build the pipeline as a shared component; Play profile only with parity. |
| 4 | Sources: the main platform document carries a confidentiality notice. | Settled by the answer to Q-B: cited, never copied or linked. |
| 5 | Shared-core churn: adding levels to `top-arm` while other families depend on it. | A level parameter that leaves the ARMv4T tables untouched; guardian review of A-01 before anything else lands. |
