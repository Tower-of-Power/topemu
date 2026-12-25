// SPDX-License-Identifier: MPL-2.0
//! Reads the console region that older settings files stored as a video
//! standard and a board. Each scope is rewritten in memory when the file is
//! opened and reaches the disk with the next save. Only the old values start
//! it, so a file already in the new form is left alone.

use std::collections::BTreeMap;

use super::Config;

const REGION: &str = "md_region";
const BOARD: &str = "md_board";
const SMS_TV: &str = "sms_tv";

type Options = BTreeMap<String, String>;

/// The older pair, as one scope resolves it.
#[derive(Clone, Copy, Default)]
struct Old {
    pal: bool,
    domestic: bool,
}

impl Old {
    /// `None` when `options` holds no older value. Otherwise the pair the
    /// older version would have used, over what the scope inherits.
    fn read(options: &Options, inherited: Self) -> Option<Self> {
        let pal = match options.get(REGION).map(String::as_str) {
            Some("ntsc") => Some(false),
            Some("pal") => Some(true),
            // A newer region is the user's choice, whatever board is beside it.
            Some(_) => return None,
            None => None,
        };
        let domestic = match options.get(BOARD).map(String::as_str) {
            Some("early" | "supplied") => Some(false),
            Some("early-japan") => Some(true),
            _ => None,
        };
        (pal.is_some() || domestic.is_some()).then(|| Self {
            pal: pal.unwrap_or(inherited.pal),
            domestic: domestic.unwrap_or(inherited.domestic),
        })
    }

    const fn region(self) -> &'static str {
        match (self.pal, self.domestic) {
            (true, _) => "europe",
            (false, true) => "japan",
            (false, false) => "usa",
        }
    }

    const fn mismatched(self) -> bool {
        self.pal && self.domestic
    }
}

pub(super) fn migrate(config: &mut Config) {
    let old = Old::read(&config.options, Old::default());
    let inherited = old.unwrap_or_default();
    // The Master System shared the key. Its value moves to its own.
    let global_tv = config.options.get(REGION).is_some_and(|tv| tv == "pal");
    if let Some(old) = old {
        write(&mut config.options, old, false);
        if global_tv {
            config.options.entry(SMS_TV.into()).or_insert("pal".into());
        }
    }
    let hosted = &config.libretro.game_cores;
    for (key, options) in &mut config.game_options {
        // A libretro core names its own options.
        if crate::content_key::is_libretro(key) || hosted.contains_key(key) {
            continue;
        }
        let Some(old) = Old::read(options, inherited) else {
            continue;
        };
        let tv = options.get(REGION).cloned();
        write(options, old, inherited.mismatched());
        if let Some(tv) = tv.filter(|tv| tv == "pal" || (tv == "ntsc" && global_tv)) {
            options.entry(SMS_TV.into()).or_insert(tv);
        }
    }
}

/// `inherited_strap` is set when the scope above keeps a domestic board at
/// 50 Hz, which this scope has to undo.
fn write(options: &mut Options, old: Old, inherited_strap: bool) {
    options.insert(REGION.into(), old.region().into());
    if options
        .get(BOARD)
        .is_some_and(|board| !matches!(board.as_str(), "supplied" | "early" | "early-japan"))
    {
        // Not a value the older version wrote.
        return;
    }
    if old.mismatched() {
        options.insert(BOARD.into(), "domestic".into());
    } else if inherited_strap {
        options.insert(BOARD.into(), "region".into());
    } else {
        options.remove(BOARD);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(pairs: &[(&str, &str)]) -> Options {
        pairs
            .iter()
            .map(|&(key, value)| (key.into(), value.into()))
            .collect()
    }

    fn migrated(global: &[(&str, &str)], game: &[(&str, &str)]) -> (Options, Options) {
        let mut config = Config {
            options: options(global),
            game_options: [("game".to_owned(), options(game))].into(),
            ..Config::default()
        };
        migrate(&mut config);
        let once = (config.options.clone(), config.game_options.clone());
        migrate(&mut config);
        assert_eq!(once, (config.options.clone(), config.game_options.clone()));
        (config.options, config.game_options["game"].clone())
    }

    #[test]
    fn each_older_pair_becomes_its_region() {
        for (old, new) in [
            (&[("md_region", "ntsc")][..], &[("md_region", "usa")][..]),
            (
                &[("md_region", "pal")],
                &[("md_region", "europe"), ("sms_tv", "pal")],
            ),
            (&[("md_board", "early-japan")], &[("md_region", "japan")]),
            (
                &[("md_region", "ntsc"), ("md_board", "early-japan")],
                &[("md_region", "japan")],
            ),
            (
                &[("md_region", "pal"), ("md_board", "early-japan")],
                &[
                    ("md_region", "europe"),
                    ("md_board", "domestic"),
                    ("sms_tv", "pal"),
                ],
            ),
        ] {
            assert_eq!(migrated(old, &[]).0, options(new), "global {old:?}");
            assert_eq!(migrated(&[], old).1, options(new), "game {old:?}");
        }
    }

    #[test]
    fn a_game_keeps_what_it_inherited() {
        let pal = [("md_region", "pal")];
        assert_eq!(
            migrated(&pal, &[("md_board", "early-japan")]).1,
            options(&[("md_region", "europe"), ("md_board", "domestic")])
        );
        assert_eq!(
            migrated(&pal, &[("md_region", "ntsc")]).1,
            options(&[("md_region", "usa"), ("sms_tv", "ntsc")])
        );
        let mismatched = [("md_region", "pal"), ("md_board", "early-japan")];
        assert_eq!(
            migrated(&mismatched, &[("md_board", "early")]).1,
            options(&[("md_region", "europe"), ("md_board", "region")])
        );
    }

    #[test]
    fn current_unknown_and_hosted_values_stay() {
        for kept in [
            &[][..],
            &[("md_region", "auto")],
            &[("md_region", "japan"), ("md_board", "export")],
            &[("md_region", "from-a-newer-version")],
            &[("md_region", "from-a-newer-version"), ("md_board", "early")],
        ] {
            assert_eq!(migrated(kept, kept), (options(kept), options(kept)));
        }
        let newer_board = ("md_board", "from-a-newer-version");
        assert_eq!(
            migrated(&[("md_region", "pal"), newer_board], &[]).0,
            options(&[("md_region", "europe"), newer_board, ("sms_tv", "pal")])
        );
        let pal = options(&[("md_region", "pal")]);
        let mut config = Config::default();
        config
            .libretro
            .game_cores
            .insert("pinned".into(), "core".into());
        for key in ["pinned", "libretro-core-game"] {
            config.game_options.insert(key.into(), pal.clone());
        }
        let before = config.clone();
        migrate(&mut config);
        assert_eq!(config, before);
    }
}
