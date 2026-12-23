// SPDX-License-Identifier: MPL-2.0
//! Atari 7800 cartridge sound wiring: cartridge POKEY and the audio mix point
//! (S-A78-POKEY, issue #585, epic #535).
//!
//! # Used in
//!
//! Atari 7800 `ProSystem`, NTSC and PAL, 7800 mode, with a cartridge that
//! carries one or two POKEYs (Ballblazer, Commando and modern boards). The
//! mix rules of quirks 11-13 also apply to TIA audio alone and to the XM.
//!
//! # Overview
//!
//! The console has no POKEY. A cartridge board adds one, decodes it itself,
//! clocks it from the connector's Φ2 pin and returns its single audio pin on
//! the connector's external audio conductor, where the console sums it with
//! the TIA through a passive resistor network (period document \[1]\[2]).
//!
//! **This header is the wiring delta only.** The chip is specified in
//! `top-pokey` (issue #457), whose section names are cited here: *Register /
//! port map* and the numbered items of *Behaviour and quirks*. A difference
//! between references about the chip itself is resolved there, never by the
//! 7800 references. Board configuration, ROM and RAM decode and the choice
//! of chips belong to [`super::cart`] and to `top_cart::a7800`. XM decode,
//! clocks and enables belong to [`super::expansion`].
//!
//! Each statement ends with a **confidence** (high, medium, low) and an
//! **evidence grade**: *consensus* (independent sources agree; A7800 and
//! MAME share lineage and count once, as do `ProSystem` and js7800),
//! *single-source (X)*, *period document* (Atari schematic, or a traced board
//! schematic), *measurement*, *inferred* (derived here from cited facts) or
//! *choice* (project rule where no source decides). No statement rests on a
//! project measurement. Where references differ, A7800 \[3] is the contract
//! for the wiring, except where it takes no position or does not model the
//! feature (the rule of [`super::board`]).
//!
//! # Register / bus map
//!
//! Register = CPU address bits 3-0, read and write data on D7-D0 directly.
//! The register functions are those of `top-pokey`, *Register / port map*.
//!
//! ```text
//! Apertures      Chip             A78 v4 name   Mirroring
//! $0440-$044F    POKEY 2          audio 1, 3    none, 16 bytes
//! $0450-$045F    POKEY 1          audio 2, 3    none, 16 bytes
//! $0800-$0FFF    POKEY 1          audio 4       every 16 bytes
//! $4000-$7FFF    POKEY 1          audio 5       every 16 bytes
//! ```
//!
//! ```text
//! Connector pin  Signal      POKEY pin on the traced board C026461 Rev A
//! 32             Φ2          7 (phase-2 clock)
//! 1              R/W         32
//! 16, 17         A14, A15    CS1 = A14, CS0 (active low) = A15
//! 18             EAudio      37 (AUD), 1 kΩ pull-up, then 12 kΩ series
//! 31             IRQ         29 not connected, connector pin not connected
//! 2              HALT        not connected
//! ```
//!
//! Pin table: high, period document. Every connector and chip pin number and
//! both resistors are read from the traced board \[2] (edge connector
//! `A7800-EDGE1`, U3, R1, R2); the console schematic \[1] agrees on
//! connector pins 2, 18, 31 and 32. It describes that one board.
//!
//! Every access to these apertures is a fast CPU cycle in 7800 mode
//! ([`super::board`], *CPU address map* and quirk 5).
//!
//! # Behaviour and quirks
//!
//! ## Decode
//!
//! 1. **`$4000`.** The traced board selects the chip for A15 = 0, A14 = 1
//!    with no other address bit but A3-A0, so the 16 registers repeat through
//!    `$4000-$7FFF` \[2]. High, period document and consensus \[3]\[6]
//!    (`rom.cpp:275-291`, `cart.sv:315`). `ProSystem` decodes ten writes and
//!    js7800 `$4000-$400F` only; not followed.
//! 2. **`$4000` write-only over ROM.** On a board whose ROM also occupies
//!    `$4000-$7FFF` (BankSet and some modern layouts), writes reach the POKEY
//!    and reads return ROM; the chip is not readable there. The board
//!    configuration states this per board. Medium, consensus \[3]\[5]\[6]
//!    (`drivers/a7800.cpp:1153-1155`, `Cartridge.js:339`, `cart.sv:317`).
//!    A7800 refuses a POKEY together with RAM or ROM at `$4000` in its older
//!    header types (`a78_slot.cpp:150-185`); [`super::cart`] owns which
//!    combinations exist.
//! 3. **`$0450`.** 16 bytes, `$0450-$045F`. Medium, consensus \[3]\[6]
//!    (`rom.h:200-201`, `cart.sv:313`). js7800 extends it to `$046F`, which
//!    would cover the XM's YM2151 ports; not followed. See [U-1838].
//! 4. **`$0440`.** 16 bytes, `$0440-$044F`: the second POKEY of a dual
//!    board, or a lone one. Medium, consensus of the A78 header \[4] and the
//!    FPGA core (`cart.sv:314`). A7800 does not decode `$0440`; `ProSystem`
//!    forwards writes only. See [U-1838].
//! 5. **`$0800`.** The whole 2 KiB window `$0800-$0FFF`. Medium, consensus
//!    \[3]\[6] (`drivers/a7800.cpp:1166-1176`, `cart.sv:316`). js7800 stops
//!    at `$081F` and `ProSystem` at `$0809`; not followed.
//! 6. **Two chips.** Each POKEY is a complete, independent instance with its
//!    own registers, dividers, polynomials, IRQ latches and pins; a write
//!    reaches only the chip whose aperture it addresses. Both see the same
//!    Φ2. High, consensus \[3]\[6]. The known boards carry one or two:
//!    `$4000` with `$0450` or `$0800` (`rom.cpp:561-579`), and `$0450` with
//!    `$0440` (medium, consensus \[4]\[6]).
//! 7. **Unclaimed addresses** of `$0400-$047F` that no configured device
//!    decodes are open bus ([`super::board`] quirk 6), not the `$FF` of
//!    A7800's handlers (choice, medium, as in [`super::cart`] quirk 1).
//! 8. **Who reads.** The cartridge decode does not use `HALT`: a MARIA DMA
//!    read of an aperture returns the register like a CPU read. POKEY reads
//!    have no side effect (`top-pokey`, *Register / port map*), so the bus
//!    master changes nothing. A write-only `$4000` POKEY leaves DMA reads to
//!    ROM. High, period document \[2] for the unwired `HALT`, inferred for
//!    the rest.
//!
//! ## Clock and time
//!
//! 9. **The input clock is the bus Φ2.** The connector's pin 32 carries
//!    SALLY's Φ2 output (console net CLK2) and the traced board feeds it to
//!    POKEY pin 7 \[1]\[2]. One Φ2 cycle is one POKEY input clock, of
//!    whatever length. High, period document. Consequences:
//!    - **slow cycles stretch the chip's clock.** A cycle that addresses the
//!      TIA or RIOT lasts 12 master periods instead of 8, and counts once.
//!      Pitch, polynomial position and timer periods therefore depend on the
//!      program's bus traffic (medium, inferred \[1]\[2] and consensus for
//!      the slow cycles, [`super::board`] quirk 5);
//!    - **the clock keeps running while MARIA owns the bus** (`HALT`) and
//!      while SALLY waits for `WSYNC`. The halt stops the processor, not the
//!      pin. Medium, single-source (FPGA \[6], `top.sv:1319-1325`); the
//!      console net is consistent with it. Cycles during DMA are fast. See
//!      [U-1837];
//!    - **PAL** consoles clock it at their own Φ2 (high, inferred
//!      \[1]\[2] from the same pin).
//!
//!    Nominal values are 1,789,772 Hz (NTSC) and 1,773,447 Hz (PAL) for fast
//!    cycles only (high, consensus, [`super::board`] *Clocks*). A7800 instead gives every cartridge POKEY a fixed
//!    1,789,772 Hz in both regions with no slow cycles
//!    (`rom.cpp:293-298`, `cpuwiz.cpp:121-128`); it does not model the bus
//!    clock, so it takes no position. MAME uses the region's nominal rate
//!    \[7], `ProSystem` and js7800 step the chip per scan line, and the FPGA
//!    core uses the CPU's own phases (`cart.sv:688-693`). Profile: **count
//!    bus Φ2 cycles**, never a separate fixed-rate accumulator.
//!
//!    For the scheduler: a POKEY write on a bus cycle belongs to that input
//!    clock; `top-pokey`'s clock counts are bus cycles; its half-clock audio
//!    edges fall midway through the cycle, in master periods (4 into a fast
//!    cycle, 6 into a slow one; choice). The family ADR must keep the Φ2
//!    phase continuous across halts so that the count is exact. An
//!    XM-hosted POKEY has the clock given in [`super::expansion`] quirk 15.
//! 10. **Power and reset.** POKEY has no reset pin and the console Reset
//!     switch is a software input ([`super::io`] §5), so only a power cycle
//!     restores the cold state of `top-pokey` behaviour 1. It counts Φ2 from
//!     power-on, held in INIT until the program writes `SKCTL`; time spent in
//!     the BIOS counts. High, inferred \[1]\[2]. 2600 mode runs the 2600
//!     cartridge contract, which has no POKEY (choice).
//!
//! ## Audio mix point
//!
//! The console network (NTSC schematic \[1]) is:
//!
//! ```text
//! TIA AUD0 + AUD1 (tied, 1 kΩ pull-up) --0.1 µF--18 kΩ---+--> AUDIO
//! connector pin 18 (EAudio)            --0.1 µF--6.8 kΩ--+    (RF modulator,
//! cartridge: AUD (1 kΩ pull-up)        --12 kΩ--> pin 18       side port)
//! ```
//!
//! The cartridge path totals 18.8 kΩ of series resistance against the TIA's
//! 18 kΩ, so the network weighs equal pin swings nearly equally (high, period
//! document \[1]\[2]; the two pin swings themselves are unknown, U-1836).
//!
//! 11. **One mono output.** TIA, every cartridge POKEY and the XM sources
//!     meet on one node; two POKEYs are not stereo on a stock console. High,
//!     period document \[1]. The FPGA core pans a second POKEY to the other
//!     channel (`cart.sv:588-589`); that is a presentation option, not the
//!     console.
//! 12. **Levels.** The profile gives every source unit gain on its own
//!     full-scale range, following A7800, which routes TIA and each POKEY at
//!     1.0 (`drivers/a7800.cpp:1224-1226`, `rom.cpp:293-298`). Low,
//!     single-source (A7800). The inputs are:
//!     - TIA: the mono level of `top-tia` §10, 0 to 32,767;
//!     - each POKEY: the **negated** excursion of `top-pokey` behaviour 12,
//!       0 to about 31,700. Both chips pull their pins down as volume rises,
//!       so both count upward as volume (medium, inferred \[1]\[2]);
//!     - XM: the YM2151's left plus right and its POKEY
//!       ([`super::expansion`] quirk 16).
//!
//!     One full-volume POKEY channel then stands at about 0.74 of one
//!     full-volume TIA channel, close to the ratio implied by A7800's own
//!     scales (about 0.73). `ProSystem` and js7800 instead add the two chips'
//!     buffers at equal gain, on the same per-channel scale, so one channel
//!     of each weighs the same.
//! 13. **The sum.** For the 48 kHz frame of `T` ticks, on the frame grid of
//!     `top_audio::a2600`, integrate the held values of all sources over the
//!     frame, then
//!
//!     ```text
//!     sample = clamp(area / (2 × T), -32768, 32767)     (truncating)
//!     area   = Σ over ticks of (tia + Σ pokey + Σ ym_left_plus_right)
//!     ```
//!
//!     and put the sample on both lanes. The halving is applied on every
//!     7800, with or without a cartridge chip and in 2600 mode, so TIA
//!     loudness does not change between cartridges. Choice, low (`ProSystem`
//!     averages only when a POKEY is present and the FPGA core halves only
//!     with external audio: `libretro.c:180-193`, `top.sv:627-631`). No DC
//!     removal or filtering happens in the canonical stream; the console's
//!     capacitors are a presentation matter. Keep the TIA level and each
//!     chip's four stems available for inspection. The partial area and each
//!     source's held level are savestate state.
//!
//! ## Interrupts
//!
//! 14. **Not connected by default.** The traced Ballblazer board leaves
//!     POKEY pin 29 and connector pin 31 open \[2], and so does Commando's
//!     ([`super::cart`] quirk 7). A POKEY
//!     still latches `IRQST` and software may poll it. High for those boards,
//!     period document; consensus \[3] for the profile.
//! 15. **Connected boards.** Where the resolved configuration connects a
//!     chip (A78 header IRQ bits or cart facts, [`super::cart`] quirk 7), its
//!     `/IRQ` pin level (`top-pokey` behaviour 7) pulls connector pin 31.
//!     The line is active low, level sensitive and shared: SALLY sees it
//!     asserted while **any** connected source asserts it, subject to its I
//!     flag, with no latch in the console. Acknowledge is the chip's
//!     `IRQEN` write. The second POKEY has its own connection bit. The
//!     console's RIOT interrupt is not wired to it (medium, period document
//!     \[1] for the line, \[4] for the bits). The FPGA core offers an option
//!     that connects only the first POKEY (`cart.sv:311`, `cart.sv:709-745`).
//!     Both BIOSes hand over with I set ([`super::board`] quirks 17-18). See
//!     [U-1831].
//!
//! ## Unconnected chip pins
//!
//! 16. The traced board wires no pot, keyboard, serial or clock pin \[2].
//!     The 7800 driver therefore supplies, to every cartridge POKEY: `KR1`
//!     and `KR2` never asserted, all pot inputs open (zero charge rate), SID
//!     high and no external serial clock. The chip's scans, timers, serial
//!     machine and `RANDOM` still run as `top-pokey` behaviours 2-5 and 8-11
//!     say. High for the wiring on that board, medium for the read values
//!     (inferred). See [U-1839].
//!
//! # Known unknowns
//!
//! - [U-1836] — Cartridge audio level and polarity against the TIA.
//! - [U-1837] — Φ2 on the connector through slow cycles and `HALT`.
//! - [U-1838] — Aperture width and mirrors on boards nobody traced.
//! - [U-1839] — Unconnected POKEY pins on other boards.
//! - [U-1831] — IRQ and audio wiring of PAL, dual-POKEY and XM revisions.
//! - [U-1853] — XM levels and interrupt wiring.
//!
//! [U-1831]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-1831-a7800-cart-irq-and-mix-revisions.md
//! [U-1836]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-1836-a7800-cart-audio-level.md
//! [U-1837]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-1837-a7800-cart-phi2.md
//! [U-1838]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-1838-a7800-pokey-apertures.md
//! [U-1839]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-1839-a7800-pokey-open-pins.md
//! [U-1853]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-1853-a78-xm-audio-and-irq.md
//!
//! # References
//!
//! 1. Atari, [Schematic Diagram 7800, C025231-001 Rev A](https://wiki.retrotechcollection.com/index.php?title=File:Atari_7800_Schematic_Diagram_C025231-001.pdf),
//!    sheet 1: J1 pins 2, 18, 31, 32; U2 pin 39; U8 pins 12-13; R5, R6, R24,
//!    C10, C14.
//! 2. Dan Boris, redrawn by Guru, 2025,
//!    [C026461 Rev A](https://atarihq.com/danb/7800cart/C026461.pdf), sheet 1
//!    (Ballblazer): U3 pins and R1, R2.
//! 3. [A7800 at 4dbf85ea90](https://github.com/7800-devtools/a7800/tree/4dbf85ea90fb79dbf76cb1e8184f2ac8cd205dd2),
//!    `src/devices/bus/a7800/`: `rom.cpp`, `rom.h`, `cpuwiz.cpp`,
//!    `a78_slot.cpp`, and `src/mame/drivers/a7800.cpp`.
//! 4. 7800 development community,
//!    [A78 Header Specification](https://7800.8bitdev.org/index.php/A78_Header_Specification);
//!    fields as read in `top_cart::a7800`.
//! 5. [js7800 at 2c1b91468a](https://github.com/raz0red/js7800/tree/2c1b91468a63dc56b6a2350c5dd3e585ed10dffe),
//!    `src/js/prosystem/`: `Memory.js:225-236,364-374`,
//!    `Cartridge.js:319-340`, `Sound.js:106-122`, `ProSystem.js:404-420`; and
//!    [prosystem-libretro at 8a88014287](https://github.com/libretro/prosystem-libretro/tree/8a88014287c7a01cd568067e5a557d0a2b2a051f/core),
//!    `Memory.c:155-163`, `Cartridge.c:465-471`, `ProSystem.c:121-123`,
//!    `libretro.c:180-193`.
//! 6. [Atari7800 `MiSTer` FPGA core at 7bd1fde6a0](https://github.com/MiSTer-devel/Atari7800_MiSTer/tree/7bd1fde6a0c17afcbff4c6a22536432bd16d7a29),
//!    `rtl/cart.sv`, `rtl/top.sv`.
//! 7. [MAME at 492ba87b59](https://github.com/mamedev/mame/tree/492ba87b59b1c76884736f05c209c36cf4d59270),
//!    `src/mame/atari/a7800.cpp:1433`, `src/devices/bus/a7800/rom.cpp`.
//!
//! These notes were authored on the research side of the clean-room process.

use top_cart::a7800::{BoardConfig, Irq, Pokey as Fit};
use top_pokey::{AudioOutput, Pokey, PokeyState};
use top_state::{StateError, Stateful};

use super::{A7800, Machine, System};

pub(super) struct ConnectorSound {
    chips: [Option<Pokey>; 2],
    fit: Fit,
    write_only: bool,
    level: i32,
}

// Index 0 is POKEY 1. Index 1 is the $0440 device (POKEY 2).
const fn fitted(fit: Fit) -> [bool; 2] {
    [
        matches!(
            fit,
            Fit::At0450 | Fit::Dual0440And0450 | Fit::At0800 | Fit::At4000
        ),
        matches!(fit, Fit::At0440 | Fit::Dual0440And0450),
    ]
}

impl ConnectorSound {
    pub(super) fn fitted(&self) -> bool {
        self.fit != Fit::None
    }

    pub(super) fn new(config: BoardConfig, len: usize) -> Self {
        Self {
            chips: fitted(config.pokey).map(|present| present.then(Pokey::new)),
            fit: config.pokey,
            write_only: config.pokey_4000_write_only(len),
            level: 0,
        }
    }

    fn select(&self, address: u16) -> Option<usize> {
        match (self.fit, address) {
            (Fit::At0440 | Fit::Dual0440And0450, 0x0440..=0x044f) => Some(1),
            (Fit::At0450 | Fit::Dual0440And0450, 0x0450..=0x045f)
            | (Fit::At0800, 0x0800..=0x0fff)
            | (Fit::At4000, 0x4000..=0x7fff) => Some(0),
            _ => None,
        }
    }

    pub(super) fn read(&self, address: u16) -> Option<u8> {
        let chip = self.chips[self.select(address)?].as_ref()?;
        (!self.write_only).then(|| chip.read(address.to_le_bytes()[0] & 15))
    }

    pub(super) fn inspect_register(&self, address: u16) -> Option<u8> {
        let chip = self.chips[self.select(address)?].as_ref()?;
        let view = chip.debug_view();
        let register = address.to_le_bytes()[0] & 15;
        let channel = usize::from(register / 2);
        match register {
            0 | 2 | 4 | 6 => Some(view.audf[channel]),
            1 | 3 | 5 | 7 => Some(view.audc[channel]),
            8 => Some(view.audctl),
            15 => Some(view.skctl),
            _ => None,
        }
    }

    pub(super) fn selects_write(&self, address: u16) -> bool {
        self.select(address)
            .is_some_and(|i| self.chips[i].is_some())
    }

    /// Audio still configured to use the clocked generators while in INIT.
    pub(super) fn debug_init_audio(&self, address: u16) -> Option<(usize, Option<u8>)> {
        let index = self.select(address)?;
        let view = self.chips[index].as_ref()?.debug_view();
        let audc = (view.skctl.trailing_zeros() >= 2)
            .then(|| {
                view.audc
                    .into_iter()
                    .find(|value| value & 0x10 == 0 && value & 0x0f != 0)
            })
            .flatten();
        Some((index, audc))
    }

    pub(super) fn write(&mut self, address: u16, value: u8) -> bool {
        let Some(chip) = self.select(address).and_then(|i| self.chips[i].as_mut()) else {
            return false;
        };
        chip.write(address.to_le_bytes()[0] & 15, value);
        self.refresh_audio();
        true
    }

    pub(super) fn clock_half(&mut self) {
        for chip in self.chips.iter_mut().flatten() {
            // Both keyboard return pins are open (quirk 16).
            chip.clock_half(|_| (false, false));
        }
        self.refresh_audio();
    }

    fn refresh_audio(&mut self) {
        self.level = self
            .chips
            .iter()
            .flatten()
            .map(|chip| -i32::from(chip.audio().mixed))
            .sum();
    }

    pub(super) const fn level(&self) -> i32 {
        self.level
    }

    pub(super) fn listening_level(&self, mask: u16) -> i32 {
        self.chips
            .iter()
            .enumerate()
            .filter_map(|(i, chip)| {
                let chip = chip.as_ref()?;
                let enabled = (mask >> (i * 4)) & 15;
                Some(-i32::from(chip.audio().mixed_with_mask(enabled)))
            })
            .sum()
    }

    fn irq(&self) -> Irq {
        let [one, two] = &self.chips;
        Irq {
            pokey_1: one.as_ref().is_some_and(Pokey::irq_asserted),
            pokey_2: two.as_ref().is_some_and(Pokey::irq_asserted),
            ym2151: false,
        }
    }

    pub(super) fn snapshot(&self) -> [Option<PokeyState>; 2] {
        self.chips.each_ref().map(|chip| {
            chip.as_ref().map(|chip| {
                let mut state = PokeyState::default();
                chip.save_scalars(&mut state);
                state
            })
        })
    }

    pub(super) fn restore(&mut self, states: &[Option<PokeyState>; 2]) {
        for (chip, state) in self.chips.iter_mut().zip(states) {
            if let (Some(chip), Some(state)) = (chip, state) {
                chip.load_scalars(state);
            }
        }
        self.refresh_audio();
    }

    pub(super) fn validate(states: &[Option<PokeyState>; 2], fit: Fit) -> Result<(), StateError> {
        if states.each_ref().map(Option::is_some) != fitted(fit) {
            return Err(StateError::InvalidScalar);
        }
        let mut clock = None;
        let mut chip = Pokey::new();
        for state in states.iter().flatten() {
            Pokey::validate(state, &())?;
            chip.load_scalars(state);
            let half = chip.half_clock();
            if clock.replace(half).is_some_and(|other| other != half) {
                return Err(StateError::InvalidScalar);
            }
        }
        Ok(())
    }
}

impl Machine {
    pub(super) fn cartridge_irq_low(&self) -> bool {
        self.bus.sound.fitted()
            && !self.bus.control.fallback()
            && self.bus.cart.irq_low(self.bus.sound.irq())
    }
}

impl System<A7800> {
    /// Passive per-chip inspection in POKEY 1, POKEY 2 order.
    #[must_use]
    pub fn a7800_pokey_debug(&self) -> [Option<top_pokey::DebugView>; 2] {
        self.machine
            .sys
            .bus
            .sound
            .chips
            .each_ref()
            .map(|chip| chip.as_ref().map(Pokey::debug_view))
    }

    /// Inspect the per-channel DAC codes and pin level in POKEY 1, POKEY 2 order.
    #[must_use]
    pub fn a7800_cartridge_pokey_audio(&self) -> [Option<AudioOutput>; 2] {
        self.machine
            .sys
            .bus
            .sound
            .chips
            .each_ref()
            .map(|chip| chip.as_ref().map(Pokey::audio))
    }
}
