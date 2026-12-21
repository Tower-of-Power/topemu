// SPDX-License-Identifier: MPL-2.0
//! Game Boy Advance system firmware and low-power control (S-GBA-SYS).
//!
//! ## Used in
//!
//! | Console | GBA execution | Other boot or board behavior |
//! |---------|---------------|------------------------------|
//! | AGB (original) | ARM7TDMI, 16,777,216 Hz, 16 KiB BIOS, EXT link port | DMG/CGB cartridge switch and dual-voltage slot |
//! | AGS (SP) | Same GBA firmware ABI and link protocol | DMG/CGB switch retained, front-lit AGS-001 or backlit AGS-101 panel |
//! | OXY (Micro) | GBA ABI, Micro link connector with adapter for GBA cables | No DMG/CGB slot switch, 256 KiB WRAM fails at the faster WRAM setting |
//! | GBP (DOL-017 Game Boy Player) | GBA execution and native link port | DMG/CGB compatible slot, `GameCube` startup disc and host handle presentation/control |
//!
//! ## Overview
//!
//! Power-on firmware, user-selected external firmware, the project-authored
//! open image and direct boot share one hardware bus. Direct boot initializes
//! a cartridge-entry snapshot and still needs an image for exceptions. See the
//! [open BIOS specification](https://github.com/Tower-of-Power/topemu/tree/main/firmware/gba-openbios)
//! for register contracts, IRQ dispatch, execution vectors and multiboot.
//!
//! ## Register map
//!
//! | Address | Size | Access | Fields |
//! |---------|------|--------|--------|
//! | 00000000–00003FFF | 16 KiB | R | BIOS window, with access latch |
//! | 04000200 | 16 | RW | IE, enabled interrupt sources |
//! | 04000202 | 16 | R/W1C | IF, pending interrupt sources |
//! | 04000204 | 16 | RW | WAITCNT, bit 15 read-only cartridge type |
//! | 04000208 | 16 | RW | IME bit 0 gates IRQ delivery |
//! | 04000300 | 8 | RW | POSTFLG bit 0, power-on clear, BIOS can set |
//! | 04000301 | 8 | W | HALTCNT, bit 7 selects STOP versus HALT |
//! | 04000410 | 8 | W | Stock boot writes FF, purpose unresolved |
//! | 04000800 | 32 | RW | Internal memory control; repeats every 64 KiB in I/O |
//!
//! ## Behavior and quirks
//!
//! 1. **Stock power-on** (single-source, GBATEK \[1]). CPU enters SVC in ARM
//!    state at vector 0 with IRQ/FIQ masked. POSTFLG is zero. Firmware checks
//!    the slot type early, tests for cable boot and Start+Select, displays
//!    its intro and validates the cartridge header on the cartridge path.
//!    A valid GBA cartridge starts at 08000000 in ARM/System mode. No valid
//!    cartridge leaves firmware available for a cable upload. Header
//!    validation and intro presentation belong to the stock image; the open
//!    image uses original presentation and the independent entry contract
//!    in its README. Re-executing the stock reset vector with POSTFLG set can
//!    take the debug path, so a branch to zero and power cycling differ.
//! 2. **Direct entry** (system stacks consensus, transient phase single-source,
//!    NanoBoyAdvance \[2]\[3]). Start at ARM instruction 08000000 with
//!    `SP_sys/user=03007F00`, `SP_irq=03007FA0` and `SP_svc=03007FE0`. Set POSTFLG=1
//!    as at stock handoff, and keep WAITCNT=0 (4/2 WS0 waits, no prefetch),
//!    IRQ sources and DMA/timers disabled, DISPSTAT IRQ enables clear and
//!    SOUNDBIAS=0200. Use the normal reset display/event phase until an
//!    observed stock handoff snapshot is available. mGBA's direct boot
//!    sets VCOUNT=7E and schedules a video event 117 cycles later.
//!    NanoBoyAdvance keeps reset phase and also leaves POSTFLG at reset;
//!    adopt its event phase and seed POSTFLG as an open-image choice.
//!    Disable BG/OBJ and force blank for the open handoff. Remaining CPU
//!    scratch values and video phase are U-2670. For a preloaded multiboot
//!    image use the agreed EWRAM entry and initialize its header metadata;
//!    do not infer a live transfer from a loaded buffer.
//! 3. **BIOS data latch** (single-source, NanoBoyAdvance \[1]\[4]).
//!    A read in 00000000–00003FFF can see the image while executing in
//!    that window. Outside it, read the latched BIOS word with normal
//!    address lane selection. This is separate from unmapped reads at
//!    00004000–01FFFFFF, where the general bus rules include Thumb
//!    pipeline fragments. GBATEK describes the protected BIOS fallback
//!    as the most recent BIOS fetch; NanoBoyAdvance refreshes a full
//!    aligned word on permitted BIOS reads. Use that full-word baseline
//!    and track the exact Thumb fetch and latch phase under U-2670.
//!    Persist the latch across state save and restore.
//!
//! 4. **Power control** (HALT consensus \[1]\[2], STOP single-source GBATEK
//!    \[1]). A BIOS-context byte write to HALTCNT selects the power state;
//!    writes from game code are gated in the NanoBoyAdvance model \[5].
//!    HALT stops CPU execution while video, audio, DMA, timers and SIO
//!    continue. Any enabled pending source (IE & IF) wakes the CPU even
//!    with IME=0 or CPSR.I set. IRQ delivery separately requires IME=1 and
//!    CPSR.I=0. STOP freezes video, audio, DMA, timers and the shift clock
//!    with their remaining event times preserved. Enabled keypad, Game Pak
//!    and General-purpose SIO events can wake STOP through the asynchronous
//!    path. Treat wake as a separate signal from IF latching. NBA leaves
//!    STOP unimplemented. Use the documented STOP clock domains and track
//!    the precise IF and wake sequence under U-2671.
//! 5. **Compatibility switch** (single-source, GBATEK \[1]). An inserted
//!    DMG/CGB shell actuates the cartridge switch, selects the legacy slot
//!    voltage and presents WAITCNT.15=1 on AGB/AGS. Stock firmware prepares
//!    the CGB display mode using DISPCNT bit 3 and triggers the legacy
//!    handoff through HALTCNT. Model the slot switch as console/media
//!    input. A native GBA session has WAITCNT.15=0. GBP has a legacy-capable
//!    slot and its own external control path. Do not select CGB mode by
//!    examining the contents of a GBA ROM. OXY exposes only the GBA slot.
//! 6. **Board differences** (single-source, GBATEK \[1]). Internal memory
//!    control resets to 0D000020 on handhelds. Bit 5 enables EWRAM and
//!    bits 24–27 select its wait-state count as 15 minus the field.
//!    D yields 2 waits, E yields 1, F locks up. OXY also locks up with E.
//!    Legacy entry timing and GBP-specific handshakes remain U-2672.
//!
//! ## Known unknowns
//!
//! - U-2670 — stock post-intro scratch registers, initial register latches, and raster phase.
//! - U-2671 — STOP entry, wake-to-IF ordering and wake latency.
//! - U-2672 — legacy-mode transition and GBP board handoff differences.
//! - U-2673 through U-2676 — SWI edge effects, sound-driver internals, and multiboot deadlines, in the open BIOS specification.
//!
//! ## References
//!
//! 1. Martin Korth, [GBATEK](https://problemkaputt.de/gbatek.htm),
//!    pinned local `gbatek.htm:3389-3624,3710-3859,6718-6758,6791-6835`; GBA system,
//!    cartridge and backwards compatibility. GBP board identity and media
//!    compatibility also in [Nintendo's Game Boy Player manual](https://csassets.nintendo.com/noaext/image/private/t_KA_PDF/gbplayer_trilingual?_a=DATC1RAAZAA0#page=2).
//! 2. NanoBoyAdvance 55b5cf0ae3d9, `src/nba/src/core.cc:75-116` and
//!    `src/nba/src/hw/irq/irq.hh:37-40`; HALT and direct-entry model.
//! 3. mGBA c63a312f61a6, `src/gba/gba.c:308-324`; direct-entry phase divergence.
//! 4. NanoBoyAdvance 55b5cf0ae3d9, `src/nba/src/bus/bus.cc:284-296`;
//!    BIOS latch, and `src/nba/src/bus/serialization.cc:11,53` for state.
//! 5. NanoBoyAdvance 55b5cf0ae3d9, `src/nba/src/bus/io.cc:546-560`;
//!    POSTFLG/HALTCNT write gating.
