// SPDX-License-Identifier: MPL-2.0
//! Presentation of the main machine at a cut (ADR-0089).
//!
//! A snapshot can travel with the retained picture. It has no clock, event
//! queue or saved representation. Docked parts keep their own [`crate::AuxView`].

/// Counter-clockwise from the delivered picture, as in `top_gfx::Rotation`.
/// Apply once, after composition. The native scan and aspect stay unchanged.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ScreenRotation {
    R0,
    R90,
    R180,
    R270,
}

impl ScreenRotation {
    /// Whether the display dimensions and aspect axes exchange places.
    #[must_use]
    pub const fn swaps_axes(self) -> bool {
        matches!(self, Self::R90 | Self::R270)
    }
}

/// The effective turn, after any player override. Read the corresponding
/// [`crate::PortSet::binding_hints`] at the same cut for the next live input.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ScreenOrientation {
    /// Cabinet mounting, launch setting or forced grip. Only a host change
    /// can select a different turn.
    Fixed(ScreenRotation),
    /// The machine can request a new turn at a field cut.
    Dynamic(ScreenRotation),
}

impl ScreenOrientation {
    #[must_use]
    pub const fn rotation(self) -> ScreenRotation {
        match self {
            Self::Fixed(turn) | Self::Dynamic(turn) => turn,
        }
    }
}

/// Up to 32 independently lit segments in stable, family-defined bit order.
/// The default row has no segments.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct IconRow {
    present: u32,
    lit: u32,
}

impl IconRow {
    /// Ignore bits outside the panel's declared mask.
    #[must_use]
    pub const fn new(present: u32, lit: u32) -> Self {
        Self {
            present,
            lit: lit & present,
        }
    }

    /// Zero-based segment level. An absent segment differs from a dark one.
    #[must_use]
    pub fn is_lit(self, index: u8) -> Option<bool> {
        let bit = 1_u32.checked_shl(u32::from(index))?;
        (self.present & bit != 0).then_some(self.lit & bit != 0)
    }
}

/// Independent panel indications. `None` means unreported, `Some(false)`
/// means present and dark. These lights describe neither host devices nor
/// commands. In particular both direction lights can be on or off together.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PanelIcons {
    pub low_battery: Option<bool>,
    pub mute: Option<bool>,
    pub sleep: Option<bool>,
    pub horizontal: Option<bool>,
    pub vertical: Option<bool>,
    pub headphones: Option<bool>,
    pub speaker: Option<bool>,
    pub cartridge: Option<bool>,
    pub drive_ready: Option<bool>,
    pub drive_access: Option<bool>,
    /// Lit bars may encode a level differently from the speaker setting.
    pub volume_segments: IconRow,
    /// Software-controlled symbols, numbered from zero.
    pub user: IconRow,
}

/// Complete, non-consuming [`crate::CoreSession::machine_status`] result.
/// Replace the previous snapshot on every read, including after a restore.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct MachineStatus {
    /// `None` gives no rotation instruction. A reported `R0` is explicit.
    pub orientation: Option<ScreenOrientation>,
    pub icons: PanelIcons,
    /// Machine volume in native steps, independent of host gain and lamps.
    pub volume: Option<u8>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_and_dynamic_turns_use_the_same_display_axes() {
        use ScreenRotation::{R0, R90, R180, R270};

        for (turn, sideways) in [(R0, false), (R90, true), (R180, false), (R270, true)] {
            for orientation in [
                ScreenOrientation::Fixed(turn),
                ScreenOrientation::Dynamic(turn),
            ] {
                assert_eq!(orientation.rotation(), turn);
                assert_eq!(orientation.rotation().swaps_axes(), sideways);
            }
        }
    }

    #[test]
    fn sparse_rows_distinguish_absent_dark_and_lit_segments() {
        let row = IconRow::new(0x8000_0005, 0x8000_0003);
        assert_eq!(row, IconRow::new(0x8000_0005, 0x8000_0001));
        assert_eq!(row.is_lit(0), Some(true));
        assert_eq!(row.is_lit(1), None);
        assert_eq!(row.is_lit(2), Some(false));
        assert_eq!(row.is_lit(31), Some(true));
        assert_eq!(row.is_lit(32), None);
        assert_eq!(row.is_lit(u8::MAX), None);
        assert_eq!(IconRow::default().is_lit(0), None);
    }
}
