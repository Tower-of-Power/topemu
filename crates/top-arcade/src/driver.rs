// SPDX-License-Identifier: MPL-2.0
//! Static driver metadata. BIOS and device sets need no playable game.

use crate::{ClockRatio, DipBank, Layout, NvramDecl, RomError, RomSetDef, ScreenSpec, Signature};
use alloc::vec::Vec;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u16)]
pub enum BoardId {
    TestBoard = 1,
    Cps1 = 2,
    Frogger = 3,
    Cps2 = 4,
    Cps3 = 5,
    System32 = 6,
    Model1 = 7,
    Atomiswave = 8,
    Naomi = 9,
    MidwayYUnit = 10,
    MidwayTUnit = 11,
    MidwayWolfUnit = 12,
    IremM52 = 13,
    AtariSystem2 = 14,
    PsikyoSh2 = 15,
    Zn1Capcom = 16,
}

/// The boards with Proved fast paths. A board enters this list with the arms
/// of `ArcadeMachine::balanced` and `ArcadeExt::arcade_set_balanced`.
const BALANCED: &[BoardId] = &[
    BoardId::Cps3,
    BoardId::System32,
    BoardId::PsikyoSh2,
    BoardId::Atomiswave,
    BoardId::Naomi,
];

impl BoardId {
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::TestBoard => "test_board",
            Self::Cps1 => "cps1",
            Self::Frogger => "frogger",
            Self::Cps2 => "cps2",
            Self::Cps3 => "cps3",
            Self::System32 => "system32",
            Self::Model1 => "model1",
            Self::Atomiswave => "atomiswave",
            Self::Naomi => "naomi",
            Self::MidwayYUnit => "midway_y_unit",
            Self::MidwayTUnit => "midway_t_unit",
            Self::MidwayWolfUnit => "midway_wolf_unit",
            Self::IremM52 => "irem_m52",
            Self::AtariSystem2 => "atari_system2",
            Self::PsikyoSh2 => "psikyo_sh2",
            Self::Zn1Capcom => "zn1_capcom",
        }
    }

    /// The board has Proved fast paths, so the player can choose Balanced
    /// (ADR-0076). Every other board runs the Accurate model alone.
    #[must_use]
    pub fn offers_balanced(self) -> bool {
        BALANCED.contains(&self)
    }
}

#[derive(Debug)]
pub struct DriverInfo {
    pub board_id: BoardId,
    pub epoch: u32,
    pub clock: ClockRatio,
    pub screen: ScreenSpec,
    pub dips: &'static [DipBank],
    pub nvram: &'static [NvramDecl],
}

impl DriverInfo {
    // Both ratios are fixed at launch. Round the absolute boundary, never
    // the frame duration. Some crystals do not divide into whole frames.
    fn frame_ratio(&self) -> (u128, u128) {
        let refresh = self.screen.refresh;
        (
            u128::from(self.clock.numerator.get()) * u128::from(refresh.denominator.get()),
            u128::from(self.clock.denominator.get()) * u128::from(refresh.numerator.get()),
        )
    }

    /// Number of complete frames at this crystal cut.
    #[must_use]
    pub fn frames_at(&self, tick: u64) -> u64 {
        let (period, rate) = self.frame_ratio();
        let elapsed = u128::from(tick).saturating_mul(rate);
        // CPS-3 samples the independent crystal strictly before the cut.
        // A coincident edge is still pending (CPS-3 board contract §1).
        let pending = u128::from(self.board_id == BoardId::Cps3);
        u64::try_from(elapsed.saturating_sub(pending) / period).unwrap_or(u64::MAX)
    }

    /// First cut completing a new frame, if representable on the time grid.
    #[must_use]
    pub fn next_frame(&self, tick: u64) -> Option<u64> {
        let (period, rate) = self.frame_ratio();
        let next = u128::from(self.frames_at(tick)) + 1;
        let boundary = next.checked_mul(period)?;
        let cut = if self.board_id == BoardId::Cps3 {
            (boundary / rate).checked_add(1)?
        } else {
            boundary.div_ceil(rate)
        };
        u64::try_from(cut).ok()
    }
}

#[derive(Debug)]
pub struct GameDef {
    pub title: &'static str,
    pub driver: &'static DriverInfo,
    pub set: &'static RomSetDef,
}

#[derive(Debug)]
pub struct DriverRegistry {
    pub games: &'static [GameDef],
    pub auxiliary: &'static [RomSetDef],
}

impl DriverRegistry {
    #[must_use]
    pub fn game(&self, name: &str) -> Option<&'static GameDef> {
        self.games.iter().find(|g| g.set.set_name == name)
    }

    #[must_use]
    pub fn set(&self, name: &str) -> Option<&'static RomSetDef> {
        self.game(name)
            .map(|g| g.set)
            .or_else(|| self.auxiliary.iter().find(|s| s.set_name == name))
    }

    /// All matches, including shared members. The host can disambiguate by set name.
    pub fn by_signature(&self, sig: Signature) -> impl Iterator<Item = &'static GameDef> {
        self.games.iter().filter(move |g| {
            self.resolve(g.set)
                .is_ok_and(|layout| layout.loads().iter().any(|l| l.signature == Some(sig)))
        })
    }

    /// Expand each dependency once before the set that references it.
    ///
    /// # Errors
    /// Reports cycles, unknown references and invalid continuation chains.
    pub fn resolve(&self, set: &'static RomSetDef) -> Result<Layout, RomError> {
        let mut sets = Vec::new();
        self.visit(set, &mut Vec::new(), &mut sets)?;
        Layout::new(sets)
    }

    fn visit(
        &self,
        set: &'static RomSetDef,
        active: &mut Vec<&'static str>,
        sets: &mut Vec<&'static RomSetDef>,
    ) -> Result<(), RomError> {
        if active.contains(&set.set_name) {
            return Err(RomError::Cycle(set.set_name));
        }
        if sets.iter().any(|s| s.set_name == set.set_name) {
            return Ok(());
        }
        active.push(set.set_name);
        for name in set
            .parent
            .into_iter()
            .chain(set.bios_sets.iter().copied())
            .chain(set.device_sets.iter().copied())
        {
            self.visit(
                self.set(name).ok_or(RomError::UnknownSet(name))?,
                active,
                sets,
            )?;
        }
        active.pop();
        sets.push(set);
        Ok(())
    }
}
