// SPDX-License-Identifier: MPL-2.0
//! # FM Towns Marty video inspection (DBG3)
//!
//! The television field, display controller, output and sprite engine are
//! sampled at the last board tick of the cut (tick zero at power-on). No
//! port is selected, no line is rendered and no transfer advances.
//!
//! # Register map
//!
//! | Ports | Contents |
//! |---|---|
//! | `0440h`, `0442h`–`0443h` | CRTC index and 32 words, including live FR high |
//! | `0448h`, `044Ah` | Output index and four bytes |
//! | `044Ch` | Digital palette write latch, sprite busy and drawing half |
//! | `0450h`, `0452h` | Sprite index and data |
//! | `0458h`, `045Ah`–`045Bh` | VRAM write mask selector and selected word |
//! | `FD90h`–`FD96h`, `FD98h`–`FD9Fh` | Colour index, blue, red, green and digital palette |
//! | `FDA0h` | Layer enables on write, television syncs on read |
//! | `FF82h` | FM-R plane mask and display half of page zero |
//!
//! # Behaviour and quirks
//!
//! 1. Keep the written FR word separate from its live high byte. The syncs
//!    continue even with the picture stopped. Line timing and fetch origins
//!    can differ from the programmed registers until the next field. Report
//!    the controller's clipped windows independently of the output enables.
//!    Official register layout \[1], single-source (FMT and Geartowns) \[2]\[3].
//! 2. Output control selects the formats even for a hidden layer. Only the
//!    front layer in a two-layer mode treats pixels as transparent. Use the
//!    same component expansion as the renderer for all three analogue banks.
//!    The digital bank is separate. A debugger read preserves its write flag.
//!    Single-source (Geartowns) for mode selection, consensus for palettes,
//!    enables, halves and priority \[2]\[3].
//! 3. Sprite RAM holds 1024 four-word entries. Use the engine's nine-bit
//!    coordinates with optional offsets applied. A transfer keeps its first
//!    index and can hold a different entry from the one now in RAM. Register
//!    6 reads its half selector in bit 4. Official layout \[1], consensus for
//!    addressing, single-source (Geartowns) for latching and (FMT) for the
//!    selector \[2]\[4].
//!
//! # Known unknowns
//!
//! - U-4704 and U-4705 cover high-rate placement and exact dot clocks.
//! - U-4742 and U-4744 cover register 6 bit 3 and the FM-R page wrap.
//! - U-4747–U-4749 cover sprite latching, direct patterns and bus sharing.
//!
//! # References
//!
//! 1. Chiba N., *FM TOWNS Technical Databook*, 3rd revised ed., ASCII, 1994,
//!    pp. 85–150, 155–162. <https://archive.org/details/3FmTowns>
//! 2. Console research, `docs/research/marty/README.md:227–292,484–493`.
//! 3. Display and palette specification, `crates/top-marty/src/lib.rs:136–142,173–236,334–342`.
//! 4. Sprite specification, `crates/top-marty/src/lib.rs:313–328,357–377`.

use top_core::marty::{
    Machine,
    debug::{Format, VideoPeek},
};
use top_host_api::{
    DebugError, MartyFieldTiming, MartyLayerView, MartyPalettesView, MartyPixelFormat,
    MartyPosition, MartySpriteEngineView, MartySpriteTransferView, MartySpriteView, MartyVideoView,
    MartyWindow,
};

pub(super) fn snapshot(machine: &Machine) -> MartyVideoView {
    let video = machine.peek_video();
    let crtc = video.crtc;
    let (output, layer_enable) = video.output.registers();
    let (plane_mask, page_zero_half) = video.planes.display();
    let formats = video.output.formats();
    let halves = [page_zero_half, video.sprites.shown_half()];
    MartyVideoView {
        board_tick: video.now,
        field: video.beam.field,
        field_clock: video.beam.clock,
        sync_status: video.beam.sync_status(),
        crtc_index: crtc.read(0x0440, video.now),
        crtc: *crtc.registers(),
        fr_status: crtc.status(video.now),
        started: crtc.started(),
        interlaced: crtc.interlaced(),
        timing: crtc
            .field_timing()
            .map(|(clocks_per_line, dot_clock, odd)| MartyFieldTiming {
                clocks_per_line,
                dot_clock,
                odd,
            }),
        position: crtc.position(video.now).map(|p| MartyPosition {
            half_line: p.half_line,
            clock: p.clock,
        }),
        output_index: video.output.read(0x0448),
        output,
        layer_enable,
        front_layer: video.output.two_layers().then_some(output[1] & 1),
        layers: [0, 1].map(|i| layer(&video, i, formats[i], halves[i])),
        plane_mask,
        mask_index: video.mask.read_port(0x0458),
        write_mask: video.mask.bytes(),
        status: machine.peek_port(0x044c),
        sprites: engine(&video),
    }
}

fn layer(
    video: &VideoPeek<'_>,
    i: usize,
    format: Option<Format>,
    second_half: bool,
) -> MartyLayerView {
    let crtc = video.crtc;
    let registers = crtc.registers();
    let (start_address, fetch_clock) = crtc.fetch_origin(i);
    let zoom = registers[0x1b].to_le_bytes()[i];
    MartyLayerView {
        format: format.map(|f| match f {
            Format::Four => MartyPixelFormat::Indexed4,
            Format::Eight => MartyPixelFormat::Indexed8,
            Format::Sixteen => MartyPixelFormat::Direct16,
        }),
        enabled: video.output.layer(i).is_some(),
        window: crtc.window(i).map(|w| MartyWindow {
            left: w.left,
            right: w.right,
            top: w.top,
            bottom: w.bottom,
        }),
        start_address,
        fetch_clock,
        field_offset: registers[0x13 + 4 * i],
        line_offset: registers[0x14 + 4 * i],
        zoom: [(zoom & 15) + 1, (zoom >> 4) + 1],
        carry: registers[0x1c] & (0x10 << i) != 0,
        second_half,
    }
}

pub(super) fn palettes(machine: &Machine) -> MartyPalettesView {
    let output = machine.peek_video().output;
    let (registers, _) = output.registers();
    MartyPalettesView {
        selector: registers[1] >> 4 & 3,
        index: output.read(0xfd90),
        layers: output.layer_palettes(),
        whole: output.whole_palette(),
        digital: output.digital_palette(),
        digital_written: output.digital_written(),
    }
}

fn engine(video: &VideoPeek<'_>) -> MartySpriteEngineView {
    let sprites = video.sprites;
    MartySpriteEngineView {
        index: sprites.read(0x0450),
        registers: sprites.registers(),
        work_half: sprites.status() & 1 != 0,
        transfer: sprites
            .transfer_with_limit(video.sprite_limit_off)
            .map(|t| MartySpriteTransferView {
                first: t.first,
                elapsed: t.elapsed,
                held: t.held,
                entry: t.entry.map(|(index, words)| entry(index, words)),
            }),
    }
}

fn entry(index: u16, [x, y, attributes, colour]: [u16; 4]) -> MartySpriteView {
    MartySpriteView {
        index,
        x,
        y,
        attributes,
        colour,
    }
}

pub(super) fn sprite(machine: &Machine, index: u16) -> Result<MartySpriteView, DebugError> {
    let words = machine
        .peek_video()
        .sprites
        .peek_entry(machine.sprite_ram(), index)
        .ok_or(DebugError::InvalidTarget)?;
    Ok(entry(index, words))
}
