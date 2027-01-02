// SPDX-License-Identifier: MPL-2.0
//! Sega 32X system — cartridge adapter, system ASIC, VDP, PWM and Mega CD composition.
//!
//! # Used in
//!
//! Mega Drive + 32X cartridge composition (this module) and the 32XCD
//! composition in `crates/top-core/src/x32cd/` (its composition contract is
//! the header of `crates/top-core/src/x32cd/mod.rs`). SH-2 instruction execution, cache, on-chip
//! peripherals, exception entry and DMAC programming are in
//! `crates/top-sh7604/src/lib.rs` and its module headers; this header defines
//! the board-side inputs and bus devices those cores see.
//!
//! # Unit inventory
//!
//! The 32X is an add-on. It plugs into the Mega Drive cartridge slot, takes its
//! own cartridge on top, and sits in the video path: the console's analogue
//! video enters it by cable and the mixed picture leaves it.
//!
//! | Physical unit | Implemented in | Needs the kernel |
//! |---|---|---|
//! | Console underneath | `crates/top-core/src/md/`, mounted by [`S32xMachine`] | yes |
//! | Lower connector: 68000, Z80 and VDP DMA cycles from the console slot | `crate::md::AdapterWindow`, `map`, `decode` | yes: `MasterSlot`, `Resource`, `ResourceTable` |
//! | Upper connector: child cartridge, `/CART` sense, ROM shared by both sides | `map::CartridgeSlot`, `map::cartridge_aperture`; the cartridge itself is mounted in [`MdMachine`] | yes: `Resource::Cartridge` arbitration |
//! | System ASIC: adapter control, bank, RV, COMM, vector overlay, IRQ encoder | `map` | constants only: `MasterSlot`, `VideoHacks` |
//! | System ASIC: DREQ0 FIFO | `top_x32::dreq` | no |
//! | System ASIC: PWM timer and FIFOs | `top_audio::pwm`; saved-state glue in `pwm` | no |
//! | System ASIC: input visibility for each SH-2 (contract B/3) | `input` | constants only: `M_MASTERS` and `MASTERS`, derived from `MasterSlot` |
//! | 32X VDP: registers, two framebuffers, CRAM, raster | `video` | constants only: `Storage`; also `diagnostics::Ring` |
//! | Video cable and pixel switch | `video::scanout` | no, but takes the console's `MdOutput` |
//! | Audio mix of PWM with the console | `crates/top-core/src/md/chips/av.rs` | yes: it is part of the console mixer |
//! | Two SH7604, 256 KiB SDRAM, two boot ROMs, SCI cross-link | `top_sh7604` cores in `pair` | yes: `Execution`, `MasterSlot`, `Storage` |
//! | Mega `EverDrive` PRO: mapper and bus delivery | `pro` | no; held here by `MdOptions` and the M92 window, which `top-cart` cannot name |
//! | Mega `EverDrive` PRO: FPGA renderers, SD card, MD+ music | `top_cart::x32` | no |
//! | Mega `EverDrive` PRO: live M92 window | `top_x32::m92` | no |
//!
//! The remaining modules are assembly, not hardware: `driver` (serial run loop),
//! `cooperative` and `turn` (Play run loop), `pair::play`, `pair::direct` and
//! `pair::peer` (SH-2 executors), `peer` (saved peer turns), `devices` (device
//! dispatch), `debugger` and `file`.
//!
//! Slot traffic, by what the adapter does with it: it answers the `MARS` ID at
//! $A130EC, adapter control at $A15100 and COMM whether or not ADEN is set. With
//! ADEN=1 it also answers the vector overlay, its other registers, CRAM and the
//! framebuffer windows. It passes cartridge cycles to the child at their own
//! address (ADEN=0, or RV=1 from $000100) or through the $880000 and $900000
//! windows (RV=0); with ADEN=1 the unselected view floats. Every other cycle
//! belongs to the console.
//!
//! # Overview
//!
//! The adapter overlays the host decode where indicated; the host remains
//! responsible for its RAM, I/O, VDP, Z80 and any Mega CD apertures \[1].
//! FM gates the VDP interface, RV gates the high cartridge windows, and the
//! two SH-2s share one external bus behind a wired-master arbiter. Evidence
//! tags (`official`, `consensus`, `single-source`, `hw-measured`, `unknown`)
//! apply to the whole cell or paragraph unless qualified.
//!
//! # Register / port map
//!
//! ```text
//! 68000   $A130EC-$A130EF   Adapter ID "MARS" (adapter control at $A15100)
//! 68000   $A15100-$A1517F   System registers (map module)
//! 68000   $A15180-$A1518B   VDP registers;  $A15200-$A153FF  CRAM (FM=0)
//! 68000   $840000-$85FFFF / $860000-$87FFFF  draw page normal / overwrite (FM=0)
//! 68000   $880000-$8FFFFF   cartridge $000000-$07FFFF (ADEN=1, RV=0)
//! 68000   $900000-$9FFFFF   cartridge bank BK * 1 MiB + offset (ADEN=1, RV=0)
//! SH-2    $20004000-$200040FF  system registers (cache-through)
//! SH-2    $20004100-$2000410B  VDP registers;  $20004200-$200043FF  CRAM (FM=1)
//! SH-2    $02000000-$023FFFFF  cartridge;  $04000000-$0403FFFF  framebuffer (+overwrite alias)
//! SH-2    $06000000-$0603FFFF  shared SDRAM;  $00000000 boot ROM per CPU
//! ```
//!
//! Section detail: address decode, system registers and the IRQ encoder in
//! `map`; DREQ0 in `dreq`; PWM device in `pwm` (reconstruction in
//! `top-audio`); VDP/framebuffer/mux in `video` and `video::scanout`;
//! contract B/3 visibility in `input`.
//!
//! # Behaviour and quirks
//!
//!
//! #### Bus timing and contention
//!
//! The following are nominal target costs before contention. “Waits”
//! are in clocks of the requesting CPU. For targets with additive waits,
//! add 2 S clocks for SH-2 or 4 MD CPU clocks for 68000. These totals
//! follow \[14] §7.2;
//! use the separately specified SDRAM transfer totals directly. Per-beat
//! grant and sample points are still unmeasured. (\[1] pp. 77–78 and \[2] §4.4, `official`; additive conversion from
//! \[14] §7.1.)
//!
//! | Access | SH-2 | 68000 |
//! |---|---|---|
//! | Cartridge ROM read | 6–15 waits, 8–17 S total | 0–5 waits, 4–9 MD CPU clocks total |
//! | Framebuffer read | 5–12 waits, 7–14 S total | 2–4 waits, 6–8 MD CPU clocks total |
//! | Framebuffer write | 3 S if space in four-word queue, 5 S on sustained/full queue access | 0 waits, 4 MD CPU clocks nominal |
//! | Palette read/write | 5 waits minimum, 7 S total minimum; waits can stretch up to about 64 µs when scanout owns CRAM | 2 waits minimum read or 3 minimum write, 6 or 7 MD CPU clocks respectively; up to about 64 µs wait |
//! | VDP register | 5 waits, 7 S total | Read 2 waits, write 0 (6 or 4 MD CPU clocks total) |
//! | System register | 1 wait, 3 S total | 0 waits, 4 MD CPU clocks total |
//! | Boot ROM read | 1 wait, 3 S total | No SH-2 boot ROM mapping |
//! | SDRAM read | 12 S for fixed eight-word burst (16 bytes), including a single cache-through word read whose extra data is discarded | No direct mapping |
//! | SDRAM write | 2 S per 16-bit word, no burst | No direct mapping |
//!
//! For sustained framebuffer writes, an idle gap can shorten the next
//! access by the intervening clocks, down to the 3 S minimum. The two
//! SH-2s share the external bus. The wired master has default
//! ownership and grants the slave on request. Internal cache hits do not
//! compete for external SDRAM, while fills, uncached reads and
//! write-through stores do. The MD and SH-2 cartridge paths contend on
//! ROM: an earlier transaction completes before the later one, with SH-2
//! priority on simultaneous requests. RV can block a new external SH-2
//! cartridge access independent of normal arbitration. The MD cannot
//! contend for SDRAM directly. Its framebuffer activity is arbitrated
//! through FM ownership, with the SH-2 buffered path and the VDP's own
//! refresh/fill adding separate dependencies. After SH-2 framebuffer
//! writes, a read or unbuffered VDP access waits for outstanding written
//! words. \[7] #32 also documents that internal SH-2 I/O waits if the
//! other bus master owns the shared bus or DMA holds it. This affects
//! FRT-based timing probes. Use separate state for bus grant, data
//! effect, queue drain and IRQ events. (\[1] pp. 11, 16, 18, 62, 67–78,
//! \[3] §3 and [\[7] #32](<https://drive.google.com/file/d/1TtRFAttlplnrRoDB588VDlQpfzhbx02I/view>),
//! `official`; order within a physical burst U-0037,
//! grant costs U-0043,
//! U-0049
//! and reset during grants U-0123
//! `unknown`.)
//!
//! The development serial peer profile (epoch 26) models one shared SDRAM
//! backing store. A direct load or store completes in its existing CPU or
//! DMAC phase, with zero extra target waits. This changes single-SH bandwidth
//! even with the other SH idle. A cache miss captures one aligned line and
//! charges 12 SH clocks once. Each SH keeps its own cache, including across
//! peer writes, DMA and handoffs. TAS retains its lock through writeback.
//! The cartridge, COMM, video and DMA FIFO paths keep their board arbitration.
//! These are model choices. Peer contract
//! and TAS hardware question.
//!
//! Independent timing observations are limited. [SpritesMind t=3229](https://gendev.spritesmind.net/forum/viewtopic.php?t=3229)
//! and [t=3230](https://gendev.spritesmind.net/forum/viewtopic.php?t=3230)
//! report FRT-timed SH-2 instruction and memory loops on PAL hardware
//! (`hw-measured` for those workloads). These end-to-end measurements
//! combine pipeline and bus effects. The \[13]’s MAME 0.287 framebuffer
//! measurements are emulator workloads at their respective probe
//! resolution (`single-source`). No source provides the complete
//! parallel contention matrix in U-0049.
//!
//! #### Mega CD composition
//!
//! The 32X remains the display adapter when a Mega CD is present. The
//! Mega CD moves or transforms data into memory. MD VDP still supplies
//! the base RGB/sync/backdrop, and the 32X VDP still displays its own two
//! framebuffers with the same FM and priority rules. There is no direct
//! Mega CD video plane in the mixer and the Sub CPU has no 32X
//! SDRAM aperture. A CD workload can stage in Word RAM, hand it to the
//! Main CPU, then use Main CPU writes to the 32X draw page or DREQ0 to
//! SH-2 SDRAM. Sega specifically documents undefined data for
//! Word-RAM-to-VRAM capture DMA with CD. That warning must not be
//! generalized to CPU-fed DREQ0. (\[1] pp. 10–18, 39–48, \[8] block
//! diagram and [\[7] #13](<https://drive.google.com/file/d/1z8JABipS0ibNQlEle68WB0sg6emqkavF/view>)
//! `official`; \[13] “CD32X boot” for tested software paths
//! `single-source`.)
//!
//! **Pure disc and Mode 1.** Pure-disc software boots on the Mega CD
//! side with an empty 32X slot and reaches the 32X hardware via the Main
//! CPU. On the documented \[13] boot path, CART reads 1 and the Main
//! CPU enables the adapter and prepares a six-longword parameter block
//! at MD draw-page byte offset $18 (SDRAM destination and byte length,
//! master and slave entry points, master and slave vector bases).
//! The payload begins at offset $38. Main publishes `_CD_` in COMM0.
//! The existence of the no-cartridge `_CD_` branch in both boot flows is
//! `official` (\[1] Figs. 5.2–5.3, pp. 81–82); the block layout and offsets
//! are not printed there.
//! The master claims FM and copies from the draw page to SDRAM. The
//! ready handshake is `M_OK` / `S_OK` as above. The \[13] reports a
//! $1FFE0-byte size-check limit from firmware analysis. Independently,
//! a payload starting at $38 can fit only $1FFC8 contiguous bytes
//! before the 128 KiB page ends. Side effects above this physical fit
//! limit are unverified. Mode 1 starts from a cartridge and can
//! use Mega CD for storage/audio while retaining the cartridge boot
//! path. Neither path requires a firmware implementation in this
//! system spec. (\[13] “CD32X boot” and “Cartridge + CD in one product”,
//! including the boot probes and [SpritesMind t=1279](https://gendev.spritesmind.net/forum/viewtopic.php?t=1279),
//! `single-source` for exact handoff and size check.)
//!
//! **CD control panel and backup RAM.** Set RV before invoking the
//! CD boot ROM backup cartridge routine or returning to the CD
//! control panel with ADEN enabled, as specified by Sega. A ROM-cart
//! VRES workaround for RV=1 is unnecessary for CD-based software.
//! Region/BIOS acceptance, alternative adapter/cartridge IDs, and
//! the exact composed map with a backup cart are
//! U-0058.
//! ([\[7] #33](<https://drive.google.com/file/d/1QCZoLXwDU6gc0bS8I5OptI2UOu_ceLux/view>)
//! `official`; remaining combined behavior `unknown`.)
//!
//! #### Initial state and state to preserve
//!
//! The \[1]-documented initial settings are host decode, VDP ownership MD,
//! BK=0, RV=0, CM=0, H Count/HEN and local interrupt enables zero,
//! bitmap mode blank, PRI=0, V28 and display page 0. The PWM FIFOs
//! start empty with held width zero and RTP disabled. The initialization
//! sequence explicitly clears registers/memory that software needs
//! initialized. Power-on contents of SDRAM, framebuffer, CRAM and COMM,
//! reserved bits, the unprogrammed DREQ count, REN/RES sampling details,
//! and persistence across reset types need a board-specific capture.
//! (\[1] pp. 15, 21–29, 36–37, 59 and initialization example,
//! `official` for documented values; U-0201
//! and U-0205 `unknown` for the rest.)
//!
//! A restorable model needs the FM owner, RV and the bus transactions
//! they can block, each local IRQ's mask and pending state, the H Count
//! reload state, both draw pages and active/requested FS, line-latched
//! VDP settings, palette, refresh and autofill progress, framebuffer
//! write queue contents, both DREQ buffers and cursors, and both PWM
//! queues, held widths, timer and DMA request phase. This is a model
//! requirement derived from the stateful behavior above, including for
//! save/load during `VBlank` or in the middle of a transfer.
//!
//! #### Divergences
//!
//! | Area | Sources and confidence | Resolution boundary |
//! |---|---|---|
//! | RV SH-2 read completion | \[1] pp. 16, 18 specifies a wait for RV=0. \[2] p. 14 and its DREQ Control text also warn of undefined returned data without specifying the read edge (`official`). \[10] bus-internal.cpp:12–21 waits and then reads normally; \[9] bus.rs:389–422 tracks a stalled cartridge read (`single-source` for each model). | Hold the external cycle while RV=1. Exact data for a read initiated under RV=1 is in U-0049. |
//! | RV=1 native ROM holes | \[7] #12 (`official`) identifies $1070–$1073, $2070–$2073 and $3070–$3073. [jgenesis #556](https://github.com/jsgroth/jgenesis/issues/556) reports word reads resembling the prefetched instruction and varying longword results. An MD VDP DMA checksum over one hole passes the reporter's hardware Mars Check (`hw-measured` reports). \[9] api.rs:306–332 models native ROM generally with no such holes (`single-source`). | CPU reads exhibit the anomaly and one hardware VDP DMA probe succeeds. Exact driver and byte/long behavior are U-0201. |
//! | DREQ0 | \[3] §2 specifies two four-word blocks and clears 68S on producer completion (`official`). \[10] io-external.cpp:208–260 decrements on accepted write and uses a simplified queue. \[9] registers.rs:97–148, 486–512 models two blocks but decrements on SH-2 pop and clears 68S on consumer completion. \[12] IF.sv:338–350 and \[11] memory.c:382–395 decrement on the accepted MD write like A; P's comment reports that this was tested with the SH-2s and DMAC inactive (`single-source` hardware report). Producer-side decrement is therefore `consensus` (A, P, \[12]); J alone differs. | Adopt \[3] block and completion semantics and the producer-side count. The exact read edge and abort cases are U-0203. |
//! | DREQ metadata and TV | \[1] pp. 23–25, 32 lists SH-2 source and destination as R/W and both low bits fixed. \[2] p. 30 changes the SH-2 side to "Read Only" (`official`, later revision). \[10] io-internal.cpp:170–246 and \[9] registers.rs:306–342 omit writes from SH-2, agreeing with \[2]. Both permit a destination bit 0 through MD writes (\[10] io-external.cpp:227–243, \[9] registers.rs:470–484, `single-source` each). \[9] registers.rs:284–301 accepts an extra TV bit 8. \[10] io-external.cpp:264–269 implements only CM. | Use metadata for software handoff. Undocumented write and readback masks U-0201. |
//! | IRQ retention and H timing | \[1] p. 31 says an enabled V/H/PWM already pending remains when masked, while CMD is hidden until enabled again (`official`). \[10] m32x.cpp:68–92 expires H at the blank edge and V at `VBlank` end. \[9] registers.rs:58–92, 208–230 expires V at `VBlank` end and reports that clear V while masked has no effect on hardware (timing/board unspecified in the source comment). J and \[12] IF.sv:636–649 latch H, PWM (J) and V (\[12]) only if the source is enabled when it occurs. The emulators are each `single-source` for their full logic. | Latch/mask/expire interactions U-0202. |
//! | Raster phase and VDP register latch | \[1] Fig. 3.15 places `VBlank` at `HBlank` + 224 M clocks. \[9] vdp.rs:28–44 uses +176 M clocks as a timing adjustment. [jgenesis #686](https://github.com/jsgroth/jgenesis/issues/686) reports observed MD HV values mostly $E0E8–$E0F1 when sampled by a VINT probe and the last HINT just before VINT (`hw-measured`). **Register latch:** \[1] Fig. 3.17 (p. 56) gives "76 dot (668 Mck)" after `HBlank` start, i.e. 192 M clocks before `HBlank` ends (blank = 860 M clocks, Fig. 3.15) (`official`). J@c00da91 `vdp.rs:36-38` carries the same "76 dots after `HBlank` begins" count but computes it at a flat 8 M clocks per dot, latching 608 M clocks after its `HBlank` start and 252 M clocks before its `HBlank` end (`single-source`). The two agree on the dot count and disagree by 60 M clocks (≈1.12 µs NTSC at 53.693175 MHz; ≈25.7 SH-2 clocks) because \[1]'s blank dots are not uniformly 8 M clocks (76 × 8 = 608 ≠ 668; Fig. 3.15 blank averages 8.6 M clocks per dot). \[10] m32x.cpp:75–82 latches mode at `HBlank` end (860 M clocks after `HBlank` start), a third point; \[1] p. 41's prose ("read … when a horizontal return line is complete") reads closer to A. | Treat the console HV values as handler observations, including latency. Use the printed 668 M clocks as the nominal latch pending edge capture; a register write between 608 and 668 M clocks after `HBlank` start cannot be assigned to a line from current evidence. Unresolved: U-0270. |
//! | FEN/PEN and FM | \[1] pp. 16, 18 defines denied FM reads/writes, while pp. 74–75 use “wait” language in describing software handoff (`official`). \[10] bus-internal.cpp:24–28,43–62 rejects accesses during framebuffer busy and vdp.cpp:105–112 gates fill and pending swap but leaves refresh incomplete. \[9] vdp.rs:627–660,698–739 simulates a write-queue delay, asserts refresh FEN and commits fill contents atomically before its busy timer expires (each `single-source`). \[11] memory.c:664–673 reports FEN pulsing at MD H counter $80–$F0 on hardware (`single-source`). PEN readback in direct and blank modes differs: A reports PEN=1 whenever palette access is free, J reports VBLK or HBLK regardless of mode (vdp.rs:698–712); \[1] p. 37 states access is free in those modes but not what PEN reads. | Separate FM denial, queue wait, refresh FEN and autofill FEN. Access collisions in U-0050 and U-0055. |
//! | Autofill length | \[1] p. 38 text defines the field as count; \[2] p. 36 text as count minus one. The Fig. 3.14 example is identical in \[1] p. 53 and \[2] p. 51 and programs $10 for 16 words, so it supports count and contradicts \[2]'s own text (`official`, inconsistent). A, J, P and \[12] all fill length+1 words (`consensus`). The \[13] MAME probe observed completion before its first read at the 16-FRT-unit measurement floor (`single-source`). | Use count minus one. Verify $00, $01, $10 and $FF on hardware, including final address and each timing bound in U-0055. |
//! | Shift and H32 | Sega's SFT narrative only explains packed mode, and \[7] #14 states the $FF exception (`official`). \[10] vdp.cpp:40–66 shifts packed only and lacks the $FF exception in this path. \[9] vdp.rs:410–503 shifts in all three modes and applies the exception. \[9] vdp.rs:62 uses an expanded-raster H32 offset of 13 units; the corresponding ares correction is described as 2.6 H32 or 3.25 H40 pixels ([ares #2362](https://github.com/ares-emulator/ares/pull/2362)). The core render rules are each `single-source` where they differ. | Test SFT in direct/RLE on hardware and retain H32/encoder delay in U-0051. |
//! | PWM edges | \[1] pp. 27, 59 states overflow drops oldest and empty repeats held width (`official`). \[10] pwm.cpp:12–59 uses a signed converted sample with filtering/clipping, \[9] pwm.rs:373–384 clamps unsigned in its audio model, and the \[13] reports MAME remained audible with a stream that fell silent in ares (each `single-source`). \[10] io-internal.cpp:246–294 also latches writes to control bit 4, absent in \[1] and J; \[12] uses a MONO control bit to route the right FIFO to both outputs. \[5] item 11 records a PWM bug in the 315-5780 interface chip of target 2.0 boards, so development-board recordings are weak evidence. | U-0054 and U-0204. Probe duty at the PWM pin before the mixing filter. |
//! | Reset extent | \[7] #29 checks retained ADEN/RES and supports hot restart (`official`). \[9] registers.rs:244–252 asserts VRES and clears ADEN in that entry point. \[10] m32x.cpp:45–58 clears SDRAM, DREQ and COMM in its power/reset entry point, retaining a vector on reset (each `single-source`). \[11] 32x.c:222 marks REN=1, RES=1 after reset as "verified", and J always reads REN=1 (`single-source` each). These entries may model different user reset actions. | U-0205 requires reset-button and RES-line captures separately. |
//!
//! #### Cartridge adapter coverage
//!
//! The fixture names below refer to the live S32x tests in
//! `x32_serial.rs`, except
//! where another file is linked. “Pass” records agreement with the stated
//! fixture expectation. The ledger tracks the separate hardware measurements.
//! Inspect emits adapter observations at their originating edge.
//! `top-run --32x IMAGE TICKS --strict` reports the first observed unknown
//! with its tick, initiating master, address and ledger number.
//!
//! | Crossing | Evidence and confidence | Fixture and expected event | Result and open work |
//! |---|---|---|---|
//! | Cartridge arbitration and ready | \[1] pp. 16, 74, 77–78, `official` priority and range. U-0332 for the handover edge | `live_cart_open_ready_and_reload` grants the tied select to SH at 315, then the MD read completes at 462. `live_cart_later_dma_clock_preserves_ready_marker` delays the waiting DMA slot past ready, restores its marker and counts one sample of $1357. | Pass. The fixed eight-SH-clock minimum reports U-0049. |
//! | RV native holes | \[7] #12, `official` holes. CPU/DMA comparison at $1070, `hw-measured` as cited under Address decoding | `live_cart_rv_hole_selects_dma_but_floats_for_cpu` reports the CPU read at $1070, then DMA samples $1357 and $2468. | Pass. CPU float is U-0201. |
//! | MD cartridge refresh and CM | \[1] p. 25, `official` CM output. MD refresh and U-0005 for native waits | `live_high_window_refresh_observes_cm_at_each_read` reads $880100 with CM clear and $9FFFFE with CM set. Each report names the high bus address and current CM output. | Pass. High-window wait timing is U-0323. |
//! | SH cartridge save | \[2] §4.4, `official` ROM aperture. Save-lane reachability `unknown` | `live_sh_save_lane_marks_the_selected_beat` enables save on MD and releases a slave fetch at $22200000. Only selected save words report the attempt. | Pass. Persistence stays on MD. U-0262 |
//! | Z80 banked reads and hazardous writes | \[1] Table 4.1 and \[5] item 15, `official` | `live_cart_z80_banked_read_uses_the_sound_initiator` samples the sentinel. `live_adapter_z80_hazards_and_pin_edges` writes to $880100 and $A15100. Each stops the 68000 work-RAM heartbeat and reports the originating grant once. | Pass. Lock-up mechanism U-0206. |
//! | Z80 PSG access | \[5] item 22, `official` hazard, corruption window `unknown` | `live_adapter_z80_hazards_and_pin_edges` writes $7F11 with four distinct bank values. Only the two hazardous banks produce the post-PSG observation. | Pass. Register corruption and its probability remain U-0206. |
//! | BUSREQ | MD bus, combined-board response `unknown` | `live_adapter_z80_hazards_and_pin_edges` observes BUSREQ assertion and release around sound RAM upload. | Pass. U-0053 |
//! | 68000 RESET instruction | MD 68000, adapter response `unknown` | `live_reset_instruction_emits_both_adapter_pin_edges` runs RESET in work RAM and observes pin assertion and release with no BUSREQ transition. | Pass. U-0322 |
//! | Adapter RES and pair hold | \[1] p. 21 and \[7] #32, `official` | `live_cart_res_cancels_open_sh_select` withdraws an open SH select. Pair fixture holds peer FRT I/O behind a cartridge grant. | Pass. Reset during a grant remains U-0123. |
//! | IRQ masks and clears | \[1] pp. 28–31, 71, `official` levels and clear ports | `live_encoder_five_sources_and_local_clears` and `live_encoder_masks_and_command_readback` drive the MD request and SH register paths, including a pending V kept through its mask. `live_cmd_reaches_only_its_cpu_on_the_next_sh_clock` sets INTM alone with both CPUs asleep; `encoder_mask_register_lanes_and_shared_hen` checks the $4000 lanes and shared HEN; `live_encoder_clear_tied_with_arrival` reports a clear on its source's edge. The 4h live tests also drive level 6 from the PWM timer. `raster_drives_local_masks_and_shared_h_count` also checks the live raster source edges and the following SH sampling clocks. | Pass. Masked arrival and coincident effects remain U-0202. |
//! | 32X line decode, PRI and SFT | Mux spec, C4–C6 and C9 (`official`), C13 (`single-source` for direct/RLE SFT) | `shifted_native_rows_include_the_last_source_dot` checks all 320 pixels at ordinary and $xxFF pointers. `mixed_bands_publish_native_dots_across_cuts_and_reload` checks the same timestamped pixels, grants and bus effects across Play and observed execution. | Pass for native source capture. U-0335 covers direct/RLE SFT. The 4g-2b mux and host tap consume these native dots. |
//! | Pixel switch and host layer tap | Mux spec, C1–C4 (`official`), C13 (`single-source` for YS) | `mux_mixed_bands_match_exact_for_black_backdrops_single_source_u0333` crosses PRI and through over black at MD indices $10/$11 in packed, direct, RLE and blank bands. `host_field_exposes_both_sources_and_the_actual_mux_winners` checks source flags, select runs and tap-on/off composite equivalence on two fields. | Native composite dots match Play, Fast and single-step Exact. Register-7 YS is provisional under U-0333. Unsupported active raster phase remains U-0051. |
//! | FS exchange | \[1] frame-buffer control and switching, PDF 37, 42–43 (`official`). In-blank exchange edge U-0055 | `active_fs_request_exchanges_both_page_roles_at_vblank` checks native sentinels. `fs_exchange_reports_outstanding_work_at_vblank_and_blank_latch` checks the non-strict observation for outstanding writes and fill at both swap edges. | Pass for the nominal edges. |
//! | Button VRES and master WDT | \[1] pp. 83–87, Attachment 3, \[5] \[6], `official` | `live_vres_marks_only_overlapping_cart_beats` compares the marked beats with grant/effect intervals. `live_vres_hazard_window_edges` places VRES on beat edges of a reference run to pin both ends of the interval. `live_master_wdt_board_wiring` arms the master through its WDT registers and checks MD reset on both profiles; `live_wdt_and_button_compose_md_reset` checks the button and WDTOVF compose. | Pass. Boot-ROM and SDRAM accesses stay outside the cartridge hazard. See U-0320 and U-0205. |
//!
//! #### Test plan
//!
//! Use the repository test ROM census
//! §§2.2, 2.6 and 4.1. Mars Check is a private-corpus reference only
//! (SHA-1 `7654c6d3cf2883c30df51cf38d723ab7902280c4`). The census found
//! no public comprehensive suite for these devices. Existing ROMs below
//! provide regression signals. New probes should print a self-checking
//! word/CRC result and retain a short timestamped trace for edge races.
//! Run on NTSC and PAL where relevant and record board revision,
//! clock domain, instruction path and baseline subtraction. Separate
//! hardware expectations from emulator-only comparison results.
//!
//! | Behavior | Existing coverage | Self-measuring probe to add |
//! |---|---|---|
//! | Maps, enable/reset, ID, RV and cartridge banking | Mars Check and Marsdev examples, plus the console comparison in jgenesis reference 556. | Place distinct sentinels in each bank and around the first/last word of every window. Execute mapper changes from MD work RAM. Compare ROM offset equality, CPU versus VDP DMA reads at the RV holes, SH-2 stall/resume and cache hits. Repeat MD reset/RES cases with RV set and clear and timestamp first usable cartridge transfer. Covers U-0201/U-0205/U-0206. |
//! | System register masks, widths and COMM | Mars Check, Marsdev boot handshakes. | Log both views for walking-bit and byte-lane writes, negative FM accesses and ro/wo fields. For COMM synchronize opposite-port reads and writes using a separate flag, sweep the relative phase and capture old/new/torn values plus disjoint-byte cases. Covers U-0201 and U-0120/U-0124. |
//! | DREQ0 | Mars Check and Doom CD32X Fusion streaming regression. | Sequence numbered words with producer/consumer pauses at 0–9 writes and 0–8 reads. Log FULL, EMPTY, length, 68S, DREQ0 and destination checksum. Run aborted, overfilled, two-receiver, 65,536-word and stalled-producer variants on cartridge and pure CD. Covers U-0200/U-0203/U-0056. |
//! | IRQ and H Count | Mars Check, Sonic Robo Blast 32X raster tests and the VINT HV probe in jgenesis reference 686. | Emit a log per CPU of every acknowledge and current latch. Sweep H Count writes around both `HBlank` edges, HEN and `VBlank`, mask sources before and after arrival, and generate overlapping CMD/PWM/H/V/VRES. Compare source pins and handler timing. Covers U-0202 and U-0032. |
//! | VDP display, palette, shift and mixing | 240p Test Suite 32X, cross-check jgenesis reference 686 mixed-mode probe and the H32 probe cited in ares reference 2362. | Display a deterministic image with repeated line pointers, $FF and $FFFF boundary starts, all bitmap modes, smallest/longest RLE runs and direct/CRAM zero color. Step PRI, through and MD backdrop independently over both H modes. Compare output transitions and frame CRCs, plus RGB/sync timing for subpixel offset. Covers U-0051/U-0055. |
//! | Ownership, swap, refresh and autofill | Mars Check framebuffer tests and \[13] MAME sentinel probe for comparison. | Fill each page with different sentinels. Timestamp writes at FEN/PEN and FS boundaries from both ports, read back both aliases, and verify page choice, suppress-zero behavior, changed word count and final low-byte wrap. Sweep FILL lengths and measure first and last visible word separately from busy. Covers U-0050/U-0055. |
//! | Shared bus costs | Public PAL loop experiments in `SpritesMind` t=3229 and t=3230, and the [32X memory benchmark](https://github.com/jsgroth/jgenesis/issues/493) reference. | Read/write byte, word and long at fixed offsets from code in cache. Capture address, grant and effect with each SH-2 alone, then both in phase/opposed, then MD ROM or framebuffer contention, adding refresh and fill separately. Include uncached reads and cache fills off line base. Covers U-0037/U-0043/U-0049. |
//! | PWM | Mars Check PWM coverage and Chilly Willy MOD playback. | Capture stereo pins, status and DREQ1 with TM=0/1/15, cycle=0/1/2/1047 and out-of-range width, one/both outputs disabled, FIFO under/overrun, unequal mono occupancy, and changes while DMA runs. Add simultaneous writes and master versus slave DMA. Covers U-0204/U-0054. |
//! | Combined CD path | Pure-disc tests reported in the \[13], Doom CD32X Fusion and official CD32X media by corpus hash when available. | Use synthetic data with a minimal pure-disc boot fixture and a separate Mode 1 cart fixture. Validate handoff CRC, Word RAM lease, both rendered layers, backup-cart control-panel return and independent DREQ progress. Tabulate region/BIOS and adapter revision with empty slot versus backup cart. Covers U-0058. |
//!
//! # Known unknowns

//! #### Unknowns filed
//!
//! The draft proposed N1–N5. All five survived review and are filed below,
//! with two additions from review (U-0200, U-0206). Each file holds the
//! question, the evidence with confidence levels and the settling test.
//!
//! | ID | Draft | Unresolved behaviour |
//! |---|---|---|
//! | U-0200 | new | What SH-2 $4006 bits 15/14 report: frame-buffer write-cache status (Sega's label) or DREQ FIFO status (A, J, \[12]), and at what granularity. |
//! | U-0201 | N1 | Pre-enable apertures, boot-ROM holes, DREQ control bit 1, register read/write masks and illegal widths, standby write effect, RV-hole driven data for CPU vs VDP DMA, framebuffer CS2 alias extent. |
//! | U-0202 | N3 | Latch/mask/expiry per source, CMD readback and write-0 edge, H Count mid-count writes, HEN/VBlank edges and the per-frame HINT count. |
//! | U-0203 | N2 | Exact DREQ length decrement edge, readback during a partial block, zero-as-65,536 and recovery after a 68S abort. |
//! | U-0204 | N4 | Mono register status reduction and mechanism, control bit 4, byte-write latch readback. |
//! | U-0205 | N5 | What each reset (MD button/VRES, adapter RES, ADEN clear, watchdog correction, power-on) clears or retains, per interface ASIC. |
//! | U-0206 | new | Mechanism and window of the documented Z80-write lock-up and the post-PSG phantom adapter access. |
//! | U-0270 | R121 | Exact master-clock point of the 32X VDP register latch after `HBlank` start: \[1]'s printed 668 M clocks vs jgenesis's 608 M clocks (both "76 dots"), with ares at `HBlank` end as a third point. |
//!
//! # References
//!
//! 1. Sega, [32X Hardware Manual MAR-32-R4, July 1994](https://consolemods.org/wiki/images/e/e9/32X_Hardware_Manual_1994_Sega_text.pdf) (R4).
//! 2. Sega, [32X Hardware Manual MAR-32-R8, January 1995](https://drive.google.com/file/d/1N4Ykm8mJcuWm9bBqHiEBfW__8kOqUcUD/view), Elliot Gay scan (R8).
//! 3. Sega, [32X Hardware Manual Supplement 1](https://drive.google.com/file/d/15FPuWCSa3WqE7UqBqbDthTFaIqKHsxAZ/view) (SP1), §§1–3.
//! 4. Sega, 32X Hardware Manual Supplement 2, MAR-32-R4-SP2-072694 (SH-2 interrupt limitations) (SP2), archived with SP1 in the project references.
//! 5. Sega Technical Information MAR-41-R8 (TI), indexed in [Exodus TechDocs](https://techdocs.exodusemulator.com/Console/SegaMegaDrive/Documentation.html#32x-documentation).
//! 6. Sega Technical Information Attachment 1 MAR-42 (A1), indexed ibidem.
//! 7. Sega 32X Technical Bulletins by number (TB), indexed ibidem; cited here: #9, #12, #13, #14, #20, #27, #28, #29, #32, #33.
//! 8. Sega, [32X Service Manual 012, 1995-06](https://segaretro.org/images/b/bd/Genesis32XUSManual.pdf) (SM), circuit/block diagrams, IC12 data (printed p. 31) and SHII interface D0–D15 (pp. 7–8).
//! 9. jgenesis at `c00da91eaf406d7bef8775a498646b2e2db51d6c`, `backend/s32x-core/src/` (file and line references inline).
//! 10. ares at `1875ec6ec4942e162b1ac84ed482dc8d960ed69f`, `ares/md/m32x/` (file and line inline); the contract-B cadence cites ares at `99a40a48677075c4b6b120ef69c656fe48fbed98`.
//! 11. `PicoDrive` at `26ecb2b6358fefba24e3d68b9eb2efba7f10d5ee`, `pico/32x/` (file and line inline).
//! 12. `S32X_MiSTer` at `28ab9a4b5e6807d339f5996fe9acc069a0879989`, `rtl/32X/` (HDL, file and line inline).
//! 13. Desk archive, `knowledge/platforms/sega-32x.md`, named sections inline; emulator measurements there remain emulator evidence.
//! 14. SH-2 deep dive, `docs/research/sh2-deep-dive.md` §§7.1–7.2 and the source notes for the additive wait interpretation.

use crate::exec::static_table;
use crate::profile::{Hooks, Stage};
use alloc::boxed::Box;
use core::num::NonZeroU64;

use top_bus::{Access, CycleReq, RecordPhase};
use top_state::{MachineIdentity, MemBlock, Pod, Put, StateError, Stateful, Synced, pod_struct};

use crate::{
    Board, Composition, Exec, Execution, HackId, MasterSlot, MdExt, MdLoadError, MdMachine,
    MdOptions, MdScalars, RenderError, Resource, ResourceTable, System, TableKind, VideoHacks,
    cartridge::Image, md,
};

mod debugger;
pub(crate) use debugger::DebuggerEdge;
pub use debugger::{
    AdapterView as S32xAdapterView, DreqView as S32xDreqView, EncoderView as S32xEncoderView,
    PwmView as S32xPwmView, S32xDebugView, VdpView as S32xVdpView,
};
pub use video::{BufferedView as S32xBufferedView, FillView as S32xFillView};
pub(crate) mod cooperative;
use cooperative::CartridgeSchedule;
pub(crate) mod decode;
mod devices;
pub(crate) use top_x32::dreq;
mod driver;
pub(crate) use driver::Serial;
mod file;
mod input;
pub(crate) mod pro;
mod turn;
#[cfg(feature = "x32-bench")]
pub(crate) const CENSUS_QUANTUM: u64 = input::QUANTUM;
/// An SH-2 fetch receipt and EX can share an edge. A PC breakpoint requests the
/// exclusive cut before both, even when replay must take the receipt again to
/// reach this instruction.
pub(crate) const SH2_PROBE_RULES: crate::ProbeRules = crate::ProbeRules {
    instruction_before_same_edge_commit: true,
    retain_forward_instruction_end: true,
};
pub use file::S32xFileTools;
pub(crate) mod map;
mod pair;
pub use pair::Sh2Engines;
mod peer;
pub(crate) mod pwm;
pub(crate) mod video;
pub(crate) fn md_stream_port(req: &CycleReq) -> bool {
    dreq::Fifo::md(req) || pwm::Pwm::md(req) || video::selects(req.addr, false)
}
/// MD-side 32X ports that a non-68000 master (Z80 bank read or VDP DMA read)
/// crosses to the adapter to read.
pub(crate) fn md_non_main_read_port(address: u32) -> bool {
    video::selects(address, false) || (0xa1_5130..=0xa1_5139).contains(&address)
}
fn sh_stream_port(req: &CycleReq) -> bool {
    dreq::Fifo::sh(req) || pwm::Pwm::sh(req) || video::selects(req.addr, true)
}

const M_MASTERS: usize = MasterSlot::MasterSh2 as usize;
const MASTERS: usize = MasterSlot::SlaveDmac as usize + 1;
const X_MASTERS: usize = MASTERS - M_MASTERS;
pub(crate) const M_MASK: u8 = (1 << M_MASTERS) - 1;
pub(crate) const ALL: u8 = (1 << MASTERS) - 1;
const X_MASK: u8 = ALL & !M_MASK;

const fn fast_rows(wired: bool) -> [u8; Resource::COUNT] {
    let mut rows = [0; Resource::COUNT];
    rows[Resource::Main as usize] = M_MASK;
    rows[Resource::Sound as usize] = 0b011;
    rows[Resource::Bridge as usize] = 0b011;
    rows[Resource::Board as usize] = 0b011;
    rows[Resource::Vdp as usize] = 0b011;
    rows[Resource::PairBus as usize] = X_MASK;
    rows[Resource::Sdram as usize] = X_MASK;
    rows[Resource::Cartridge as usize] = ALL;
    rows[Resource::CartridgeSave as usize] = M_MASK;
    rows[Resource::Comm as usize] = ALL;
    rows[Resource::X32VdpRegisters as usize] = ALL;
    rows[Resource::X32DrawPage as usize] = ALL;
    rows[Resource::X32Cram as usize] = ALL;
    rows[Resource::AdapterControl as usize] = ALL;
    // A bus-free CPU phase samples its own on-chip state, including
    // the interrupt raised by completion of its own DMAC unit.
    rows[Resource::MasterSh2Private as usize] =
        (1 << MasterSlot::MasterSh2 as u8) | (1 << MasterSlot::MasterDmac as u8);
    rows[Resource::SlaveSh2Private as usize] =
        (1 << MasterSlot::SlaveSh2 as u8) | (1 << MasterSlot::SlaveDmac as u8);
    if wired {
        rows[Resource::MasterSh2Private as usize] |= 1 << MasterSlot::SlaveSh2 as u8;
        rows[Resource::SlaveSh2Private as usize] |= 1 << MasterSlot::MasterSh2 as u8;
    }
    rows
}
pub(crate) const FAST: ResourceTable = ResourceTable {
    touchers: &fast_rows(false),
    influencers: [ALL; 8],
    global: false,
    serial_stream: true,
    audit: false,
    describe: decode::describe,
};
const EXACT: ResourceTable = ResourceTable {
    serial_stream: true,
    ..ResourceTable::exact::<MASTERS, { Resource::COUNT }>(decode::describe)
};
const AUDIT: ResourceTable = ResourceTable {
    global: true,
    audit: true,
    ..FAST
};

const WIRED_FAST: ResourceTable = ResourceTable {
    touchers: &fast_rows(true),
    describe: pair::describe_wired,
    ..FAST
};
const WIRED_AUDIT: ResourceTable = ResourceTable {
    global: true,
    audit: true,
    ..WIRED_FAST
};
const WIRED_EXACT: ResourceTable = ResourceTable {
    describe: pair::describe_wired,
    ..EXACT
};

fn describe_grid<const WIRED: bool>(seed: u64) -> u64 {
    let seed = if WIRED {
        pair::describe_wired(seed)
    } else {
        decode::describe(seed)
    };
    top_state::xxh64(seed, input::IDENTITY)
}
const GRID_FAST: ResourceTable = ResourceTable {
    describe: describe_grid::<false>,
    ..FAST
};
const GRID_EXACT: ResourceTable = ResourceTable {
    describe: describe_grid::<false>,
    ..EXACT
};
const GRID_AUDIT: ResourceTable = ResourceTable {
    describe: describe_grid::<false>,
    ..AUDIT
};
const GRID_WIRED_FAST: ResourceTable = ResourceTable {
    describe: describe_grid::<true>,
    ..WIRED_FAST
};
const GRID_WIRED_EXACT: ResourceTable = ResourceTable {
    describe: describe_grid::<true>,
    ..WIRED_EXACT
};
const GRID_WIRED_AUDIT: ResourceTable = ResourceTable {
    describe: describe_grid::<true>,
    ..WIRED_AUDIT
};

// Keep the two owners ordinary movable values, including their queued
// continuations. The transfer records are owned by the serial driver.
const _: () = {
    const fn assert_send<T: Send>() {}
    assert_send::<Harness>();
    assert_send::<XIsland>();
    assert_send::<driver::Transfers>();
};

/// Cartridge 32X composition marker.
/// `SCI_LINK` selects the SCI cross-connection (U-0057). `GRID=false`
/// retains the pre-contract-B identity and receiver for legacy File replay.
pub type S32xProfile<const SCI_LINK: bool, const GRID: bool = true, const PEER: bool = false> =
    md::TowerOf<S32xUnit<SCI_LINK, GRID, PEER, Harness>, md::NoExpansion>;

/// Original 4d composition with the two SH-2 serial ports disconnected.
pub type S32x = S32xProfile<false>;

/// Opt-in serial peer contract on the cartridge B/3 board.
pub type S32xPeer<const SCI_LINK: bool = false> = S32xProfile<SCI_LINK, true, true>;

fn describe_peer<const LINK: bool>(seed: u64) -> u64 {
    top_state::xxh64(describe_grid::<LINK>(seed), peer::IDENTITY)
}
const PEER_EXACT: ResourceTable = ResourceTable {
    describe: describe_peer::<false>,
    ..GRID_EXACT
};
const PEER_AUDIT: ResourceTable = ResourceTable {
    describe: describe_peer::<false>,
    ..GRID_AUDIT
};
const PEER_WIRED_EXACT: ResourceTable = ResourceTable {
    describe: describe_peer::<true>,
    ..GRID_WIRED_EXACT
};
const PEER_WIRED_AUDIT: ResourceTable = ResourceTable {
    describe: describe_peer::<true>,
    ..GRID_WIRED_AUDIT
};

impl<const SCI_LINK: bool, const GRID: bool, const PEER: bool, H: 'static> md::SlotSide
    for S32xUnit<SCI_LINK, GRID, PEER, H>
{
    const ADDS_MASTERS: bool = true;
}

impl<const SCI_LINK: bool, const GRID: bool, const PEER: bool> md::Shape
    for (S32xUnit<SCI_LINK, GRID, PEER, Harness>, md::NoExpansion)
{
    type Machine = S32xMachine<SCI_LINK, GRID, PEER>;
    const SINGLE_STEP: bool = PEER;

    fn console(machine: &Self::Machine) -> &MdMachine {
        &machine.md
    }

    fn table(kind: TableKind) -> &'static ResourceTable {
        if PEER {
            return match (SCI_LINK, kind) {
                (false, TableKind::Audit) => static_table!(PEER_AUDIT),
                (true, TableKind::Audit) => static_table!(PEER_WIRED_AUDIT),
                (false, _) => static_table!(PEER_EXACT),
                (true, _) => static_table!(PEER_WIRED_EXACT),
            };
        }
        if GRID {
            return match (SCI_LINK, kind) {
                (false, TableKind::Fast) => static_table!(GRID_FAST),
                (false, TableKind::Exact) => static_table!(GRID_EXACT),
                (false, TableKind::Audit) => static_table!(GRID_AUDIT),
                (true, TableKind::Fast) => static_table!(GRID_WIRED_FAST),
                (true, TableKind::Exact) => static_table!(GRID_WIRED_EXACT),
                (true, TableKind::Audit) => static_table!(GRID_WIRED_AUDIT),
            };
        }
        if SCI_LINK {
            return match kind {
                TableKind::Fast => static_table!(WIRED_FAST),
                TableKind::Exact => static_table!(WIRED_EXACT),
                TableKind::Audit => static_table!(WIRED_AUDIT),
            };
        }
        match kind {
            TableKind::Fast => static_table!(FAST),
            TableKind::Exact => static_table!(EXACT),
            TableKind::Audit => static_table!(AUDIT),
        }
    }

    fn scalar_seed(machine: &Self::Machine) -> peer::ProfileScalars<PEER> {
        peer::ProfileScalars {
            turns: machine.slot.island.pair.turns,
            pro: machine.md.pro().map(|p| p.state),
            cart_read: machine.slot.island.cart_read,
            board: S32xScalars {
                cooperative: machine.slot.island.cooperative,
                receiver: machine.slot.island.receiver.snapshot(),
                md: machine.md.seed(),
                fifo: machine.slot.island.fifo,
                pwm: machine.slot.island.pwm,
                video: machine.slot.island.video.regs,
                integration: machine.md.pwm_integration(),
                map: machine.slot.link.map,
                comm_cycle: machine.slot.link.comm_cycle,
                pair_comm_cycle: machine.slot.link.pair_comm_cycle,
                irq_edges: machine.slot.link.irq_edges,
                sound_cart_end: machine.slot.link.sound_cart_end,
                m: machine.slot.harness.port,
                x: machine.slot.island.port,
                pair: machine.slot.island.pair.state(),
                sdram_fixture: machine.slot.island.sdram_fixture,
                transfers: machine.slot.harness.transfers,
            },
        }
    }

    fn admits<X: Exec>(machine: &Self::Machine, _: &X, kind: TableKind) -> bool {
        Self::state_refusal(machine).is_none() || (!X::STEPPED && kind == TableKind::Fast)
    }

    fn state_refusal(machine: &Self::Machine) -> Option<&'static str> {
        machine.md.pro().and_then(pro::Cart::accelerator)
    }

    fn device_can_stop(machine: &Self::Machine) -> bool {
        Self::state_refusal(machine).is_none()
    }

    fn enter<X: Exec>(
        machine: &mut Self::Machine,
        exec: &mut Execution<'_, X>,
        from: u64,
        _target: top_time::Time,
    ) -> Result<(), (top_time::Time, crate::RunFault)> {
        if exec.exact() && machine.slot.island.pair.fast_cartridge_rom {
            exec.stop_device(
                from,
                crate::md::VDP_FAULT_SOURCE,
                RenderError::DisabledHacks(
                    VideoHacks::STRICT.with(HackId::X32FastCartridgeRom, true),
                ),
            );
            return Ok(());
        }
        S32xProfile::<SCI_LINK, GRID, PEER>::run_admitted(machine, exec, from);
        Ok(())
    }
}

impl<const LINK: bool, const GRID: bool, const PEER: bool> S32xProfile<LINK, GRID, PEER> {
    /// [`Composition::run`] without the HACK-0027 refusal of a global Exact
    /// table. Only the debugger calls it directly, to replay one edge on
    /// disposable state and see what each CPU did there.
    #[allow(clippy::inline_always)] // Every Play run passes here; it must not become a call.
    #[inline(always)]
    fn run_admitted<X: Exec>(
        machine: &mut S32xMachine<LINK, GRID, PEER>,
        exec: &mut Execution<'_, X>,
        from: u64,
    ) {
        machine.md.settle_guest_diagnostics(from);
        System::<Self>::run_serial(machine, exec, from);
    }
}

/// What a 32X puts on the cartridge edge: the adapter's own devices and its
/// side of the connector. `H` is what only one of the assemblies carries.
pub struct S32xUnit<
    const SCI_LINK: bool = false,
    const GRID: bool = true,
    const PEER: bool = false,
    H = (),
> {
    pub(crate) island: XIsland,
    pub(crate) link: XLink,
    pub(crate) harness: H,
}

/// The parts of a cartridge 32X that a 32X CD never has: a vector overlay of
/// any size and the synthetic endpoints of the isolated seam harness.
pub struct Harness {
    // Only the isolated seam harness enables the synthetic endpoint arbiter.
    fixture_endpoints: bool,
    overlay: Box<[u8]>,
    port: Endpoint<M_MASTERS>,
    transfers: driver::Transfers,
}

// A retained high word or an RV decision for the current physical strobe.
/// The original SH request stays open until the last word is admitted.
#[derive(Clone, Copy, Default)]
pub(crate) struct CartRead {
    master: u8,
    seq: u32,
    high: Option<u16>,
    early: Option<u64>,
    invalid: bool,
}
pod_struct!(CartRead {
    1 => master: u8, 2 => seq: u32, 3 => high: Option<u16>,
    4 => early: Option<u64>, 5 => invalid: bool,
});

impl CartRead {
    fn matches(self, req: &CycleReq) -> bool {
        self.master == req.master && self.seq == req.seq
    }

    fn valid(self, cart: Option<top_bus::Transaction>, slot: map::CartridgeSlot, cut: u64) -> bool {
        slot.ram_board()
            && (!self.invalid || slot == map::CartridgeSlot::Pro)
            && cart.is_some_and(|cart| {
                self.matches(cart.req())
                    && if let Some(at) = self.early {
                        self.high.is_none()
                            && cart.req().size == top_bus::Size::Long
                            && cart.timing().end.is_none()
                            && at >= cut
                    } else {
                        (self.high.is_some() && cart.req().size == top_bus::Size::Long)
                            || (self.invalid && cart.timing().end.is_some())
                    }
            })
    }
}

pub(crate) struct XIsland {
    cooperative: cooperative::State,
    receiver: input::Receiver,
    video: video::Video,
    pwm: pwm::Pwm,
    fifo: dreq::Fifo,
    port: Endpoint<X_MASTERS>,
    sdram_fixture: u32,
    pair: pair::Sh2Pair,
    cart_read: Option<CartRead>,
}

#[derive(Clone, Copy)]
pub(crate) struct InitialVideo(video::IrqRaster, video::RasterPhase);

impl XIsland {
    pub(crate) fn retirements(&self) -> [u64; 2] {
        self.pair.benchmark_retirements()
    }

    pub(crate) fn initial_video(&self) -> InitialVideo {
        InitialVideo(self.video.irq_raster(), self.video.raster_phase())
    }

    fn new(pair: pair::Sh2Pair, video: video::Video, map: &map::Map) -> Self {
        Self {
            cooperative: cooperative::State::default(),
            receiver: input::Receiver::new(map.irq, video.irq_raster(), video.raster_phase()),
            video,
            pwm: pwm::Pwm::POWER,
            fifo: dreq::Fifo::POWER,
            port: Endpoint::new(),
            sdram_fixture: 0,
            pair,
            cart_read: None,
        }
    }

    pub(crate) fn blocks(&self, mut f: impl FnMut(&MemBlock)) {
        self.pair.blocks(&mut f);
        self.video.pages.iter().for_each(&mut f);
        f(&self.video.cram);
    }

    pub(crate) fn blocks_mut(&mut self, mut f: impl FnMut(&mut MemBlock)) {
        self.pair.blocks_mut(&mut f);
        self.video.pages.iter_mut().for_each(&mut f);
        f(&mut self.video.cram);
    }

    fn install_firmware(
        pair: &mut pair::Sh2Pair,
        firmware: S32xFirmware,
    ) -> (map::Map, Box<[u8; 256]>) {
        pair.cold_boot([firmware.master, firmware.slave]);
        let mut map = map::Map::enabled(firmware.overlay.as_slice());
        map.aden = false;
        (map, firmware.overlay)
    }

    pub(crate) fn for_cd(
        md: &MdMachine,
        slot: map::CartridgeSlot,
        firmware: S32xFirmware,
        play: bool,
    ) -> (Self, map::Map, Box<[u8; 256]>) {
        let mut video = video::Video::new(md.md_board().pal);
        let (at, phase) = md.adapter_raster();
        video.sync(at, phase);
        let mut pair = pair::Sh2Pair::with_vectors(false, slot, true);
        // crates/top-core/src/x32cd/mod.rs notes 6-7 (single-source): RES high at power, ADEN low.
        let (map, overlay) = Self::install_firmware(&mut pair, firmware);
        if !play {
            // The cartridge cold loader leaves the CPUs held for a RES write.
            // Here the two ROMs poll ADEN while Main boots the disc.
            pair.deliver_reset(true, 0).expect("cold SH edge");
        }
        let mut x = Self::new(pair, video, &map);
        x.cooperative.active = play;
        (x, map, overlay)
    }

    #[cfg(test)]
    pub(crate) fn cd_fifo(&self) -> dreq::DreqView {
        if self.cooperative.active {
            self.cooperative.devices.inspect()
        } else {
            self.fifo.inspect()
        }
    }

    #[cfg(test)]
    pub(crate) fn play_clock(&self, chip: usize) -> u64 {
        self.pair.play_clock(chip)
    }

    #[cfg(test)]
    pub(crate) fn cd_comm(&self) -> [u8; 16] {
        self.pair.comm.bytes
    }

    // Sweep the receiving SH clock independently of the 350-tick MD grid.
    #[cfg(test)]
    pub(crate) fn receive_res(&mut self, edge: u64) {
        self.pair.deliver_reset(false, edge).unwrap();
    }

    #[cfg(test)]
    pub(crate) fn assert_sh_pins(&self, resets: [u64; 2], levels: [u8; 2]) {
        assert_eq!(self.pair.reset_edges(), resets);
        assert_eq!(self.pair.irq_levels(), levels);
    }

    #[cfg(test)]
    pub(crate) fn assert_cold(&self, slot: map::CartridgeSlot) {
        assert_eq!(self.pair.cartridge_slot, slot);
        assert_eq!(self.pair.reset_edges(), [1; 2]);
        assert_eq!(self.pair.boot_len(), [2048, 1024]);
        assert_eq!(self.pair.comm.bytes, [0; 16]);
        assert_eq!(self.pair.state().edge(), 0);
        let fifo = self.fifo.inspect();
        assert!(!fifo.armed && !fifo.pin && fifo.ready == 0);
        assert!(self.pwm == pwm::Pwm::POWER);
    }

    pub(crate) fn capture(&self, md: &MdMachine) -> XScalars {
        XScalars {
            cooperative: self.cooperative,
            receiver: self.receiver.snapshot(),
            integration: md.pwm_integration(),
            video: self.video.regs,
            pwm: self.pwm,
            fifo: self.fifo,
            pair: self.pair.state(),
            cart_read: self.cart_read,
        }
    }

    pub(crate) fn restore(&mut self, md: &mut MdMachine, s: &XScalars) {
        self.video.diagnostics.restored();
        self.cooperative = s.cooperative;
        self.receiver = input::Receiver::from_state(&s.receiver);
        self.fifo = s.fifo;
        self.pwm = s.pwm;
        self.video.regs = s.video;
        self.video.invalidate_calendar();
        self.rewind_capture();
        self.pair.load(&s.pair);
        self.cart_read = s.cart_read;
        md.restore_pwm(s.integration);
    }
}

/// Adapter records linking the shared MD host to the X island.
#[derive(Clone, Copy)]
pub(crate) struct XLink {
    pub(crate) map: map::Map,
    pub(crate) comm_cycle: top_bus::Transaction,
    pub(crate) pair_comm_cycle: top_bus::Transaction,
    pub(crate) sound_cart_end: Option<u64>,
    pub(crate) irq_edges: [Option<u64>; 3],
}
pod_struct!(XLink {
    1 => map: map::Map, 2 => comm_cycle: top_bus::Transaction,
    3 => pair_comm_cycle: top_bus::Transaction, 4 => sound_cart_end: Option<u64>,
    5 => irq_edges: [Option<u64>; 3],
});

impl XLink {
    pub(crate) fn new(map: map::Map) -> Self {
        Self {
            map,
            comm_cycle: top_bus::Transaction::default(),
            pair_comm_cycle: top_bus::Transaction::default(),
            sound_cart_end: None,
            irq_edges: [None; 3],
        }
    }
}

/// Board-only state for 32X CD. The synthetic endpoint harness and
/// experimental peer turns are never installed in this composition.
#[derive(Clone, Copy)]
pub(crate) struct XScalars {
    cooperative: cooperative::State,
    receiver: input::State,
    integration: Option<pwm::Integration>,
    video: video::Registers,
    pwm: pwm::Pwm,
    fifo: dreq::Fifo,
    pair: pair::PairState,
    pub(crate) cart_read: Option<CartRead>,
}
pod_struct!(XScalars {
    1 => cooperative: cooperative::State, 2 => receiver: input::State,
    3 => integration: Option<pwm::Integration>, 4 => video: video::Registers,
    5 => pwm: pwm::Pwm, 6 => fifo: dreq::Fifo, 7 => pair: pair::PairState,
    8 => cart_read: Option<CartRead>,
});
impl XScalars {
    pub(crate) const fn edge(&self) -> u64 {
        self.pair.edge()
    }

    pub(crate) fn valid_host_state(
        &self,
        md: &MdScalars,
        config: &<MdMachine as Stateful>::Config,
        sound_cart_end: Option<u64>,
    ) -> bool {
        self.integration
            .is_some_and(|pwm| md.valid_pwm_audio(&pwm, config))
            && valid_cart_hold(md, &self.pair, sound_cart_end)
    }

    /// Validate serial continuations, including an in-flight board transfer.
    pub(crate) fn validate_serial(
        &self,
        slot: map::CartridgeSlot,
        map: &map::Map,
        sh: &top_bus::Transaction,
    ) -> Result<(), StateError> {
        let edge = self.pair.edge();
        if self
            .cart_read
            .is_some_and(|r| !r.valid(self.pair.cart_cycle(), slot, edge))
            || self.pair.sci_link
            || self.pair.boot_len() != [2048, 1024]
            || self.cooperative.active
            || !self.cooperative.valid(0, cooperative::MainService::CD)
            || !self.video.valid(edge)
            || !self.pwm.valid(edge)
            || !self.fifo.valid(edge)
            || !self
                .receiver
                .valid(edge, self.video.raster_phase(), map.irq.fm)
            || !self.pair.matches_comm(sh)
            || self.receiver.fifo_cause.is_some() && self.fifo.deadline().is_none()
            || self.video.half.is_some()
                && (sh.phase() != RecordPhase::Granted || !video::long_vdp(sh.req()))
            || sh.pending_effect().is_some()
                && video::long_vdp(sh.req())
                && self.video.half.is_none()
            || !valid_system_read(map, sh, edge)
        {
            return Err(StateError::InvalidScalar);
        }
        pair::Sh2Pair::validate_profile(&self.pair, None, slot)
    }

    pub(crate) fn validate_play(
        &self,
        service: cooperative::MainService,
        InitialVideo(raster, phase): InitialVideo,
    ) -> Result<(), StateError> {
        let edge = self.pair.edge();
        if self.cart_read.is_some()
            || self.pair.sci_link
            || self.pair.boot_len() != [2048, 1024]
            || !self.cooperative.active
            || !self.pair.idle_serial_links()
            || !self.cooperative.valid(edge, service)
            || !self.video.valid(edge)
            || self.video.half.is_some()
            || !self.pwm.valid(edge)
            || self.fifo != dreq::Fifo::POWER
            || !self.receiver.idle(raster, phase)
        {
            return Err(StateError::InvalidScalar);
        }
        self.pair.validate_direct(&self.cooperative.turns)
    }
}

/// Independent board event inputs. CMD and VRES have dedicated MD sources.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum S32xIrq {
    Pwm,
    Horizontal,
    Vertical,
}

/// A Mega Drive with a 32X and nothing on the expansion edge.
pub type S32xMachine<
    const SCI_LINK: bool = false,
    const GRID: bool = true,
    const PEER: bool = false,
> = md::Tower<S32xUnit<SCI_LINK, GRID, PEER, Harness>, md::NoExpansion, S32xConfig>;

impl<const SCI_LINK: bool, const GRID: bool, const PEER: bool> crate::DiagnosticMachine
    for S32xMachine<SCI_LINK, GRID, PEER>
{
    fn set_diagnostics(&mut self, enabled: bool) {
        self.md.set_diagnostics(enabled);
        self.slot.island.video.diagnostics.enable(enabled);
        if enabled {
            self.slot
                .island
                .video
                .diagnostics
                .push(self.slot.link.map.diagnostic_controls());
            self.slot
                .island
                .video
                .diagnostics
                .push(crate::DiagnosticEvent::Pwm {
                    running: self.slot.island.pwm.running(),
                });
        }
    }

    fn suspend_diagnostics(&mut self, suspended: bool) {
        self.md.suspend_diagnostics(suspended);
        self.slot.island.video.diagnostics.suspend(suspended);
    }

    fn drain_diagnostics(&mut self, sink: &mut dyn FnMut(crate::DiagnosticEvent)) -> u64 {
        self.slot
            .island
            .video
            .diagnostics
            .drain(sink)
            .saturating_add(self.md.drain_diagnostics(sink))
    }
}

#[derive(Clone, Copy)]
pub struct S32xScalars {
    cooperative: cooperative::State,
    receiver: input::State,
    integration: Option<pwm::Integration>,
    video: video::Registers,
    pwm: pwm::Pwm,
    fifo: dreq::Fifo,
    map: map::Map,
    comm_cycle: top_bus::Transaction,
    pair_comm_cycle: top_bus::Transaction,
    irq_edges: [Option<u64>; 3],
    sound_cart_end: Option<u64>,
    md: MdScalars,
    m: Endpoint<M_MASTERS>,
    x: Endpoint<X_MASTERS>,
    transfers: driver::Transfers,
    sdram_fixture: u32,
    pair: pair::PairState,
}

pod_struct!(S32xScalars {
    1 => md: MdScalars, 2 => m: Endpoint<M_MASTERS>, 3 => x: Endpoint<X_MASTERS>,
    4 => transfers: driver::Transfers, 5 => sdram_fixture: u32, 6 => pair: pair::PairState, 7 => map: map::Map, 8 => comm_cycle: top_bus::Transaction, 9 => pair_comm_cycle: top_bus::Transaction, 10 => sound_cart_end: Option<u64>, 11 => irq_edges: [Option<u64>;3], 12 => fifo: dreq::Fifo, 13 => pwm: pwm::Pwm, 14 => integration: Option<pwm::Integration>, 15 => video: video::Registers, 16 => receiver: input::State, 17 => cooperative: cooperative::State,
});

impl S32xScalars {
    fn valid_pwm(&self, config: &S32xConfig) -> bool {
        let cut = self.pair.edge();
        self.pwm.valid(cut)
            && valid_system_read(&self.map, &self.pair_comm_cycle, cut)
            && self
                .integration
                .is_none_or(|p| self.md.valid_pwm_audio(&p, &config.md))
    }
    fn valid_cart(&self) -> bool {
        valid_cart_hold(&self.md, &self.pair, self.sound_cart_end)
    }
}

fn valid_system_read(map: &map::Map, record: &top_bus::Transaction, cut: u64) -> bool {
    let mid_read = !record.req().kind.is_write()
        && map::system_long(record.req())
        && record
            .pending_effect()
            .is_some_and(|end| end >= cut && end.saturating_sub(map::SYSTEM_WORD_TICKS) < cut);
    map.sh_read_high.is_some() == mid_read
}

fn valid_cart_hold(md: &MdScalars, pair: &pair::PairState, sound_cart_end: Option<u64>) -> bool {
    let Some(end) = sound_cart_end else {
        return true;
    };
    // The cartridge hold survives data consumption and the shorter
    // MD main-bus overlap, until the Z80 sound cycle retires.
    end >= pair.edge()
        && end != u64::MAX
        && md.sound_holds_cart_through(end, pair.edge())
        && md
            .cart_cycle()
            .and_then(|r| r.timing().end)
            .is_none_or(|md| md == end)
        && pair.cart_cycle().and_then(|r| r.timing().end).is_none()
}

#[derive(Clone)]
pub struct S32xConfig {
    file: alloc::sync::Arc<file::Configuration>,
    initial_raster: video::IrqRaster,
    initial_phase: video::RasterPhase,
    play_schedule: CartridgeSchedule,
    main_service: cooperative::MainService,
    fast_cartridge_rom: bool,
    corrected_wdt: bool,
    strict: bool,
    md: <MdMachine as Stateful>::Config,
    boot_len: [u32; 2],
    pro: Option<pro::Config>,
}

impl S32xConfig {
    const fn cooperative_epoch(&self) -> u32 {
        if self.pro.is_some() { 60 } else { 59 }
    }
}

impl<const SCI_LINK: bool, const GRID: bool, const PEER: bool> Stateful
    for S32xMachine<SCI_LINK, GRID, PEER>
{
    type Scalars = peer::ProfileScalars<PEER>;
    type Config = S32xConfig;
    const CHUNK: [u8; 4] = *b"SERX";
    const VERSION: u16 = if PEER {
        22
    } else if GRID {
        // Cart SERX includes the endpoint harness. Version 24 is reserved
        // for the combined 32X CD board (file::CD_BOARD_VERSION).
        23
    } else {
        21
    };

    fn config(&self) -> &Self::Config {
        &self.config
    }

    fn save_scalars(&self, out: &mut Self::Scalars) {
        *out = S32xProfile::<SCI_LINK, GRID, PEER>::scalar_seed(self);
    }

    fn load_scalars(&mut self, src: &Self::Scalars) {
        self.slot.island.video.diagnostics.restored();
        self.slot.island.cooperative = src.cooperative;
        self.slot.island.pair.turns = src.turns;
        self.slot.island.receiver = input::Receiver::from_state(&src.receiver);
        self.slot.link.irq_edges = src.irq_edges;
        self.slot.link.map = src.map;
        self.slot.island.fifo = src.fifo;
        self.slot.island.pwm = src.pwm;
        self.slot.island.video.regs = src.video;
        self.slot.island.video.invalidate_calendar();
        if let Some(out) = &mut self.slot.island.video.capture {
            **out = video::Capture::new(src.pair.edge());
        }
        self.md.restore_pwm(src.integration);
        self.slot.link.comm_cycle = src.comm_cycle;
        self.slot.link.pair_comm_cycle = src.pair_comm_cycle;
        self.slot.link.sound_cart_end = src.sound_cart_end;
        self.md.load_scalars(&src.md);
        self.slot.harness.port = src.m;
        self.slot.island.port = src.x;
        self.slot.island.sdram_fixture = src.sdram_fixture;
        self.slot.island.pair.load(&src.pair);
        self.slot.island.cart_read = src.cart_read;
        if let Some(pro) = self.md.pro_mut() {
            pro.restore(src.pro.as_ref().expect("validated PRO board"));
        }
        self.slot.harness.transfers = src.transfers;
    }

    fn validate(s: &Self::Scalars, config: &Self::Config) -> Result<(), StateError> {
        let slot = if let Some(config) = &config.pro {
            if s.pro.is_none_or(|p| !p.valid(config)) {
                return Err(StateError::InvalidScalar);
            }
            map::CartridgeSlot::Pro
        } else {
            if s.pro.is_some() {
                return Err(StateError::InvalidScalar);
            }
            map::CartridgeSlot::Inserted
        };
        let direct = s.cooperative.active;
        if s.cart_read
            .is_some_and(|r| direct || !r.valid(s.pair.cart_cycle(), slot, s.pair.edge()))
        {
            return Err(StateError::InvalidScalar);
        }
        if direct
            && (config.play_schedule != CartridgeSchedule::Cooperative
                || !s.cooperative.valid(s.pair.edge(), config.main_service)
                || s.comm_cycle != top_bus::Transaction::default()
                || s.pair_comm_cycle != top_bus::Transaction::default()
                || !s.receiver.idle(config.initial_raster, config.initial_phase))
        {
            return Err(StateError::InvalidScalar);
        }
        if GRID
            && !direct
            && (!s
                .receiver
                .valid(s.pair.edge(), s.video.raster_phase(), s.map.irq.fm)
                || (s.receiver.fifo_cause.is_some() && s.fifo.deadline().is_none()))
        {
            return Err(StateError::InvalidScalar);
        }
        // Both boards consume future edges scheduled through submit_irq.
        if s.irq_edges
            .iter()
            .flatten()
            .any(|&at| at < s.pair.edge() || at == u64::MAX || PEER && at % input::QUANTUM != 0)
            || s.map.vres_at.is_some_and(|at| at >= s.pair.edge())
            || s.map.boot_fired & !map::RETIRED_BOOT_BITS != 0
            || !s.map.valid()
            || !s.video.valid(s.pair.edge())
            || s.video.half.is_some()
                && (s.pair_comm_cycle.phase() != RecordPhase::Granted
                    || !video::long_vdp(s.pair_comm_cycle.req()))
            || s.pair_comm_cycle.pending_effect().is_some()
                && video::long_vdp(s.pair_comm_cycle.req())
                && s.video.half.is_none()
            || !s.valid_pwm(config)
            || !s.fifo.valid(s.pair.edge())
            || !direct
                && (!s.valid_cart()
                    || !s.md.matches_comm(&s.comm_cycle, s.map.aden)
                    || !s.pair.matches_comm(&s.pair_comm_cycle))
        {
            return Err(StateError::InvalidScalar);
        }
        if s.pair.boot_len() != config.boot_len {
            return Err(StateError::Identity);
        }
        MdMachine::validate(&s.md, &config.md)?;
        s.m.validate(0, &s.transfers)?;
        s.x.validate(M_MASTERS, &s.transfers)?;
        if s.pair.sci_link != SCI_LINK {
            return Err(StateError::InvalidScalar);
        }
        if PEER && !s.turns.valid(s.pair.edge()) {
            return Err(StateError::InvalidScalar);
        }
        if direct {
            s.pair.validate_direct(&s.cooperative.turns)?;
        } else {
            pair::Sh2Pair::validate_profile(&s.pair, PEER.then_some(&s.turns), slot)?;
        }
        s.transfers.validate()
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        self.md.blocks(&mut f);
        self.slot.island.blocks(&mut f);
        if let Some(pro) = self.md.pro() {
            f(&pro.ram);
            f(&pro.sd);
        }
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        self.md.blocks_mut(&mut f);
        self.slot.island.blocks_mut(&mut f);
        if let Some(pro) = self.md.pro_mut() {
            f(&mut pro.ram);
            f(&mut pro.sd);
        }
    }

    fn describe_positional<W: Put>(&self, w: &mut W) {
        Self::describe_instances(w);
        if self.config.pro.is_some() {
            w.put(&pro::PATH);
            pro::VERSION.put(w);
            pro::State::describe(w);
            Option::<CartRead>::describe(w);
        }
    }

    fn positional_scalar_len(&self) -> usize {
        Self::Scalars::WIRE_LEN
            + if self.config.pro.is_some() {
                pro::State::WIRE_LEN + Option::<CartRead>::WIRE_LEN
            } else {
                0
            }
    }

    fn put_positional<W: Put>(&self, scalars: &Self::Scalars, w: &mut W) {
        scalars.put(w);
        if let Some(pro) = scalars.pro {
            pro.put(w);
            scalars.cart_read.put(w);
        }
    }

    fn get_positional<R: top_state::Get>(
        &self,
        scalars: &mut Self::Scalars,
        r: &mut R,
    ) -> Result<(), StateError> {
        scalars.get(r)?;
        if self.config.pro.is_some() {
            let mut pro = pro::State::default();
            pro.get(r)?;
            scalars.pro = Some(pro);
            scalars.cart_read.get(r)?;
        }
        Ok(())
    }

    fn describe_instances<W: Put>(w: &mut W) {
        MdMachine::describe_instances(w);
        w.put(b"X32 ");
        w.put(&Self::CHUNK);
        Self::VERSION.put(w);
        <Endpoint<M_MASTERS> as top_state::Pod>::describe(w);
        <Endpoint<X_MASTERS> as top_state::Pod>::describe(w);
        u32::describe(w);
        pair::PairState::describe(w);
        map::Map::describe(w);
        dreq::Fifo::describe(w);
        pwm::Pwm::describe(w);
        video::Registers::describe(w);
        Option::<pwm::Integration>::describe(w);
        top_bus::Transaction::describe(w);
        top_bus::Transaction::describe(w);
        Option::<u64>::describe(w);
        <[Option<u64>; 3]>::describe(w);
        <driver::Transfers as top_state::Pod>::describe(w);
        if GRID {
            input::State::describe(w);
            if !PEER {
                cooperative::State::describe(w);
            }
        }
        if PEER {
            peer::Turns::describe(w);
        }
    }

    fn scalar_instances<F: FnMut([u8; 4], [u8; 4], u64)>(s: &Self::Scalars, mut f: F) {
        MdMachine::scalar_instances(&s.md, &mut f);
        let mut h = top_state::Xxh64::new(0);
        h.put(b"X32 ");
        h.put(&Self::CHUNK);
        s.m.put(&mut h);
        s.x.put(&mut h);
        s.sdram_fixture.put(&mut h);
        s.pair.put(&mut h);
        s.map.put(&mut h);
        s.fifo.put(&mut h);
        s.pwm.put(&mut h);
        s.video.put(&mut h);
        s.integration.put(&mut h);
        s.comm_cycle.put(&mut h);
        s.pair_comm_cycle.put(&mut h);
        s.sound_cart_end.put(&mut h);
        s.irq_edges.put(&mut h);
        s.transfers.put(&mut h);
        if GRID {
            s.receiver.put(&mut h);
            if !PEER {
                s.cooperative.put(&mut h);
            }
        }
        if PEER {
            s.turns.put(&mut h);
        }
        f(*b"X32 ", Self::CHUNK, h.finish());
        if let Some(pro) = s.pro {
            let mut h = top_state::Xxh64::new(0);
            pro.put(&mut h);
            s.cart_read.put(&mut h);
            f(pro::PATH, pro::PATH, h.finish());
        }
    }
}

/// Authored diagnostic images, in master/slave order for the SH slots.
pub struct BootFixture {
    pub overlay: Box<[u8]>,
    pub writer: Box<[u8]>,
    pub boot: [Box<[u8]>; 2],
    pub vectors: [Box<[u8]>; 2],
    pub payload: [Box<[u8]>; 2],
}

impl System<crate::S32xCd> {
    /// Allow whole-line composition on the next 32X CD Play interval.
    /// Disable to compare the dot mux without changing the saved board.
    pub fn set_32x_line_batching(&mut self, enabled: bool) {
        self.access(&crate::md::OWNER_KEY)
            .with_auxiliary(|m| m.slot.island.video.batch_lines = enabled);
    }

    /// Give the two SH-2s host code for their stretches in Fastest. It is not
    /// part of the state, and no result changes.
    pub fn set_sh2_engines(&mut self, engines: Sh2Engines) {
        self.access(&crate::md::OWNER_KEY)
            .with_auxiliary(|m| m.slot.island.pair.set_engines(engines));
    }
}

impl<const LINK: bool, const GRID: bool, const PEER: bool> System<S32xProfile<LINK, GRID, PEER>> {
    /// Allow whole-line composition on the next cartridge Play interval.
    /// Disable to compare the dot mux without changing the saved board.
    pub fn set_32x_line_batching(&mut self, enabled: bool) {
        self.access(&crate::md::OWNER_KEY)
            .with_auxiliary(|m| m.slot.island.video.batch_lines = enabled);
    }

    /// Give the two SH-2s host code for their stretches in Fastest. It is not
    /// part of the state, and no result changes.
    pub fn set_sh2_engines(&mut self, engines: Sh2Engines) {
        self.access(&crate::md::OWNER_KEY)
            .with_auxiliary(|m| m.slot.island.pair.set_engines(engines));
    }

    /// Read-only view of the 64 KiB Main 68000 work RAM in native big-endian byte order.
    #[must_use]
    pub fn work_ram(&self) -> &[u8] {
        self.machine().md.work_ram()
    }

    /// Read-only view of the 256 KiB SH-2 SDRAM in native big-endian byte order.
    #[must_use]
    pub fn sdram(&self) -> &[u8] {
        self.machine().slot.island.pair.sdram()
    }

    /// Install the session's enabled cheat patches on the MD
    /// cartridge ROM read path. Session state only.
    pub fn set_cheats(&mut self, patches: &top_cheats::Patches) -> top_cheats::Support {
        top_cheats::Support {
            rom: self
                .access(&crate::md::OWNER_KEY)
                .with_auxiliary(|m| m.md.set_cheats(patches)),
            ram: true,
        }
    }

    /// Apply one field of cheat RAM writes to MD-side RAM at the
    /// current cut. Returns true when a page changed.
    pub fn apply_cheat_ram(&mut self, patches: &top_cheats::Patches) -> bool {
        let pages = self.machine().md.cheat_ram_pages(patches);
        let mut changed = false;
        for (id, page, bytes) in pages {
            changed |= self
                .access(&crate::md::OWNER_KEY)
                .patch_page(id, page, &bytes)
                .unwrap_or(false);
        }
        changed
    }

    /// Saved MD output contract; include in movie/netplay compatibility.
    #[must_use]
    pub const fn audio_projection(&self) -> top_audio::MdProjection {
        self.machine().md.audio_projection()
    }

    /// Publish unoccluded MD video, native 32X active dots and mixed PCM at the same cut.
    /// A missing 32X span reports its first unresolved raster or page-end condition.
    /// The source spans are staged only for this call and replayed on an observer stop.
    pub fn run_serial_with_sources<X: Exec>(
        &mut self,
        exec: &mut X,
        target: crate::Time,
        recovery: &mut crate::Slot<S32xMachine<LINK, GRID, PEER>>,
        md: &mut impl top_bus::av::FrameSink,
        mars: &mut impl top_bus::av::FrameSink,
        audio: &mut impl top_bus::av::AudioSink,
    ) -> (
        crate::RunOutcome<<X::Obs as crate::Observer>::Reason>,
        Option<top_bus::AdapterObservation>,
    )
    where
        X::Obs: crate::Rewind,
    {
        self.run_serial_video(exec, target, recovery, &mut (), audio, Some((md, mars)))
    }

    /// Drive the mux once and optionally deliver its two unoccluded inputs at the same cut.
    /// The second return value identifies the first missing MARS source span.
    pub fn run_serial_video<X: Exec>(
        &mut self,
        exec: &mut X,
        target: crate::Time,
        recovery: &mut crate::Slot<S32xMachine<LINK, GRID, PEER>>,
        composite: &mut impl top_bus::av::FrameSink,
        audio: &mut impl top_bus::av::AudioSink,
        layers: Option<(
            &mut dyn top_bus::av::FrameSink,
            &mut dyn top_bus::av::FrameSink,
        )>,
    ) -> (
        crate::RunOutcome<<X::Obs as crate::Observer>::Reason>,
        Option<top_bus::AdapterObservation>,
    )
    where
        X::Obs: crate::Rewind,
    {
        let start = self.cut().edge;
        self.access(&crate::md::OWNER_KEY).with_auxiliary(|m| {
            m.slot.island.begin_capture(start);
            if m.config.play_schedule == CartridgeSchedule::Cooperative
                && !X::OBSERVED
                && !X::STEPPED
            {
                m.md.begin_mux_output();
            } else {
                m.md.begin_output(crate::MdOutput::default(), true);
            }
        });
        let outcome = self.run_until(exec, target, recovery);
        let hooks = exec.hooks();
        let md = {
            let _audio = hooks.scope(Stage::Mix);
            self.access(&crate::md::OWNER_KEY)
                .with_auxiliary(|m| m.md.publish_output(&outcome, &mut (), audio))
        };
        let _video = hooks.scope(Stage::Video);
        let end = self.cut().edge;
        let committed = matches!(
            outcome,
            crate::RunOutcome::Reached(_)
                | crate::RunOutcome::Stopped { .. }
                | crate::RunOutcome::DeviceStopped { .. }
                | crate::RunOutcome::UnknownHardware { .. }
        );
        let missing = self.access(&crate::md::OWNER_KEY).with_auxiliary(|m| {
            m.slot
                .island
                .finish_capture(committed.then_some(end), md, composite, layers)
        });
        (outcome, missing)
    }

    /// Publish this exclusive interval on the mux output and native stereo PCM grid.
    pub fn run_serial_with_sinks<X: Exec>(
        &mut self,
        exec: &mut X,
        target: crate::Time,
        recovery: &mut crate::Slot<S32xMachine<LINK, GRID, PEER>>,
        video: &mut impl top_bus::av::FrameSink,
        audio: &mut impl top_bus::av::AudioSink,
    ) -> crate::RunOutcome<<X::Obs as crate::Observer>::Reason>
    where
        X::Obs: crate::Rewind,
    {
        self.run_serial_video(exec, target, recovery, video, audio, None)
            .0
    }
}

/// Immutable vector overlay and per-CPU boot ROMs supplied by the host.
#[derive(Clone)]
pub struct S32xFirmware {
    pub overlay: Box<[u8; 256]>,
    pub master: Box<[u8; 2048]>,
    pub slave: Box<[u8; 1024]>,
}

enum SerialBoot {
    Empty,
    Diagnostic(BootFixture),
    Firmware(S32xFirmware),
    ProFirmware(S32xFirmware, Box<pro::Cart>),
}

impl<const PEER: bool> System<S32xProfile<false, true, PEER>> {
    /// Behaviour epoch of the same unwired firmware board after a cooperative
    /// cold boot. Strict video has no cooperative constructor.
    #[must_use]
    pub fn cooperative_epoch(&self) -> Option<u32> {
        let config = &self.machine().config;
        (!config.strict).then(|| config.cooperative_epoch())
    }

    #[must_use]
    #[cfg(feature = "native-bench")]
    pub fn benchmark_retirements(&self) -> [u64; 2] {
        self.machine().slot.island.pair.benchmark_retirements()
    }

    #[must_use]
    pub fn md_board(&self) -> Board {
        self.machine().md.md_board()
    }

    /// The cartridge and the TMSS boot ROM, when the console runs one, in the
    /// order of the plain console's list.
    #[must_use]
    pub fn mounted_media(&self) -> alloc::vec::Vec<crate::MdMedium> {
        self.machine().md.mounted_media()
    }

    /// The board in the cartridge slot of the adapter.
    ///
    /// # Errors
    /// Refuses a machine without a native cartridge.
    pub fn cartridge_board(&self) -> Result<top_cart::Board, top_cart::CartError> {
        self.machine().md.cartridge_board()
    }

    /// Whether the cartridge is a Mega `EverDrive` PRO.
    #[must_use]
    pub fn has_pro(&self) -> bool {
        self.machine().config.pro.is_some()
    }

    /// SHA-256 of the three adapter ROMs, in the order of [`S32xFirmware`]:
    /// 68000 vectors, master SH-2, slave SH-2. `None` for a machine that a
    /// fixture started without them.
    #[must_use]
    pub fn adapter_firmware(&self) -> Option<[[u8; 32]; 3]> {
        self.machine().config.file.firmware()
    }

    /// Name of the mounted board with device-local, noncheckpointable state.
    #[must_use]
    pub fn accelerator(&self) -> Option<&'static str> {
        self.machine().md.pro().and_then(pro::Cart::accelerator)
    }

    /// Whether this cartridge has a live embedded M92 board.
    #[must_use]
    pub fn live_m92(&self) -> bool {
        self.machine().md.pro().is_some_and(pro::Cart::live_m92)
    }

    /// Host error from a guest arm request or live picture delivery.
    #[must_use]
    pub fn live_m92_failure(&self) -> Option<&str> {
        self.machine().md.pro().and_then(pro::Cart::m92_failure)
    }

    #[must_use]
    pub fn multitap_bus(&self) -> (bool, usize) {
        self.machine().md.multitap_bus_at(self.cut().edge)
    }

    #[must_use]
    pub fn accessory(&self, port: top_io::PortId) -> top_io::Accessory {
        self.machine().md.accessory_at(port, self.cut().edge)
    }

    /// Free keyboard FIFO slots, including pending host events at the cut.
    #[must_use]
    pub fn keyboard_capacity(&self, port: top_io::PortId) -> usize {
        self.machine()
            .md
            .keyboard_capacity_at(port, self.cut().edge)
    }

    #[must_use]
    pub fn pad_buttons(&self, port: top_io::PortId) -> Option<u16> {
        self.machine().md.pad_buttons_at(port, self.cut().edge)
    }

    /// # Errors
    /// Rejects invalid submissions to the underlying MD board.
    pub fn submit_input(
        &mut self,
        at: crate::Time,
        port: top_io::PortId,
        event: top_io::Event,
    ) -> Result<(), crate::SubmitError> {
        if at.domain != top_time::DomainId::Md {
            return Err(crate::SubmitError::Invalid);
        }
        if at.edge < self.cut().edge {
            return Err(crate::SubmitError::Past);
        }
        self.access(&crate::md::OWNER_KEY).admit_with(
            |_| crate::SubmitError::Invalid,
            |m| m.md.queue_input(at.edge, port, event),
        )
    }

    pub fn set_audio_mix(&mut self, mix: top_audio::MdAudioMix) {
        self.access(&crate::md::OWNER_KEY)
            .drive(|m| m.md.set_audio_mix(mix));
    }

    /// The board whose analogue output filter this machine models
    /// (`top_audio::md::filter`). It shapes the sound for the host: saved
    /// states carry it, and the state hash leaves it out, so movies and
    /// netplay do not have to agree on it. States saved before the filter
    /// existed load as the bypass.
    #[must_use]
    pub const fn board_filter(&self) -> top_audio::MdBoardFilter {
        self.machine().md.board_filter()
    }

    /// Select the board output filter between two runs. A new value drops
    /// the filter history, and the next kept sample starts from its own
    /// input. Power-on is the bypass; `MdBoardFilter::COMMON` is the usual
    /// console.
    pub fn set_board_filter(&mut self, board: top_audio::MdBoardFilter) {
        self.access(&crate::md::OWNER_KEY)
            .drive(|m| m.md.set_board_filter(board));
    }

    /// # Errors
    /// Rejects invalid submissions to the underlying MD board.
    pub fn import_save(
        &mut self,
        bytes: &[u8],
    ) -> Result<(), crate::EditError<top_cart::CartError>> {
        self.access(&crate::md::OWNER_KEY).edit(|m| {
            m.md.import_save(bytes)
                .map_err(crate::EditError::Rejected)?;
            Ok(((), true))
        })
    }

    #[must_use]
    pub fn audio_position(&self) -> u64 {
        self.machine().md.audio_position()
    }

    #[must_use]
    pub fn video_columns(&self) -> u8 {
        self.machine().md.video_columns_at()
    }

    #[must_use]
    pub fn video_field_rows(&self, parity: crate::av::Parity) -> (u16, u16) {
        self.machine().md.video_field_rows_at(parity)
    }

    #[must_use]
    pub fn video_active_area(&self) -> (core::ops::Range<u16>, u16) {
        self.machine().md.video_active_area_at()
    }

    #[must_use]
    pub fn video_hacks(&self) -> crate::VideoHacks {
        let sys = self.machine();
        sys.md
            .video_hacks_at()
            .with(HackId::X32FastCartridgeRom, sys.config.fast_cartridge_rom)
    }

    /// Active timing enhancements of the adapter.
    #[must_use]
    pub fn reported_adapter_hacks(&self) -> u32 {
        VideoHacks::STRICT
            .with(
                HackId::X32FastCartridgeRom,
                self.machine().config.fast_cartridge_rom,
            )
            .bits()
    }

    #[must_use]
    pub fn content_hash(&self) -> [u8; 32] {
        self.machine().md.content_hash()
    }

    /// Guest diagnostics retained before the current cut since the last call
    /// (`top_bus::guest`). Derived from bus activity; each kind is reported
    /// once per machine. Observations from execution a restore discarded are
    /// dropped and may be reported again when that execution is replayed.
    pub fn take_guest_diagnostics(&mut self) -> alloc::vec::Vec<top_bus::guest::GuestDiagnostic> {
        let cut = self.cut().edge;
        self.access(&crate::md::OWNER_KEY)
            .with_auxiliary(|m| m.md.take_guest_diagnostics(cut))
    }

    /// Collection is on by default. Turning it off never changes emulation.
    pub fn set_guest_diagnostics(&mut self, enabled: bool) {
        self.access(&crate::md::OWNER_KEY)
            .with_auxiliary(|m| m.md.set_guest_diagnostics(enabled));
    }

    /// # Panics
    /// Requires the native MD cartridge installed at construction.
    #[must_use]
    pub fn export_save(&self) -> &[u8] {
        self.machine().md.export_save().expect("native cartridge")
    }

    /// Queue the press and release of the reset button atomically.
    /// # Errors
    /// Refuses invalid times or insufficient queue capacity.
    pub fn submit_soft_reset(&mut self, at: crate::Time) -> Result<(), crate::SubmitError> {
        if at.domain != top_time::DomainId::Md {
            return Err(crate::SubmitError::Invalid);
        }
        if at.edge < self.cut().edge {
            return Err(crate::SubmitError::Past);
        }
        let pulse = 132 * u64::from(top_time::M68000_TICKS);
        self.access(&crate::md::OWNER_KEY).admit_with(
            |_| crate::SubmitError::Invalid,
            |m| m.md.queue_soft_reset(at.edge, pulse),
        )
    }
    #[must_use]
    pub fn predict_field(&self) -> Option<crate::FieldInterval> {
        self.machine().md.predict_field_at(self.cut().edge)
    }

    #[must_use]
    pub fn field_info(&self, index: u64, interval: crate::FieldInterval) -> crate::av::FieldInfo {
        self.machine().md.field_info_at(index, interval)
    }

    /// Predicted end of the current MD presentation field on the serial board.
    #[must_use]
    pub fn field_end(&self) -> Option<u64> {
        self.machine().md.field_end(self.cut().edge)
    }

    /// Advance the serial board to the earlier of the next field and the
    /// requested cut. Publish the frame hash only after the cut commits.
    #[cfg(feature = "serial-measurement")]
    pub fn run_measurement_field<X: Exec>(
        &mut self,
        exec: &mut X,
        index: u64,
        target: crate::Time,
        recovery: &mut crate::Slot<S32xMachine<false, true, PEER>>,
        scratch: &mut crate::Scratch<S32xMachine<false, true, PEER>>,
        cache: &mut crate::HashCache,
    ) -> crate::RunOutcome<<X::Obs as crate::Observer>::Reason>
    where
        X::Obs: crate::Rewind,
    {
        use crate::RunOutcome;
        let start = self.cut().edge;
        let Some(field) = self.field_end() else {
            return RunOutcome::InvalidTarget;
        };
        let cut = crate::Time::md(target.edge.min(field));
        if target.domain != cut.domain || cut.edge <= start {
            return RunOutcome::InvalidTarget;
        }
        let outcome = self.run_until(exec, cut, recovery);
        if matches!(outcome, RunOutcome::Reached(_)) {
            let hash = match self.state_hash(scratch, cache) {
                Ok(hash) => hash,
                Err(error) => return RunOutcome::StateError(error),
            };
            exec.measurement_frame(crate::measurement::FrameBoundary {
                index,
                start,
                end: cut.edge,
                complete: cut.edge == field,
                state_hash: hash,
            });
        }
        outcome
    }

    /// Restore the pinned diagnostic's synthetic post-release entry.
    ///
    /// # Errors
    /// Rejects any image whose named slot differs from the build manifest.
    pub fn synthetic_boot(
        board: Board,
        cartridge: Box<[u8]>,
        fixture: BootFixture,
        instance: NonZeroU64,
    ) -> Result<Self, MdLoadError> {
        Self::synthetic_boot_wiring(board, cartridge, fixture, instance, false)
    }

    /// Build the diagnostic with the specified master WDT output connection.
    /// # Errors
    /// Rejects an image that differs from the diagnostic manifest.
    pub fn synthetic_boot_wiring(
        board: Board,
        cartridge: Box<[u8]>,
        fixture: BootFixture,
        instance: NonZeroU64,
        corrected_wdt: bool,
    ) -> Result<Self, MdLoadError> {
        use sha2::{Digest, Sha256};
        let manifest = include_str!("../../../../testroms/x32/SHA256SUMS");
        for (name, data) in [
            ("md-cart.bin", &*cartridge),
            ("md-overlay.bin", &*fixture.overlay),
            ("md-writer.bin", &*fixture.writer),
            ("master-boot.bin", &*fixture.boot[0]),
            ("slave-boot.bin", &*fixture.boot[1]),
            ("master-vectors.bin", &*fixture.vectors[0]),
            ("slave-vectors.bin", &*fixture.vectors[1]),
            ("master-payload.bin", &*fixture.payload[0]),
            ("slave-payload.bin", &*fixture.payload[1]),
        ] {
            let line = alloc::format!("{:x}  {name}", Sha256::digest(data));
            if !manifest.lines().any(|entry| entry == line) {
                return Err(MdLoadError::State(StateError::Identity));
            }
        }
        Self::build_serial_config(
            board,
            Image::from_raw(cartridge),
            Box::new([]),
            instance,
            SerialBoot::Diagnostic(fixture),
            corrected_wdt,
            MdOptions::default(),
        )
    }

    /// Construct the serial composition with an MD cartridge and two
    /// held SH-2s. Use the synthetic constructor to install the diagnostic firmware.
    ///
    /// # Errors
    /// Rejects invalid cartridge/firmware, SVP cartridges or an invalid
    /// table/state layout.
    pub fn power_on_serial(
        board: Board,
        cartridge: Box<[u8]>,
        tmss_rom: Box<[u8]>,
        instance: NonZeroU64,
    ) -> Result<Self, MdLoadError> {
        Self::power_on_serial_profile(board, cartridge, tmss_rom, instance)
    }
}

impl<const SCI_LINK: bool, const GRID: bool, const PEER: bool>
    System<S32xProfile<SCI_LINK, GRID, PEER>>
{
    /// Schedule the next eligible raster or PWM source edge for the board encoder.
    /// # Errors
    /// Refuses past or invalid instants and a second pending edge for the same source.
    pub fn submit_irq(
        &mut self,
        source: S32xIrq,
        at: top_time::Time,
    ) -> Result<(), crate::SubmitError> {
        if at.domain != top_time::DomainId::Md || at.edge == u64::MAX {
            return Err(crate::SubmitError::Invalid);
        }
        if at.edge < self.cut().edge {
            return Err(crate::SubmitError::Past);
        }
        self.access(&crate::md::OWNER_KEY).admit_with(
            |_| crate::SubmitError::Invalid,
            |m| {
                let slot = &mut m.slot.link.irq_edges[source as usize];
                if slot.is_some() {
                    return Err(crate::SubmitError::Full);
                }
                let due = if PEER {
                    input::boundary(at.edge)
                } else {
                    at.edge
                };
                if due == u64::MAX {
                    return Err(crate::SubmitError::Invalid);
                }
                *slot = Some(due);
                Ok(())
            },
        )
    }

    /// Queue a front-panel reset edge on the shared MD timebase.
    /// # Errors
    /// Rejects invalid or past times and a full host queue.
    pub fn submit_reset(
        &mut self,
        at: top_time::Time,
        asserted: bool,
    ) -> Result<(), crate::SubmitError> {
        if at.domain != top_time::DomainId::Md || PEER && input::boundary(at.edge) == u64::MAX {
            return Err(crate::SubmitError::Invalid);
        }
        if at.edge < self.cut().edge {
            return Err(crate::SubmitError::Past);
        }
        self.access(&crate::md::OWNER_KEY).admit_with(
            |_| crate::SubmitError::Invalid,
            |m| m.md.queue_button(at.edge, asserted),
        )
    }
    /// Cold start with a normalized cartridge and the three adapter ROMs.
    /// # Errors
    /// Returns MD cartridge, board, or state construction errors.
    pub fn load_cartridge(
        board: Board,
        image: Image,
        tmss: Box<[u8]>,
        options: MdOptions,
        firmware: S32xFirmware,
        instance: NonZeroU64,
    ) -> Result<Self, MdLoadError> {
        Self::build_serial_config(
            board,
            image,
            tmss,
            instance,
            SerialBoot::Firmware(firmware),
            false,
            options,
        )
    }

    /// Cold start with a mounted emulator-only Mega `EverDrive` PRO board.
    ///
    /// # Errors
    /// Refuses unsupported FPGA, board media and invalid adapter options.
    #[allow(clippy::too_many_arguments)] // The existing 32X launch inputs plus board and battery.
    pub fn load_pro_cartridge(
        board: Board,
        image: &Image,
        tmss: Box<[u8]>,
        options: MdOptions,
        firmware: S32xFirmware,
        instance: NonZeroU64,
        pro: crate::ProMount,
        battery: &[u8],
    ) -> Result<Self, MdLoadError> {
        if matches!(pro.fpga, pro::FpgaModel::Orfx | pro::FpgaModel::CartFxHur)
            && (options.strict_video || PEER)
        {
            return Err(MdLoadError::MegaEverDrivePro(
                pro::ProLoadError::RendererPlayOnly,
            ));
        }
        if pro.fpga == pro::FpgaModel::IremM92 && (options.strict_video || PEER) {
            return Err(MdLoadError::MegaEverDrivePro(
                pro::ProLoadError::LiveM92PlayOnly,
            ));
        }
        let pro = pro::Cart::new(pro, Some(image.bytes().into()), battery, board.pal)
            .map_err(MdLoadError::MegaEverDrivePro)?;
        Self::build_serial_config(
            board,
            pro::cartridge_image(image),
            tmss,
            instance,
            SerialBoot::ProFirmware(firmware, Box::new(pro)),
            false,
            pro::cart_options(options, board.pal),
        )
    }

    /// Construct the selected SCI board profile with both SH-2s held in reset.
    ///
    /// # Errors
    /// Returns the same cartridge, firmware and layout errors as `power_on_serial`.
    pub fn power_on_serial_profile(
        board: Board,
        cartridge: Box<[u8]>,
        tmss_rom: Box<[u8]>,
        instance: NonZeroU64,
    ) -> Result<Self, MdLoadError> {
        Self::build_serial_config(
            board,
            Image::from_raw(cartridge),
            tmss_rom,
            instance,
            SerialBoot::Empty,
            false,
            MdOptions::default(),
        )
    }

    #[cfg(test)]
    fn build_serial(
        board: Board,
        cartridge: Box<[u8]>,
        tmss: Box<[u8]>,
        instance: NonZeroU64,
        fixture: Option<BootFixture>,
    ) -> Result<Self, MdLoadError> {
        Self::build_serial_config(
            board,
            Image::from_raw(cartridge),
            tmss,
            instance,
            fixture.map_or(SerialBoot::Empty, SerialBoot::Diagnostic),
            false,
            MdOptions::default(),
        )
    }

    #[cfg(test)]
    fn build_serial_wiring(
        board: Board,
        cartridge: Box<[u8]>,
        tmss: Box<[u8]>,
        instance: NonZeroU64,
        fixture: Option<BootFixture>,
        corrected: bool,
    ) -> Result<Self, MdLoadError> {
        Self::build_serial_config(
            board,
            Image::from_raw(cartridge),
            tmss,
            instance,
            fixture.map_or(SerialBoot::Empty, SerialBoot::Diagnostic),
            corrected,
            MdOptions::default(),
        )
    }
    #[allow(clippy::too_many_lines)] // Assemble the configuration and its identity together.
    fn build_serial_config(
        board: Board,
        image: Image,
        tmss_rom: Box<[u8]>,
        instance: NonZeroU64,
        boot: SerialBoot,
        corrected_wdt: bool,
        options: MdOptions,
    ) -> Result<Self, MdLoadError> {
        if PEER && !GRID {
            return Err(MdLoadError::State(StateError::Identity));
        }
        let tables = [TableKind::Fast, TableKind::Exact, TableKind::Audit]
            .map(S32xProfile::<SCI_LINK, GRID, PEER>::table);
        decode::validate::<SCI_LINK>(
            tables,
            md::route_requirements().map_err(MdLoadError::State)?,
            decode::NEVER_REACH,
        )
        .map_err(MdLoadError::State)?;
        // ADR-0012 r4 point 3: decoder/route V1–V6 and W1–W9 validation
        // above precedes admission of the finite private continuation classes.
        // The helper checks decoder/config compatibility only. M empty prefixes
        // introduce no routes/storage declarations: existing table validation
        // applies, and each dynamic receiver/source/deadline is guarded at use.
        // Their independent action/cut audits and binding mutants live in
        // master::drain_latches and x32_serial/x32_pair tests (PR 4 report).
        if !driver::owner_routes_supported() {
            return Err(MdLoadError::State(StateError::InvalidScalar));
        }
        if !pair::private_prefix_decode_classes_supported() {
            return Err(MdLoadError::State(StateError::InvalidScalar));
        }
        let mut video = video::Video::new(board.pal);
        let strict = options.strict_video;
        let fast_cartridge_rom = options
            .video_hacks
            .is_some_and(|bits| bits.used(HackId::X32FastCartridgeRom));
        // Adapter-only bits, two of them retired, stay out of the MD VDP profile.
        // The 68000 multiplier belongs to the native cartridge machine.
        let mut options = options;
        options.main_clock = crate::MainClock::Stock;
        options.video_hacks = options.video_hacks.map(|bits| {
            bits.with(crate::HackId::X32PreEnableComm, false)
                .with(crate::HackId::X32ResetEnable, false)
                .with(HackId::X32FastCartridgeRom, false)
        });
        let (mut board, _) = MdMachine::build(board, image, tmss_rom, &[], options)?;
        let (at, phase) = board.adapter_raster();
        video.sync(at, phase);
        let slot = if matches!(boot, SerialBoot::ProFirmware(..)) {
            map::CartridgeSlot::Pro
        } else {
            map::CartridgeSlot::Inserted
        };
        let mut pair = pair::Sh2Pair::new(SCI_LINK, slot);
        pair.cooperative = PEER;
        let play_schedule = CartridgeSchedule::for_play::<SCI_LINK, GRID, PEER>(&boot, strict);
        let (map, overlay, boot_profile) = match boot {
            SerialBoot::Diagnostic(fixture) => {
                let map = map::Map::enabled(&fixture.overlay);
                board.seed_writer(&fixture.overlay, &fixture.writer);
                pair.install(
                    fixture.boot,
                    fixture.vectors.each_ref().map(AsRef::as_ref),
                    fixture.payload.each_ref().map(AsRef::as_ref),
                );
                (map, fixture.overlay, 1)
            }
            SerialBoot::Empty => (map::Map::POWER, Box::<[u8]>::default(), 0),
            SerialBoot::ProFirmware(firmware, pro) => {
                let (mut map, overlay) = XIsland::install_firmware(&mut pair, firmware);
                board.mount_pro(*pro);
                map.released = false;
                (map, overlay as Box<[u8]>, 2)
            }
            SerialBoot::Firmware(firmware) => {
                let (mut map, overlay) = XIsland::install_firmware(&mut pair, firmware);
                map.released = false;
                (map, overlay as Box<[u8]>, 2)
            }
        };
        let fast_cartridge_rom = play_schedule == CartridgeSchedule::Cooperative
            && fast_cartridge_rom
            && slot != map::CartridgeSlot::Pro;
        pair.fast_cartridge_rom = fast_cartridge_rom;
        let file = file::Configuration::new::<SCI_LINK, GRID, PEER>(
            pair.boot_media(),
            &overlay,
            boot_profile,
            corrected_wdt,
            strict,
        );
        let machine = S32xMachine::<SCI_LINK, GRID, PEER> {
            config: S32xConfig {
                file: alloc::sync::Arc::new(file),
                initial_raster: video.irq_raster(),
                initial_phase: video.raster_phase(),
                play_schedule,
                main_service: cooperative::MainService::CARTRIDGE,
                fast_cartridge_rom,
                corrected_wdt,
                strict,
                md: board.config().clone(),
                boot_len: pair.boot_len(),
                pro: board.pro().map(|p| p.config.clone()),
            },
            md: board,
            slot: S32xUnit {
                island: XIsland::new(pair, video, &map),
                link: XLink::new(map),
                harness: Harness {
                    fixture_endpoints: false,
                    overlay,
                    port: Endpoint::new(),
                    transfers: driver::Transfers::new(),
                },
            },
            expansion: md::NoExpansion,
        };
        let identity = machine.config.fingerprint();
        let behaviour_epoch = if machine.config.pro.is_some()
            || machine.config.play_schedule == CartridgeSchedule::Cooperative
        {
            machine.config.cooperative_epoch()
        } else if PEER {
            54
        } else if GRID {
            53
        } else {
            52
        };
        Synced::new(
            machine,
            instance,
            &MachineIdentity {
                fingerprint: identity,
                behaviour_epoch,
                tables: tables[0].fingerprint(),
                continuations: &crate::cpu_identity::continuation_identity(),
                host_event_capacity: md::HOST_CAPACITY,
            },
        )
        .map(Self::new)
        .map_err(MdLoadError::State)
    }
}

/// A continuation stays in its own island while the request is held by
/// the driver. The next local entry consumes its receipt by retry token.
#[derive(Clone, Copy)]
struct Endpoint<const N: usize> {
    queued: [Option<CycleReq>; N],
    // Fixture requests are encoded with edge zero until the first receipt.
    follow_up: [Option<CycleReq>; N],
    blocked: [Option<u32>; N],
    result: [Option<u32>; N],
    latch: u32,
}

impl<const N: usize> Pod for Endpoint<N> {
    const WIRE_LEN: usize =
        4 + 2 * <[Option<CycleReq>; N]>::WIRE_LEN + 2 * <[Option<u32>; N]>::WIRE_LEN;

    fn put<W: Put>(&self, w: &mut W) {
        self.queued.put(w);
        self.follow_up.put(w);
        self.blocked.put(w);
        self.result.put(w);
        self.latch.put(w);
    }

    fn get<R: top_state::Get>(&mut self, r: &mut R) -> Result<(), StateError> {
        self.queued.get(r)?;
        self.follow_up.get(r)?;
        self.blocked.get(r)?;
        self.result.get(r)?;
        self.latch.get(r)
    }

    fn describe<W: Put>(w: &mut W) {
        <[Option<CycleReq>; N]>::describe(w);
        <[Option<CycleReq>; N]>::describe(w);
        <[Option<u32>; N]>::describe(w);
        <[Option<u32>; N]>::describe(w);
        u32::describe(w);
    }
}

impl<const N: usize> Endpoint<N> {
    const fn new() -> Self {
        Self {
            queued: [None; N],
            follow_up: [None; N],
            blocked: [None; N],
            result: [None; N],
            latch: 0,
        }
    }

    fn frontiers(&self) -> [u64; N] {
        self.queued
            .map(|req| req.map_or(u64::MAX, |req| req.request.edge))
    }

    fn run(
        &mut self,
        limits: [u64; N],
        reverse: bool,
        port: &mut impl MdExt,
        mut on_post: impl FnMut(),
    ) {
        while let Some((i, req)) = self
            .queued
            .iter()
            .copied()
            .enumerate()
            .filter_map(|(i, req)| req.map(|req| (i, req)))
            .filter(|(i, req)| req.request.edge < limits[*i])
            .min_by_key(|(_, req)| (req.request.edge, rank(req.master, reverse)))
        {
            assert_eq!(port.post_crossing(req), Some(Access::Posted));
            self.queued[i] = None;
            self.blocked[i] = Some(req.seq);
            on_post();
        }
    }

    fn resume(&mut self, offset: usize, receipt: driver::Receipt) {
        let index = usize::from(receipt.req.master) - offset;
        assert_eq!(self.blocked[index], Some(receipt.req.seq));
        self.blocked[index] = None;
        self.result[index] = Some(receipt.cycle.data);
        if let Some(mut req) = self.follow_up[index].take() {
            req.request.edge = receipt.cycle.end;
            self.queued[index] = Some(req);
        }
    }

    fn validate(&self, offset: usize, transfers: &driver::Transfers) -> Result<(), StateError> {
        for (i, (queued, blocked)) in self.queued.iter().zip(self.blocked).enumerate() {
            let tx = &transfers.records[offset + i];
            if blocked != (tx.phase() != RecordPhase::Idle).then(|| tx.req().seq)
                || queued.is_some_and(|req| {
                    blocked.is_some()
                        || usize::from(req.master) != offset + i
                        || decode::route(&req).is_none()
                        || !decode::start_fits(req.request.edge)
                })
                || self.follow_up[i].is_some_and(|req| {
                    let active = blocked.or_else(|| queued.map(|req| req.seq));
                    active.is_none()
                        || active == Some(req.seq)
                        || usize::from(req.master) != offset + i
                        || req.request.edge != 0
                        || decode::route(&req).is_none()
                })
            {
                return Err(StateError::InvalidScalar);
            }
        }
        Ok(())
    }
}

const fn rank(master: u8, reverse: bool) -> u8 {
    if reverse { u8::MAX - master } else { master }
}

/// The waiting beat starts on the first CPU clock edge at or after release.
/// ADR-0002 §4.1 (2026-12-03 clarification) counts the eight clocks from that
/// edge. U-0332 tracks the undocumented 32X cartridge hand-over timing.
pub(crate) fn cart_ready_edge(select: u64, period: u64) -> u64 {
    select.div_ceil(period).saturating_mul(period)
}

#[cfg(test)]
#[path = "../../tests/support/x32_serial.rs"]
mod tests;
