// SPDX-License-Identifier: MPL-2.0
//! # FM Towns Marty sound inspection (DBG4)
//!
//! Sample the board at the last tick of the cut, including inside an OUT
//! instruction. Read the chips where a port would hide a register or change
//! a latch. The probe never runs a slot, fetches a sample or changes banks.
//!
//! # Register map
//!
//! | Address | Contents |
//! |---|---|
//! | `04D5h`, `04ECh` | PCM and FM gates, final output control |
//! | `04D8h`, `04DAh`, `04DCh`, `04DEh` | YM3438 address/data pairs, status on read |
//! | `04E0h`–`04E3h` | Two MB87078 data/control pairs |
//! | `04E7h`, `04E8h` | Converter queue head and presence flag |
//! | `04E9h`–`04EBh` | IRQ 13 sources, PCM mask and sticky flags |
//! | `04F0h`–`04F8h` | PCM voice registers, global control and channel disables |
//! | `F80000h`–`F80FFFh` | Physical window into one of sixteen wave banks |
//!
//! # Behaviour and quirks
//!
//! 1. Only a guest read of `04D8h` refreshes the other three status ports
//!    (single-source, FMT). Show live and retained readback independently.
//!    A write can still be waiting for its slot. Use the same committed
//!    operator order and split pitches as the OPN2 debugger \[1]–\[3].
//! 2. PCM channel and bank selections persist independently (consensus).
//!    The channel enable is active low and survives a global stop. The
//!    raw RAM view includes the byte at each 16.11 cursor (official layout),
//!    even when the CPU window reads all ones (single-source, Geartowns).
//!    Keep loop markers visible without following them \[1]\[2]\[4].
//! 3. Leaving a 4 KiB block can raise the flag of its 8 KiB region. Reading
//!    the flags clears them, changing the mask does not. FM and PCM share
//!    IRQ 13 (official). Neither depends on opening a mixer gate (single-source,
//!    Geartowns). A peek also leaves the converter queue intact \[1]\[2].
//! 4. Each volume retains four independent codes and switch sets (official).
//!    Use the chip's effective gain, including mute and fixed attenuation.
//!    Only the second volume's first two channels control CD playback.
//!    FM and PCM bypass both volumes (consensus) \[2]\[5].
//!
//! # Known unknowns
//!
//! U-4706 and U-4707 cover the PCM part and mix levels. U-4739, U-4740
//! and U-4741 cover FM busy timing, volume switches and converter limits.
//!
//! # References
//!
//! 1. Console research, `docs/research/marty/README.md:141–148,293–306,484–493`.
//! 2. Sound ports and wiring, `crates/top-marty/src/lib.rs:263–312`.
//! 3. OPN2 register and slot specification, `crates/top-opn2/src/lib.rs:32–65,128–218`.
//! 4. PCM registers and block boundaries, `crates/top-audio/src/rf5c68.rs:6–57`.
//! 5. Volume latches and gain priority, `crates/top-mb87078/src/lib.rs:21–83`.

use top_core::marty::Machine;
use top_host_api::{MartyPcmChannelView, MartyPcmView, MartySoundView, MartyVolumeView};

use crate::debug::opn2_view;

pub(super) fn snapshot(machine: &Machine) -> MartySoundView {
    let sound = machine.peek_sound();
    let fm = sound.fm.chip();
    let pcm = sound.pcm.chip();
    let wave = machine.wave_ram();
    MartySoundView {
        board_tick: sound.now,
        fm: opn2_view(fm),
        fm_address: fm.state().host.selected,
        fm_lfo: fm.state().lfo_reg,
        fm_status: sound.fm.peek(0x04d8),
        fm_latched_status: sound.fm.peek(0x04da),
        pcm: MartyPcmView {
            running: pcm.on(),
            selected_channel: pcm.selected_channel(),
            wave_bank: pcm.wave_bank(),
            interrupt_mask: sound.pcm.peek(0x04ea),
            interrupt_flags: sound.pcm.peek(0x04eb),
            channels: core::array::from_fn(|index| {
                let c = pcm.channels()[index];
                MartyPcmChannelView {
                    enabled: pcm.channel_off() & (1 << index) == 0,
                    envelope: c.env,
                    pan: [c.pan & 15, c.pan >> 4],
                    step: c.fd,
                    loop_address: c.ls,
                    start_page: c.st,
                    cursor: c.addr,
                    wave_byte: wave[(c.addr >> 11) as usize],
                }
            }),
        },
        irq_cause: machine.peek_port(0x04e9),
        source_gates: machine.peek_port(0x04d5),
        output_control: machine.peek_port(0x04ec),
        converter_sample: (machine.peek_port(0x04e8) & 1 != 0).then(|| machine.peek_port(0x04e7)),
        volumes: sound.volumes.map(|volume| MartyVolumeView {
            selected_channel: volume.state.select,
            codes: volume.state.code,
            switches: volume.state.switches,
            gains: volume.gains,
        }),
    }
}
