// SPDX-License-Identifier: MPL-2.0
//! Interrupt wiring of the board: who asks which processor.
//!
//! The master has its level pins on the SCU, which also gives the vector. The
//! slave has them on the blanking signals of VDP2: H-blank gives level 2 and
//! V-blank level 6, also when both are active. The signals are levels: the
//! request stays as long as the blank does. The NMI pin of the master comes
//! from the SMPC; the slave's is not connected. Reading of reference 5 of the
//! crate header.

use top_scu::Scu;
use top_smpc::Effect;

/// Vector that the slave gets in the V-blank.
pub const SLAVE_V_BLANK_VECTOR: u8 = 0x43;
/// Vector that the slave gets in the H-blank.
pub const SLAVE_H_BLANK_VECTOR: u8 = 0x41;

/// A request on the level pins of a processor.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Line {
    pub level: u8,
    pub vector: u8,
}

/// What the master sees on its level pins.
#[must_use]
pub fn master(scu: &Scu) -> Option<Line> {
    scu.request().map(|request| Line {
        level: request.level,
        vector: request.vector,
    })
}

/// What the slave sees on its level pins.
#[must_use]
pub const fn slave(h_blank: bool, v_blank: bool) -> Option<Line> {
    if v_blank {
        Some(Line {
            level: 6,
            vector: slave_vector(v_blank),
        })
    } else if h_blank {
        Some(Line {
            level: 2,
            vector: slave_vector(v_blank),
        })
    } else {
        None
    }
}

/// The vector on the acknowledge cycle of the slave. The cycle can come after
/// the end of the H-blank that asked for it, and the vector is the same then.
/// Reading of reference 5 of the crate header (U-4833).
#[must_use]
pub const fn slave_vector(v_blank: bool) -> u8 {
    if v_blank {
        SLAVE_V_BLANK_VECTOR
    } else {
        SLAVE_H_BLANK_VECTOR
    }
}

/// Whether a finished SMPC command gives the master an NMI: the request
/// itself, and the end of a clock change. Official: SMPC manual.
#[must_use]
pub const fn master_nmi(effect: Effect) -> bool {
    matches!(effect, Effect::Nmi | Effect::ClockChange(_))
}
