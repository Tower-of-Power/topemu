<!-- SPDX-License-Identifier: MPL-2.0 -->
# N-Gage and N-Gage QD: plan

Family slug `ngage`. Unknown range U-5300..U-5399. Built on the
[research note](README.md); section numbers below refer to it.

This machine is a different kind of system. There is no chip set to emulate
from data sheets: the games are applications of a phone operating system, and
nothing public describes the phone hardware at register level (research 2.7).
The plan therefore has an operating system where other plans have chips.

## 1. Decisions

| # | Decision | Alternative rejected, and why |
|---|---|---|
| D1 | The product machine is the exact ARM interpreter plus a re-implemented operating system. | Booting the firmware on an emulated phone as the first path: no public register documentation and no prior emulator; it stays a research track (R-13). |
| D2 | The OS boundary is **the kernel and the servers** (boundary K). The user-side system libraries run as original ARM code from the owner's system image. | The library-export boundary (L) as the primary: a game is a DLL driven by the UI framework, so starting one title already needs most of that framework rebuilt; every maths, formatting and drawing routine would have to be rebuilt bit-exact; time spent in libraries would need a cost model per function. |
| D3 | Boundary L exists as a **small override table**: (library identity, ordinal) → native handler, used only where the server protocol is unknown or larger than the API (media client, sockets, the card-protection library). Every override is data, versioned, and listed in the integrity report. | Forbidding overrides: would block on undocumented protocols. Unlimited overrides: drifts into boundary L. |
| D4 | The OS lives **inside the machine**, in a core-layer crate (`top-symbian`): no host threads, no host clock, no host files. All of its state (object table, handles, scheduler queues, server sessions, open files, pending requests) is savestate chunks. It reaches the outside only through the machine's ports (image, audio, input, media). | OS services in the session or host layer: not deterministic, not in savestates, invisible to rewind and replay. |
| D5 | The OS has a **personality version**. A behaviour change bumps it like a chip epoch; it is part of the savestate identity and of every replay header, together with the system image hash. | An unversioned OS: old states and replays would silently change meaning. |
| D6 | Guest threads are scheduled by our kernel on one emulated processor, in emulated time: pre-emption at tick boundaries and at blocking calls only. Server work runs to completion at the call and is charged a cost from a table. | One host thread per guest thread: non-deterministic. |
| D7 | Time is **calibrated, not exact**: official instruction cycle counts, the exact 64 Hz tick, a calibrated memory cost and a calibrated cost per kernel and server operation (U-5303, U-5341). The budget is 1,625,000 core cycles per tick. | Claiming cycle exactness: not supportable. Running unthrottled: titles that are processor-bound would run too fast and lose their slowdowns. |
| D8 | The integrity report says what this machine is: "operating system: re-implemented, version N; timing: calibrated; overrides in use: list". Determinism (replay, rewind, netplay, achievements) is guaranteed; hardware exactness is not claimed. | Showing the same "exact" badge as a console emulated from chips. |
| D9 | ARM920T is a **variant of the shared `top-arm` core**, not a copy. CP15, the MMU, the caches and the ARM9 cycle table are new modules. During the code rush they are staged in a crate outside the workspace (`top-arm920t`) and folded in at integration. | A second ARM interpreter. |
| D10 | At boundary K the address space is a software page map owned by our kernel. The CP15 MMU is built for the research machine and for honesty of the core, and is not in the product path. | Running a guest kernel with real page tables: that is writing an OS in ARM code. |
| D11 | The game card is a medium of its own: sectors, the card identity registers, and a write overlay; the owner's file is never modified. FAT is a shared component (`top-fat`). | A host folder as the card for retail titles: breaks protection checks and determinism. (Allowed later for homebrew.) |
| D12 | The system image is imported once through the firmware assistant, identified by SHA-1, with a per-library hash list. Nothing from it enters the repository. | Shipping or downloading system files. |
| D13 | No 3D work: the deck has no 3D hardware and the titles' rasterisers are guest code. | A renderer for this family. |
| D14 | A fast engine (cached blocks, then the shared recompiler) is the Play profile; the exact interpreter stays the reference and the two are proved equal instruction by instruction. | Interpreter only: a 104 MHz processor is the heaviest ARM load in the project. |
| D15 | Multiplayer between two decks goes over the bench link at the socket-service level, not as a radio. The online service and all phone functions are out. | Emulating the radio. |
| D16 | Three research tracks feed specifications: the executive call table, the server protocols and the card protection. Their agents may read the reference emulator, the open-sourced platform and firmware listings, and may also implement; no code is copied. This thread read none of them. | Implementers reading those sources: rejected under the older clean-room wording, allowed since 2026-12-23. |

## 2. What is lost, and whether both models can exist

Stated for the owner in one place (evidence in research 5.3 to 5.6).

- **Kept exactly:** the instruction set; every library routine (it is the
  original code); the 64 Hz tick; the picture and the sound samples a title
  produces; determinism.
- **Kept to a tolerance:** speed and slowdowns, through the calibrated cycle
  budget. The tolerance is measured against a real phone (T-07) and published.
- **Lost:** boot, the phone and its interruptions, the application shell, real
  kernel and server timing, kernel or server defects a title might depend on,
  the online service, the unknown refresh and tearing of the panel.
- **Both can exist.** The crate split keeps the processor, the loader, the card
  and the device apart from the OS, so a firmware-booting machine is a second
  assembly of the same parts plus the undocumented ASIC models. It is promised
  only as research.

## 3. Crate map

| Crate | Layer | Content |
|---|---|---|
| `top-arm` (exists) | chip | ARMv4T interpreter; gains the ARM920T variant, a coprocessor port and a software-interrupt hook |
| `top-arm920t` (staging) | chip | CP15 register file, MMU table formats and walk, cache geometry, ARM9 cycle table |
| `top-e32` | chip (format) | E32 image structures and parser, import and relocation tables, the ordinal tables as data |
| `top-fat` | chip (format) | FAT volume over a block device |
| `top-symbian` | family | the OS personality: objects, handles, scheduler, executive dispatch, loader policy, servers, override table |
| `top-ngage` | family | the deck: models, screen, keys, audio capabilities, card medium, timing constants |
| `top-machine-ngage` | machine | assembly, address space, run loop, savestate, session wiring |

## 4. Foundations needed from the shared architecture

Each one is a **KERNEL-GAP**: it is not a ticket of this family alone.

| Gap | Foundation | What this family needs |
|---|---|---|
| KERNEL-GAP-1 | B, fast ARM execution | cached-block engine and recompiler for ARMv4T, with the lockstep proof against the exact interpreter |
| KERNEL-GAP-2 | J, re-implemented OS as a machine | the contract of D4 to D8: a machine class whose "hardware" includes an OS component; the personality version in savestate identity; the integrity label; where overrides are declared |
| KERNEL-GAP-3 | (core) trap port on the ARM core | a way for the machine to take a software interrupt, an undefined instruction or an abort before the vector is fetched |
| KERNEL-GAP-4 | G, media | a memory-card medium: sectors, identity registers, write overlay |
| KERNEL-GAP-5 | I, firmware | a system package (hundreds of files identified by one image hash), not one BIOS file |
| KERNEL-GAP-6 | K, link | a reliable byte-stream link between two machines on the bench, for Bluetooth sockets |
| KERNEL-GAP-7 | H, input | a phone keypad as a controller kind, with twelve keys and soft keys |
| KERNEL-GAP-8 | (image) | a 12-bit direct-colour canonical image, 176 × 208, portrait |
| KERNEL-GAP-9 | (time) | a domain id for a 104 MHz master clock and a 64 Hz tick |

## 5. Execution profiles

| Profile | Processor | OS | Time |
|---|---|---|---|
| Exact (reference) | exact interpreter, cache model on | personality, all costs charged | calibrated budget |
| Play | cached blocks / recompiler (KERNEL-GAP-1) | same personality, same costs | same budget; cache model may be replaced by its average cost only if the lockstep proof holds for observable state |

The OS code is the same in both profiles; only the processor engine differs.

## 6. Work breakdown

Sizes: S up to a day, M two to four days, L one to two weeks. A ticket
depends on the ones named in its last column and on every ticket above it in
the same group unless it says "–". Total: 197 tickets.

### R: research (specifications)

| Id | Ticket | Size | After |
|---|---|---|---|
| R-01 | Verify the E32 layout, flags, relocation types and UID checksum (U-5320..U-5323) | M | – |
| R-02 | Executive call table of the first-generation kernel: number, meaning, arguments (U-5340) | L | R-01 |
| R-03 | File server message protocol | L | R-02 |
| R-04 | Window server protocol: command buffer, events, direct screen access | L | R-02 |
| R-05 | Import census of the library and export counts of the system image (U-5390) | M | E-04 |
| R-06 | Font and bitmap server protocol; bitmap store and font file formats | L | R-02 |
| R-07 | Community toolchain: licence, state, what it can build | S | – |
| R-08 | Card protection: what is checked, how executables are decrypted (U-5380) | L | R-01 |
| R-09 | First-hand reading of the ARM9TDMI and ARM920T manuals (U-5310) | M | – |
| R-10 | Media server: audio stream formats and callback cadence (U-5361) | M | R-02 |
| R-11 | Application start-up sequence | M | R-02 |
| R-12 | Reference emulator: licence confirmation, behaviours adopted as contract | M | – |
| R-13 | Feasibility of the firmware-booting machine | L | R-09 |
| R-14 | Socket server and Bluetooth services used by titles | M | R-05 |
| R-15 | System image format: header, directory, execute-in-place images | M | R-01 |
| R-16 | Keys and scan codes per model (U-5305) | S | – |
| R-17 | Timing programs and a volunteer run on a real phone (U-5300, U-5303) | L | R-07 |

### F: foundations (KERNEL-GAP, owned by the architecture)

| Id | Ticket | Size | After |
|---|---|---|---|
| F-01 | ADR: an operating system as a machine component (KERNEL-GAP-2) | M | – |
| F-02 | Personality version in savestate identity and replay headers | S | F-01 |
| F-03 | Integrity label and override report | S | F-01 |
| F-04 | Trap port on the ARM core (KERNEL-GAP-3) | S | – |
| F-05 | Fast ARM engine (KERNEL-GAP-1) | L | – |
| F-06 | Memory-card medium (KERNEL-GAP-4) | M | – |
| F-07 | System package in the firmware assistant (KERNEL-GAP-5) | M | – |
| F-08 | Stream link on the bench (KERNEL-GAP-6) | M | – |
| F-09 | Phone keypad controller kind (KERNEL-GAP-7) | S | – |
| F-10 | 12-bit direct-colour canonical image (KERNEL-GAP-8) | S | – |
| F-11 | Domain id and clock (KERNEL-GAP-9) | S | – |
| F-12 | Library content type: a card image is not a ROM | S | F-06 |

### A: ARM920T

| Id | Ticket | Size | After |
|---|---|---|---|
| A-01 | Variant parameter for ARM9TDMI in the shared core | M | – |
| A-02 | ARM9 cycle table | M | R-09 |
| A-03 | Load-use interlock | S | A-02 |
| A-04 | Data abort, base-restored model | M | A-01 |
| A-05 | Prefetch abort | S | A-04 |
| A-06 | Coprocessor port (MRC, MCR, and the undefined fallback) | M | A-01 |
| A-07 | CP15 register file | M | A-06 |
| A-08 | MMU: first- and second-level descriptors, table walk | M | A-07 |
| A-09 | Domains and access permissions, fault status codes | M | A-08 |
| A-10 | TLB model and lockdown | M | A-08 |
| A-11 | Process identifier remapping | S | A-07 |
| A-12 | Instruction cache model | M | A-07 |
| A-13 | Data cache and write buffer model | M | A-12 |
| A-14 | Calibration table for memory cost | M | A-13, R-17 |
| A-15 | Instruction vectors run on the ARM9 variant | S | A-01 |
| A-16 | Debugger: CP15 and translation views | M | A-08 |
| A-17 | Disassembler: coprocessor instructions | S | A-06 |
| A-18 | Lockstep proof, exact against fast | M | F-05 |

### E: executable format and loader

| Id | Ticket | Size | After |
|---|---|---|---|
| E-01 | Header structure and validation | S | – |
| E-02 | UID checksum | S | R-01 |
| E-03 | Section table and bounds | S | E-01 |
| E-04 | Import section | S | E-03 |
| E-05 | Relocation section | S | E-03 |
| E-06 | Export directory | S | E-03 |
| E-07 | System image: header, directory, in-place images | M | R-15 |
| E-08 | Map code and data into chunks | M | K-05 |
| E-09 | Resolve imports by ordinal across card and system images | M | E-07, E-08 |
| E-10 | Library reference counts and entry-point call order | M | E-09 |
| E-11 | Per-thread and per-library storage | S | E-10 |
| E-12 | Census tool | S | E-04 |
| E-13 | Encrypted retail executables | M | R-08 |
| E-14 | Validation set by hash | S | E-06 |
| E-15 | Ordinal name tables as data, for the debugger | M | R-05 |

### K: kernel

| Id | Ticket | Size | After |
|---|---|---|---|
| K-01 | Object model, names, reference counts | M | F-01 |
| K-02 | Handles, per thread and per process | M | K-01 |
| K-03 | Processes | M | K-02 |
| K-04 | Threads, priorities, states | M | K-03 |
| K-05 | Chunks and the software address space | L | K-03 |
| K-06 | Scheduler in emulated time | L | K-04 |
| K-07 | Executive dispatch | M | F-04, R-02 |
| K-08 | Calls: thread control | M | K-07 |
| K-09 | Calls: process control | M | K-07 |
| K-10 | Calls: handles and objects | M | K-07 |
| K-11 | Calls: semaphores | S | K-07 |
| K-12 | Calls: mutexes and critical sections | S | K-07 |
| K-13 | Calls: timers | M | K-07 |
| K-14 | Calls: tick, time and locale | M | K-07 |
| K-15 | Calls: request completion and signals | M | K-07 |
| K-16 | Calls: client side of message passing | M | K-07 |
| K-17 | Calls: server side of message passing | M | K-16 |
| K-18 | Calls: libraries | M | E-10 |
| K-19 | Calls: chunks and heaps | M | K-05 |
| K-20 | Calls: machine information | S | K-07 |
| K-21 | Calls: screen information | S | K-07 |
| K-22 | Calls: change notifiers and death notifiers | S | K-15 |
| K-23 | Calls: exception handlers | M | A-04 |
| K-24 | Calls: debug and miscellany | S | K-07 |
| K-25 | Panics and exit reasons | S | K-04 |
| K-26 | Timer queue on the 64 Hz tick | M | K-06 |
| K-27 | Standby and inactivity | S | K-26 |
| K-28 | Start-up: the process that hosts an application | M | R-11 |
| K-29 | State serialisation of every object | L | K-17 |
| K-30 | Cost table for kernel work | M | R-17 |
| K-31 | Override table (D3) | M | E-09 |

### S: servers

| Id | Ticket | Size | After |
|---|---|---|---|
| S-01 | Server framework inside the personality | M | K-17 |
| S-02 | Stub server kit for services a game only probes | S | S-01 |
| FS-01 | File server: sessions and sub-sessions | M | S-01, R-03 |
| FS-02 | Drives: internal, card, system image | M | FS-01 |
| FS-03 | Paths, names and case rules | S | FS-01 |
| FS-04 | Open modes and sharing | M | FS-02 |
| FS-05 | Read, write, seek, size | M | FS-04 |
| FS-06 | Directories and entries | M | FS-02 |
| FS-07 | Attributes and times | S | FS-06 |
| FS-08 | Change notification | S | FS-06 |
| FS-09 | Volume and drive information | S | FS-02 |
| FS-10 | Internal drive persisted as save data | M | FS-05 |
| FS-11 | Card drive over the FAT component and the overlay | M | FAT-03, F-06 |
| FS-12 | Error codes | S | FS-05 |
| FAT-01 | FAT: boot sector and geometry | S | – |
| FAT-02 | FAT: directories and long names | M | FAT-01 |
| FAT-03 | FAT: read and write through an overlay | M | FAT-02 |
| WS-01 | Window server: session and command buffer | L | S-01, R-04 |
| WS-02 | Window tree | M | WS-01 |
| WS-03 | Window groups and focus | M | WS-02 |
| WS-04 | Key events, captures, repeats | M | WS-03, F-09 |
| WS-05 | Event queue and ordering | M | WS-03 |
| WS-06 | Redraw events | M | WS-02 |
| WS-07 | Graphics context: server-side drawing subset | L | WS-02, FB-02 |
| WS-08 | Screen device and modes | S | WS-01 |
| WS-09 | Direct screen access | M | WS-06 |
| WS-10 | Foreground and background events | S | WS-03 |
| WS-11 | Sprites and cursors | M | WS-07 |
| WS-12 | Animation plug-ins: policy | S | WS-01 |
| WS-13 | Cost table for drawing | M | R-17 |
| FB-01 | Font and bitmap server: session | M | S-01, R-06 |
| FB-02 | Bitmaps in a shared chunk | M | FB-01, K-19 |
| FB-03 | Bitmap handles across processes | S | FB-02 |
| FB-04 | Bitmap store files | M | FB-02 |
| FB-05 | System fonts from the system image | L | FB-01, E-07 |
| FB-06 | Glyph cache | M | FB-05 |
| FB-07 | Typeface queries | S | FB-05 |
| MD-01 | Media: audio output stream | L | S-01, R-10 |
| MD-02 | Formats and rates | S | MD-01 |
| MD-03 | Callback cadence in emulated time | M | MD-01 |
| MD-04 | Volume and priority | S | MD-01 |
| MD-05 | Tone player | M | MD-01 |
| MD-06 | Sample player | M | MD-01 |
| MD-07 | Mixing and the path to the host | M | MD-01 |
| MD-08 | Audio interrupted by the phone: policy | S | MD-04 |
| NB-01 | Socket server: sessions | M | S-01, R-14 |
| NB-02 | Bluetooth discovery answered by the bench | M | NB-01, F-08 |
| NB-03 | Stream sockets over the link | M | NB-02 |
| NB-04 | Service advertisement | S | NB-02 |
| NB-05 | Two-deck determinism | M | NB-03 |
| NB-06 | Absent network: the errors a title sees | S | NB-01 |
| AP-01 | Application list and identity | M | S-01, R-11 |
| AP-02 | Application start | M | AP-01, K-28 |
| AP-03 | Document and resource lookup | S | AP-01 |
| SY-01 | System state notifications (battery, signal, profile) | S | S-02 |
| SY-02 | Telephony server: the answers of a deck with no network | S | S-02 |
| SY-03 | Machine attributes | S | K-20 |
| SY-04 | Vibration and backlight | S | S-02 |

### D: the deck (`top-ngage`)

| Id | Ticket | Size | After |
|---|---|---|---|
| D-01 | Models and profile | S | – |
| D-02 | Screen: 176 × 208, 12-bit, frame buffer layout | S | F-10 |
| D-03 | Keys and scan codes | S | R-16 |
| D-04 | Audio capabilities per model | S | R-10 |
| D-05 | Card image format with identity registers | M | F-06 |
| D-06 | Protection answers from the medium | M | R-08, D-05 |
| D-07 | Differences of the QD | S | D-01 |
| D-08 | Timing constants | S | F-11 |
| D-09 | Memory budget: heap offered to a title | S | R-17 |

### M: machine (`top-machine-ngage`)

| Id | Ticket | Size | After |
|---|---|---|---|
| M-01 | Crate and machine interface | M | K-06 |
| M-02 | Address space as the processor's bus | M | K-05 |
| M-03 | Run loop: budget per tick, charging service costs | M | M-02, K-26 |
| M-04 | Launch from a card | M | AP-02, FS-11 |
| M-05 | Savestate chunks and identity | L | K-29, F-02 |
| M-06 | Session and media wiring | M | M-01 |
| M-07 | Input | S | WS-04 |
| M-08 | Image out | S | D-02, WS-09 |
| M-09 | Audio out | S | MD-07 |
| M-10 | Save data | M | FS-10 |
| M-11 | Execution profiles | M | A-18 |
| M-12 | Integration: workspace, domain id, facade, schema lock | M | M-05 |
| M-13 | Performance | L | M-11 |
| M-14 | Rewind, cheats and achievements | M | M-05 |

### X: desktop and debugger

| Id | Ticket | Size | After |
|---|---|---|---|
| X-01 | Library: card images | S | F-12 |
| X-02 | System package assistant | M | F-07 |
| X-03 | Keypad mapping | M | F-09 |
| X-04 | Integrity label in the interface | S | F-03 |
| X-05 | Product text for the family | S | M-12 |
| X-06 | Debugger: processes, threads, handles | M | K-29 |
| X-07 | Debugger: executive call trace | M | K-07 |
| X-08 | Debugger: server message trace | M | S-01 |
| X-09 | Debugger: loaded images and ordinal names | M | E-15 |
| X-10 | Debugger: frame buffer and bitmaps | M | FB-02 |
| X-11 | Debugger: file system browser | M | FS-06 |
| X-12 | Bench: two decks linked | M | NB-03 |
| X-13 | Compatibility list | S | M-04 |

### T: tests

| Id | Ticket | Size | After |
|---|---|---|---|
| T-01 | Own test applications with the community toolchain | M | R-07 |
| T-02 | Executive call tests | M | T-01, K-07 |
| T-03 | Timer and tick tests | S | T-01, K-26 |
| T-04 | File server tests | M | T-01, FS-05 |
| T-05 | Drawing goldens | M | T-01, WS-07 |
| T-06 | Audio goldens | M | T-01, MD-07 |
| T-07 | The same programs on a real phone | L | R-17 |
| T-08 | Lockstep, exact against fast | M | A-18 |
| T-09 | Replay determinism | M | M-05 |
| T-10 | Savestate round trip | M | M-05 |

## 7. Debugger and desktop needs

The debugger of this family is an OS debugger more than a chip debugger:
processes, threads and their states, handles, the executive call trace, the
server message trace, loaded images with ordinal names, the software address
space, the frame buffer and bitmaps, the file system. It goes in
`crates/top-host-api/src/debug/family/ngage.rs`. The desktop needs the card as
a content type, the system-package assistant, a keypad mapping with a sensible
default on a game controller, and the integrity label of D8.

## 8. Risks

1. **The interface at boundary K is not public.** The executive numbers and
   the server protocols of this OS version must come from research on a
   system image (R-02 to R-06). If that research stalls, the family stalls.
   Mitigation: the override table (D3) and the reference emulator as contract.
2. **Speed fidelity rests on calibration** with a real phone nobody on the
   project has confirmed access to (R-17, T-07). Without it the machine is
   deterministic but its speed is a judgement.
3. **Size and nature.** 197 tickets, most of them operating-system work with
   no test suite to lean on and a legal dependency on a system image the owner
   must supply. The card protection (R-08) alone can block every retail title.
