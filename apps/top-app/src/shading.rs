// SPDX-License-Identifier: MPL-2.0
//! The desktop's shader preset (Q88). With a preset selected the window
//! presents through `top-gfx-gl` on a GL context the shell makes on its own
//! window (`desktop::gl`); with none it presents through SDL as before.
//! The review of reference 337 measured the first design, a worker that drew the
//! preset off screen and read the picture back, missing most fields on a
//! busy host; drawing on the window copies nothing back.
//!
//! The preset is built on a helper thread while SDL keeps the window; the
//! presenter then draws on the UI thread (ADR-0014 §5, plan 2.5).
//! [`Watchdog`] judges the preset's GPU time, so that a GPU that cannot run
//! it falls back to the SDL presenter with a message saying why, and a busy
//! host does not.
use std::collections::BTreeMap;
#[cfg(any(test, target_os = "linux", target_os = "macos"))]
use std::{collections::VecDeque, time::Duration};

use top_host_api::{EnhancementClass, OptionCategory, OptionDef, OptionSet, OptionValue};
use top_runtime::config::Config;
use top_session::MdSettings;

pub(crate) const DITHER_MD: &str = "md_dither_blending";
pub(crate) const DITHER_SMS: &str = "sms_dither_blending";
pub(crate) const DITHER_32X: &str = "32x_dither_blending";
pub(crate) const DITHER_GG: &str = "gg_dither_blending";

pub(crate) const SHADER_KEY: &str = "shader";

/// The built-in presets of F18, by `top_shader::BuiltIn::name`.
const PRESETS: [(&str, &str); 4] = [
    ("off", "Off"),
    ("scanlines", "Scanlines"),
    ("scale2x", "Scale2x"),
    ("scale4x", "Scale4x"),
];

/// The settings window's schema: the session's options and the desktop's
/// own video rows. A row the session does not know never reaches it.
pub(crate) struct DesktopOptions {
    global: MdDesktopOptions,
    ngcd: VideoOptions,
    md: MdDesktopOptions,
    mars: MdDesktopOptions,
    x32cd: MdDesktopOptions,
    sms: VideoOptions,
    gg: VideoOptions,
    a2600: VideoOptions,
    ngp: VideoOptions,
}

impl Default for DesktopOptions {
    fn default() -> Self {
        let md = MdSettings::default();
        let mut schema = md.schema().to_vec();
        let at = schema
            .iter()
            .rposition(|option| option.category.as_deref() == Some("video"))
            .map_or(schema.len(), |last| last + 1);
        schema.insert(
            at,
            OptionDef {
                key: SHADER_KEY.into(),
                label: "Shader".into(),
                description: "A preset drawn over the game picture, never over the menus. It needs OpenGL; without it the picture is drawn plain.".into(),
                category: Some("video".into()),
                values: PRESETS
                    .iter()
                    .map(|&(key, label)| OptionValue {
                        key: key.into(),
                        label: label.into(),
                    })
                    .collect(),
                default: PRESETS[0].0.into(),
                takes_effect_on_load: false,
                // ADR-0005: a shader is final presentation, allowed in
                // integrity mode.
                enhancement: Some(EnhancementClass::FinalPresentation),
            },
        );
        let eight_bit = |board| {
            let settings = top_session::SmsSettings::new(board);
            let mut rows: Vec<_> = settings
                .schema()
                .iter()
                .filter(|option| {
                    option.category.as_deref() == Some("video") && option.values.len() > 1
                })
                .cloned()
                .collect();
            if !board.is_gg() {
                let mut tv = md
                    .schema()
                    .iter()
                    .find(|option| option.key == "md_region")
                    .expect("Mega Drive has a video standard option")
                    .clone();
                tv.category = Some("video".into());
                rows.push(tv);
            }
            rows.push(schema[at].clone());
            rows.push(top_gfx::dither::option(if board.is_gg() {
                DITHER_GG
            } else {
                DITHER_SMS
            }));
            VideoOptions {
                rows,
                categories: md
                    .categories()
                    .iter()
                    .filter(|category| category.key == "video")
                    .cloned()
                    .collect(),
            }
        };
        let sms = eight_bit(top_session::SmsBoard::Sms2ExportNtsc);
        let gg = eight_bit(top_session::SmsBoard::GameGear3155378Ntsc);
        let a2600 = a2600_options(&schema[at]);
        let ngp = ngp_options(&schema[at]);
        let mut mars = MdSettings::default();
        mars.add_s32x_hacks();
        let mut mars_schema = mars.schema().to_vec();
        mars_schema.insert(at, schema[at].clone());
        mars_schema.insert(at + 1, top_gfx::dither::option(DITHER_32X));
        schema.insert(at + 1, top_gfx::dither::option(DITHER_MD));
        mars_schema.push(crate::desktop::guest_option());
        schema.push(crate::desktop::guest_option());
        let ngcd = VideoOptions {
            rows: crate::launch::ngcd::options().to_vec(),
            categories: vec![crate::launch::ngcd::category()],
        };
        Self {
            global: global_options(&md, &schema, at, [&ngcd, &a2600, &ngp]),
            x32cd: x32cd_options(&schema[at]),
            md: MdDesktopOptions {
                categories: md.categories().to_vec(),
                md,
                schema,
            },
            mars: MdDesktopOptions {
                categories: mars.categories().to_vec(),
                md: mars,
                schema: mars_schema,
            },
            sms,
            gg,
            ngcd,
            a2600,
            ngp,
        }
    }
}

/// The Atari 2600 rows of the settings window: the display, the console and
/// the jacks, with the desktop's shader beside the picture rows.
fn a2600_options(shader: &OptionDef) -> VideoOptions {
    let (categories, mut rows) = top_session::a2600_option_schema(true);
    let mut shader = shader.clone();
    shader.category = Some("a2600_display".into());
    let at = rows
        .iter()
        .rposition(|row| row.category.as_deref() == Some("a2600_display"))
        .map_or(rows.len(), |last| last + 1);
    rows.insert(at, shader);
    VideoOptions { rows, categories }
}

/// The Pocket's rows of the settings window: the console, its clock and
/// profile, run-ahead, and the picture's presentation. The console and the
/// clock are read at boot; the rest apply at once.
fn ngp_options(shader: &OptionDef) -> VideoOptions {
    let (categories, mut rows) = top_session::ngp_option_schema();
    let at = rows
        .iter()
        .position(|row| row.key == top_session::NGP_RUN_AHEAD_KEY)
        .unwrap_or(rows.len());
    rows.insert(at, crate::launch::ngp::factory_option());
    let mut shader = shader.clone();
    shader.category = Some("ngp".into());
    "LCD presentation".clone_into(&mut shader.label);
    "A preset drawn over the screen, never over the menus. It needs OpenGL; without it the picture is drawn plain. LCD ghosting and the pixel grid are separate options on this page."
        .clone_into(&mut shader.description);
    rows.push(shader);
    VideoOptions { rows, categories }
}

fn x32cd_options(shader: &OptionDef) -> MdDesktopOptions {
    let mut md = MdSettings::default();
    md.add_x32cd_options();
    let mut schema: Vec<_> = md
        .schema()
        .iter()
        .filter(|option| {
            !matches!(
                option.key.as_str(),
                "md_tmss" | "md_strict_video" | "run_ahead"
            )
        })
        .cloned()
        .collect();
    let video = schema
        .iter()
        .rposition(|option| option.category.as_deref() == Some("video"))
        .map_or(schema.len(), |last| last + 1);
    schema.insert(video, shader.clone());
    schema.insert(video + 1, top_gfx::dither::option(DITHER_32X));
    MdDesktopOptions {
        categories: md.categories().to_vec(),
        md,
        schema,
    }
}

fn global_options(
    md: &MdSettings,
    schema: &[OptionDef],
    at: usize,
    [ngcd, a2600, ngp]: [&VideoOptions; 3],
) -> MdDesktopOptions {
    let mut schema = global_video_schema(schema, at);
    schema.extend(ngcd.rows.iter().cloned());
    // The Pocket's presentation row is the one global shader row already.
    schema.extend(ngp.rows.iter().filter(|row| row.key != SHADER_KEY).cloned());
    // The jacks live on the Controls page, which every layout shares.
    let console = |category: Option<&String>| category.is_none_or(|key| key != "input");
    schema.extend(
        a2600
            .rows
            .iter()
            .filter(|row| console(row.category.as_ref()))
            .cloned(),
    );
    let categories = md
        .categories()
        .iter()
        .cloned()
        .chain(ngcd.categories.iter().cloned())
        .chain(ngp.categories.iter().cloned())
        .chain(
            a2600
                .categories
                .iter()
                .filter(|category| category.key != "input")
                .cloned(),
        )
        .collect();
    MdDesktopOptions {
        md: md.clone(),
        schema,
        categories,
    }
}

fn global_video_schema(schema: &[OptionDef], at: usize) -> Vec<OptionDef> {
    let mut global_schema = schema.to_vec();
    for (offset, (key, system)) in [
        (DITHER_SMS, "Master System"),
        (DITHER_32X, "32X"),
        (DITHER_GG, "Game Gear"),
    ]
    .into_iter()
    .enumerate()
    {
        let mut row = top_gfx::dither::option(key);
        row.label = format!("Dither blending ({system})");
        global_schema.insert(at + 2 + offset, row);
    }
    global_schema[at + 1].label = "Dither blending (Mega Drive)".into();
    global_schema
}

impl DesktopOptions {
    pub fn set_ngcd_status(&mut self, status: &crate::launch::ngcd::ProfileStatus) {
        let game = &mut self.ngcd.categories[0];
        if game.description != status.text {
            game.description.clone_from(&status.text);
            if let Some(global) = self
                .global
                .categories
                .iter_mut()
                .find(|row| row.key == game.key)
            {
                global.description.clone_from(&status.text);
            }
        }
        for row in self.ngcd.rows.iter_mut().chain(&mut self.global.schema) {
            if row.key == status.speed.key && *row != status.speed {
                row.clone_from(&status.speed);
            }
        }
    }

    pub fn for_ngcd(&self) -> &dyn OptionSet {
        &self.ngcd
    }

    pub fn for_x32cd(&self) -> &dyn OptionSet {
        &self.x32cd
    }

    pub fn for_family(&self, family: Option<top_content::Family>) -> &dyn OptionSet {
        match family {
            Some(top_content::Family::NeoGeoCd) => &self.ngcd,
            Some(top_content::Family::MasterSystem) => &self.sms,
            Some(top_content::Family::GameGear) => &self.gg,
            Some(top_content::Family::S32x) => &self.mars,
            Some(top_content::Family::Atari2600) => &self.a2600,
            Some(top_content::Family::NeoGeoPocket | top_content::Family::NeoGeoPocketColor) => {
                &self.ngp
            }
            None => &self.global,
            _ => &self.md,
        }
    }
}

struct VideoOptions {
    rows: Vec<OptionDef>,
    categories: Vec<OptionCategory>,
}

impl OptionSet for VideoOptions {
    fn categories(&self) -> &[OptionCategory] {
        &self.categories
    }

    fn schema(&self) -> &[OptionDef] {
        &self.rows
    }

    fn value(&self, key: &str) -> Option<&str> {
        self.rows
            .iter()
            .find(|row| row.key == key)
            .map(|row| row.default.as_str())
    }
}

struct MdDesktopOptions {
    md: MdSettings,
    schema: Vec<OptionDef>,
    categories: Vec<OptionCategory>,
}

impl OptionSet for MdDesktopOptions {
    fn visible_when(&self, key: &str) -> Option<(&str, &str)> {
        self.md.visible_when(key)
    }
    fn dependent_edits(&self, key: &str, from: &str, to: &str) -> Vec<(&str, String)> {
        self.md.dependent_edits(key, from, to)
    }
    fn categories(&self) -> &[OptionCategory] {
        &self.categories
    }
    fn schema(&self) -> &[OptionDef] {
        &self.schema
    }
    fn value(&self, key: &str) -> Option<&str> {
        if matches!(key, DITHER_MD | DITHER_SMS | DITHER_32X | DITHER_GG) {
            Some("off")
        } else if key == SHADER_KEY {
            Some(PRESETS[0].0)
        } else if key == crate::desktop::GUEST_DIAGNOSTICS_KEY {
            Some("on")
        } else {
            self.md.value(key).or_else(|| {
                self.schema
                    .iter()
                    .find(|row| row.key == key)
                    .map(|row| row.default.as_str())
            })
        }
    }
}

/// The preset in effect: the game's override, else the global choice. An
/// unknown saved name, as from a newer build, is off.
pub(crate) fn chosen(config: &Config, game: Option<&str>) -> Option<&'static str> {
    let pick = |options: &BTreeMap<String, String>| options.get(SHADER_KEY).cloned();
    let value = game
        .and_then(|key| config.game_options.get(key))
        .and_then(pick)
        .or_else(|| pick(&config.options))?;
    PRESETS[1..]
        .iter()
        .find(|(key, _)| *key == value)
        .map(|(key, _)| *key)
}

/// Presentation preferences are kept outside the session's option set.
pub(crate) fn dither_chosen(
    config: &Config,
    game: Option<&str>,
    family: Option<top_content::Family>,
) -> top_gfx::dither::Mode {
    let key = match family {
        Some(top_content::Family::MasterSystem) => DITHER_SMS,
        Some(top_content::Family::S32x) => DITHER_32X,
        Some(top_content::Family::GameGear) => DITHER_GG,
        _ => DITHER_MD,
    };
    let value = game
        .and_then(|game| config.game_options.get(game))
        .and_then(|values| values.get(key))
        .or_else(|| config.options.get(key));
    top_gfx::dither::Mode::from(value.map(String::as_str))
}

/// Judges the `gl` presenter's GPU time per frame (the game through its
/// preset, the UI and the copy to the window), from GL timer queries. A busy
/// CPU does not lengthen it, so a host under load is not taken for a slow
/// GPU (review of reference 337: wall-clock time turned off Scale2x and Scale4x on
/// the Radeon). Only a sustained miss counts: half of the last 60 measured
/// fields over three quarters of a field.
#[cfg(any(test, target_os = "linux", target_os = "macos"))]
#[derive(Default)]
pub(crate) struct Watchdog {
    /// Whether each recent measured frame took too long.
    recent: VecDeque<bool>,
}

#[cfg(any(test, target_os = "linux", target_os = "macos"))]
impl Watchdog {
    const WINDOW: usize = 60;
    /// A frame may take this share of a field on the GPU.
    const SHARE: f32 = 0.75;

    /// Record one frame's GPU time.
    /// `Some((late, seen))` when the preset cannot keep up.
    pub(crate) fn record(&mut self, gpu: Duration, field: Duration) -> Option<(usize, usize)> {
        self.recent.push_back(gpu > field.mul_f32(Self::SHARE));
        if self.recent.len() > Self::WINDOW {
            self.recent.pop_front();
        }
        let late = self.recent.iter().filter(|late| **late).count();
        (late * 2 >= Self::WINDOW).then_some((late, self.recent.len()))
    }
}

#[cfg(test)]
mod tests {
    use super::{DesktopOptions, PRESETS, SHADER_KEY, Watchdog, chosen};
    use std::time::Duration;
    use top_host_api::{EnhancementClass, OptionSet};
    use top_runtime::config::Config;

    #[test]
    fn both_pocket_rows_share_one_settings_page_with_boot_and_live_rows() {
        use top_content::Family;
        let desktop = DesktopOptions::default();
        for family in [Family::NeoGeoPocket, Family::NeoGeoPocketColor] {
            let options = desktop.for_family(Some(family));
            let row = |key: &str| {
                options
                    .schema()
                    .iter()
                    .find(|option| option.key == key)
                    .unwrap_or_else(|| panic!("{key} is on the Pocket page"))
            };
            // The console, clock, HLE BIOS and profile reset are read at boot.
            for key in [
                top_session::NGP_MODEL_KEY,
                top_session::NGP_RTC_KEY,
                top_session::NGP_HLE_BIOS_KEY,
                crate::launch::ngp::FACTORY_KEY,
            ] {
                assert!(row(key).takes_effect_on_load, "{key}");
            }
            let hle = row(top_session::NGP_HLE_BIOS_KEY);
            assert_eq!(hle.default, "off");
            assert_eq!(hle.enhancement, Some(EnhancementClass::MachineAltering));
            assert!(!hle.allowed_in_integrity_mode());
            // Run-ahead, the LCD and the picture apply at once.
            assert!(!row(top_session::NGP_RUN_AHEAD_KEY).takes_effect_on_load);
            for key in [
                top_session::NGP_LCD_GRID_KEY,
                top_session::NGP_LCD_GHOSTING_KEY,
            ] {
                let lcd = row(key);
                assert!(!lcd.takes_effect_on_load, "{key}");
                assert_eq!(lcd.default, "off");
                assert_eq!(lcd.enhancement, Some(EnhancementClass::FinalPresentation));
            }
            let picture = row(SHADER_KEY);
            assert_eq!(picture.label, "LCD presentation");
            assert_eq!(
                picture.enhancement,
                Some(EnhancementClass::FinalPresentation)
            );
            let model = row(top_session::NGP_MODEL_KEY);
            assert_eq!(model.default, "auto");
            assert_eq!(
                model
                    .values
                    .iter()
                    .map(|value| value.key.as_str())
                    .collect::<Vec<_>>(),
                ["auto", "ngpc", "ngp"]
            );
            assert_eq!(row(top_session::NGP_RTC_KEY).default, "host");
            assert_eq!(row(crate::launch::ngp::FACTORY_KEY).default, "keep");
            assert!(
                options
                    .categories()
                    .iter()
                    .any(|category| category.key == "ngp")
            );
        }
        // The global page lists the same rows once, with the other systems'.
        let global = desktop.for_family(None);
        for key in [
            top_session::NGP_MODEL_KEY,
            top_session::NGP_RTC_KEY,
            top_session::NGP_HLE_BIOS_KEY,
            crate::launch::ngp::FACTORY_KEY,
            top_session::NGP_RUN_AHEAD_KEY,
        ] {
            assert_eq!(
                global.schema().iter().filter(|row| row.key == key).count(),
                1,
                "{key}"
            );
        }
        // The Atari 2600's rows already carry a second shader row; the Pocket
        // adds none.
        assert_eq!(
            global
                .schema()
                .iter()
                .filter(|row| row.key == SHADER_KEY)
                .count(),
            2
        );
    }

    #[test]
    fn the_video_page_lists_the_presets_with_a_per_game_choice() {
        let desktop = DesktopOptions::default();
        let options = desktop.for_family(None);
        let row = options
            .schema()
            .iter()
            .find(|option| option.key == SHADER_KEY)
            .unwrap();
        assert_eq!(row.category.as_deref(), Some("video"));
        assert_eq!(row.enhancement, Some(EnhancementClass::FinalPresentation));
        assert!(row.allowed_in_integrity_mode());
        assert!(!row.takes_effect_on_load);
        let labels: Vec<_> = row.values.iter().map(|v| v.label.as_str()).collect();
        assert_eq!(labels, ["Off", "Scanlines", "Scale2x", "Scale4x"]);
        assert_eq!(options.value(SHADER_KEY), Some("off"));
        assert_eq!(
            options.value(crate::desktop::GUEST_DIAGNOSTICS_KEY),
            Some("on")
        );
        // The session's rows are all still there, and so are the Atari 2600's
        // Display and Console rows, each in a category of its own. Its jacks
        // live on the Controls page and are not in this set.
        let a2600 = desktop
            .for_family(Some(top_content::Family::Atari2600))
            .schema()
            .iter()
            .filter(|option| option.category.as_deref() != Some("input"))
            .count();
        // The Pocket adds its console, clock, HLE BIOS, profile, LCD grid,
        // ghosting and run-ahead rows. Its shader row is the one already on the page.
        let pocket = desktop
            .for_family(Some(top_content::Family::NeoGeoPocket))
            .schema()
            .iter()
            .filter(|option| option.key != SHADER_KEY)
            .count();
        assert_eq!(pocket, 7);
        assert_eq!(
            options.schema().len(),
            top_session::MdSettings::default().schema().len()
                + 6
                + desktop.for_ngcd().schema().len()
                + a2600
                + pocket
        );
        assert!(
            options
                .schema()
                .iter()
                .filter(|option| option.category.as_deref() == Some("video"))
                .all(|option| !option.key.starts_with("a2600_")),
            "the Atari 2600 rows stay out of the shared Video category"
        );

        let mut config = Config::default();
        assert_eq!(chosen(&config, None), None);
        config.options.insert(SHADER_KEY.into(), "scanlines".into());
        assert_eq!(chosen(&config, Some("game")), Some("scanlines"));
        config
            .game_options
            .entry("game".into())
            .or_default()
            .insert(SHADER_KEY.into(), "off".into());
        assert_eq!(chosen(&config, Some("game")), None);
        assert_eq!(chosen(&config, Some("other")), Some("scanlines"));
        config
            .options
            .insert(SHADER_KEY.into(), "newer-preset".into());
        assert_eq!(chosen(&config, Some("other")), None);
    }

    #[test]
    fn sms_game_settings_offer_the_same_video_standard_as_md() {
        use top_content::Family;

        let options = DesktopOptions::default();
        let find_tv = |family| {
            options
                .for_family(Some(family))
                .schema()
                .iter()
                .find(|option| option.key == "md_region")
        };
        let sms = find_tv(Family::MasterSystem).unwrap();
        let md = find_tv(Family::MegaDrive).unwrap();
        assert_eq!(sms.values, md.values);
        assert_eq!(sms.default, md.default);
        assert!(sms.takes_effect_on_load);
        assert!(find_tv(Family::GameGear).is_none());
    }

    const FIELD: Duration = Duration::from_micros(16_683);

    fn run(watchdog: &mut Watchdog, gpu: impl IntoIterator<Item = u64>) -> Option<usize> {
        gpu.into_iter().enumerate().find_map(|(field, ms)| {
            watchdog
                .record(Duration::from_millis(ms), FIELD)
                .map(|_| field)
        })
    }

    /// A GPU that cannot run the preset in time (llvmpipe and Scale4x in
    /// the review: about 40 ms a field) falls back once the miss has lasted
    /// thirty fields: half a second.
    #[test]
    fn a_slow_gpu_falls_back_after_a_sustained_miss() {
        let mut watchdog = Watchdog::default();
        assert_eq!(run(&mut watchdog, [40; 100]), Some(29));
    }

    /// The review's case: a loaded host stretched the presenter's wall-clock
    /// time while the Radeon's passes stayed short. GPU time is what is
    /// judged, so the host's load never reaches it; short bursts of slow
    /// passes do not add up to a fallback either.
    #[test]
    fn a_busy_host_with_a_fast_gpu_is_left_alone() {
        let mut watchdog = Watchdog::default();
        assert_eq!(run(&mut watchdog, std::iter::repeat_n(1, 5000)), None);
        let bursts = (0..5000).map(|i| if i % 60 < 20 { 30 } else { 1 });
        assert_eq!(run(&mut watchdog, bursts), None);
    }

    /// Half the fields slow, sustained, is a preset this GPU cannot carry.
    #[test]
    fn half_the_fields_slow_falls_back() {
        let mut watchdog = Watchdog::default();
        let gpu = (0..1000).map(|i| if i % 2 == 0 { 30 } else { 1 });
        assert_eq!(run(&mut watchdog, gpu), Some(58));
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn preset_names_are_the_built_in_ones() {
        let names: Vec<_> = top_gfx_gl::BuiltIn::ALL.iter().map(|p| p.name()).collect();
        assert_eq!(
            names,
            PRESETS[1..].iter().map(|(key, _)| *key).collect::<Vec<_>>()
        );
    }
}
