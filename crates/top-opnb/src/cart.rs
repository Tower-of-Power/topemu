// SPDX-License-Identifier: MPL-2.0
//! The YM2610 of a cartridge board: the shared chip plus ADPCM-B (OPNB §8.3).
//!
//! [`Opnb`] keeps its Neo Geo CD layout, chunk version 1 and behaviour. The
//! cartridge boards wrap it with the ADPCM-B engine as chunk version 2 (ADR-0021
//! "State identity": a layout the cartridge needs appends a profile-selected
//! chunk version). Every method forwards to the shared chip with the engine
//! attached, so the FM, SSG and ADPCM-A paths are the same code as on Neo Geo CD.
use super::{AdpcmB, Opnb, OpnbSnapshot, PcmBus, Stem, StemMask, Stems, YmClock};
use top_state::pod_struct;

/// The cartridge-board chip: the shared [`Opnb`] and its ADPCM-B voice.
#[derive(Clone, Copy)]
pub struct CartOpnb {
    chip: Opnb,
    adpcm_b: AdpcmB,
}

pod_struct!(CartOpnb { 1 => chip: Opnb, 2 => adpcm_b: AdpcmB });

impl CartOpnb {
    pub const PATH: [u8; 4] = Opnb::PATH;
    pub const CHUNK: [u8; 4] = Opnb::CHUNK;
    /// Version 1 is the Neo Geo CD chip. Version 2 adds the ADPCM-B voice.
    pub const VERSION: u16 = 2;

    /// Power on with a board's input clock.
    #[must_use]
    pub const fn power_on_with(clock: YmClock, at: u64) -> Self {
        Self {
            chip: Opnb::power_on_with(clock, at),
            adpcm_b: AdpcmB::RESET,
        }
    }

    /// The sound-only strobe resets every engine, ADPCM-B included (§1.3).
    pub fn reset_sound(&mut self) {
        self.chip.reset_sound();
        self.adpcm_b = AdpcmB::RESET;
    }

    #[must_use]
    pub const fn irq(&self) -> bool {
        self.chip.irq()
    }

    #[must_use]
    pub fn next(&self) -> u64 {
        self.chip.next()
    }

    /// The shared chip, read-only.
    #[must_use]
    pub const fn chip(&self) -> &Opnb {
        &self.chip
    }

    /// The ADPCM-B voice, read-only.
    #[must_use]
    pub const fn adpcm_b(&self) -> &AdpcmB {
        &self.adpcm_b
    }

    /// A port read. `$06` D7 is the ADPCM-B end flag.
    #[must_use]
    pub fn read(&self, port: u8) -> u8 {
        self.chip.read_with(port, Some(&self.adpcm_b))
    }

    /// A port strobe, applied after the device deadlines at the same tick.
    pub fn write(&mut self, port: u8, data: u8) {
        self.chip.write_with(port, data, Some(&mut self.adpcm_b));
    }

    /// Service the edges due at this tick on a board's input clock and buses.
    pub fn service_with<P: PcmBus + ?Sized>(&mut self, clock: YmClock, at: u64, pcm: &P) -> Stems {
        self.service_solo_with(clock, at, pcm, None)
    }

    /// Like [`CartOpnb::service_with`], but filter the mixed output to one
    /// stem. Chip state is bit-identical whatever the selection (§8.8).
    pub fn service_solo_with<P: PcmBus + ?Sized>(
        &mut self,
        clock: YmClock,
        at: u64,
        pcm: &P,
        solo: Option<Stem>,
    ) -> Stems {
        self.chip
            .service_inner(clock, at, pcm, solo, Some(&mut self.adpcm_b))
    }

    /// Service the chip once, returning both the full canonical [`Stems`] and
    /// a presentation-filtered [`Stems`] masked by `preview`. Chip state and
    /// canonical output are bit-identical to [`CartOpnb::service_with`].
    pub fn service_with_preview<P: PcmBus + ?Sized>(
        &mut self,
        clock: YmClock,
        at: u64,
        pcm: &P,
        preview: StemMask,
    ) -> (Stems, Stems) {
        self.chip
            .service_preview_inner(clock, at, pcm, preview, Some(&mut self.adpcm_b))
    }

    /// Read-only inspection snapshot of the cartridge chip, including ADPCM-B.
    #[must_use]
    pub fn inspect(&self) -> OpnbSnapshot {
        self.chip.inspect_with(Some(&self.adpcm_b))
    }

    /// Whether the continuation is consistent with a cut on a board's input clock.
    #[must_use]
    pub fn valid_at_with(&self, clock: YmClock, cut: u64) -> bool {
        self.chip.valid_at_with(clock, cut)
    }
}
