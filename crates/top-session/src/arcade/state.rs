// SPDX-License-Identifier: MPL-2.0
use super::ArcadeSession;
use top_core::arcade::{ArcadeExt, ArcadeMachine};
crate::set_state::set_state!(
    ArcadeSession,
    ArcadeMachine,
    arcade_file_requirements,
    arcade_save_file,
    arcade_load_file,
    arcade_fingerprint,
    arcade_positional_len,
    arcade_encode,
    arcade_decode,
    settle_saves
);
