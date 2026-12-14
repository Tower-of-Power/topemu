// SPDX-License-Identifier: MPL-2.0
//! YM2610 (OPNB) — Yamaha OPNB sound chip on Neo Geo CD.
//!
//! # Used in
//!
//! Neo Geo CD (front loader, early and late top loaders, and CDZ). This is the
//! sample-level model of the Yamaha YM2610 (OPNB) as wired on the CD boards;
//! the board mixer and CD-DA stems are assembled in
//! `crates/top-core/src/ngcd/audio.rs` and `crates/top-audio/src/lib.rs`.
//!
//! # Overview
//!
//! Behaviour specification for M-NGCD, this OPNB module. The the clean-room
//! policy (`docs/process/CLEAN-ROOM.md`) applies. This document covers the
//! shared OPNB programming interface and its Neo Geo CD connections.
//! **Baseline** identifies a choice for the emulator. Confidence labels apply
//! to the hardware observations and to the named reference behaviour. The Z80
//! and PCM upload bus belong to the NGCD board module
//! (`crates/top-core/src/ngcd/board.rs`), and the optical drive protocol
//! belongs to the NGCD drive/decoder modules
//! (`crates/top-core/src/ngcd/drive.rs`,
//! `crates/top-core/src/ngcd/decoder.rs`).
//!
//! ## 0. Clock domains and reference scope
//!
//! Use the chip input clock as the unit in the register and sound-engine
//! sections. The project clock for all four initial boards is 24,168,000/3 =
//! 8,056,000 Hz. The table gives the resulting rates. Examples elsewhere
//! explicitly marked 8 MHz describe the nominal chip reference. Yamaha
//! specifies 8 MHz and approximately 18.5 kHz for ADPCM-A (\[1], §§3, 5,
//! official). The archived project notes records 18,518.518 Hz for CD, which
//! matches the ADPCM-A bus divider and both engine families. The desk note
//! gives the divider without a board-identified oscillator capture. The actual
//! clock of each CD board remains [U-0752]. Desk CD lines 67–74, \[2], `ref:
//! Geolith@b165a0d:src/ymfm/ymfm_opn.c:762-775,1024-1034`, `ref:
//! neocd_libretro@b1e04c7:src/3rdparty/ym/ym2610.cpp:3030-3032,3065-3069`
//! (consensus for sample dividers).
//!
//! ```text
//! Unit                                      Input clocks             Board rate at 8.056 MHz YM  Evidence
//! FM/serial stereo sample and Timer A base  144                      55,944.444… Hz              Geolith FM prescale below, [3], `ref: neocd_libretro@b1e04c7:src/audio.cpp:20-38` (consensus)
//! Timer B base                              2,304                    3,496.52777… Hz             [3], `ref: Geolith@b165a0d:src/ymfm/ymfm_fm.inc:1210-1232` (consensus)
//! SSG equivalent input                      4                        2.014 MHz                   `ref: Geolith@b165a0d:src/ymfm/ymfm_opn.c:720-737,762-775`, `ref: neocd_libretro@b1e04c7:src/3rdparty/ym/ym2610.cpp:1666-1684,3030-3032` (consensus)
//! SSG counter step                          32                       251.75 kHz                  Same divider evidence and `ref: Geolith@b165a0d:src/ymfm/ymfm_ssg.c:201-235` (consensus)
//! ADPCM-A decoded nibble per voice          432                      18,648.148… Hz              Desk CD, [2], Geolith and neocd_libretro above (consensus for exact ratio, official for nominal rate)
//! CD-DA stereo source frame                 Independent of YM clock  44,100 Hz                   588 frames per sector at 75 audio sectors per second. `ref: Geolith@b165a0d:src/geo_cd.c:232-234,276-287,1827-1865`, `ref: neocd_libretro@b1e04c7:src/audio.h:21-26`, `ref: FBNeo@c6e0c69:src/burn/drv/neogeo/neo_run.cpp:1-9,5283-5286` (consensus)
//! ```
//!
//! MAME models 24 MHz master and 8 MHz YM. `neocd_libretro` uses 24.168 MHz
//! master and a separate nominal 8 MHz YM. Geolith schedules one
//! medium-fidelity YM update per 72 Z80 clocks with Z80 at master ÷ 6 and
//! reports the AES rate for CD. Its 405,504-master-clock field at 59.599484 Hz
//! implies a presentation rate of about 8.056 MHz for the YM input and
//! 18,648.02 ADPCM-A nibbles per second. Its 56,319 Hz resampler input is a
//! host ratio calculated for a nominal 60 Hz field, a third value. The common
//! CD contract uses one YM input edge every 882 NGCD ticks, with CD-DA
//! independently at 44,100 Hz. This is a board-model choice pending per-board
//! capture. the NGCD board module (`crates/top-core/src/ngcd/board.rs`),
//! ADR-0016 (`docs/adr/0016-neo-geo-cd-family.md`). [U-0752]. `ref:
//! MAME@7713cf7:src/mame/snk/neogeo.h:32-36`, `ref:
//! neocd_libretro@b1e04c7:src/neogeocd.cpp:62-66`, `ref:
//! neocd_libretro@b1e04c7:src/audio.cpp:20-38`, `ref:
//! Geolith@b165a0d:src/geo.c:48-54,800-826`, `ref:
//! Geolith@b165a0d:src/geo.h:68-69`, `ref:
//! Geolith@b165a0d:src/geo_mixer.c:41-47,127-135` (single-source per clock
//! model).
//!
//! # Register / port map
//!
//! ### 1.1 Ports
//!
//! ```text
//! Z80 low byte  Write                      Read
//! $04           Select register in bank A  Status 0. D7 busy, D1 Timer B, D0 Timer A. D6–2 zero.
//! $05           Data for bank A            SSG register $00–$0D, $FF for $0E/$0F, $01 at chip ID $FF, zero at other selections in the Geolith baseline.
//! $06           Select register in bank B  Status 1. D5–0 ADPCM-A end flags for voices 5–0, D6 zero, D7 ADPCM-B end on the generic chip (§5).
//! $07           Data for bank B            $00 in the baseline.
//! ```
//!
//! Port reads leave status flags alone. The high address byte is ignored for
//! $04–$07. **Baseline** decodes these four exact low bytes. The wiki describes
//! a broader $0C peripheral select mask. `FBNeo`'s CD path also selects exact low
//! bytes and supplies its default zero for a $07 read. Exact CD PCB aliases
//! beyond $04–$07 remain in [U-0745]. The table's port assignment and defined
//! status bits are official (\[1], Data Bus Control and Status Read). Geolith
//! and MAME agree on the decoded low byte (consensus for these four ports). The
//! SSG readback exceptions are the Geolith/ymfm choice (single-source
//! (Geolith)). `neocd_libretro` reads the low eight bits of the shared address
//! even when B selected, but gives $00 for $0E/$0F. The shared write address
//! includes a bank bit, replaced by either address port. Data only commits if
//! the data port belongs to the selected bank. Successive data writes may use
//! the same address. Geolith and the historical FM core agree on write pairing
//! (consensus). On a B selection Geolith's $05 defaults to $00. \[4], \[5],
//! `ref: Geolith@b165a0d:src/geo_z80.c:151-160,198-208`, `ref:
//! Geolith@b165a0d:src/ymfm/ymfm_opn.c:811-1017`, `ref:
//! MAME@7713cf7:src/mame/snk/neogeocd.cpp:961-968`, `ref:
//! neocd_libretro@b1e04c7:src/3rdparty/ym/ym2610.cpp:3117-3143,3199-3244`,
//! `ref: FBNeo@c6e0c69:src/burn/drv/neogeo/neo_run.cpp:1749-1792`, `ref:
//! FBNeo@c6e0c69:src/burn/snd/fm.c:4181-4320`.
//! ### 1.2 Register overview
//!
//! Addresses in these tables are local to each pair. A system that represents
//! the bank in bit 8 uses $100 plus the bank-B address. SSG, timers and ADPCM-A
//! are detailed below. Reserved and test selections have no supported synthesis
//! effect for this baseline. The Yamaha manual names A:$21 and B:$02 as test
//! registers. Keep them out of the normal programming contract (\[1],
//! Functional Overview §§9–10, official for allocation, [U-0754] for test and
//! serial detail). Geolith's broad address dispatch is evidence of the software
//! route. `ref: Geolith@b165a0d:src/ymfm/ymfm_opn.c:913-988` (single-source
//! (Geolith)).
//!
//! ```text
//! Bank A                             Function
//! $00–$0D                            SSG tone, noise, gate, amplitudes and envelope
//! $0E–$0F                            SSG GPIO selections without GPIO on OPNB
//! $10–$1B                            ADPCM-B programming area (§5)
//! $1C                                ADPCM end flags clear and mask
//! $21                                FM test
//! $22                                LFO enable D3 and rate D2–0
//! $24/$25                            Timer A preload D9–2 / D1–0
//! $26                                Timer B preload D7–0
//! $27                                Timer control and special FM mode
//! $28                                FM manual key control for both banks
//! $30–$9E                            FM operator parameters
//! $A1/$A2, $A5/$A6, $A8–$AA/$AC–$AE  Normal and split FM pitch
//! $B1/$B2, $B5/$B6                   Feedback, algorithm, pan and modulation depths
//! $FF                                ID selection for the bank-A data read
//! ```
//!
//! ```text
//! Bank B            Function
//! $00–$2D           ADPCM-A control, pan/level and address rows
//! $31–$9E           FM operator parameters
//! $A1/$A2, $A5/$A6  Normal FM pitch
//! $B1/$B2, $B5/$B6  Feedback, algorithm, pan and modulation depths
//! ```
//!
//! # Behaviour and quirks
//!
//! ## 1. Z80 bus and host registers
//!
//! ### 1.3 Write timing, timers and IRQ
//!
//! Yamaha gives minimum waits of 17 input clocks after an address write and 83
//! after a data write (2.125 µs and 10.375 µs at 8 MHz). The wiki reports
//! missed writes when software violates the waits. These minima describe the
//! programming interface, while busy duration and write acceptance are distinct
//! observables. \[1], “Functional Overview (1)” (official), \[6] (single-source
//! (`NeoGeo` Development Wiki)).
//!
//! Geolith accepts bank-matched writes at the strobe without busy gating.
//! Address writes have no modeled busy effect. Each matched data write adds 192
//! input clocks to the busy countdown. At every FM update the wrapper removes
//! up to 144 clocks. An isolated accepted write therefore remains busy until
//! the second subsequent FM update. Phase at the strobe matters. MAME's ymfm
//! wrapper instead replaces the busy deadline with strobe time plus 192 input
//! clocks. Its expiry is independent of audio update cadence. `neocd_libretro`
//! has a busy read helper but the YM2610 write path never arms it.
//! **Compatibility baseline** uses Geolith's observation rule and defers the
//! hardware acceptance window to [U-0745]. `ref:
//! Geolith@b165a0d:src/ymfm/ymfm_opn.c:898-1017`, `ref:
//! Geolith@b165a0d:src/geo_ymfm.c:43-51,77-107,138-145`, `ref:
//! MAME@7713cf7:src/devices/sound/ymfm_mame.h:81-118`, `ref:
//! neocd_libretro@b1e04c7:src/3rdparty/ym/ym2610.cpp:1060-1082,3117-3244`
//! (single-source per timing model).
//!
//! ```text
//! $27 bit  Effect
//! D0, D1   Start or keep running Timer A and B respectively when set. Clear to stop.
//! D2, D3   Allow the next corresponding overflow to set the sticky A and B status flag.
//! D4, D5   Writing 1 clears the corresponding sticky A and B flag, independently of load and enable.
//! D7–6     00 common pitch, 01 split pitch, 10 split pitch plus CSM, 11 split pitch in the Geolith baseline.
//! ```
//!
//! The combined load for Timer A is 4 × A:$24 + (A:$25 mod 4). Timer B uses
//! A:$26 directly. Count up to overflow and reload from the current preload
//! while running. Periods in 144-clock units are 1024 − A and 16 × (256 − B).
//! At 8 MHz the steady intervals span 18 µs–18.432 ms and 288 µs–73.728 ms.
//! Updating a preload while running changes the next reload. Writing another 1
//! to an already-running load does not reload, and changing the flag enable
//! leaves an existing sticky flag latched. The IRQ is the level OR of the
//! sticky timer flags routed to the Z80 maskable interrupt. ADPCM end flags are
//! polled independently. In Geolith the first B interval subtracts elapsed
//! phase modulo 16 from its base period, even when B was stopped. At each YM
//! update Geolith processes timer A then B before synthesis. A coincident
//! external strobe/expiry tie is defined by the composition in ADR-0016. \[3],
//! \[5], \[1] §5 (official for open-drain IRQ, consensus for steady timer
//! behaviour). `ref: Geolith@b165a0d:src/ymfm/ymfm_fm.inc:1210-1316`, `ref:
//! Geolith@b165a0d:src/geo_ymfm.c:90-107,138-145`, `ref:
//! neocd_libretro@b1e04c7:src/audio.cpp:20-44` (single-source (Geolith) for
//! first B interval and modeled tie).
//!
//! Cold reset clears timer flags, suspends expiry and starts audio generators
//! in their reset state. On CD the sound reset at $FF0183 also resets the chip
//! in Geolith and `neocd_libretro`. Geolith initializes its selected address at
//! creation, then resets synthesis and status without clearing the wrapper busy
//! countdown or changing the selected address on subsequent chip resets. Keep
//! reset-visible residue explicit in traces. [U-0745]. `ref:
//! Geolith@b165a0d:src/geo_cd.c:1196-1205`, `ref:
//! Geolith@b165a0d:src/geo_z80.c:295-310`, `ref:
//! Geolith@b165a0d:src/geo_ymfm.c:116-127`, `ref:
//! Geolith@b165a0d:src/ymfm/ymfm_opn.c:746-758,793-804`, `ref:
//! Geolith@b165a0d:src/ymfm/ymfm_fm.inc:985-1004`, `ref:
//! neocd_libretro@b1e04c7:src/memory_cdintf.cpp:278-289` (consensus for reset
//! route, single-source (Geolith) for retained latch and busy).
//! ## 2. FM
//!
//! ### 2.1 Four channels and four operators each
//!
//! ```text
//! Yamaha bank/channel name  Six-channel OPN/OPN2 slot number (one-based)  A:$28 D2–0  Register channel suffix
//! A, CH1                    2                                             $01         1
//! A, CH2 (special)          3                                             $02         2
//! B, CH3                    5                                             $05         1
//! B, CH4                    6                                             $06         2
//! ```
//!
//! Slots 1 and 4 of the six-channel numbering are silent on YM2610. The
//! six-channel YM2610B is a different chip. A:$28 D7–4 are the key states for
//! musical operators O4 through O1. A bit of one keys on that operator. Other
//! channel codes produce no audible key change. In each bank add channel suffix
//! and operator offset to the row address. In musical algorithm order
//! O1/O2/O3/O4 the offsets are $00/$08/$04/$0C. Yamaha's raw ascending register
//! slot order is O1/O3/O2/O4 in this notation. \[1], Functional Overview (2),
//! FM write data (official for the usable register rows and key codes), \[7],
//! `ref: Geolith@b165a0d:src/ymfm/ymfm_opn.c:273-282,746-757`, `ref:
//! Geolith@b165a0d:src/ymfm/ymfm_fm.inc:713-718,1177-1202`, `ref:
//! YM2608-LLE@7a2aca7:fmopna_impl.c:940-949` (consensus for active channels and
//! operator mapping).
//!
//! ```text
//! FM row in each bank  Defined fields                                                 Relation to our YM2612
//! $30                  D6–4 detune with sign in D6, D3–0 multiplier                   Same phase-increment controls for each operator. Multiplier 0 means ½, codes 1–15 their integer value.
//! $40                  D6–0 total level                                               Same attenuation scale, 8 EG units per step. Only the special-mode CSM level path requires separate timing.
//! $50                  D7–6 key scale, D4–0 attack                                    Same key code and rate-scaling inputs.
//! $60                  D7 enables LFO AM, D4–0 decay                                  Same operator AM gate and first decay controls.
//! $70                  D4–0 sustain rate                                              Same second decay control after sustain threshold.
//! $80                  D7–4 sustain level, D3–0 release                               Same thresholds and rate fields, including sustain level 15 mapping to 31 before scaling by 32 EG units.
//! $90                  D3 enables FM SSG-EG, D2 attack/invert, D1 alternate, D0 hold  Same envelope mode family. This is separate from the SSG synthesis unit (§3).
//! ```
//!
//! Use the the YM2612 spec (`crates/top-opn2/src/lib.rs`) “Phase generator and
//! LFO” and “Operator output” for the shared numerical primitives:
//! block/F-number key code, signed detune, multiplier and 20-bit wrapped phase,
//! quarter-wave log-sine and exponential conversion with a signed 14-bit
//! operator result. In the Geolith sample model the phase advances once per FM
//! sample, the upper ten bits form the angle and total level plus enabled LFO
//! AM are added to effective envelope attenuation before the log-sine
//! conversion. Very quiet raw envelopes are suppressed by the Geolith model
//! above $380. This cutoff is a reference implementation choice with pin-level
//! equivalence unproven for OPNB. \[1], FM write data (official for fields),
//! `ref: Geolith@b165a0d:src/ymfm/ymfm_opn.c:179-194,382-487`, `ref:
//! Geolith@b165a0d:src/ymfm/ymfm_fm.inc:425-470,638-668`, top-opn2 synthesis,
//! lines 62–108 and 182–211 (single-source (Geolith) for the numerical/sample
//! model).
//! ### 2.2 Pitch, envelope and LFO
//!
//! Normal pitch is an 11-bit F-number and 3-bit block. The high write (D5–3
//! block, D2–0 F-number high) precedes the low write (D7–0 F-number low).
//! **Contract (consensus of upstream ymfm and the OPN family):** the high latch
//! persists after the low write and is shared across both banks, as in upstream
//! ymfm for every OPN chip including the YM2610 (`ref:
//! ymfm@7c14828:src/ymfm_opn.cpp:145-165`) and as in our YM2612 spec and
//! top-opn2. This is therefore *not* a YM2610-vs-YM2612 difference.
//! **Divergence:** Geolith's bundled copy of ymfm was modified to use a one-use
//! high latch for each bank and each pitch class (normal/split); the next
//! corresponding valid low address consumes it, and without a fresh high write
//! the low write is ignored. That is a Geolith change to its chip library,
//! recorded here and in [U-0754], not adopted. Bank-A split mapping for Yamaha
//! CH2 is below. Bank B has no audible split mode. \[1], FM write data
//! (official for fields and special channel), `ref:
//! Geolith@b165a0d:src/ymfm/ymfm_opn.c:237-263,382-400`, top-opn2 registers
//! (consensus for the persistent shared latch; single-source (Geolith) for the
//! one-use variant, [U-0754]).
//!
//! ```text
//! CH2 operator  Low/high pitch register in split modes
//! O1            A:$A9/$AD
//! O2            A:$AA/$AE
//! O3            A:$A8/$AC
//! O4            A:$A2/$A6 (normal)
//! ```
//!
//! Each operator has a ten-bit attenuation, from loud at 0 to quiet at 1023. A
//! key-on edge enters attack with phase zero. The Geolith sample model leaves
//! an already-attacking operator in its current attack. Attack reduces
//! attenuation exponentially and reaches zero immediately for effective rate
//! 62/63 on a new attack. Decay increases attenuation up to the sustain
//! threshold. Sustain continues increasing at the sustain rate. Key-off enters
//! release from the current level. The effective rate is twice AR/DR/SR, or 4 ×
//! RR + 2, plus key code shifted right by 3 − KS, capped at 63. A zero AR/DR/SR
//! leaves the corresponding rate at zero. Sustain level zero skips decay. The
//! Geolith sample model updates envelopes each third FM sample using the
//! stepped attenuation patterns of the OPN envelope family. In FM SSG-EG,
//! non-attack increments are quadrupled below attenuation $200. At the
//! threshold the programmed shape selects hold or repeat, inversion and phase
//! reset. Repeating shapes with alternate clear restart phase. See the YM2612
//! spec (`crates/top-opn2/src/lib.rs`) “Envelope”, especially its rate and
//! SSG-EG descriptions for the common arithmetic. Keep OPNB's phase of
//! evaluation chip-specific. `ref:
//! Geolith@b165a0d:src/ymfm/ymfm_opn.c:82-87,434-447`, `ref:
//! Geolith@b165a0d:src/ymfm/ymfm_fm.inc:140-180,319-398,509-629,654-668,1036-1049`,
//! `ref: Geolith@b165a0d:src/ymfm/ymfm_fm.h:79-90`, top-opn2 envelope
//! (single-source (Geolith) for exact OPNB model).
//!
//! For the sample-level envelope contract, number the shared EG steps from 1
//! after reset, one per three FM updates. For effective rate r let q =
//! floor(r/4). An EG step c is eligible when c × 2^q is a multiple of 2048. Use
//! index floor(c × 2^q / 2048) modulo 8 for q ≤ 11, and c modulo 8 for q > 11.
//! Select the increment in index order below. An attack step subtracts
//! ceil((level + 1) × increment / 16). For rates 62 and 63 the immediate attack
//! applies when entering attack, with no later attack increment if software
//! changes the rate mid-attack. A non-attack step adds the increment and
//! saturates to 1023, subject to SSG-EG scaling. With SSG-EG enabled,
//! repeat/hold and phase-reset checks run each FM update. Inverted release
//! starts from the transformed level (512 − level) modulo 1024, then clears
//! inversion. `ref:
//! Geolith@b165a0d:src/ymfm/ymfm_fm.inc:155-184,322-367,509-629,654-668,1036-1049`
//! (single-source (Geolith) for the sample-level envelope contract).
//!
//! ```text
//! Effective rates    Increments in index order
//! 0–1                0, 0, 0, 0, 0, 0, 0, 0
//! 2–5                0, 1, 0, 1, 0, 1, 0, 1
//! 6–7                0, 1, 1, 1, 0, 1, 1, 1
//! 8–47, r mod 4 = 0  0, 1, 0, 1, 0, 1, 0, 1
//! 8–47, r mod 4 = 1  0, 1, 0, 1, 1, 1, 0, 1
//! 8–47, r mod 4 = 2  0, 1, 1, 1, 0, 1, 1, 1
//! 8–47, r mod 4 = 3  0, 1, 1, 1, 1, 1, 1, 1
//! 48–59              Base b = 2^floor((r − 48)/4). For r mod 4 of 0, 1, 2, 3 use the corresponding pattern times b from (1,1,1,1,1,1,1,1), (1,1,1,2,1,1,1,2), (1,2,1,2,1,2,1,2), or (1,2,2,2,1,2,2,2).
//! 60–63              8, 8, 8, 8, 8, 8, 8, 8
//! ```
//!
//! The LFO's seven-bit phase and AM and PM transforms use the same wave shapes
//! and scaling as the YM2612 spec (`crates/top-opn2/src/lib.rs`) “LFO time and
//! depth”. In the Geolith model steady phase-step periods are 108, 77, 71, 67,
//! 62, 44, 8 and 5 FM samples, respectively, and the wave takes 128 steps. The
//! first step from disabled/reset takes two FM samples longer than steady state
//! at the selected rate. The reference samples the LFO for each FM update.
//! Disabled sets phase to zero, PM to zero and the AM waveform to its
//! phase-zero attenuation if the operator gate remains on. AMS codes shift
//! twice the 0–63 AM wave by 7, 3, 1 or 0 respectively. PMS selects the same
//! F-number dependent offsets as the OPN2 spec. OPN2's live rate-change mask
//! and slot timing are specific to its pipeline. \[1] §§3 and 10 (official for
//! controls), `ref: Geolith@b165a0d:src/ymfm/ymfm_opn.c:294-374,455-487`, `ref:
//! Geolith@b165a0d:src/ymfm/ymfm_fm.inc:215-251`, top-opn2 synthesis
//! (single-source (Geolith) for cadence and phase).
//! ### 2.3 Algorithms, CSM and the reuse boundary
//!
//! D5–3 of $B1/$B2 select O1 feedback and D2–0 select algorithm. D7 and D6 of
//! $B5/$B6 enable left and right independently, D5–4 select AMS and D2–0 PMS.
//! O1 alone has self-feedback. Before updating its history, sum the two
//! preceding results and arithmetic-shift right by 10 − feedback, with zero
//! used for feedback code zero. Other modulation inputs are the arithmetic half
//! of the sum in the table. The topology matches OPN2 for each of the four
//! operators. The Geolith sample-level evaluation uses current O1, then O2, O3
//! and O4. top-opn2's rotating O1/O3/O2/O4 pipeline uses saved results as
//! specified in the OPN2 routing table. The two evaluation schedules can differ
//! even with the same register values. \[1], FM write data (official for
//! controls), `ref: Geolith@b165a0d:src/ymfm/ymfm_fm.inc:743-748,840-934`, the
//! YM2612 spec (`crates/top-opn2/src/lib.rs`) “Modulator sources” and top-opn2
//! synthesis (single-source (Geolith) for OPNB sample alignment).
//!
//! ```text
//! Algorithm  O2 receives  O3 receives  O4 receives  Carriers
//! 0          O1           O2           O3           O4
//! 1          —            O1 + O2      O3           O4
//! 2          —            O2           O1 + O3      O4
//! 3          O1           —            O2 + O3      O4
//! 4          O1           —            O3           O2 + O4
//! 5          O1           O1           O1           O2 + O3 + O4
//! 6          O1           —            —            O2 + O3 + O4
//! 7          —            —            —            O1 + O2 + O3 + O4
//! ```
//!
//! CSM is present and acts on Yamaha CH2 (OPN slot 3). Geolith's delegated ymfm
//! model enables CSM for $27.D7–6 = binary 10 only. Timer A expiry requests all
//! four keys, independent of the status-enable bit, combining the CSM request
//! with manual keys by OR. Its model triggers at expiry and consumes the CSM
//! request when it next prepares operator state. The old FM core tests D7
//! alone. The die-derived YM2608-LLE OPNB model decodes exactly 10 but also
//! triggers on the synchronized initial Timer A load. It has a dedicated CSM TL
//! path. Our OPN2 model also has slot-specific CSM key and TL injection, with
//! variant-dependent initial-load semantics in the YM2612 spec. **Baseline**
//! uses ymfm's expiry trigger and mode decode and schedules a momentary request
//! sampled for one FM update, keeping manual keys independent. Do not equate
//! ymfm's variable cache-preparation interval with guest timing. Initial-load
//! pulse, continuous minimum period, TL sampling and exact pin phases remain
//! [U-0746]. `ref: Geolith@b165a0d:src/ymfm/ymfm_opn.c:156-167`, `ref:
//! Geolith@b165a0d:src/ymfm/ymfm_fm.inc:406-416,1012-1042,1241-1259`, `ref:
//! neocd_libretro@b1e04c7:src/3rdparty/ym/ym2610.cpp:3247-3270`, `ref:
//! YM2608-LLE@7a2aca7:fmopna_impl.c:959-987,1523-1531,1636-1663` (single-source
//! per exact model and unknown for hardware tie).
//!
//! **Reuse conclusion for ADR-0016.** The real crate question is fidelity
//! level: a sample-level OPNB model (the Geolith/ymfm baseline) versus
//! top-opn2's slot-level pipeline. Extract shared numeric primitives or
//! equations, including the pitch-latch policy, the pitch and detune
//! arithmetic, FM attenuation conversion, envelope parameter decoding, and LFO
//! depths. The four operators on each of the four live channels use the same
//! parameter meanings. Keep distinct bus-latch and timer execution, FM/SSG-EG
//! state timing, operator scheduling and feedback histories, CSM key/TL
//! control, carrier accumulation and serialization. In Geolith the OPNB path
//! arithmetically shifts each carrier right by one before summing it into a
//! stereo channel, then combines FM and ADPCM and clips the signed 16-bit DAC
//! word. Our OPN2 model shifts each carrier by five, applies signed nine-bit
//! accumulator saturation, then multiplexes six channel cells onto its pins.
//! OPN2's $2A/$2B host PCM substitution has no OPNB programming equivalent. The
//! external stereo path and its output code have no OPN2 ladder discontinuity
//! or OPN2 per-cell pedestal in the baseline. SSG and both ADPCM engines are
//! separate capabilities of OPNB. \[1] §§3, 5 and register map (official for
//! functional blocks), `ref:
//! Geolith@b165a0d:src/ymfm/ymfm_opn.c:913-949,1024-1053`, `ref:
//! Geolith@b165a0d:src/ymfm/ymfm_fm.inc:919-934`, the YM2612 spec
//! (`crates/top-opn2/src/lib.rs`) “Accumulator and DAC multiplexer” and
//! top-opn2 synthesis (single-source (Geolith) for exact OPNB scale, [U-0754]
//! for silicon timing).
//! ## 3. SSG
//!
//! The OPNB contains an AY-3-8910/YM2149-style generator with three tone
//! counters, one shared noise counter and one shared 32-level envelope. Yamaha
//! documents three square waves and noise with an on-chip mono analogue output.
//! Use the YM2149 model of 16 fixed amplitude settings and 32 envelope steps.
//! A:$0E/$0F are unavailable as external GPIO on OPNB. \[1] §§3, 5 and SSG
//! table (official), \[8], `ref:
//! Geolith@b165a0d:src/ymfm/ymfm_opn.c:824-842,913-927`, `ref:
//! Geolith@b165a0d:src/ymfm/ymfm_ssg.c:201-298` (single-source (Geolith) for
//! exact levels).
//!
//! ```text
//! Bank A                     SSG function
//! $00/$01, $02/$03, $04/$05  Tone periods for A, B and C. Low byte, then high nibble in D3–0.
//! $06                        Shared noise period D4–0.
//! $07                        D0–2 disable tone A/B/C when set. D3–5 disable noise A/B/C when set.
//! $08/$09/$0A                D4 selects shared envelope for voice A/B/C. Otherwise D3–0 select fixed amplitude.
//! $0B/$0C                    16-bit envelope period, low then high byte.
//! $0D                        Envelope shape. D3 continue, D2 attack, D1 alternate, D0 hold. Any write restarts the shape in the Geolith model.
//! ```
//!
//! At a 2 MHz equivalent input clock, tone period P yields a square wave at
//! 125,000 / max(1,P) Hz. The tone flips after P counter steps of 32 chip
//! clocks each. The shared noise advances every 64 × max(1,N) chip clocks.
//! Start the 17-bit noise shift register at 1 in the reference model, shift
//! right and insert old bit 0 XOR old bit 3 into bit 16. The output is bit 0.
//! For a channel its tone and noise gates are `ANDed`. A disabled generator
//! contributes a logical high to that gate. With both disabled, programmed
//! amplitude supplies a constant level. The SSG model runs the envelope one
//! step every 32 × max(1,E) chip clocks, taking 32 steps for a ramp. Geolith
//! resets shape position on $0D without resetting the sub-period counter. The
//! wiki's SSG page uses 8 MHz ÷ 2 in formulas whose definitions of tone and
//! envelope divider double these nominal frequencies. Use the 8 MHz ÷ 4
//! effective YM2149 input and the resulting absolute rates above.
//! `neocd_libretro` uses a different zero-envelope-period convention relative to
//! period 1 and resets its envelope count on shape writes. \[8], `ref:
//! Geolith@b165a0d:src/ymfm/ymfm_ssg.c:166-235,254-297,321-329`, `ref:
//! Geolith@b165a0d:src/ymfm/ymfm_opn.c:773-775`, `ref:
//! neocd_libretro@b1e04c7:src/3rdparty/ym/ym2610.cpp:1983-2041,3029-3032`
//! (consensus for nominal nonzero tone/noise periods, single-source (Geolith)
//! for reset/zero and shape phase, [U-0747]).
//!
//! ```text
//! $0D low nibble  Envelope level sequence in Geolith
//! $0–$3           Down 31→0, hold 0
//! $4–$7           Up 0→31, hold 0
//! $8              Repeat down
//! $9              Down, hold 0
//! $A              Alternate down then up
//! $B              Down, hold 31
//! $C              Repeat up
//! $D              Up, hold 31
//! $E              Alternate up then down
//! $F              Up, hold 0
//! ```
//!
//! For a fixed level c, use envelope index 0 for c=0 and 2c+1 for c=1–15. A
//! closed gate selects index 0. In YMFM's zero-biased model the following
//! entries are relative amplitude units per voice with maximum 16,382. They are
//! a model of the non-linear output, with voltage and loading left to [U-0750].
//! To reproduce the reference's mono units multiply the three-voice sum by 2/3
//! (Geolith averages this over each FM period in medium fidelity). ADR-0016
//! must fix the integer order of that scaling (sum, multiply, divide and
//! rounding) so two implementations cannot round differently. The SSG output
//! never goes below zero, so at unit weight it adds a large DC offset to both
//! channels and can clip; ADR-0016 must choose the centering policy (the
//! ADR-0005 MD PSG filter is the template) before any golden output is frozen
//! (§6). `ref: Geolith@b165a0d:src/ymfm/ymfm_ssg.c:242-298`, `ref:
//! Geolith@b165a0d:src/ymfm/ymfm_opn.c:616-629,650-668` (single-source
//! (Geolith)).
//!
//! ```text
//! Envelope indices  Relative amplitudes in order
//! 0–7               0, 32, 78, 141, 178, 222, 262, 306
//! 8–15              369, 441, 509, 585, 701, 836, 965, 1112
//! 16–23             1334, 1595, 1853, 2146, 2576, 3081, 3576, 4135
//! 24–31             5000, 6006, 7023, 8155, 9963, 11976, 14132, 16382
//! ```
//!
//! ## 4. ADPCM-A
//!
//! ### 4.1 Programming, address and stop rules
//!
//! There are six voices. In the following table i is 0–5, from voice 1 to 6.
//! The two bytes of each address are expressed in 256-byte blocks. There is one
//! 1 MiB PCM DRAM on the CD board for this engine. The 68000 upload selector
//! pages its 512 KiB window into that same RAM. The YM playback address is
//! independent of the upload page selector. \[1] §3 and “ADPCM-A Register
//! Functions” (official for chip map and address granularity), \[9], Desk CD,
//! `ref: Geolith@b165a0d:src/geo_cd.c:1211-1213,1391-1409,2010-2018`, `ref:
//! MAME@7713cf7:src/mame/snk/neogeocd.cpp:383-391,449-458,976-979,1112-1116`
//! (consensus for RAM size and upload mapping).
//!
//! ```text
//! Register         Effect
//! B:$00            D5–0 select voices per strobe. D7=0 starts selected voices. D7=1 dumps/stops selected voices. Other voices continue.
//! B:$01            Master level D5–0. $3F is maximum, $00 minimum.
//! B:$02            Test. Write zero for normal operation.
//! B:$08+i          D7 left, D6 right, D4–0 voice level. $1F is maximum. Pan bits act independently.
//! B:$10+i / $18+i  Start block low / high byte.
//! B:$20+i / $28+i  End block low / high byte.
//! A:$1C            D5–0 write 1 to clear and mask that voice, write 0 to unmask. D7 is the generic B flag control. D6 unused.
//! Z80 $06 read     D5–0 read the unmasked end flags.
//! ```
//!
//! A selected start sets the byte cursor to 256 × start block, begins with the
//! high nibble and clears predictor and step index to zero. A second start
//! while active restarts from that boundary in the Geolith baseline, and a dump
//! stops without synthesizing an end flag. At each ADPCM-A step, process one
//! nibble. A high nibble reads and latches a new byte. A low nibble uses that
//! byte; later writes to PCM DRAM therefore affect later byte fetches. Keep the
//! final 256-byte block inclusive, including both nibbles of its last byte. The
//! stop check happens before the next high nibble and compares for equality on
//! the low 20 address bits against 256 × (end block + 1). Normal samples stay
//! within one 1 MiB window and use the same upper four bits of the start and
//! end block. Read start only on a new start and use the current end register
//! for the end compare. Each voice holds the decoded output between steps. Dump
//! stops decoding at the next step and the Geolith output reaches zero at that
//! step unless rekeyed earlier. Terminal stop zeroes the output at the stop
//! check. `ref:
//! Geolith@b165a0d:src/ymfm/ymfm_adpcm.c:127-133,174-237,278-302,325-377`,
//! `ref: neocd_libretro@b1e04c7:src/3rdparty/ym/ym2610.cpp:2265-2350`, `ref:
//! FBNeo@c6e0c69:src/burn/snd/fm.c:2742-2799,2905-2917`, \[1] “ADPCM-A Register
//! Functions” (official for 1 MiB limit within a bank, consensus for nibble
//! order and lower-20-bit end compare, single-source (Geolith) for output phase
//! and live restart details, [U-0748]).
//!
//! The references differ on accesses above $0FFFFF, on bus ownership while
//! uploading, and on the phase of a fetch within a 432-clock interval. Geolith
//! uses a flat array and intends to supply zero beyond its allocated range, but
//! its bounds check admits the exact first out-of-range byte. MAME maps exactly
//! the first MiB. **Baseline** uses bounded live storage on the YM side, zero
//! outside that range and no unverified mirroring. See [U-0753] for
//! out-of-range reads and upload ties. `ref:
//! Geolith@b165a0d:src/geo_ymfm.c:54-63`, `ref:
//! Geolith@b165a0d:src/geo_cd.c:1370-1378,1403-1409,2015-2018`, `ref:
//! MAME@7713cf7:src/mame/snk/neogeocd.cpp:976-979` (single-source per memory
//! model). \[2] documents a multiplexed address/data bus, with six periods of
//! 12 input clocks per slot and six voice slots per pass (single-source (`NeoGeo`
//! Development Wiki) for bus timing).
//! ### 4.2 Nibble decoder and gain
//!
//! For a nibble with magnitude m = D2–0, take step S from the current step
//! index. The unsigned change is the integer floor of (2m + 1) × S / 8. D3
//! selects subtraction when set and addition otherwise. The new predictor wraps
//! modulo 4096 and is interpreted as signed two's complement (−2048 to 2047)
//! for the output. Adjust the step index using the second table and clamp it to
//! 0–48. The new predictor is the decoded sample. The old FM implementation
//! describes the tables as verified on YM2608/YM2610 without an accompanying
//! capture. The two model families agree on the step table and delta. The
//! legacy predictor sign extension differs in overflow cases, so take the
//! Geolith/ymfm wrapping rule. Geolith's optional saturating decoder is a
//! compatibility hack. \[10], `ref:
//! Geolith@b165a0d:src/ymfm/ymfm_adpcm.c:239-267`, `ref:
//! FBNeo@c6e0c69:src/burn/snd/fm.c:2705-2739,2781-2790`, `ref:
//! neocd_libretro@b1e04c7:src/3rdparty/ym/ym2610.cpp:2230-2263,2304-2313`
//! (consensus for both tables and the delta, single-source (Geolith) for the
//! adopted wrap in the face of divergence).
//!
//! ```text
//! Step indices  Step sizes in order
//! 0–6           16, 17, 19, 21, 23, 25, 28
//! 7–13          31, 34, 37, 41, 45, 50, 55
//! 14–20         60, 66, 73, 80, 88, 97, 107
//! 21–27         118, 130, 143, 157, 173, 190, 209
//! 28–34         230, 253, 279, 307, 337, 371, 408
//! 35–41         449, 494, 544, 598, 658, 724, 796
//! 42–48         876, 963, 1060, 1166, 1282, 1411, 1552
//! ```
//!
//! ```text
//! Magnitude          0   1   2   3   4   5   6   7
//! Step index change  −1  −1  −1  −1  +2  +5  +7  +9
//! ```
//!
//! Let a be the sum of (63 − master code) and (31 − voice code). Nominal
//! attenuation per increment is 0.75 dB. The reference mutes the voice at a ≥
//! 63. Otherwise multiply the signed predictor by 15 − (a mod 8),
//! arithmetic-shift it right by 1 + floor(a/8), then clear the low two bits. A
//! full-scale predictor at maximum gain gives approximately ±15,360 DAC units
//! from one voice. Sum just the voices routed to each side. In Geolith pan and
//! volume are evaluated at each FM output update on that instant's held
//! predictor. Yamaha lists zero reset levels for master and pan/voice level,
//! whereas ymfm presets pan/voice to $DF. **Baseline** uses the Geolith preset,
//! master $00, idle voices, end flags clear and visible. Normal drivers program
//! both levels before key-on. \[1] “ADPCM Register Initial Values” and “ADPCM-A
//! Register Functions” (official for controls, nominal attenuation and listed
//! reset), `ref: Geolith@b165a0d:src/ymfm/ymfm_adpcm.c:82-89,278-302`, `ref:
//! neocd_libretro@b1e04c7:src/3rdparty/ym/ym2610.cpp:2315-2323,2360-2408,3065-3082`
//! (single-source (Geolith) for reference preset and live evaluation, consensus
//! for attenuation arithmetic when evaluated).
//! ### 4.3 End flags
//!
//! Read $06 to poll. A:$1C replaces the whole mask. A set data bit clears its
//! flag immediately and masks it. A clear data bit unmasks its flag. The usual
//! clear sequence is a voice mask followed by $00, or by the desired persistent
//! mask. Key-on in Geolith neither clears a flag nor tests it to decide whether
//! to restart. In Geolith/ymfm the end is latched even during a mask. Removing
//! the mask can thus expose an end that occurred while masked. `neocd_libretro`
//! and `FBNeo` suppress the latch at a masked end. The die-derived model holds
//! the flag clear while masked. The wiki also reports that failing to clear a
//! pending flag inhibits sound on a subsequent key-on. Adopt the Geolith
//! observable status and playback behaviour pending [U-0748]. The owner's FMV
//! driver explicitly clears/unmasks before rotating between its two halves.
//! Hong Kong 97 uses end-flag restarts for music with other lanes for effects.
//! These are driver observations. \[1] “ADPCM-A Synthesis Process” (official
//! for clear then enable and flag assignment), \[11], `ref:
//! Geolith@b165a0d:src/ymfm/ymfm_opn.c:851-854,936-940,1024-1031`, `ref:
//! Geolith@b165a0d:src/ymfm/ymfm_adpcm.c:174-187,355-377`, `ref:
//! neocd_libretro@b1e04c7:src/3rdparty/ym/ym2610.cpp:2280-2289,3163-3177`,
//! `ref: FBNeo@c6e0c69:src/burn/snd/fm.c:2754-2764,4235-4257`, `ref:
//! YM2608-LLE@7a2aca7:fmopna_impl.c:5578-5606` (single-source per divergence).
//! FMV Z80, lines 100–133, and owner source `archived Neo Geo CD port
//! reference@bf74576:docs/architecture.md:100-108` (single-source per driver).
//! ## 5. ADPCM-B on CD (documentation only)
//!
//! Yamaha's discrete OPNB has a separate variable-rate Delta-T channel. Its
//! external memory interface drives PA8–11 and multiplexes lower address and
//! read data on PAD0–7. PMPX strobes the two address halves, and /POE enables
//! reading external sample memory during the input phase of PAD0–7. A normal
//! Start on the chip requests playback from that interface. CPU writes target
//! its parameter/control registers through ports $04/$05. They do not upload
//! PCM to that bus. The generic chip can report its end on $06.D7. \[1] §§3, 5
//! and “ADPCM-B Register Functions” (official), \[2] (single-source for strobe
//! sequence).
//!
//! ```text
//! Bank A            Documented ADPCM-B use
//! $10               D7 start, D4 repeat, D0 reset
//! $11               D7 left and D6 right enables
//! $12/$13, $14/$15  Start and end block low/high, in 256-byte units
//! $19/$1A           Delta-N low/high
//! $1B               Level
//! $1C               Common flag register, D7 selects B for clear and mask
//! ```
//!
//! On Neo Geo CD the board supplies PCM memory for A only. No B memory
//! transaction changes that RAM, and starting B has no defined sample source.
//! The discrete pin levels (unconnected vs pulled, and the sampled value), any
//! equivalent internal connection on YSA/YSA2, and the resulting B output or
//! end flag after a deliberate start are unknown. [U-0749] records the missing
//! pin evidence. \[11], Desk CD lines 13–24, \[12], \[13] and \[14]
//! (single-source for the physical descriptions). MAME's CD driver maps space 0
//! only, which supports the absent-memory interpretation. Geolith CD and `FBNeo`
//! CD instead point both sample spaces at the same PCM allocation.
//! `neocd_libretro` passes the RAM as A only and its default source build omits B
//! handling. The board-specific scope of M-NGCD is A-only PCM playback. No
//! ADPCM-B playback, pin or flag semantics are required for I-NG-OPNB1. Fixed
//! core behaviour until [U-0749] is settled: a B start produces no output and
//! does not set the B end flag. This departs from Geolith and `FBNeo`, which
//! alias PCM RAM into the B space. `ref:
//! MAME@7713cf7:src/mame/snk/neogeocd.cpp:976-979,1112-1116`, `ref:
//! MAME@7713cf7:src/devices/sound/ymopn.cpp:166-215`, `ref:
//! Geolith@b165a0d:src/geo_cd.c:2010-2018`, `ref:
//! Geolith@b165a0d:src/geo_ymfm.c:54-67`, `ref:
//! FBNeo@c6e0c69:src/burn/drv/neogeo/neo_run.cpp:4283-4287,4483-4493`, `ref:
//! neocd_libretro@b1e04c7:src/neogeocd.cpp:65-66`, `ref:
//! neocd_libretro@b1e04c7:src/3rdparty/ym/ym2610.cpp:3145-3161` (single-source
//! per emulator configuration).
//! ## 6. Output and CD board mixing
//!
//! ### 6.1 OPNB serial output and board variants
//!
//! The discrete chip provides OP0 serial data, ΦS serial clock and SH1/SH2
//! sample strobes for the two channels. FM and ADPCM share the digital path.
//! The mono SSG pin has its own analogue path. The YM3016 takes a **16-bit
//! linear serial word** per channel with selectable binary or two's-complement
//! coding and converts it internally with a ten-bit mantissa and seven exponent
//! steps. The wire format has no exponent field. In the discrete path the
//! die-derived model sends the low bit first and uses an offset-binary center
//! ($8000), consistent with the front-loader schematic tying FORM high. SH1/SH2
//! latch the channels onto separate hold outputs. The exact strobe aperture,
//! saturation end codes and analog reconstruction remain [U-0754]. \[1] §§3 and
//! 5, \[15] YM3016 outline and block diagram (official for chip and format),
//! \[16], \[17], `ref: YM2608-LLE@7a2aca7:fmopna_impl.c:5399-5462,5509-5512`
//! (single-source per board and die model).
//!
//! ```text
//! Board evidence                 FM/ADPCM route                                                                                                                                              CD-DA and SSG
//! Front loader CD-ANA-2          YM3016, then buffered left/right analogue outputs                                                                                                           LC78815 converts CD-DA independently. The discrete SSG feed goes through AC3 into both sides. RCA stereo and a summed mono branch are shown. [17], [18] (single-source (NeoGeo Development Wiki), board trace)
//! Early top loader NEO-CDA3-1    Discrete YM2610/YM3016                                                                                                                                      Separate LC78815 for CD-DA, analogue stages on NEO-CDA3-1. [19], [20] (single-source (NeoGeo Development Wiki))
//! NEO-YSA top loader NEO-CDA4-1  YSA combines OPNB with other sound logic, feeding LC78815-compatible words to a second LC78815                                                              One LC78815 per digital source. Exact SSG routing and gain on this revision are open. [13], [19], [21] (single-source (NeoGeo Development Wiki))
//! CDZ                            Board family associated with NEO-YSA2. The chip supports an external stereo DAC such as BU9480F. The exact DAC/SSG/mixer wiring by board revision is open.  Use the same initial digital mix policy for this profile pending [U-0750]. [14], [22] (single-source (NeoGeo Development Wiki))
//! ```
//!
//! **Front-loader relative analogue gains.** Each summing node receives
//! buffered FM/ADPCM through 10 kΩ (R43/R46), CD-DA through 13 kΩ (R42/R45) and
//! AC-coupled SSG through 10 kΩ (R44/R47). For identical upstream voltages at
//! midband the weight of the CD-DA input relative to the FM/ADPCM input is
//! therefore 10/13 (about −2.28 dB). The op-amp stage has a nominal midband
//! voltage gain of 3 at its input node from the 2 kΩ / 1 kΩ feedback network.
//! Those ratios alone cannot give relative amplitude per digital count. The DAC
//! references, SSG source impedance and input loading matter. The schematic has
//! no user-programmable gain stage or common CD-DA mute switch in the summing
//! network. \[17] R42–R53, AC3–AC7 (single-source (`NeoGeo` Development Wiki),
//! [U-0750] for calibrated gain and response).
//! ### 6.2 CD-DA routing, mute and transitions
//!
//! The front drive connector has a MUTE signal, and the wiki identifies a MUTE
//! bit in the drive status register $FF0167. It also labels $FF0017 a possible
//! audio/data or mute control and $FF01FC/$FF01FE tentative CD audio controls.
//! This evidence does not settle a software-controlled fader, pin polarity, or
//! where and when the mute is applied. Geolith returns $00 for $FF0167 and
//! $FF0017 and accepts writes without audio effects. Keep these out of the
//! mixer baseline until [U-0751] is resolved. \[23], \[24], \[17], `ref:
//! Geolith@b165a0d:src/geo_cd.c:983-1012,1062-1073` (single-source per
//! observation).
//!
//! ```text
//! Reference       Observed model of output
//! Geolith         Chip-native FM+ADPCM clamp, then add mono SSG to both sides and clamp. Normal CD output resamples this chip mix via Speex and adds CD-DA with unit gain and saturation. Raw wrapper output omits CD-DA. CD-DA supply is driven by the host mix batch, with a sector cursor independent of the drive cursor. Stop, seek, pause and data playback withdraw the CD stem. Play and move-to-track set a new sector cursor immediately in the command model. Resume starts at the drive's sector, discarding the previous within-sector phase. Missing/non-audio/lead-out sectors produce zero in the audio reader. `ref: Geolith@b165a0d:src/geo_ymfm.c:129-147`, `ref: Geolith@b165a0d:src/geo_mixer.c:62-96`, `ref: Geolith@b165a0d:src/geo_cd.c:365-375,492-567,589-613,1759-1791,1827-1865` (single-source (Geolith)).
//! neocd_libretro  Selects a CD-DA buffer at frame start if the drive is playing audio, then sums it per side with the YM output at unit weights and saturates. This applies a distinct frame/buffer policy near transitions. `ref: neocd_libretro@b1e04c7:src/audio.cpp:59-85`, `ref: neocd_libretro@b1e04c7:src/audiobuffer.h:86-105` (single-source (neocd_libretro)).
//! MAME            Inherits SSG routing 0.84 into each side, FM/ADPCM 0.98 per side, and routes CD-DA at 0.50 per side in the shared controller, explicitly provisional. The Neo CD driver lists CD-DA continuing during loading as a known gap. The shared controller's Sega CD fader is not evidence that the NGCD board implements one. `ref: MAME@7713cf7:src/mame/snk/neogeo.cpp:1960-1973`, `ref: MAME@7713cf7:src/mame/snk/neogeocd.cpp:8-17,1085-1116`, `ref: MAME@7713cf7:src/mame/shared/megacdcd.cpp:1082-1098,1145-1153` (single-source (MAME)).
//! FBNeo           Uses FM/ADPCM gains 1.00 and SSG 0.20 in its own source units, then adds CD audio when the decoder is in audio mode. The disc backend has a volume scalar and ends this playback at the track boundary. Its numeric source scales differ from ymfm. `ref: FBNeo@c6e0c69:src/burn/drv/neogeo/neo_run.cpp:4283-4293,5283-5286`, `ref: FBNeo@c6e0c69:src/intf/cd/cd_img.inc:1845-1879,1910-1945` (single-source (FBNeo)).
//! ```
//!
//! **Baseline audio transitions.** Gate the CD-DA stem by the emulated
//! transport's audio-active interval. Data mode, seek, pause, stop, no media,
//! and unreadable/non-audio portions output zero on the CD stem. Continue OPNB
//! and SSG under those transitions. Upon start or track change the new CD
//! source appears at the first audio frame delivered by the drive, without a
//! synthetic fade or an overlap with old samples. the NGCD drive/decoder
//! modules (`crates/top-core/src/ngcd/drive.rs`,
//! `crates/top-core/src/ngcd/decoder.rs`) owns when a command takes effect and
//! where resume places the drive cursor. Use Geolith's sector-boundary resume
//! only if the drive spec adopts it. The physical mute-to-output delay,
//! possible ramp, disc-audio de-emphasis and whether paused media retain a
//! sub-sector position are unverified ([U-0751]). Baseline gating follows the
//! Geolith state decisions above. The exact time boundary and single native
//! cursor are project policy.
//!
//! The $FF0188/$FF018A level registers belong to the drive. The wiki describes
//! bit-reversed 16-bit two's-complement observations of native CD-DA in its DAC
//! wiring. Geolith reads the next frame from its current cached sector,
//! returning zero if no cache frame is available or playback is disabled. Feed
//! an equivalent observation from the timestamped CD-DA source per the drive
//! spec. Use the raw CD source sample, before board gain, resampling or mixing.
//! \[25], `ref: Geolith@b165a0d:src/geo_cd.c:1046-1053,1834-1864`
//! (single-source (`NeoGeo` Development Wiki) for hardware format, single-source
//! (Geolith) for cache behaviour).
//! ### 6.3 Deterministic 48 kHz projection proposal
//!
//! The following is a project projection under ADR-0005
//! (`docs/adr/0005-presentation-enhancement-integrity.md`) §4. It describes
//! integers and time cuts for ADR-0016. Host wrapper clipping and per-field
//! rate correction are reference observations above.
//!
//! 1. Put the FM (144 clock), ADPCM-A (432 clock), SSG (32 clock) and CD-DA
//!    (1/44,100 second) events on one exact rational machine timeline. Derive
//!    FM/ADPCM/SSG periods from the selected board clock. Use integer phase and
//!    an exclusive advance cut. In the initial sample-level policy, finish
//!    transport and YM internal deadlines at a tick before admitting a
//!    same-tick CPU register write. Chip timer and producer edges from that
//!    tick can be specified in priority order by ADR-0016. Preserve both the
//!    pending write and device phases where a cut stops at the tie.
//!
//! 2. Expose stereo signed OPNB DAC words after its FM+ADPCM saturation,
//!    zero-biased mono SSG transfer units scaled per §3, and raw signed stereo
//!    CD-DA frames. Channels update independently. Use Geolith's input weights
//!    of one in these normalized reference units for initial canonical output.
//!    Centering, analogue response, alternate board weights, and any
//!    fixed-point anti-alias filter require a revisioned profile. The
//!    front-board resistor calculation provides a measurement target for that
//!    profile.
//!
//! 3. For the first deterministic projection use a zero-order hold of each
//!    source, with zero initial levels, and integrate each held value over the
//!    canonical output interval, split at every native source or gate change.
//!    Compute from exact durations. Anchor intervals at power-on. Index 0 is
//!    the initial silent value at time zero. For n ≥ 1, index n covers the
//!    interval ending at n/48,000 seconds, with a value at that right edge. Use
//!    the same exclusive cut and index conventions as ADR-0005. Do not form an
//!    interval from future audio or accumulate field-rounded sample counts.
//!    Carry widened signed areas through the mix and divide only at conversion.
//!    Choose signed truncation toward zero and final saturation to signed i16.
//!    The OPNB DAC clip in step 2 is a chip operation. Host-reference
//!    intermediate saturation of the SSG/OPNB sum is omitted entirely from this
//!    projection.
//!
//! 4. Save the output phase/index, all held source values and partial areas,
//!    OPNB phase/timers/latches, each ADPCM-A half-byte/byte position, PCM RAM,
//!    CD transport/sample cursor, and any filter and gain revision state. A
//!    read of CD amplitude and an absent audio sink change none of those
//!    phases. With a transport discontinuity apply the gate at the resolved
//!    tick and retain pre-edge area already accrued. The same cut sequence,
//!    regrouped into multiple audio batches or restored midway, must yield the
//!    same indexed frames. The output profile and any filter history affect
//!    save-state, movie and netplay identity. ADR-0005
//!    (`docs/adr/0005-presentation-enhancement-integrity.md`) §§4, 10.
//!
//! The proposed area integration has a box response. A short SSG tone period or
//! certain noise settings can still alias to the audible band. Decide in
//! ADR-0016 whether the first revision gets a causal integer low-pass and DC
//! blocker, their coefficients and delays, and the relative board gains.
//! Preserve the exact grid and signed conversion in any later profile. This is
//! a projection limitation rather than an observed hardware frequency response.
//! ## 7. Evidence, divergences and verification
//!
//! ### 7.1 Source selection
//!
//! **Geolith with its bundled ymfm port is the primary reference for observable
//! digital chip behaviour at native sample cadence.** Upstream ymfm and MAME's
//! vendored C++ ymfm are the same lineage, so agreement across these three
//! counts as one implementation for confidence. `neocd_libretro` and `FBNeo`
//! descend from the older MAME FM family and provide a second lineage where
//! they agree with ymfm. Use Yamaha for published semantics and prefer board
//! evidence for physical connections, including the absence of B sample RAM.
//! Use the alternate references to isolate wrapper effects and document
//! divergences.
//!
//! For pin/edge questions YM2608-LLE is the strongest candidate for a
//! **second** chip oracle because it explicitly derives YM2610/2610B from dies,
//! models the clock phases, and exposes the ADPCM and DAC pins. Its CSM load
//! edge and masked EOS already provide discriminating probes. Treat its
//! inferences with the cited scope and seek a timed physical capture before
//! replacing the compatibility baseline. Nuked-OPNB is an earlier work in
//! progress with register and FM timing scaffolding. Its published read
//! interface only implements the low data read, and the inspected revision has
//! no complete ADPCM/noise/serial-audio oracle. Nuked-OPN2 in the MD spec
//! derives a different chip family. No evidence of a complete board-level cycle
//! oracle for any CD revision was found in the pinned engines, die
//! repositories, Yamaha manual or CD-board notes. `ref:
//! ymfm@7c14828:README.md:1-37`, `ref:
//! MAME@7713cf7:src/devices/sound/ymopn.h:86-95,127-134`, `ref:
//! YM2608-LLE@7a2aca7:README.md:1-11`, `ref:
//! YM2608-LLE@7a2aca7:fmopna_impl.c:944-987,5386-5467,5578-5607`, `ref:
//! Nuked-OPNB@9d38c79:opnb.c:19-24,617-649`, the YM2612 spec
//! (`crates/top-opn2/src/lib.rs`) “Claims, citations and confidence”.
//!
//! The reference pass was source-only. Geolith initializes its YM at medium
//! fidelity, meaning one mixed FM/ADPCM sample per FM period and an averaged
//! SSG contribution. The Geolith CD BIOS busy-wait patches, skip-loading
//! fast-forward, DMA length workaround and disable-ADPCM-wrap option are all
//! disabled for the baseline. Read their disabled paths and defaults. The DMA
//! workaround fixes a sample upload pointer in a known game and must not be
//! used to infer stock audio behaviour. The source's raw audio path and Speex
//! host path use different CD routing. Read the normal resampled path for the
//! board comparison. No trace from any active hack or from BIOS/media execution
//! is cited. `ref: Geolith@b165a0d:src/geo_ymfm.c:43-44,116-121,150-153`, `ref:
//! Geolith@b165a0d:libretro/libretro_core_options.h:323-381`, `ref:
//! Geolith@b165a0d:src/geo_cd.c:740-783,1912-1954`, `ref:
//! Geolith@b165a0d:src/geo_mixer.c:62-96`.
//!
//! ```text
//! Reference                                                                            Revision
//! [26]                                                                                 `b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43`
//! [27]                                                                                 `b1e04c738cb48a1dae0574b8877f6a116d270ca1`
//! [28]                                                                                 `7713cf7196a5f412c206117ce2c0d01320e5379f`
//! [29]                                                                                 `c6e0c6995e71524e90757740645c857257cefd44`
//! [30]                                                                                 `7c14828549bcfc0fde5347aa32518eb25386d68b`
//! [31]                                                                                 `7a2aca7b6830b96e48e3a4e1a40d15525993fa60`
//! [32]                                                                                 `9d38c79294390401349b1be65fe46de6c8e04b1e`
//! Tower YM2612 spec and top-opn2                                                       `c08cb917d5b0b4dacd6202b42b1209877f757f1a`
//! archived project notes CD and cartridge notes, archived ADPCM and codecs wiki pages  `7928a1d1da4e0d0620e85539629aee9c7418306f`
//! Owner's FMV project                                                                  `0fc8cef97b705b71084c2ef0189ed3e093791dff`
//! Owner's Hong Kong 97 project                                                         `bf74576a5fc2f258d3ff4b73f6f3f0464b020cb4`
//! ```
//!
//! ### 7.2 Synthetic acceptance cases
//!
//! ```text
//! Exercise                                                                                                                                                                               Baseline observation
//! Address A, address B, data A, data B. Read all four ports with distinct registers selected.                                                                                            One active write selection. Cross-bank data discarded. Busy and timer flags at $04, EOS at $06, $FF ID selection reads 1 on $05.
//! Sweep writes across FM update edges with one or several matched data writes.                                                                                                           Geolith busy countdown addition and sample-phase clear. Test Yamaha's safe waits separately from intentionally early writes.
//! Start both timers with minimum reload, enable both flags, then clear A while B remains set.                                                                                            IRQ remains asserted until B clears. Inspect first B update at different divider phases and the next steady period.
//! Key all four operators separately in each of six slot numbers and test algorithms 0–7 at hard left/right.                                                                              Only slots 2/3/5/6 sound. Correct split pitch and operator routing. Probe CSM modes 10 and 11 separately.
//! SSG tone-only, noise-only, both gated, all gates bypassed, each envelope shape and zero periods.                                                                                       Compare native SSG counters, levels and output, including shape restart halfway through a period.
//! Upload synthetic 256-byte block and play one voice at start=end. Test both nibbles, step index rails, positive and negative predictor wrap, a live end edit, and keying while active.  Exactly 512 decoded steps for an unmodified block, flag on the following would-be high-nibble step. Test masked EOS removal and clear/rearm as independent cases.
//! CD-DA synthetic stereo counter on a data/audio mixed disc. Start, seek/restart, pause and resume while OPNB sustains.                                                                  Only valid audio frames are in the CD stem. The YM continues. Check raw level readouts and no audio pitch change under drive speed enhancements.
//! Save/restore between PCM nibbles, mid-SSG ramp and mid-CD-DA sector while an output interval is partial.                                                                               Equal samples and indices with no sink and with different batching. Do not require commercial assets or firmware material for chip fixtures.
//! ```
//!
//! ### 7.3 ADR-0016 decisions and open evidence
//!
//! - Choose chip and host timeline ratios for each board after resolving the
//!   system clock evidence. Specify CPU writes and reads, timers, DRAM fetches
//!   and audio edges at equal time, and the origin of the native and 48 kHz
//!   intervals. [U-0745], [U-0752], [U-0753].
//!
//! - Decide crate ownership for shared arithmetic versus the OPNB-specific
//!   timing and output. Adopt the sample-level Geolith/ymfm FM baseline and
//!   decide when OPNB pin fidelity takes precedence, with focused tests for
//!   CSM, pitch writes and ADPCM-A flags. [U-0746], [U-0748], [U-0754].
//!
//! - Set the initial board audio gain/filter profile, CD-DA transport gate and
//!   serialization. Later calibrations need distinct identities. [U-0747],
//!   [U-0750], [U-0751].
//!
//! - Specify missing-memory handling for the NGCD profile without adding
//!   ADPCM-B playback to its implementation milestone. [U-0749], [U-0753].
//!
//! - Fix the SSG centering/DC policy and the integer order of its 2/3 scaling
//!   before goldens are frozen (§3, §6).
//!
//! This spec filed U-0745..U-0754; U-0755..U-0759 stay reserved for it.
//!
//! # Known unknowns
//!
//! - [U-0752] — Neo Geo CD sound clock by board
//! - [U-0745] — OPNB write acceptance, busy and reset
//! - [U-0754] — OPNB FM strobes and serial DAC apertures
//! - [U-0746] — OPNB CSM trigger edges and level latch
//! - [U-0747] — OPNB SSG counter phase and zero periods
//! - [U-0750] — Neo Geo CD board gain and analogue response
//! - [U-0748] — ADPCM-A masked EOS and voice restart
//! - [U-0753] — PCM RAM address decode and simultaneous accesses
//! - [U-0749] — Neo Geo CD unused ADPCM-B bus
//! - [U-0751] — CD-DA mute, transition and de-emphasis
//!
//! # References
//!
//! 1. Yamaha OPNB, [Yamaha
//!    OPNB](https://www.ajworld.net/neogeodev/ym2610am_en.html)
//!
//! 2. ADPCM bus, [ADPCM
//!    bus](https://wiki.neogeodev.org/index.php?title=YM2610_ADPCM_bus&oldid=9252)
//!
//! 3. Timers,
//!    [Timers](https://wiki.neogeodev.org/index.php?title=YM2610_timers&oldid=6826)
//!
//! 4. Z80 I/O, [Z80 I/O](https://wiki.neogeodev.org/index.php/Z80_port_map)
//!
//! 5. Registers,
//!    [Registers](https://wiki.neogeodev.org/index.php/YM2610_registers)
//!
//! 6. Z80/YM2610,
//!    [Z80/YM2610](https://wiki.neogeodev.org/index.php/Z80/YM2610_interface)
//!
//! 7. FM, [FM](https://wiki.neogeodev.org/index.php/FM)
//!
//! 8. SSG, [SSG](https://wiki.neogeodev.org/index.php/SSG)
//!
//! 9. DRAM, [DRAM](https://wiki.neogeodev.org/index.php?title=DRAM&oldid=4931)
//!
//! 10. ADPCM codecs, [ADPCM
//!     codecs](https://wiki.neogeodev.org/index.php?title=ADPCM_codecs&oldid=6478)
//!
//! 11. ADPCM,
//!     [ADPCM](https://wiki.neogeodev.org/index.php?title=ADPCM&oldid=9253)
//!
//! 12. NEO-VOC, [NEO-VOC](https://wiki.neogeodev.org/index.php/NEO-VOC)
//!
//! 13. NEO-YSA,
//!     [NEO-YSA](https://wiki.neogeodev.org/index.php?title=NEO-YSA&oldid=5507)
//!
//! 14. NEO-YSA2,
//!     [NEO-YSA2](https://wiki.neogeodev.org/index.php?title=NEO-YSA2&oldid=8117)
//!
//! 15. Yamaha YM3016, [Yamaha
//!     YM3016](https://bitsavers.trailing-edge.com/components/yamaha/1990_Yamaha_LSI_Condensed_Catalog.pdf#page=34)
//!
//! 16. YM3016,
//!     [YM3016](https://wiki.neogeodev.org/index.php?title=YM3016&oldid=5693)
//!
//! 17. Front schematic, [Front
//!     schematic](https://wiki.neogeodev.org/images/e/ef/Cd-ana-2_audio_schem.png)
//!
//! 18. Front PCB, [Front
//!     PCB](https://wiki.neogeodev.org/index.php?title=CD-ANA-2_board&oldid=5393)
//!
//! 19. Top PCB, [Top
//!     PCB](https://wiki.neogeodev.org/index.php?title=NEO-CDA_board&oldid=6225)
//!
//! 20. CDM3-2,
//!     [CDM3-2](https://wiki.neogeodev.org/index.php?title=NEO-CDM3-2_board&oldid=5318)
//!
//! 21. CDM4-1,
//!     [CDM4-1](https://wiki.neogeodev.org/index.php?title=NEO-CDM4-1_board&oldid=5319)
//!
//! 22. CDZ, [CDZ](https://wiki.neogeodev.org/index.php?title=CDZ&oldid=4971)
//!
//! 23. CD drive, [CD drive](https://wiki.neogeodev.org/index.php/CD_drive)
//!
//! 24. CD register map, [CD register
//!     map](https://wiki.neogeodev.org/index.php?title=Memory_mapped_registers&oldid=9288)
//!
//! 25. CD samples, [CD
//!     samples](https://wiki.neogeodev.org/index.php?title=Reading_CDDA_sound_levels&oldid=8302)
//!
//! 26. Geolith,
//!     [Geolith](https://github.com/libretro/geolith-libretro/tree/b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43)
//!
//! 27. `neocd_libretro`,
//!     [neocd_libretro](https://github.com/libretro/neocd_libretro/tree/b1e04c738cb48a1dae0574b8877f6a116d270ca1)
//!
//! 28. MAME,
//!     [MAME](https://github.com/mamedev/mame/tree/7713cf7196a5f412c206117ce2c0d01320e5379f)
//!
//! 29. `FBNeo`,
//!     [FBNeo](https://github.com/finalburnneo/FBNeo/tree/c6e0c6995e71524e90757740645c857257cefd44)
//!
//! 30. ymfm,
//!     [ymfm](https://github.com/aaronsgiles/ymfm/tree/7c14828549bcfc0fde5347aa32518eb25386d68b)
//!
//! 31. YM2608-LLE,
//!     [YM2608-LLE](https://github.com/nukeykt/YM2608-LLE/tree/7a2aca7b6830b96e48e3a4e1a40d15525993fa60)
//!
//! 32. Nuked-OPNB,
//!     [Nuked-OPNB](https://github.com/nukeykt/Nuked-OPNB/tree/9d38c79294390401349b1be65fe46de6c8e04b1e)
//!
//! [U-0752]: archived source
//! [U-0745]: archived source
//! [U-0754]: archived source
//! [U-0746]: archived source
//! [U-0747]: archived source
//! [U-0750]: archived source
//! [U-0748]: archived source
//! [U-0753]: archived source
//! [U-0749]: archived source
//! [U-0751]: archived source
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

mod adpcm;
mod arithmetic;
mod fm;
mod ssg;
mod tables;

use adpcm::Adpcm;
use fm::Fm;
use ssg::Ssg;
use top_state::pod_struct;
use top_time::NgcdTimebase as Grid;

pub const FM_PERIOD: u64 = 144 * Grid::YM;
pub const SSG_PERIOD: u64 = 32 * Grid::YM;
pub const ADPCM_PERIOD: u64 = 432 * Grid::YM;

#[derive(Clone, Copy)]
struct Timers {
    a_load: u16,
    b_load: u8,
    control: u8,
    a_left: u16,
    b_left: u16,
    divider: u8,
    flags: u8,
}

pod_struct!(Timers {
    1 => a_load: u16 => 0..1024, 2 => b_load: u8, 3 => control: u8,
    4 => a_left: u16 => 0..1025, 5 => b_left: u16 => 0..4097,
    6 => divider: u8 => 0..16, 7 => flags: u8 => 0..4,
});

impl Timers {
    const RESET: Self = Self {
        a_load: 0,
        b_load: 0,
        control: 0,
        a_left: 0,
        b_left: 0,
        divider: 0,
        flags: 0,
    };

    fn control(&mut self, data: u8) {
        self.flags &= !(data >> 4 & 3);
        if data & 1 == 0 {
            self.a_left = 0;
        } else if self.a_left == 0 {
            self.a_left = 1024 - self.a_load;
        }
        if data & 2 == 0 {
            self.b_left = 0;
        } else if self.b_left == 0 {
            self.b_left = 16 * (256 - u16::from(self.b_load)) - u16::from(self.divider);
        }
        self.control = data;
    }

    fn clock(&mut self) -> bool {
        self.divider = (self.divider + 1) & 15;
        let mut csm = false;
        if self.a_left != 0 {
            self.a_left -= 1;
            if self.a_left == 0 {
                self.a_left = 1024 - self.a_load;
                self.flags |= (self.control >> 2) & 1;
                csm = self.control >> 6 == 2;
            }
        }
        if self.b_left != 0 {
            self.b_left -= 1;
            if self.b_left == 0 {
                self.b_left = 16 * (256 - u16::from(self.b_load));
                self.flags |= (self.control >> 2) & 2;
            }
        }
        csm
    }

    fn valid(self) -> bool {
        (self.a_left != 0) == (self.control & 1 != 0)
            && (self.b_left != 0) == (self.control & 2 != 0)
            && (self.b_left == 0 || (self.b_left + u16::from(self.divider)) % 16 == 0)
    }
}

/// Chip continuation at a board cut. PCM RAM belongs to the board.
#[derive(Clone, Copy)]
pub struct Opnb {
    select: u16,
    busy: u64,
    next_fm: u64,
    next_ssg: u64,
    next_adpcm: u64,
    timers: Timers,
    fm: Fm,
    ssg: Ssg,
    adpcm: Adpcm,
}

pod_struct!(Opnb {
    1 => select: u16 => 0..512, 2 => busy: u64, 3 => next_fm: u64, 4 => next_ssg: u64,
    5 => next_adpcm: u64, 6 => timers: Timers, 7 => fm: Fm, 8 => ssg: Ssg, 9 => adpcm: Adpcm,
});

/// One addressable OPNB voice stem, used only to filter the mixed output
/// of [`Opnb::service_solo`]. Valid indices are `Fm(0..=3)`, `Ssg(0..=2)`
/// and `AdpcmA(0..=5)`; out-of-range indices produce silence instead of
/// panicking. The selection is a runtime argument and is never stored in
/// chip savestate.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Stem {
    Fm(u8),
    Ssg(u8),
    AdpcmA(u8),
}

#[derive(Clone, Copy, Default)]
pub struct Stems {
    pub dac: Option<[i16; 2]>,
    pub ssg: Option<[u16; 3]>,
}

impl Opnb {
    pub const PATH: [u8; 4] = *b"OPNB";
    pub const CHUNK: [u8; 4] = *b"OPNB";
    pub const VERSION: u16 = 1;
    #[must_use]
    pub const fn power_on(at: u64) -> Self {
        Self {
            select: 0,
            busy: 0,
            next_fm: at.saturating_add(FM_PERIOD),
            next_ssg: at.saturating_add(SSG_PERIOD),
            next_adpcm: at.saturating_add(ADPCM_PERIOD),
            timers: Timers::RESET,
            fm: Fm::RESET,
            ssg: Ssg::RESET,
            adpcm: Adpcm::RESET,
        }
    }

    /// The sound-only strobe resets the engines while keeping the board clock
    /// deadlines, address selection and wrapper busy countdown (§1.3).
    pub fn reset_sound(&mut self) {
        self.timers = Timers::RESET;
        self.fm = Fm::RESET;
        self.ssg = Ssg::RESET;
        self.adpcm = Adpcm::RESET;
    }

    #[must_use]
    pub const fn irq(&self) -> bool {
        self.timers.flags != 0
    }

    #[must_use]
    pub fn next(&self) -> u64 {
        self.next_fm.min(self.next_ssg).min(self.next_adpcm)
    }

    #[must_use]
    pub fn read(&self, port: u8) -> u8 {
        match port {
            4 => self.timers.flags | (u8::from(self.busy != 0) << 7),
            5 => match self.select {
                0..=13 => self.ssg.read(self.select.to_le_bytes()[0]),
                14 | 15 => 0xff,
                0xff => 1,
                _ => 0,
            },
            6 => self.adpcm.status(),
            _ => 0,
        }
    }

    /// Apply a port strobe after the device deadlines at the same tick.
    pub fn write(&mut self, port: u8, data: u8) {
        match port {
            4 | 6 => self.select = u16::from_le_bytes([data, (port - 4) / 2]),
            5 | 7 => {
                let [addr, bank] = self.select.to_le_bytes();
                if bank == (port - 5) / 2 {
                    self.busy = self.busy.saturating_add(192);
                    self.write_data(bank, addr, data);
                }
            }
            _ => {}
        }
    }

    fn write_data(&mut self, bank: u8, addr: u8, data: u8) {
        match (bank, addr) {
            (0, 0..=13) => self.ssg.write(addr, data),
            // OPNB §5: Neo Geo CD has no source for ADPCM-B.
            (0, 0x10..=0x1b) => {}
            (0, 0x1c) => self.adpcm.mask(data),
            (0, 0x24) => self.timers.a_load = (self.timers.a_load & 3) | (u16::from(data) << 2),
            (0, 0x25) => self.timers.a_load = (self.timers.a_load & !3) | u16::from(data & 3),
            (0, 0x26) => self.timers.b_load = data,
            (0, 0x27) => self.timers.control(data),
            (1, 0..=0x2d) => self.adpcm.write(addr, data),
            _ => self.fm.write(usize::from(bank), addr, data),
        }
    }

    /// Service the producer and timer edges due at this tick, before any
    /// same-tick CPU access. The caller schedules `next()` as a board event.
    pub fn service(&mut self, at: u64, pcm: &[u8]) -> Stems {
        self.service_solo(at, pcm, None)
    }

    /// Like [`Opnb::service`], but filter the mixed output to one stem.
    ///
    /// Every timer, FM channel, SSG channel and ADPCM-A voice clocks
    /// identically regardless of `solo`, so chip state stays bit-identical
    /// to full-mix playback; only the emitted stems are filtered. With
    /// `solo == None` the output is exactly the full mix. When neither the
    /// full mix nor any individual stem clips to `i16`, the sum of the
    /// ten DAC solos (`Fm(0..4)` and `AdpcmA(0..6)`) equals the full DAC
    /// output, and the three `Ssg(0..3)` lanes reconstruct the full SSG
    /// vector.
    pub fn service_solo(&mut self, at: u64, pcm: &[u8], solo: Option<Stem>) -> Stems {
        debug_assert!(at <= self.next());
        let mut stems = Stems::default();
        let fm_due = at == self.next_fm;
        let csm = fm_due && self.timers.clock();
        if at == self.next_ssg {
            self.next_ssg = at.saturating_add(SSG_PERIOD);
            let raw = self.ssg.clock();
            stems.ssg = Some(match solo {
                None => raw,
                Some(Stem::Ssg(ch)) => {
                    let mut filtered = [0; 3];
                    if let Some(lane) = filtered.get_mut(usize::from(ch)) {
                        *lane = raw[usize::from(ch)];
                    }
                    filtered
                }
                Some(_) => [0; 3],
            });
        }
        if at == self.next_adpcm {
            self.next_adpcm = at.saturating_add(ADPCM_PERIOD);
            self.adpcm.clock(pcm);
        }
        if fm_due {
            self.next_fm = at.saturating_add(FM_PERIOD);
            self.busy = self.busy.saturating_sub(144);
            let fm_solo = match solo {
                None => None,
                Some(Stem::Fm(ch)) => Some(usize::from(ch)),
                Some(_) => Some(usize::MAX),
            };
            let mut stereo = self.fm.clock_solo(self.timers.control >> 6, csm, fm_solo);
            match solo {
                None => self.adpcm.mix(&mut stereo),
                Some(Stem::AdpcmA(voice)) => self.adpcm.mix_solo(&mut stereo, Some(voice)),
                Some(_) => self.adpcm.mix_solo(&mut stereo, Some(u8::MAX)),
            }
            stems.dac = Some(
                stereo.map(|x| i16::try_from(x).unwrap_or(if x < 0 { i16::MIN } else { i16::MAX })),
            );
        }
        stems
    }

    #[must_use]
    pub fn valid_at(&self, cut: u64) -> bool {
        let valid_edge = |next: u64, period: u64| next >= cut && next - cut <= period;
        valid_edge(self.next_fm, FM_PERIOD)
            && valid_edge(self.next_ssg, SSG_PERIOD)
            && valid_edge(self.next_adpcm, ADPCM_PERIOD)
            && self.timers.valid()
            && self.fm.valid()
            && self.ssg.valid()
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod solo_tests {
    extern crate alloc;

    use super::*;
    use alloc::{vec, vec::Vec};

    fn reg(chip: &mut Opnb, bank: u8, address: u8, data: u8) {
        chip.write(4 + 2 * bank, address);
        chip.write(5 + 2 * bank, data);
    }

    fn solo_pcm() -> Vec<u8> {
        let patterns = [0x10u8, 0x01, 0x11, 0x21, 0x12, 0x22];
        let mut pcm = vec![0u8; 6 * 256];
        for (voice, pattern) in patterns.iter().enumerate() {
            for byte in &mut pcm[voice * 256..(voice + 1) * 256] {
                *byte = *pattern;
            }
        }
        pcm
    }

    /// Program all four FM channels, all three SSG lanes and all six
    /// ADPCM-A voices at the modest levels used by the solo tests, plus
    /// the LFO and both timers so their state is exercised too.
    fn programmed_chip() -> Opnb {
        let mut chip = Opnb::power_on(0);
        for index in 0..4u8 {
            let bank = index / 2;
            let suffix = if index % 2 == 0 { 1 } else { 2 };
            reg(&mut chip, bank, 0xa4 + suffix, 0x24 + (index & 3));
            reg(&mut chip, bank, 0xa0 + suffix, 0);
            reg(&mut chip, bank, 0xb0 + suffix, 7);
            reg(&mut chip, bank, 0xb4 + suffix, 0xf7);
            for offset in [0, 4, 8, 12] {
                reg(&mut chip, bank, 0x30 + suffix + offset, 1);
                // Modest total level so the four-channel full mix stays
                // well below DAC clipping for the exact-sum checks.
                reg(&mut chip, bank, 0x40 + suffix + offset, 40);
                reg(&mut chip, bank, 0x50 + suffix + offset, 31);
                reg(&mut chip, bank, 0x80 + suffix + offset, 0x0f);
            }
        }
        for code in [1u8, 2, 5, 6] {
            reg(&mut chip, 0, 0x28, 0xf0 | code);
        }
        for lane in 0..3u8 {
            reg(&mut chip, 0, 2 * lane, [2, 3, 5][usize::from(lane)]);
            reg(&mut chip, 0, 2 * lane + 1, 0);
        }
        reg(&mut chip, 0, 6, 1);
        reg(&mut chip, 0, 7, 0x38);
        reg(&mut chip, 0, 8, 15);
        reg(&mut chip, 0, 9, 11);
        reg(&mut chip, 0, 10, 7);
        reg(&mut chip, 1, 1, 0x3f);
        for voice in 0..6u8 {
            reg(&mut chip, 1, 8 + voice, 0xdf);
            reg(&mut chip, 1, 0x10 + voice, voice);
            reg(&mut chip, 1, 0x18 + voice, 0);
            reg(&mut chip, 1, 0x20 + voice, voice);
            reg(&mut chip, 1, 0x28 + voice, 0);
        }
        reg(&mut chip, 1, 0, 0x3f);
        reg(&mut chip, 0, 0x22, 0x0e);
        reg(&mut chip, 0, 0x24, 0xff);
        reg(&mut chip, 0, 0x25, 3);
        reg(&mut chip, 0, 0x26, 0xff);
        reg(&mut chip, 0, 0x27, 0x0f);
        chip
    }

    struct Run {
        chip: Opnb,
        dac: Vec<[i16; 2]>,
        ssg: Vec<[u16; 3]>,
    }

    fn run_solo(chip: &Opnb, pcm: &[u8], solo: Option<Stem>, fm_edges: usize) -> Run {
        let mut run = Run {
            chip: *chip,
            dac: Vec::new(),
            ssg: Vec::new(),
        };
        while run.dac.len() < fm_edges {
            let at = run.chip.next();
            let stems = run.chip.service_solo(at, pcm, solo);
            if let Some(dac) = stems.dac {
                run.dac.push(dac);
            }
            if let Some(ssg) = stems.ssg {
                run.ssg.push(ssg);
            }
        }
        run
    }

    fn run_full(chip: &Opnb, pcm: &[u8], fm_edges: usize) -> Run {
        let mut run = Run {
            chip: *chip,
            dac: Vec::new(),
            ssg: Vec::new(),
        };
        while run.dac.len() < fm_edges {
            let at = run.chip.next();
            let stems = run.chip.service(at, pcm);
            if let Some(dac) = stems.dac {
                run.dac.push(dac);
            }
            if let Some(ssg) = stems.ssg {
                run.ssg.push(ssg);
            }
        }
        run
    }

    #[test]
    fn service_solo_none_matches_service_bit_for_bit() {
        let pcm = solo_pcm();
        let via_service = run_full(&programmed_chip(), &pcm, 96);
        let via_solo_none = run_solo(&programmed_chip(), &pcm, None, 96);
        assert_eq!(via_service.dac, via_solo_none.dac);
        assert_eq!(via_service.ssg, via_solo_none.ssg);
        assert_eq!(via_service.chip.next(), via_solo_none.chip.next());
        assert_eq!(via_service.chip.irq(), via_solo_none.chip.irq());
        for port in [4, 5, 6, 7] {
            assert_eq!(via_service.chip.read(port), via_solo_none.chip.read(port));
        }
        assert!(via_service.dac.iter().any(|&frame| frame != [0; 2]));
        assert!(via_service.ssg.iter().any(|&frame| frame != [0; 3]));
    }

    #[test]
    fn every_solo_leaves_chip_state_bit_identical_to_full_mix() {
        let pcm = solo_pcm();
        let mut solos: Vec<Option<Stem>> = vec![None];
        for ch in 0..4u8 {
            solos.push(Some(Stem::Fm(ch)));
        }
        solos.push(Some(Stem::Fm(9)));
        for ch in 0..3u8 {
            solos.push(Some(Stem::Ssg(ch)));
        }
        solos.push(Some(Stem::Ssg(9)));
        for voice in 0..6u8 {
            solos.push(Some(Stem::AdpcmA(voice)));
        }
        solos.push(Some(Stem::AdpcmA(9)));

        let reference = run_full(&programmed_chip(), &pcm, 64);
        // Continuation in the full mix: any state divergence accumulated
        // during the solo phase shows up here.
        let reference_tail = {
            let tail = run_full(&reference.chip, &pcm, 32);
            (tail.dac, tail.ssg)
        };
        for solo in solos {
            let run = run_solo(&programmed_chip(), &pcm, solo, 64);
            assert_eq!(run.chip.next(), reference.chip.next(), "{solo:?}");
            assert_eq!(run.chip.irq(), reference.chip.irq(), "{solo:?}");
            for port in [4, 6] {
                assert_eq!(run.chip.read(port), reference.chip.read(port), "{solo:?}");
            }
            let tail = run_full(&run.chip, &pcm, 32);
            assert_eq!(tail.dac, reference_tail.0, "{solo:?}");
            assert_eq!(tail.ssg, reference_tail.1, "{solo:?}");
        }
    }

    #[test]
    fn solo_isolates_each_voice_and_unclipped_solos_sum_to_full_mix() {
        let pcm = solo_pcm();
        let full = run_full(&programmed_chip(), &pcm, 96);
        // The scenario must stay unclipped for the sum check to be exact.
        assert!(
            full.dac.iter().all(|&frame| frame != [i16::MIN; 2]
                && frame != [i16::MAX; 2]
                && frame[0] != i16::MIN
                && frame[0] != i16::MAX
                && frame[1] != i16::MIN
                && frame[1] != i16::MAX),
            "full mix clipped: {:?}",
            full.dac.iter().max()
        );
        for lane in 0..3 {
            assert!(full.ssg.iter().any(|&frame| frame[lane] != 0));
        }

        let mut fm_runs = Vec::new();
        for ch in 0..4u8 {
            let run = run_solo(&programmed_chip(), &pcm, Some(Stem::Fm(ch)), 96);
            assert!(
                run.dac.iter().any(|&frame| frame != [0; 2]),
                "Fm({ch}) silent"
            );
            assert!(
                run.ssg.iter().all(|&frame| frame == [0; 3]),
                "Fm({ch}) SSG leak"
            );
            assert_eq!(run.ssg.len(), full.ssg.len());
            fm_runs.push(run);
        }
        let mut adpcm_runs = Vec::new();
        for voice in 0..6u8 {
            let run = run_solo(&programmed_chip(), &pcm, Some(Stem::AdpcmA(voice)), 96);
            assert!(
                run.dac.iter().any(|&frame| frame != [0; 2]),
                "AdpcmA({voice}) silent"
            );
            assert!(
                run.ssg.iter().all(|&frame| frame == [0; 3]),
                "AdpcmA({voice}) SSG leak"
            );
            adpcm_runs.push(run);
        }
        for lane in 0..3u8 {
            let run = run_solo(&programmed_chip(), &pcm, Some(Stem::Ssg(lane)), 96);
            assert!(
                run.dac.iter().all(|&frame| frame == [0; 2]),
                "Ssg({lane}) DAC leak"
            );
            let keep = usize::from(lane);
            for (solo_frame, full_frame) in run.ssg.iter().zip(&full.ssg) {
                for (other, &value) in solo_frame.iter().enumerate() {
                    if other != keep {
                        assert_eq!(value, 0, "Ssg({lane}) lane {other} leak");
                    }
                }
                assert_eq!(solo_frame[keep], full_frame[keep]);
            }
        }

        for (index, &expected) in full.dac.iter().enumerate() {
            let mut sum = [0i32; 2];
            for run in fm_runs.iter().chain(&adpcm_runs) {
                sum[0] += i32::from(run.dac[index][0]);
                sum[1] += i32::from(run.dac[index][1]);
            }
            assert_eq!(
                sum,
                [i32::from(expected[0]), i32::from(expected[1])],
                "dac {index}"
            );
        }

        // Out-of-range solo indices are silent instead of panicking.
        for solo in [Stem::Fm(4), Stem::Ssg(3), Stem::AdpcmA(6)] {
            let run = run_solo(&programmed_chip(), &pcm, Some(solo), 32);
            assert!(run.dac.iter().all(|&frame| frame == [0; 2]), "{solo:?}");
            assert!(run.ssg.iter().all(|&frame| frame == [0; 3]), "{solo:?}");
        }
    }
}
