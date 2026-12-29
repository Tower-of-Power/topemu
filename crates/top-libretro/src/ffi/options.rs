// SPDX-License-Identifier: MPL-2.0

use std::{
    ffi::{CStr, CString},
    ptr,
};

use top_cart::{
    identify::{Family, FamilyChoice, PBC_KEY, PBC_LABEL},
    sms::{BoardChoice, System},
};
use top_host_api::{
    CoreSession, EnhancementClass, HostEvent, HostEventKind, OptionCategory, OptionDef, OptionSet,
    OptionValue,
};
use top_libretro_abi as abi;
use top_session::{MdSettings, PbcLaunch, SmsBoard};

use super::{Environment, Session, message};

const FAMILY_KEY: &str = "top_system";
const FAMILY_CHOICES: [(&str, &str, FamilyChoice); 17] = [
    ("auto", "Auto", FamilyChoice::Auto),
    ("32x", "32X", FamilyChoice::Explicit(Family::S32x)),
    (
        "md",
        "Mega Drive",
        FamilyChoice::Explicit(Family::MegaDrive),
    ),
    (
        PBC_KEY,
        PBC_LABEL,
        FamilyChoice::Explicit(Family::MasterSystem),
    ),
    (
        "sms",
        "Master System",
        FamilyChoice::Explicit(Family::MasterSystem),
    ),
    ("gg", "Game Gear", FamilyChoice::Explicit(Family::GameGear)),
    (
        "a26",
        "Atari 2600",
        FamilyChoice::Explicit(Family::Atari2600),
    ),
    profile(SmsBoard::Sms1ExportNtsc, Family::MasterSystem),
    profile(SmsBoard::Sms2ExportNtsc, Family::MasterSystem),
    profile(SmsBoard::SmsJapanNtsc, Family::MasterSystem),
    profile(SmsBoard::Mark3Ntsc, Family::MasterSystem),
    profile(SmsBoard::Sms1ExportPal, Family::MasterSystem),
    profile(SmsBoard::Sms2ExportPal, Family::MasterSystem),
    profile(SmsBoard::Sg1000Ntsc, Family::Sg1000),
    profile(SmsBoard::Sg1000IiNtsc, Family::Sg1000),
    profile(SmsBoard::Sc3000Ntsc, Family::Sc3000),
    profile(SmsBoard::Sc3000Pal, Family::Sc3000),
];

const fn profile(board: SmsBoard, family: Family) -> (&'static str, &'static str, FamilyChoice) {
    (board.key(), board.label(), FamilyChoice::Explicit(family))
}

fn family_definition() -> OptionDef {
    OptionDef {
        key: FAMILY_KEY.into(),
        label: "Cartridge system".into(),
        description: "This choice applies to every cartridge you load until you change it. Choose Auto to detect the system for each cartridge.".into(),
        category: None,
        values: FAMILY_CHOICES
            .iter()
            .map(|&(key, label, _)| OptionValue {
                key: key.into(),
                label: label.into(),
            })
            .collect(),
        default: "auto".into(),
        takes_effect_on_load: true,
        enhancement: Some(EnhancementClass::Configuration),
    }
}

pub fn pal_tv(environment: Environment) -> bool {
    variable(environment, "md_region").as_deref() == Some("pal")
}

pub fn family_key(environment: Environment) -> Option<String> {
    variable(environment, FAMILY_KEY)
}

pub fn family(value: Option<&str>) -> FamilyChoice {
    FAMILY_CHOICES
        .iter()
        .find_map(|&(key, _, choice)| (value == Some(key)).then_some(choice))
        .unwrap_or_default()
}

/// Whether the cartridge system option lists this family.
pub fn offers(family: Family) -> bool {
    FAMILY_CHOICES
        .iter()
        .any(|&(_, _, choice)| choice == FamilyChoice::Explicit(family))
}

pub fn pbc_launch(environment: Environment) -> Result<PbcLaunch, &'static str> {
    PbcLaunch::resolve(
        variable(environment, PbcLaunch::HOST).as_deref(),
        variable(environment, PbcLaunch::SLOT).as_deref(),
        variable(environment, PbcLaunch::PAD).as_deref(),
    )
}

const SMS_BIOS_KEY: &str = "top_sms_bios";
const SMS_BIOS_LABEL: &str = "Master System / Game Gear BIOS";

pub fn sms_bios_enabled(environment: Environment) -> bool {
    variable(environment, SMS_BIOS_KEY).as_deref() != Some("direct")
}

fn sms_bios_definition() -> OptionDef {
    OptionDef {
        key: SMS_BIOS_KEY.into(),
        label: SMS_BIOS_LABEL.into(),
        description: "Use the selected board’s BIOS from the system directory when available. Applies at next load.".into(),
        category: None,
        values: [("auto", "Use BIOS if available"), ("direct", "Direct cartridge boot")]
            .into_iter()
            .map(|(key, label)| OptionValue { key: key.into(), label: label.into() })
            .collect(),
        default: "auto".into(),
        takes_effect_on_load: true,
        enhancement: Some(EnhancementClass::Configuration),
    }
}

const SMS_BOARD_KEY: &str = "top_sms_board";
const SMS_BOARD_LABEL: &str = "Master System / Game Gear cartridge board";

fn sms_board_values() -> impl Iterator<Item = &'static (&'static str, &'static str, BoardChoice)> {
    BoardChoice::OPTIONS
        .iter()
        .filter(|&&(_, _, choice)| choice.for_system(System::MasterSystem) == choice)
}

const SG_BOARD_KEY: &str = "top_sg_board";
const SG_BOARD_LABEL: &str = "SG-1000 / SC-3000 cartridge board";

fn sg_board_values() -> impl Iterator<Item = (&'static str, &'static str)> {
    core::iter::once(("saved", "Use saved board")).chain(
        BoardChoice::OPTIONS
            .iter()
            .filter(|&&(_, _, choice)| choice.for_system(System::Sc3000) == choice)
            .map(|&(key, label, _)| (key, label)),
    )
}

fn sg_board_definition() -> OptionDef {
    OptionDef {
        key: SG_BOARD_KEY.into(),
        label: SG_BOARD_LABEL.into(),
        description: "Choose the board for the next cartridge you load, or choose Auto to clear its saved board. The choice is saved for each cartridge you load while it is set. Use saved board to keep each cartridge's choice. Applies at next load.".into(),
        category: None,
        values: sg_board_values()
            .map(|(key, label)| OptionValue { key: key.into(), label: label.into() })
            .collect(),
        default: "saved".into(),
        takes_effect_on_load: true,
        enhancement: Some(EnhancementClass::Configuration),
    }
}

pub(super) fn sg_board(environment: Environment) -> Option<String> {
    variable(environment, SG_BOARD_KEY).filter(|key| key != "saved")
}

fn sms_board_definition() -> OptionDef {
    OptionDef {
        key: SMS_BOARD_KEY.into(),
        label: SMS_BOARD_LABEL.into(),
        description:
            "Choose the cartridge board if you know which one the game uses. Applies at next load."
                .into(),
        category: None,
        values: sms_board_values()
            .map(|&(key, label, _)| OptionValue {
                key: key.into(),
                label: label.into(),
            })
            .collect(),
        default: "auto".into(),
        takes_effect_on_load: true,
        enhancement: Some(EnhancementClass::Configuration),
    }
}

pub fn sms_board(environment: Environment) -> Result<BoardChoice, String> {
    variable(environment, SMS_BOARD_KEY).map_or_else(
        || Ok(BoardChoice::default()),
        |key| {
            BoardChoice::parse_key(&key)
                .filter(|&choice| choice.for_system(System::MasterSystem) == choice)
                .ok_or(key)
        },
    )
}

const ENHANCED_PSG_GAME_KEY: &str = "sms_enhanced_psg_game";

fn enhanced_psg_definition(global: bool) -> OptionDef {
    use top_host_api::{
        ENHANCED_PSG_HELP, ENHANCED_PSG_KEY, ENHANCED_PSG_LABEL, EnhancedPsgOverride,
    };

    let global_choices = EnhancedPsgOverride::OPTIONS.map(|(_, key, label)| (key, label));
    let game_choices = [
        ("saved", "Use saved game setting"),
        ("off", "Off"),
        ("on", "On"),
    ];
    let (key, label, choices) = if global {
        (ENHANCED_PSG_KEY, ENHANCED_PSG_LABEL, global_choices)
    } else {
        (
            ENHANCED_PSG_GAME_KEY,
            "Enhanced PSG for this game",
            game_choices,
        )
    };
    OptionDef {
        key: key.into(),
        label: label.into(),
        description: ENHANCED_PSG_HELP.into(),
        category: Some("audio".into()),
        values: choices
            .iter()
            .map(|&(key, label)| OptionValue {
                key: key.into(),
                label: label.into(),
            })
            .collect(),
        default: choices[0].0.into(),
        takes_effect_on_load: true,
        enhancement: Some(top_host_api::EnhancementClass::MachineAltering),
    }
}

pub(super) fn enhanced_psg_override(environment: Environment) -> top_host_api::EnhancedPsgOverride {
    top_host_api::EnhancedPsgOverride::from_key(
        variable(environment, top_host_api::ENHANCED_PSG_KEY).as_deref(),
    )
}

pub(super) fn enhanced_psg_game(environment: Environment) -> Option<bool> {
    match variable(environment, ENHANCED_PSG_GAME_KEY).as_deref() {
        Some("on") => Some(true),
        Some("off") => Some(false),
        _ => None,
    }
}

fn exported(option: &OptionDef) -> bool {
    option.category.as_deref() != Some("controls")
}

#[derive(Default)]
struct Strings(Vec<CString>);

impl Strings {
    fn put(&mut self, value: &str) -> *const std::ffi::c_char {
        let Ok(value) = CString::new(value) else {
            return ptr::null();
        };
        let address = value.as_ptr();
        self.0.push(value);
        address
    }
}

pub fn sms_swap_eyes(environment: Environment) -> Option<String> {
    variable(environment, top_session::SMS_SWAP_EYES_KEY)
}

pub fn sms_eye(environment: Environment) -> Option<String> {
    variable(environment, top_session::SMS_3D_KEY)
}

pub fn sms_anaglyph_colour(environment: Environment) -> Option<String> {
    variable(environment, top_session::SMS_ANAGLYPH_COLOUR_KEY)
}

pub fn sms_glasses(environment: Environment) -> Option<String> {
    variable(environment, top_session::SMS_GLASSES_KEY)
}

pub fn update_sms(environment: Environment, session: &mut top_session::SmsSession) {
    let mut changed = false;
    if session.board().is_discrete_ti()
        || !environment.call(abi::RETRO_ENVIRONMENT_GET_VARIABLE_UPDATE, &mut changed)
        || !changed
    {
        return;
    }
    if let Some(selected) = enhanced_psg_game(environment)
        && let Err(error) =
            super::enhanced_psg_preference(environment, session.content_hash(), Some(selected))
    {
        message::notify(
            environment,
            &format!("Could not store Enhanced PSG for this game. {error}"),
        );
    }
    if !session.board().is_gg() {
        for key in [
            top_session::SMS_GLASSES_KEY,
            top_session::SMS_3D_KEY,
            top_session::SMS_SWAP_EYES_KEY,
            top_session::SMS_ANAGLYPH_COLOUR_KEY,
        ] {
            if let Some(value) = variable(environment, key) {
                let _ = session.push_event(HostEvent {
                    at: None,
                    kind: HostEventKind::Option {
                        key: key.into(),
                        value,
                    },
                });
            }
        }
    }
}

fn register_legacy(environment: Environment) {
    let mut strings = Strings::default();
    let board_values: Vec<_> = sms_board_values().map(|&(key, _, _)| key).collect();
    let sg_values: Vec<_> = sg_board_values().map(|(key, _)| key).collect();
    let family_values: Vec<_> = FAMILY_CHOICES.iter().map(|&(key, _, _)| key).collect();
    let mut variables = vec![
        abi::Variable {
            key: strings.put(FAMILY_KEY),
            value: strings.put(&format!(
                "Cartridge system (applies at next load); {}",
                family_values.join("|")
            )),
        },
        abi::Variable {
            key: strings.put(SMS_BOARD_KEY),
            value: strings.put(&format!(
                "{SMS_BOARD_LABEL} (applies at next load); {}",
                board_values.join("|")
            )),
        },
        abi::Variable {
            key: strings.put(SG_BOARD_KEY),
            value: strings.put(&format!(
                "{SG_BOARD_LABEL} (applies at next load); {}",
                sg_values.join("|")
            )),
        },
        abi::Variable {
            key: strings.put(SMS_BIOS_KEY),
            value: strings
                .put("Master System / Game Gear BIOS (applies at next load); auto|direct"),
        },
        abi::Variable {
            key: strings.put("md_region"),
            value: strings
                .put("Video standard (Mega Drive and automatic export Master System); ntsc|pal"),
        },
        abi::Variable {
            key: strings.put(top_host_api::ENHANCED_PSG_KEY),
            value: strings.put(&format!(
                "{}. {}; game|on|off",
                top_host_api::ENHANCED_PSG_LABEL,
                top_host_api::ENHANCED_PSG_HELP,
            )),
        },
        abi::Variable {
            key: strings.put(ENHANCED_PSG_GAME_KEY),
            value: strings.put("Enhanced PSG for this game; saved|off|on"),
        },
    ];
    for option in [
        top_session::svp_clock_option(),
        top_session::md_m68k_clock_option(),
        top_gfx::dither::option(top_gfx::dither::KEY),
        top_session::sms_3d_option(),
        top_session::sms_swap_eyes_option(),
        top_session::sms_glasses_option(),
        top_session::sms_anaglyph_colour_option(),
    ] {
        let values = option
            .values
            .iter()
            .map(|value| value.key.as_str())
            .collect::<Vec<_>>();
        variables.push(abi::Variable {
            key: strings.put(&option.key),
            value: strings.put(&format!("{}; {}", option.label, values.join("|"))),
        });
    }
    for option in super::ngcd::definitions(&super::ngcd::MenuProfile::EMPTY)
        .chain(super::neogeo::definitions())
        .chain(PbcLaunch::options())
    {
        let values = option
            .values
            .iter()
            .map(|value| value.key.as_str())
            .collect::<Vec<_>>();
        variables.push(abi::Variable {
            key: strings.put(&option.key),
            value: strings.put(&format!(
                "{} (applies at next load); {}",
                option.label,
                values.join("|")
            )),
        });
    }
    variables.push(abi::Variable {
        key: ptr::null(),
        value: ptr::null(),
    });
    environment.call(abi::RETRO_ENVIRONMENT_SET_VARIABLES, &mut variables[0]);
}

pub fn register(environment: Environment, settings: &mut MdSettings) {
    if !supports_v2(environment) {
        register_legacy(environment);
        return;
    }
    register_v2(environment, settings, &super::ngcd::MenuProfile::EMPTY);
    // A frontend may already have saved values when its menu first opens.
    // Read them after publishing the keys, before installing the menu callback.
    read_values(environment, settings);
    let mut callback = abi::CoreOptionsUpdateDisplayCallback {
        callback: Some(update_display),
    };
    environment.call(
        abi::RETRO_ENVIRONMENT_SET_CORE_OPTIONS_UPDATE_DISPLAY_CALLBACK,
        &mut callback,
    );
}

fn supports_v2(environment: Environment) -> bool {
    let mut version = 0u32;
    environment.call(
        abi::RETRO_ENVIRONMENT_GET_CORE_OPTIONS_VERSION,
        &mut version,
    ) && version >= 2
}

pub(super) fn register_schema(
    environment: Environment,
    categories: &[OptionCategory],
    schema: &[OptionDef],
) {
    let mut strings = Strings::default();
    if supports_v2(environment) {
        let categories = categories
            .iter()
            .map(|category| category_row(&mut strings, category))
            .collect();
        let definitions = schema
            .iter()
            .map(|option| definition(&mut strings, option))
            .collect();
        publish_v2(environment, categories, definitions);
        return;
    }
    let mut variables: Vec<_> = schema
        .iter()
        .map(|option| {
            let values = std::iter::once(option.default.as_str())
                .chain(option.values.iter().filter_map(|value| {
                    (value.key != option.default).then_some(value.key.as_str())
                }))
                .collect::<Vec<_>>()
                .join("|");
            let restart = if option.takes_effect_on_load {
                " (applies at next load)"
            } else {
                ""
            };
            abi::Variable {
                key: strings.put(&option.key),
                value: strings.put(&format!("{}{restart}; {values}", option.label)),
            }
        })
        .collect();
    variables.push(abi::Variable {
        key: ptr::null(),
        value: ptr::null(),
    });
    environment.call(abi::RETRO_ENVIRONMENT_SET_VARIABLES, &mut variables[0]);
}

fn category_row(strings: &mut Strings, category: &OptionCategory) -> abi::CoreOptionV2Category {
    abi::CoreOptionV2Category {
        key: strings.put(&category.key),
        desc: strings.put(&category.label),
        info: strings.put(&category.description),
    }
}

fn register_v2(
    environment: Environment,
    settings: &MdSettings,
    profile: &super::ngcd::MenuProfile,
) {
    let mut strings = Strings::default();
    let categories = settings
        .categories()
        .iter()
        .filter(|category| category.key != "controls")
        .map(|category| category_row(&mut strings, category))
        .collect();
    let mut definitions: Vec<_> = settings
        .schema()
        .iter()
        .filter(|option| exported(option))
        .map(|option| definition(&mut strings, option))
        .collect();
    definitions.push(definition(
        &mut strings,
        &top_gfx::dither::option(top_gfx::dither::KEY),
    ));
    definitions.push(definition(&mut strings, &family_definition()));
    definitions.push(definition(&mut strings, &sms_board_definition()));
    definitions.push(definition(&mut strings, &sg_board_definition()));
    definitions.push(definition(&mut strings, &sms_bios_definition()));
    definitions.push(definition(&mut strings, &top_session::sms_3d_option()));
    definitions.push(definition(
        &mut strings,
        &top_session::sms_swap_eyes_option(),
    ));
    definitions.push(definition(&mut strings, &top_session::sms_glasses_option()));
    definitions.push(definition(
        &mut strings,
        &top_session::sms_anaglyph_colour_option(),
    ));
    for global in [true, false] {
        definitions.push(definition(&mut strings, &enhanced_psg_definition(global)));
    }
    definitions
        .extend(super::ngcd::definitions(profile).map(|option| definition(&mut strings, &option)));
    definitions.extend(
        super::neogeo::definitions()
            .into_iter()
            .map(|option| definition(&mut strings, &option)),
    );
    for mut option in PbcLaunch::options() {
        option.description = format!(
            "Applies when Cartridge system is set to {}.",
            top_content::PBC_LABEL
        );
        definitions.push(definition(&mut strings, &option));
    }
    publish_v2(environment, categories, definitions);
}

fn publish_v2(
    environment: Environment,
    mut categories: Vec<abi::CoreOptionV2Category>,
    mut definitions: Vec<abi::CoreOptionV2Definition>,
) {
    categories.push(abi::CoreOptionV2Category::default());
    definitions.push(abi::CoreOptionV2Definition {
        key: ptr::null(),
        desc: ptr::null(),
        desc_categorized: ptr::null(),
        info: ptr::null(),
        info_categorized: ptr::null(),
        category_key: ptr::null(),
        values: [abi::CoreOptionValue::default(); abi::RETRO_NUM_CORE_OPTION_VALUES_MAX],
        default_value: ptr::null(),
    });
    let mut options = abi::CoreOptionsV2 {
        categories: categories.as_mut_ptr(),
        definitions: definitions.as_mut_ptr(),
    };
    // A false return means registration succeeded without category support.
    environment.call(abi::RETRO_ENVIRONMENT_SET_CORE_OPTIONS_V2, &mut options);
}

pub(super) fn refresh_ngcd_options(
    environment: Environment,
    settings: &MdSettings,
    profile: &mut super::ngcd::MenuProfile,
) -> bool {
    let mut version = 0u32;
    if !environment.call(
        abi::RETRO_ENVIRONMENT_GET_CORE_OPTIONS_VERSION,
        &mut version,
    ) || version < 2
        || !profile.refresh(environment)
    {
        return false;
    }
    register_v2(environment, settings, profile);
    visibility(environment, settings);
    true
}

fn definition(strings: &mut Strings, option: &OptionDef) -> abi::CoreOptionV2Definition {
    assert!(option.values.len() <= abi::RETRO_NUM_CORE_OPTION_VALUES_MAX);
    let mut values = [abi::CoreOptionValue::default(); abi::RETRO_NUM_CORE_OPTION_VALUES_MAX];
    for (out, value) in values.iter_mut().zip(&option.values) {
        *out = abi::CoreOptionValue {
            value: strings.put(&value.key),
            label: strings.put(&value.label),
        };
    }
    let info = match option.key.as_str() {
        "md_region" => strings.put("Choose the video standard for Mega Drive and for Master System when no specific console profile is selected. Takes effect on the next content load."),
        top_host_api::ENHANCED_PSG_KEY | ENHANCED_PSG_GAME_KEY => strings.put(&option.description),
        _ if option.takes_effect_on_load && option.description.is_empty() => strings.put("Takes effect on the next content load."),
        _ if option.takes_effect_on_load => strings.put(&format!(
            "{} Takes effect on the next content load.",
            option.description
        )),
        _ => strings.put(&option.description),
    };
    abi::CoreOptionV2Definition {
        key: strings.put(&option.key),
        desc: strings.put(&option.label),
        desc_categorized: ptr::null(),
        info,
        info_categorized: ptr::null(),
        category_key: option
            .category
            .as_ref()
            .map_or(ptr::null(), |key| strings.put(key)),
        values,
        default_value: strings.put(&option.default),
    }
}

/// Parse while the frontend's borrowed string is valid; no per-frame allocation.
pub(super) fn dither_mode(environment: Environment) -> top_gfx::dither::Mode {
    let mut variable = abi::Variable {
        key: c"dither_blending".as_ptr(),
        value: ptr::null(),
    };
    if !environment.call(abi::RETRO_ENVIRONMENT_GET_VARIABLE, &mut variable)
        || variable.value.is_null()
    {
        return top_gfx::dither::Mode::Off;
    }
    // SAFETY: GET_VARIABLE lends a C string through this query's return.
    match unsafe { CStr::from_ptr(variable.value) }.to_bytes() {
        b"blend" => top_gfx::dither::Mode::Blend,
        b"smart" => top_gfx::dither::Mode::Smart,
        _ => top_gfx::dither::Mode::Off,
    }
}

pub(super) fn variable(environment: Environment, key: &str) -> Option<String> {
    let key = CString::new(key).ok()?;
    let mut variable = abi::Variable {
        key: key.as_ptr(),
        value: ptr::null(),
    };
    if !environment.call(abi::RETRO_ENVIRONMENT_GET_VARIABLE, &mut variable)
        || variable.value.is_null()
    {
        return None;
    }
    // SAFETY: GET_VARIABLE supplies a C string valid until the next query.
    unsafe { CStr::from_ptr(variable.value) }
        .to_str()
        .ok()
        .map(str::to_owned)
}

pub(super) fn pbc_visibility(environment: Environment, visible: bool) {
    for key in [c"pbc_host", c"pbc_slot", c"pbc_pad"] {
        let mut display = abi::CoreOptionDisplay {
            key: key.as_ptr(),
            visible,
        };
        environment.call(
            abi::RETRO_ENVIRONMENT_SET_CORE_OPTIONS_DISPLAY,
            &mut display,
        );
    }
}

fn visibility(environment: Environment, settings: &MdSettings) {
    for opt in settings.schema() {
        if let Some((parent, value)) = settings.visible_when(&opt.key) {
            let key = CString::new(opt.key.as_str()).expect("schema key");
            let mut display = abi::CoreOptionDisplay {
                key: key.as_ptr(),
                visible: settings.value(parent) == Some(value),
            };
            environment.call(
                abi::RETRO_ENVIRONMENT_SET_CORE_OPTIONS_DISPLAY,
                &mut display,
            );
        }
    }
}

pub fn read_values(environment: Environment, settings: &mut MdSettings) {
    let values: Vec<_> = settings
        .schema()
        .iter()
        .filter(|option| exported(option))
        .filter_map(|option| Some((option.key.clone(), variable(environment, &option.key)?)))
        .collect();
    for (key, value) in values {
        let _ = settings.select(&key, &value);
    }
    visibility(environment, settings);
}

pub fn update(environment: Environment, session: &mut Session) {
    let mut changed = false;
    if !environment.call(abi::RETRO_ENVIRONMENT_GET_VARIABLE_UPDATE, &mut changed) || !changed {
        return;
    }
    refresh_session(environment, session);
}

fn refresh_session(environment: Environment, session: &mut Session) -> bool {
    let (edits, changed_display) = changes(
        environment,
        session.md_settings().expect("MD-family settings"),
    );
    for (option, value) in edits {
        let accepted = session
            .as_core_mut()
            .push_event(HostEvent {
                at: None,
                kind: HostEventKind::Option {
                    key: option.key.clone(),
                    value: value.clone(),
                },
            })
            .is_ok();
        if accepted && option.takes_effect_on_load {
            message::toggled(environment, &option, &value);
        }
        // A converter pad swap is live: its button names change with it.
        if accepted
            && option.key == PbcLaunch::PAD
            && let Session::Md(md) = &*session
        {
            super::input::register_converter_pad(environment, md.pbc_uses_md_pad());
        }
    }
    if changed_display {
        visibility(
            environment,
            session.md_settings().expect("MD-family settings"),
        );
    }
    changed_display
}

extern "C" fn update_display() -> bool {
    super::core(|core| {
        let filtered = core.menu_options.as_ref().is_some_and(|settings| {
            refresh_ngcd_options(core.environment, settings, &mut core.ngcd_menu_profile)
        });
        if let Some(loaded) = &mut core.loaded
            && loaded.session.md_settings().is_some()
        {
            return refresh_session(core.environment, &mut loaded.session) || filtered;
        }
        let Some(settings) = &mut core.menu_options else {
            return false;
        };
        let (edits, changed) = changes(core.environment, settings);
        for (def, value) in edits {
            let _ = settings.select(&def.key, &value);
        }
        if changed {
            visibility(core.environment, settings);
        }
        changed || filtered
    })
}

fn changes(environment: Environment, settings: &MdSettings) -> (Vec<(OptionDef, String)>, bool) {
    // Hack toggles take effect on the next load. Other load-time changes are
    // read directly from the frontend when the content is loaded.
    let mut edits: Vec<_> = settings
        .schema()
        .iter()
        .filter(|opt| exported(opt))
        .filter(|opt| !opt.takes_effect_on_load || message::is_hack(opt))
        .filter_map(|opt| {
            let v = variable(environment, &opt.key)?;
            (settings.value(&opt.key) != Some(&v)).then(|| (opt.clone(), v))
        })
        .collect();
    let mut seeds = Vec::new();
    let mut changed_display = false;
    for (opt, value) in &edits {
        changed_display |= settings.schema().iter().any(|child| {
            settings
                .visible_when(&child.key)
                .is_some_and(|(key, _)| key == opt.key)
        });
        for (key, seed) in settings.dependent_edits(&opt.key, value, &|key| {
            edits
                .iter()
                .find(|(row, _)| row.key == key && key != opt.key)
                .map(|(_, v)| v.as_str())
                .or_else(|| settings.value(key))
        }) {
            // A value the frontend changed in this same batch is explicit and
            // wins: the seed neither replaces it nor is written back over it.
            if edits.iter().any(|(explicit, _)| explicit.key == key) {
                continue;
            }
            let Some(def) = settings.schema().iter().find(|def| def.key == key) else {
                continue;
            };
            let mut strings = Strings::default();
            let mut var = abi::Variable {
                key: strings.put(key),
                value: strings.put(&seed),
            };
            environment.call(abi::RETRO_ENVIRONMENT_SET_VARIABLE, &mut var);
            seeds.push((def.clone(), seed));
        }
    }
    edits.extend(seeds);
    // Each event takes effect immediately. Install the board (whether
    // explicit or seeded) before Custom can select a stale filter model.
    if let Some(index) = edits
        .iter()
        .position(|(opt, value)| opt.key == "md_mix_profile" && value == "custom")
    {
        edits[index..].rotate_left(1);
    }
    (edits, changed_display)
}

#[cfg(test)]
mod mix_profile_seed_tests {
    use super::*;
    use std::{cell::RefCell, ffi::c_void};

    thread_local! {
        static WRITTEN: RefCell<Vec<(String, String)>> = const { RefCell::new(Vec::new()) };
        static EXPLICIT_BOARD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    unsafe extern "C" fn environment(command: u32, data: *mut c_void) -> bool {
        match command {
            abi::RETRO_ENVIRONMENT_GET_VARIABLE => {
                // SAFETY: the query lends one live Variable and a C string key.
                let variable = unsafe { &mut *data.cast::<abi::Variable>() };
                let value = match unsafe { CStr::from_ptr(variable.key) }.to_bytes() {
                    b"md_mix_profile" => c"custom",
                    b"md_custom_board" if EXPLICIT_BOARD.get() => c"nomad",
                    b"md_psg_volume" => c"50",
                    _ => return false,
                };
                variable.value = value.as_ptr();
                true
            }
            abi::RETRO_ENVIRONMENT_SET_VARIABLE => {
                // SAFETY: the core lends one Variable holding two live C strings.
                let variable = unsafe { &*data.cast::<abi::Variable>() };
                let key = unsafe { CStr::from_ptr(variable.key) }
                    .to_str()
                    .unwrap()
                    .to_owned();
                let value = unsafe { CStr::from_ptr(variable.value) }
                    .to_str()
                    .unwrap()
                    .to_owned();
                WRITTEN.with_borrow_mut(|written| written.push((key, value)));
                true
            }
            _ => false,
        }
    }

    fn picked<'a>(edits: &'a [(OptionDef, String)], key: &str) -> Vec<&'a str> {
        edits
            .iter()
            .filter(|edit| edit.0.key == key)
            .map(|edit| edit.1.as_str())
            .collect()
    }

    #[test]
    fn custom_activates_after_the_seeded_or_explicit_board() {
        let mut settings = MdSettings::portable();
        settings.select_audio("md_mix_profile", "cdx").unwrap();
        for (explicit, expected) in [(false, "cdx"), (true, "nomad")] {
            EXPLICIT_BOARD.set(explicit);
            WRITTEN.with_borrow_mut(Vec::clear);
            let (edits, _) = changes(Environment(Some(environment)), &settings);
            assert_eq!(picked(&edits, "md_custom_board"), [expected]);
            assert_eq!(edits.last().unwrap().0.key, "md_mix_profile");
            WRITTEN.with_borrow(|written| {
                assert_eq!(
                    written.iter().any(|(key, _)| key == "md_custom_board"),
                    !explicit
                );
            });
        }
        EXPLICIT_BOARD.set(false);
    }

    #[test]
    fn explicit_volume_in_the_same_batch_as_custom_wins_over_the_seed() {
        WRITTEN.with_borrow_mut(Vec::clear);
        let settings = MdSettings::portable();
        assert_eq!(settings.value("md_mix_profile"), Some("model1_va3"));
        assert_eq!(settings.value("md_psg_volume"), Some("100"));

        let (edits, changed_display) = changes(Environment(Some(environment)), &settings);

        assert!(changed_display);
        assert_eq!(picked(&edits, "md_mix_profile"), ["custom"]);
        // The explicit 50% survives; the profile's 100% seed is dropped.
        assert_eq!(picked(&edits, "md_psg_volume"), ["50"]);
        // The key the batch left alone is still seeded and written back.
        assert_eq!(picked(&edits, "md_fm_volume"), ["100"]);
        WRITTEN.with_borrow(|written| {
            assert_eq!(
                written.as_slice(),
                [
                    ("md_custom_board".to_owned(), "model1_va3".to_owned()),
                    ("md_fm_volume".to_owned(), "100".to_owned()),
                ]
            );
        });
    }
}

#[cfg(test)]
mod swap_eyes_tests {
    use super::*;
    use std::{cell::Cell, ffi::c_void};

    thread_local! {
        static VERSION: Cell<u32> = const { Cell::new(0) };
        static DITHER_REGISTERED: Cell<bool> = const { Cell::new(false) };
        static REGISTERED: Cell<bool> = const { Cell::new(false) };
    }

    unsafe extern "C" fn environment(command: u32, data: *mut c_void) -> bool {
        match command {
            abi::RETRO_ENVIRONMENT_GET_CORE_OPTIONS_VERSION => {
                // SAFETY: this query lends a writable version number.
                unsafe { data.cast::<u32>().write(VERSION.get()) };
                true
            }
            abi::RETRO_ENVIRONMENT_SET_VARIABLES => {
                let mut variable = data.cast::<abi::Variable>();
                // SAFETY: registration lends a null-key-terminated variable array.
                while !unsafe { (*variable).key }.is_null() {
                    let entry = unsafe { &*variable };
                    if unsafe { CStr::from_ptr(entry.key) }.to_bytes() == b"top_sms_swap_eyes" {
                        assert_eq!(unsafe { CStr::from_ptr(entry.value) }, c"Swap eyes; off|on");
                        REGISTERED.set(true);
                    }
                    if unsafe { CStr::from_ptr(entry.key) }.to_bytes()
                        == top_gfx::dither::KEY.as_bytes()
                    {
                        assert_eq!(
                            unsafe { CStr::from_ptr(entry.value) },
                            c"Dither blending; off|blend|smart"
                        );
                        DITHER_REGISTERED.set(true);
                    }
                    variable = unsafe { variable.add(1) };
                }
                true
            }
            abi::RETRO_ENVIRONMENT_SET_CORE_OPTIONS_V2 => {
                // SAFETY: registration lends the options and null-key-terminated definitions.
                let mut definition = unsafe { (*data.cast::<abi::CoreOptionsV2>()).definitions };
                while !unsafe { (*definition).key }.is_null() {
                    let entry = unsafe { &*definition };
                    if unsafe { CStr::from_ptr(entry.key) }.to_bytes() == b"top_sms_swap_eyes" {
                        assert_eq!(unsafe { CStr::from_ptr(entry.desc) }, c"Swap eyes");
                        assert_eq!(unsafe { CStr::from_ptr(entry.default_value) }, c"off");
                        assert_eq!(unsafe { CStr::from_ptr(entry.category_key) }, c"video");
                        REGISTERED.set(true);
                    }
                    if unsafe { CStr::from_ptr(entry.key) }.to_bytes()
                        == top_gfx::dither::KEY.as_bytes()
                    {
                        assert_eq!(unsafe { CStr::from_ptr(entry.desc) }, c"Dither blending");
                        assert_eq!(unsafe { CStr::from_ptr(entry.default_value) }, c"off");
                        assert_eq!(
                            unsafe { CStr::from_ptr(entry.info) }.to_str().unwrap(),
                            top_gfx::dither::HELP
                        );
                        DITHER_REGISTERED.set(true);
                    }
                    definition = unsafe { definition.add(1) };
                }
                true
            }
            _ => false,
        }
    }

    #[test]
    fn swap_eyes_registers_with_off_default_in_legacy_and_v2_options() {
        for version in [0, 2] {
            VERSION.set(version);
            REGISTERED.set(false);
            DITHER_REGISTERED.set(false);
            register(Environment(Some(environment)), &mut MdSettings::default());
            assert!(REGISTERED.get());
            assert!(DITHER_REGISTERED.get());
        }
    }
}

#[cfg(test)]
mod svp_clock_tests {
    use super::*;
    use std::{cell::Cell, ffi::c_void};

    thread_local! {
        static VERSION: Cell<u32> = const { Cell::new(0) };
        static REGISTERED: Cell<bool> = const { Cell::new(false) };
        static VALUE: Cell<&'static CStr> = const { Cell::new(c"1") };
    }

    unsafe extern "C" fn environment(command: u32, data: *mut c_void) -> bool {
        match command {
            abi::RETRO_ENVIRONMENT_GET_CORE_OPTIONS_VERSION => {
                // SAFETY: this query lends a writable version number.
                unsafe { data.cast::<u32>().write(VERSION.get()) };
                true
            }
            abi::RETRO_ENVIRONMENT_GET_VARIABLE => {
                // SAFETY: the query lends one live Variable and a C string key.
                let variable = unsafe { &mut *data.cast::<abi::Variable>() };
                if unsafe { CStr::from_ptr(variable.key) } == c"HACK-0021" {
                    variable.value = VALUE.get().as_ptr();
                    true
                } else {
                    false
                }
            }
            abi::RETRO_ENVIRONMENT_SET_VARIABLES => {
                let mut variable = data.cast::<abi::Variable>();
                // SAFETY: registration lends a null-key-terminated array.
                while !unsafe { (*variable).key }.is_null() {
                    let entry = unsafe { &*variable };
                    if unsafe { CStr::from_ptr(entry.key) } == c"HACK-0021" {
                        assert_eq!(
                            unsafe { CStr::from_ptr(entry.value) },
                            c"SVP clock multiplier; 1|1.5|2|3|4"
                        );
                        REGISTERED.set(true);
                    }
                    variable = unsafe { variable.add(1) };
                }
                true
            }
            abi::RETRO_ENVIRONMENT_SET_CORE_OPTIONS_V2 => {
                // SAFETY: registration lends live options and terminated definitions.
                let mut definition = unsafe { (*data.cast::<abi::CoreOptionsV2>()).definitions };
                while !unsafe { (*definition).key }.is_null() {
                    let entry = unsafe { &*definition };
                    if unsafe { CStr::from_ptr(entry.key) } == c"HACK-0021" {
                        assert_eq!(unsafe { CStr::from_ptr(entry.default_value) }, c"1");
                        assert_eq!(unsafe { CStr::from_ptr(entry.category_key) }, c"hacks");
                        for (i, expected) in
                            [c"1", c"1.5", c"2", c"3", c"4"].into_iter().enumerate()
                        {
                            assert_eq!(unsafe { CStr::from_ptr(entry.values[i].value) }, expected);
                        }
                        assert!(entry.values[5].value.is_null());
                        assert!(
                            unsafe { CStr::from_ptr(entry.info) }
                                .to_str()
                                .unwrap()
                                .contains("next content load")
                        );
                        REGISTERED.set(true);
                    }
                    definition = unsafe { definition.add(1) };
                }
                true
            }
            _ => false,
        }
    }

    #[test]
    fn svp_clock_registers_and_reads_all_values_in_legacy_and_v2() {
        for version in [0, 2] {
            VERSION.set(version);
            VALUE.set(c"1");
            REGISTERED.set(false);
            let env = Environment(Some(environment));
            let mut settings = MdSettings::portable();
            register(env, &mut settings);
            assert!(REGISTERED.get());
            assert_eq!(settings.value(top_session::SVP_CLOCK_KEY), Some("1"));
            for value in [c"1", c"1.5", c"2", c"3", c"4"] {
                VALUE.set(value);
                read_values(env, &mut settings);
                assert_eq!(
                    settings.value(top_session::SVP_CLOCK_KEY),
                    Some(value.to_str().unwrap())
                );
            }
        }
    }
}

#[cfg(test)]
mod enhancement_audit_tests {
    use super::*;

    #[test]
    #[allow(clippy::too_many_lines)] // Audits every exported Core Options v2 key explicitly.
    fn all_exported_options_carry_expected_enhancement_class() {
        let mut settings = MdSettings::portable();
        settings.add_s32x_hacks();
        settings.add_xband_hack();
        for option in settings.schema().iter().filter(|option| exported(option)) {
            match option.key.as_str() {
                "md_strict_video"
                | top_session::MD_M68K_CLOCK_KEY
                | top_session::SVP_CLOCK_KEY
                | top_session::X32_FAST_CARTRIDGE_ROM_KEY => {
                    assert_eq!(
                        option.enhancement,
                        Some(EnhancementClass::MachineAltering),
                        "{}",
                        option.key
                    );
                }
                "md_mix_profile" | "md_board_filter" | "md_custom_board" | "md_fm_volume"
                | "md_psg_volume" | "md_fm_1" | "md_fm_2" | "md_fm_3" | "md_fm_4" | "md_fm_5"
                | "md_fm_6" | "md_dac" | "md_psg_tone_0" | "md_psg_tone_1" | "md_psg_tone_2"
                | "md_psg_noise" | "run_ahead" => {
                    assert_eq!(
                        option.enhancement,
                        Some(EnhancementClass::InformedPresentation),
                        "{}",
                        option.key
                    );
                }
                _ if option.category.as_deref() == Some("hacks") => {
                    assert_eq!(
                        option.enhancement,
                        Some(EnhancementClass::MachineAltering),
                        "{}",
                        option.key
                    );
                }
                _ => {
                    assert!(
                        option.allowed_in_integrity_mode(),
                        "unexpected class {:?} for {}",
                        option.enhancement,
                        option.key
                    );
                }
            }
        }

        for option in [
            family_definition(),
            sms_board_definition(),
            sg_board_definition(),
            sms_bios_definition(),
        ]
        .into_iter()
        .chain(PbcLaunch::options())
        {
            assert_eq!(
                option.enhancement,
                Some(EnhancementClass::Configuration),
                "{}",
                option.key
            );
        }

        for option in [
            top_gfx::dither::option(top_gfx::dither::KEY),
            top_session::sms_3d_option(),
            top_session::sms_swap_eyes_option(),
            top_session::sms_glasses_option(),
            top_session::sms_anaglyph_colour_option(),
        ] {
            assert_eq!(
                option.enhancement,
                Some(EnhancementClass::FinalPresentation),
                "{}",
                option.key
            );
        }

        for global in [true, false] {
            let option = enhanced_psg_definition(global);
            assert_eq!(
                option.enhancement,
                Some(EnhancementClass::MachineAltering),
                "{}",
                option.key
            );
        }

        for option in super::super::ngcd::definitions(&super::super::ngcd::MenuProfile::EMPTY) {
            if option.key == "top_ngcd_bios" {
                // Non-stock BIOS choices (Universe/diagnostic) are refused under Hardcore.
                assert_eq!(
                    option.enhancement,
                    Some(EnhancementClass::MachineAltering),
                    "{}",
                    option.key
                );
                assert!(!option.allowed_in_integrity_mode(), "{}", option.key);
            } else {
                assert_eq!(
                    option.enhancement,
                    Some(EnhancementClass::Configuration),
                    "{}",
                    option.key
                );
            }
        }

        for option in super::super::neogeo::definitions() {
            match option.key.as_str() {
                top_session::NEOGEO_BIOS_KEY => {
                    // Non-stock BIOS choices (Universe/debug) are refused under Hardcore.
                    assert_eq!(
                        option.enhancement,
                        Some(EnhancementClass::MachineAltering),
                        "{}",
                        option.key
                    );
                    assert!(!option.allowed_in_integrity_mode(), "{}", option.key);
                }
                top_session::NEOGEO_RUN_AHEAD_KEY => {
                    assert_eq!(
                        option.enhancement,
                        Some(EnhancementClass::InformedPresentation),
                        "{}",
                        option.key
                    );
                }
                top_session::NEOGEO_CROP_304_KEY => {
                    assert_eq!(
                        option.enhancement,
                        Some(EnhancementClass::FinalPresentation),
                        "{}",
                        option.key
                    );
                }
                _ => {
                    assert_eq!(
                        option.enhancement,
                        Some(EnhancementClass::Configuration),
                        "{}",
                        option.key
                    );
                }
            }
        }
    }
}
