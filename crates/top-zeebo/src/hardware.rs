// SPDX-License-Identifier: MPL-2.0
//! Hardware inventory of the console (developer guide §2.1, §3.1, §3.1.1). Descriptive
//! data: the machine does not emulate these parts (crate header), but the debugger, the
//! integrity report and the guest-visible device information are built from it.

/// Baseband and application processor.
pub const CHIPSET: &str = "MSM7201A";
/// Radio transceiver.
pub const TRANSCEIVER: &str = "RTR6280";
/// Power management circuit.
pub const POWER_MANAGEMENT: &str = "PM7540";
/// Graphics core.
pub const GRAPHICS_CORE: &str = "Adreno 130";

/// Main RAM on the external bus, in bytes.
pub const MAIN_RAM_BYTES: u32 = 128 * 1024 * 1024;
/// Stacked RAM inside the chip package, in bytes.
pub const STACKED_RAM_BYTES: u32 = 32 * 1024 * 1024;
/// The three banks of the graphics core's local memory, in bytes.
pub const GPU_LOCAL_BANKS_BYTES: [u32; 3] = [128 * 1024, 64 * 1024, 64 * 1024];
/// Stacked RAM set aside for 3D by the described system software, in bytes.
pub const GPU_STACKED_SHARE_BYTES: u32 = 2 * 1024 * 1024;
/// Main RAM set aside for 3D by the described system software, in bytes.
pub const GPU_MAIN_SHARE_BYTES: u32 = 6 * 1024 * 1024;
/// NAND flash, in bytes.
pub const FLASH_BYTES: u64 = 1024 * 1024 * 1024;

/// USB host ports for accessories.
pub const USB_HOST_PORTS: usize = 3;

/// A processor of the chipset and what runs on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Processor {
    pub name: &'static str,
    pub role: &'static str,
    /// Whether the machine executes code for it. Only the application processor does: the
    /// others are behind the re-implemented interfaces (plan D1).
    pub executed: bool,
}

/// The processors of the chipset.
pub const PROCESSORS: [Processor; 4] = [
    Processor {
        name: "ARM11 application processor",
        role: "games, the graphics driver and display control",
        executed: true,
    },
    Processor {
        name: "QDSP5 application DSP",
        role: "audio decoding and synthesis; part of the 3D pipeline",
        executed: false,
    },
    Processor {
        name: "ARM9 modem processor",
        role: "the cellular modem",
        executed: false,
    },
    Processor {
        name: "QDSP4 modem DSP",
        role: "the cellular modem",
        executed: false,
    },
];

/// Audio formats the platform plays (developer guide §2.1, §9.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AudioFormat {
    /// Standard MIDI files, 72 voices in total.
    Midi,
    /// The vendor's multimedia container around MIDI and sampled audio.
    Pmd,
    Mp3,
    /// Linear PCM, mono or stereo.
    Pcm,
    /// IMA ADPCM at 8, 16 or 32 kHz, 4 bits per sample.
    ImaAdpcm,
    /// QCELP speech, fixed full rate.
    Qcelp,
}

impl AudioFormat {
    /// Whether the format takes one of the four sequenced slots (otherwise one of the four
    /// sampled slots; MP3 has its own restrictions, guide §9.2.1).
    #[must_use]
    pub const fn is_sequenced(self) -> bool {
        matches!(self, Self::Midi | Self::Pmd)
    }
}
