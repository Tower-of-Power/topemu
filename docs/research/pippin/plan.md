<!-- SPDX-License-Identifier: MPL-2.0 -->
# Apple Pippin: plan

- **Date:** 2026-12-23
- **Slug:** `pippin`. Unknown range: U-5000..U-5099.
- **Input:** the [research note](README.md). Read its provenance paragraph first: most board facts are still `recalled`.
- **Status:** Atmark processor debugger. Epic #2815 has the list of tickets.

## Status (2026-12-27)

Synthetic programs run through the host session. The desktop lists Pippin
discs. Desktop launch and its settings page remain open. No console ROM or
commercial disc has been run.

| Crate | What is on main |
|---|---|
| `top-softfloat` | F-1 to F-7 |
| `top-ppc` | The PowerPC 603, including the soft reset input of C-15 (#4604) |
| `top-pippin` | Memory map, host bridge, interrupt controller, DMA channels, clock generator, video controller |
| `top-via6522`, `top-cuda`, `top-adb`, `top-mesh`, `top-scsi`, `top-scsi-cdrom`, `top-awacs`, `top-am29f010`, `top-scc8530` | The chips, with no Pippin in them |
| `top-machine-pippin` | The console: VGA picture with the vertical-blank interrupt, sound with the audio tracks of a disc, two controller ports for the AppleJack, ADB keyboard or mouse (B-14), serial controller with nothing plugged in, flash storage, CD-ROM drive with a tray and a set of discs, saved states |
| `top-session`, `top-runtime` | Atmark session with AppleJack, keyboard and mouse input, disc swaps through `MediaControl`, VGA output, audio, saved states and console-owned flash, parameter RAM and clock files (P-1, P-12) |
| `top-disc`, `top-content`, `top-app` | Read-only Apple partition map and HFS identification (S-8), system and profile key `apple.pippin`, library rows for disc images and playlists (P-1) |
| `top-content`, `top-runtime` | M-3. Choose `pippin.rom` per console or game (`golden-master`, `1.0`, `1.2`, `1.3`). The BIOS folder holds the selected image or all four 1.0 chips, loose or in ZIP files. The runtime verifies each SHA-1 before opening saves. |
| `top-session`, `top-runtime` | M-13. Choose `pippin.expansion` per console or game at launch (`none` by default on Atmark and @WORLD, `2mib` on KMP 2000 — see M-14; `2mib`, `4mib`, `8mib`, `16mib`). The module adds to the console's 5 MiB of on-board main RAM. Synthetic programs probe the banks. Verification of the ROM's own sizing routine remains part of M-5 (U-5022). |
| `top-pippin`, `top-machine-pippin`, `top-session`, `top-runtime` | M-14. Choose `pippin.model` per console or game at launch (`atmark`, `atworld`, `kmp2000`). Distinct model identities, isolated per-model flash/PRAM/clock save files, regional TV standard metadata (NTSC for Atmark/@WORLD, PAL for KMP 2000), and stock 2 MiB expansion on KMP 2000 (8 MiB combined; U-5022, U-5083). |
| `top-session`, `top-runtime` | M-12. The shared TOPM recorder starts at power-on or a saved cut. Replay checks state hashes, including after ADB input, tray changes and resets. It uses the movie's original saves and clock with the selected local ROM and ordered disc set. Synthetic tests compare the field cuts, picture and sound digests and detect changed input at the first periodic anchor. |
| `top-host-api`, `top-session`, `top-machine-pippin`, `top-ppc` | P-6 to P-9. The session probe exposes 603 registers, disassembly, instruction stepping, run-to, effective/physical breakpoints, BAT/segment/TLB translation views (P-6), board device snapshots (P-7), exception and interrupt traces (P-8), and passive Macintosh low-memory, trap-table and heap-zone views (P-9). The host retains partial video and audio across stops. |
| `docs` | P-10, P-11. Compatibility page input ([`docs/compatibility/pippin.md`](../../compatibility/pippin.md)) distinguishing synthetic verification from unverified retail media, and the achievements and cheats applicability note ([`achievements-and-cheats.md`](achievements-and-cheats.md)). |

What comes next:

1. Desktop launch and options (P-2). The first run
   of a ROM (M-4) needs an image from the user.
2. Controller changes in play wait for the `Attach` event (ADR-0065 step 9).
   M-11's state files support movie checkpoints. Rewind stays off until
   the measurements in play on x86-64 and ARM64 (ADR-0071 §5.5).

Open research: R-DOCS, R-CLK, R-DISC, R-TESTS and R-LIB. Not started: the
television output (B-21) and the commands of the drive's
maker (S-5, no source yet: U-5056).

## Summary

The Pippin is a PowerPC Macintosh in a console case. Its games are Macintosh
applications that boot System 7.5.2 from the disc, so the only route is the
real 4 MB ROM on an emulated board. The plan has 112 tickets. A little under
half of them build parts that outlive this console: a shared PowerPC core, a
deterministic double-precision float library, a shared SCSI layer and
standard Macintosh-era chips. The plan orders the work so that those parts
land first, each with its own tests, and so that the Pippin-only work starts
only after two go or no-go checks (G1: documentation re-read, G2: the ROM
reaches its first device probe).

## Decisions

| # | Decision | Rejected alternative |
|---|---|---|
| D1 | One shared processor crate, `top-ppc`, with the PowerPC 603 as its first variant (`mpc603` module) and later processors as parameters, like `top-arm` | A `top-ppc603` crate per processor: three later consoles would each copy the decoder |
| D2 | The exact interpreter is the first and reference engine. It is instruction-stepped with a cost per instruction taken from the manual's timing tables; cache and pipeline effects are a later, optional refinement | A cycle-exact pipeline model first: nothing on this machine is known to depend on it, and the ROM calibrates its delays against the time base |
| D3 | The MMU is exact from the start: BATs, segment registers, software-loaded TLBs with the three 603 miss exceptions, `tlbld` / `tlbli`, `MSR[TGPR]` | A flat or HLE translation: the system software's own miss handlers are guest code and must run |
| D4 | Floating point uses a shared integer soft-float library (binary32 and binary64, fused multiply-add, the PowerPC status bits). No host floating point in the core | Host `f64`: results and flags differ between x86 and ARM hosts, which breaks replays and bench comparison |
| D5 | Hardware level only. The ROM is never patched and no Toolbox call is intercepted | High-level Toolbox emulation: it is a different product and cannot run arbitrary titles |
| D6 | The ROM is required and identified by SHA-1. Each known revision is its own firmware row; the user picks which one a machine uses. A disc refused by the ROM's authentication stays refused, with a message that names the cause | A built-in bypass of the check: it would mean patching the ROM |
| D7 | Standard chips are separate chip crates with no Pippin knowledge: SCC, 53C9x SCSI, VIA, the audio codec. Apple ASICs (host bridge, I/O controller, video) are chip crates too, named by function | Everything inside `top-pippin`: the standard chips are wanted by other planned machines |
| D8 | SCSI becomes a shared layer (`top-scsi`: bus phases, a target trait, the CD-ROM target). The PC-FX copy inside `top-huc6272` moves to it in its own ticket, behind its existing tests | A second private SCSI CD target: two implementations of one command set |
| D9 | Cuda is modelled at its protocol boundary (the VIA shift register and handshake lines, the packet types for ADB, parameter RAM, clock and power), not by running the microcontroller's own program | Emulating the 68HC05 and its mask ROM: a second firmware nobody has, for no visible gain |
| D10 | ADB is a pluggable bus. The AppleJack, a keyboard and a mouse are parts that plug into either port, following the pluggable-parts rule (ADR-0041) | Fixed controller wiring in the board |
| D11 | The first product has no floppy, no modem, no PCI card and no external SCSI. Each is a quiet, correctly-absent device, and each has a later ticket | Full board first: none of them is needed to boot a disc |
| D12 | Video is a scan-out device over guest RAM. It produces the progressive 640×480 frame as the canonical picture; the television path (interlace and convolution) is a second, selectable output written to the same rule | Television output only: the filter weights are unknown (U-5041) and would block the first picture |
| D13 | Play profile is planned from day one but built last: a block cache over the exact interpreter's semantics, then the shared fast-CPU foundation when it exists. Exact stays selectable | Play first: there is nothing to check it against |
| D14 | Savestates store RAM through the paged memory blocks of `top-state`; rewind for this family is off until the cost of 6 to 37 MB machines is measured | Rewind on by default |
| D15 | The library entry is identified by reading the partition map and the HFS master directory block (volume name, dates) plus the disc hash. The reader lives in `top-disc` and is read-only | Hash-only identification: unknown discs would show no name |

## Crate map

| Crate | Layer | Content | New or existing |
|---|---|---|---|
| `top-softfloat` | chip (library) | Integer IEEE 754 binary32/binary64, FMA, rounding modes, flags | New, shared. KERNEL-GAP K1 |
| `top-ppc` | chip | PowerPC 32-bit core: registers, decode tables, exact interpreter, MMU, exceptions, time base; `mpc603` variant | New, shared |
| `top-scsi` | chip (library) | SCSI bus, target trait, CD-ROM target | New, shared; absorbs the PC-FX target. KERNEL-GAP K4 |
| `top-ncr53c9x` | chip | 53C94/53C96 SCSI controller | New |
| `top-scc8530` | chip | Z8530 / 85C30 serial controller | New |
| `top-via6522` | chip | 6522 VIA (timers, shift register, ports, interrupts) | New |
| `top-cuda` | chip | Cuda protocol model: ADB transactions, parameter RAM, clock, power | New |
| `top-adb` | chip (library) | ADB bus, device trait, keyboard and mouse. The AppleJack is in `top-machine-pippin` | New |
| `top-awacs` | chip | AWACS-class audio codec | New |
| `top-dbdma` | chip (library) | Descriptor-based DMA engine used by the I/O controller | New |
| `top-pippin` | hardware | Host bridge, I/O controller, video ("Taos"), flash, memory map, bus decode, timing, models | New |
| `top-machine-pippin` | machine | Assembly: core + board + parts, firmware and media slots, profiles, the kernel interface | New |
| `top-disc` | — | + partition map and HFS identification | Existing, extended |
| `top-content` | — | + firmware rows and media identification for the family | Existing, extended (guardian-assigned step) |

Pattern followed: `top-a8` (hardware) and `top-machine-a8` (machine), the
newest family, with `[package.metadata.top-arch]` layers `chip`, `hardware`
and `machine`.

## Foundations needed from the shared architecture

| # | KERNEL-GAP | Why this system needs it | Who else |
|---|---|---|---|
| K1 | Deterministic soft-float for binary64 with FMA and status flags | PowerPC FPU; `top-v810` has single precision only | N64, Dreamcast, later PowerPC consoles |
| K2 | Fast-CPU foundation (block cache or recompiler beside the exact interpreter) | 66 MHz PowerPC: tens of millions of guest instructions per second, with an MMU on every access | Saturn, 32X, PlayStation, N64, Dreamcast |
| K3 | A bus result that can report a fault (transfer error) to the processor | Machine check and DSI from unmapped or protected accesses; the shared ARM bus already notes the lack (U-1462) | 3DO, any MMU machine |
| K4 | SCSI as a shared part | Today it lives inside one chip crate | PC-FX, FM Towns Marty, later machines |
| K5 | Memory blocks and snapshots sized for tens of megabytes, with an agreed rewind policy | 6 to 37 MB of RAM against today's machines of a few hundred KiB | Saturn, N64, Dreamcast, CD32, Marty |
| K6 | Pointer and keyboard as input classes that a part can consume (relative motion, key matrix) | AppleJack trackball, ADB mouse and keyboard | CD-i, CD32, Marty, bench |
| K7 | A 32-bit debugger address model with translated and physical views | Effective, BAT/segment-translated and physical addresses differ | Every MMU machine |
| K8 | A time domain for the family and a rule for crystals that are not yet known | Time base and decrementer derive from the bus clock (U-5020) | — |
| K9 | Firmware registry rows with several selectable revisions of one required image | ROM 1.0, 1.2, 1.3 and developer ROMs behave differently | Other multi-revision BIOS families |
| K10 | Host display modes: a 640×480 direct-colour frame and an interlaced television variant of the same frame | Pippin video | CD-i, Marty, Dreamcast VGA |
| K11 | Modem and serial line abstraction shared with XBAND and the bench | GeoPort modem (deferred by D11) | Saturn, Dreamcast |

K1, K3 and K8 are needed before the processor can run the ROM. K2 is needed
for full speed, not for correctness. The others are needed by the tickets
that name them.

## Execution profiles

- **Exact.** The interpreter with the exact MMU, exact exceptions, soft-float,
  and time base and decrementer derived from the bus clock. Devices are
  stepped at register-access and deadline granularity. This is the reference
  and the only profile until M5.
- **Play.** Same semantics, faster dispatch: decoded-block cache keyed by
  physical page with invalidation on write and on `icbi`; a translation
  cache in front of the TLB model that never changes which exception is
  raised; idle detection for the system software's event loop. It must match
  Exact at every frame boundary on the acceptance set. Built on K2 when that
  exists.

## Debugger and desktop

- Debugger (family extension under `debug/family/pippin.rs`): register
  views for GPR, FPR, SPR, segment and BAT registers; disassembler;
  breakpoints on effective and physical addresses; exception trace; TLB and
  BAT dump; address translation query; device panels for the interrupt
  controller, DMA channels, SCSI phase, ADB traffic and video mode. A later
  phase adds Macintosh-aware views (trap trace, heap zones) from documented
  system structures only.
- Desktop: a sidebar entry; firmware slot with revision choice; disc slot;
  two ADB ports with AppleJack, keyboard and mouse parts; pointer capture for
  the trackball; output choice (VGA, NTSC, PAL) and the convolution switch;
  memory size option; the flash as a persistent file per machine.

## Work breakdown

Sizes: S up to a day, M two or three days, L about a week, XL more than a
week. "Deps" names ticket ids. Tickets marked ◆ are shared work that keeps
its value without the Pippin.

### Phase R: research (8)

| Id | Ticket | Size | Deps |
|---|---|---|---|
| R-DOCS | Re-read the Pippin and PCI Power Macintosh developer notes first-hand; turn every `recalled` row into a cited one | L | — |
| R-REF | Choose the reference emulator from documentation and a black-box run; add the CLEAN-ROOM row | M | — |
| R-MAP | Memory map, interrupt numbers, DMA channels (U-5021, U-5023, U-5024) as a specification | L | R-DOCS |
| R-CLK | Clock tree: crystals, ratios, time base rate, video dot clocks (U-5020, U-5040) | M | R-DOCS |
| R-ROM | ROM revisions by SHA-1, sizes, behaviour differences, authentication outline (U-5082) | M | R-DOCS |
| R-DISC | Disc layout: partition map, driver partitions, HFS boot blocks, signature location | M | R-DOCS |
| R-TESTS ◆ | PowerPC test material: licences, coverage, what we must write (U-5002) | M | — |
| R-LIB | Title list by disc hash with input and modem needs (U-5090) | M | — |

**G1 (go or no-go):** R-MAP and R-CLK leave no boot-critical unknown without a reference answer.

### Phase F: shared float (7) ◆

| Id | Ticket | Size | Deps |
|---|---|---|---|
| F-1 | `top-softfloat` crate: types, rounding modes, flags, classification | M | — |
| F-2 | Add, subtract, compare, conversions between formats and integers | M | F-1 |
| F-3 | Multiply, divide | M | F-1 |
| F-4 | Fused multiply-add | L | F-3 |
| F-5 | Square root, reciprocal and reciprocal-square-root estimate tables as specified by the manual | M | F-3 |
| F-6 | Test vectors: generator-independent corpus, edge classes, all rounding modes | L | F-2..F-5 |
| F-7 | Move `top-v810` single precision onto the library, behind its existing tests | M | F-6 |

### Phase C: PowerPC core (27) ◆

| Id | Ticket | Size | Deps |
|---|---|---|---|
| C-1 | `top-ppc` crate: register model, MSR, XER, CR, SPR numbers, state struct | M | — |
| C-2 | Decode tables: primary opcode and extended opcode tables from the manual's appendix | M | C-1 |
| C-3 | Bus interface with sizes, big-endian lanes and a fault result (K3) | M | C-1 |
| C-4 | Integer arithmetic and logical instructions with carry, overflow and record forms | L | C-2 |
| C-5 | Rotate and shift instructions with mask generation | M | C-2 |
| C-6 | Compare, condition-register logic, `mcrf`, `mtcrf`, `mfcr`, `mcrxr` | M | C-2 |
| C-7 | Branches: `b`, `bc`, `bclr`, `bcctr`, the BO/BI encoding, link and counter | M | C-2 |
| C-8 | Load and store: byte, half, word, update and indexed forms, byte-reversed | L | C-3 |
| C-9 | Load and store multiple and string (`lmw`, `stmw`, `lswi`, `lswx`, `stswi`, `stswx`) with restart rules | M | C-8 |
| C-10 | Reservation: `lwarx`, `stwcx.` | S | C-8 |
| C-11 | Trap instructions and system call | S | C-2 |
| C-12 | Exception model: priorities, SRR0/SRR1 images, vectors, `rfi`, `MSR[IP]`, recoverable bit | L | C-1 |
| C-13 | SPR access and privilege checks; `mfmsr`, `mtmsr`, `mfspr`, `mtspr`, `mftb` | M | C-12 |
| C-14 | Time base and decrementer with the bus-clock divider; decrementer exception | M | C-12 |
| C-15 | External interrupt, system management and reset inputs | S | C-12 |
| C-16 | MMU: real mode, BAT lookup and protection | M | C-12 |
| C-17 | MMU: segment registers, TLB model, the three miss exceptions, DMISS/DCMP/HASH/IMISS/ICMP/RPA | L | C-16 |
| C-18 | `tlbld`, `tlbli`, `tlbie`, `tlbsync`, `MSR[TGPR]` register swap | M | C-17 |
| C-19 | Page protection, referenced and changed bits, DSI and ISI causes | M | C-17 |
| C-20 | Cache instructions (`dcbz`, `dcbi`, `dcbf`, `dcbst`, `dcbt`, `icbi`) and HID0 as register state | M | C-8 |
| C-21 | FPU: register file, FPSCR, enable bit and unavailable exception, load and store forms | M | F-2, C-8 |
| C-22 | FPU: arithmetic, fused forms, conversions, compares, FPSCR instructions, enabled exceptions | L | F-4, F-5, C-21 |
| C-23 | Alignment exception rules and DSISR encoding for it | M | C-12 |
| C-24 | Instruction timing table (cost per instruction class) | M | C-4..C-11 |
| C-25 | Disassembler with simplified mnemonics | M | C-2 |
| C-26 | Instruction test corpus and runner (U-5002) | L | R-TESTS, C-4..C-23 |
| C-27 | Trace, IABR and single-step exceptions; debugger hooks | M | C-12 |

### Phase S: shared SCSI and disc (9)

| Id | Ticket | Size | Deps |
|---|---|---|---|
| S-1 ◆ | `top-scsi`: bus phases, initiator and target traits | M | — |
| S-2 ◆ | CD-ROM target: INQUIRY, READ, READ CAPACITY, READ TOC, MODE SENSE/SELECT, sense data | L | S-1 |
| S-3 ◆ | CD audio commands and sub-channel reads | M | S-2 |
| S-4 ◆ | Move the PC-FX target onto `top-scsi` behind its tests (K4) | L | S-2 |
| S-5 | Drive identity and vendor commands this ROM expects (U-5056) | M | S-2, R-DISC |
| S-6 ◆ | `top-ncr53c9x`: registers, command set, FIFO, interrupts | L | S-1 |
| S-7 ◆ | `top-ncr53c9x`: DMA handshake and selection edge cases | M | S-6 |
| S-8 ◆ | `top-disc`: Apple partition map and HFS master directory block reader (read-only identification) | M | R-DISC |
| S-9 | Disc image seek and read timing for a 4× drive | M | S-2 |

### Phase B: board (26)

| Id | Ticket | Size | Deps |
|---|---|---|---|
| B-1 | `top-pippin` crate: models, memory sizes, timing constants | M | G1 |
| B-2 | Memory map and bus decode table; unmapped access policy | L | R-MAP, C-3 |
| B-3 | Host bridge and memory controller: RAM sizing registers, ROM decode, configuration access | L | B-2 |
| B-4 | I/O controller: interrupt controller (mask, pending, levels) | M | B-2 |
| B-5 ◆ | `top-dbdma`: channel registers, command descriptors, run and wake, status | L | R-MAP |
| B-6 | I/O controller: DMA channel wiring to SCSI, audio and SCC | M | B-4, B-5 |
| B-7 ◆ | `top-via6522` | M | — |
| B-8 | `top-cuda`: handshake state machine over the VIA shift register | L | B-7 |
| B-9 | Cuda packets: parameter RAM, real-time clock, power and reset, auto-poll control | M | B-8 |
| B-10 | Deterministic clock policy for the real-time clock | S | B-9 |
| B-11 ◆ | `top-adb`: bus transactions, addresses, service request, device trait | M | — |
| B-12 | ADB through Cuda: Talk, Listen, Flush, reset, auto-poll | M | B-9, B-11 |
| B-13 | AppleJack part (U-5066) | M | B-11 |
| B-14 ◆ | ADB keyboard and mouse parts | M | B-11 |
| B-15 ◆ | `top-scc8530`: register model, both channels, interrupts; quiet line | L | — |
| B-16 | SCC wiring and the absent-modem behaviour | S | B-15, B-4 |
| B-17 | `top-awacs`: control and status words, sample stream out, clocking (U-5050) | L | B-5 |
| B-18 | Audio wiring to `top-audio`; CD audio mix | M | B-17, S-3 |
| B-19 | Video: mode registers, colour table, scan-out of 8-bit and 16-bit frames | L | B-2 |
| B-20 | Video: timing generator per output and the blanking interrupt (U-5040) | L | B-19, R-CLK |
| B-21 | Video: interlaced television path and convolution filter (U-5041) | M | B-20 |
| B-22 | Flash storage: command set, persistence file (U-5080) | M | B-2 |
| B-23 | Absent devices: floppy controller, expansion connector, external SCSI | S | B-2 |
| B-24 | Reset and power sequencing | S | B-3, B-9 |
| B-25 | Board state, savestate chunks, schema rows (guardian assigns ids) | M | B-3..B-22 |
| B-26 | Board-level bus observation for the debugger | M | B-2 |

### Phase M: machine and boot (14)

| Id | Ticket | Size | Deps |
|---|---|---|---|
| M-1 | `top-machine-pippin` crate: assembly, slots, kernel interface | L | B-1, C-1 |
| M-2 | Time domain, scheduler deadlines, device stepping (K8) | M | M-1, R-CLK |
| M-3 | Firmware rows by SHA-1 and revision choice (K9) | M | R-ROM |
| M-4 | Boot milestone 1: reset vector to the first device probe | L | C-1..C-20, B-3 |
| M-5 | Boot milestone 2: RAM sizing, ROM checksum, 68k emulator running | L | M-4 |
| M-6 | Boot milestone 3: Cuda and ADB initialised, video mode set, first picture | L | M-5, B-12, B-19 |
| M-7 | Boot milestone 4: SCSI probe, disc found, authentication result reported | L | M-6, S-5, S-6 |
| M-8 | Boot milestone 5: system software loaded from disc, launcher on screen | XL | M-7 |
| M-9 | Boot milestone 6: sound, pointer, flash saves | L | M-8, B-18, B-13, B-22 |
| M-10 | No-disc and refused-disc behaviour with clear messages (D6) | S | M-7 |
| M-11 | Savestates for the whole machine; rewind policy measured (K5, D14) | L | B-25 |
| M-12 | Movie and replay determinism check | M | M-11 |
| M-13 | Memory expansion option | S | M-5 |
| M-14 | Model differences (Atmark, @WORLD, KMP 2000) | M | M-8, R-ROM |

**G2 (go or no-go):** M-4 reached with the reference emulator's device trace
in agreement. If the board facts cannot be established, the Pippin stops
here and the shared crates remain.

### Phase P: product (13)

| Id | Ticket | Size | Deps |
|---|---|---|---|
| P-1 | Session and content: media identification with S-8, library entry | M | M-8, S-8 |
| P-2 | Desktop: sidebar entry, firmware and disc slots, options | M | P-1 |
| P-3 | Desktop: ADB ports and parts, pointer capture (K6) | M | P-2, B-13 |
| P-4 | Desktop: output choice and convolution switch (K10) | S | P-2, B-21 |
| P-5 | Locale strings for the family | S | P-2 |
| P-6 | Debugger: registers, disassembly, breakpoints, translation views (K7) | L | C-25, C-27 |
| P-7 | Debugger: device panels | M | P-6, B-26 |
| P-8 | Debugger: exception and interrupt trace | M | P-6 |
| P-9 | Debugger: Macintosh-aware views from documented structures | L | P-6 |
| P-10 | Compatibility page input for the family ([`docs/compatibility/pippin.md`](../../compatibility/pippin.md)) | S | R-LIB |
| P-11 | Achievements and cheats applicability note ([`achievements-and-cheats.md`](achievements-and-cheats.md)) | S | P-1 |
| P-12 | Persistent flash and parameter RAM files per machine | S | B-22, B-9 |
| P-13 | Acceptance set definition (by disc hash) and the frame-boundary comparison harness | M | M-9 |

### Phase X: speed and deferred hardware (8)

| Id | Ticket | Size | Deps |
|---|---|---|---|
| X-1 | Measure Exact: instructions per second, MMU cost, device cost | M | M-8 |
| X-2 | Play: decoded-block cache with invalidation | L | X-1 |
| X-3 | Play: translation cache | M | X-2 |
| X-4 | Play: idle loop detection | M | X-2 |
| X-5 | Play on the shared fast-CPU foundation (K2) | XL | K2 |
| X-6 | GeoPort modem on the shared line abstraction (K11) | L | B-15 |
| X-7 | Dock floppy drive and controller | L | B-23 |
| X-8 | Cache and pipeline timing refinement, if a title is shown to need it | L | X-1 |

Total: 8 + 7 + 27 + 9 + 26 + 14 + 13 + 8 = **112 tickets**. Shared (◆ or whole
shared phases): F (7), C (27), and 11 of S and B: **45**.

## Order

1. R-DOCS, R-REF, R-TESTS in parallel with F-1 and C-1..C-3 (no dependency on the board).
2. Phases F and C to the instruction corpus (C-26). This is useful without the Pippin.
3. G1. Then S and B in parallel threads, one chip per thread.
4. M-1..M-4, then G2.
5. M-5..M-9, then P, then X.

## Risks

1. **Board knowledge.** The memory map, interrupt numbers, DMA assignment and
   video registers are not established from documentation in this session.
   If the developer notes do not cover the Pippin-specific ASICs, the only
   source is a reference emulator, and its Pippin
   support may itself be incomplete. Mitigation: G1 and G2; the decode table
   never guesses.
2. **Speed.** A 66 MHz processor with an MMU, running a 68k emulator that
   runs much of the system software, under an exact interpreter. Full speed
   in Exact on the efficiency target is not expected; Play depends on K2.
3. **Value against cost.** About 67 Pippin-only tickets for a library of
   under a hundred titles and a ROM that few users hold. If the PowerPC core
   is not wanted for later consoles soon, this system should stay behind
   every other planned one.
4. **Firmware and media.** The catalogue has digests only. Checking the boot
   milestones requires a user-supplied ROM.
5. **Scope creep to "a Macintosh".** Every device here also exists in desktop
   models. The consoles-only rule holds: no ticket adds a machine model that
   is not a Pippin.
6. **Float determinism cost.** Soft-float on every FPU instruction is slow;
   the 68k emulator and QuickDraw are integer code, so the expected impact is
   small, but it is unmeasured.
7. **Unknown timing sensitivity.** D2 assumes nothing needs pipeline-exact
   timing. X-8 exists in case that is wrong.
