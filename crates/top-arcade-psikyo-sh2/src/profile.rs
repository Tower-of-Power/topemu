// SPDX-License-Identifier: MPL-2.0
//! Fixed differences between the boards. A profile is chosen at launch and
//! never changes: no register of a game selects another one.
//!
//! # Behaviour and quirks
//! 1. PS3-V1, PS5 and PS5V2 carry a PS6406B and one screen. PS4 carries a
//!    PS6807 and two. Single-source \[1].
//! 2. Ordinary single screens are compared at 60 Hz with 256 lines. Only
//!    the TGM2 revisions use 443 dots by 262 lines and 240 visible lines.
//!    Both are comparison profiles, not measurements (U-6500) \[1].
//! 3. The 60 Hz profiles divide a crystal of 57,272,700 Hz, the TGM2
//!    profile one of 57,272,727 Hz, as each comparison source does \[1].
//!
//! # References
//! - \[1] `docs/research/psikyo-sh2/README.md` §1, tables of boards and
//!   rasters, and §7 for the wiring.

use top_time::ClockRatio;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum BoardKind {
    Ps3V1 = 0,
    Ps5 = 1,
    Ps5V2 = 2,
    Ps4 = 3,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VideoChip {
    Ps6406B,
    Ps6807,
}

impl BoardKind {
    #[must_use]
    pub const fn video(self) -> VideoChip {
        match self {
            Self::Ps3V1 | Self::Ps5 | Self::Ps5V2 => VideoChip::Ps6406B,
            Self::Ps4 => VideoChip::Ps6807,
        }
    }
}

/// Visible geometry and refresh of every screen of the board.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Raster {
    Single224 = 0,
    Single240 = 1,
    Dual224 = 2,
    Dual240 = 3,
}

impl Raster {
    #[must_use]
    pub const fn crystal_hz(self) -> u32 {
        match self {
            Self::Single240 => 57_272_727,
            Self::Single224 | Self::Dual224 | Self::Dual240 => 57_272_700,
        }
    }

    #[must_use]
    pub const fn refresh(self) -> ClockRatio {
        match self {
            Self::Single240 => ClockRatio::new(57_272_727, 8 * 443 * 262),
            Self::Single224 | Self::Dual224 | Self::Dual240 => ClockRatio::new(60, 1),
        }
    }

    /// Lines of one field, blank included.
    #[must_use]
    pub const fn lines(self) -> u16 {
        match self {
            Self::Single240 => 262,
            Self::Single224 | Self::Dual224 | Self::Dual240 => 256,
        }
    }

    /// Dots of one line, blank included.
    #[must_use]
    pub const fn line_dots(self) -> u16 {
        match self {
            Self::Single240 => 443,
            Self::Single224 | Self::Dual224 | Self::Dual240 => 512,
        }
    }

    #[must_use]
    pub const fn visible_lines(self) -> u16 {
        match self {
            Self::Single224 | Self::Dual224 => 224,
            Self::Single240 | Self::Dual240 => 240,
        }
    }

    #[must_use]
    pub const fn screens(self) -> u8 {
        match self {
            Self::Single224 | Self::Single240 => 1,
            Self::Dual224 | Self::Dual240 => 2,
        }
    }
}

/// How the cabinet connects to the input ports.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Harness {
    /// Two players with up to three buttons in the top bytes.
    Joystick = 0,
    /// Button 3 moves and a fourth one joins it (Daraku).
    FourButton = 1,
    /// As `Joystick`, with sticks that close one contact at a time (TGM2).
    FourWay = 2,
    /// One panel behind the SK-G001 adapter (G-Taste).
    MahjongEncoder = 3,
    /// Two panels behind a row selector (PS4).
    MahjongMatrix = 4,
    /// Four players with four answers each (Hot Debut).
    Quiz = 5,
    /// Four players with a stick and three buttons (Lode Runner).
    FourPlayer = 6,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProfileError {
    /// The video chip of this board cannot drive that raster.
    Raster,
    /// The edge connector of this board has no such wiring.
    Harness,
}

/// A board, raster and wiring that exist together.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Profile {
    board: BoardKind,
    raster: Raster,
    harness: Harness,
}

impl Profile {
    /// Strikers 1945 II. Sol Divide and Space Bomber have the same one.
    pub const S1945II: Self = Self {
        board: BoardKind::Ps3V1,
        raster: Raster::Single224,
        harness: Harness::Joystick,
    };

    pub const DARAKU: Self = Self {
        harness: Harness::FourButton,
        ..Self::S1945II
    };

    /// Gunbird 2 and Strikers 1945 III.
    pub const GUNBIRD2: Self = Self {
        board: BoardKind::Ps5,
        ..Self::S1945II
    };

    /// Dragon Blaze and Gunbarich.
    pub const DRAGNBLZ: Self = Self {
        board: BoardKind::Ps5V2,
        ..Self::S1945II
    };

    /// G-Taste with its panel. With a joystick it is as Dragon Blaze.
    pub const MJGTASTE: Self = Self {
        harness: Harness::MahjongEncoder,
        ..Self::DRAGNBLZ
    };

    /// Both revisions of Tetris The Absolute The Grand Master 2.
    pub const TGM2: Self = Self {
        board: BoardKind::Ps5V2,
        raster: Raster::Single240,
        harness: Harness::FourWay,
    };

    /// Hot Debut.
    pub const HOTDEBUT: Self = Self {
        board: BoardKind::Ps4,
        raster: Raster::Dual240,
        harness: Harness::Quiz,
    };

    /// # Errors
    /// Refuses a raster or a wiring that the board does not have.
    pub const fn new(
        board: BoardKind,
        raster: Raster,
        harness: Harness,
    ) -> Result<Self, ProfileError> {
        let raster_fits = match board {
            BoardKind::Ps3V1 | BoardKind::Ps5 => matches!(raster, Raster::Single224),
            BoardKind::Ps5V2 => matches!(raster, Raster::Single224 | Raster::Single240),
            BoardKind::Ps4 => matches!(raster, Raster::Dual224 | Raster::Dual240),
        };
        if !raster_fits {
            return Err(ProfileError::Raster);
        }
        let harness_fits = match harness {
            Harness::Joystick => raster.screens() == 1,
            Harness::FourButton => matches!(board, BoardKind::Ps3V1),
            Harness::FourWay => matches!(raster, Raster::Single240),
            Harness::MahjongEncoder => {
                matches!((board, raster), (BoardKind::Ps5V2, Raster::Single224))
            }
            Harness::MahjongMatrix => matches!(raster, Raster::Dual224),
            Harness::Quiz | Harness::FourPlayer => matches!(raster, Raster::Dual240),
        };
        if !harness_fits {
            return Err(ProfileError::Harness);
        }
        Ok(Self {
            board,
            raster,
            harness,
        })
    }

    #[must_use]
    pub const fn board(self) -> BoardKind {
        self.board
    }
    #[must_use]
    pub const fn raster(self) -> Raster {
        self.raster
    }
    #[must_use]
    pub const fn harness(self) -> Harness {
        self.harness
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOARDS: [BoardKind; 4] = [
        BoardKind::Ps3V1,
        BoardKind::Ps5,
        BoardKind::Ps5V2,
        BoardKind::Ps4,
    ];
    const RASTERS: [Raster; 4] = [
        Raster::Single224,
        Raster::Single240,
        Raster::Dual224,
        Raster::Dual240,
    ];
    const HARNESSES: [Harness; 7] = [
        Harness::Joystick,
        Harness::FourButton,
        Harness::FourWay,
        Harness::MahjongEncoder,
        Harness::MahjongMatrix,
        Harness::Quiz,
        Harness::FourPlayer,
    ];

    #[test]
    fn only_the_combinations_of_the_study_exist() {
        let mut found = 0;
        for board in BOARDS {
            for raster in RASTERS {
                for harness in HARNESSES {
                    let Ok(profile) = Profile::new(board, raster, harness) else {
                        continue;
                    };
                    found += 1;
                    let screens = match board.video() {
                        VideoChip::Ps6406B => 1,
                        VideoChip::Ps6807 => 2,
                    };
                    assert_eq!(profile.raster().screens(), screens);
                    assert_eq!((profile.board(), profile.harness()), (board, harness));
                }
            }
        }
        // PS3-V1: two. PS5: one. PS5V2: joystick at both heights, G-Taste
        // and the four-way sticks. PS4: panels, quiz and four players.
        assert_eq!(found, 2 + 1 + 4 + 3);
    }

    #[test]
    fn a_wrong_raster_or_wiring_is_named() {
        let new = Profile::new;
        assert_eq!(
            new(BoardKind::Ps4, Raster::Single224, Harness::Joystick),
            Err(ProfileError::Raster)
        );
        assert_eq!(
            new(BoardKind::Ps3V1, Raster::Single240, Harness::FourWay),
            Err(ProfileError::Raster)
        );
        assert_eq!(
            new(BoardKind::Ps5, Raster::Single224, Harness::FourButton),
            Err(ProfileError::Harness)
        );
        assert_eq!(
            new(BoardKind::Ps4, Raster::Dual240, Harness::MahjongMatrix),
            Err(ProfileError::Harness)
        );
        assert_eq!(
            new(BoardKind::Ps3V1, Raster::Single224, Harness::Joystick),
            Ok(Profile::S1945II)
        );
        assert_eq!(
            new(BoardKind::Ps3V1, Raster::Single224, Harness::FourButton),
            Ok(Profile::DARAKU)
        );
        assert_eq!(
            new(BoardKind::Ps5, Raster::Single224, Harness::Joystick),
            Ok(Profile::GUNBIRD2)
        );
        assert_eq!(
            new(BoardKind::Ps5V2, Raster::Single224, Harness::Joystick),
            Ok(Profile::DRAGNBLZ)
        );
        assert_eq!(
            new(BoardKind::Ps5V2, Raster::Single224, Harness::MahjongEncoder),
            Ok(Profile::MJGTASTE)
        );
        assert_eq!(
            new(BoardKind::Ps5V2, Raster::Single240, Harness::FourWay),
            Ok(Profile::TGM2)
        );
        assert_eq!(
            new(BoardKind::Ps4, Raster::Dual240, Harness::Quiz),
            Ok(Profile::HOTDEBUT)
        );
    }
}
