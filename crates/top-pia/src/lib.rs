// SPDX-License-Identifier: MPL-2.0
//! # MOS 6520 / Rockwell R6520 Peripheral Interface Adapter (PIA)
//!
//! ## Overview
//!
//! The PIA connects an 8-bit processor bus to two independent 8-bit peripheral
//! ports. Each port has a direction bit for each data pin, a C1 control input,
//! a programmable C2 pin and its own active-low interrupt output. The host
//! supplies Φ2 for bus transfers and timed strobes. Official \[1].
//!
//! ## Register / port map
//!
//! Native chip selects are shown below. The host maps its address bits to
//! these pins. Atari computers drive RS1 from A0 and RS0 from A1, so the
//! board orders the two port selects before the two control selects. See
//! the Atari computer board header. Vectors use the named chip registers. Official \[1].
//!
//! ```text
//! RS1 RS0  Select        Read                  Write
//!  0   0   CRA.2 = 0     DDRA                  DDRA
//!  0   0   CRA.2 = 1     PA pins               ORA latch
//!  0   1   any           CRA                   CRA[5:0]
//!  1   0   CRB.2 = 0     DDRB                  DDRB
//!  1   0   CRB.2 = 1     PB inputs + ORB outs   ORB latch
//!  1   1   any           CRB                   CRB[5:0]
//!
//! CR bit   7        6        5:3       2         1         0
//!          C1 flag  C2 flag  C2 mode   DDR/data  C1 edge   C1 IRQ enable
//!          R        R        R/W       R/W       R/W       R/W
//! ```
//!
//! ## Behaviour and quirks
//!
//! 1. **Port data and reset.** A DDR bit of zero releases the data pin as an
//!    input. A one drives the corresponding output-latch bit. Data writes
//!    update all eight latch bits even if some pins are configured as inputs.
//!    For data reads, with `P` the external input sample, `D` the DDR and `O`
//!    the output latch, PA reads `P & (!D | O)` and PB reads
//!    `(P & !D) | (O & D)`. Thus an external low can pull PA output-high
//!    readback low. PB output readback comes directly from ORB. On reset the
//!    control registers (including flags), DDRs and PA/PB output latches are
//!    zero. C2 pins return to input mode, and both IRQs are inactive.
//!    Official \[1], corroborated by \[2]\[3].
//!
//! 2. **Interrupts and acknowledgement.** C1 uses CR bit 1 to select a
//!    falling edge (0) or rising edge (1). C2 input uses CR bit 4 for the
//!    same selection. A selected edge latches its flag even when its IRQ
//!    enable is clear. Each IRQ stays asserted while either the C1 flag and
//!    bit 0 are both set, or the C2 flag and bit 3 are both set with C2 in
//!    input mode. Toggling an enable recomputes IRQ from the pending flags.
//!    A data read acknowledges both sources on its own side only. DDR
//!    reads, control reads, data writes and side-effect-free peeks leave
//!    the flags intact. Control writes ignore supplied bits 7 and 6.
//!    Selecting any C2 output mode clears bit 6 and preserves bit 7.
//!    Official \[1], corroborated by \[2]\[3]. The CB2 external input is
//!    specified by the datasheet. Altirra exposes external CA2 edges and
//!    models CB2's mode-change interrupt, with no external CB2 edge entry
//!    point in that driver \[3]. Atari800 clears CRB bit 7 as well when
//!    selecting handshake mode. The compatibility contract preserves
//!    CRB bit 7 \[3]\[4].
//!
//! 3. **C2 modes (CR bits 5:3).** In input mode the PIA releases C2. A
//!    pull-up or external driver sets the observed pin level. In strobe
//!    output modes the pin idles high, and the qualifying data access
//!    drives it low. CA2 strobes on a PA data read and CB2 on an ORB data
//!    write, even if the new ORB byte equals the old byte. A DDR access or
//!    an opposite-direction access has no strobe. Official \[1].
//!
//!    | Mode | CA2 | CB2 |
//!    |------|-----|-----|
//!    | 000 | Falling-edge input, IRQ masked | Falling-edge input, IRQ masked |
//!    | 001 | Falling-edge input, IRQ enabled | Falling-edge input, IRQ enabled |
//!    | 010 | Rising-edge input, IRQ masked | Rising-edge input, IRQ masked |
//!    | 011 | Rising-edge input, IRQ enabled | Rising-edge input, IRQ enabled |
//!    | 100 | Read strobe, restore on selected CA1 edge | Write strobe, restore on selected CB1 edge |
//!    | 101 | Read strobe, one Φ2 cycle low | Write strobe, one Φ2 cycle low |
//!    | 110 | Drive low | Drive low |
//!    | 111 | Drive high | Drive high |
//!
//!    Altirra 4.40's compatibility behaviour for both `100` and `101` is
//!    a steady high output. Its data accesses and C1 edges leave that level
//!    unchanged. The compatibility contract follows Altirra here.
//!    Atari800 toggles the output for the access and emits both edges of
//!    a pulse within the same access. MAME's 6821 likewise emits both pulse
//!    edges within the access and defers the CB2 handshake restore until a
//!    PB data read with the CB1 flag pending. Single-source (Altirra)
//!    compatibility choice \[3]\[4]\[5].
//!
//! 4. **Spurious C2 flags after changing mode.** On CB2, a write selecting
//!    forced low followed by a write selecting forced high retains an
//!    internal rising-edge history. CRB bit 6 is still zero while CB2 is an
//!    output. The first subsequent write selecting any input mode consumes
//!    that history and sets bit 6, even in falling-edge mode and with no
//!    externally driven transition. Rewriting forced high leaves the
//!    history armed. Writes selecting `100`, `101` or `110`, and reset,
//!    discard it. A direct forced-low to input change does not arm it.
//!    CA2 has a distinct rule. Selecting forced low arms its history.
//!    Selecting rising-edge input consumes that history and sets CRA bit 6.
//!    Forced high and handshake writes preserve the history. Falling-edge
//!    input, pulse mode and reset discard it. Ordinary IRQ enables then
//!    govern either spurious flag. Single-source (Altirra) \[2]\[3].
//!    Atari800 also reproduces the CB2 low-high-input sequence. It can
//!    additionally flag direct forced-low to rising-edge input. MAME's
//!    6821 uses external input edges and has no corresponding mode-write
//!    history. The compatibility contract follows Altirra \[3]\[4]\[5].
//!
//! 5. **Floating PB inputs.** Decay applies only to pins designated floating
//!    by the host and currently configured as inputs. When a DDR write releases a low
//!    output, that pin reads low immediately.
//!    Releasing a high output starts a per-pin decay interval measured in
//!    emulated ticks. Before its deadline the normal input sample applies
//!    (high for an undriven pin in this model). At and after the deadline
//!    the floating bit reads zero. Reads and ORB writes while the pin is
//!    already an input leave the deadline alone. Driving the pin again
//!    gives normal latch readback, and a later release sets a fresh
//!    deadline. Decay affects CPU readback. The drive value exposed to
//!    attached devices stays independent of that readback. The published
//!    hardware measurements span roughly 100–500 ms, varying by pin and
//!    specimen. Altirra selects delays within a configured range from a
//!    seed and emulated time. A fixed per-pin interval supplied by a test
//!    fixture can exercise the same boundary. Hardware-measured range
//!    \[2]. Single-source (Altirra) model \[3].
//!
//! ## Test vectors
//!
//! Use independent reset fixtures unless a sequence says otherwise. Values
//! are hexadecimal. Sample IRQ on the addressed port, where asserted means
//! the active-low IRQ pin is low. Use pull-ups on released control pins
//! and explicitly set initial input levels before writing the test control
//! value. If establishing a low level latched a flag, clear it with a
//! data read before starting the vector. \[1]\[2]\[3]
//!
//! - **DDR and data.** Write both DDRs = `F0`, both CRs = `04`, and both
//!   output latches = `A5`. Supply `5C` on both external input buses.
//!   Data reads give PA = `0C`, PB = `AC`. Write both CRs = `00` and read
//!   both DDRs = `F0`. Change both DDRs to `FF` and reselect data. Supply
//!   `FF` externally and read `A5` on both sides. Reset then clears both
//!   DDRs and controls. With both DDRs set to `FF` after reset, reselect
//!   data without writing the latches and read `00` on both sides. \[1]\[3]
//! - **C2 input modes.** Run each row for both CA2 and CB2, keeping C1
//!   steady. The direct CB2 drive vectors exercise the documented chip
//!   input, which the Altirra driver does not expose. For each row supply
//!   the opposite edge first, then the active edge, then repeat the same
//!   level. The flag stays clear after the opposite edge, is set after the
//!   active edge and stays set after the repeated sample. A data read
//!   restores CR to its written value and deasserts IRQ. \[1]\[3]
//!
//!   | Mode | Write CR | Active edge | CR after edge | IRQ |
//!   |------|----------|-------------|---------------|-----|
//!   | 000 | `04` | High to low | `44` | Inactive |
//!   | 001 | `0C` | High to low | `4C` | Asserted |
//!   | 010 | `14` | Low to high | `54` | Inactive |
//!   | 011 | `1C` | Low to high | `5C` | Asserted |
//!
//! - **C1, masking and acknowledgement.** For either side, with C1 high
//!   write CR = `1C` and drop C1. Read `9C` with IRQ inactive. Drive C2
//!   from low to high and read `DC` with IRQ asserted. Write `D1` to CR
//!   and read `D1` back (pending flags survive, C2 IRQ is masked, C1 IRQ
//!   is now enabled and DDR is selected). Read the DDR, then read the
//!   opposite side's data register with its own data select enabled.
//!   Neither acknowledges the original side. Write CR = `05` and read
//!   `C5`, with IRQ asserted. Write to the data register and peek it. CR
//!   remains `C5`. A bus read of the data register gives CR = `05` and
//!   IRQ inactive. Reapply the same low C1 sample and verify CR stays
//!   `05`. Select rising C1 with `07`, raise C1 and read `87` with IRQ
//!   asserted. To check output-mode flag clearing, formerly pending CR
//!   `DC` followed by a write of `35` gives `B5`. \[1]\[2]\[3]
//! - **C2 handshake and pulse.** From idle high, select `24` on each side
//!   for handshake, with C1 high and its falling edge selected. Read PA
//!   and write ORB = `00`. The datasheet expects both C2 pins low after
//!   the respective strobes and still low one full cycle later. A falling
//!   C1 restores that side's C2 high and sets bit 7 (CR = `A4`, IRQ
//!   inactive). For pulse, reset and repeat the accesses with CR = `2C`
//!   and C1 held high. From the start of each pin's strobe, sample it low
//!   and then high one Φ2 period later. For both modes under the Altirra
//!   contract the same accesses leave both outputs high with no pulse.
//!   Verify that a write to ORA, a read of PB, and accesses to the
//!   DDRs (with CR bit 2 cleared) produce no strobe in either case. \[1]\[3]
//! - **C2 manual drive.** For either side write CR = `34`, read the data
//!   port and toggle C1. C2 stays driven low. Write CR = `3C` and repeat
//!   a data access with C2 driven high throughout. Bit 6 is clear in both
//!   modes. IRQ stays inactive with C1 masked. \[1]\[3]
//! - **CB2 mode-change IRQ.** On four fresh fixtures write CRB = `34`
//!   and then `3C`. Observe CB2 low then high and bit 6 clear at both
//!   steps. For the next write use `04`, `0C`, `14` or `1C`. Expect
//!   `44`, `4C`, `54` or `5C`, respectively, and IRQB asserted only
//!   for `4C` and `5C`. A PB data read clears the flag. Rewriting the
//!   input mode with no additional edges leaves it clear. As controls,
//!   `3C → 0C` and `34 → 0C` each end with CRB = `0C` and no IRQ.
//!   Writing `3C` a second time before `0C` still gives `4C`. Inserting
//!   `24`, `2C` or `34` between `3C` and `0C` instead gives `0C`.
//!   The sequence `34 → 3C → 08` gives `48` and IRQB asserted even
//!   after a read at the DDRB/PB select. Write `0C` to select PB, then
//!   read PB to clear it. For CA2, `34 → 1C` gives `5C` and IRQA
//!   asserted, while `34 → 0C` gives `0C` and IRQA inactive. \[2]\[3]
//! - **PB decay.** Float mask `03`, external inputs `FF`, interval 16
//!   emulated ticks. Drive both low bits via DDRB = `03` and ORB = `01`.
//!   At tick 100 write DDRB = `00`, then select data. Reads at ticks 100,
//!   115, 116 and 117 give `FD`, `FD`, `FC`, `FC`. With bit 0 driven
//!   high again, read `FD` even after the old deadline. Release bit 0 at
//!   tick 200 and verify it reads high at 215 and low at 216. \[2]\[3]
//!
//! ## Host interface
//!
//! The chip has no clock of its own. The host calls [`Pia::set_controls`] for
//! control pin levels, then [`Pia::read`] or [`Pia::write`], in the order the
//! board's tie table gives, and samples [`Pia::irq`] afterwards. A call that
//! can start or observe a decay takes the emulated tick. [`Config::float`]
//! names the floating PB pins and the interval in host ticks. The interval of
//! one release is drawn with the ADR-0003 §9 word of the chip's path, scalar
//! kind, key [`DECAY_FILL_KEY`] plus the pin number, indexed by the number of
//! earlier high releases of that pin.
//!
//! [`Pia::reset`] releases every driven PB pin, so a floating pin driven high
//! starts to decay as it does on a DDR write (U-3316).
//!
//! ## Known unknowns
//!
//! - U-3315 — How long mode-change edge history persists on silicon.
//! - U-3316 — Whether a reset release decays like a DDR write release.
//!
//! ## References
//!
//! 1. Rockwell International, *1987 Controller Products Databook*, R6520,
//!    pp. 2-18–2-27, especially the register selects on 2-21, control modes
//!    in Figure 4 and timing in Figures 5–6.
//!    <https://ftpmirror.your.org/pub/misc/bitsavers/components/rockwell/_dataBooks/1987_Rockwell_Controller_Products_Databook.pdf#page=163>
//! 2. Avery Lee, *Altirra Hardware Reference Manual*, 2026-01-02 edition,
//!    §2.5, pp. 34–36.
//!    <https://virtualdub.org/downloads/Altirra%20Hardware%20Reference%20Manual.pdf>
//! 3. Avery Lee, [Altirra 4.40 source release](https://virtualdub.org/downloads/Altirra-4.40-src.7z),
//!    `src/Altirra/source/pia.cpp:151–165,404–508,510–627,629–744,876–919,946–990`
//!    and `src/Altirra/h/pia.h:46–53,89–109`.
//! 4. Atari800, [`c85992c782f0ba04133e437e7d676b9f409c9936`](https://github.com/atari800/atari800/blob/c85992c782f0ba04133e437e7d676b9f409c9936/src/pia.c#L159-L373),
//!    `src/pia.c:159–215,224–326,347–373`.
//! 5. MAME, [`83e7f7b5b91124bb5ce351468b944e8415277726`](https://github.com/mamedev/mame/blob/83e7f7b5b91124bb5ce351468b944e8415277726/src/devices/machine/6821pia.cpp),
//!    `src/devices/machine/6821pia.cpp:391–457,681–705,725–807,900–918,1032–1070`
//!    and `src/mame/atari/atari400.cpp:531,626,654,680,2109–2123`
//!    (shared 6821 comparison).
//!
//! Research provenance: this specification draws on the vendor datasheet,
//! published hardware observations and the reference emulator sources above.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

use top_state::file::PowerOn;
use top_state::{MemBlock, StateError, Stateful, pod_struct};

#[cfg(test)]
mod tests;

/// Fill key of the pin 0 decay draw. Pin `n` uses this key plus `n`.
pub const DECAY_FILL_KEY: u16 = 0x0800;

const FLAG_C1: u8 = 0x80;
const FLAG_C2: u8 = 0x40;
const C2_OUTPUT: u8 = 0x20;
const C2_RISING: u8 = 0x10;
const C2_ENABLE: u8 = 0x08;
const DATA_SELECT: u8 = 0x04;
const C1_RISING: u8 = 0x02;
const C1_ENABLE: u8 = 0x01;
/// CR bits 5:3.
const C2_MODE: u8 = 0x38;
const C2_HANDSHAKE: u8 = 0x20;
const C2_PULSE: u8 = 0x28;
const C2_LOW: u8 = 0x30;
const C2_HIGH: u8 = 0x38;

/// One of the two halves of the chip.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Side {
    /// PA, CA1, CA2 and IRQA.
    A,
    /// PB, CB1, CB2 and IRQB.
    B,
}

/// How the chip drives its C2 pin.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum C2Drive {
    /// The pin is an input.
    Release,
    Low,
    High,
}

/// The data pins of one port as the chip drives them.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PortDrive {
    /// Pins configured as outputs (the DDR).
    pub mask: u8,
    /// The output latch. Only the bits in `mask` reach the pins.
    pub value: u8,
}

/// External levels on the data pins, high for a pin that nothing pulls low.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Samples {
    pub pa: u8,
    pub pb: u8,
}

/// The PB pins that float when released, and their decay interval.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Float {
    pub mask: u8,
    /// Smallest interval, in units.
    pub min: u32,
    /// Largest interval, in units, inclusive.
    pub max: u32,
    /// Host ticks per unit.
    pub unit: u32,
}

/// Board identity of one fitted PIA.
#[derive(Clone, Copy, Debug)]
pub struct Config {
    /// Instance path for the seeded draws.
    pub path: [u8; 4],
    pub power: PowerOn,
    pub float: Option<Float>,
}

/// Complete state. Two-element arrays are indexed by side, A first.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PiaState {
    control: [u8; 2],
    direction: [u8; 2],
    latch: [u8; 2],
    c1: [bool; 2],
    c2: [bool; 2],
    history: [bool; 2],
    /// Per PB pin: the tick from which a released pin reads low.
    deadline: [u64; 8],
    /// Per PB pin: high releases since cold power.
    releases: [u32; 8],
}

pod_struct!(PiaState {
    1 => control: [u8; 2],
    2 => direction: [u8; 2],
    3 => latch: [u8; 2],
    4 => c1: [bool; 2],
    5 => c2: [bool; 2],
    6 => history: [bool; 2],
    7 => deadline: [u64; 8],
    8 => releases: [u32; 8],
});

impl PiaState {
    /// Cold registers, pulled-up control inputs and no pin releases yet.
    /// Also suitable as a decode destination.
    #[must_use]
    pub const fn cold() -> Self {
        Self {
            control: [0; 2],
            direction: [0; 2],
            latch: [0; 2],
            c1: [true; 2],
            c2: [true; 2],
            history: [false; 2],
            deadline: [u64::MAX; 8],
            releases: [0; 8],
        }
    }
}

/// One 6520 / 6821.
#[derive(Clone, Debug)]
pub struct Pia {
    state: PiaState,
    config: Config,
}

impl Pia {
    /// Cold power: the reset registers, control inputs pulled high and no
    /// release so far.
    #[must_use]
    pub const fn new(config: Config) -> Self {
        Self {
            state: PiaState::cold(),
            config,
        }
    }

    /// The RES pin. External levels and the release counts survive.
    pub fn reset(&mut self, tick: u64) {
        self.set_direction_b(0, tick);
        let st = &mut self.state;
        st.control = [0; 2];
        st.direction = [0; 2];
        st.latch = [0; 2];
        st.history = [false; 2];
    }

    /// Sample the control pins of one side. A selected edge latches its flag.
    /// The C2 level is the external one; it raises no flag in output mode.
    pub fn set_controls(&mut self, side: Side, c1: bool, c2: bool) {
        let n = side as usize;
        let st = &mut self.state;
        let control = st.control[n];
        if st.c1[n] != c1 && c1 == (control & C1_RISING != 0) {
            st.control[n] |= FLAG_C1;
        }
        if st.c2[n] != c2 && control & C2_OUTPUT == 0 && c2 == (control & C2_RISING != 0) {
            st.control[n] |= FLAG_C2;
        }
        st.c1[n] = c1;
        st.c2[n] = c2;
    }

    /// The value a read would return, with no side effects. Only RS1:RS0 are
    /// decoded.
    #[must_use]
    pub fn peek(&self, rs: u8, tick: u64, samples: Samples) -> u8 {
        let st = &self.state;
        let n = usize::from((rs >> 1) & 1);
        let control = st.control[n];
        if rs & 1 != 0 {
            return control;
        }
        let direction = st.direction[n];
        let latch = st.latch[n];
        if control & DATA_SELECT == 0 {
            direction
        } else if n == 0 {
            samples.pa & (!direction | latch)
        } else {
            let pins = (samples.pb & !direction) | (latch & direction);
            pins & !(self.decayed(tick) & !direction)
        }
    }

    /// A bus read. A data register read acknowledges both flags of its side.
    pub fn read(&mut self, rs: u8, tick: u64, samples: Samples) -> u8 {
        let value = self.peek(rs, tick, samples);
        let n = usize::from((rs >> 1) & 1);
        if rs & 1 == 0 && self.state.control[n] & DATA_SELECT != 0 {
            self.state.control[n] &= !(FLAG_C1 | FLAG_C2);
        }
        value
    }

    /// A bus write. Only RS1:RS0 are decoded.
    pub fn write(&mut self, rs: u8, tick: u64, value: u8) {
        let n = usize::from((rs >> 1) & 1);
        if rs & 1 != 0 {
            self.write_control(n, value);
        } else if self.state.control[n] & DATA_SELECT != 0 {
            self.state.latch[n] = value;
        } else {
            if n == 1 {
                self.set_direction_b(value, tick);
            }
            self.state.direction[n] = value;
        }
    }

    #[must_use]
    pub const fn port(&self, side: Side) -> PortDrive {
        let n = side as usize;
        PortDrive {
            mask: self.state.direction[n],
            value: self.state.latch[n],
        }
    }

    /// Both strobe modes hold the pin high (behaviour 3).
    #[must_use]
    pub const fn c2(&self, side: Side) -> C2Drive {
        let control = self.state.control[side as usize];
        if control & C2_OUTPUT == 0 {
            C2Drive::Release
        } else if control & C2_MODE == C2_LOW {
            C2Drive::Low
        } else {
            C2Drive::High
        }
    }

    /// Whether the active-low IRQ pin of one side is asserted.
    #[must_use]
    pub const fn irq(&self, side: Side) -> bool {
        let control = self.state.control[side as usize];
        (control & FLAG_C1 != 0 && control & C1_ENABLE != 0)
            || (control & FLAG_C2 != 0 && control & (C2_OUTPUT | C2_ENABLE) == C2_ENABLE)
    }

    fn write_control(&mut self, n: usize, value: u8) {
        let st = &mut self.state;
        let previous = st.control[n];
        let mut control = (previous & (FLAG_C1 | FLAG_C2)) | (value & !(FLAG_C1 | FLAG_C2));
        let mode = control & C2_MODE;
        if mode & C2_OUTPUT != 0 {
            control &= !FLAG_C2;
        }
        // CA2 and CB2 keep different mode-change histories (behaviour 4).
        let history = &mut st.history[n];
        if n == 0 {
            match mode {
                C2_LOW => *history = true,
                C2_HIGH | C2_HANDSHAKE => {}
                C2_PULSE => *history = false,
                _ => {
                    if *history && mode & C2_RISING != 0 {
                        control |= FLAG_C2;
                    }
                    *history = false;
                }
            }
        } else {
            match mode {
                C2_HIGH => *history |= previous & C2_MODE == C2_LOW,
                C2_HANDSHAKE | C2_PULSE | C2_LOW => *history = false,
                _ => {
                    if *history {
                        control |= FLAG_C2;
                    }
                    *history = false;
                }
            }
        }
        st.control[n] = control;
    }

    /// Start or clear the decay of the floating pins that a PB direction
    /// change releases or drives.
    fn set_direction_b(&mut self, direction: u8, tick: u64) {
        let Some(float) = self.config.float else {
            return;
        };
        let previous = self.state.direction[1];
        for (pin, key) in (0_usize..8).zip(DECAY_FILL_KEY..) {
            let bit = 1 << pin;
            if float.mask & bit == 0 || (previous ^ direction) & bit == 0 {
                continue;
            }
            self.state.deadline[pin] = if direction & bit != 0 {
                u64::MAX
            } else if self.state.latch[1] & bit == 0 {
                tick
            } else {
                let count = self.state.releases[pin];
                self.state.releases[pin] = count.wrapping_add(1);
                tick.saturating_add(self.interval(float, key, count))
            };
        }
    }

    fn interval(&self, float: Float, key: u16, count: u32) -> u64 {
        let first = u64::from(count) * 8;
        let word = u64::from_be_bytes(core::array::from_fn(|i| {
            self.config
                .power
                .byte(self.config.path, 2, key, first + i as u64)
        }));
        let span = u64::from(float.max.saturating_sub(float.min)) + 1;
        (u64::from(float.min) + word % span) * u64::from(float.unit)
    }

    fn decayed(&self, tick: u64) -> u8 {
        let mask = self.config.float.map_or(0, |float| float.mask);
        (0..8).fold(0, |bits, pin| {
            bits | (u8::from(tick >= self.state.deadline[pin]) << pin)
        }) & mask
    }
}

impl Stateful for Pia {
    type Scalars = PiaState;
    type Config = Config;
    const CHUNK: [u8; 4] = *b"PIA ";
    const VERSION: u16 = 1;

    fn config(&self) -> &Self::Config {
        &self.config
    }

    fn save_scalars(&self, out: &mut Self::Scalars) {
        *out = self.state;
    }

    fn load_scalars(&mut self, source: &Self::Scalars) {
        self.state = *source;
    }

    fn validate(st: &Self::Scalars, _: &Self::Config) -> Result<(), StateError> {
        // An output-mode C2 has no flag.
        if st
            .control
            .iter()
            .any(|&control| control & (FLAG_C2 | C2_OUTPUT) == FLAG_C2 | C2_OUTPUT)
        {
            Err(StateError::InvalidScalar)
        } else {
            Ok(())
        }
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, _f: F) {}

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, _f: F) {}
}
