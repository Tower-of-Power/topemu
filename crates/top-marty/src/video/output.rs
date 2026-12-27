// SPDX-License-Identifier: MPL-2.0
//! Output control and palettes \[1, section 7.2] (quirks 34-36): ports `0448h`
//! and `044Ah`, `FD90h`-`FD9Fh`, writes of `FDA0h`, and bit 7 of `044Ch`. Also
//! the readback of registers, ports `FDA2h` and `FDA4h` (quirk 74).
//!
//! Output control selects the format of the two layers and which one is in
//! front, and turns the pixels of a line into colours.

use top_state::{Pod, StateError};

use super::layer::{Format, Row, VRAM_SIZE, View};

/// Red in bits 23-16, green in 15-8, blue in 7-0.
pub type Colour = u32;

const BLACK: Colour = 0;

/// Pixels that one step of [`Output::compose`] reads.
const STEP: usize = 256;

/// The palette that the palette ports reach.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Bank {
    /// 16 colours of layer 0 or 1.
    Sixteen(usize),
    Whole,
}

/// The registers and the palettes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Output {
    /// Register that port `044Ah` reaches.
    #[id(1)]
    index: u8,
    #[id(2)]
    registers: [u8; 4],
    /// Port `FDA0h`.
    #[id(3)]
    enable: u8,
    /// Port `FD90h`: the colour that the component ports reach.
    #[id(4)]
    colour: u8,
    /// Blue, red and green of each colour, in the order of the ports. The low
    /// half of a component is zero.
    #[id(5)]
    sixteen: [[[u8; 3]; 16]; 2],
    #[id(6)]
    whole: [[u8; 3]; 256],
    /// Digital palette of the FM-R. It changes no picture.
    #[id(7)]
    digital: [u8; 8],
    /// The digital palette was written since the last read of `044Ch`.
    #[id(8)]
    digital_written: bool,
    /// Port `FDA4h` bit 0.
    #[id(9)]
    readback: bool,
}

impl Default for Output {
    fn default() -> Self {
        Self {
            index: 0,
            registers: [0; 4],
            enable: 0,
            colour: 0,
            sixteen: [[[0; 3]; 16]; 2],
            whole: [[0; 3]; 256],
            digital: [0; 8],
            digital_written: false,
            readback: false,
        }
    }
}

impl Output {
    /// All output registers and the byte written to `FDA0h`.
    #[must_use]
    pub const fn registers(&self) -> ([u8; 4], u8) {
        (self.registers, self.enable)
    }

    /// Both layer palettes in display colours, independent of the port index.
    #[must_use]
    pub fn layer_palettes(&self) -> [[Colour; 16]; 2] {
        [0, 1].map(|layer| core::array::from_fn(|i| self.colour(layer, Format::Four, i as u16)))
    }

    /// The one-layer palette in display colours.
    #[must_use]
    pub fn whole_palette(&self) -> [Colour; 256] {
        core::array::from_fn(|i| self.colour(0, Format::Eight, i as u16))
    }

    /// FM-R palette nibbles in port order.
    #[must_use]
    pub const fn digital_palette(&self) -> [u8; 8] {
        self.digital
    }

    /// Read a port.
    #[must_use]
    pub fn read(&self, port: u16) -> u8 {
        match port {
            0x0448 => self.index,
            0x044a => self.registers[usize::from(self.index & 3)],
            0xfd90 => self.colour,
            0xfd92 | 0xfd94 | 0xfd96 => {
                let colour = usize::from(self.colour);
                let components = match self.bank() {
                    Bank::Sixteen(layer) => self.sixteen[layer][colour & 0x0f],
                    Bank::Whole => self.whole[colour],
                };
                components[component(port)]
            }
            0xfd98..=0xfd9f => self.digital[usize::from(port & 7)],
            0xfda2 if self.readback => self.enable & 0x0f,
            0xfda4 => u8::from(self.readback),
            _ => 0xff,
        }
    }

    /// Write a port.
    pub fn write(&mut self, port: u16, value: u8) {
        match port {
            0x0448 => self.index = value & 3,
            0x044a => self.registers[usize::from(self.index & 3)] = value,
            0xfd90 => self.colour = value,
            0xfd92 | 0xfd94 | 0xfd96 => {
                let colour = usize::from(self.colour);
                let component = component(port);
                match self.bank() {
                    Bank::Sixteen(layer) => {
                        self.sixteen[layer][colour & 0x0f][component] = value & 0xf0;
                    }
                    Bank::Whole => self.whole[colour][component] = value,
                }
            }
            0xfd98..=0xfd9f => {
                self.digital[usize::from(port & 7)] = value & 0x0f;
                self.digital_written = true;
            }
            0xfda0 => self.enable = value,
            0xfda4 => self.readback = value & 1 != 0,
            _ => {}
        }
    }

    /// Whether registers that only take writes can be read. The FM-R registers
    /// of [`Planes`](super::planes::Planes) and
    /// [`Memory`](crate::memory::Memory) need it. U-4751.
    #[must_use]
    pub const fn readback(&self) -> bool {
        self.readback
    }

    /// Read bit 7 of port `044Ch` without clearing it.
    #[must_use]
    pub const fn digital_written(&self) -> bool {
        self.digital_written
    }

    /// Bit 7 of port `044Ch`: whether the digital palette was written since the
    /// last call.
    pub fn take_digital_written(&mut self) -> bool {
        core::mem::take(&mut self.digital_written)
    }

    const fn bank(&self) -> Bank {
        match self.registers[1] >> 4 & 3 {
            0 => Bank::Sixteen(0),
            2 => Bank::Sixteen(1),
            _ => Bank::Whole,
        }
    }

    /// Whether video memory is split between two layers.
    #[must_use]
    pub const fn two_layers(&self) -> bool {
        self.registers[0] & 0x10 != 0
    }

    /// What layer 0 or 1 reads. None if it is off.
    #[must_use]
    pub const fn layer(&self, layer: usize) -> Option<(View, Format)> {
        let layer = layer & 1;
        // Port FDA0h has two bits for each layer, and one of them is enough.
        if self.enable & 0x0c >> (2 * layer) == 0 {
            return None;
        }
        self.selected(layer)
    }

    /// Formats that output control selects, also for a layer that port `FDA0h`
    /// hides. Goes to [`Crtc::next_fetch`](super::crtc::Crtc::next_fetch).
    #[must_use]
    pub fn formats(&self) -> [Option<Format>; 2] {
        [0, 1].map(|layer| self.selected(layer).map(|(_, format)| format))
    }

    const fn selected(&self, layer: usize) -> Option<(View, Format)> {
        if self.two_layers() {
            let format = match self.registers[0] >> (2 * layer) & 3 {
                1 => Format::Four,
                3 => Format::Sixteen,
                _ => return None,
            };
            return Some((View::Page(layer as u8), format));
        }
        match (layer, self.registers[0] & 0x0f) {
            (0, 0x0a) => Some((View::Whole, Format::Eight)),
            (0, 0x0f) => Some((View::Whole, Format::Sixteen)),
            _ => None,
        }
    }

    /// Colours of a line from clock `from` on, one for each clock. `rows` is what
    /// the display controller shows of each layer. A clock without a layer is
    /// black.
    pub fn compose(
        &self,
        vram: &[u8; VRAM_SIZE],
        rows: &[Option<Row>; 2],
        from: u32,
        colours: &mut [Colour],
    ) {
        colours.fill(BLACK);
        // The layer behind is opaque, and so is the only one.
        let front = if self.two_layers() {
            usize::from(self.registers[1] & 1)
        } else {
            1
        };
        for (layer, opaque) in [(front ^ 1, true), (front, false)] {
            if let Some(row) = &rows[layer] {
                self.draw(vram, layer, row, opaque, from, colours);
            }
        }
    }

    fn draw(
        &self,
        vram: &[u8; VRAM_SIZE],
        layer: usize,
        row: &Row,
        opaque: bool,
        from: u32,
        colours: &mut [Colour],
    ) {
        let mut pixels = [0; STEP];
        let end = from.saturating_add(colours.len() as u32);
        let mut rest = row.cut(from, end);
        while let Some(row) = rest {
            let pixels = &mut pixels[..row.count().min(STEP)];
            row.read(vram, pixels);
            let mut clock = row.left;
            for &pixel in &*pixels {
                let next = clock + (row.zoom - row.phase_at(clock)).min(row.right - clock);
                if opaque || !row.format.is_transparent(pixel) {
                    let colour = self.colour(layer, row.format, pixel);
                    colours[(clock - from) as usize..(next - from) as usize].fill(colour);
                }
                clock = next;
            }
            rest = row.cut(clock, end);
        }
    }

    /// Colour of a pixel. A component of four or five bits repeats its upper
    /// bits below them, ADR-0055.
    const fn colour(&self, layer: usize, format: Format, pixel: u16) -> Colour {
        let [blue, red, green] = match format {
            Format::Four => {
                let [blue, red, green] = self.sixteen[layer & 1][(pixel & 0x0f) as usize];
                [blue | blue >> 4, red | red >> 4, green | green >> 4]
            }
            Format::Eight => self.whole[(pixel & 0xff) as usize],
            Format::Sixteen => [widen(pixel), widen(pixel >> 5), widen(pixel >> 10)],
        };
        (red as u32) << 16 | (green as u32) << 8 | blue as u32
    }

    /// Check a loaded state.
    ///
    /// # Errors
    /// No sequence of accesses leads to the state.
    pub fn validate(&self) -> Result<(), StateError> {
        let sixteen = self.sixteen.iter().flatten().flatten();
        if self.index < 4
            && sixteen
                .copied()
                .all(|component| component == component & 0xf0)
            && self.digital.iter().all(|&colour| colour < 0x10)
        {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }
}

/// Component that a palette port reaches: blue, red, green.
const fn component(port: u16) -> usize {
    (port as usize & 7) / 2 - 1
}

/// Eight bits from the lowest five.
const fn widen(component: u16) -> u8 {
    let component = component as u8 & 0x1f;
    component << 3 | component >> 2
}

#[cfg(test)]
mod tests;
