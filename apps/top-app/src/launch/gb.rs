// SPDX-License-Identifier: MPL-2.0
//! Starting a Game Boy or Game Boy Color cartridge (ADR-0025 §§1, 5, 6, 7).
//!
//! Automatic model selection runs CGB-only and dual-mode cartridges on CGB-E
//! and monochrome cartridges on DMG-B unless the player enables "Prefer Game
//! Boy Color" or chooses an explicit per-game/global hardware model.
//!
//! Zero boot ROM dumps are required to play: in Auto mode TopEmu uses an
//! official boot ROM when verified by SHA-1, otherwise falls back cleanly to
//! the project open boot ROM / deterministic handover. Selecting "Official boot
//! ROM required" enforces exact length + SHA-1 verification and reports the
//! exact missing or invalid role before touching any running game.

use std::{
    fmt::Write as _,
    io,
    path::{Path, PathBuf},
};

use top_content::{
    Source,
    firmware::gb::{self as firmware, Class, Role},
};
use top_runtime::{
    Clock, Runtime, RuntimeOptions,
    config::Config,
    launch::gb::{
        self as rt, BootClass, BootMode, DEFAULT_CUSTOM_PALETTE, DEFAULT_SEED, GB_BLEND_KEY,
        GB_BOOT_MODE_KEY, GB_CORRECTION_KEY, GB_CUSTOM_PALETTE_KEY, GB_MODEL_KEY, GB_PALETTE_KEY,
        GB_POWER_ON_RANDOM_KEY, GB_PREFER_CGB_KEY, GB_RUN_AHEAD_KEY, GbCartridgeSummary, GbCgbMode,
        GbDesktop, GbLaunchParams, GbPresentation, GbProfile, ResolveError, UnsupportedMapper,
    },
};
use top_ui::settings::{AlternativeBoot, BiosRow, DataFolder};

use super::{Launch, Refusal, Staged, system_status};
use crate::{
    folders::{Folders, GameFiles},
    load_error::{self, Problem},
};

/// Ordered boot ROM roles shown in Settings → BIOS (colour primary roles,
/// then monochrome primary roles, then early/SGB host roles).
pub(crate) const BIOS_ROLES: [Role; 8] = [
    Role::Cgb,
    Role::Agb,
    Role::Cgb0,
    Role::Dmg,
    Role::Mgb,
    Role::Dmg0,
    Role::Sgb,
    Role::Sgb2,
];

/// Whether a Settings → BIOS key belongs to the Game Boy family, and which role.
pub(crate) fn bios_role(key: &str) -> Option<Role> {
    Role::parse(key)
}

/// Whether the user explicitly forced the open boot ROM on a BIOS row.
fn forced_open_boot(config: &Config, role: Role) -> bool {
    config
        .bios
        .get(role.id())
        .and_then(|value| value.get("open"))
        .and_then(toml::Value::as_bool)
        == Some(true)
}

fn role_detail(role: Role) -> &'static str {
    match role {
        Role::Dmg => {
            "256-byte DMG-CPU A/B/C boot ROM. Identified by SHA-1; optional unless Official mode or Hardcore is used."
        }
        Role::Mgb => {
            "256-byte Game Boy Pocket (MGB) boot ROM. Identified by SHA-1; optional unless Official mode or Hardcore is used."
        }
        Role::Dmg0 => {
            "256-byte early DMG-CPU 0 boot ROM. Identified by SHA-1; required only when DMG-0 + Official mode is selected."
        }
        Role::Cgb => {
            "2,304-byte Game Boy Color (CGB A–E) boot ROM (includes the $0100–$01FF hole). Identified by SHA-1; optional unless Official mode or Hardcore is used."
        }
        Role::Agb => {
            "2,304-byte Game Boy Advance compatibility (AGB) boot ROM. Identified by SHA-1; optional unless Official mode or Hardcore is used."
        }
        Role::Cgb0 => {
            "2,304-byte early CGB-0 boot ROM. Identified by SHA-1; required only when CGB-0 + Official mode is selected."
        }
        Role::Sgb => {
            "256-byte Super Game Boy (SGB) boot ROM. Identified by SHA-1; used by the SNES ICD2 host."
        }
        Role::Sgb2 => {
            "256-byte Super Game Boy 2 (SGB2) boot ROM. Identified by SHA-1; used by the SNES ICD2 host."
        }
    }
}

/// All eight Game Boy family BIOS rows for Settings → BIOS.
pub(crate) fn bios_rows(config: &Config, folder: &Path) -> Vec<BiosRow> {
    BIOS_ROLES
        .into_iter()
        .map(|role| bios_row(config, folder, role))
        .collect()
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

fn explicit_bios_status(
    role: Role,
    label: &'static str,
    path: &Path,
    has_open: bool,
) -> (String, bool, bool) {
    match firmware::inspect(path) {
        Ok(Some(entry)) if entry.role == role && entry.class == Class::Official => (
            format!("{} · Verified official", file_name(path)),
            false,
            has_open,
        ),
        Ok(Some(entry)) if entry.role == role && entry.class == Class::Open => (
            format!("{} · Verified open boot ROM", file_name(path)),
            false,
            false,
        ),
        Ok(Some(entry)) => (
            format!(
                "{} is the {}. Choose the {} here.",
                file_name(path),
                rt::role_display_name(entry.role),
                label,
            ),
            true,
            false,
        ),
        Ok(None) => (
            format!(
                "{} · Not a verified {} ({} bytes expected)",
                file_name(path),
                label,
                role.expected_len()
            ),
            true,
            false,
        ),
        Err(error) => (format!("{} · {error}", file_name(path)), true, false),
    }
}

fn bios_row(config: &Config, folder: &Path, role: Role) -> BiosRow {
    let key = role.id();
    let label = rt::role_display_name(role);
    let detail = role_detail(role);
    let has_open = firmware::open_entry(role).is_some();
    let forced_open = forced_open_boot(config, role);
    let explicit = crate::bios::path(config, key);
    let overridden = config.bios.contains_key(key);

    if forced_open {
        let (_, open_file) = rt::scan_role_in_folder(folder, role);
        let status = match open_file {
            Some(path) => format!("{} · Verified open boot ROM", file_name(&path)),
            None => "Open boot ROM (no official dump required)".into(),
        };
        return BiosRow {
            key,
            label,
            status,
            detail: detail.into(),
            overridden,
            warning: false,
            alternative_boot: None,
            candidates: Vec::new(),
        };
    }

    if let Some(path) = explicit {
        let (status, warning, offer_open) = explicit_bios_status(role, label, path, has_open);
        return BiosRow {
            key,
            label,
            status,
            detail: detail.into(),
            overridden,
            warning,
            alternative_boot: offer_open.then_some(AlternativeBoot::OpenGbBoot),
            candidates: Vec::new(),
        };
    }

    let (official, open) = rt::scan_role_in_folder(folder, role);
    let (status, offer_open) = if let Some(path) = official {
        (
            format!("{} · Verified official", file_name(&path)),
            has_open,
        )
    } else if let Some(path) = open {
        (
            format!("{} · Verified open boot ROM", file_name(&path)),
            false,
        )
    } else if has_open {
        (
            "Open boot ROM active · Official dump optional (required for Hardcore)".into(),
            false,
        )
    } else {
        (
            "Optional · No official image found (not required for standard Auto boot)".into(),
            false,
        )
    };
    BiosRow {
        key,
        label,
        status,
        detail: detail.into(),
        overridden,
        warning: false,
        alternative_boot: offer_open.then_some(AlternativeBoot::OpenGbBoot),
        candidates: Vec::new(),
    }
}

/// Validate a user-chosen file in Settings → BIOS before saving it.
///
/// # Errors
/// Explains why the file is not a valid image for `role`.
pub(crate) fn inspect_bios(role: Role, path: &Path) -> io::Result<()> {
    let meta = std::fs::metadata(path)?;
    if !meta.is_file() {
        return Err(io::Error::other("Choose a regular file."));
    }
    let expected = role.expected_len();
    let found = meta.len();
    if found != u64::try_from(expected).unwrap_or(u64::MAX) {
        if role.is_color() && found == 2048 {
            return Err(io::Error::other(
                "This looks like a packed 2,048-byte colour boot ROM. TopEmu requires the conventional 2,304-byte dump including the unused $0100–$01FF hole.",
            ));
        }
        return Err(io::Error::other(format!(
            "Expected {expected} bytes for {}, found {found} bytes.",
            rt::role_display_name(role)
        )));
    }
    match firmware::inspect(path)? {
        Some(entry) if entry.role == role => Ok(()),
        Some(entry) => Err(io::Error::other(format!(
            "This is the {}, not the {}.",
            rt::role_display_name(entry.role),
            rt::role_display_name(role)
        ))),
        None => Err(io::Error::other(format!(
            "This file's SHA-1 does not match any catalogued {} image.",
            rt::role_display_name(role)
        ))),
    }
}

/// A game's setting value: per-game override first, then global default.
pub(crate) fn option<'a>(config: &'a Config, key: &str, name: &str) -> Option<&'a str> {
    config
        .game_options
        .get(key)
        .and_then(|options| options.get(name))
        .or_else(|| config.options.get(name))
        .map(String::as_str)
}

fn prefer_cgb(config: &Config, key: &str) -> bool {
    option(config, key, GB_PREFER_CGB_KEY) == Some("on")
}

fn boot_mode(config: &Config, key: &str, role: Role) -> BootMode {
    let configured = BootMode::from_key(option(config, key, GB_BOOT_MODE_KEY));
    if configured == BootMode::Auto && forced_open_boot(config, role) {
        BootMode::Open
    } else {
        configured
    }
}

fn power_on_random(config: &Config, key: &str) -> bool {
    option(config, key, GB_POWER_ON_RANDOM_KEY) == Some("on")
}

fn stored_run_ahead(config: &Config, key: &str) -> u8 {
    option(config, key, GB_RUN_AHEAD_KEY)
        .and_then(|value| value.parse::<u8>().ok())
        .filter(|&depth| depth <= 2)
        .unwrap_or(0)
}

fn choose_cold_seed(randomize: bool) -> u64 {
    if !randomize {
        return DEFAULT_SEED;
    }
    let mut raw = [0u8; 8];
    if getrandom::fill(&mut raw).is_ok() {
        let seed = u64::from_le_bytes(raw);
        if seed != 0 {
            return seed;
        }
    }
    DEFAULT_SEED ^ 0x9e37_79b9_7f4a_7c15
}

fn resolve_presentation(
    config: &Config,
    key: &str,
    profile: GbProfile,
) -> (GbPresentation, [[u8; 3]; 4], bool) {
    let palette_choice = option(config, key, GB_PALETTE_KEY);
    let custom_raw = option(config, key, GB_CUSTOM_PALETTE_KEY);
    let custom_palette = custom_raw
        .and_then(rt::parse_custom_palette)
        .unwrap_or(DEFAULT_CUSTOM_PALETTE);
    let palette_auto = matches!(palette_choice, None | Some("auto"));
    let palette = rt::resolve_palette(profile, palette_choice, custom_raw);
    let correction = rt::resolve_correction(option(config, key, GB_CORRECTION_KEY));
    let blend = rt::resolve_blend(option(config, key, GB_BLEND_KEY));
    (
        GbPresentation {
            palette,
            correction,
            blend,
            crop: [0; 4],
        },
        custom_palette,
        palette_auto,
    )
}

/// Human-readable cartridge problem for launch refusal dialogs.
pub(crate) fn cartridge_problem(error: ResolveError) -> Problem {
    let (summary, detail) = match error {
        ResolveError::Empty => (
            "This file is empty and cannot be opened as a Game Boy cartridge.".to_owned(),
            "ResolveError::Empty".to_owned(),
        ),
        ResolveError::Firmware => (
            "This file is a Game Boy boot ROM, not a game cartridge. Add it in Settings → BIOS instead.".to_owned(),
            "ResolveError::Firmware".to_owned(),
        ),
        ResolveError::Foreign => (
            "This file does not contain a recognized Game Boy cartridge header.".to_owned(),
            "ResolveError::Foreign".to_owned(),
        ),
        ResolveError::TruncatedHeader => (
            "This file is too short to hold a complete Game Boy cartridge header.".to_owned(),
            "ResolveError::TruncatedHeader".to_owned(),
        ),
        ResolveError::InvalidRamSizeCode(code) => (
            format!("This Game Boy cartridge declares an unknown RAM size code (${code:02X})."),
            format!("ResolveError::InvalidRamSizeCode({code:#04x})"),
        ),
        ResolveError::ImageTooLarge => (
            "This Game Boy cartridge image exceeds the maximum supported ROM size.".to_owned(),
            "ResolveError::ImageTooLarge".to_owned(),
        ),
        ResolveError::UnsupportedMapper(mapper) => {
            let label = match mapper {
                UnsupportedMapper::Known(kind) => rt::mapper_label(kind).to_owned(),
                UnsupportedMapper::Header(byte) => format!("cartridge type ${byte:02X}"),
                UnsupportedMapper::Gbx(fourcc) => {
                    format!("GBX mapper {}", String::from_utf8_lossy(&fourcc))
                }
                UnsupportedMapper::Fact(name) => name.to_owned(),
            };
            (
                format!(
                    "This Game Boy cartridge uses {label}, which is not yet executable in this build."
                ),
                format!("ResolveError::UnsupportedMapper({mapper:?})"),
            )
        }
    };
    Problem::new(summary, detail)
}

/// Format a concise technical summary for the Cartridge settings page and
/// library sidebar Technical → Board field.
pub(crate) fn cartridge_status(
    config: &Config,
    key: &str,
    bytes: &[u8],
    source: &Source,
) -> (String, bool) {
    let ext = source
        .game_path()
        .extension()
        .and_then(std::ffi::OsStr::to_str);
    match rt::inspect_cartridge(bytes, ext, true) {
        Ok(summary) => {
            let profile = rt::resolve_profile(
                &summary,
                option(config, key, GB_MODEL_KEY),
                prefer_cgb(config, key),
            );
            let mut text = format!(
                "{} · {} ({} KiB ROM",
                rt::profile_display_name(profile),
                summary.mapper_label,
                summary.rom_bytes / 1024
            );
            if summary.ram_bytes > 0 {
                let _ = write!(text, ", {} KiB RAM", summary.ram_bytes.div_ceil(1024));
            }
            text.push(')');
            let mut tags = Vec::new();
            match summary.cgb_mode {
                GbCgbMode::CgbOnly => tags.push("GBC only"),
                GbCgbMode::Dual => tags.push("Dual GB/GBC"),
                GbCgbMode::DmgOnly => tags.push("DMG"),
                GbCgbMode::NonStandard(_) => tags.push("Non-standard CGB flag"),
            }
            if summary.sgb_enhanced {
                tags.push("SGB Enhanced");
            }
            if summary.battery {
                tags.push("Battery");
            }
            if summary.has_rtc {
                tags.push("RTC");
            }
            if summary.has_rumble {
                tags.push("Rumble");
            }
            if !tags.is_empty() {
                let _ = write!(text, " · {}", tags.join(", "));
            }
            (text, false)
        }
        Err(error) => (cartridge_problem(error).summary, true),
    }
}

/// Locate the save and save-state paths for a Game Boy library entry.
pub(crate) fn save_files(folders: &Folders, config: &Config, key: &str) -> GameFiles {
    let saves = folders.path(DataFolder::Saves, config);
    let states = folders.path(DataFolder::States, config);
    let prefix = format!("{key}-");
    let save = std::fs::read_dir(&saves)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name();
            let text = name.to_str()?;
            (text.starts_with(&prefix) && text.ends_with(".sav")).then(|| entry.path())
        })
        .min()
        .unwrap_or_else(|| saves.join(format!("gb-{key}.sav")));
    let slots = std::array::from_fn(|i| states.join(format!("gb-{key}.slot{}.state", i + 1)));
    GameFiles {
        save,
        slots,
        notice: None,
    }
}

/// Staged Game Boy launch payload handed to [`Runtime::spawn_with`].
#[derive(Clone)]
pub(super) struct GbStart {
    params: GbLaunchParams,
    role: Role,
    boot_class: BootClass,
    boot_sha1: Option<&'static str>,
    boot_path: Option<PathBuf>,
}

impl GbStart {
    pub(super) const fn console(&self) -> &'static str {
        rt::profile_display_name(self.params.profile)
    }

    pub(super) fn diagnostic_firmware(&self) -> crate::diagnostic_log::Firmware {
        let name = rt::role_display_name(self.role);
        match (self.boot_class, &self.boot_path, self.boot_sha1) {
            (BootClass::Official, Some(path), _) => {
                crate::diagnostic_log::Firmware::File(name, path.clone())
            }
            (BootClass::Open, Some(path), _) => {
                crate::diagnostic_log::Firmware::File("Game Boy open boot ROM", path.clone())
            }
            (BootClass::Official, None, Some(sha1)) => {
                crate::diagnostic_log::Firmware::Known(name.into(), format!("SHA-1 {sha1}"))
            }
            (BootClass::Open, None, Some(sha1)) => crate::diagnostic_log::Firmware::Known(
                "Game Boy open boot ROM".into(),
                format!("SHA-1 {sha1}"),
            ),
            _ => crate::diagnostic_log::Firmware::Known(
                format!("{name} (handover)"),
                "Deterministic open handover".into(),
            ),
        }
    }

    pub(super) fn spawn(
        &self,
        clock: impl Clock + Send + 'static,
        options: RuntimeOptions,
        save_path: Option<PathBuf>,
        bytes: Vec<u8>,
    ) -> io::Result<(Runtime, top_runtime::FrameReceiver)> {
        let params = self.params.clone();
        Runtime::spawn_with(clock, save_path, options, move |initial_save| {
            let epoch = top_platform_sdl::local_clock()
                .ok()
                .map(|clock| clock.unix_seconds);
            GbDesktop::open(params, bytes, initial_save, epoch)
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
        })
    }
}

/// Stage a Game Boy or Game Boy Color cartridge before touching any running game.
pub(super) fn stage(
    config: &Config,
    folders: &Folders,
    source: Source,
    key: String,
    bytes: Vec<u8>,
    resolution: top_content::FamilyResolution,
) -> Result<Staged, Refusal> {
    let refuse = |problem| Refusal {
        source: Box::new(source.clone()),
        key: Some(key.clone()),
        choose_system: false,
        disc_choice: None,
        lynx_geometry: None,
        libretro_choice: None,
        nes_board: None,
        problem: Box::new(problem),
    };
    let ext = source
        .game_path()
        .extension()
        .and_then(std::ffi::OsStr::to_str);
    let explicit = matches!(
        resolution.provenance,
        top_content::FamilyProvenance::Explicit | top_content::FamilyProvenance::Declaration
    );
    let summary = rt::inspect_cartridge(&bytes, ext, explicit)
        .map_err(|error| refuse(cartridge_problem(error)))?;
    summary
        .board_profile()
        .require_supported()
        .map_err(|mapper| refuse(cartridge_problem(ResolveError::UnsupportedMapper(mapper))))?;

    let profile = rt::resolve_profile(
        &summary,
        option(config, &key, GB_MODEL_KEY),
        prefer_cgb(config, &key),
    );
    let role = rt::profile_role(profile);
    let mode = boot_mode(config, &key, role);
    let bios_dir = folders.path(DataFolder::Bios, config);
    let explicit_bios = crate::bios::path(config, role.id());
    let resolved_boot = rt::resolve_firmware(profile, mode, explicit_bios, &bios_dir)
        .map_err(|error| refuse(Problem::gb_firmware(error)))?;

    let randomize = power_on_random(config, &key);
    let seed = choose_cold_seed(randomize);
    let (presentation, custom_palette, palette_auto) = resolve_presentation(config, &key, profile);
    let run_ahead = stored_run_ahead(config, &key);

    let board_status = build_board_status(
        resolution,
        &summary,
        profile,
        resolved_boot.class,
        randomize,
    );

    let (files, save_enabled) = build_gb_files(config, folders, &key, &bytes, &summary, profile);
    folders
        .game(config, &key, Some(&source.title()))
        .map_err(|error| refuse(load_error::from_start(&error, &source.path)))?;

    let start = GbStart {
        params: GbLaunchParams {
            profile,
            seed,
            boot: resolved_boot.source,
            board: summary.board_profile(),
            presentation,
            custom_palette,
            palette_auto,
            run_ahead,
            use_host_rtc_epoch: true,
        },
        role,
        boot_class: resolved_boot.class,
        boot_sha1: resolved_boot.sha1,
        boot_path: resolved_boot.path,
    };

    Ok(Staged {
        trace: crate::load_trace::Trace::default(),
        discovery: None,
        mdplus: None,
        mdplus_off: None,
        patch_title: None,
        source,
        key,
        files,
        board: board_status,
        svp_cartridge_boot: false,
        family: resolution.family,
        disc_targets: Vec::new(),
        launch: Launch::Gb(Box::new(start)),
        save_enabled,
        bytes,
    })
}

fn build_gb_files(
    config: &Config,
    folders: &Folders,
    key: &str,
    bytes: &[u8],
    summary: &GbCartridgeSummary,
    profile: GbProfile,
) -> (GameFiles, bool) {
    let saves_dir = folders.path(DataFolder::Saves, config);
    let states_dir = folders.path(DataFolder::States, config);
    let save_name = rt::save_filename(bytes, &summary.board_profile(), profile);
    let save_enabled = save_name.is_some();
    let files = GameFiles {
        save: saves_dir.join(save_name.unwrap_or_else(|| format!("gb-{key}.sav"))),
        slots: std::array::from_fn(|i| states_dir.join(format!("gb-{key}.slot{}.state", i + 1))),
        notice: None,
    };
    (files, save_enabled)
}

fn build_board_status(
    resolution: top_content::FamilyResolution,
    summary: &GbCartridgeSummary,
    profile: GbProfile,
    boot_class: BootClass,
    randomize: bool,
) -> super::BoardStatus {
    let mut status = system_status(resolution);
    status.short = format!(
        "{} · {}",
        rt::profile_short_name(profile),
        summary.mapper_label
    );
    let boot_desc = match boot_class {
        BootClass::Official => "Official boot ROM",
        BootClass::Open => "Open boot ROM",
        BootClass::DeterministicHandover | BootClass::TestStub => {
            "Open handover (no boot ROM dump)"
        }
    };
    status.full = format!(
        "Runs on {} with {}. {}.",
        rt::profile_display_name(profile),
        summary.mapper_label,
        boot_desc,
    );
    if summary.sgb_enhanced {
        status.full.push_str(" SGB Enhanced cartridge.");
    }
    if randomize {
        status
            .full
            .push_str(" Power-on RAM randomisation active (developer option).");
    }
    if summary.bad_header_checksum {
        status
            .full
            .push_str(" Header checksum is invalid (official boot ROMs lock up on bad checksums).");
    }
    status
}

/// Build a deterministic headless Game Boy desktop session (no host RTC drift).
///
/// # Errors
/// Returns cartridge resolution, firmware, or power-on errors.
pub(crate) fn headless(
    config: &Config,
    key: &str,
    rom: Vec<u8>,
    explicit: bool,
) -> io::Result<GbDesktop> {
    let summary = rt::inspect_cartridge(&rom, None, explicit)
        .map_err(|error| io::Error::other(cartridge_problem(error).summary))?;
    summary
        .board_profile()
        .require_supported()
        .map_err(|mapper| {
            io::Error::other(cartridge_problem(ResolveError::UnsupportedMapper(mapper)).summary)
        })?;
    let profile = rt::resolve_profile(
        &summary,
        option(config, key, GB_MODEL_KEY),
        prefer_cgb(config, key),
    );
    let role = rt::profile_role(profile);
    let mode = boot_mode(config, key, role);
    let bios_dir = crate::bios::path(config, crate::bios::FOLDER).unwrap_or(Path::new(""));
    let explicit_bios = crate::bios::path(config, role.id());
    let resolved_boot = rt::resolve_firmware(profile, mode, explicit_bios, bios_dir)
        .map_err(|error| io::Error::other(Problem::gb_firmware(error).summary))?;
    let (presentation, custom_palette, palette_auto) = resolve_presentation(config, key, profile);
    let params = GbLaunchParams {
        profile,
        seed: DEFAULT_SEED,
        boot: resolved_boot.source,
        board: summary.board_profile(),
        presentation,
        custom_palette,
        palette_auto,
        run_ahead: stored_run_ahead(config, key),
        use_host_rtc_epoch: false,
    };
    GbDesktop::open(params, rom, None, None).map_err(io::Error::other)
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_content::{Family, FamilyProvenance, FamilyResolution};
    use top_runtime::MonotonicClock;

    fn synthetic_cart(title: &str, cgb: u8, sgb: bool, cart_type: u8, ram: u8) -> Vec<u8> {
        const LOGO: [u8; 48] = [
            0xce, 0xed, 0x66, 0x66, 0xcc, 0x0d, 0x00, 0x0b, 0x03, 0x73, 0x00, 0x83, 0x00, 0x0c,
            0x00, 0x0d, 0x00, 0x08, 0x11, 0x1f, 0x88, 0x89, 0x00, 0x0e, 0xdc, 0xcc, 0x6e, 0xe6,
            0xdd, 0xdd, 0xd9, 0x99, 0xbb, 0xbb, 0x67, 0x63, 0x6e, 0x0e, 0xec, 0xcc, 0xdd, 0xdc,
            0x99, 0x9f, 0xbb, 0xb9, 0x33, 0x3e,
        ];
        let mut rom = vec![0u8; 0x8000];
        rom[0x100..0x102].copy_from_slice(&[0x18, 0xfe]);
        rom[0x104..0x134].copy_from_slice(&LOGO);
        let bytes = title.as_bytes();
        let len = bytes.len().min(11);
        rom[0x134..0x134 + len].copy_from_slice(&bytes[..len]);
        rom[0x143] = cgb;
        if sgb {
            rom[0x146] = 0x03;
            rom[0x14b] = 0x33;
        }
        rom[0x147] = cart_type;
        rom[0x149] = ram;
        let mut sum = 0u8;
        for &b in &rom[0x134..0x14d] {
            sum = sum.wrapping_sub(b).wrapping_sub(1);
        }
        rom[0x14d] = sum;
        rom
    }

    #[test]
    fn user_with_no_boot_rom_dumps_can_stage_and_boot_gb_and_gbc() {
        let dir = tempfile::tempdir().unwrap();
        let folders = Folders::legacy(dir.path().to_owned());
        let config = Config::default();

        for (name, cgb, family, expected_prefix) in [
            ("mono.gb", 0x00, Family::GameBoy, "DMG ·"),
            ("dual.gbc", 0x80, Family::GameBoyColor, "CGB ·"),
            ("color.gbc", 0xc0, Family::GameBoyColor, "CGB ·"),
        ] {
            let rom = synthetic_cart("TESTROM", cgb, false, 0x03, 0x02);
            let path = dir.path().join(name);
            std::fs::write(&path, &rom).unwrap();
            let key = crate::game_key(&rom);
            let resolution = FamilyResolution {
                family,
                conflicting_hints: false,
                provenance: FamilyProvenance::Header,
            };
            let staged = stage(&config, &folders, Source::file(&path), key, rom, resolution)
                .expect("should stage with zero boot ROM dumps");
            assert!(
                staged.board.short.starts_with(expected_prefix),
                "{name}: {}",
                staged.board.short
            );
            assert!(staged.save_enabled);
            let runtime = staged
                .spawn(MonotonicClock::default(), RuntimeOptions::default())
                .expect("should spawn without boot ROM dumps");
            drop(runtime);
        }
    }

    #[test]
    fn official_boot_mode_names_exact_missing_firmware_role() {
        let dir = tempfile::tempdir().unwrap();
        let folders = Folders::legacy(dir.path().to_owned());
        let mut config = Config::default();
        config
            .options
            .insert(GB_BOOT_MODE_KEY.into(), "official".into());

        let rom = synthetic_cart("NEEDBOOT", 0xc0, false, 0x00, 0x00);
        let path = dir.path().join("color.gbc");
        std::fs::write(&path, &rom).unwrap();
        let key = crate::game_key(&rom);
        let resolution = FamilyResolution {
            family: Family::GameBoyColor,
            conflicting_hints: false,
            provenance: FamilyProvenance::Header,
        };
        let refusal = stage(&config, &folders, Source::file(&path), key, rom, resolution)
            .err()
            .expect("must refuse when official boot ROM is missing");
        assert!(refusal.problem.firmware);
        assert_eq!(
            refusal.problem.firmware_system,
            Some(top_ui::game_list::System::GameBoyColor)
        );
        assert!(
            refusal.problem.detail.contains("gb-cgb"),
            "{}",
            refusal.problem.detail
        );
    }

    #[test]
    fn prefer_cgb_and_per_game_override_select_expected_models() {
        let dir = tempfile::tempdir().unwrap();
        let folders = Folders::legacy(dir.path().to_owned());
        let rom = synthetic_cart("MONOGAME", 0x00, true, 0x00, 0x00);
        let path = dir.path().join("mono.gb");
        std::fs::write(&path, &rom).unwrap();
        let key = crate::game_key(&rom);
        let resolution = FamilyResolution {
            family: Family::GameBoy,
            conflicting_hints: false,
            provenance: FamilyProvenance::Header,
        };

        let mut config = Config::default();
        config.options.insert(GB_PREFER_CGB_KEY.into(), "on".into());
        let staged = stage(
            &config,
            &folders,
            Source::file(&path),
            key.clone(),
            rom.clone(),
            resolution,
        )
        .unwrap();
        assert!(staged.board.short.starts_with("CGB ·"));
        assert!(staged.board.full.contains("SGB Enhanced"));

        config
            .game_options
            .entry(key.clone())
            .or_default()
            .insert(GB_MODEL_KEY.into(), "mgb".into());
        let staged = stage(&config, &folders, Source::file(&path), key, rom, resolution).unwrap();
        assert!(staged.board.short.starts_with("MGB ·"));
    }

    #[test]
    fn bios_rows_cover_all_eight_roles_without_warning_by_default() {
        let dir = tempfile::tempdir().unwrap();
        let config = Config::default();
        let rows = bios_rows(&config, dir.path());
        assert_eq!(rows.len(), 8);
        assert!(rows.iter().all(|row| !row.warning));
        assert_eq!(rows[0].key, "gb-cgb");
        assert!(rows[0].status.contains("Open boot ROM"));
    }
}
