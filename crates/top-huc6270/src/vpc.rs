//! Hudson `HuC6202` Video Priority Controller (VPC).
//!
//! # Used in
//!
//! `SuperGrafx`, between its two `HuC6270`-family VDCs and its `HuC6260` VCE.
//! The single-VDC PC Engine maps one VDC directly and has no window or
//! priority controller. \[1]\[3]\[4]
//!
//! # Overview
//!
//! The VPC decodes the video bank's CPU register strobes, steers the
//! `HuC6280`'s dedicated store-immediate video instructions, and selects
//! one of two indexed pixel inputs at each dot. Each VDC keeps separate
//! register, VRAM, SATB, fetch and IRQ state. Both VDCs are driven by
//! common external dot/sync timing even if a VPC window hides a VDC's
//! output. The encoder converts the selected index after composition.
//! \[1]\[2]\[3]\[4]
//!
//! # Register / port map
//!
//! The PCE family video aperture is physical $1FE000–$1FE3FF (bank $FF
//! offsets $0000–$03FF). `SuperGrafx` repeats the following layout every
//! $20 bytes. On a single-VDC board its four byte lanes repeat every
//! four bytes across the aperture. Ordinary CPU reads and writes use
//! this address decode regardless of the ST destination bit.
//! \[1]\[2]\[3]
//!
//! ```text
//! Offset  Read                       Write
//! $00–07  VDC1 offset & 3            VDC1 offset & 3
//! $08     Priority byte 1            Low nibble both, high only window 2
//! $09     Priority byte 2            Low nibble only window 1, high neither
//! $0A     Window 1 D7–0              Window 1 low lane
//! $0B     Window 1 D9–8 (D7–2 zero)  Window 1 high lane, mask $03
//! $0C     Window 2 D7–0              Window 2 low lane
//! $0D     Window 2 D9–8 (D7–2 zero)  Window 2 high lane, mask $03
//! $0E     $00                        ST target, D0: 0 VDC1, 1 VDC2
//! $0F     $00                        Ignored
//! $10–17  VDC2 offset & 3            VDC2 offset & 3
//! $18–1F  $FF                        Ignored
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **CPU routing and wait (consensus register decode, single-source
//!    Mesen2 cycle placement).** ST0 drives VDC offset 0 (index), ST1
//!    offset 2 (data low), and ST2 offset 3 (data high). In `SuperGrafx`
//!    the target at the execution of each instruction is D0 of $0E,
//!    which is write-only and affects neither ordinary memory-mapped
//!    I/O nor the other VDC's index latch. On the base PCE all ST
//!    instructions target the only VDC. Ordinary video-bank VDC and
//!    VCE reads pay one PCE CPU cycle before the read strobe. Writes
//!    and ST instructions pay one after the write strobe in the
//!    reference. This board delay is additional to the VDC's
//!    VRAM wait. Power-on reference VPC state is $08=$09=$11,
//!    zero widths and ST target VDC1. \[1]\[2]\[3]\[4]
//!
//! 2. **Interrupts (consensus).** CPU IRQ1 is active if either VDC
//!    asserts IRQ. Reading VDC1 status at $00 (or $04) clears only VDC1's
//!    status latches and its output. Reading VDC2 status at $10 (or
//!    $14) clears only VDC2. CPU IRQ masks affect recognition, with
//!    both VDCs' pending levels retained. VPC display enable bits
//!    never mask an interrupt or disable a VDC's internal activity.
//!    \[1]\[2]\[3]\[4]
//!
//! 3. **Window timing (single-source Mesen2).** Each register holds
//!    a 10-bit left-anchored extent. In VCE line dot coordinates
//!    (full line, including border), window n is true exactly when
//!    `x < max(0, Wn - 16)`. Thus W=$010 gives no covered dots,
//!    $011 gives x=0, and a width whose end exceeds the line covers
//!    all dots. Endpoints are exclusive. Evaluate both independently:
//!    neither → $09 high, only 1 → $09 low, only 2 → $08 high,
//!    both → $08 low. The compare origin is independent of either
//!    VDC's HDS, BXR or visible viewport. A write to any byte of
//!    a width or priority takes effect on following pixels after
//!    merging/composing the preceding span with the old values.
//!    The new width can apply before its other byte is written. Other
//!    references use different origins and enabling thresholds.
//!    Geargrafx requires W >= $40 in its native pixel coordinates.
//!    Mednafen reloads a countdown on the rising /HSYNC edge, so a
//!    width write there affects the next reload. See U-1633.
//!    \[1]\[3]\[4]
//!
//! 4. **Priority and transparency (consensus visible ordering).** The
//!    chosen nibble uses D0 to enable VDC1, D1 for VDC2 and D3–2
//!    for priority mode. A VDC can contribute only its already
//!    composed dot. If that dot is an opaque BG pixel, an underlying
//!    sprite from the same VDC is unavailable to the mixer. Pattern
//!    color zero is transparent for deciding which VDC wins. Use the
//!    declared source of each opaque dot, never the RGB value or
//!    the palette color's brightness. With both sources enabled, use
//!    the following descending order and skip transparent candidates.
//!    \[1]\[3]\[4]
//!
//!    ```text
//!    Mode    Opaque pixel priority, first wins
//!    0, 3    VDC1 sprite > VDC1 BG > VDC2 sprite > VDC2 BG
//!    1       VDC1 sprite > VDC2 sprite > VDC1 BG > VDC2 BG
//!    2       VDC1 BG > VDC2 BG > VDC1 sprite > VDC2 sprite
//!    ```
//!
//!    With both VDCs enabled and both transparent, the reference
//!    forwards VDC2's fallback index ($000 for empty picture or $100
//!    for border). With one VDC enabled, forward its dot including its
//!    fallback. With neither enabled use VCE entry $000. Single-VDC
//!    mode bypasses these window rules. Both VDCs' sprite collision and
//!    overflow run before VPC composition, including a VDC hidden by
//!    the selected nibble. Preserve pending video span timing and
//!    mixer registers across mid-line state restoration. (Single-source
//!    Mesen2 fallback and immediate update.) \[1]\[3]\[4]
//!
//! # Known unknowns
//!
//! - U-1633 — physical window origin, enabling threshold and mid-line latch.
//!
//! # References
//!
//! 1. `SourMesen`, [Mesen2] at `20ba206cef5ba207c21203176d02cb9f43dda9fb`.
//!    `Core/PCE/PceVpc.cpp:39–166,194–302,351–390`,
//!    `Core/PCE/PceVdc.cpp:882–970,1105–1134`.
//! 2. Same revision, `Core/PCE/PceMemoryManager.cpp:210–218,246–255,268–315`,
//!    `Core/PCE/PceCpu.Instructions.cpp:765–790`.
//! 3. drhelius, [Geargrafx] at `9e871983493275a77c56829a33d432d940e18f39`.
//!    `src/huc6202_inline.h:80–199`, `src/huc6202.cpp:89–163`,
//!    `src/huc6260_inline.h:87–125`.
//! 4. Mednafen PCE, [Beetle PCE] at `974fe085a9842be2069afc95beaf469a90e9ae44`.
//!    `mednafen/pce/vce.cpp:255–263,427–472,521–539,844–915`.
//!
//! **Provenance.** Stage 1 inspected the pinned Mesen2, Geargrafx and
//! Mednafen PCE references. The spec author may also implement the VPC.
//!
//! [Mesen2]: https://github.com/SourMesen/Mesen2/tree/20ba206cef5ba207c21203176d02cb9f43dda9fb/Core/PCE
//! [Geargrafx]: https://github.com/drhelius/Geargrafx/tree/9e871983493275a77c56829a33d432d940e18f39/src
//! [Beetle PCE]: https://github.com/libretro/beetle-pce-libretro/tree/974fe085a9842be2069afc95beaf469a90e9ae44

/// Mask of each window width register. \[1]\[3]\[4]
pub const WINDOW_WIDTH_MASK: u16 = 0x03ff;

use crate::{Layer, Pixel};
use top_state::Pod;

/// Register and full-line dot continuation for one priority controller.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Vpc {
    #[id(1)]
    priority: [u8; 2],
    #[id(2)]
    widths: [u16; 2],
    #[id(3)]
    st_target: bool,
    #[id(4)]
    next_x: u16,
}

impl Default for Vpc {
    fn default() -> Self {
        Self {
            priority: [0x11; 2],
            widths: [0; 2],
            st_target: false,
            next_x: 0,
        }
    }
}

impl Vpc {
    /// File chunk identifier.
    pub const CHUNK_ID: [u8; 4] = *b"6202";
    /// File layout version.
    pub const CHUNK_VERSION: u16 = 1;

    /// Read a VPC register at its offset in the video bank.
    #[must_use]
    pub const fn read(self, offset: u8) -> u8 {
        match offset {
            8 => self.priority[0],
            9 => self.priority[1],
            10 => self.widths[0].to_le_bytes()[0],
            11 => self.widths[0].to_le_bytes()[1],
            12 => self.widths[1].to_le_bytes()[0],
            13 => self.widths[1].to_le_bytes()[1],
            _ => 0,
        }
    }

    /// Write a VPC register at its offset in the video bank.
    pub fn write(&mut self, offset: u8, value: u8) {
        match offset {
            8 => self.priority[0] = value,
            9 => self.priority[1] = value,
            10..=13 => {
                let window = usize::from((offset - 10) >> 1);
                let mut bytes = self.widths[window].to_le_bytes();
                bytes[usize::from(offset & 1)] = value;
                self.widths[window] = u16::from_le_bytes(bytes) & WINDOW_WIDTH_MASK;
            }
            14 => self.st_target = value & 1 != 0,
            _ => {}
        }
    }

    /// Whether ST0, ST1 and ST2 are wired to the second VDC.
    #[must_use]
    pub const fn st_target(self) -> bool {
        self.st_target
    }

    /// Both programmed window widths in register order.
    #[must_use]
    pub const fn widths(self) -> [u16; 2] {
        self.widths
    }

    /// Both programmed priority bytes in register order.
    #[must_use]
    pub const fn priority(self) -> [u8; 2] {
        self.priority
    }

    /// Full-line VCE dot coordinate of the next sample.
    #[must_use]
    pub const fn next_x(self) -> u16 {
        self.next_x
    }

    /// Reset the window compare origin at the start of a VCE line.
    pub const fn start_line(&mut self) {
        self.next_x = 0;
    }

    /// Sample both VDC outputs and advance the full-line window coordinate.
    pub fn clock_dot(&mut self, primary: Pixel, secondary: Pixel) -> Pixel {
        let pixel = self.compose(self.next_x, primary, secondary);
        self.next_x = self.next_x.saturating_add(1);
        pixel
    }

    /// Return the priority nibble active at a full-line VCE dot coordinate.
    #[must_use]
    pub fn priority_at(self, x: u16) -> u8 {
        let [one, two] = self.widths.map(|width| x < width.saturating_sub(16));
        let byte = self.priority[usize::from(!two)];
        if one { byte & 15 } else { byte >> 4 }
    }

    /// Select an indexed pixel before VCE palette lookup.
    #[must_use]
    pub fn compose(self, x: u16, primary: Pixel, secondary: Pixel) -> Pixel {
        let priority = self.priority_at(x);
        match priority & 3 {
            0 => Pixel::BACKDROP,
            1 => primary,
            2 => secondary,
            _ => {
                let rank = |pixel: Pixel| match (priority >> 2, pixel.layer()) {
                    (1, Layer::Sprite { .. }) | (2, Layer::Background) => 2,
                    (_, Layer::Background | Layer::Sprite { .. }) => 1,
                    _ => 0,
                };
                let first = rank(primary);
                if first != 0 && first >= rank(secondary) {
                    primary
                } else {
                    secondary
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BG0: Pixel = Pixel {
        index: 1,
        layer: Layer::Background,
    };
    const BG1: Pixel = Pixel {
        index: 2,
        layer: Layer::Background,
    };
    const OBJ0: Pixel = Pixel {
        index: 0x101,
        layer: Layer::Sprite { foreground: false },
    };
    const OBJ1: Pixel = Pixel {
        index: 0x102,
        layer: Layer::Sprite { foreground: true },
    };

    #[test]
    fn windows_are_independent_and_use_exclusive_full_line_endpoints() {
        let mut vpc = Vpc::default();
        vpc.write(8, 0x21);
        vpc.write(9, 0x43);
        vpc.write(10, 17);
        vpc.write(12, 19);
        assert_eq!([0, 1, 2, 3].map(|x| vpc.priority_at(x)), [1, 2, 2, 4]);
        vpc.write(10, 19);
        vpc.write(12, 16);
        assert_eq!([0, 2, 3].map(|x| vpc.priority_at(x)), [3, 3, 4]);
    }

    #[test]
    fn priority_modes_use_source_layers_and_first_vdc_wins_equal_priority() {
        let mut vpc = Vpc::default();
        for (nibble, bg_obj, obj_bg) in [
            (3, BG0, OBJ0),
            (7, OBJ1, OBJ0),
            (11, BG0, BG1),
            (15, BG0, OBJ0),
        ] {
            vpc.write(9, nibble << 4);
            assert_eq!(vpc.compose(0, BG0, OBJ1), bg_obj);
            assert_eq!(vpc.compose(0, OBJ0, BG1), obj_bg);
            assert_eq!(vpc.compose(0, OBJ0, OBJ1), OBJ0);
            assert_eq!(vpc.compose(0, BG0, BG1), BG0);
        }
    }

    #[test]
    fn transparent_inputs_fall_through_and_use_the_enabled_fallback() {
        let mut vpc = Vpc::default();
        vpc.write(9, 0x30);
        assert_eq!(vpc.compose(0, Pixel::BACKDROP, OBJ1), OBJ1);
        assert_eq!(vpc.compose(0, BG0, Pixel::BORDER), BG0);
        assert_eq!(
            vpc.compose(0, Pixel::BACKDROP, Pixel::BORDER),
            Pixel::BORDER
        );
        vpc.write(9, 0x10);
        assert_eq!(vpc.compose(0, Pixel::BORDER, OBJ1), Pixel::BORDER);
        vpc.write(9, 0x20);
        assert_eq!(vpc.compose(0, OBJ0, Pixel::BORDER), Pixel::BORDER);
        vpc.write(9, 0);
        assert_eq!(vpc.compose(0, OBJ0, OBJ1), Pixel::BACKDROP);
    }
}
