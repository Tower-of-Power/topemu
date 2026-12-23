// SPDX-License-Identifier: MPL-2.0
//! TIA presentation shared by the consoles that carry the chip: the Atari
//! 2600 and the Atari 7800. It owns the generated colour tables and the audio
//! view of the debugger, and depends on neither console's session.

// The assembly facade re-exports the `top-tia` view types under this path.
use top_core::a2600::{ChannelView, SoundView};
use top_host_api::{A2600Channel, A2600Sound};

pub(crate) mod palette_data;

/// Colour clocks between two output shifts of an audio channel: the
/// 228-clock period holds two.
const SHIFT_CLOCKS: u64 = 114;

/// The generated table of a television region, by TIA colour code.
pub(crate) const fn regional_rgb_palette(pal: bool) -> &'static [[u8; 3]; 128] {
    if pal {
        &palette_data::PAL
    } else {
        &palette_data::NTSC
    }
}

const fn channel(view: ChannelView) -> A2600Channel {
    A2600Channel {
        control: view.control,
        frequency: view.frequency,
        volume: view.volume,
        divider: view.divider,
        shift4: view.shift4,
        shift5: view.shift5,
        armed: view.armed,
        output: view.output,
    }
}

pub(crate) fn sound(view: &SoundView, ticks_per_second: u64, colour_ticks: u64) -> A2600Sound {
    A2600Sound {
        channels: view.channels.map(channel),
        phase: view.phase,
        stems: view.stems,
        shift_millihertz: ticks_per_second * 1000 / (colour_ticks * SHIFT_CLOCKS),
    }
}
