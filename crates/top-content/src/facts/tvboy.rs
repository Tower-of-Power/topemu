// SPDX-License-Identifier: MPL-2.0
//! Resolve the fitted TV Boy MCU before opening a session (ADR-0077).
//! The inventory describes complete 4 KiB images. There is no header
//! evidence or default part. An explicit host choice precedes this lookup.

use serde::Deserialize;
use top_cart::tvboy::{self, Mcu};
use top_core::tvboy::Variant;

use super::{Catalogue, Fact, Origin, Rows};

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Fields {
    mcu: Part,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Part {
    U4,
    V0p,
}

impl Catalogue {
    /// Resolve a checked 4 KiB program by its raw SHA-1.
    #[must_use]
    pub fn tvboy(&self, hash: &[u8; 20]) -> Option<Fact<'_, Variant>> {
        let rows = Rows {
            user: self.user.tvboy.get(hash),
            reviewed: self.reviewed.tvboy.get(hash),
        };
        let inventory = tvboy::lookup(tvboy::PROGRAM_LEN, hash).map(|part| {
            Origin::Pcb(tvboy::SOURCE).fact(match part {
                Mcu::U4 => Variant::Mc6801U4,
                Mcu::V0p => Variant::Hd6801V0P,
            })
        });
        rows.field(
            |fields| {
                Some(match fields.mcu {
                    Part::U4 => Variant::Mc6801U4,
                    Part::V0p => Variant::Hd6801V0P,
                })
            },
            inventory,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::facts::Table;

    const RETAIL: &str = "b7bde83f606060c8ef23f9db1ba426411a0f0dbc";
    const ROW: &str = r#"[[tvboy]]
hash = "b7bde83f606060c8ef23f9db1ba426411a0f0dbc"
source = "Synthetic override"
confidence = "single-source"
facts = { mcu = "u4" }
"#;

    #[test]
    fn tvboy_user_inventory_and_reviewed_evidence_are_ordered() {
        let hash =
            std::array::from_fn(|i| u8::from_str_radix(&RETAIL[2 * i..2 * i + 2], 16).unwrap());
        let table = || Table::load(format!("version = 1\n{ROW}").as_bytes()).unwrap();
        let mut facts = Catalogue {
            user: table(),
            reviewed: table(),
        };
        let part = facts.tvboy(&hash).unwrap();
        assert!(matches!(part.origin, Origin::User { .. }));
        assert_eq!(part.value, Variant::Mc6801U4);
        facts.user = Table::default();
        let part = facts.tvboy(&hash).unwrap();
        assert!(matches!(part.origin, Origin::Pcb(_)));
        assert_eq!(part.value, Variant::Hd6801V0P);
        assert!(facts.tvboy(&[0; 20]).is_none());
        let row = ROW.replace(RETAIL, &"00".repeat(20)).replace("u4", "v0p");
        facts.reviewed = Table::load(format!("version = 1\n{row}").as_bytes()).unwrap();
        assert!(matches!(
            facts.tvboy(&[0; 20]).unwrap().origin,
            Origin::Reviewed { .. }
        ));
    }

    #[test]
    fn tvboy_bad_rows_refuse_the_whole_file() {
        for invalid in [
            ROW.repeat(2),
            ROW.replace(RETAIL, "0000"),
            ROW.replace("u4", "6803"),
            ROW.replace("Synthetic override", "  "),
            ROW.replace("confidence", "claim"),
            ROW.replace("mcu =", "board ="),
            ROW.replace("mcu =", "clock = true, mcu ="),
        ] {
            assert!(Table::load(format!("version = 1\n{invalid}").as_bytes()).is_err());
        }
    }
}
