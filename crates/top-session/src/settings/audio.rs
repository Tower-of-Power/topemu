// SPDX-License-Identifier: MPL-2.0
use super::{MdSettings, TOGGLE, option};
use alloc::{
    format,
    string::{String, ToString},
    vec,
    vec::Vec,
};
use top_core::{MdAudioMix, MdBoardFilter};
use top_host_api::{EnhancementClass, EventError, OptionDef, OptionSet, OptionValue};

const PROFILE: &str = "md_mix_profile";
const FILTER: &str = "md_board_filter";
const CUSTOM_BOARD: &str = "md_custom_board";
const FM: &str = "md_fm_volume";
const PSG: &str = "md_psg_volume";
const SOURCES: [(&str, &str); 11] = [
    ("md_fm_1", "FM channel 1"),
    ("md_fm_2", "FM channel 2"),
    ("md_fm_3", "FM channel 3"),
    ("md_fm_4", "FM channel 4"),
    ("md_fm_5", "FM channel 5"),
    ("md_fm_6", "FM channel 6"),
    ("md_dac", "DAC"),
    ("md_psg_tone_0", "PSG tone 0"),
    ("md_psg_tone_1", "PSG tone 1"),
    ("md_psg_tone_2", "PSG tone 2"),
    ("md_psg_noise", "PSG noise"),
];

fn profiles() -> impl Iterator<Item = (&'static str, &'static str, u8)> {
    include_str!("../../../../docs/specs/md/audio-mix-profiles.md")
        .lines()
        .filter_map(|line| line.strip_prefix("| "))
        .filter_map(|row| {
            let mut cells = row.split('|').map(str::trim);
            Some((cells.next()?, cells.next()?, cells.next()?.parse().ok()?))
        })
}

pub(super) fn options() -> Vec<OptionDef> {
    let mut names: Vec<_> = profiles().map(|(key, label, _)| (key, label)).collect();
    let custom_board = option(CUSTOM_BOARD, "Filter model", "audio", &names, 0);
    names.push(("custom", "Custom"));
    let mut defs = vec![
        option(PROFILE, "Mix profile", "audio", &names, 0),
        option(FILTER, "Board filter", "audio", TOGGLE, 1),
        custom_board,
    ];
    let measured: Vec<_> = profiles()
        .map(|(_, _, p)| p)
        .chain(
            MdBoardFilter::PRESETS
                .into_iter()
                .filter_map(MdBoardFilter::psg_percent),
        )
        .collect();
    let percents: Vec<_> = (0u8..=200)
        .filter(|v| v % 5 == 0 || measured.contains(v))
        .map(|v| OptionValue {
            key: v.to_string(),
            label: format!("{v}%"),
        })
        .collect();
    for (key, label) in [(FM, "FM volume (including DAC)"), (PSG, "PSG volume")] {
        defs.push(OptionDef {
            values: percents.clone(),
            ..option(key, label, "audio", &[("100", "100%")], 0)
        });
    }
    for (key, label) in SOURCES {
        defs.push(option(key, label, "audio", TOGGLE, 1));
    }
    for def in &mut defs {
        def.takes_effect_on_load = false;
        def.enhancement = Some(EnhancementClass::InformedPresentation);
    }
    defs
}

pub(super) fn visible_when(key: &str) -> Option<(&'static str, &'static str)> {
    matches!(key, FM | PSG | CUSTOM_BOARD).then_some((PROFILE, "custom"))
}

fn preset_gain(key: &str, bypass_gain: u8, enabled: bool) -> u8 {
    if enabled {
        MdBoardFilter::from_key(key)
            .and_then(MdBoardFilter::psg_percent)
            .unwrap_or(bypass_gain)
    } else {
        bypass_gain
    }
}

pub(super) fn dependent_edits<'a>(
    key: &str,
    to: &str,
    current: &dyn Fn(&str) -> Option<&'a str>,
) -> Vec<(&'static str, String)> {
    if key == PROFILE
        && to == "custom"
        && let Some((from, _, p)) = profiles().find(|(k, _, _)| Some(*k) == current(PROFILE))
    {
        let gain = preset_gain(from, p, current(FILTER) != Some("off"));
        return vec![
            (CUSTOM_BOARD, from.into()),
            (FM, "100".into()),
            (PSG, gain.to_string()),
        ];
    }
    Vec::new()
}

impl MdSettings {
    /// Output shaping is a listening preference (ADR-0005). Custom keeps
    /// the original preset even when the filter is temporarily disabled.
    #[must_use]
    pub fn board_filter(&self) -> MdBoardFilter {
        if self.value(FILTER) == Some("off") {
            return MdBoardFilter::Bypass;
        }
        let key = match self.value(PROFILE) {
            Some("custom") => self.value(CUSTOM_BOARD),
            profile => profile,
        };
        key.and_then(MdBoardFilter::from_key)
            .unwrap_or(MdBoardFilter::COMMON)
    }

    #[must_use]
    pub fn is_audio_option(&self, key: &str) -> bool {
        self.definition(key)
            .is_some_and(|o| o.category.as_deref() == Some("audio"))
    }

    /// Apply an explicit audio edit, including initialization of Custom gains.
    /// # Errors
    /// Unknown audio option or value.
    pub fn select_audio(&mut self, key: &str, value: &str) -> Result<(), EventError> {
        if !self.is_audio_option(key) {
            return Err(EventError::Unsupported);
        }
        let seeds = dependent_edits(key, value, &|k| self.value(k));
        self.select(key, value)?;
        for (k, v) in seeds {
            self.select(k, &v)?;
        }
        Ok(())
    }

    pub(crate) const fn enhanced_mix(&self) -> bool {
        self.enhanced_mix
    }

    pub(super) fn audio_enhanced(&self) -> bool {
        self.value(PROFILE) != Some("model1_va3")
            || self.value(FILTER) == Some("off")
            || SOURCES
                .iter()
                .any(|(key, _)| self.value(key) == Some("off"))
    }

    /// # Panics
    /// If this build's preset table or gain schema is internally inconsistent.
    #[must_use]
    pub fn audio_mix(&self) -> MdAudioMix {
        let profile = self.value(PROFILE);
        let (fm_percent, psg_percent) = if profile == Some("custom") {
            let gain = |k| {
                self.value(k)
                    .and_then(|v| v.parse().ok())
                    .expect("validated percentage")
            };
            (gain(FM), gain(PSG))
        } else {
            let (key, _, gain) = profiles()
                .find(|(k, _, _)| Some(*k) == profile)
                .expect("validated hardware profile");
            (
                100,
                preset_gain(key, gain, self.value(FILTER) != Some("off")),
            )
        };
        let mask = |sources: &[(&str, &str)]| {
            sources.iter().enumerate().fold(0, |bits, (i, (k, _))| {
                bits | (u8::from(self.value(k) == Some("on")) << i)
            })
        };
        MdAudioMix {
            fm_percent,
            psg_percent,
            fm_enabled: mask(&SOURCES[..7]),
            psg_enabled: mask(&SOURCES[7..]),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn presets_initialize_custom_and_mutes_are_independent() {
        let mut settings = MdSettings::portable();
        assert_eq!(settings.audio_mix(), MdAudioMix::VA3);
        assert!(!settings.audio_enhanced());
        assert_eq!(settings.board_filter(), MdBoardFilter::COMMON);
        assert_eq!(profiles().count(), MdBoardFilter::PRESETS.len());
        for (key, _, raw) in profiles() {
            let board = MdBoardFilter::from_key(key).unwrap();
            for (switch, filter, gain) in [
                ("off", MdBoardFilter::Bypass, raw),
                ("on", board, board.psg_percent().unwrap()),
            ] {
                settings.select_audio(FILTER, switch).unwrap();
                settings.select_audio(PROFILE, key).unwrap();
                assert_eq!(settings.board_filter(), filter);
                assert_eq!(settings.audio_mix().psg_percent, gain);
                assert_eq!(
                    settings.audio_enhanced(),
                    key != "model1_va3" || switch == "off"
                );
                settings.select_audio(PROFILE, "custom").unwrap();
                assert!(settings.audio_enhanced());
                assert_eq!(settings.board_filter(), filter);
                assert_eq!(settings.audio_mix().psg_percent, gain);
                assert_eq!(settings.audio_mix().fm_percent, 100);
                settings.select_audio(FM, "200").unwrap();
                settings.select_audio(PSG, "0").unwrap();
                settings.select_audio(FILTER, "on").unwrap();
                assert_eq!(settings.board_filter(), board);
                assert_eq!(settings.audio_mix().psg_percent, 0);
            }
        }
        for (i, (key, _)) in SOURCES.iter().enumerate() {
            settings.select_audio(key, "off").unwrap();
            let mix = settings.audio_mix();
            assert_eq!(
                u16::from(mix.fm_enabled) | (u16::from(mix.psg_enabled) << 7),
                0x7ff ^ (1 << i)
            );
            settings.select_audio(key, "on").unwrap();
        }
    }
}
