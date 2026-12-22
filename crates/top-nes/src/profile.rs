// SPDX-License-Identifier: MPL-2.0
//! Console profiles, power-on RAM fill policies, and boot configuration for `System<Nes>`
//! (ADR-0029 §1.2, `S-NES-SYS` §§2, 6, 7).

use top_apu::{ExpansionAudioRouting, NesMixerRevision};
use top_time::{NesTimebase, NesTimingProfile};

use top_cart::nes::board::NromPrgRamPolicy;

/// Retail and discrete clone console profiles frozen in ADR-0029 §1.2.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum NesConsoleProfile {
    /// NTSC NES front-loader (`RP2A03G` / `RP2C02G`, reset resets PPU).
    Nes001 = 0,
    /// NTSC NES top-loader (`RP2A03G` / `RP2C02G`, CPU-only reset).
    Nes101 = 1,
    /// RF Famicom `HVC-001` (`RP2A03G` / `RP2C02G`, hardwired pads, mic, CPU-only reset).
    FamicomRf = 2,
    /// AV Famicom `HVC-101` (`RP2A03G` / `RP2C02G`, detachable jacks, CPU-only reset).
    AvFamicom = 3,
    /// PAL NES front-loader (`RP2A07` / `RP2C07`, reset resets PPU).
    PalNes = 4,
    /// Dendy timing-only baseline (`UA6527P` ÷15 / `UA6538`, detachable I/O).
    Dendy = 5,
}

impl NesConsoleProfile {
    /// Decode a wire discriminant into a console profile.
    #[must_use]
    pub const fn from_u8(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::Nes001),
            1 => Some(Self::Nes101),
            2 => Some(Self::FamicomRf),
            3 => Some(Self::AvFamicom),
            4 => Some(Self::PalNes),
            5 => Some(Self::Dendy),
            _ => None,
        }
    }

    /// Regional timing profile for this console.
    #[must_use]
    pub const fn timing(self) -> NesTimingProfile {
        match self {
            Self::Nes001 | Self::Nes101 | Self::FamicomRf | Self::AvFamicom => {
                NesTimingProfile::Ntsc
            }
            Self::PalNes => NesTimingProfile::Pal,
            Self::Dendy => NesTimingProfile::Dendy,
        }
    }

    /// Profile-local half-master timebase.
    #[must_use]
    pub const fn timebase(self) -> NesTimebase {
        NesTimebase::new(self.timing())
    }

    /// Whether this console uses the PAL `RP2A07` CPU/APU profile.
    #[must_use]
    pub const fn is_pal_cpu(self) -> bool {
        matches!(self, Self::PalNes)
    }

    /// Whether pressing the console reset button also resets the PPU (`S-NES-SYS` §6).
    ///
    /// `Nes001` and `PalNes` wire reset to both CPU/APU and PPU; `Nes101`,
    /// `FamicomRf`, `AvFamicom`, and timing-only `Dendy` (`U-1103`) keep the PPU running.
    #[must_use]
    pub const fn reset_resets_ppu(self) -> bool {
        matches!(self, Self::Nes001 | Self::PalNes)
    }

    /// Open-bus mask for `$4016` reads (`S-NES-SYS` §2, ADR-0029 §1.2).
    #[must_use]
    pub const fn port1_open_bus_mask(self) -> u8 {
        match self {
            Self::Nes001 | Self::PalNes | Self::Dendy => 0xe0,
            Self::Nes101 => 0xe4,
            Self::FamicomRf | Self::AvFamicom => 0xf8,
        }
    }

    /// Open-bus mask for `$4017` reads (`S-NES-SYS` §2, ADR-0029 §1.2).
    #[must_use]
    pub const fn port2_open_bus_mask(self) -> u8 {
        let _ = self;
        0xe0
    }

    /// Whether hardwired controller 2 omits Select and Start (`FamicomRf`, `S-NES-SYS` §2).
    #[must_use]
    pub const fn pad2_lacks_select_start(self) -> bool {
        matches!(self, Self::FamicomRf)
    }

    /// Whether `$4016` bit 2 reflects the controller-2 microphone (`FamicomRf`).
    #[must_use]
    pub const fn has_pad2_mic(self) -> bool {
        matches!(self, Self::FamicomRf)
    }

    /// Whether this profile declares the Famicom DA-15 expansion connector.
    #[must_use]
    pub const fn has_famicom_expansion(self) -> bool {
        matches!(self, Self::FamicomRf | Self::AvFamicom)
    }

    /// Default expansion-audio return routing for this console profile
    /// (ADR-0029 §1.2, §5.2, `S-NES-EXP` §7).
    ///
    /// Stock Famicom models (`FamicomRf`, `AvFamicom`) route cartridge pins
    /// 45/46 into the console mixer; stock NES and baseline clone profiles
    /// default to no cartridge audio return unless explicitly overridden.
    #[must_use]
    pub const fn default_expansion_routing(self) -> ExpansionAudioRouting {
        match self {
            Self::FamicomRf | Self::AvFamicom => ExpansionAudioRouting::StockFamicomLoop,
            Self::Nes001 | Self::Nes101 | Self::PalNes | Self::Dendy => {
                ExpansionAudioRouting::StockNesNone
            }
        }
    }
}

/// Deterministic cold-boot RAM fill pattern (`S-NES-SYS` §6, `U-1147`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PowerOnRamPattern {
    /// Every byte initialized to `$00`.
    AllZero,
    /// Every byte initialized to `$FF`.
    AllFf,
    /// Alternating 4-byte runs of `$00` and `$FF` (`00 00 00 00 FF FF FF FF ...`).
    Alternating4Bytes,
    /// Deterministic `SplitMix64` byte stream derived solely from the recorded seed.
    DeterministicPattern(u64),
}

impl PowerOnRamPattern {
    /// Fill `buf` deterministically with zero external entropy.
    pub fn fill(self, buf: &mut [u8]) {
        match self {
            Self::AllZero => buf.fill(0x00),
            Self::AllFf => buf.fill(0xff),
            Self::Alternating4Bytes => {
                for (index, byte) in buf.iter_mut().enumerate() {
                    *byte = if (index & 4) == 0 { 0x00 } else { 0xff };
                }
            }
            Self::DeterministicPattern(seed) => {
                let mut state = seed;
                let mut chunks = buf.chunks_exact_mut(8);
                for chunk in &mut chunks {
                    let word = splitmix64(&mut state).to_le_bytes();
                    chunk.copy_from_slice(&word);
                }
                let rem = chunks.into_remainder();
                if !rem.is_empty() {
                    let word = splitmix64(&mut state).to_le_bytes();
                    rem.copy_from_slice(&word[..rem.len()]);
                }
            }
        }
    }

    /// Stable identity encoding for machine fingerprints.
    #[must_use]
    pub const fn identity_bytes(self) -> [u8; 9] {
        match self {
            Self::AllZero => [0, 0, 0, 0, 0, 0, 0, 0, 0],
            Self::AllFf => [1, 0, 0, 0, 0, 0, 0, 0, 0],
            Self::Alternating4Bytes => [2, 0, 0, 0, 0, 0, 0, 0, 0],
            Self::DeterministicPattern(seed) => {
                let b = seed.to_le_bytes();
                [3, b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]
            }
        }
    }
}

const fn splitmix64(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// Immutable boot configuration for constructing `System<Nes>`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NesConfig {
    /// Physical console and regional timing profile.
    pub profile: NesConsoleProfile,
    /// Cold-boot WRAM initialization policy (preserved across warm reset).
    pub ram_pattern: PowerOnRamPattern,
    /// Initial APU GET/PUT phase (`false` = starts on GET / even cycle, `true` = PUT / odd).
    pub initial_put_phase: bool,
    /// Initial PPU dot alignment offset in half-master ticks (`0..ppu_dot_ticks`).
    pub initial_ppu_alignment: u8,
    /// Optional `$6000–$7FFF` PRG-RAM policy for NROM carts.
    pub nrom_prg_ram: NromPrgRamPolicy,
    /// Console expansion-audio return routing profile (ADR-0029 §1.2, §5.2).
    pub expansion_routing: ExpansionAudioRouting,
    /// Canonical integer mixer revision bound into machine identity (ADR-0029 §5.2, §7.1).
    pub mixer_revision: NesMixerRevision,
    /// Reserve the DA-15 connection for the Family BASIC keyboard and recorder.
    pub family_basic: bool,
}

impl NesConfig {
    /// Construct a deterministic baseline configuration for `profile`.
    #[must_use]
    pub const fn new(profile: NesConsoleProfile) -> Self {
        Self {
            profile,
            ram_pattern: PowerOnRamPattern::AllZero,
            initial_put_phase: false,
            initial_ppu_alignment: 0,
            nrom_prg_ram: NromPrgRamPolicy::HeaderOnly,
            expansion_routing: profile.default_expansion_routing(),
            mixer_revision: NesMixerRevision::V1,
            family_basic: false,
        }
    }

    /// Stock NTSC `NES-001` baseline configuration.
    #[must_use]
    pub const fn ntsc() -> Self {
        Self::new(NesConsoleProfile::Nes001)
    }

    /// Stock PAL `NES-001` baseline configuration.
    #[must_use]
    pub const fn pal() -> Self {
        Self::new(NesConsoleProfile::PalNes)
    }

    /// Timing-only Dendy (`UA6527P` ÷15 / `UA6538`) baseline configuration.
    #[must_use]
    pub const fn dendy() -> Self {
        Self::new(NesConsoleProfile::Dendy)
    }

    /// Return a copy of this configuration with an explicit expansion-audio
    /// routing profile (such as `Nes001ExpAudioMod` or `AdapterPassthrough`).
    #[must_use]
    pub const fn with_expansion_routing(self, expansion_routing: ExpansionAudioRouting) -> Self {
        Self {
            profile: self.profile,
            ram_pattern: self.ram_pattern,
            initial_put_phase: self.initial_put_phase,
            initial_ppu_alignment: self.initial_ppu_alignment,
            nrom_prg_ram: self.nrom_prg_ram,
            expansion_routing,
            mixer_revision: self.mixer_revision,
            family_basic: self.family_basic,
        }
    }

    /// Return a copy of this configuration pinned to an explicit canonical mixer revision.
    #[must_use]
    pub const fn with_mixer_revision(self, mixer_revision: NesMixerRevision) -> Self {
        Self {
            profile: self.profile,
            ram_pattern: self.ram_pattern,
            initial_put_phase: self.initial_put_phase,
            initial_ppu_alignment: self.initial_ppu_alignment,
            nrom_prg_ram: self.nrom_prg_ram,
            expansion_routing: self.expansion_routing,
            mixer_revision,
            family_basic: self.family_basic,
        }
    }

    /// Stable base console identity (ADR-0029 §7.1). The optional DA-15
    /// peripheral and its media are bound separately by the boot identity.
    #[must_use]
    #[allow(
        clippy::cast_lossless,
        reason = "const fn bool-to-u8 widening for stable identity encoding"
    )]
    pub const fn identity_bytes(self) -> [u8; 15] {
        let ram = self.ram_pattern.identity_bytes();
        [
            self.profile as u8,
            self.initial_put_phase as u8,
            self.initial_ppu_alignment,
            self.nrom_prg_ram as u8,
            self.expansion_routing.wire_id(),
            self.mixer_revision.wire_id(),
            ram[0],
            ram[1],
            ram[2],
            ram[3],
            ram[4],
            ram[5],
            ram[6],
            ram[7],
            ram[8],
        ]
    }

    /// Validate configuration invariants before power-on.
    #[must_use]
    pub const fn valid(self) -> bool {
        #[allow(clippy::cast_lossless)]
        let alignment = self.initial_ppu_alignment as u64;
        alignment < self.profile.timebase().ppu_dot_ticks()
            && (!self.family_basic || self.profile.has_famicom_expansion())
    }
}
