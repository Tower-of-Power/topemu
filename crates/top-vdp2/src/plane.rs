// SPDX-License-Identifier: MPL-2.0
//! The normal scroll planes NBG0 to NBG3: settings, addresses and the dots of
//! one line. The rules and their sources are in the crate header, quirks 1
//! and 10 to 15. Rotation cells share the name and character decoders.

mod rotation;

use super::{Colour, PlaneAccess, Registers, VRAM_BYTES, Vdp2, latch::fixed, reg};

/// Colour format of a plane, CHCTLA and CHCTLB. Official \[1] pp. 53 and 60.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Format {
    /// 4 bits per dot and a palette number of 7 bits.
    Palette16,
    /// 8 bits per dot and a palette number of 3 bits.
    Palette256,
    /// 16 bits per dot, 11 used.
    Palette2048,
    /// 16 bits per dot: opaque bit and a 15-bit colour.
    Rgb555,
    /// 32 bits per dot: opaque bit and a 24-bit colour.
    Rgb888,
}

impl Format {
    const fn from_code(code: u16) -> Self {
        match code {
            0 => Self::Palette16,
            1 => Self::Palette256,
            2 => Self::Palette2048,
            3 => Self::Rgb555,
            // 5 to 7 are not allowed. Reading of \[3]: they act as 4.
            _ => Self::Rgb888,
        }
    }

    /// Bits per dot in VRAM.
    #[must_use]
    pub const fn bits(self) -> u32 {
        match self {
            Self::Palette16 => 4,
            Self::Palette256 => 8,
            Self::Palette2048 | Self::Rgb555 => 16,
            Self::Rgb888 => 32,
        }
    }

    /// Character slots without reduction. Official \[1] p. 34, table 3.3.
    #[must_use]
    pub const fn slots(self) -> usize {
        match self {
            Self::Palette16 => 1,
            Self::Palette256 => 2,
            Self::Palette2048 | Self::Rgb555 => 4,
            Self::Rgb888 => 8,
        }
    }

    /// The dot holds a colour and not a colour RAM entry.
    #[must_use]
    pub const fn direct(self) -> bool {
        matches!(self, Self::Rgb555 | Self::Rgb888)
    }
}

/// One entry of a pattern name table with the supplement bits applied.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is a bit of the hardware word"
)]
pub struct Pattern {
    /// Character number, in units of 32 bytes.
    pub character: u16,
    /// Palette number, 7 bits.
    pub palette: u16,
    pub flip_vertical: bool,
    pub flip_horizontal: bool,
    pub special_priority: bool,
    pub special_colour: bool,
}

/// One dot of a scroll plane before the priority rules.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PlaneDot {
    pub colour: Colour,
    /// The dot is not transparent.
    pub opaque: bool,
    /// Special priority bit of the pattern name or the bitmap.
    pub special_priority: bool,
    /// Special colour calculation bit of the pattern name or the bitmap.
    pub special_colour: bool,
    /// Low four bits of the dot colour code; 0 for direct colours.
    pub code: u8,
}

/// The cell settings of a plane.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is a bit of the hardware word"
)]
struct Cells {
    /// Pattern names are one word long.
    one_word: bool,
    /// Characters are 2 x 2 cells.
    large: bool,
    /// Character number supplement mode 1: 12 bits and no flip.
    long_number: bool,
    /// Supplement bits, `PNCNx` bits 9..0.
    supplement: u16,
    /// A plane is two pages wide, two pages high.
    wide: bool,
    tall: bool,
}

impl Cells {
    fn pattern_row(self, pattern: Pattern, format: Format, [x, y]: [u32; 2]) -> (u32, Pattern) {
        let bits = format.bits();
        let mut character = u32::from(pattern.character);
        if self.large {
            let right = ((x / 8) & 1) ^ u32::from(pattern.flip_horizontal);
            let below = ((y / 8) & 1) ^ u32::from(pattern.flip_vertical);
            character += (below * 2 + right) * (bits / 4);
        }
        let row = if pattern.flip_vertical {
            7 - y % 8
        } else {
            y % 8
        };
        (character * 32 + row * bits, pattern)
    }

    /// Bytes of one page of 64 x 64 cells. Official \[1] p. 64, table 4.4.
    const fn page_bytes(self) -> u32 {
        0x4000 >> (self.one_word as u32) >> (2 * self.large as u32)
    }

    /// Byte address of the pattern name for the dot at `x`, `y`, given the
    /// nine bits of the map registers of its plane. Official \[1] pp. 64 to 83.
    fn name_address(self, map: u32, x: u32, y: u32) -> u32 {
        let page_bytes = self.page_bytes();
        let ignored = u32::from(self.wide) | u32::from(self.tall) << 1;
        let page = (x / 512) & u32::from(self.wide) | ((y / 512) & u32::from(self.tall)) << 1;
        let size = if self.large { 16 } else { 8 };
        let index = (y % 512) / size * (512 / size) + (x % 512) / size;
        let entry_bytes = if self.one_word { 2 } else { 4 };
        ((map & !ignored) + page) * page_bytes + index * entry_bytes
    }

    /// Decode a pattern name. Official \[1] pp. 69 to 73.
    fn decode(self, first: u16, second: u16, format: Format) -> Pattern {
        if !self.one_word {
            return Pattern {
                character: second & 0x7FFF,
                palette: first & 0x7F,
                flip_vertical: first & 0x8000 != 0,
                flip_horizontal: first & 0x4000 != 0,
                special_priority: first & 0x2000 != 0,
                special_colour: first & 0x1000 != 0,
            };
        }
        let supplement = self.supplement;
        let palette = if matches!(format, Format::Palette16) {
            first >> 12 | (supplement >> 5 & 7) << 4
        } else {
            (first >> 12 & 7) << 4
        };
        let character = match (self.large, self.long_number) {
            (false, false) => first & 0x3FF | (supplement & 0x1F) << 10,
            (false, true) => first & 0xFFF | (supplement & 0x1C) << 10,
            (true, false) => (first & 0x3FF) << 2 | (supplement & 0x1C) << 10 | supplement & 3,
            (true, true) => (first & 0xFFF) << 2 | (supplement & 0x10) << 10 | supplement & 3,
        };
        Pattern {
            character,
            palette,
            flip_vertical: !self.long_number && first & 0x800 != 0,
            flip_horizontal: !self.long_number && first & 0x400 != 0,
            special_priority: supplement & 0x200 != 0,
            special_colour: supplement & 0x100 != 0,
        }
    }
}

impl Registers {
    /// Colour format of normal plane `plane` or RBG0 (4).
    #[must_use]
    pub const fn format(&self, plane: u8) -> Format {
        Format::from_code(match plane {
            0 => self.get(reg::CHCTLA) >> 4 & 7,
            1 => self.get(reg::CHCTLA) >> 12 & 3,
            2 => self.get(reg::CHCTLB) >> 1 & 1,
            4 => self.get(reg::CHCTLB) >> 12 & 7,
            _ => self.get(reg::CHCTLB) >> 5 & 1,
        })
    }

    /// Width and height of the bitmap of a plane, or `None` for a cell plane.
    /// Official \[1] p. 62.
    #[must_use]
    pub const fn bitmap(&self, plane: u8) -> Option<(u32, u32)> {
        let control = match plane {
            0 | 1 => self.get(reg::CHCTLA) >> (8 * plane),
            4 => self.get(reg::CHCTLB) >> 8 & 7,
            _ => return None,
        };
        if control & 2 == 0 {
            return None;
        }
        Some((
            if control & 8 == 0 { 512 } else { 1024 },
            if control & 4 == 0 { 256 } else { 512 },
        ))
    }

    fn cells(&self, plane: u8, size_shift: u8) -> Cells {
        let names = self.get(reg::PNCN0 + 2 * u32::from(plane));
        let size = self.get(reg::PLSZ) >> size_shift;
        let large = match plane {
            0 | 1 => self.get(reg::CHCTLA) >> (8 * plane),
            _ => self.get(reg::CHCTLB) >> (4 * (plane - 2)),
        };
        Cells {
            one_word: names & 0x8000 != 0,
            large: large & 1 != 0,
            long_number: names & 0x4000 != 0,
            supplement: names & 0x3FF,
            wide: size & 1 != 0,
            tall: size & 2 != 0,
        }
    }

    /// Map offset bits of a plane, MPOFN.
    fn map_offset(&self, plane: u8) -> u32 {
        u32::from(self.get(reg::MPOFN) >> (4 * plane) & 7)
    }

    /// The nine map bits of map plane A to D (0 to 3) of a normal plane.
    fn map(&self, plane: u8, part: u32) -> u32 {
        let word = self.get(reg::MPABN0 + 4 * u32::from(plane) + (part & 2));
        self.map_offset(plane) << 6 | u32::from(word >> (8 * (part & 1)) & 0x3F)
    }

    /// Integer and fraction of the horizontal scroll value, 8 fraction bits.
    fn scroll_x(&self, plane: u8) -> u32 {
        match plane {
            0 => fixed(self.get(reg::SCXIN0) & 0x7FF, self.get(reg::SCXDN0)),
            1 => fixed(self.get(reg::SCXIN1) & 0x7FF, self.get(reg::SCXDN1)),
            2 => fixed(self.get(reg::SCXN2) & 0x7FF, 0),
            _ => fixed(self.get(reg::SCXN3) & 0x7FF, 0),
        }
    }

    /// The vertical scroll value of NBG0 or NBG1; the row counters of NBG2 and
    /// NBG3 already hold theirs.
    fn scroll_y(&self, plane: u8) -> u32 {
        match plane {
            0 => fixed(self.get(reg::SCYIN0) & 0x7FF, self.get(reg::SCYDN0)),
            1 => fixed(self.get(reg::SCYIN1) & 0x7FF, self.get(reg::SCYDN1)),
            _ => 0,
        }
    }

    /// Horizontal coordinate increment, 8 fraction bits.
    fn x_increment(&self, plane: u8) -> u32 {
        match plane {
            0 => fixed(self.get(reg::ZMXIN0) & 7, self.get(reg::ZMXDN0)),
            1 => fixed(self.get(reg::ZMXIN1) & 7, self.get(reg::ZMXDN1)),
            _ => 0x100,
        }
    }

    /// The plane is on and no other setting takes its access slots (quirk 13).
    #[must_use]
    pub const fn plane_displayed(&self, plane: u8) -> bool {
        let bgon = self.get(reg::BGON);
        if plane > 3 || bgon >> plane & 1 == 0 || bgon & 0x30 == 0x30 {
            return false;
        }
        let first = if bgon & 1 == 0 {
            0
        } else {
            self.character_slots(0)
        };
        let second = if bgon & 2 == 0 {
            0
        } else {
            self.character_slots(1)
        };
        match plane {
            // RBG1 takes the place of NBG0.
            0 => bgon & 0x20 == 0,
            1 => first < 8,
            2 => first < 4,
            _ => first < 8 && second < 4,
        }
    }
}

/// Row-major bitmap data, addressed in groups of eight dots.
fn bitmap_row(
    (width, height): (u32, u32),
    offset: u32,
    settings: u16,
    format: Format,
    [x, y]: [u32; 2],
) -> (u32, Pattern) {
    let row = (y % height) * width + ((x % width) & !7);
    let pattern = Pattern {
        palette: (settings & 7) << 4,
        special_priority: settings & 0x20 != 0,
        special_colour: settings & 0x10 != 0,
        ..Pattern::default()
    };
    (offset * 0x2_0000 + row / 8 * format.bits(), pattern)
}

/// What a plane reads for the eight dots around a coordinate.
#[derive(Clone, Copy)]
struct Source {
    /// Byte address of dot 0 of the group.
    address: u32,
    /// The bank gives the plane its data; otherwise the dots read as 0.
    readable: bool,
    pattern: Pattern,
}

impl Vdp2 {
    /// The RGB555 back screen for the current active line, before offset.
    #[must_use]
    pub fn back_colour(&self) -> Colour {
        Colour::from_rgb555(self.vram_word(self.state.back_word * 2) & 0x7FFF)
    }

    /// The line screen addresses colour RAM directly, including entry zero.
    pub(crate) fn line_colour(&self) -> Colour {
        self.colour(self.vram_word(self.state.line_word * 2) & 0x7FF)
    }

    fn vram_word(&self, address: u32) -> u16 {
        let at = address as usize & (VRAM_BYTES - 2);
        let bytes = self.vram.bytes();
        u16::from_be_bytes([bytes[at], bytes[at + 1]])
    }

    /// The source of the dots `x & !7` to `x | 7` of row `y`.
    fn source(&self, plane: u8, access: PlaneAccess, x: u32, y: u32) -> Source {
        let registers = &self.state.registers;
        let format = registers.format(plane);
        let (address, pattern) = if let Some(size) = registers.bitmap(plane) {
            bitmap_row(
                size,
                registers.map_offset(plane),
                registers.get(reg::BMPNA) >> (8 * plane),
                format,
                [x, y],
            )
        } else {
            let cells = registers.cells(plane, 2 * plane);
            let plane_width = if cells.wide { 1024 } else { 512 };
            let plane_height = if cells.tall { 1024 } else { 512 };
            let part = (x / plane_width) & 1 | ((y / plane_height) & 1) << 1;
            // Up to 1/4 reduction, the map goes on with the planes of NBG2 or
            // NBG3. Official \[1] p. 85, figure 4.16.
            let owner = if registers.reduction(plane) == 4 && (y / plane_height) & 2 != 0 {
                plane + 2
            } else {
                plane
            };
            let name = cells.name_address(registers.map(owner, part), x, y);
            self.cell_row(cells, format, name, access.name[bank(name)], [x, y])
        };
        Source {
            address,
            readable: access.character[bank(address)],
            pattern,
        }
    }

    fn cell_row(
        &self,
        cells: Cells,
        format: Format,
        name: u32,
        readable: bool,
        [x, y]: [u32; 2],
    ) -> (u32, Pattern) {
        let pattern = if readable {
            cells.decode(self.vram_word(name), self.vram_word(name + 2), format)
        } else {
            cells.decode(0, 0, format)
        };
        cells.pattern_row(pattern, format, [x, y])
    }

    /// One dot of a plane from its source.
    fn plane_dot(&self, plane: u8, source: &Source, x: u32) -> PlaneDot {
        let registers = &self.state.registers;
        let format = registers.format(plane);
        let pattern = source.pattern;
        let column = if pattern.flip_horizontal {
            7 - x % 8
        } else {
            x % 8
        };
        let at = source.address + column * format.bits() / 8;
        let word = if source.readable {
            self.vram_word(at)
        } else {
            0
        };
        let base = PlaneDot {
            special_priority: pattern.special_priority,
            special_colour: pattern.special_colour,
            ..PlaneDot::default()
        };
        // BGON bits 8 to 12: transparent dots show as they are.
        let solid = registers.get(reg::BGON) >> (8 + plane) & 1 != 0;
        let (code, palette) = match format {
            Format::Palette16 => (word >> (4 * (3 - column % 4)) & 0xF, pattern.palette << 4),
            Format::Palette256 => (
                word >> (8 * (1 - column % 2)) & 0xFF,
                (pattern.palette & 0x70) << 4,
            ),
            Format::Palette2048 => (word & 0x7FF, 0),
            Format::Rgb555 => {
                let colour = Colour::from_rgb555(word);
                return PlaneDot {
                    colour,
                    opaque: colour.flag || solid,
                    ..base
                };
            }
            Format::Rgb888 => {
                let low = if source.readable {
                    self.vram_word(at + 2)
                } else {
                    0
                };
                let [flag, blue] = word.to_be_bytes();
                let [green, red] = low.to_be_bytes();
                let flag = flag & 0x80 != 0;
                return PlaneDot {
                    colour: Colour {
                        red,
                        green,
                        blue,
                        flag,
                    },
                    opaque: flag || solid,
                    ..base
                };
            }
        };
        let offset = if plane == 4 {
            registers.get(reg::CRAOFB) & 7
        } else {
            registers.get(reg::CRAOFA) >> (4 * plane) & 7
        };
        let [_, low] = code.to_be_bytes();
        PlaneDot {
            colour: self.colour((palette | code) + (offset << 8)),
            opaque: code != 0 || solid,
            code: low & 0xF,
            ..base
        }
    }

    /// Draw the current line of normal plane `plane` (0 to 3) into `line`,
    /// one entry per dot of the picture. A plane that is not displayed gives
    /// transparent dots.
    pub fn draw_plane(&self, plane: u8, line: &mut [PlaneDot]) {
        let registers = &self.state.registers;
        line.fill(PlaneDot::default());
        if !registers.plane_displayed(plane) {
            return;
        }
        let access = registers.plane_access(plane);
        let rows = self.state.line_y[usize::from(plane)];
        let y = if plane < 2 {
            (registers.scroll_y(plane) + rows) >> 8
        } else {
            rows
        };
        let step = registers.x_increment(plane);
        let mut position = registers.scroll_x(plane);
        let mut held: Option<(u32, Source)> = None;
        for dot in line {
            let x = position >> 8;
            let source = match held {
                Some((group, source)) if group == x / 8 => source,
                _ => {
                    let source = self.source(plane, access, x, y);
                    held = Some((x / 8, source));
                    source
                }
            };
            *dot = self.plane_dot(plane, &source, x);
            position += step;
        }
    }
}

/// The bank of a VRAM byte address, wrapped.
const fn bank(address: u32) -> usize {
    (address >> 17 & 3) as usize
}
