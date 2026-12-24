<!-- SPDX-License-Identifier: MPL-2.0 -->
# Zeebo: hardware and platform research

- **Date:** 2026-12-23
- **Status:** research note for a system that has no code yet. The plan built on it is [plan.md](plan.md).
- **Scope:** the Zeebo console (2009, Brazil and Mexico), its system software as seen by a game, and the state of preservation. No phone that shares the chipset is in scope.
- **Unknown range:** U-5400..U-5499.

**Provenance.** Written from documentation-class sources only: the platform holder's developer guide, the public BREW SDK documentation, Khronos specifications, ARM manuals, press and encyclopedia articles. The author did not open the source code of any emulator, any vendor source, a disassembly of the firmware, or any game or firmware image. Reference [ZDG] is a developer guide that carries a "confidential and proprietary" notice of a company that no longer operates; a copy is publicly hosted. It is documentation, not code; this note states its facts in our own words and reproduces none of its text or figures. Whether the project wants to keep citing it is an owner decision recorded as open question Q1. This note was written inside a time-boxed session: a row marked `recalled` has a named source that was not re-read in this session and must be checked before code depends on it.

Confidence levels follow [CLEAN-ROOM.md](../../process/CLEAN-ROOM.md): `official` (manufacturer or platform-holder document), `consensus` (several independent secondary sources agree), `secondary` (one secondary source), `recalled` (see above), `unknown`.

## References

| # | Source |
| --- | --- |
| ZDG | Zeebo Inc., *Zeebo Developer Guide*, version 0.97 (covers system software 1.0). Sections cited by number: 1.2 scope, 2.1 technical specifications, 2.2 user interface, 2.3 game file size, 3.1 hardware architecture, 3.2 software architecture, 4 operating system overview, 5.1 file system, heap and stack, 6 input, 7 3D graphics, 8 optimisation, 9 audio, 10 system library, 11 additional requirements (11.9 known issues), appendix A (supported BREW interfaces), appendix B (supported OpenGL ES functions). |
| BREW | Qualcomm, *BREW SDK 4.0.x API Reference* and *BREW Programming Concepts* (public SDK documentation): applet and module model, `AEEMod_Load`, `IModule`, `IApplet`, `IShell`, event codes, key codes, MIF editor guide. Not re-read in this session: every claim from it is `recalled`. |
| ES10 | Khronos Group, *OpenGL ES Common/Common-Lite Profile Specification*, version 1.0.02. |
| ES11 | Khronos Group, *OpenGL ES Common/Common-Lite Profile Specification*, version 1.1.12 (full specification), and the extension registry entries `OES_draw_texture`, `OES_matrix_palette`, `OES_point_sprite`, `OES_point_size_array`. |
| EGL | Khronos Group, *EGL 1.0 / 1.1 Specification* (native platform graphics interface). |
| TRM1136 | ARM Ltd, *ARM1136JF-S and ARM1136J-S Technical Reference Manual* (DDI 0211): programmer's model, CP15 system control coprocessor, cycle timings. |
| ARMARM | ARM Ltd, *ARM Architecture Reference Manual* (DDI 0100I, the ARMv6 edition): parts A (instruction set, including the ARMv5TE and ARMv6 additions), B (memory and system architectures), C (VFP). |
| WP-Z | Wikipedia, "Zeebo": <https://en.wikipedia.org/wiki/Zeebo> (dates, prices, ports, controllers, end of service). |
| WP-B | Wikipedia, "Binary Runtime Environment for Wireless": <https://en.wikipedia.org/wiki/Binary_Runtime_Environment_for_Wireless> (version history, signing levels, file kinds). |
| PRESS-1 | Engadget, "Zeebo, a Latin American console from the Wii era, is getting an emulator" (2023): <https://www.engadget.com/zeebo-a-latin-american-console-from-the-wii-era-is-getting-an-emulator-202555511.html> |
| PRESS-2 | Time Extension, "Zeebo emulator makes 'lost' … games playable again" (May 2024): <https://www.timeextension.com/news/2024/05/zeebo-emulator-makes-lost-double-dragon-and-crash-bandicoot-games-playable-again> |
| PRESS-3 | The Register, GDC 2009 launch coverage: <https://www.theregister.com/2009/03/23/gdc09_zeebo_launch/> (same processor family as contemporary phones). |
| ITU | ITU-R BT.470 / BT.1700 (System M with NTSC and with PAL colour): line and field rates, subcarrier frequencies. |

## 1. Models and regions

One hardware model was found, sold in Brazil (limited launch 2009-05-25, national distribution from December 2009) and in Mexico (November 2009), on two mobile carriers. The service ended on 2011-09-30 after an announcement in May 2011 [WP-Z] (`secondary`). No hardware revision list was found (`unknown`, Q8). The two regions differ in the pre-installed content and in the storefront, not in documented hardware [WP-Z] (`secondary`).

The video output is 525-line, 60000/1001 Hz in both regions; only the colour encoding differs (PAL-M in Brazil, NTSC in Mexico) [ZDG 3.1.6] (`official`). The frame an application draws is the same in both.

## 2. Hardware inventory

### 2.1 Chipset and processors

| Item | Value | Confidence |
| --- | --- | --- |
| Chipset | Qualcomm MSM7201A baseband and application processor, RTR6280 radio transceiver, PM7540 power management | official [ZDG 2.1] |
| Application processor | ARM11 core at 528 MHz; applications, the graphics driver and the display control run here | official [ZDG 2.1, 3.1] |
| Exact core | ARM1136EJ-S class (ARMv6, Thumb, Jazelle, DSP extensions, **no VFP**) | `recalled` for the part name; the absence of hardware floating point is official: the guide says floating-point math is not hardware accelerated and is emulated in software [ZDG 3.2.2]. Core revision (r0 or r1, i.e. with or without the ARMv6K additions): `unknown`, U-5401 |
| Application DSP | QDSP5: audio decoding and synthesis, and "some 3D features" | official [ZDG 2.1, 3.1]; which 3D features: `unknown` |
| Modem processor | ARM9 core with a QDSP4, inside the same chip, dedicated to the modem | official [ZDG 2.1, 3.1] |
| Graphics | Adreno 130 core (2D and 3D), plus the Mobile Display Processor (MDP) that moves a finished frame buffer to the TV encoder | official [ZDG 2.1, 3.1] |
| System bus | 32-bit, 133 MHz; two AXI data buses mastered by the ARM11 and by the graphics core; a slower AHB path for GPU status and ring-buffer pointers | official [ZDG 3.1, 3.1.4] |

The guardian's starting note says "ARM11 with VFP". For this chip that is wrong on the evidence above: games are built soft-float and the platform holder tells developers to use s15.16 fixed point [ZDG 3.2.2]. VFP is therefore not on the critical path (D4 of the plan).

### 2.2 Memory

| Item | Value | Confidence |
| --- | --- | --- |
| Main RAM | 128 MB DDR on the EBI-1 bus (16/32-bit wide, 133 MHz) | official [ZDG 2.1, 3.1] |
| Stacked RAM | 32 MB DDR inside the chip package ("SMI"), 32-bit wide, 133 MHz | official [ZDG 3.1] |
| GPU local SRAM | three banks, 128 KB + 64 KB + 64 KB ("IMEM"): depth buffer, stencil, pixel-local buffers, triangle bin buffer, set-up FIFO | official [ZDG 3.1, 3.1.1] |
| Memory set aside for 3D | 2 MB of SMI and 6 MB of EBI in the described software | official [ZDG 3.1.1] |
| Flash | 1 GB NAND; the file system seen by applications is 1 GB shared by all installed content | official [ZDG 2.1, 5.1] |
| Application heap | at most 32 MB, shared with whatever else runs; the module binary is loaded whole into the heap before it starts | official [ZDG 5.1] |
| Application stack | 32 KB; a cooperative thread (`IThread`) can carry its own stack allocated from the heap | official [ZDG 5.1] |
| Save data | at most 64 KB per game, under a `udata` directory inside the game's own directory | official [ZDG 5.1, 11.3] |

The physical memory map of the chip (addresses of RAM, of the GPU registers, of the MDP) is not in any source read (`unknown`). At the boundary this plan chooses (section 5) no game sees it.

### 2.3 Clock tree

| Clock | Value | Confidence |
| --- | --- | --- |
| Application processor | 528 MHz | official [ZDG 2.1] |
| Reference oscillator | 19.2 MHz, so 528 MHz = 19.2 MHz × 55/2 | `recalled` (the usual reference of this chipset family); the PLL chain is `unknown`, U-5402 |
| Memory and system bus | "133 MHz" as printed; 528/4 = 132 MHz is the likely exact value | official for the nominal figure [ZDG 3.1]; exact ratio `unknown`, U-5402 |
| Dynamic clock and voltage scaling | present at system level and it affects the GPU | official [ZDG 3.1.5]; steps `unknown` |
| TV line rate | 4 500 000 / 286 Hz (15 734.27 Hz), 525 lines, field rate 60 000 / 1001 Hz | official standard [ITU] |
| Colour subcarrier, NTSC | 315 / 88 MHz (3 579 545.45 Hz) | official standard [ITU] |
| Colour subcarrier, PAL-M | 227.25 × line rate = 511 312 500 / 143 Hz (3 575 611.89 Hz) | official standard [ITU] |
| Millisecond clock seen by applications | `GETUPTIMEMS()` (uptime) and `GETTIMEMS()` (time of day); the first is the one to use for pacing because the second "takes a few more milliseconds" | official [ZDG 11.9]; source and granularity of the tick `unknown`, U-5460 |

### 2.4 Video

| Item | Value | Confidence |
| --- | --- | --- |
| Output | composite video on RCA, PAL-M and NTSC, plus stereo audio | official [ZDG 2.1] |
| Application surface | 640 × 480, 4:3; the MDP resamples it to the TV signal | official [ZDG 2.1, 3.1.6, 11.2] |
| Colour buffer | 16-bit RGB 5:6:5, double buffered | official [ZDG 7.1.1, 7.4.1] |
| Depth and stencil | 16-bit depth, 4-bit stencil, both optional per surface | official [ZDG 7.1.1, 7.4.1] |
| Surface scaling | an EGL window surface can be given source and destination rectangles and is scaled while it is posted (`QUALCOMM_surface_scale`): games render below 640 × 480 and let the display path scale | official [ZDG 8.3] |
| Frame pacing | "more than 30 frames per second" is possible; a published known issue tells games to hold the frame rate at or below 35 per second to avoid flicker on the video output; there is no native synchronisation between 2D and 3D on this chip | official [ZDG 3.1.6, 11.9, 7.1.2] |
| Post | the MDP moves the buffer to the display when the GPU signals that a frame is ready | official [ZDG 3.1]; whether the post waits for a field boundary, and what a viewer sees when it does not: `unknown`, U-5430 |
| Safe area | 4 to 8 pixels on each edge | official [ZDG 3.1.6, 11.2] |

There are no video "modes" in the console sense: no line interrupts, no palette registers, no raster position an application can read. The frame is a finished 640 × 480 (or scaled) image.

### 2.5 The graphics core as seen through OpenGL ES

| Item | Value | Confidence |
| --- | --- | --- |
| API level | OpenGL ES 1.0 Common profile, plus most of 1.1 exposed as extensions; Common-Lite also offered; state queries only partly present | official [ZDG 2.1, 7.4] |
| Extensions present | vertex buffer objects, draw texture, matrix palette (two matrices per vertex), point size array, point sprites, texture environment combine and dot3, texture environment crossbar, multitexture, compressed textures in the vendor's format, surface scale | official [ZDG 7.2, 7.1.3, 7.4.1, 8.2, 8.3] |
| Extensions absent | automatic mipmap generation, matrix get, point parameters, render to texture, user clip planes | official [ZDG 7.2] |
| Texture units | 2; with two textures only nearest and bilinear filtering; trilinear only with one texture and at a large cost | official [ZDG 7.1.3, 7.4.1] |
| Texture size | up to 1024 × 1024, power of two, 10 mipmap levels, per-pixel level of detail | official [ZDG 7.1.3, 7.4.1] |
| Fog | computed per vertex and interpolated | official [ZDG 7.1.5] |
| Clipping | trivial rejection in hardware, clipping against the frustum in software (driver) | official [ZDG 7.4.1] |
| Architecture | binning (the frame is split into bins that fit the 256 KB local memory) fed by a command ring buffer in system memory | official [ZDG 3.1.3, 3.1.4] |
| Pixel pipe | "32-bit precision", dithering, logic operations, alpha test, scissor, blending | official [ZDG 7.4.1] |
| Fixed point | `GLfixed` is s15.16 | official [ZDG 3.2.2] |
| EGL | one context only; one 3D application at a time | official [ZDG 7.4.2] |
| Rasterisation rules below the specification (sub-pixel bits, the dither matrix, how level of detail is rounded, the order of 5:6:5 truncation and blending, the texture decompressor's rounding) | not documented | `unknown`, U-5431 |
| Register-level interface and command stream | not documented publicly | `unknown`; out of scope at the chosen boundary |

### 2.6 Audio

| Item | Value | Confidence |
| --- | --- | --- |
| Formats | MIDI (72-voice polyphony, 512 kB wavetable, 44 kHz), MP3, linear PCM mono or stereo, IMA ADPCM at 8, 16 or 32 kHz, the CMX container and its PMD files, QCELP speech | official [ZDG 2.1, 9.4] |
| Concurrency | four MIDI or PMD objects (72 voices in total) plus four ADPCM, QCELP or PCM objects; MP3 has restrictions with simultaneous audio; a documented decoder allocation rule decides who loses when resources run out | official [ZDG 9.2, 9.4] |
| 3D audio | positional audio, roll-off, reverberation and Doppler through a vendor interface | official [ZDG 9.3] |
| Where it runs | the application DSP | official [ZDG 3.1] |
| Output | stereo analogue on RCA | official [ZDG 2.1] |
| Sample-exact behaviour (the synthesiser's wavetable, envelopes, the mixer's rate conversion, the reverb) | firmware of the DSP, not documented | `unknown`, U-5440 |

### 2.7 Controllers and peripherals

| Device | Facts | Confidence |
| --- | --- | --- |
| Gamepad | USB HID: one directional pad, two analogue sticks (each also a button), four face buttons numbered 1 to 4, two triggers, one Home button (short press pauses, a press over 3 s asks to leave the game) | official [ZDG 2.2, 6.1] |
| Access from a game | the `IHID` and `IHIDDevice` interfaces with `ISignal` notifications: button events, axis events, device arrival and removal, rumble, exclusive access; or default handling, where the system turns the pad into ordinary key events | official [ZDG 6.2, 6.3] |
| Default key mapping | pad directions → the four arrow key codes; Start → select; Back and Home → clear; stick presses → the two soft keys; face buttons 1..4 → four gamepad key codes; shoulders → gamepad codes 5, 6 and two more | official [ZDG 6.3.7, 6.4] |
| Power button | sends the "end" key release to the running game, which is expected to quit | official [ZDG 11.8] |
| Motion controller | a wand with an accelerometer sold in Brazil | secondary [WP-Z]; its HID report: `unknown`, U-5470 |
| Keyboard | USB keyboard; a virtual keyboard exists in the system library | official [ZDG 6.2, 10.2] |
| Other ports | three USB host ports, one USB device port for service and developers, an SD card slot (used to side-load content on development units) | official [ZDG 2.1, 11.7] |
| Modem | quad-band GSM/EDGE and tri-band UMTS/HSPA; all content delivery went through it | official [ZDG 2.1] |

### 2.8 Interrupts and low-level map

Not documented in any source read, and not visible to an application: an applet receives events and callbacks, never an interrupt. See section 5 for why this note does not chase them.

## 3. Software platform

| Item | Facts | Confidence |
| --- | --- | --- |
| Operating environment | Qualcomm BREW 4.0.2 (4.0.3 SDK also usable) | official [ZDG 1.2, 2.1] |
| Application form | a BREW module: a native ARM binary (`.mod`), a module information file (`.mif`) that declares class identifiers, privileges and names, optional resource files (`.bar`), and a signature file (`.sig`) | consensus [BREW][WP-B]; byte layouts `recalled` or `unknown`, U-5410, U-5411 |
| Entry | the loader calls the module's first function (`AEEMod_Load`) with the shell and a helper table; it returns an `IModule`; the shell then asks that module to create the applet class named in the MIF and delivers events to the applet's `HandleEvent` | `recalled` [BREW] |
| Calling convention | every service is an interface: a pointer to an object whose first word points to a table of function pointers; the first two slots are always add-reference and release | `recalled` [BREW] |
| Scheduling | one thread of control for all applets, cooperative: an event handler must return quickly; long work is done with timers, with `ISHELL_Resume` callbacks or with `IThread`, which is itself built on callbacks; an application that holds the processor too long is taken for crashed and the platform resets | official [ZDG 4.5] |
| Timers | millisecond resolution; 0 and 1 ms are valid | official [ZDG 4.4] |
| Life cycle events | start, stop, suspend and resume; on suspend a game must release every HID object and create them again on resume | official [ZDG 4.2, 11.9] |
| Graphics binding | two interfaces (`IEGL`, `IGL`) wrap EGL and OpenGL ES; the SDK ships small C wrappers that are compiled into each game and turn the standard C function names into calls through those interfaces | official [ZDG 7.3] |
| Interface inventory | appendix A lists about 130 interfaces with a required / not supported flag: shell, file and file manager, display and bitmaps, 2D renderer, media and sound, HID, sockets and web, database, cipher and hash, SMS, licence, and more | official [ZDG appendix A] |
| OpenGL ES inventory | appendix B lists every function with its 1.0 / 1.1 / supported flags | official [ZDG appendix B] |
| Storage layout | each game lives in its own directory under a module root, with its save data in a `udata` subdirectory | official [ZDG 11.3] |
| Game size | 8 MB, 25 MB or (rarely) 50 MB ceilings by price tier | official [ZDG 2.3] |
| Toolchain | ARM RealView 2.2 or later | official [ZDG 11.1]; ARM or Thumb per game and the float ABI: `unknown`, U-5400 |
| Processor mode and address space an applet runs in | not stated in the guide | `unknown`, U-5400 |
| Signing | two levels exist on BREW: a developer signature and a "tested" signature; handsets have a test mode; test signatures are bound to a device identifier | secondary [WP-B]; what this console checks at start, and whether the licence interface gates play: `unknown`, U-5412 |

## 4. What a game can observe about time

This is the evidence behind the owner's question (section 5).

1. **A millisecond clock.** Uptime and time of day in milliseconds [ZDG 11.9]. No finer clock is offered by the documented interfaces. The ARM1136 has a cycle counter in its system coprocessor, but user-mode access to it is off unless privileged code enables it [TRM1136] (`recalled`); nothing read says the platform enables it.
2. **Timer and callback order.** Timers fire through the single cooperative event loop [ZDG 4.4, 4.5]. A game sees the order in which its callbacks run and the millisecond stamp when each runs. It cannot see pre-emption, because there is none inside the application context.
3. **How long its own code took**, as a difference of two millisecond stamps. This is where processor speed shows: a game that measures a frame and scales its simulation by the elapsed time behaves differently if the emulated processor is faster or slower than 528 MHz with its caches and bus.
4. **The duration of system calls**: a file read, a texture upload, a buffer swap. On the console these depend on NAND speed, on the bus (the guide calls vertex transfer over the bus a bottleneck [ZDG 8.1]) and on the binning GPU. None is documented in numbers.
5. **The watchdog**: holding the processor too long resets the platform [ZDG 4.5]. The limit is not given (`unknown`, U-5461).
6. **Frame post.** Games are told to cap themselves at 35 frames per second [ZDG 11.9]; there is no documented vertical-sync event a game can wait on, and no 2D/3D synchronisation [ZDG 7.1.2].
7. **Asynchronous completion**: media playback status, HID signals, network replies arrive as callbacks at event-loop boundaries.

So the granularity a correct game can depend on is the millisecond and the event-loop turn, not the processor cycle and not the scan line.

## 5. The two models, answered for this machine

**Model 1: emulate the chipset and boot the system software.** Needs, in order: a NAND image of a console (boot loaders, the modem software, the BREW runtime and the system applets); the ARM1136 with its MMU, caches and coprocessor; the ARM9 modem processor and enough of the radio for the software to come up; both DSPs, whose instruction sets and firmware are not public; the Adreno 130 at register and command-stream level, which is not public; the MDP and TV encoder; NAND, USB host with HID, SD. Every item after the processors is undocumented in public sources. No emulator of this chipset at this level was found for any device.

**Model 2: run the applet's ARM code on an exact interpreter and re-implement the BREW interfaces and OpenGL ES.** Needs: the ARMv6 user-mode instruction set; a loader for the module and its information file; the interface tables (a few dozen interfaces carry games, about 130 exist [ZDG appendix A]); OpenGL ES 1.x and EGL; the media formats of section 2.6; a file system view; HID. Every one of these has a public specification or public developer documentation, except sample-exact audio synthesis and sub-specification rasterisation.

**What is lost with model 2, for this machine.**

| Lost | Evidence | Weight |
| --- | --- | --- |
| The system applets: the home screen, the store, settings, the screen saver | they are part of the firmware; model 2 runs games only | preservation loss, not a gameplay loss; a replacement shell is ours to write |
| Real durations of system calls and of rendering | section 4 items 3 and 4; no numbers are published | a time-scaled game runs at the right speed because it reads the millisecond clock; a game that assumes a fixed per-frame step runs as fast as we pace it. Pacing must be a documented, deterministic model |
| Pixel identity with the console | U-5431: the rules below the OpenGL ES specification are not documented | our exact software renderer is exact to the specification and to our own stated rules, not to the Adreno 130. Without hardware captures nobody can do better, in either model |
| Sample identity of synthesised music | U-5440 | MIDI and PMD music will sound like our synthesiser with our wavetable, not like the console; PCM, ADPCM and MP3 are specified formats and can be exact to their specifications |
| Bugs and limits of the real runtime that a game leans on (heap layout, handle values, error codes in odd cases, the order of events) | no test suite exists | found title by title; each one becomes a numbered quirk in the interface that owns it |
| Licence and signature checks as performed by the firmware | U-5412 | we do not re-create a rights check; the importer decides what is runnable |
| The modem: online features | the service ended in 2011 | lost in both models |

**Can both exist?** In the architecture, yes: the game's ARM code is the same in both, and the boundary is the interface table, so a "firmware-backed" provider of an interface and a re-implemented one could sit side by side, each honest about what it is in the integrity modes. In practice model 1 is not buildable from public documentation today: it is blocked on the DSPs, the graphics core's command stream and the modem, not on effort. The plan therefore builds model 2, keeps the boundary clean enough that a low-level machine could be added, and records model 1 as research that starts only if documentation or a lawful firmware analysis appears.

**What must be exact in model 2.** The ARMv6 instruction semantics (testable against public single-step vectors where they exist and against the architecture manual); the loader; the arithmetic of fixed-point OpenGL ES entry points (s15.16); the fixed-function pipeline as written in the specification; the decoders of specified audio formats. Everything else is a stated model with a version number in the savestate (foundation J in the plan).

## 6. ARM1136 against `top-arm`

`crates/top-arm` implements ARMv4T (ARM7TDMI: ARM and Thumb states, table-generated ARM decode, a per-cycle `Bus` trait) and ARMv3 (ARM60). Every coprocessor instruction is treated as undefined, and aborts are only reported by `Bus::cycle_checked`. The N-Gage note (`docs/research/ngage/README.md`, section 6) lists what an ARM920T (still ARMv4T) needs: CP15, MMU, caches, an abort model and a hook on the software interrupt. The Zeebo needs two more instruction-set generations on top of that. Sources: [ARMARM part A], [TRM1136]; the lists are `recalled` and are to be re-checked entry by entry when the decode tables are written.

| Generation | Additions | Needed by a BREW game? |
| --- | --- | --- |
| ARMv5T | `BLX` (immediate and register), `CLZ`, `BKPT`, interworking loads (`LDR pc`, `LDM` with pc and Thumb `POP {pc}` switch state by bit 0), Thumb `BLX` | yes: compilers for this core emit them freely |
| ARMv5TE | saturating `QADD`, `QSUB`, `QDADD`, `QDSUB` and the sticky Q flag (CPSR bit 27); 16 × 16 and 32 × 16 signed multiplies and multiply-accumulates (`SMULxy`, `SMLAxy`, `SMULWy`, `SMLAWy`, `SMLALxy`); `LDRD`, `STRD`; `PLD`; two-register coprocessor moves `MCRR`, `MRRC` | yes (fixed-point 3D code is the classic user) |
| ARMv5TEJ | `BXJ` and the J bit (CPSR bit 24) | `BXJ` must decode; with no Java byte-code support it behaves as `BX`. No game is expected to enter Jazelle state |
| ARMv6 integer | `REV`, `REV16`, `REVSH`; sign and zero extension with optional rotation and accumulate (`SXTB`, `SXTH`, `UXTB`, `UXTH`, `SXTB16`, `UXTB16`, `SXTAB`, `SXTAH`, `UXTAB`, `UXTAH`, `SXTAB16`, `UXTAB16`); `PKHBT`, `PKHTB`; `SSAT`, `USAT`, `SSAT16`, `USAT16`; `SEL`; `UMAAL`; `SMMUL`, `SMMLA`, `SMMLS` (with rounding variants); dual 16-bit multiplies `SMUAD`, `SMUSD`, `SMLAD`, `SMLSD`, `SMLALD`, `SMLSLD` (with operand-swap variants); `USAD8`, `USADA8` | yes |
| ARMv6 parallel arithmetic | six prefixes (signed, signed saturating, signed halving, unsigned, unsigned saturating, unsigned halving) × six operations (`ADD16`, `ADDSUBX`, `SUBADDX`, `SUB16`, `ADD8`, `SUB8`); the signed and unsigned plain forms set the four GE flags (CPSR bits 19:16) that `SEL` reads | yes |
| ARMv6 system | `LDREX`, `STREX`; `CPS`, `SETEND`, `SRS`, `RFE`; the E bit (CPSR bit 9) and the A bit (CPSR bit 8); unaligned-access support selected in CP15 | `LDREX`/`STREX` may appear in library code; the rest is privileged or rare. Whether an applet runs privileged is U-5400 |
| ARMv6 Thumb | `CPS`, `SETEND`, `REV`, `REV16`, `REVSH`, `SXTB`, `SXTH`, `UXTB`, `UXTH`, low-register `MOV` (`CPY`) | yes if a game is built for Thumb |
| ARMv6K (core r1 only) | `LDREXB/H/D`, `STREXB/H/D`, `CLREX`, `YIELD`/`WFI`-class hints, the three thread-identity registers in CP15 | U-5401 |
| CP15 on ARM1136 | identification, cache type, control, two translation table bases and their control, domain access, fault status and address, cache and TLB maintenance, context and thread identifiers, performance monitor and cycle counter | only if an applet is privileged or under model 1 |
| VFP | VFP11 (VFPv2) exists on the ARM1136JF-S, not on the core in this chip | **no** for this machine (section 2.1); a shared need of other ARM11 systems, not of this plan |
| Thumb-2 | not in ARMv6 (it arrives with ARMv6T2) | no |
| Timing | eight-stage pipeline with branch prediction, separate caches, a memory system whose costs are not documented for this chip | a cycle-exact model is not available; see D5 of the plan |

What the shared crate needs in shape, not only in tables: an architecture-level parameter (v4T, v5TE, v6, v6K) that selects decode tables; four more CPSR fields in the state (Q, J, GE, E/A); an exclusive-access monitor; a coprocessor dispatch point instead of "undefined"; and a call-out that lets a host stop on a branch into a reserved address range, which is how a re-implemented interface is entered (KERNEL-GAP 4 in the plan).

## 7. What TopEmu already has, and what is new

Reused: `top-arm` (ARMv4T interpreter to extend, its `Bus` trait and savestate form), `top-bus`, `top-state` and `top-state-derive` (savestate derive), `top-time`, `top-audio` (PCM output path), `top-gfx` (presentation of a finished frame), `top-host-api` (debugger surface), the machine-crate pattern of `top-machine-a8`, and whatever the N-Gage work lands for a re-implemented operating system as a machine (same foundation, different personality).

New: the ARMv5TE and ARMv6 additions; a BREW module loader; the BREW interface runtime (object model, event loop, timers, files, display, media, HID); an OpenGL ES 1.x fixed-function pipeline with an exact software rasteriser; EGL; decoders for IMA ADPCM, MP3, QCELP and the vendor texture compression; a General MIDI class synthesiser with our own wavetable; a content importer; a replacement shell to pick and start a game.

## 8. Reference emulator candidates

| Name | Licence | Approach (from press and its own descriptions) | Trusted for |
| --- | --- | --- | --- |
| Infuse | not published as source at the time of the coverage read; its author states the intent to open it later | a compatibility layer for BREW (including this console) on ARM hosts and a high-level emulator elsewhere, written from scratch since 2015; builds for several desktop systems; in May 2024 three titles were reported playable from start to end | the only running implementation; its compatibility notes show which interfaces games need. As a closed binary it cannot serve as a behavioural contract the way an open reference does: it can be observed, not read [PRESS-1][PRESS-2] (`secondary`) |

No other attempt was found in this session; the emulation wiki page that tracks this field could not be fetched. No MAME driver and no hardware-level emulator for this chipset were found (`secondary`: absence of evidence in one search session). Because no open reference exists, the project rule "the reference emulator's behaviour is the contract where hardware knowledge is missing" has nothing to bind to here: the contract is the public specification plus our own numbered models (D2 of the plan).

## 9. Test software

No public test suite for BREW or for this console was found. Usable material:

- Khronos publishes the OpenGL ES 1.x conformance tests to adopters, not to the public; the public specification and the public reference pages are the oracle for our own tests.
- ARM instruction tests: no public *single-step* set covers ARMv5TE or ARMv6. Two public test programs do cover most of the additions, with expected values in their source:

  | Suite | Licence | Covers | Format |
  | --- | --- | --- | --- |
  | Arm, CMSIS 5 `CoreValidation` (`CV_CoreSimd.c`, `CV_CoreInstr.c`) | Apache-2.0 | the 36 parallel add and subtract forms, `SEL`, `QADD`, `QSUB`, `SSAT`, `USAT`, `SSAT16`, `USAT16`, the `XTB16` and `XTAB16` extensions, `USAD8`, `USADA8`, the dual multiplies, `PKHBT`, `PKHTB`, `SMMLA`, `CLZ`, the `REV` family, exclusive byte and halfword access | C, written for Cortex-M; one to a few values per instruction |
  | rockwrestler | none stated | `CLZ`, `QADD`, `QSUB`, `QDADD`, `QDSUB`, `BLX`, the halfword multiplies, loads into the program counter that change state | assembly, a Nintendo DS program |
  | armwrestler (ARM9 version) | none stated | part of ARMv5TE | assembly, a Nintendo DS program |
  | SingleStepTests ARM7TDMI; jsmolka gba-tests | MIT | ARMv4T only | vectors; programs |
  | GNU assembler test suite | GPL | the encodings of ARMv6, not the results | assembly and listings |

  In none of them: `UMAAL`, `SMMLS`, and the rounding forms of the most-significant-word multiplies. `LDRD`, `STRD` and the Thumb encodings of the ARMv6 additions were not seen either (`unknown`, U-5403). QEMU's `tests/tcg/arm` has no test of the media instructions.
- Our own test applets, built with a free ARM toolchain against our own headers written from the public API reference, are the practical route. Running them on a real console needs a development-enabled unit and is a volunteer task.

## 10. Firmware

Model 2 requires **no firmware image**: no boot loader, no modem software, no BREW runtime from the console. It does require assets that the console's runtime provided and games expect: system fonts and the MIDI wavetable (section 2.6). The plan replaces both with free equivalents and says so in the integrity modes (D7). Firmware identities by SHA-1 are not recorded because no image was handled (`unknown`, U-5451).

## 11. Library and state of preservation

- **Size.** About 40 titles were on sale in Brazil by August 2010 [WP-Z] (`secondary`); a final count for both regions was not established in this session (`unknown`, U-5450). The console shipped with a few games pre-installed (the guide says four plus one free download [ZDG 2.1]).
- **Form.** There was never physical media. A title existed as a directory of BREW files on the console's flash, placed there at the factory or by download. After the service ended on 2011-09-30 no legitimate source of the files remained [WP-Z].
- **What preservation means here.** A title is preserved only if its files were copied out of a console that had it, or kept by its developer. Press coverage of the one running emulator speaks of titles "thought lost" becoming playable, which implies copies of at least some titles circulate among preservationists [PRESS-2] (`secondary`). No public, verifiable inventory (title, version, file hashes, provenance) was found in this session. This note names no download source and no image was fetched.
- **Protection.** BREW applications are signed, and signatures can be bound to a device identifier [WP-B] (`secondary`). Whether the files copied from a console are usable as they are, whether any part is encrypted at rest, and whether a per-console licence record is needed, is not established (`unknown`, U-5412). The developer route on real hardware used a per-console test signature and side-loading by cable or SD card [ZDG 11.4, 11.7].
- **Special hardware.** None per title: every game runs on the same box. The optional motion controller is the only peripheral a few titles need.

## 12. Open questions

Unknowns filed with this note are marked ●.

| # | Question |
| --- | --- |
| Q1 | Owner decision: may the project keep citing [ZDG], a publicly hosted document that carries a confidentiality notice of a defunct company? This note uses facts from it and reproduces no text. If the answer is no, sections 2 to 4 fall back to press-level confidence and the plan does not change shape. |
| Q2 ● | U-5400: processor mode, address-space layout, instruction set (ARM or Thumb) and float ABI of an applet. |
| Q3 ● | U-5401, U-5402: core revision and clock chain of the chip. |
| Q4 ● | U-5410, U-5411, U-5412: byte layout of the module and of the module information file; what the signature and licence checks cover. |
| Q5 ● | U-5420: method order and class identifiers of each interface, to be transcribed from the public API reference interface by interface. |
| Q6 ● | U-5430, U-5431: when a frame is posted relative to the field, and the rasterisation rules below the specification. |
| Q7 ● | U-5440: sample-level behaviour of the synthesiser and mixer. |
| Q8 ● | U-5450, U-5451: the library inventory, hardware revisions and system software versions. |
| Q9 ● | U-5460, U-5461: tick source of the millisecond clock; the watchdog limit. |
| Q10 ● | U-5470: the motion controller's HID report. |
| Q11 ● | U-5403: tests for the ARMv6 instructions that no public suite covers. |
