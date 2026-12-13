// SPDX-License-Identifier: MPL-2.0
//! XBAND's direct and pass-through cartridge maps (specs/md/xband.md).

use super::{
    Beat, Board, Box, CartConfig, CartError, CartScalars, Cartridge, CycleReq, Driven, Image,
    LinearRom, Mapper, MemClass, Save, Stateful, Time,
};

pub(super) const SRAM_BYTES: usize = 0x1_0000;
/// State instance path for the board fitted to the XBAND slot.
/// It sorts after `CART` and before the later MD devices in the block walk.
pub const XBAND_GAME_PATH: [u8; 4] = *b"CGAM";
pub(super) fn selector_write(beat: Beat, req: &CycleReq) -> bool {
    beat.addr == 0x3b_fe02 && beat.low() && req.kind.is_write()
}

impl Board {
    /// Whether this board can be fitted to the XBAND pass-through slot.
    #[must_use]
    pub fn supports_xband_game(self, image: &Image) -> bool {
        image.bytes().len() >= 0x200
            && self.mapper == Mapper::Linear
            && !self.jcart
            && !self.md_plus
            && self.megasd.is_none()
            && !matches!(self.save, Save::Flash(_))
    }
}

impl Cartridge {
    /// Mount the modem and a separately resolved Mega Drive game board.
    /// Each board keeps its own battery storage.
    ///
    /// # Errors
    /// Refuses incompatible boards or invalid cartridge images.
    pub fn new_xband(
        image: Image,
        board: Board,
        game: Image,
        game_board: Board,
        offline: bool,
        path: [u8; 4],
    ) -> Result<Self, CartError> {
        if board.mapper != Mapper::Xband || !game_board.supports_xband_game(&game) {
            return Err(CartError::Board);
        }
        let mut modem = Self::new(image, board, path)?;
        let game = Self::new(game, game_board, XBAND_GAME_PATH)?;
        let save = modem.save.as_ref().ok_or(CartError::Board)?;
        if save.len() != SRAM_BYTES || save.class() != MemClass::Durable {
            return Err(CartError::Board);
        }
        modem.config.xband_offline = offline;
        modem.xband_game = Some(Box::new(game));
        Ok(modem)
    }

    #[must_use]
    pub fn xband_game_config(&self) -> Option<CartConfig> {
        self.xband_game.as_ref().map(|game| game.config)
    }

    #[must_use]
    pub fn xband_game_scalars(&self) -> Option<CartScalars> {
        self.xband_game.as_ref().map(|game| game.scalars)
    }

    pub fn load_xband_game_scalars(&mut self, scalars: &CartScalars) {
        if let Some(game) = &mut self.xband_game {
            game.load_scalars(scalars);
            self.refresh_output_change();
        }
    }

    pub(super) fn selected_xband_game(&self) -> Option<&Cartridge> {
        self.xband_game
            .as_deref()
            .filter(|_| self.scalars.mapper.xband_game_selected())
    }

    /// The pass-through game's battery image, if it has retained storage.
    #[must_use]
    pub fn xband_game_save(&self) -> Option<&[u8]> {
        let bytes = self.xband_game.as_ref()?.export_save();
        (!bytes.is_empty()).then_some(bytes)
    }

    /// Import the game's battery image independently of the modem SRAM.
    ///
    /// # Errors
    /// Refuses a missing battery device or the wrong byte count.
    pub fn import_xband_game_save(&mut self, bytes: &[u8]) -> Result<(), CartError> {
        self.xband_game
            .as_mut()
            .filter(|game| !game.export_save().is_empty())
            .ok_or(CartError::NoNativeInterface)?
            .import_save(bytes)
    }

    /// Whether this completed beat drives one of the offline status bits.
    #[must_use]
    pub fn xband_offline_status(&self, req: &CycleReq) -> bool {
        self.config.xband_offline
            && self.selected_xband_game().is_none()
            && !req.kind.is_write()
            && Beat::new(req)
                .is_some_and(|beat| beat.low() && matches!(beat.addr, 0x3b_c196 | 0x3b_c1bc))
    }

    pub(super) fn read_xband(&self, beat: Beat, req: &CycleReq, at: Time) -> Option<Driven> {
        let game = self.xband_game.as_deref()?;
        if self.scalars.mapper.xband_reset_map() && (0x100..0x200).contains(&beat.addr) {
            return Some(
                LinearRom {
                    bytes: &game.rom,
                    mask: game.config.board.rom_mask,
                    cheats: (!game.cheats.rom_is_empty()).then_some(&game.cheats),
                }
                .read(req),
            );
        }
        if let Some(game) = self.selected_xband_game() {
            return Some(game.read_driven(req, at));
        }
        let (bits, mask) = match beat.addr {
            // HACK-0022: the software samples D3 as an initialization gate.
            0x3b_c1bc if self.config.xband_offline => (0x08, 0x08),
            // HACK-0022: D7 clear selects the OS's no-line timeout.
            0x3b_c196 if self.config.xband_offline => (0x00, 0x80),
            _ => return None,
        };
        Some(Driven::from_word(beat, bits, mask))
    }
}
