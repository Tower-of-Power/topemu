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
//!
//! The preset is chosen per system (#1223, plan r3 §2.7). [`resolve_shader`]
//! is the one reader, shared by the settings window and the presenter:
//!
//! 1. the game's override, saved as `shader` among the game's options (a
//!    game has exactly one system);
//! 2. the system's global choice, `shader.<system id>`, where the id is the
//!    stable library id of [`System::info`] (so 32X CD and Neo Geo CD have
//!    their own entries apart from 32X and Mega Drive);
//! 3. the global `shader` saved before #1223, read as it stands with no
//!    migration pass;
//! 4. the default preset, Off.
//!
//! The first layer that holds a value decides, whatever the value is: a saved
//! `off` stays off, [`CUSTOM`] draws the one preset file of the Video page
//! (`Config::shader_file`), and a saved name this build does not know (as from a
//! newer build) is drawn plain, as it always was, instead of falling through.
use std::{borrow::Cow, collections::BTreeMap, sync::LazyLock};
#[cfg(any(test, target_os = "linux", target_os = "macos"))]
use std::{collections::VecDeque, time::Duration};

use top_gfx::deinterlace::Interlace;
use top_host_api::{EnhancementClass, OptionCategory, OptionDef, OptionSet, OptionValue};
use top_runtime::{config::Config, input::Layout};
use top_session::MdSettings;
use top_ui::{game_list::System, settings::SettingsChange};

pub(crate) const DITHER_MD: &str = "md_dither_blending";
pub(crate) const DITHER_SMS: &str = "sms_dither_blending";
pub(crate) const DITHER_32X: &str = "32x_dither_blending";
pub(crate) const DITHER_GG: &str = "gg_dither_blending";
/// The 3DO's session has no option for it: the desktop owns this row.
pub(crate) const INTERLACE_TDO: &str = "tdo.interlace";
/// The SNES session hands out native fields; the desktop owns this row too.
pub(crate) const INTERLACE_SNES: &str = "snes.interlace";
pub(crate) const INTERLACE_PSX: &str = "psx.interlace";

/// The game's override, and the global entry saved before #1223.
pub(crate) const SHADER_KEY: &str = "shader";

/// The global shader entry of `system`: `shader.` and the system's stable
/// library id ([`System::info`]).
pub(crate) fn shader_key(system: System) -> &'static str {
    static KEYS: LazyLock<BTreeMap<System, String>> = LazyLock::new(|| {
        System::ROWS
            .iter()
            .map(|&system| (system, format!("shader.{}", system.info().key)))
            .collect()
    });
    &KEYS[&system]
}

/// Whether `key` is a shader entry: the game's or legacy `shader`, or a
/// system's `shader.<system id>`. The desktop draws these; the session never
/// sees them.
pub(crate) fn is_shader_key(key: &str) -> bool {
    key == SHADER_KEY
        || key
            .strip_prefix("shader.")
            .is_some_and(|id| System::from_key(id).is_some())
}

/// The layer that decided the shader in effect.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ShaderLayer {
    /// The game's override, `shader` among its options.
    Game,
    /// The system's global choice, `shader.<system id>`.
    System,
    /// The global `shader` saved before #1223.
    Legacy,
    /// Nothing saved: the default preset, Off.
    Default,
}

/// The shader setting in effect, as [`resolve_shader`] read it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct ShaderSetting<'a> {
    /// The saved value of the deciding layer, as stored; `None` at
    /// [`ShaderLayer::Default`].
    pub saved: Option<&'a str>,
    pub layer: ShaderLayer,
}

impl ShaderSetting<'_> {
    /// The preset to draw, built-in or [`CUSTOM`]: `None` for Off, for the
    /// default, and for a saved name this build does not know.
    pub(crate) fn preset(self) -> Option<&'static str> {
        let value = self.saved?;
        if value == CUSTOM {
            return Some(CUSTOM);
        }
        PRESETS[1..]
            .iter()
            .find(|(key, _)| *key == value)
            .map(|(key, _)| *key)
    }
}

/// The shader in effect for `game` on `system` (see the module notes for
/// the order). With no system, as with no game running, the system layer is
/// skipped and the legacy global entry decides.
pub(crate) fn resolve_shader<'a>(
    config: &'a Config,
    game: Option<&str>,
    system: Option<System>,
) -> ShaderSetting<'a> {
    let game = game
        .and_then(|key| config.game_options.get(key))
        .and_then(|options| options.get(SHADER_KEY))
        .map(String::as_str);
    match game {
        Some(saved) => ShaderSetting {
            saved: Some(saved),
            layer: ShaderLayer::Game,
        },
        None => global_shader(&config.options, system),
    }
}

/// The global layers of [`resolve_shader`] alone: what a game of `system`
/// inherits when it has no override of its own.
pub(crate) fn global_shader(
    options: &BTreeMap<String, String>,
    system: Option<System>,
) -> ShaderSetting<'_> {
    if let Some(saved) = system
        .and_then(|system| options.get(shader_key(system)))
        .map(String::as_str)
    {
        ShaderSetting {
            saved: Some(saved),
            layer: ShaderLayer::System,
        }
    } else if let Some(saved) = options.get(SHADER_KEY).map(String::as_str) {
        ShaderSetting {
            saved: Some(saved),
            layer: ShaderLayer::Legacy,
        }
    } else {
        ShaderSetting {
            saved: None,
            layer: ShaderLayer::Default,
        }
    }
}

/// The global layer as the settings window shows it on `system`'s pages.
/// The window's Shader row is keyed `shader` in both layers; here its global
/// value is the system's resolved one, so the row, its "Global:" note and a
/// game's inherited value all read [`global_shader`]. Borrowed unless the
/// system's entry differs from the legacy one.
pub(crate) fn settings_global_view(
    options: &BTreeMap<String, String>,
    system: System,
) -> Cow<'_, BTreeMap<String, String>> {
    match global_shader(options, Some(system)) {
        ShaderSetting {
            saved: Some(value),
            layer: ShaderLayer::System,
        } if options.get(SHADER_KEY).map(String::as_str) != Some(value) => {
            let mut view = options.clone();
            view.insert(SHADER_KEY.into(), value.to_owned());
            Cow::Owned(view)
        }
        _ => Cow::Borrowed(options),
    }
}

/// Save a global edit of the Shader row under the page's system entry,
/// `shader_key` ([`SettingsSystem::shader_key`]). A game's edit, and its
/// "Use global" removal, stay on the game's `shader`.
pub(crate) fn scope_shader_changes(changes: &mut [SettingsChange], shader_key: &str) {
    for change in changes {
        if change.game.is_none() && change.key == SHADER_KEY {
            shader_key.clone_into(&mut change.key);
        }
    }
}

/// The built-in presets of F18, by `top_shader::BuiltIn::name`.
const PRESETS: [(&str, &str); 5] = [
    ("off", "Off"),
    ("scanlines", "Scanlines"),
    ("crt-beam", "CRT Beam"),
    ("scale2x", "Scale2x"),
    ("scale4x", "Scale4x"),
];

/// The choice that draws the player's own preset file.
pub(crate) const CUSTOM: &str = "custom";

/// The preset after `current` (or before it, going back), wrapping around.
/// [`CUSTOM`] comes last, when it has a file or is the current one. A
/// missing or unknown name counts as Off.
pub(crate) fn step_preset(current: Option<&str>, forward: bool, custom_file: bool) -> &'static str {
    let custom = (custom_file || current == Some(CUSTOM)).then_some(CUSTOM);
    let ring: Vec<_> = PRESETS.iter().map(|(key, _)| *key).chain(custom).collect();
    let at = current
        .and_then(|value| ring.iter().position(|key| *key == value))
        .unwrap_or(0);
    let step = if forward { 1 } else { ring.len() - 1 };
    ring[(at + step) % ring.len()]
}

/// A built-in preset's name, or `None` for Off, for [`CUSTOM`] and for a
/// name this build does not know.
pub(crate) fn preset_label(preset: Option<&str>) -> Option<String> {
    let value = preset?;
    PRESETS[1..]
        .iter()
        .find(|(key, _)| *key == value)
        .map(|(key, label)| top_ui::settings::option_text::keyed("option-shader", key, label))
}

/// Resolved settings metadata for one library system id.
/// Used by the global settings list, library games, and the running game.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct SettingsSystem {
    pub id: System,
    pub layout: Layout,
    pub shader_key: &'static str,
    pub shared_console: Option<&'static str>,
    pub shared_controls: Option<&'static str>,
    pub supports_enhanced_psg: bool,
}

/// The settings window's per-system schemas: each system's launcher-matched
/// options plus the desktop's own video rows. A row the session does not know
/// never reaches it.
pub(crate) struct DesktopOptions {
    ngcd: VideoOptions,
    tdo: VideoOptions,
    pcfx: VideoOptions,
    md: MdDesktopOptions,
    mars: MdDesktopOptions,
    x32cd: MdDesktopOptions,
    /// The row [`Self::set_cd_bios`] added to the three pages above.
    cd_bios: Option<OptionDef>,
    sms: VideoOptions,
    gg: VideoOptions,
    sg1000: VideoOptions,
    sc3000: VideoOptions,
    a2600: VideoOptions,
    a7800: VideoOptions,
    a5200: VideoOptions,
    a8: VideoOptions,
    jaguar: VideoOptions,
    jaguar_cd: VideoOptions,
    gb: VideoOptions,
    gba: VideoOptions,
    lynx: VideoOptions,
    /// The families that start through `top_runtime::family`.
    declared: Vec<(System, VideoOptions)>,
    cabinet: Option<(String, VideoOptions)>,
    odyssey: VideoOptions,
    intv: VideoOptions,
    psx: VideoOptions,
    dc: VideoOptions,
    vb: VideoOptions,
    /// The page of a system without options of its own.
    plain: VideoOptions,
    n64: VideoOptions,
    ngp: VideoOptions,
    neogeo: VideoOptions,
    snes: VideoOptions,
    nes: VideoOptions,
    pce: VideoOptions,
    pce_cd: VideoOptions,
    guest_diagnostics: OptionDef,
}

impl Default for DesktopOptions {
    #[allow(clippy::too_many_lines)] // Keep the system-specific video option catalog together.
    fn default() -> Self {
        let md = MdSettings::default();
        let mut schema = md.schema().to_vec();
        let at = schema
            .iter()
            .rposition(|option| option.category.as_deref() == Some("video"))
            .map_or(schema.len(), |last| last + 1);
        let shader = OptionDef {
            key: SHADER_KEY.into(),
            label: "Shader".into(),
            description: "A preset drawn over the game picture, never over the menus. It needs OpenGL; without it the picture is drawn plain.".into(),
            category: Some("video".into()),
            values: PRESETS
                .iter()
                .chain(&[(CUSTOM, "Custom preset")])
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
        };
        schema.insert(at, shader.clone());
        let video_category = md
            .categories()
            .iter()
            .find(|category| category.key == "video")
            .cloned()
            .expect("Mega Drive has a video category");
        let eight_bit = |board: top_session::SmsBoard| {
            let settings = top_session::SmsSettings::new(board);
            let mut rows: Vec<_> = settings
                .schema()
                .iter()
                .filter(|option| {
                    matches!(
                        option.category.as_deref(),
                        Some("video" | "hacks" | "controls")
                    ) && option.values.len() > 1
                })
                .cloned()
                .collect();
            if board == top_session::SmsBoard::Sms2ExportNtsc {
                rows.push(top_session::sms_tv_option());
            }
            rows.push(shader.clone());
            if !board.is_discrete_ti() {
                rows.push(top_gfx::dither::option(if board.is_gg() {
                    DITHER_GG
                } else {
                    DITHER_SMS
                }));
            }
            VideoOptions {
                rows,
                categories: md.categories().to_vec(),
                shader_context: None,
            }
        };
        let sms = eight_bit(top_session::SmsBoard::Sms2ExportNtsc);
        let gg = eight_bit(top_session::SmsBoard::GameGear3155378Ntsc);
        let sg1000 = eight_bit(top_session::SmsBoard::Sg1000Ntsc);
        let sc_computer = eight_bit(top_session::SmsBoard::Sc3000Ntsc);
        let a2600 = a2600_options(&shader);
        let a7800 = a7800_options(&shader);
        let a5200 = a5200_options(&shader);
        let a8 = a8_options(&shader);
        let jaguar = jaguar_options(false, &shader, video_category.clone());
        let jaguar_cd = jaguar_options(true, &shader, video_category.clone());
        let gb = gb_options(&shader);
        let gba = gba_options(&shader);
        let lynx = lynx_options(&shader);
        let declared = declared_options(&shader, &video_category);
        let odyssey = odyssey_options(&shader, video_category.clone());
        let intv = intv_options(&shader, video_category.clone());
        let psx = psx_options(&shader, video_category.clone());
        let dc = dc_options(&shader, video_category.clone());
        let vb = vb_options(&shader, video_category.clone());
        let plain = VideoOptions {
            rows: vec![shader.clone()],
            categories: vec![video_category.clone()],
            shader_context: None,
        };
        let n64 = n64_options(&shader, video_category.clone());
        let ngp = ngp_options(&shader);
        let neogeo = neogeo_options(&shader);
        let snes = snes_options(&shader, video_category.clone());
        let nes = nes_options(&shader);
        let pce = pce_options(&shader);
        let pce_cd = pce_cd_options(&shader);
        let mut mars = MdSettings::default();
        mars.add_s32x_hacks();
        let mut mars_schema = mars.schema().to_vec();
        mars_schema.insert(at, shader.clone());
        mars_schema.insert(at + 1, top_gfx::dither::option(DITHER_32X));
        schema.insert(at + 1, top_gfx::dither::option(DITHER_MD));
        let guest_diagnostics = crate::desktop::guest_option();
        mars_schema.push(guest_diagnostics.clone());
        schema.push(guest_diagnostics.clone());
        // Neo Geo CD's own shader row (#1223), on its Video tab; saved
        // globally as `shader.snk.ngcd`, apart from the cartridge systems.
        let mut tdo_rows = crate::launch::tdo::options();
        tdo_rows.push(shader.clone());
        let tdo = VideoOptions {
            rows: tdo_rows,
            categories: vec![crate::launch::tdo::category(), video_category.clone()],
            shader_context: None,
        };
        let mut pcfx_rows = crate::launch::pcfx::options();
        pcfx_rows.push(shader.clone());
        let pcfx = VideoOptions {
            rows: pcfx_rows,
            categories: vec![crate::launch::pcfx::category(), video_category.clone()],
            shader_context: None,
        };
        let mut ngcd_rows = crate::launch::ngcd::options().to_vec();
        ngcd_rows.push(shader.clone());
        let ngcd = VideoOptions {
            rows: ngcd_rows,
            // `set_ngcd_status` updates `categories[0]`, so General stays first.
            categories: vec![crate::launch::ngcd::category(), video_category],
            shader_context: None,
        };
        Self {
            x32cd: x32cd_options(&shader),
            cd_bios: None,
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
            sg1000,
            sc3000: sc_computer,
            ngcd,
            tdo,
            pcfx,
            a2600,
            a7800,
            a5200,
            a8,
            jaguar,
            jaguar_cd,
            gb,
            gba,
            lynx,
            declared,
            cabinet: None,
            odyssey,
            intv,
            psx,
            dc,
            vb,
            plain,
            n64,
            ngp,
            neogeo,
            snes,
            nes,
            pce,
            pce_cd,
            guest_diagnostics,
        }
    }
}

/// The Atari 2600 rows of the settings window: video, console and jacks,
/// with the desktop's shader beside the picture rows.
fn a2600_options(shader: &OptionDef) -> VideoOptions {
    let (categories, mut rows) = top_session::a2600_option_schema(true);
    let mut shader = shader.clone();
    shader.category = Some("video".into());
    let at = rows
        .iter()
        .rposition(|row| row.category.as_deref() == Some("video"))
        .map_or(rows.len(), |last| last + 1);
    rows.insert(at, shader);
    VideoOptions {
        rows,
        categories,
        shader_context: None,
    }
}

/// The Atari 7800 rows of the settings window: console, jacks and picture,
/// with the desktop's shader beside the picture rows.
fn a7800_options(shader: &OptionDef) -> VideoOptions {
    let (categories, mut rows) = top_runtime::launch::a7800::a7800_option_schema();
    let mut shader = shader.clone();
    shader.category = Some("video".into());
    rows.push(shader);
    VideoOptions {
        rows,
        categories,
        shader_context: None,
    }
}

/// The Atari 5200 rows: console, controller ports and picture, with the
/// desktop's shader beside the picture rows.
fn a5200_options(shader: &OptionDef) -> VideoOptions {
    let (categories, mut rows) = crate::launch::a5200::option_schema();
    rows.push(shader.clone());
    VideoOptions {
        rows,
        categories,
        shader_context: None,
    }
}

/// The Atari XEGS rows: console, controller ports, keyboard and picture,
/// with the desktop's shader beside the picture rows.
fn a8_options(shader: &OptionDef) -> VideoOptions {
    let (categories, mut rows) = crate::launch::a8::option_schema();
    rows.push(shader.clone());
    VideoOptions {
        rows,
        categories,
        shader_context: None,
    }
}

/// Game Boy and Game Boy Color settings: model, prefer-CGB, boot ROM mode,
/// developer power-on randomisation, run-ahead, DMG palette, LCD colour
/// correction, integer frame blending, and LCD presentation shader.
fn gb_options(shader: &OptionDef) -> VideoOptions {
    let (categories, mut rows) = top_runtime::launch::gb::gb_option_schema();
    let mut shader = shader.clone();
    shader.category = Some("video".into());
    "LCD presentation".clone_into(&mut shader.label);
    "A preset drawn over the screen, never over the menus. It needs OpenGL; without it the picture is drawn plain. DMG palette, colour correction and frame blending are separate options on this page."
        .clone_into(&mut shader.description);
    rows.push(shader);
    VideoOptions {
        rows,
        categories,
        shader_context: Some(GB_SHADER_CONTEXT),
    }
}

/// Game Boy Advance settings: BIOS, boot path, save type, cartridge clock,
/// screen model, frame blending and LCD presentation shader.
fn gba_options(shader: &OptionDef) -> VideoOptions {
    let (categories, mut rows) = top_runtime::launch::gba::gba_option_schema();
    let mut shader = shader.clone();
    shader.category = Some("video".into());
    "LCD presentation".clone_into(&mut shader.label);
    "A preset drawn over the screen, never over the menus. It needs OpenGL; without it the picture is drawn plain. Screen model and frame blending are separate options on this page."
        .clone_into(&mut shader.description);
    rows.push(shader);
    VideoOptions {
        rows,
        categories,
        shader_context: Some(GBA_SHADER_CONTEXT),
    }
}

/// Atari Lynx settings: hardware model, BLL direct-load toggle (`HACK-0029`),
/// display rotation, integer LCD ghosting, DAC profile, Follow the flip,
/// Lynx II backlight, and LCD presentation shader preset.
fn lynx_options(shader: &OptionDef) -> VideoOptions {
    let (categories, mut rows) = top_runtime::launch::lynx::lynx_option_schema();
    let mut shader = shader.clone();
    shader.category = Some("video".into());
    "LCD presentation".clone_into(&mut shader.label);
    "A preset drawn over the screen, never over the menus. It needs OpenGL; without it the picture is drawn plain. Rotation, ghosting and Follow the flip are separate options on this page."
        .clone_into(&mut shader.description);
    rows.push(shader);
    VideoOptions {
        rows,
        categories,
        shader_context: Some(LYNX_SHADER_CONTEXT),
    }
}

/// The settings of the declared families that have any, with the shader.
fn declared_options(
    shader: &OptionDef,
    video_category: &OptionCategory,
) -> Vec<(System, VideoOptions)> {
    top_runtime::family::FAMILIES
        .iter()
        .filter(|(_, runtime)| !runtime.options().is_empty())
        .map(|&(family, _)| {
            let (mut categories, mut rows) = crate::family::options(family);
            categories.push(video_category.clone());
            rows.push(shader.clone());
            let options = VideoOptions {
                rows,
                categories,
                shader_context: None,
            };
            (family.system(), options)
        })
        .collect()
}

/// Odyssey settings: the circuit board, the vertical hold and the shader.
fn odyssey_options(shader: &OptionDef, video_category: OptionCategory) -> VideoOptions {
    let (mut categories, mut rows) = crate::launch::odyssey::options();
    categories.push(video_category);
    rows.push(shader.clone());
    VideoOptions {
        rows,
        categories,
        shader_context: None,
    }
}

/// Intellivision settings: the console model, speech module and shader.
fn intv_options(shader: &OptionDef, video_category: OptionCategory) -> VideoOptions {
    let (mut categories, mut rows) = crate::launch::intv::options();
    categories.push(video_category);
    rows.push(shader.clone());
    VideoOptions {
        rows,
        categories,
        shader_context: None,
    }
}

/// `PlayStation` settings for the console region, shader and interlace.
fn psx_options(shader: &OptionDef, video_category: OptionCategory) -> VideoOptions {
    let (mut categories, mut rows) = crate::launch::psx::options();
    categories.push(video_category);
    rows.push(shader.clone());
    rows.push(top_gfx::deinterlace::option(INTERLACE_PSX, Interlace::Bob));
    VideoOptions {
        rows,
        categories,
        shader_context: None,
    }
}

/// Dreamcast settings: console region, broadcast, video cable, controllers,
/// renderer, internal resolution and shader.
fn dc_options(shader: &OptionDef, video_category: OptionCategory) -> VideoOptions {
    let (mut categories, mut rows) = crate::launch::dc::options();
    categories.push(video_category);
    rows.push(shader.clone());
    VideoOptions {
        rows,
        categories,
        shader_context: None,
    }
}

/// Nintendo 64 settings: the console, the cartridge and the four ports.
fn n64_options(shader: &OptionDef, video_category: OptionCategory) -> VideoOptions {
    let (mut categories, mut rows) = crate::launch::n64::options();
    categories.push(video_category);
    rows.push(shader.clone());
    VideoOptions {
        rows,
        categories,
        shader_context: None,
    }
}

/// Virtual Boy settings: how the two pictures are shown, and the shader.
fn vb_options(shader: &OptionDef, video_category: OptionCategory) -> VideoOptions {
    let mut rows = crate::launch::vb::options();
    rows.push(shader.clone());
    VideoOptions {
        rows,
        categories: vec![video_category],
        shader_context: None,
    }
}

/// Jaguar settings: the console and its boot ROM, the CD unit's rows on
/// Jaguar CD, clock, run-ahead, the two controller ports and the shader.
fn jaguar_options(cd: bool, shader: &OptionDef, video_category: OptionCategory) -> VideoOptions {
    let (mut categories, mut rows) = crate::launch::jag::options(cd);
    categories.push(video_category);
    rows.push(shader.clone());
    VideoOptions {
        rows,
        categories,
        shader_context: None,
    }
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
    shader.category = Some("video".into());
    "LCD presentation".clone_into(&mut shader.label);
    "A preset drawn over the screen, never over the menus. It needs OpenGL; without it the picture is drawn plain. LCD ghosting and the pixel grid are separate options on this page."
        .clone_into(&mut shader.description);
    rows.push(shader);
    // The row keeps the `shader` key but reads "LCD presentation" here.
    VideoOptions {
        rows,
        categories,
        shader_context: Some(NGP_SHADER_CONTEXT),
    }
}

/// Neo Geo AES/MVS cartridge settings: region, BIOS, clock, DIPs by class,
/// run-ahead, presentation-only 304-px crop (ADR-0005), and shader preset.
fn neogeo_options(shader: &OptionDef) -> VideoOptions {
    let (categories, mut rows) = top_session::neogeo_option_schema();
    rows.push(shader.clone());
    VideoOptions {
        rows,
        categories,
        shader_context: None,
    }
}

/// Super Nintendo / Super Famicom settings: region, console board row,
/// S-SMP IPL firmware, Port-2 device, run-ahead, shader preset, and interlace.
fn snes_options(shader: &OptionDef, video_category: OptionCategory) -> VideoOptions {
    let (mut categories, mut rows) = top_runtime::snes::option_schema();
    if !categories.iter().any(|category| category.key == "video") {
        categories.push(video_category);
    }
    rows.push(shader.clone());
    rows.push(top_gfx::deinterlace::option(
        INTERLACE_SNES,
        Interlace::Weave,
    ));
    VideoOptions {
        rows,
        categories,
        shader_context: None,
    }
}

/// NES / Famicom settings: region, console model, power-on RAM policy,
/// run-ahead, palette (including `.pal`), overscan crop, NTSC composite
/// filter, aspect ratio, expansion-audio mod, and shader preset.
fn nes_options(shader: &OptionDef) -> VideoOptions {
    let (categories, mut rows) = top_session::nes_option_schema();
    rows.push(shader.clone());
    VideoOptions {
        rows,
        categories,
        shader_context: None,
    }
}

/// PC Engine CD settings: the parts of the machine, display area, run-ahead,
/// the GT screen and the shader preset.
fn pce_cd_options(shader: &OptionDef) -> VideoOptions {
    let (categories, mut rows) = crate::launch::pce::disc_options();
    rows.push(shader.clone());
    VideoOptions {
        rows,
        categories,
        shader_context: None,
    }
}

/// PC Engine / `TurboGrafx`-16 settings: console and region, the file's bit
/// order, display area, run-ahead, the GT screen and the shader preset.
fn pce_options(shader: &OptionDef) -> VideoOptions {
    let (categories, mut rows) = crate::launch::pce::options();
    rows.push(shader.clone());
    VideoOptions {
        rows,
        categories,
        shader_context: None,
    }
}

fn x32cd_options(shader: &OptionDef) -> MdDesktopOptions {
    let md = MdSettings::default();
    let mut schema: Vec<_> = md
        .schema()
        .iter()
        .filter(|option| !matches!(option.key.as_str(), "md_tmss" | "run_ahead"))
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

impl DesktopOptions {
    pub fn guest_diagnostics(&self) -> &OptionDef {
        &self.guest_diagnostics
    }

    pub(crate) fn localize_tdo(&mut self, locale: &top_i18n::LocaleSnapshot) {
        let (mut rows, category) = top_i18n::with_locale(locale, || {
            (
                crate::launch::tdo::options(),
                crate::launch::tdo::category(),
            )
        });
        rows.extend(
            self.tdo
                .rows
                .iter()
                .filter(|row| row.key == SHADER_KEY)
                .cloned(),
        );
        self.tdo.rows = rows;
        if let Some(general) = self.tdo.categories.first_mut() {
            *general = category;
        }
    }

    /// Name the region Automatic gave the game whose settings are shown.
    pub fn set_automatic_region(&mut self, region: Option<top_session::CdRegion>) {
        for page in [&mut self.md, &mut self.mars, &mut self.x32cd] {
            page.md.detect_region(region);
        }
    }

    pub fn region_option(&self) -> &OptionDef {
        self.md
            .schema
            .iter()
            .find(|option| option.key == top_session::MD_REGION_KEY)
            .expect("Mega Drive has a region option")
    }

    /// Show the Mega CD BIOS of the game whose settings are open, below its
    /// region. The images come from the BIOS folder, so the row is not part
    /// of the fixed schema.
    pub fn set_cd_bios(&mut self, row: Option<OptionDef>) {
        if self.cd_bios == row {
            return;
        }
        for page in [&mut self.md, &mut self.mars, &mut self.x32cd] {
            if let Some(old) = &self.cd_bios {
                page.schema.retain(|option| option.key != old.key);
            }
            if let Some(row) = &row
                && let Some(region) = page
                    .schema
                    .iter()
                    .position(|option| option.key == top_session::MD_REGION_KEY)
            {
                page.schema.insert(region + 1, row.clone());
            }
        }
        self.cd_bios = row;
    }

    pub fn set_ngcd_status(&mut self, status: &crate::launch::ngcd::ProfileStatus) {
        let game = &mut self.ngcd.categories[0];
        if game.description != status.text {
            game.description.clone_from(&status.text);
        }
        for row in &mut self.ngcd.rows {
            if row.key == status.speed.key && *row != status.speed {
                row.clone_from(&status.speed);
            }
        }
    }

    pub fn for_system(&self, system: System) -> &dyn OptionSet {
        self.resolve(system).0
    }

    /// Cache one selected cabinet's switches alongside the global Arcade page.
    /// Both the library and a running game use the same primary medium key.
    pub fn set_cabinet(&mut self, key: &str) {
        if self.cabinet.as_ref().is_some_and(|(old, _)| old == key) {
            return;
        }
        let (mut categories, mut rows) =
            crate::family::arcade::DESKTOP.arrange(top_runtime::family::arcade::game_options(key));
        categories.extend_from_slice(&self.plain.categories);
        rows.extend_from_slice(&self.plain.rows);
        self.cabinet = Some((
            key.to_owned(),
            VideoOptions {
                rows,
                categories,
                shader_context: None,
            },
        ));
    }

    pub fn resolve_game(
        &self,
        system: System,
        key: Option<&str>,
    ) -> (&dyn OptionSet, SettingsSystem) {
        let (options, meta) = self.resolve(system);
        if system == System::Arcade
            && let Some((selected, page)) = &self.cabinet
            && key == Some(selected.as_str())
        {
            return (page, meta);
        }
        (options, meta)
    }

    #[allow(
        clippy::too_many_lines,
        clippy::match_wildcard_for_single_variants,
        reason = "One arm per system, and one for every system without options."
    )]
    pub fn resolve(&self, system: System) -> (&dyn OptionSet, SettingsSystem) {
        const MD_SHARED: &str = "Shared with Mega Drive, Mega CD, 32X, 32X CD and Mega LD.";
        const SMS_SHARED_CONTROLS: &str = "Shared with Master System, SG-1000 and SC-3000.";
        const NGP_SHARED: &str = "Shared with Neo Geo Pocket and Pocket Color.";
        const GB_SHARED: &str = "Shared with Game Boy and Game Boy Color.";
        const NES_SHARED: &str = "Shared with NES / Famicom and Famicom Disk System.";
        const JAG_SHARED: &str = "Shared with Jaguar and Jaguar CD.";

        let (options, layout, shared_console, shared_controls, supports_enhanced_psg): (
            &dyn OptionSet,
            Layout,
            Option<&'static str>,
            Option<&'static str>,
            bool,
        ) = match system {
            System::Atari2600 => (&self.a2600, Layout::Atari2600, None, None, false),
            System::Atari7800 => (&self.a7800, Layout::Atari7800, None, None, false),
            // The page declares its ports, so the layout has no table.
            System::Atari5200 => (&self.a5200, Layout::Declared, None, None, false),
            System::Jaguar | System::JaguarCd => (
                if system == System::JaguarCd {
                    &self.jaguar_cd
                } else {
                    &self.jaguar
                },
                Layout::Jaguar,
                Some(JAG_SHARED),
                Some(JAG_SHARED),
                false,
            ),
            System::S32x | System::X32Cd | System::MegaCd | System::MegaDrive | System::MegaLd => {
                let options = match system {
                    System::S32x => &self.mars,
                    System::X32Cd => &self.x32cd,
                    _ => &self.md,
                };
                (
                    options,
                    Layout::MegaDrive,
                    Some(MD_SHARED),
                    Some(MD_SHARED),
                    false,
                )
            }
            System::GameGear => (&self.gg, Layout::GameGear, None, None, true),
            System::MasterSystem => (
                &self.sms,
                Layout::MasterSystem,
                None,
                Some(SMS_SHARED_CONTROLS),
                true,
            ),
            System::Sc3000 => (
                &self.sc3000,
                Layout::MasterSystem,
                None,
                Some(SMS_SHARED_CONTROLS),
                false,
            ),
            System::Sg1000 => (
                &self.sg1000,
                Layout::MasterSystem,
                None,
                Some(SMS_SHARED_CONTROLS),
                false,
            ),
            System::NeoGeo => (&self.neogeo, Layout::NeoGeo, None, None, false),
            System::Nes | System::Fds => (
                &self.nes,
                Layout::Nes,
                Some(NES_SHARED),
                Some(NES_SHARED),
                false,
            ),
            System::Snes => (&self.snes, Layout::Snes, None, None, false),
            System::Tdo => (&self.tdo, Layout::Snes, None, None, false),
            System::Pcfx => (&self.pcfx, Layout::PcFx, None, None, false),
            System::NeoGeoCd => (&self.ngcd, Layout::NeoGeoCd, None, None, false),
            System::NeoGeoPocket | System::NeoGeoPocketColor => (
                &self.ngp,
                Layout::NeoGeoPocket,
                Some(NGP_SHARED),
                Some(NGP_SHARED),
                false,
            ),
            System::GameBoy | System::GameBoyColor => (
                &self.gb,
                Layout::GameBoy,
                Some(GB_SHARED),
                Some(GB_SHARED),
                false,
            ),
            System::GameBoyAdvance => (&self.gba, Layout::GameBoyAdvance, None, None, false),
            System::Lynx => (&self.lynx, Layout::Lynx, None, None, false),
            System::Odyssey => (&self.odyssey, Layout::Declared, None, None, false),
            System::Intellivision => (&self.intv, Layout::Declared, None, None, false),
            System::Psx => (&self.psx, Layout::Declared, None, None, false),
            System::Dc => (&self.dc, Layout::Declared, None, None, false),
            System::VirtualBoy => (&self.vb, Layout::Declared, None, None, false),
            System::N64 => (&self.n64, Layout::Declared, None, None, false),
            System::PcEngine | System::SuperGrafx => {
                (&self.pce, Layout::PcEngine, None, None, false)
            }
            System::PcEngineCd | System::PcEngineLd => {
                (&self.pce_cd, Layout::PcEngine, None, None, false)
            }
            System::Atari8Bit => (&self.a8, Layout::Declared, None, None, false),
            System::All => (&self.md, Layout::MegaDrive, None, None, false),
            // A family without an older layout declares its ports and controls
            // (ADR-0064 step 5, ADR-0065). Game.com and Odyssey² keep their
            // older layouts.
            _ => {
                let layout = match system {
                    System::Gamecom => Layout::Gamecom,
                    System::Odyssey2 => Layout::Odyssey2,
                    _ => Layout::Declared,
                };
                let mut declared = self.declared.iter();
                let options = declared.find(|(row, _)| *row == system);
                let options = options.map_or(&self.plain, |(_, options)| options);
                (options, layout, None, None, false)
            }
        };
        (
            options,
            SettingsSystem {
                id: system,
                layout,
                shader_key: shader_key(system),
                shared_console,
                shared_controls,
                supports_enhanced_psg,
            },
        )
    }
}

struct VideoOptions {
    rows: Vec<OptionDef>,
    categories: Vec<OptionCategory>,
    /// The label context of this page's `shader` row, when its English
    /// label is not the shared "Shader" (UX-B3).
    shader_context: Option<&'static str>,
}

/// The label context of the Pocket's `shader` row, "LCD presentation".
pub(crate) const NGP_SHADER_CONTEXT: &str = "ngp";
/// The label context of the Game Boy's `shader` row, "LCD presentation".
pub(crate) const GB_SHADER_CONTEXT: &str = "gb";
const LYNX_SHADER_CONTEXT: &str = "lynx";
/// The label context of the GBA's `shader` row, "LCD presentation".
const GBA_SHADER_CONTEXT: &str = "gba";

impl OptionSet for VideoOptions {
    // Only the Atari 5200 has conditional rows among these pages.
    fn visible_when(&self, key: &str) -> Option<(&str, &str)> {
        crate::launch::a5200::visible_when(key)
    }

    fn label_context(&self, key: &str, value: Option<&str>) -> Option<&str> {
        self.shader_context
            .filter(|_| key == SHADER_KEY && value.is_none())
    }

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
    fn dependent_edits<'a>(
        &self,
        key: &str,
        to: &str,
        current: &dyn Fn(&str) -> Option<&'a str>,
    ) -> Vec<(&str, String)> {
        self.md.dependent_edits(key, to, current)
    }
    fn redraws_held_picture(&self, key: &str) -> bool {
        self.md.redraws_held_picture(key)
    }
    fn label_context(&self, key: &str, value: Option<&str>) -> Option<&str> {
        self.md.label_context(key, value)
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

/// The preset to draw for `game` on `system`, through [`resolve_shader`].
/// An unknown saved name, as from a newer build, is off.
pub(crate) fn chosen(
    config: &Config,
    game: Option<&str>,
    system: Option<System>,
) -> Option<&'static str> {
    resolve_shader(config, game, system).preset()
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

/// How the running system's interlaced fields are shown. A system without the
/// option shows each picture as its session made it.
pub(crate) fn interlace_chosen(
    config: &Config,
    game: Option<&str>,
    system: Option<System>,
) -> Interlace {
    let (key, default) = match system {
        Some(
            System::MegaDrive | System::MegaCd | System::S32x | System::X32Cd | System::MegaLd,
        ) => (top_session::INTERLACE_KEY, Interlace::Bob),
        Some(System::Tdo) => (INTERLACE_TDO, Interlace::Weave),
        Some(System::Snes) => (INTERLACE_SNES, Interlace::Weave),
        Some(System::Psx) => (INTERLACE_PSX, Interlace::Bob),
        _ => return Interlace::Single,
    };
    game.and_then(|game| config.game_options.get(game))
        .and_then(|values| values.get(key))
        .or_else(|| config.options.get(key))
        .map_or(default, |value| Interlace::from(Some(value.as_str())))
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
    use super::{
        DITHER_32X, DITHER_GG, DITHER_MD, DITHER_SMS, DesktopOptions, GB_SHADER_CONTEXT, PRESETS,
        SHADER_KEY, ShaderLayer, ShaderSetting, Watchdog, chosen, global_shader, is_shader_key,
        resolve_shader, scope_shader_changes, settings_global_view, shader_key,
    };
    use std::{borrow::Cow, time::Duration};
    use top_host_api::{EnhancementClass, OptionSet};
    use top_runtime::config::Config;
    use top_ui::{
        game_list::System,
        settings::{ApplySetting, SettingsChange},
    };

    #[test]
    fn arcade_game_settings_only_show_the_selected_boards_switches() {
        let mut desktop = DesktopOptions::default();
        let test = crate::game_key(top_content::arcade::MARKER);
        let cps = crate::game_key(b"sf2ee");
        let frogger = crate::game_key(b"froggers1");
        let patrol = crate::game_key(b"mpatrol");
        let football = crate::game_key(b"vs10yard");
        let rider = crate::game_key(b"shtrider");
        let paperboy = crate::game_key(b"paperboy");
        let sprint = crate::game_key(b"ssprint");
        let skate = crate::game_key(b"720");
        let apb = crate::game_key(b"apb");
        let atomiswave = crate::game_key(b"dolphin");
        let naomi = crate::game_key(b"virnba");
        let mvs = format!("arcade-set-{}", "0".repeat(64));
        for (key, prefix, count) in [
            (&cps, "arcade_dip_", 24),
            (&frogger, "arcade_frogger_dip_", 8),
            (&patrol, "arcade_", 11),
            (&football, "arcade_", 12),
            (&rider, "arcade_", 6),
            (&paperboy, "arcade_", 9),
            (&sprint, "arcade_", 6),
            (&skate, "arcade_", 8),
            (&apb, "arcade_", 8),
            (&atomiswave, "arcade_sw", 2),
            (&naomi, "arcade_sw1_1", 1),
            (&test, "arcade_", 2),
            (&mvs, "neogeo_dip_", 7),
        ] {
            desktop.set_cabinet(key);
            let rows = desktop.resolve_game(System::Arcade, Some(key)).0.schema();
            assert_eq!(rows.len(), count + 1);
            assert_eq!(
                rows.iter()
                    .filter(|row| row.key.starts_with(prefix))
                    .count(),
                count
            );
            assert!(rows.iter().any(|row| row.key == SHADER_KEY));
        }
        let global = desktop.resolve_game(System::Arcade, None).0;
        assert!(global.value("arcade_dip_c_sw8").is_some());
        assert!(global.value("arcade_frogger_dip_7").is_some());
        assert_eq!(global.value("arcade_sw1"), Some("31khz"));
        assert_eq!(global.value("arcade_sw2"), Some("off"));
        assert_eq!(global.value("arcade_sw1_1"), Some("31khz"));
        assert!(global.value("arcade_coinage").is_some());
        assert!(global.value("neogeo_dip_freeze").is_some());
    }

    /// A page that wraps the options of a session answers as the session does.
    #[test]
    fn the_mega_drive_pages_pass_on_what_redraws_the_held_picture() {
        let desktop = DesktopOptions::default();
        for page in [&desktop.md, &desktop.mars, &desktop.x32cd] {
            assert!(page.redraws_held_picture(top_session::S32X_VIDEO_VIEW_KEY));
            assert!(!page.redraws_held_picture(SHADER_KEY));
        }
    }

    /// Every schema of our own families, as the settings pages and the
    /// sessions publish it. The options of a hosted libretro core are not
    /// here: they are another program's, carry no class, and `rc_libretro`
    /// judges them.
    #[test]
    fn every_family_option_has_a_class() {
        let desktop = DesktopOptions::default();
        let mut rows: Vec<_> = System::CATALOG
            .iter()
            .copied()
            .flat_map(|system| {
                let schema = desktop.for_system(system).schema().to_vec();
                schema
                    .into_iter()
                    .map(move |row| (format!("{system:?} page"), row))
            })
            .collect();
        for (schema, defs) in [
            ("Atari 2600", top_session::a2600_option_schema(true).1),
            ("Neo Geo", top_session::neogeo_option_schema().1),
            ("Neo Geo Pocket", top_session::ngp_option_schema().1),
            ("SNES", top_runtime::snes::option_schema().1),
            ("NES", top_session::nes_option_schema().1),
            ("Atari 5200", crate::launch::a5200::option_schema().1),
            ("Atari XEGS", crate::launch::a8::option_schema().1),
            (
                "Atari 7800",
                top_runtime::launch::a7800::a7800_option_schema().1,
            ),
            ("Game Boy", top_runtime::launch::gb::gb_option_schema().1),
            (
                "Game Boy Advance",
                top_runtime::launch::gba::gba_option_schema().1,
            ),
            ("Lynx", top_runtime::launch::lynx::lynx_option_schema().1),
            (
                "Game.com",
                crate::family::options(top_content::Family::Gamecom).1,
            ),
            (
                "Odyssey²",
                crate::family::options(top_content::Family::Odyssey2).1,
            ),
            ("Magnavox Odyssey", crate::launch::odyssey::options().1),
            ("Intellivision", crate::launch::intv::options().1),
            ("PlayStation", crate::launch::psx::options().1),
            ("Dreamcast", crate::launch::dc::options().1),
            ("Virtual Boy", crate::launch::vb::options()),
            ("PC Engine", crate::launch::pce::options().1),
            ("PC Engine CD", crate::launch::pce::disc_options().1),
            ("Jaguar", crate::launch::jag::options(false).1),
            ("Jaguar CD", crate::launch::jag::options(true).1),
            ("PC-FX", crate::launch::pcfx::options()),
            ("3DO", crate::launch::tdo::options()),
            ("Neo Geo CD", crate::launch::ngcd::options().to_vec()),
            ("Game Boy Camera", crate::desktop::gb_camera::options()),
        ] {
            rows.extend(defs.into_iter().map(|row| (schema.to_owned(), row)));
        }
        assert!(rows.len() > 100, "the walk found only {} rows", rows.len());
        for (schema, row) in rows {
            assert!(
                row.enhancement.is_some(),
                "{schema}: {} has no class",
                row.key
            );
            if row.key.ends_with("run_ahead") {
                assert_eq!(
                    row.enhancement,
                    Some(EnhancementClass::InformedPresentation),
                    "{schema}: {}",
                    row.key
                );
            }
        }
    }

    #[test]
    fn explicit_resolver_covers_all_catalog_systems_and_disc_and_sg_paths() {
        let desktop = DesktopOptions::default();
        for &system in System::CATALOG {
            let (options, meta) = desktop.resolve(system);
            assert_eq!(meta.id, system);
            assert_eq!(meta.shader_key, shader_key(system));
            // Every system's page has a Shader row on its Video tab (#1223).
            let row = options
                .schema()
                .iter()
                .find(|row| row.key == SHADER_KEY)
                .unwrap_or_else(|| panic!("{system:?} has a shader row"));
            assert_eq!(row.category.as_deref(), Some("video"), "{system:?}");
            // No "(System)" suffixes remain on dither rows.
            for row in options.schema() {
                if matches!(
                    row.key.as_str(),
                    DITHER_MD | DITHER_SMS | DITHER_32X | DITHER_GG
                ) {
                    assert_eq!(row.label, "Dither blending", "{system:?} {}", row.key);
                }
            }
        }
        // SG-1000 and SC-3000 resolve to SmsSettings-backed schemas, not MD.
        for system in [System::Sg1000, System::Sc3000] {
            let options = desktop.for_system(system);
            assert!(
                options
                    .schema()
                    .iter()
                    .any(|row| row.key == top_session::SMS_APERTURE_KEY),
                "{system:?}"
            );
            assert!(
                options.schema().iter().all(|row| row.key != "md_region"
                    && row.key != "md_dac_profile"
                    && row.key != top_host_api::ENHANCED_PSG_KEY),
                "{system:?}"
            );
        }
        let x32cd = desktop.for_system(System::X32Cd);
        assert!(
            x32cd
                .schema()
                .iter()
                .any(|row| row.key == "md_strict_video")
        );
        // Neo Geo CD keeps scoped firmware description on categories[0] ("general")
        // and its own shader row on "video" (#1223).
        let ngcd = desktop.for_system(System::NeoGeoCd);
        assert_eq!(ngcd.categories()[0].key, "general");
        let ngcd_shader = ngcd
            .schema()
            .iter()
            .find(|row| row.key == SHADER_KEY)
            .unwrap();
        assert_eq!(ngcd_shader.category.as_deref(), Some("video"));
        assert_eq!(
            ngcd_shader.enhancement,
            Some(EnhancementClass::FinalPresentation)
        );
        assert!(!ngcd_shader.takes_effect_on_load);
        assert!(
            ngcd.categories()
                .iter()
                .any(|category| category.key == "video"),
            "Neo Geo CD has a Video tab for its shader"
        );
    }

    #[test]
    fn no_legacy_profile_rows_bypass_the_qualified_selector() {
        let desktop = DesktopOptions::default();
        for system in [
            System::S32x,
            System::X32Cd,
            System::Tdo,
            System::Jaguar,
            System::JaguarCd,
        ] {
            assert!(
                desktop
                    .for_system(system)
                    .schema()
                    .iter()
                    .all(|row| !matches!(
                        row.key.as_str(),
                        top_session::X32CD_PROFILE_KEY
                            | top_session::TDO_EXECUTION_KEY
                            | top_host_api::JAG_EXECUTION_PROFILE_KEY
                    ))
            );
        }
    }

    #[test]
    fn both_pocket_rows_share_one_settings_page_with_boot_and_live_rows() {
        let desktop = DesktopOptions::default();
        for system in [System::NeoGeoPocket, System::NeoGeoPocketColor] {
            let options = desktop.for_system(system);
            let row = |key: &str| {
                options
                    .schema()
                    .iter()
                    .find(|option| option.key == key)
                    .unwrap_or_else(|| panic!("{key} is on the Pocket page"))
            };
            // The console, clock, HLE BIOS and profile reset are read at boot and live on General.
            for key in [
                top_session::NGP_MODEL_KEY,
                top_session::NGP_RTC_KEY,
                top_session::NGP_HLE_BIOS_KEY,
                crate::launch::ngp::FACTORY_KEY,
            ] {
                assert!(row(key).takes_effect_on_load, "{key}");
                assert_eq!(row(key).category.as_deref(), Some("general"), "{key}");
            }
            let hle = row(top_session::NGP_HLE_BIOS_KEY);
            assert_eq!(hle.default, "off");
            assert_eq!(hle.enhancement, Some(EnhancementClass::MachineAltering));
            assert!(!hle.allowed_in_integrity_mode());
            // Run-ahead is live on General; LCD and presentation are live on Video.
            assert!(!row(top_session::NGP_RUN_AHEAD_KEY).takes_effect_on_load);
            assert_eq!(
                row(top_session::NGP_RUN_AHEAD_KEY).category.as_deref(),
                Some("general")
            );
            for key in [
                top_session::NGP_LCD_GRID_KEY,
                top_session::NGP_LCD_GHOSTING_KEY,
            ] {
                let lcd = row(key);
                assert!(!lcd.takes_effect_on_load, "{key}");
                assert_eq!(lcd.category.as_deref(), Some("video"), "{key}");
                assert_eq!(lcd.default, "off");
                assert_eq!(lcd.enhancement, Some(EnhancementClass::FinalPresentation));
            }
            let picture = row(SHADER_KEY);
            assert_eq!(picture.label, "LCD presentation");
            assert_eq!(picture.category.as_deref(), Some("video"));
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
                    .any(|category| category.key == "general")
            );
            assert!(
                options
                    .categories()
                    .iter()
                    .any(|category| category.key == "video")
            );
        }
    }

    #[test]
    fn both_game_boy_rows_share_one_settings_page_with_boot_and_live_rows() {
        use top_runtime::launch::gb::{
            GB_BLEND_KEY, GB_BOOT_MODE_KEY, GB_CORRECTION_KEY, GB_MODEL_KEY, GB_ON_GBA_KEY,
            GB_PALETTE_KEY, GB_POWER_ON_RANDOM_KEY, GB_PREFER_CGB_KEY, GB_RTC_KEY,
            GB_RUN_AHEAD_KEY,
        };

        let desktop = DesktopOptions::default();
        for system in [System::GameBoy, System::GameBoyColor] {
            let options = desktop.for_system(system);
            let row = |key: &str| {
                options
                    .schema()
                    .iter()
                    .find(|option| option.key == key)
                    .unwrap_or_else(|| panic!("{key} is on the Game Boy page"))
            };
            for key in [
                GB_MODEL_KEY,
                GB_ON_GBA_KEY,
                GB_PREFER_CGB_KEY,
                GB_BOOT_MODE_KEY,
                GB_POWER_ON_RANDOM_KEY,
                GB_RTC_KEY,
            ] {
                assert!(row(key).takes_effect_on_load, "{key}");
                assert_eq!(row(key).category.as_deref(), Some("general"), "{key}");
            }
            let run_ahead = row(GB_RUN_AHEAD_KEY);
            assert!(!run_ahead.takes_effect_on_load);
            assert_eq!(run_ahead.category.as_deref(), Some("general"));
            assert_eq!(
                run_ahead.enhancement,
                Some(EnhancementClass::InformedPresentation)
            );
            assert!(!run_ahead.allowed_in_integrity_mode());

            for key in [GB_PALETTE_KEY, GB_CORRECTION_KEY, GB_BLEND_KEY] {
                let lcd = row(key);
                assert!(!lcd.takes_effect_on_load, "{key}");
                assert_eq!(lcd.category.as_deref(), Some("video"), "{key}");
                assert_eq!(lcd.enhancement, Some(EnhancementClass::FinalPresentation));
            }
            let picture = row(SHADER_KEY);
            assert_eq!(picture.label, "LCD presentation");
            assert_eq!(picture.category.as_deref(), Some("video"));
            assert_eq!(
                picture.enhancement,
                Some(EnhancementClass::FinalPresentation)
            );
            assert_eq!(
                options.label_context(SHADER_KEY, None),
                Some(GB_SHADER_CONTEXT)
            );
            assert_eq!(row(GB_MODEL_KEY).default, "auto");
            assert_eq!(row(GB_PREFER_CGB_KEY).default, "off");
            assert_eq!(row(GB_ON_GBA_KEY).default, "off");
            assert_eq!(row(GB_BOOT_MODE_KEY).default, "auto");
            assert_eq!(row(GB_POWER_ON_RANDOM_KEY).default, "off");
            assert_eq!(row(GB_PALETTE_KEY).default, "auto");
            assert_eq!(row(GB_CORRECTION_KEY).default, "off");
            assert_eq!(row(GB_BLEND_KEY).default, "off");
        }
    }

    #[test]
    fn the_video_page_lists_the_presets_with_a_per_game_choice() {
        let desktop = DesktopOptions::default();
        let options = desktop.for_system(System::MegaDrive);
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
        assert_eq!(
            labels,
            [
                "Off",
                "Scanlines",
                "CRT Beam",
                "Scale2x",
                "Scale4x",
                "Custom preset"
            ]
        );
        assert_eq!(options.value(SHADER_KEY), Some("off"));
        assert_eq!(
            options.value(crate::desktop::GUEST_DIAGNOSTICS_KEY),
            Some("on")
        );
        // Atari 2600 keeps its display/shader in video, jacks in controls, console in general.
        let a2600 = desktop.for_system(System::Atari2600);
        for key in top_session::A2600_PORT_KEYS {
            let row = a2600.schema().iter().find(|r| r.key == key).unwrap();
            assert_eq!(row.category.as_deref(), Some("controls"));
        }
        assert_eq!(
            options.schema().len(),
            top_session::MdSettings::default().schema().len() + 3
        );
        assert!(
            options
                .schema()
                .iter()
                .filter(|option| option.category.as_deref() == Some("video"))
                .all(|option| !option.key.starts_with("a2600_")),
            "the Atari 2600 rows stay out of the Mega Drive Video tab"
        );

        let md = Some(System::MegaDrive);
        let mut config = Config::default();
        assert_eq!(chosen(&config, None, None), None);
        assert_eq!(chosen(&config, None, md), None);
        config.options.insert(SHADER_KEY.into(), "scanlines".into());
        assert_eq!(chosen(&config, Some("game"), md), Some("scanlines"));
        config
            .game_options
            .entry("game".into())
            .or_default()
            .insert(SHADER_KEY.into(), "off".into());
        assert_eq!(chosen(&config, Some("game"), md), None);
        assert_eq!(chosen(&config, Some("other"), md), Some("scanlines"));
        config
            .options
            .insert(SHADER_KEY.into(), "newer-preset".into());
        assert_eq!(chosen(&config, Some("other"), md), None);
    }

    fn game_shader(config: &mut Config, game: &str, value: &str) {
        config
            .game_options
            .entry(game.into())
            .or_default()
            .insert(SHADER_KEY.into(), value.into());
    }

    #[test]
    fn system_shader_keys_are_the_stable_library_ids() {
        for &system in System::ROWS {
            let key = shader_key(system);
            assert_eq!(key, format!("shader.{}", system.info().key), "{system:?}");
            assert!(is_shader_key(key), "{key}");
        }
        assert_eq!(shader_key(System::X32Cd), "shader.sega.32xcd");
        assert_eq!(shader_key(System::NeoGeoCd), "shader.snk.ngcd");
        assert!(is_shader_key(SHADER_KEY));
        for other in ["shader.", "shader.nope", "shaders", "md_shader", DITHER_MD] {
            assert!(!is_shader_key(other), "{other}");
        }
    }

    /// Each layer in turn: the game's override, `shader.<system>`, the
    /// legacy global `shader`, then the default; removing a layer falls
    /// back to the next one.
    #[test]
    fn the_shader_resolves_game_then_system_then_legacy_then_default() {
        let md = Some(System::MegaDrive);
        let mut config = Config::default();
        assert_eq!(
            resolve_shader(&config, Some("game"), md),
            ShaderSetting {
                saved: None,
                layer: ShaderLayer::Default
            }
        );
        assert_eq!(chosen(&config, Some("game"), md), None);

        config.options.insert(SHADER_KEY.into(), "scanlines".into());
        let legacy = resolve_shader(&config, Some("game"), md);
        assert_eq!(legacy.layer, ShaderLayer::Legacy);
        assert_eq!(legacy.preset(), Some("scanlines"));

        config
            .options
            .insert(shader_key(System::MegaDrive).into(), "scale2x".into());
        let system = resolve_shader(&config, Some("game"), md);
        assert_eq!(system.layer, ShaderLayer::System);
        assert_eq!(system.preset(), Some("scale2x"));
        // No system known (no game running): the legacy entry decides.
        assert_eq!(chosen(&config, None, None), Some("scanlines"));

        game_shader(&mut config, "game", "scale4x");
        let game = resolve_shader(&config, Some("game"), md);
        assert_eq!(game.layer, ShaderLayer::Game);
        assert_eq!(game.preset(), Some("scale4x"));
        // Another game of the system inherits the system entry.
        assert_eq!(chosen(&config, Some("other"), md), Some("scale2x"));

        // Inherit by removal, one layer at a time.
        config
            .game_options
            .get_mut("game")
            .unwrap()
            .remove(SHADER_KEY);
        assert_eq!(chosen(&config, Some("game"), md), Some("scale2x"));
        config.options.remove(shader_key(System::MegaDrive));
        assert_eq!(chosen(&config, Some("game"), md), Some("scanlines"));
        config.options.remove(SHADER_KEY);
        assert_eq!(chosen(&config, Some("game"), md), None);
    }

    #[test]
    fn the_custom_preset_is_a_choice_of_its_own() {
        use super::{CUSTOM, step_preset};
        let mut config = Config::default();
        config.options.insert(SHADER_KEY.into(), CUSTOM.into());
        assert_eq!(chosen(&config, None, None), Some(CUSTOM));
        // Stepping reaches it only with a file, and always leaves it.
        assert_eq!(step_preset(Some("scale4x"), true, false), "off");
        assert_eq!(step_preset(Some("scale4x"), true, true), CUSTOM);
        assert_eq!(step_preset(None, false, true), CUSTOM);
        assert_eq!(step_preset(Some(CUSTOM), true, false), "off");
        assert_eq!(step_preset(Some(CUSTOM), false, false), "scale4x");
    }

    /// A saved `off` decides at its layer and never falls through.
    #[test]
    fn an_explicit_off_stays_off_at_the_game_and_the_system_layer() {
        let md = Some(System::MegaDrive);
        let mut config = Config::default();
        config.options.insert(SHADER_KEY.into(), "scanlines".into());
        config
            .options
            .insert(shader_key(System::MegaDrive).into(), "off".into());
        let system = resolve_shader(&config, Some("game"), md);
        assert_eq!(system.layer, ShaderLayer::System);
        assert_eq!(system.saved, Some("off"));
        assert_eq!(system.preset(), None);
        // Other systems still inherit the legacy entry.
        assert_eq!(
            chosen(&config, Some("game"), Some(System::S32x)),
            Some("scanlines")
        );

        config
            .options
            .insert(shader_key(System::MegaDrive).into(), "scale2x".into());
        game_shader(&mut config, "game", "off");
        let game = resolve_shader(&config, Some("game"), md);
        assert_eq!(game.layer, ShaderLayer::Game);
        assert_eq!(game.saved, Some("off"));
        assert_eq!(game.preset(), None);
    }

    /// A saved name this build does not know is drawn plain at its layer,
    /// as before #1223, and is kept as saved for the settings window's note.
    #[test]
    fn an_unknown_saved_preset_is_off_without_falling_through() {
        let md = Some(System::MegaDrive);
        let mut config = Config::default();
        config.options.insert(SHADER_KEY.into(), "scanlines".into());
        config
            .options
            .insert(shader_key(System::MegaDrive).into(), "newer-preset".into());
        let system = resolve_shader(&config, None, md);
        assert_eq!(system.layer, ShaderLayer::System);
        assert_eq!(system.saved, Some("newer-preset"));
        assert_eq!(system.preset(), None);

        config.options.remove(shader_key(System::MegaDrive));
        game_shader(&mut config, "game", "newer-preset");
        let game = resolve_shader(&config, Some("game"), md);
        assert_eq!(game.layer, ShaderLayer::Game);
        assert_eq!(game.preset(), None);
    }

    /// 32X CD and Neo Geo CD have their own entries: a 32X, Mega Drive or
    /// legacy choice reaches them only through the legacy fallback.
    #[test]
    fn disc_systems_resolve_apart_from_their_cartridge_siblings() {
        let mut config = Config::default();
        config.options.insert(SHADER_KEY.into(), "scanlines".into());
        config
            .options
            .insert(shader_key(System::MegaDrive).into(), "scale2x".into());
        config
            .options
            .insert(shader_key(System::S32x).into(), "scale4x".into());
        for system in [System::X32Cd, System::NeoGeoCd] {
            let setting = global_shader(&config.options, Some(system));
            assert_eq!(setting.layer, ShaderLayer::Legacy, "{system:?}");
            assert_eq!(setting.preset(), Some("scanlines"), "{system:?}");
        }
        config
            .options
            .insert(shader_key(System::X32Cd).into(), "off".into());
        config
            .options
            .insert(shader_key(System::NeoGeoCd).into(), "scale4x".into());
        assert_eq!(chosen(&config, None, Some(System::X32Cd)), None);
        assert_eq!(
            chosen(&config, None, Some(System::NeoGeoCd)),
            Some("scale4x")
        );
        assert_eq!(chosen(&config, None, Some(System::S32x)), Some("scale4x"));
        assert_eq!(
            chosen(&config, None, Some(System::MegaDrive)),
            Some("scale2x")
        );
        assert_eq!(
            chosen(&config, None, Some(System::MegaCd)),
            Some("scanlines")
        );
        // Editing Mega Drive's entry leaves both disc systems as they were.
        config
            .options
            .insert(shader_key(System::MegaDrive).into(), "off".into());
        assert_eq!(chosen(&config, None, Some(System::X32Cd)), None);
        assert_eq!(
            chosen(&config, None, Some(System::NeoGeoCd)),
            Some("scale4x")
        );
    }

    /// The settings window reads the same resolver: its global `shader`
    /// is the page system's resolved entry, and a global edit is saved
    /// under that system's key while a game's stays `shader`.
    #[test]
    fn the_settings_window_shows_and_saves_the_page_systems_entry() {
        let mut options = std::collections::BTreeMap::new();
        assert!(matches!(
            settings_global_view(&options, System::MegaDrive),
            Cow::Borrowed(_)
        ));
        options.insert(SHADER_KEY.to_owned(), "scanlines".to_owned());
        let view = settings_global_view(&options, System::NeoGeoCd);
        assert!(matches!(view, Cow::Borrowed(_)));
        assert_eq!(view.get(SHADER_KEY).map(String::as_str), Some("scanlines"));
        options.insert(shader_key(System::NeoGeoCd).to_owned(), "off".to_owned());
        let view = settings_global_view(&options, System::NeoGeoCd);
        assert_eq!(view.get(SHADER_KEY).map(String::as_str), Some("off"));
        assert_eq!(
            settings_global_view(&options, System::MegaDrive)
                .get(SHADER_KEY)
                .map(String::as_str),
            Some("scanlines")
        );
        // The stored map is never changed by the view.
        assert_eq!(
            options.get(SHADER_KEY).map(String::as_str),
            Some("scanlines")
        );

        let edit = |game: Option<&str>, key: &str, value: Option<&str>| SettingsChange {
            game: game.map(str::to_owned),
            key: key.into(),
            value: value.map(str::to_owned),
            apply: ApplySetting::Stored,
        };
        let mut changes = [
            edit(None, SHADER_KEY, Some("scale2x")),
            edit(Some("game"), SHADER_KEY, Some("scale4x")),
            edit(Some("game"), SHADER_KEY, None),
            edit(None, DITHER_MD, Some("blend")),
        ];
        scope_shader_changes(&mut changes, shader_key(System::NeoGeoCd));
        assert_eq!(
            changes,
            [
                edit(None, "shader.snk.ngcd", Some("scale2x")),
                edit(Some("game"), SHADER_KEY, Some("scale4x")),
                edit(Some("game"), SHADER_KEY, None),
                edit(None, DITHER_MD, Some("blend")),
            ]
        );
    }

    #[test]
    fn coleco_offers_both_console_profiles_at_next_start() {
        use top_runtime::launch::coleco::{VIDEO_KEY, profile};

        let desktop = DesktopOptions::default();
        let row = desktop
            .for_system(System::Coleco)
            .schema()
            .iter()
            .find(|row| row.key == VIDEO_KEY)
            .unwrap();
        assert_eq!(row.category.as_deref(), Some("general"));
        assert!(row.takes_effect_on_load);
        assert_eq!(row.default, "ntsc");
        let lines: Vec<_> = row
            .values
            .iter()
            .map(|value| profile(Some(&value.key)).video().lines_per_field())
            .collect();
        assert_eq!(lines, [262, 313]);
    }

    #[test]
    fn only_the_master_system_offers_a_video_standard() {
        let options = DesktopOptions::default();
        let find_tv = |system| {
            options
                .for_system(system)
                .schema()
                .iter()
                .find(|option| option.key == top_session::SMS_TV_KEY)
        };
        let sms = find_tv(System::MasterSystem).unwrap();
        for system in [
            System::MegaDrive,
            System::MegaCd,
            System::S32x,
            System::X32Cd,
        ] {
            assert!(find_tv(system).is_none());
            let schema = options.for_system(system).schema();
            assert!(schema.iter().any(|option| option.key == "md_region"));
        }
        assert_eq!(sms.category.as_deref(), Some("general"));
        assert!(sms.takes_effect_on_load);
        assert!(find_tv(System::GameGear).is_none());
        assert!(find_tv(System::Sg1000).is_none());
        assert!(find_tv(System::Sc3000).is_none());
    }

    #[test]
    fn gba_desktop_options_have_their_own_page_layout_and_shader() {
        let options = DesktopOptions::default();
        let (set, meta) = options.resolve(System::GameBoyAdvance);
        assert_eq!(meta.id, System::GameBoyAdvance);
        assert_eq!(meta.layout, top_runtime::input::Layout::GameBoyAdvance);
        assert_eq!(meta.shader_key, "shader.nintendo.gba");
        let keys: Vec<_> = set.schema().iter().map(|row| row.key.as_str()).collect();
        assert_eq!(
            keys,
            [
                top_runtime::launch::gba::GBA_BIOS_KEY,
                top_runtime::launch::gba::GBA_BOOT_KEY,
                top_runtime::launch::gba::GBA_SAVE_TYPE_KEY,
                top_runtime::launch::gba::GBA_CLOCK_KEY,
                top_runtime::launch::gba::GBA_RTC_KEY,
                top_runtime::launch::gba::GBA_LOG_PORTS_KEY,
                top_runtime::launch::gba::GBA_SCREEN_KEY,
                top_runtime::launch::gba::GBA_BLEND_KEY,
                SHADER_KEY,
            ]
        );
        assert_eq!(set.label_context(SHADER_KEY, None), Some("gba"));
    }

    #[test]
    fn lynx_desktop_options_expose_model_presentation_and_bll_controls() {
        let options = DesktopOptions::default();
        let (set, meta) = options.resolve(System::Lynx);
        assert_eq!(meta.id, System::Lynx);
        assert_eq!(meta.layout, top_runtime::input::Layout::Lynx);
        assert_eq!(meta.shader_key, "shader.atari.lynx");
        let keys: Vec<&str> = set.schema().iter().map(|opt| opt.key.as_str()).collect();
        assert_eq!(
            keys,
            [
                top_runtime::launch::lynx::LYNX_MODEL_KEY,
                top_runtime::launch::lynx::LYNX_BLL_DIRECT_LOAD_KEY,
                top_runtime::launch::lynx::LYNX_HLE_BOOT_KEY,
                top_runtime::launch::lynx::LYNX_ROTATION_KEY,
                top_runtime::launch::lynx::LYNX_GHOSTING_KEY,
                top_runtime::launch::lynx::LYNX_DAC_PROFILE_KEY,
                top_runtime::launch::lynx::LYNX_FOLLOW_FLIP_KEY,
                top_runtime::launch::lynx::LYNX_BACKLIGHT_KEY,
                SHADER_KEY,
            ]
        );
        let hle = set
            .schema()
            .iter()
            .find(|opt| opt.key == top_runtime::launch::lynx::LYNX_HLE_BOOT_KEY)
            .expect("lynx.hle_boot is on the Atari Lynx page");
        assert_eq!(hle.default, "off");
        assert_eq!(hle.category.as_deref(), Some("general"));
        assert!(hle.takes_effect_on_load);
        assert_eq!(hle.enhancement, Some(EnhancementClass::MachineAltering));
        assert!(!hle.allowed_in_integrity_mode());
    }

    #[test]
    fn dreamcast_desktop_options_expose_video_renderer_and_play_resolution() {
        use top_runtime::launch::dc::{INTERNAL_RESOLUTION_KEY, RENDERER_KEY};

        let options = DesktopOptions::default();
        let (set, meta) = options.resolve(System::Dc);
        assert_eq!(meta.id, System::Dc);
        assert_eq!(meta.shader_key, "shader.sega.dc");
        assert!(
            set.categories()
                .iter()
                .any(|category| category.key == "video"),
            "Dreamcast has a Video tab"
        );
        let row = |key: &str| {
            set.schema()
                .iter()
                .find(|opt| opt.key == key)
                .unwrap_or_else(|| panic!("{key} is on the Dreamcast page"))
        };
        let renderer = row(RENDERER_KEY);
        assert_eq!(renderer.default, "software");
        assert_eq!(renderer.category.as_deref(), Some("video"));
        assert!(renderer.takes_effect_on_load);
        assert_eq!(
            renderer.enhancement,
            Some(EnhancementClass::InformedPresentation)
        );
        assert!(!renderer.allowed_in_integrity_mode());
        assert_eq!(set.value(RENDERER_KEY), Some("software"));
        assert_eq!(renderer.values.len(), 1);

        let resolution = row(INTERNAL_RESOLUTION_KEY);
        assert_eq!(resolution.default, "1x");
        assert_eq!(resolution.category.as_deref(), Some("video"));
        assert!(resolution.takes_effect_on_load);
        assert_eq!(
            resolution.enhancement,
            Some(EnhancementClass::InformedPresentation)
        );
        assert!(!resolution.allowed_in_integrity_mode());
        assert_eq!(set.value(INTERNAL_RESOLUTION_KEY), Some("1x"));
        assert_eq!(resolution.values.len(), 1);

        let [unlocked_renderer, unlocked_resolution] =
            crate::launch::dc::render_options_for_availability(true, true);
        assert_eq!(unlocked_renderer.values.len(), 2);
        assert_eq!(unlocked_resolution.values.len(), 4);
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
