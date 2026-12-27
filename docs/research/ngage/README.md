<!-- SPDX-License-Identifier: MPL-2.0 -->
# Nokia N-Gage and N-Gage QD: inventory, the two models, and reuse

Research for a new family, slug `ngage`. Unknown range U-5300..U-5399.
The companion [plan](plan.md) turns this into decisions and tickets.

**Scope.** The 2003 N-Gage game deck (type NEM-4) and the 2004 N-Gage QD
(types RH-29 and RH-47), with game software on MMC cards. The later "N-Gage
2.0" service on other phones is out of scope. The phone functions (calls,
messaging, the application shell) are out of scope except where a game can
observe them.

**Provenance and clean room.** Documentation-class sources only: encyclopedia
pages, search-result excerpts of Nokia service manuals, a Nokia developer tip,
the ARM manuals, books on Symbian OS, emulator project documentation (README
and quick-start pages, never source) and one reverse-engineering write-up in
article form. No emulator source, no vendor source, no firmware listing and no
game binary was opened. **Two limits of this session, stated up front:**

1. The service-manual chapters, the Symbian documentation mirrors and the best
   article on the executable format refused automated fetches. What is cited
   from them comes from search excerpts and is marked `single-source`.
2. No fetched page printed the Symbian OS 6.1 executable layout. Section 4
   gives it from recall and marks it `recalled`; it is a lead to verify
   (U-5320), not a specification.

Confidence levels are those of [CLEAN-ROOM.md](../../process/CLEAN-ROOM.md),
plus `recalled` (the author's memory of a document that could not be opened in
this session) and `inferred` (derived here from cited facts).

## 1. Models and regions

| Model | Type | Year | Radio | What changes for a game | Confidence |
|---|---|---|---|---|---|
| N-Gage | NEM-4 | 2003 | GSM 900/1800/1900 | card slot under the battery (no hot swap); MP3 player, FM radio and USB present | `consensus` \[W1] |
| N-Gage QD | RH-29 | 2004 | GSM 900/1800 | hot-swap card slot on the lower edge; MP3, FM radio and USB removed | `consensus` \[W2], type code `single-source` \[SM3] |
| N-Gage QD (Americas) | RH-47 | 2004 | GSM 850/1900 | as RH-29 | `single-source` \[SM3] |
| N-Gage QD Silver Edition | (RH-29) | 2005 | as RH-29 | the two highlighted game keys (5 and 7) become ordinary keys | `consensus` \[W2] |

Nothing read says that the processor, the screen or the operating system
version differ between the two models (`inferred`; U-5304 asks). There is no
television standard: one screen, no NTSC/PAL split.

## 2. Hardware inventory

### 2.1 Processor and memory

| Part | Detail | Confidence |
|---|---|---|
| CPU core | ARM920T (ARMv4T: ARM and Thumb states, no ARMv5 instructions), 104 MHz | `consensus` \[W1]; not seen in a Nokia document |
| Engine ASIC | "UPP_WD2": processor, signal processor and digital logic in one part, described as the PDA version of the engine ASIC of Nokia's DCT4 generation | `single-source` \[SM1] |
| Power / interface ASIC | "UEM": power, charging, part of the external interfaces | `single-source` \[SM1] |
| Audio processor (NEM-4) | a separate "ADSP" part: MP3 decoding, the USB mass-storage function, control of the audio codec | `single-source` \[SM1] |
| RAM | 16 MiB, about 11 MiB free for applications | `single-source` (specification sites); U-5301 |
| Flash | three flash devices on the engine ASIC; sizes not found | `single-source` \[SM2]; U-5301 |
| User storage | about 3.4 MiB internal (drive C:) | `consensus` \[W2] |

### 2.2 Clock tree (exact rationals where known)

| Signal | Derivation | Rate | Confidence |
|---|---|---|---|
| Main oscillator | crystal, routed through the radio ASIC to the engine ASIC | 26 MHz | `single-source` \[SM2] |
| CPU clock | 26 MHz × 4 (the ratio is the only integer that gives the quoted rate; the PLL setting itself is not documented) | 104 MHz | `inferred`; U-5302 |
| Sleep clock | to the power ASIC | "32 kHz" (32,768 Hz is the usual part) | `single-source` \[SM2]; exact value U-5302 |
| ADSP / codec clock | separate oscillator (NEM-4) | 12 MHz | `single-source` \[SM2] |
| System tick | kernel timer | 64 Hz, period 1/64 s = 15,625 µs | `official` \[TIP] |
| Core cycles per tick | 104,000,000 / 64 | 1,625,000 exactly | `inferred` |

### 2.3 Video

- 2.1-inch TFT, 176 × 208 pixels, portrait, 4,096 colours, on both models
  (`consensus` \[W1]\[W2]).
- Software sees a 16-bit word per pixel with 4 bits each of red, green and
  blue in the low 12 bits ("0x0RGB"), display mode `EColor4K` (`recalled`,
  plus one developer report \[AAS], `single-source`).
- **There is no video chip in the console sense**: no tiles, no sprites, no
  scanline interrupts, no 3D hardware. Every game draws with the processor
  into a frame buffer. All 3D titles are software renderers (`inferred`).
- Refresh rate, the LCD controller and whether the panel has a tearing-effect
  signal: nothing public found (U-5300). No API of this OS version lets a
  game wait for vertical blank (`recalled`), so a game cannot synchronise to
  the panel in any case.

### 2.4 Audio

- The streaming API takes 16-bit PCM; on first-edition Series 60 phones the
  accepted formats are mono at 8 kHz or 16 kHz (`recalled`, U-5361). Buffers
  are queued by the client and a callback fires per buffer copied
  (`single-source` \[SDK-A], from later SDK documentation).
- NEM-4 has MP3 and FM radio through the ADSP part; the QD has neither
  (`consensus` \[W2]). Whether the QD keeps an ADSP part is not known (U-5304).

### 2.5 Keys

Direction pad on the left, twelve-key number pad on the right, two soft keys,
send, end, menu, clear and edit keys (`consensus` \[W2] for the layout,
`recalled` for the full list). NEM-4 has a separate confirm key and music /
radio keys; on the QD the pad presses in (`recalled`). Games receive key
events with a key code and a scan code through the window server
(`recalled`); the scan-code table per model is U-5305.

### 2.6 Media: the game card

- An MMC card with a FAT file system and a `System` folder at the root
  (`single-source` \[EKQ]; that page says FAT32, which is unusual for cards of
  16 to 64 MiB: U-5381).
- **Copy protection.** Three public facts, none of them a full description:
  1. Protected games check the card's identity: an emulator needs the MMC
     identifier of a real card for them (`single-source` \[EKQ]).
  2. A comparison of a retail image with a cracked one found a single
     executable changed; the crack neutralises a call into a system library
     named `NOKIAFC.DLL` and rewrites import entries. Another crack patched at
     run time and faked "MMC size, MMC ID" (`single-source` \[FITZ]).
  3. The 2003 crack decrypted the game on the card, which implies that at
     least part of a retail executable is stored encrypted
     (`single-source` \[REG]).
  What the library checks and how the decryption key is derived is not
  public: U-5380. **Consequence for media policy:** TopEmu runs unmodified
  card images identified by hash; the card image format must carry the card
  identity registers (CID, CSD) beside the sectors.

### 2.7 Interrupts, memory map, peripherals below the OS

**Nothing public at register level.** The service manuals are block-level
(part names, clocks, signal names). No memory map, no interrupt controller
description, no LCD or MMC controller registers and no datasheet of the engine
ASIC were found. No hardware-level emulator of this phone was found either
(section 8). This is the central fact of the plan.

## 3. Software platform

- Symbian OS 6.1 with Series 60 first edition on both models
  (`consensus` \[W1]). The kernel is the first-generation architecture, EKA1
  (`recalled`; \[SOSI] ch. 1 describes the generations).
- A game is not an executable program. In this OS generation a graphical
  application is a **polymorphic DLL** (`.app`) loaded by a system process;
  export ordinal 1 returns the application object and the UI framework drives
  it from there (`recalled`). So a game needs the application architecture,
  the control environment and the Series 60 UI framework to start at all.
- Executables are "E32 images" (section 4). They link to system DLLs **by
  ordinal only**: no names in the import tables.
- User code reaches the kernel through a software interrupt issued inside the
  user library, never directly (`recalled`; \[SOSI] ch. 5 documents the
  mechanism for the second-generation kernel only). **No public document
  lists the EKA1 call numbers** (U-5340).
- Services are servers reached by message passing: file server, window server,
  font and bitmap server, media server, socket server (`recalled`).
- Timing sources a game has: the 64 Hz tick (`official` \[TIP]: "accuracy of
  timers on EKA1 is 1/64th of a second"; the periodic timer class is built on
  the same tick), the home-time clock, and nothing finer. Timers and the tick
  count freeze in standby (`single-source` \[FAQ]).

## 4. The E32 image format (EKA1) — `recalled`, to verify

Symbian never published this format; public knowledge derives from its
conversion tool. A 2005 article states the header is 0x7C bytes and that the
CPU field holds 0x1000 for x86 and 0x2000 for ARM (`single-source` \[VB]).
The layout below is recalled and unverified (U-5320). All fields are
little-endian 32-bit unless noted.

| Offset | Field | Meaning |
|---|---|---|
| 0x00 | UID 1 | 0x1000007A executable, 0x10000079 DLL |
| 0x04 | UID 2 | kind (0x100039CE: application) |
| 0x08 | UID 3 | identity of the program |
| 0x0C | UID checksum | U-5323 for the algorithm |
| 0x10 | signature | the bytes `EPOC` |
| 0x14 | CPU | 0x1000 x86, 0x2000 ARM, 0x4000 M·CORE |
| 0x18 | code checksum | |
| 0x1C | data checksum | |
| 0x20 | tool version | major (8), minor (8), build (16) |
| 0x24 | time | 64-bit |
| 0x2C | flags | bit 0 DLL; bit 1 no entry-point calls; bit 2 fixed address (U-5321) |
| 0x30 | code size | text + import address table + export directory |
| 0x34 | data size | initialised data |
| 0x38, 0x3C | heap minimum, heap maximum | |
| 0x40 | stack size | |
| 0x44 | BSS size | |
| 0x48 | entry point | offset in the code section |
| 0x4C, 0x50 | code base, data base | linked addresses |
| 0x54 | DLL reference count | number of imported DLLs |
| 0x58, 0x5C | export directory offset, count | ordinal N is entry N−1 |
| 0x60 | text size | the import address table starts here in the code section |
| 0x64, 0x68 | code offset, data offset | file offsets |
| 0x6C | import offset | file offset |
| 0x70, 0x74 | code relocation offset, data relocation offset | file offsets |
| 0x78 | priority | process priority |

Import section: a size word, then per DLL a name offset (the name carries the
DLL's third UID in brackets), an import count and the list. Each slot of the
import address table holds an ordinal that the loader replaces with an
address. Relocation section: size, count, then blocks of (page offset, block
size, 16-bit entries with a 4-bit type and a 12-bit offset); types 1 text,
2 data, 3 inferred from the value (U-5322). Images of this OS version are not
compressed (`recalled`).

## 5. The two models, answered for this machine

### 5.1 Model 1: emulate the phone and boot the firmware

Public knowledge stops at the block diagram (2.7). To boot the firmware one
needs the engine ASIC's interrupt controller, timers, memory controller, LCD
interface, MMC interface, keypad matrix, the power ASIC protocol and enough
of the radio and signal-processor interface for the phone software not to
stop. None of that is documented, and no emulator has done it. It would have
to be recovered from the firmware itself, which is a reverse-engineering
project of its own. Our clean-room rule allows it: whoever reads the firmware
may implement, and copies nothing. **Verdict: a research item with no promise.** The
processor core it needs (ARM920T with MMU and CP15) is the same one model 2
uses, so nothing built for model 2 is wasted.

### 5.2 Model 2: exact ARM interpreter plus a re-implemented OS

Model 2 is not one design: the boundary can sit in two places.

| | Boundary K: kernel and servers | Boundary L: library exports |
|---|---|---|
| What is ours | the kernel executive, the loader, the servers (file, window, font and bitmap, media, sockets) | every function a game imports, in native code |
| What stays original | the user-side system DLLs (user library, client libraries, UI framework) run as ARM code from the owner's phone image | nothing |
| Needs the phone's system image | yes, by hash | no |
| Interface size | executive calls + server message protocols: hundreds | exported ordinals: tens of thousands in total, of which the library uses an unknown part (5.5) |
| Interface documentation | **not public** (U-5340, U-5360) | names are public (SDK), ordinal numbers come from the SDK's frozen definition files |
| Bit-exactness of library code (maths, random numbers, formatting, client-side drawing) | automatic: it is the original code | has to be rebuilt function by function |
| Time spent in library code | counted naturally on the interpreter | zero unless each call gets a cost model |

The one mature emulator works at boundary K and requires the phone's ROM
image (`single-source` \[EK]\[EKQ]); the one attempt at a pure library
boundary stopped at "a few system functions" (`single-source` \[NG]).

### 5.3 What a game can observe about time

1. **The 64 Hz tick** and everything built on it (sleep, periodic timers,
   tick count, home time). Model 2 reproduces these exactly: they are numbers
   in our kernel.
2. **How much work fits between two ticks.** There is no vertical-blank
   synchronisation, so games either pace themselves by the tick or run as
   fast as the processor allows. For the second kind **the frame rate is the
   processor budget**: 1,625,000 core cycles per tick. Keeping the original
   speed and the original slowdowns needs a cycle cost for (a) every guest
   instruction and (b) every service the guest does not execute itself.
3. **Order of events** between threads, active objects, key events, audio
   buffer callbacks and timer completions. This is scheduler policy and must
   be deterministic and as close to the original as documented.
4. **Not observable:** the panel refresh (no API), raster position, bus
   cycles, interrupts, cache state by direct inspection.

How exact can (2) be? Instruction cycle counts of the core are official
\[TRM9]. The cache geometry is official \[TRM920]. Three things are not
known: the cache-miss penalty (memory and bus timing of this phone), the
speed of code executed in place from flash, and the cost of the kernel and
server work that model 2 replaces (U-5303, U-5341). So the cycle budget can
be **calibrated**, not derived: this machine can be deterministic and
faithful in speed to a stated tolerance, but it cannot honestly claim
cycle exactness. The integrity modes must say so (plan, D9).

### 5.4 What must be bit-exact

| Component | Why | Boundary K | Boundary L |
|---|---|---|---|
| ARM and Thumb instruction semantics | everything | ours (shared core) | ours |
| User-library arithmetic: 64-bit integers, software floating point, the maths functions, the pseudo-random generator | game logic and replays depend on the exact values | original code | must be rebuilt bit-exact |
| Text formatting, descriptors, collections | save files, score strings | original code | must be rebuilt |
| Client-side drawing into bitmaps and the screen (blits, colour conversion, text with the system fonts) | the picture | original code + system fonts | must be rebuilt; fonts still needed |
| Bitmap file decoding | the picture | original code (client side) or ours (server side) | ours |
| Audio mixing and sample-rate handling in the media server | the sound | ours | ours |
| Heap addresses returned by allocation | only through bugs | original allocator over our chunks | ours |
| File system contents and error codes | saves, protection | ours | ours |
| Scheduler order | determinism, races | ours | ours |

### 5.5 How big the DLL surface is

**Not counted in this session, and no public count exists** (searched: SDK
documentation mirrors, books' tables of contents, articles). The honest
numbers available are orders of magnitude from recall: the user library
exports on the order of two thousand ordinals, the UI framework libraries
several thousand each (`recalled`, low). What matters is not the size of the
libraries but the set the 58 titles import, and that can be measured as data,
without reading any code: every E32 image lists, per DLL, the ordinals it
imports. The census (plan ticket R-05) parses the import sections of the
library and of the system image and reports, per DLL, distinct ordinals used
and titles using them; the system image gives the export counts. The loader
structures of phase 3 are what the census runs on.

Typical imports, as a lead (`recalled`): user library, file server client,
window server client, font and bitmap client, graphics device interfaces,
control environment, UI framework, application architecture, stream store,
media client (audio stream), the C standard library port, and for
multiplayer the socket server client and Bluetooth.

### 5.6 What is lost with model 2 — and can both exist?

Lost at boundary K: boot and the application shell; the phone (calls and
messages interrupting a game); real kernel and server timing (5.3); defects
of the original kernel or servers a title might lean on; the radio (online
service). Lost in addition at boundary L: the original library code and its
timing. **Both models can exist** because they share the processor, the
loader, the card and the device parts; the plan keeps the hardware crate
separate from the OS crate so that a later firmware-booting machine is a new
assembly, not a rewrite.

## 6. ARM920T against `top-arm`

`crates/top-arm` implements the ARM7TDMI (ARMv4T) and the ARM60 (ARMv3). The
ARM920T is an ARM9TDMI core (same ARMv4T instruction set) with caches, an MMU
and CP15 \[TRM920]. Delta:

| Item | Needed for | Source |
|---|---|---|
| Instruction set | nothing new: ARMv4T | \[TRM9] |
| Cycle counts of the five-stage pipeline (single-cycle loads and stores, load-use interlock, different multiply and load-multiple timing) | speed fidelity | \[TRM9] instruction cycle times; values `recalled`, U-5310 |
| Abort model: base-restored on ARM9TDMI; precise data and prefetch aborts delivered to the OS | a faulting game must die the way it did (panic), and model 1 | \[TRM9]; today `Bus::cycle_checked` reports a fault, U-1462 |
| CP15: ID, cache type, control, translation table base, domain access, fault status, fault address, cache and TLB operations, lockdown, process ID | model 1; at boundary K user code cannot touch it (privileged) | \[TRM920] ch. 2 |
| MMU: two-level tables, 1 MiB sections, 64 KiB / 4 KiB / 1 KiB pages, 16 domains, access permissions | model 1; at boundary K our kernel can use a software address space | \[TRM920] ch. 3 |
| Caches: 16 KiB + 16 KiB, 64-way, 32-byte lines (so 8 sets), write buffer | time model only | \[TRM920] ch. 4 |
| Coprocessor instruction dispatch (MRC/MCR reach CP15) | CP15 | The machine can forward `Bus::coprocessor` to [the ARM920T register file](../../../crates/top-arm/src/arm920t/cp15.rs) |
| A way to stop on SWI before the vector is taken | the executive-call dispatch of model 2 | [ARM920T trap port](../../../crates/top-arm/src/trap.rs), ADR-0072 §5 |

## 7. What TopEmu already has, and what is new

Reused: `top-arm` (ARMv4T interpreter, ARM and Thumb), `top-bus`,
`top-state` (savestate derive), `top-time`, `top-audio` (PCM out),
`top-core` (machine interface), the canonical-image rule (pixel codes, not
colours: a 12-bit code per pixel here), the machine-crate pattern of
`top-machine-a8`, and the FAT knowledge inside the PC-FX backup code
(`crates/top-core/src/pcfx/backup.rs`, to be judged for extraction).

New: the ARM920T additions (section 6); the E32 loader; an OS personality
(kernel objects, executive dispatch, servers); the MMC card as a medium with
identity registers; a system-package importer; a FAT file system component;
the Bluetooth link between two machines on the bench.

## 8. Reference emulator candidates

| Name | Licence | Approach | Trusted for |
|---|---|---|---|
| EKA2L1 | GPL-3.0 (`single-source`) | kernel and servers re-implemented, system libraries from the phone ROM | the reference: the only one that runs the library; behaviour of the kernel and server protocols; read to learn, never copied |
| NGEmu | Apache-2.0 | library-level, a few functions; archived 2024 | nothing beyond confirming the approach is expensive |

No hardware-level emulator and no MAME driver for this phone were found.

**The open-sourced Symbian platform (2009–2010)** is Eclipse Public License
1.0 (`single-source` \[OSN]). It covers the second-generation kernel and the
9.x-line platform; nothing found says OS 6.1 or the EKA1 kernel was ever
released. Its source was **not read** in this session. Under the project
rule for vendor source, anyone may read it later as evidence (the
licence allows reading and redistribution; whoever reads it may implement,
and no code is copied), with the caveat that protocols may have changed
between 6.1 and 9.x.

## 9. Test software

No public test suite for this OS generation was found. The practical route is
our own test applications built with the community toolchain for this deck
(`recalled`: it exists and a current SDL release targets the deck; licence
and state to be confirmed by ticket R-07), run on a real phone by a volunteer
and on the emulator.

## 10. Firmware

Required at boundary K: the phone's system image (drive Z:), supplied by the
owner and identified by SHA-1 (none known to this note; the reference
emulator's documentation says a dump of a real device is used \[EKQ]). No
free replacement exists. A free system package is conceivable only at
boundary L and only for homebrew.

## 11. Library

58 titles on game cards (`consensus` \[W1]). Multiplayer over Bluetooth and
an online service over the phone network on some titles \[W1]. No title
needs hardware beyond the deck; all 3D is software.

## 12. Open questions (unknowns filed with this note are marked ●)

| U | Question |
|---|---|
| U-5300 ● | Panel refresh rate, and whether updates tear |
| U-5301 | RAM size, free heap at game start, flash sizes |
| U-5302 | PLL ratio and exact sleep-clock value |
| U-5303 ● | Cache-miss penalty and flash execute-in-place speed (the cycle budget) |
| U-5304 | Hardware differences between NEM-4 and the QD that a game can see |
| U-5305 | Scan codes of every key per model |
| U-5310 | First-hand check of the ARM9TDMI cycle counts |
| U-5320 ● | The EKA1 E32 header and section layouts, verified against the tool documentation and sample images by hash |
| U-5321, U-5322, U-5323 | Flag bits; relocation types; UID checksum algorithm |
| U-5340 ● | EKA1 executive call numbers and argument conventions |
| U-5341 | Scheduler time slice and the cost of kernel and server work |
| U-5360 | Server message protocols of OS 6.1 (file, window, font and bitmap, media) |
| U-5361 | Audio stream formats and callback cadence |
| U-5380 ● | What the card protection checks and how the retail executable is decrypted |
| U-5381 | File system type and geometry of retail cards |
| U-5390 ● | The imported-ordinal census of the library |

## References

- \[W1] Wikipedia, "N-Gage (device)", infobox and sections Design, Game library. <https://en.wikipedia.org/wiki/N-Gage_(device)>
- \[W2] Wikipedia, "N-Gage QD", infobox and sections Revision, Design, Software and features. <https://en.wikipedia.org/wiki/N-Gage_QD>
- \[SM1] Nokia Customer Care, NEM-4 service manual, chapter 7 "Baseband" (Issue 2, 09/2004); search excerpt only. <https://manualmachine.com/nokia/ngage/201599-service-manual-07-nem-4-baseband>
- \[SM2] Nokia Customer Care, NEM-4 service manual, chapter 6 "Troubleshooting"; search excerpt only. <https://manualmachine.com/nokia/ngage/201601-service-manual-06-nem-4-troubleshooting>
- \[SM3] Nokia Customer Care, RH-29 and RH-47 service manual titles; not fetched. <https://manualmachine.com/nokia/ngageqda/201612-service-manual-06-rh47-bb>
- \[TIP] Nokia, "Tip of the Month: Timer Issues and Tips", v1.0, 15 June 2005 (repost). <https://cnblogs.com/zziss/articles/1639626.html>
- \[FAQ] Symbian developer FAQ 1302 on timers in standby; search excerpt only.
- \[AAS] All About Symbian forum, thread 10789 (frame buffer access on a sister phone). <https://allaboutsymbian.com/forum/thread/10789/>
- \[SDK-A] Symbian developer library, audio output stream class reference (later OS version). <https://www.akawolf.org/documentation/sdk/GUID-B87C8F92-9737-3636-9800-BA267A1DCA6D.html>
- \[EK] EKA2L1 project README. <https://github.com/EKA2L1/EKA2L1>
- \[EKQ] EKA2L1 documentation, N-Gage quick start. <https://eka2l1.github.io/quickstart/ngage>
- \[NG] NGEmu project README. <https://github.com/NGEmu/NGEmu>
- \[FITZ] M. Fitzmayer, "N-Gage copy protection analysis", 17 February 2021. <https://mupf.dev/ngage-copy-protection-analysis.html>
- \[REG] The Register, "Nokia N-Gage cracked", 12 November 2003; search excerpt only. <https://www.theregister.co.uk/2003/11/12/nokia_ngage_cracked/>
- \[VB] Virus Bulletin, September 2005, article on Symbian OS malware (executable header size and CPU field); search excerpt only.
- \[OSN] OSnews, "Symbian Foundation Opens Symbian Kernel Source Code", 21 October 2009. <https://www.osnews.com/story/22387/Symbian_Foundation_Opens_Symbian_Kernel_Source_Code>
- \[SOSI] J. Sales et al., "Symbian OS Internals: Real-time Kernel Programming", Wiley, 2005: ch. 1 (kernel generations), ch. 5 (executive calls, second-generation kernel), ch. 7 (memory models), ch. 10 (the loader). Not opened in this session.
- \[TRM920] ARM Ltd, "ARM920T Technical Reference Manual", ARM DDI 0151C: ch. 2 (CP15), ch. 3 (MMU), ch. 4 (caches). Not opened in this session; values `recalled`.
- \[TRM9] ARM Ltd, "ARM9TDMI Technical Reference Manual", ARM DDI 0180A: instruction cycle times, abort model. Not opened in this session.
