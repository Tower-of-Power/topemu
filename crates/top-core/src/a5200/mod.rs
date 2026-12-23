// SPDX-License-Identifier: MPL-2.0
//! Atari 5200 `SuperSystem` board, controllers and power-on.
//!
//! ## Used in
//!
//! Retail NTSC Atari 5200. Atari distinguishes the original four-port PCB
//! CA018087, the universal four-port PCB CA020108 and the universal two-port
//! PCB CA021374 (official \[1\]). The two universal boards add provision for
//! the CX55. The two-port board drops jacks 3 and 4 and their associated
//! components. \[1\]
//!
//! ## Overview
//!
//! SALLY (6502C) and ANTIC share the address and data buses with 16 KiB
//! DRAM, cartridge ROM and the 2 KiB BIOS. ANTIC supplies display DMA, RDY,
//! HALT and NMI. POKEY supplies maskable IRQ, audio, keypad scan and pot
//! conversion. GTIA converts ANTIC's display data into video, reads the
//! bottom triggers and drives the controller selector and pot supply. The
//! base console has no PIA or cartridge control aperture at `$D5xx`. ANTIC
//! RNMI is unconnected and the POKEY serial lines reach the expansion
//! connector. (Official where specified by \[1\], consensus \[2\]\[3\]\[4\].)
//!
//! Stock video is NTSC. Divide the 14.31818 MHz master by eight for
//! the CPU/POKEY clock (about 1.78977 MHz) and by four for the GTIA color
//! clock. A scanline lasts 912 master ticks.
//! There are 262 scanlines. POKEY audio and GTIA's console speaker control
//! feed the television audio path. (Consensus \[2\]\[3\]\[4\]\[5\].)
//!
//! ## Physical units
//!
//! | Unit | Code | Joined through | Kernel |
//! | --- | --- | --- | --- |
//! | Main board: buses, clocks, reset, state | `board`, `run`, `state`, `video`, `gtia` | assembly | yes |
//! | Board variants, DRAM at power-on, decode | `top_a5200::board` | `Config`, `Select` | no |
//! | SALLY, ANTIC, GTIA, POKEY | `top-6502`, `top-antic`, `top-gtia`, `top-pokey` | chip pins | no |
//! | Boot BIOS, stock or open | image lent at power-on, `top_a5200::open_bios` | ROM socket | no |
//! | Cartridge | `top_cart::a5200` | cartridge slot, `Scheme` | no |
//! | CX52, CX53, Wico, Masterplay, with keypad | `top_a5200::controller` | jacks 1–4, `Device` | no |
//! | Pot drive, handed to POKEY by `controller` | `top_a5200::controller` | POKEY pot pins | no |
//! | Television audio path | `top_audio::a5200` | POKEY DAC, CONSOL bit 3 | no |
//! | Expansion connector, CX55 | not modelled | | |
//!
//! `output`, `debug` and `mutation` are host-side. `controller`, `gtia` and
//! `output` do not touch the scheduler. No module imports another console
//! family, and the family has no combined or linked composition.
//!
//! ## Register / port map
//!
//! Board aperture and chip-register masks (consensus \[2\]\[3\]\[4\]).
//! See quirks 1–2 for the differences between the documented apertures
//! and the effective maps of the emulators.
//!
//! ```text
//! Address     Original 4-port      Universal 4-port     Universal 2-port
//! 0000–3FFF   DRAM R/W             DRAM R/W             DRAM R/W
//! 4000–BFFF   cartridge select     cartridge select     cartridge select
//! C000–CFFF   GTIA A4:0            GTIA A4:0            GTIA A4:0
//! D000–D3FF   undriven             undriven             undriven
//! D400–D4FF   ANTIC A3:0           ANTIC A3:0           ANTIC A3:0
//! D500–E7FF   undriven             undriven             undriven
//! E800–EFFF   POKEY A3:0           POKEY A3:0           POKEY A3:0
//! F000–F7FF   BIOS select, unused by stock firmware (see quirk 2)
//! F800–FFFF   2 KiB BIOS           2 KiB BIOS           2 KiB BIOS
//! ```
//!
//! ```text
//! Canonical    R / W  Board signal
//! C010–C013    R      TRIG0..3, bit 0 low while the bottom trigger is down
//! C014         R      GTIA PAL status, also read by the revised monitor
//! C01F         W      CONSOL[1:0] keypad/top-trigger mux, [2] POT/clear,
//!                     [3] speaker control
//! E800–E807    R      POT0..7, X then Y per port, from port 1 through 4
//! E808         R      ALLPOT, one bit per conversion still below threshold
//! E809         R      KBCODE, key position in bits 1..4
//! E80B         W      POTGO, start pot conversion
//! E80E         R      IRQST, BREAK in bit 7, active low
//! E80F         W      SKCTL, bit 0 keyboard debounce, bit 2 fast pot scan
//! ```
//!
//! Board signal meanings follow \[1\]\[2\]\[5\] (official / consensus).
//! The ANTIC, GTIA and POKEY specs give register-level side effects.
//!
//! ## Behaviour and quirks
//!
//! 1. **Decode and bus hold.** The Altirra Hardware Reference Manual documents
//!    the full GTIA and POKEY apertures above, as Atari800 and MAME implement them.
//!    Altirra 4.40's simulator selects only `$C000–$C3FF` and
//!    `$E800–$EBFF`. Use the documented apertures for the board and preserve
//!    the smaller aliases as an explicit reference divergence. Undriven
//!    reads return the retained bus byte under the Altirra baseline. A
//!    driven CPU read or write, including a real dummy access, updates the
//!    byte. Debugger peeks leave it alone. Respect the cartridge's own output
//!    enables inside its aperture. Atari800 backs holes with zero-filled
//!    storage and MAME leaves them unmapped. Decay, initial bus charge and
//!    ANTIC ownership effects on undriven CPU reads remain open. (Consensus
//!    for full apertures, single-source Altirra for bus hold
//!    \[2\]\[3\]\[4\]\[6\], U-1945.)
//! 2. **Selected lower BIOS window.** Stock code and vectors live at
//!    `$F800–$FFFF`, with the font at `$F800–$FBFF`. The Altirra Hardware Reference Manual
//!    describes `$F000–$F7FF` as selected and unused. Altirra mirrors the
//!    loaded 2 KiB into it. MAME supplies `$FF` there and Atari800 leaves
//!    zero-filled storage. Use the Altirra mirror as the current
//!    choice on all boards. CPU writes leave BIOS contents unchanged.
//!    (Single-source Altirra \[2\]\[3\]\[4\]\[6\], U-1945.)
//! 3. **Power and CX55.** The cartridge bridges contacts 18 and 36 for the
//!    interlock. Opening it drops cartridge power and holds the console
//!    from running. Opening and re-closing it is a power/reset event for the
//!    board contract. Altirra supplies a synthetic cartridge in its empty
//!    slot for UI use. The original and universal four-port consoles use
//!    the automatic RF/power switchbox with power fed through the RF cable.
//!    The two-port console uses a manual RF switchbox and a separate power
//!    jack on the console. That change is independent of BIOS revision.
//!    CX55 carries its own VCS hardware. The universal interface supplies
//!    clock on pin 14 and accepts video and audio on 24 and 30. The
//!    original four-port board needs the official retrofit for CX55.
//!    Product launch of VCS software selects the 2600 system (M-A26).
//!    (Official / period bench account \[1\]\[5\]\[7\], single-source
//!    Altirra for the synthetic cartridge \[6\], U-1946 for transients.)
//! 4. **Board and BIOS are independent selections.** Both stock images are
//!    exactly 2,048 bytes. These associations identify known shipping
//!    pairs, with MAME independently naming both firmware revisions.
//!
//!    | BIOS | SHA-1 | Known board pairing |
//!    |---|---|---|
//!    | C019156 | `6ad7a1e8c9fad486fbec9498cb48bf5bc3adc530` | Four-port, also reported on early two-port boards |
//!    | C019156A | `1d2a3f00109d75d2d79fecb565775eb95b7d04d5` | Later two-port boards |
//!
//!    MAME exposes both BIOS images on its two-port model. Stock four-port
//!    firmware works with two-port controller wiring for software using
//!    jacks 1 and 2. Preserve the chosen BIOS and wiring independently.
//!    The revised monitor adds a region check and relocates startup code.
//!    K-Razy Shoot-Out, Mountain King and Pitfall! are reported to fail with
//!    C019156A. (Consensus on BIOS identities and normal pairings
//!    \[2\]\[4\]; single-source on early two-port shipments \[8\].)
//! 5. **How the monitor sees the cartridge.** On CPU reset, fetch the
//!    little-endian vector at `$FFFC/$FFFD` from the chosen BIOS. The BIOS
//!    sets IRQ-disable, clears decimal and initializes the stack to
//!    `$01FF`. Its early read of `$BFFD` skips the logo and normal monitor
//!    initialization when the byte is `$FF`. For the ordinary logo, read
//!    20 ANTIC mode 7 screen codes at `$BFE8–$BFFB` and two copyright year
//!    digits at `$BFFC–$BFFD`. The revised monitor also checks GTIA PAL
//!    status against the cartridge's region indication at `$BFE7` (the period
//!    update gives `$02` for PAL compatibility and `$00` otherwise). The
//!    eventual entry vector is little-endian at `$BFFE/$BFFF`. These are
//!    cartridge bus reads, so mapper side effects apply even at boot.
//!    Run the selected BIOS through CPU reset on cold start. Its regular
//!    zeroing of page zero and initialization of devices and RAM vectors
//!    occur as firmware executes. (Published hardware/BIOS analysis
//!    \[5\], corroborated for the boot trailer by \[9\].)
//! 6. **Multiplexing.** On four-port boards, CONSOL values 0–3 in bits
//!    1:0 select jacks 1–4 in order. Only the keypad and upper trigger are
//!    selected. The bottom trigger pair in each controller shares one
//!    active-low GTIA input and GTIA's trigger latch behaves normally.
//!    Each controller's axes remain individually wired. On the two-port
//!    board only jacks 1 and 2 can provide controller input. POT4–7 have
//!    no controller attached and TRIG2–3 are idle in the current model.
//!    Use bit 0 clear for jack 1 and set for jack 2, ignoring bit 1. The
//!    period board update calls bit 1 unused, and Atari's v1.1 diagnostic
//!    procedure allows duplicate keypad readings in other port columns.
//!    MAME forces pot callbacks 4–7 to zero on two-port, while Altirra
//!    supports one four-jack input map
//!    with unattached axes modeled as noncharging. (Official
//!    \[1\], consensus \[2\]\[5\], reference divergence
//!    \[4\]\[10\], U-1947.)
//! 7. **Key matrix.** KBCODE bits 4:1 are the values below (hex).
//!    K0 and K5 do not decode a row or column, so the 0 key is seen at
//!    scan codes `$04/$05/$24/$25`. Disable SKCTL debounce for initial
//!    detection. A held key then repeats at 32-scanline intervals. If
//!    debounce is enabled within one scanline of detection, release can
//!    be detected before another press. The upper trigger drives POKEY
//!    KR2 in the modifier/BREAK slots, reflected in KBCODE bits 7:6 and
//!    in active-low BREAK IRQST bit 7 when serviced by the keyboard scan.
//!    Start, Pause and Reset are matrix keys. (Consensus \[2\]\[5\]\[10\].)
//!
//!    ```text
//!    Key       1  2  3  Start | 4  5  6  Pause | 7  8  9  Reset | *  0  #
//!    Bits 4:1  F  E  D    C   | B  A  9    8   | 7  6  5    4   | 3  2  1
//!    ```
//!
//! 8. **Analog stick.** CX52 has two non-centering potentiometers. X is
//!    even `POTn`, lower toward left. Y is odd `POTn`, lower toward up. The
//!    documented minimum usable sweep is 160 slow-mode counts. A practical
//!    reference input maps full deflection to 1–227 and center to 114,
//!    reserving the timeout endpoint. CONSOL bit 2 high feeds the pots.
//!    With supply off or the controller disconnected, the input cannot
//!    charge to threshold in the current model. A full POKEY conversion
//!    reports timeout 228 (`$E4`) in slow mode and 229 in fast mode \[11\]. POKEY must
//!    advance each capacitor to the emulated tick of a changed axis or
//!    supply, retain the accumulated charge, then use the new slope. The
//!    crossing latches the counter and clears the corresponding ALLPOT bit.
//!    Ordinary motion after latching takes effect on a later scan. Use
//!    accurate pot timing with Altirra's optional immediate-latch update
//!    disabled. (Official / consensus for wiring \[1\]\[2\]\[5\],
//!    single-source Altirra for the transfer approximation \[10\]\[11\],
//!    U-1948.)
//! 9. **CX53 Trak-Ball.** Two optical quadrature encoders resolve direction.
//!    The circuit derives fixed-width pulses at a rate proportional to
//!    motion and integrates current into or out of each POT ramp. Right
//!    and down reduce the slope, left and up increase it. CONSOL bit 2
//!    low blanks motion pulses and yields the stationary reference for
//!    calibration/detection. The analog ramp remains present. Approximate
//!    each axis as relative motion mapped to a POT target around 114,
//!    clamped to 38–189 slow-mode counts with 114 during calibration.
//!    Feed that target into the same scan-time model as a stick. Altirra
//!    additionally coalesces very small host motion and applies transient
//!    input jitter for specific games. Those input accommodations are
//!    outside the stock board contract. (Official on circuitry \[1\],
//!    single-source Altirra on target values \[10\], U-1949.)
//! 10. **Period adapters.** Wico Command Control substitutes an analog stick
//!     and firing controls. The Y harness keeps the stock controller's
//!     keypad connected, or the Wico keypad supplies it. Masterplay
//!     translates an Atari-style digital joystick to the 5200's axis/fire
//!     inputs, keeps the 5200 keypad available and provides an auxiliary
//!     fire button and selectable remote Start. At the board boundary,
//!     present the same POT, trigger and keypad signals, with three axis
//!     positions for digital input. Calibrated adapter endpoints remain
//!     unknown. Each adapter is a jack profile of its own in the machine
//!     identity. The Masterplay profile accepts only the guest positions 0,
//!     128 and 255, and its auxiliary button and Start switch are host
//!     mappings onto the fire and Start levels. The two-controller holder
//!     used with dual-stick titles is two CX52s in jacks 1 and 2 and adds no
//!     board signal. (Manufacturer Wico manual / period Masterplay review
//!     \[12\]\[13\], U-1950.)
//! 11. **Cold start.** Power-on asserts reset. Begin in the CPU/ANTIC/GTIA/
//!     POKEY reset state defined by their respective chip contracts. In
//!     particular, execute the SALLY reset vector fetch with IRQ masked,
//!     begin with ANTIC DMA and NMIs disabled and start with no software
//!     IRQs enabled at POKEY. These are boot conditions, while the
//!     monitor's subsequent initialization writes are observable traffic.
//!     Use port 1 selected and POT supply initially off as in Altirra's
//!     cold-reset callback. RAM, undefined chip state and initial open-bus
//!     charge are distinct from the fixed reset controls. Start DRAM in
//!     Altirra's 5200 stripes, four bytes of ones then four of zeros, and
//!     take other undefined values from an explicit power-on seed. The
//!     monitor clears only page zero and `$3000-$3CFF`. A controller Reset
//!     press merely changes the keypad state. (Official on reset wiring \[1\],
//!     single-source Altirra on cold defaults \[6\]\[10\]\[11\],
//!     U-1951.)
//!
//! ## Known unknowns
//!
//! - U-1945 — high GTIA/POKEY mirrors, the lower BIOS select and open-bus behaviour.
//! - U-1946 — interlock and reset sequencing on the physical boards.
//! - U-1947 — absent-port voltages and mux overlap on two-port wiring.
//! - U-1948 — stick transfer curve and pot conversion under mid-scan changes.
//! - U-1949 — CX53 gain, integration and timing under changing motion.
//! - U-1950 — period adapter transfer functions and timing.
//! - U-1951 — physical power-on distributions and reset state across boards.
//! - U-1959 — nominal NTSC vertical sync edges (provisional lines 251–253).
//!
//! ## References
//!
//! 1. Atari, *CX5200 Field Service Manual*, FD100127, June 1983 ECN #0036,
//!    pp. 1-1–1-8, §§2, 3A (p. 3A-8), 6, 7 (especially p. 7-5).
//!    <https://www.atarimania.com/documents/Atari_5200_Field_Service_Manual.pdf>
//! 2. Avery Lee, *Altirra Hardware Reference Manual*, 2026-01-02 edition,
//!    §§2.2–2.3, POKEY paddle scanning, §§13.2–13.4, Appendix F.2.
//!    PDF SHA-256 `1909927618a7f4a6771d2dc7ef1785ba9b13453edba57122165f57c1504d1c89`.
//!    <https://www.virtualdub.org/altirra.html>
//! 3. Atari800 at `c85992c782f0ba04133e437e7d676b9f409c9936`,
//!    `src/memory.c:197-246`. <https://github.com/atari800/atari800/tree/c85992c782f0ba04133e437e7d676b9f409c9936>
//! 4. MAME at `83e7f7b5b91124bb5ce351468b944e8415277726`,
//!    `src/mame/atari/atari400.cpp:684-693,896-984,2043-2048,2310-2379,2479-2490`.
//!    <https://github.com/mamedev/mame/tree/83e7f7b5b91124bb5ce351468b944e8415277726>
//! 5. Claus Buchholz, *Transporting Atari Computer Programs to the Atari
//!    5200*, A.N.A.L.O.G. #15, January 1984, and #16, February 1984,
//!    *5200 Article Update*.
//!    <https://atarimuseum.ctrl-alt-rees.com/videogames/consoles/5200/conv_to_5200.html>
//! 6. Altirra 4.40 source release, `src/Altirra/source/`
//!    `constants.cpp:65-73`, `simulator.cpp:2174-2235,2346-2376,3170-3176,3225-3230,4720-4725,5128-5141,5179-5201,5350-5378,5975-5998`,
//!    `memorymanager.cpp:575-579`, `cpu.cpp:217-252`, `antic.cpp:81-170`,
//!    and `src/Altirra/h/cpumachine.inl:34-39`.
//!    <https://www.virtualdub.org/altirra.html>
//! 7. Atari service retrofit CA023019, documented with the relevant board
//!    revisions in *VCS Cartridge Adaptor Modification*.
//!    <https://consolemods.org/wiki/Atari_5200:VCS_Cartridge_Adaptor_Modification>
//! 8. Scott Stilphen, *Atari 5200 Super System*, BIOS/model notes.
//!    <https://www.ataricompendium.com/game_library/easter_eggs/5200/52supersystem.html>
//! 9. *1Retro Docs*, Atari 5200 media specification, *Keys*, and Altirra
//!    4.40 replacement monitor, `src/Kernel/source/SuperKernel/main.xasm:232-254,280-322`.
//!    <https://docs.1retro.com/specifications/media/atari-5200/>
//! 10. Altirra 4.40, `src/Altirra/source/` `gtia.cpp:777-809,1230-1247,3060-3074,3197-3209`,
//!     `inputcontroller.cpp:956-1001,1160-1220,1232-1305`,
//!     `inputmanager.cpp:143-174`, and `portmanager.cpp:195-225`.
//! 11. Altirra 4.40, `src/ATAudio/source/pokey.cpp:175-218,1248-1296,3838-4012`
//!     and `src/h/at/ataudio/pokey.h:484`.
//! 12. Wico, *Command Control Joystick Operating Instructions*, 1983,
//!     p. 6, Atari 5200 Analog Joystick.
//!     <https://www.colecovisionadam.com/Coleco/adam/Pics/Controllers/Wico/Wico-Command-Control-Joystick-Manual-1983.pdf#page=6>
//! 13. *Computer Entertainer*, Vol. 2 No. 11, p. 6,
//!     *Masterplay 5200 Interface*, and *Digital Press Atari 5200 FAQ*, §6.2.
//!     <https://upload.wikimedia.org/wikipedia/commons/b/be/Computer_Entertainer_2-11.pdf#page=6>
//!     <https://www.digitpress.com/faq/a5200.htm>

/// Atari 5200 standalone machine tag (ADR-0036 §7).
pub const MACHINE_TAG: [u8; 4] = *b"A520";
/// Behaviour identity epoch.
pub const BEHAVIOUR_EPOCH: u16 = 3;
/// Revision of same-slot ordering.
pub const TIE_REVISION: u16 = 1;
/// Positional snapshot schema revision.
pub const POSITIONAL_REVISION: u16 = 3;
/// The local NTSC clock grid reuses the MD time domain.
pub const DOMAIN: top_time::DomainId = top_time::DomainId::Md;
pub const TICKS_PER_SECOND: u64 = 161_079_525;
pub const LINE_TICKS: u64 = 114 * SLOT_TICKS;
pub const FIELD_TICKS: u64 = 262 * LINE_TICKS;
pub const FIELD_MAX: u64 = FIELD_TICKS + LINE_TICKS;
pub const FIRST_FIELD_CUT: u64 = 248 * LINE_TICKS;

mod board;
mod mutation;
pub use mutation::{DebugRegister, MutationError};
mod controller;
mod debug;
mod ext;
mod gtia;
mod output;
mod run;
mod state;
mod video;

/// The chips' inspection types, which the session reads through this crate.
pub mod chips {
    pub use top_audio::a5200::Mixer;
    pub use top_gtia::{Inspection as GtiaInspection, Layer, Signals, size_factor};
    pub use top_pokey::{
        Distortion, DividerClock, Inspection as PokeyInspection, channel, mix_dac,
    };
}

pub use board::{Config, Error, FirmwareRole, Input, Machine, Model};
pub use controller::Device;
pub use ext::{A5200DebugExt, A5200Ext, A5200RunExt, A5200StateExt};
pub use output::A5200ArmedOutput;
pub use run::A5200Field;
pub use state::A5200FileTools;
pub use top_a5200::controller::Controller;
pub use top_a5200::open_bios::{OPEN_BIOS, OPEN_BIOS_SHA1};
pub use top_a5200::{COLOUR_TICKS, SLOT_TICKS};
pub use top_bus::a5200 as debug_bus;

/// Static NTSC Atari 5200 composition.
pub struct A5200;

mod owner {
    /// Proves that a caller belongs to the Atari 5200 assembly.
    pub struct Key(());
    pub(super) const KEY: Key = Key(());
}

impl crate::MachineOwner for A5200 {
    type Key = owner::Key;
}

/// The extension traits of `System<A5200>`, for a glob import.
pub mod prelude {
    pub use super::{A5200DebugExt, A5200Ext, A5200RunExt, A5200StateExt};
}

#[cfg(test)]
mod tests;
