// SPDX-License-Identifier: MPL-2.0
use super::CpsChangerSession;
use top_core::cps_changer::{CpsChangerExt, Machine};
crate::set_state::set_state!(
    CpsChangerSession,
    Machine,
    changer_file_requirements,
    changer_save_file,
    changer_load_file,
    changer_fingerprint,
    changer_positional_len,
    changer_encode,
    changer_decode
);
