// SPDX-License-Identifier: MPL-2.0
//! Starting a Sega Dreamcast disc (ADR-0060). The console needs the 2 MiB boot
//! ROM; a launch without it is refused and names what is missing.
//!
//! The discs are the opened image, or the numbered set or playlist it belongs
//! to, and the drive swaps between them. The console follows the region of the
//! first disc's IP.BIN area symbols unless the player chose one.

use std::{io, path::Path};

use top_content::{
    ContentId, DiscFamily, Family, MediumId, MediumScheme, Profile, ResidentDisc, firmware,
};
use top_gfx::draw3d::{ExecutionProfile, MetalProbe, ResolutionScale};
use top_host_api::{DevicePath, EnhancementClass, OptionCategory, OptionDef, OptionValue};
use top_runtime::{
    Clock, RuntimeOptions,
    config::Config,
    content_key,
    launch::dc::{
        BROADCAST_KEY, BROADCASTS, BootFirmware, Broadcast, CABLE_KEY, CABLES, CivilTime,
        ConsoleProfile, ConsoleRegion, DcController, DcStart, INTERNAL_RESOLUTION_KEY,
        INTERNAL_RESOLUTIONS, REGION_KEY, REGIONS, RENDERER_KEY, RENDERERS, RenderFallback,
        RendererChoice, ResolvedRenderConfig, cable_label, chosen_broadcast, chosen_cable,
        chosen_internal_resolution, chosen_region, chosen_renderer, console_profile, disc_region,
        region_label, renderer_label, resolve_firmware,
    },
    mdcd::CdToc,
    save_units::{Choice, choice_key},
};
use top_session::dc::DrawnBy;
use top_ui::{game_list::System, settings::DataFolder};

use super::{
    BoardSource, BoardStatus, GameRuntime, Launch, Refusal, Source, Staged, ngcd, pcfx::DiscSet,
};
use crate::{
    diagnostic_log::{self, Firmware},
    folders::{Folders, GameFiles},
    load_error::Problem,
    load_trace::Trace,
};

/// The GPU renderer of this host (ADR-0096). Tests see a host without one, so
/// that they give the same results everywhere.
#[cfg(all(target_os = "macos", not(test)))]
mod host {
    use top_runtime::launch::dc::RendererFactory;

    pub(super) use top_gfx_metal::SystemMetalProbe as Probe;
    pub(super) const RENDERER: Option<RendererFactory> = Some(top_gfx_metal::open);
}
#[cfg(not(all(target_os = "macos", not(test))))]
mod host {
    use top_runtime::launch::dc::RendererFactory;

    pub(super) use top_gfx::draw3d::NullMetalProbe as Probe;
    pub(super) const RENDERER: Option<RendererFactory> = None;
}

const GENERAL: &str = "general";
const VIDEO: &str = "video";
const CLOCK_KEY: &str = "dc.rtc";
/// `on` lets Balanced run SH-4 blocks as host code (ADR-0095 §7.7). It has no
/// row in the settings until it was measured with games: a launch without a
/// window sets it, and `run.status` shows what came of it.
const HOST_CODE_KEY: &str = "dc.host_code";
const PORTS: &str = "dc.ports";
const PORT_KEYS: [(&str, [&str; 2]); 4] = [
    ("dc.port_a", ["dc.vmu_a1", "dc.vmu_a2"]),
    ("dc.port_b", ["dc.vmu_b1", "dc.vmu_b2"]),
    ("dc.port_c", ["dc.vmu_c1", "dc.vmu_c2"]),
    ("dc.port_d", ["dc.vmu_d1", "dc.vmu_d2"]),
];

pub(crate) fn game_key(key: &str) -> bool {
    content_key::is_dc(key)
}

pub(crate) fn disc_key(disc: &ResidentDisc) -> String {
    content_key::dc_disc(disc.fingerprint())
}

/// The rows of the settings page.
pub(crate) fn options() -> (Vec<OptionCategory>, Vec<OptionDef>) {
    let general = OptionCategory {
        key: GENERAL.into(),
        label: "General".into(),
        description: String::new(),
    };
    let region = OptionDef {
        key: REGION_KEY.into(),
        label: "Console region".into(),
        description: "Automatic uses the disc’s region when available and falls back to North America. Changes apply the next time the game starts.".into(),
        category: Some(GENERAL.into()),
        values: REGIONS
            .iter()
            .map(|&(key, label)| OptionValue {
                key: key.into(),
                label: label.into(),
            })
            .collect(),
        default: REGIONS[0].0.into(),
        takes_effect_on_load: true,
        enhancement: Some(EnhancementClass::Configuration),
    };
    let standard = OptionDef {
        key: BROADCAST_KEY.into(),
        label: "TV standard".into(),
        description: "Automatic follows the console region. Each standard has separate console settings. VGA uses 60 Hz. Restart the game to apply changes.".into(),
        category: Some(GENERAL.into()),
        values: BROADCASTS.iter().map(|&(key, label)| OptionValue {
            key: key.into(),
            label: label.into(),
        }).collect(),
        default: BROADCASTS[0].0.into(),
        takes_effect_on_load: true,
        enhancement: Some(EnhancementClass::Configuration),
    };
    let cable = OptionDef {
        key: CABLE_KEY.into(),
        label: "Video cable".into(),
        description: "The video cable wired to the console. VGA selects 480p progressive scan; some titles require composite or RGB. It changes the next time the game starts.".into(),
        category: Some(GENERAL.into()),
        values: CABLES
            .iter()
            .map(|&(key, label)| OptionValue {
                key: key.into(),
                label: label.into(),
            })
            .collect(),
        default: CABLES[0].0.into(),
        takes_effect_on_load: true,
        enhancement: Some(EnhancementClass::Configuration),
    };
    let clock = top_runtime::family::clock_start_option(CLOCK_KEY, Family::Dc);
    let ports = OptionCategory {
        key: PORTS.into(),
        label: "Controllers and memory units".into(),
        description: String::new(),
    };
    let mut rows = vec![region, standard, cable, clock];
    for (letter, (pad, sockets)) in ('A'..='D').zip(PORT_KEYS) {
        rows.push(toggle(pad, format!("Controller {letter}"), letter == 'A',
            "Connect a controller on the next start. Its memory units are available only while it is connected."));
        for (number, key) in (1..).zip(sockets) {
            rows.push(toggle(key, format!("Memory unit in {letter}{number}"), letter == 'A' && number == 1,
                "Share a memory unit across games in this socket. Match the socket settings used when saving a state before loading it. Restart the game to apply changes."));
        }
    }
    let play_available = top_runtime::execution::profiles(System::Dc, ExecutionProfile::Play)
        .contains(&ExecutionProfile::Play);
    rows.extend(render_options_for_availability(
        play_available,
        host::Probe.probe().available,
    ));
    (vec![general, ports], rows)
}

/// The internal resolutions that the GPU renderer has: 1× to 4×.
const GPU_RESOLUTIONS: usize = 4;

/// Build the Dreamcast Video tab renderer and internal resolution rows for the
/// given profile and host GPU availability, matching `ngcd_speed_option` so the
/// UI never advertises unavailable load-time controls. Only the GPU renderer
/// draws above 1×, up to [`GPU_RESOLUTIONS`].
pub(crate) fn render_options_for_availability(
    play_available: bool,
    gpu_available: bool,
) -> [OptionDef; 2] {
    let gpu_ready = play_available && gpu_available;
    let renderer_values: &[(&str, &str)] = if gpu_ready {
        &RENDERERS
    } else {
        &RENDERERS[..1]
    };
    let renderer_desc = if gpu_ready {
        "Chooses the PowerVR2 3D renderer. GPU applies only in Balanced and draws the same picture as Software at 1×. Accurate always uses Software. Restart the game to apply changes."
    } else if play_available {
        "Uses the 1× PowerVR2 software reference renderer. This host has no GPU that the GPU renderer supports. Restart the game to apply changes."
    } else {
        "Uses the 1× PowerVR2 software reference renderer. The GPU renderer needs Balanced. Restart the game to apply changes."
    };
    let renderer = OptionDef {
        key: RENDERER_KEY.into(),
        label: "3D renderer".into(),
        description: renderer_desc.into(),
        category: Some(VIDEO.into()),
        values: renderer_values
            .iter()
            .map(|&(key, label)| OptionValue {
                key: key.into(),
                label: label.into(),
            })
            .collect(),
        default: RENDERERS[0].0.into(),
        takes_effect_on_load: true,
        enhancement: Some(EnhancementClass::InformedPresentation),
    };
    let (resolutions, resolution_desc) = if gpu_ready {
        (
            GPU_RESOLUTIONS,
            "Draws 3D with more pixels than the console. Applies only to the GPU renderer in Balanced. Higher values need a faster GPU. Restart the game to apply changes.",
        )
    } else {
        (
            1,
            "Native 1× resolution. Higher values need the GPU renderer in Balanced.",
        )
    };
    let internal_resolution = OptionDef {
        key: INTERNAL_RESOLUTION_KEY.into(),
        label: "Internal resolution".into(),
        description: resolution_desc.into(),
        category: Some(VIDEO.into()),
        values: INTERNAL_RESOLUTIONS[..resolutions]
            .iter()
            .map(|&(key, label)| OptionValue {
                key: key.into(),
                label: label.into(),
            })
            .collect(),
        default: INTERNAL_RESOLUTIONS[0].0.into(),
        takes_effect_on_load: true,
        enhancement: Some(EnhancementClass::InformedPresentation),
    };
    [renderer, internal_resolution]
}

fn toggle(key: &str, label: String, on: bool, help: &str) -> OptionDef {
    OptionDef {
        key: key.into(),
        label,
        description: help.into(),
        category: Some(PORTS.into()),
        values: [("off", "Off"), ("on", "On")]
            .map(|(key, label)| OptionValue {
                key: key.into(),
                label: label.into(),
            })
            .into(),
        default: if on { "on" } else { "off" }.into(),
        takes_effect_on_load: true,
        enhancement: Some(EnhancementClass::Configuration),
    }
}

/// Default launch choice for one Dreamcast VMU socket when no explicit
/// `unit.memory-unit@<port>.<socket>` override is stored.
pub(crate) fn default_slot_choice(config: &Config, game: &str, path: DevicePath) -> Choice {
    let enabled = |key, default| match ngcd::option(config, game, key) {
        Some("on") => true,
        Some("off") => false,
        _ => default,
    };
    let Ok(port) = usize::try_from(path.port) else {
        return Choice::Empty;
    };
    let [socket @ 1..=2, 0, 0] = path.sockets else {
        return Choice::Empty;
    };
    let Some(&(pad_key, sockets)) = PORT_KEYS.get(port) else {
        return Choice::Empty;
    };
    let slot = usize::from(socket - 1);
    if enabled(pad_key, port == 0) && enabled(sockets[slot], port == 0 && slot == 0) {
        Choice::Default
    } else {
        Choice::Empty
    }
}

/// Each socket has its own shared card (ADR-0070 U6). Turning off a
/// controller leaves both files alone and preserves the socket preferences.
/// An explicit `unit.memory-unit@<port>.<socket>` choice from the Memory Cards
/// UI overrides the on/off default for that socket.
fn controllers(config: &Config, game: &str) -> [Option<DcController>; 4] {
    let enabled = |key, default| match ngcd::option(config, game, key) {
        Some("on") => true,
        Some("off") => false,
        _ => default,
    };
    let runtime = top_runtime::family::runtime(Family::Dc);
    let mut used = std::collections::BTreeSet::new();
    std::array::from_fn(|index| {
        let (key, sockets) = PORT_KEYS[index];
        enabled(key, index == 0).then(|| DcController {
            units: std::array::from_fn(|slot| {
                let path = DevicePath {
                    port: u32::try_from(index).expect("four ports"),
                    sockets: [u8::try_from(slot + 1).expect("two sockets"), 0, 0],
                };
                let choice = runtime
                    .and_then(|rt| {
                        let slot_decl = rt.unit_slots().get(index * 2 + slot)?;
                        let opt_key = choice_key(rt.saves(), slot_decl);
                        config
                            .game_options
                            .get(game)
                            .and_then(|opts| opts.get(&opt_key))
                            .map(|raw| Choice::parse(Some(raw.as_str())))
                    })
                    .transpose()
                    .ok()
                    .flatten();
                let id = match choice {
                    Some(Choice::Empty) => None,
                    Some(Choice::Unit(id)) => Some(id),
                    Some(Choice::Default) => Some(top_runtime::save_names::default_unit(
                        "dc",
                        "memory-unit",
                        path,
                    )),
                    None => enabled(sockets[slot], index == 0 && slot == 0)
                        .then(|| top_runtime::save_names::default_unit("dc", "memory-unit", path)),
                }?;
                used.insert(id).then_some(id)
            }),
        })
    })
}

/// Read the player's Dreamcast renderer preference (game override before
/// global), defaulting to [`RendererChoice::Software`].
pub(crate) fn requested_renderer(config: &Config, key: &str) -> RendererChoice {
    chosen_renderer(ngcd::option(config, key, RENDERER_KEY))
}

/// Read the player's Dreamcast internal resolution preference (game override
/// before global), defaulting to `1x` native.
pub(crate) fn requested_internal_resolution(config: &Config, key: &str) -> ResolutionScale {
    chosen_internal_resolution(ngcd::option(config, key, INTERNAL_RESOLUTION_KEY))
}

/// Resolve and validate the Dreamcast renderer and internal resolution under
/// an explicit execution `profile` and Metal `probe`.
pub(crate) fn render_config_with_probe(
    config: &Config,
    key: &str,
    profile: ExecutionProfile,
    probe: &dyn MetalProbe,
) -> ResolvedRenderConfig {
    ResolvedRenderConfig::resolve(
        profile,
        requested_renderer(config, key),
        requested_internal_resolution(config, key),
        probe,
    )
}

/// Resolve and validate the Dreamcast renderer and internal resolution for the
/// configured launch profile on this host.
pub(crate) fn render_config(config: &Config, key: &str) -> ResolvedRenderConfig {
    let profile = config.launch_profile(System::Dc, key);
    render_config_with_probe(config, key, profile, &host::Probe)
}

/// Localized explanation for an active Dreamcast renderer/resolution fallback.
pub(crate) fn fallback_text(locale: &top_i18n::LocaleSnapshot, fallback: RenderFallback) -> String {
    locale.t(fallback.message_id())
}

/// Put in the board status what draws the frames of a session that asked for
/// the GPU. Returns what to tell the player when that is not the GPU.
pub(crate) fn show_renderer(
    locale: &top_i18n::LocaleSnapshot,
    board: &mut BoardStatus,
    drawn_by: &DrawnBy,
) -> Option<String> {
    let (line, notice) = match drawn_by {
        DrawnBy::Device(name) => (
            top_i18n::t!(locale => "dc-renderer-device", device = name.as_str()),
            None,
        ),
        DrawnBy::Software(reason) => {
            // The software draws at 1× whatever the resolution was.
            let software = format!(
                "{} {}",
                renderer_label(RendererChoice::Software),
                ResolutionScale::NATIVE
            );
            for (scale, _) in INTERNAL_RESOLUTIONS {
                let gpu = format!("{} {scale}", renderer_label(RendererChoice::Gpu));
                for text in [&mut board.short, &mut board.full] {
                    *text = text.replacen(&gpu, &software, 1);
                }
            }
            let line = top_i18n::t!(locale => "dc-renderer-stopped", reason = reason.as_str());
            (line.clone(), Some(line))
        }
    };
    board.full.push('\n');
    board.full.push_str(&line);
    notice
}

struct ConsoleChoice<'a> {
    profile: ConsoleProfile,
    bios: Option<&'a Path>,
    source: BoardSource,
}

/// The board line describes the region, TV standard, cable and boot ROM. A saved cable
/// choice can select composite even though it is also the fallback.
fn console<'a>(config: &'a Config, key: &str, disc: &CdToc) -> ConsoleChoice<'a> {
    let chosen = chosen_region(ngcd::option(config, key, REGION_KEY));
    let (region, mut source) = if let Some(region) = chosen {
        (region, BoardSource::Explicit)
    } else if let Some(region) = disc_region(disc) {
        (region, BoardSource::Header)
    } else {
        (ConsoleRegion::NorthAmerica, BoardSource::Detected)
    };
    let cable = ngcd::option(config, key, CABLE_KEY)
        .filter(|value| CABLES.iter().any(|(key, _)| key == value));
    let bios = crate::bios::path(config, firmware::Slot::DcBoot.key());
    let standard = chosen_broadcast(ngcd::option(config, key, BROADCAST_KEY));
    if cable.is_some() || bios.is_some() || standard.is_some() {
        source = BoardSource::Explicit;
    }
    let mut profile = console_profile(region, standard);
    profile.cable = chosen_cable(cable);
    ConsoleChoice {
        profile,
        bios,
        source,
    }
}

fn host_code(config: &Config, key: &str) -> bool {
    ngcd::option(config, key, HOST_CODE_KEY) == Some("on")
}

/// An admitted console with its discs, ready to start any number of times.
pub(super) struct Media {
    profile: ConsoleProfile,
    firmware: BootFirmware,
    discs: Vec<CdToc>,
    /// The disc in the drive when the power comes on.
    initial: usize,
    fixed: Option<CivilTime>,
    ports: [Option<DcController>; 4],
    render: ResolvedRenderConfig,
    pub(super) execution: ExecutionProfile,
    /// Whether the host asks for SH-4 blocks as host code.
    native: bool,
    pub titles: Vec<String>,
}

impl Media {
    /// # Errors
    /// Returns a startup error.
    pub(super) fn spawn(
        &self,
        clock: impl Clock + Send + 'static,
        save: &Path,
        options: RuntimeOptions,
    ) -> io::Result<GameRuntime> {
        let folder = save
            .parent()
            .ok_or_else(|| io::Error::other("Missing Dreamcast saves folder"))?;
        let choice = super::clock::start(self.fixed)?;
        DcStart {
            firmware: self.firmware.clone(),
            profile: self.profile,
            discs: self.discs.clone(),
            initial: self.initial,
            date: CivilTime::Y2000,
            render: self.render,
            execution: self.execution,
            renderer: host::RENDERER,
            native: self.native,
        }
        .spawn_saved(clock, options, folder.to_owned().into(), choice, self.ports)
        .map(GameRuntime::new)
    }

    pub(super) fn diagnostic_media(&self) -> diagnostic_log::Media {
        diagnostic_log::Media {
            system: Family::Dc.label(),
            region: Some(region_label(self.profile.region).into()),
            discs: self
                .discs
                .iter()
                .map(diagnostic_log::Disc::from_toc)
                .collect(),
            is_disc_boot: true,
            firmware: vec![Firmware::File(
                "Dreamcast boot ROM",
                self.firmware.path.clone(),
            )],
            ..diagnostic_log::Media::default()
        }
    }
}

/// The stem of the state files: the key of a game on one disc, and the digest
/// of the list for a set, so that every disc of the set finds the same states
/// (ADR-0066 K3).
fn state_stem(key: &str, discs: &[CdToc], fingerprints: &[[u8; 32]]) -> String {
    let profile = Profile::from_key(System::Dc.info().key);
    let Some(profile) = profile.filter(|_| fingerprints.len() > 1) else {
        return key.to_owned();
    };
    let media = fingerprints
        .iter()
        .zip(discs)
        .enumerate()
        .map(|(place, (&digest, disc))| MediumId {
            role: match place {
                0 => "disc".into(),
                _ => format!("disc.{}", place + 1),
            },
            scheme: MediumScheme::Fingerprint,
            digest,
            size: u64::from(disc.lead_out()),
        })
        .collect();
    ContentId { profile, media }.set_key(Family::Dc.key())
}

/// Stage the console for an opened disc.
///
/// # Errors
/// Reports a disc that cannot be used, or the boot ROM that is missing.
pub(crate) fn stage(
    config: &Config,
    folders: &Folders,
    source: &Source,
    mounted: Option<ngcd::Choice>,
    trace: &Trace,
) -> Result<Staged, Refusal> {
    let Some(choice) = mounted else {
        return Err(Refusal::new(source, None, Problem::dc_no_disc()));
    };
    let key = disc_key(&choice.probe.disc);
    let refuse = |problem| Refusal::new(source, Some(key.clone()), problem);
    let set = DiscSet::prepare(choice, DiscFamily::Dreamcast, "error-dc-disc-foreign")
        .map_err(|problem| refuse(*problem))?;
    let fingerprints: Vec<_> = set.discs.iter().map(ResidentDisc::fingerprint).collect();
    let discs: Vec<CdToc> = set.discs.iter().map(|disc| disc.toc().clone()).collect();
    let choice = console(config, &key, &discs[set.initial]);
    let firmware = resolve_firmware(choice.bios, &folders.path(DataFolder::Bios, config))
        .map_err(|error| refuse(Problem::dc_firmware(error)))?;
    let files = save_files(folders, config, &state_stem(&key, &discs, &fingerprints));
    let media = Media {
        profile: choice.profile,
        firmware,
        discs,
        initial: set.initial,
        fixed: super::clock::fixed(config, &key, CLOCK_KEY, Family::Dc),
        ports: controllers(config, &key),
        render: render_config(config, &key),
        execution: config.launch_profile(System::Dc, &key),
        native: host_code(config, &key),
        titles: set.titles,
    };
    Ok(staged(source, key, files, media, choice.source, trace))
}

/// State slots use the game stem. The store uses the parent saves folder.
pub(crate) fn save_files(folders: &Folders, config: &Config, stem: &str) -> GameFiles {
    let states = folders.path(DataFolder::States, config);
    GameFiles {
        save: folders
            .path(DataFolder::Saves, config)
            .join(format!("{stem}.sav")),
        slots: std::array::from_fn(|i| states.join(format!("{stem}.slot{}.state", i + 1))),
        notice: None,
    }
}

fn staged(
    source: &Source,
    key: String,
    files: GameFiles,
    media: Media,
    board_source: BoardSource,
    trace: &Trace,
) -> Staged {
    let name = Family::Dc.label();
    let short = format!(
        "{} · {} · {} · {} · {} {}",
        region_label(media.profile.region),
        match media.profile.broadcast {
            Broadcast::Ntsc => "NTSC",
            Broadcast::Pal => "PAL",
            Broadcast::PalM => "PAL-M",
            Broadcast::PalN => "PAL-N",
        },
        cable_label(media.profile.cable),
        media.firmware.revision,
        renderer_label(media.render.effective_renderer),
        media.render.effective_scale(),
    );
    let mut full = format!("{name} · {short}");
    if let Some(fallback) = media.render.fallback {
        full.push('\n');
        full.push_str(&fallback_text(&top_i18n::active(), fallback));
    }
    if let Some(title) = media.titles.get(media.initial) {
        full.push('\n');
        full.push_str(title);
    }
    Staged {
        trace: trace.clone(),
        discovery: None,
        mdplus_off: None,
        mdplus: None,
        patch_title: None,
        content: Vec::new(),
        locator: source.clone().into(),
        key,
        files,
        board: BoardStatus {
            short,
            full,
            source: board_source,
            sms_profile: None,
        },
        svp_cartridge_boot: false,
        movie: None,
        family: Family::Dc,
        disc_targets: Vec::new(),
        machine_key: None,
        launch: Launch::Dc(Box::new(media)),
        save_enabled: false,
        bytes: Vec::new(),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::{fs, sync::Arc};

    use top_content::{ImportOptions, StreamOptions, stream_disc};
    use top_gfx::draw3d::NullMetalProbe;
    use top_runtime::launch::dc::Cable;

    use super::*;

    /// A console with a synthetic 2 MiB boot ROM that loops in place, and no disc.
    pub(crate) fn synthetic(folders: &Folders, config: &Config) -> Staged {
        let mut bytes = vec![0u8; 0x20_0000];
        // BRA -2; NOP.
        bytes[0..4].copy_from_slice(&[0xFE, 0xAF, 0x09, 0x00]);
        let key = content_key::dc_disc([0x44; 32]);
        let choice = console(config, &key, &CdToc::default());
        let media = Media {
            profile: choice.profile,
            firmware: BootFirmware {
                bytes: Arc::from(bytes),
                revision: "0.0",
                path: "dc_boot.bin".into(),
            },
            discs: Vec::new(),
            initial: 0,
            fixed: Some(CivilTime::Y2000),
            ports: controllers(config, &key),
            render: render_config(config, &key),
            execution: config.launch_profile(System::Dc, &key),
            native: host_code(config, &key),
            titles: vec!["Disc 1".into()],
        };
        let files = save_files(folders, config, &key);
        staged(
            &Source::file("disc.gdi"),
            key,
            files,
            media,
            choice.source,
            &Trace::default(),
        )
    }

    #[test]
    fn port_defaults_and_game_overrides_keep_the_same_cards() {
        let mut config = Config::default();
        let defaults = controllers(&config, "game");
        let a = defaults[0].unwrap();
        assert!(a.units[0].is_some());
        assert_eq!(a.units[1], None);
        assert_eq!(&defaults[1..], &[None; 3]);
        for (key, sockets) in PORT_KEYS {
            for setting in [key, sockets[0], sockets[1]] {
                config.options.insert(setting.into(), "on".into());
            }
        }
        let all = controllers(&config, "game");
        let units: std::collections::BTreeSet<_> = all
            .iter()
            .flatten()
            .flat_map(|pad| pad.units)
            .flatten()
            .collect();
        assert_eq!(units.len(), 8);
        assert_eq!(all[0].unwrap().units[0], a.units[0]);
        let own = config.game_options.entry("game".into()).or_default();
        own.insert("dc.port_a".into(), "off".into());
        // Stale game values fall back to the device defaults even if
        // the corresponding global preferences are both on.
        own.insert("dc.port_b".into(), "invalid".into());
        own.insert("dc.vmu_c2".into(), "invalid".into());
        own.insert("dc.vmu_d1".into(), "off".into());
        let custom = controllers(&config, "game");
        assert_eq!(custom[0], None);
        assert_eq!(custom[1], None);
        assert_eq!(custom[2].unwrap().units, [all[2].unwrap().units[0], None]);
        assert_eq!(custom[3].unwrap().units, [None, all[3].unwrap().units[1]]);
        assert_eq!(controllers(&config, "other"), all);
    }

    #[test]
    fn empty_a1_loads_a_state_from_the_original_cardless_launch() {
        use crate::launch::tests::{command, state};
        use top_runtime::{Command, MonotonicClock, Reply};

        let root = tempfile::tempdir().unwrap();
        let folders = Folders::legacy(root.path().to_owned());
        let mut config = Config::default();
        config.options.insert("dc.vmu_a1".into(), "off".into());
        let staged = synthetic(&folders, &config);
        let Launch::Dc(media) = &staged.launch else {
            panic!("expected Dreamcast");
        };
        let original = DcStart {
            firmware: media.firmware.clone(),
            profile: media.profile,
            discs: media.discs.clone(),
            initial: media.initial,
            date: CivilTime::Y2000,
            render: media.render,
            execution: ExecutionProfile::Exact,
            renderer: None,
            native: false,
        };
        let mut old = GameRuntime::new(
            original
                .spawn(MonotonicClock::default(), RuntimeOptions::default())
                .unwrap(),
        );
        let file = state(&mut old);
        old.runtime.shutdown().unwrap();
        let mut current = staged
            .spawn(MonotonicClock::default(), RuntimeOptions::default())
            .unwrap();
        assert!(matches!(
            command(&mut current, Command::Load(file)),
            Reply::Done
        ));
        current.runtime.shutdown().unwrap();
    }

    #[test]
    fn a_set_has_one_stem_and_a_single_disc_keeps_its_key() {
        let disc = CdToc::default();
        let one = state_stem("dc-disc-x", std::slice::from_ref(&disc), &[[1; 32]]);
        assert_eq!(one, "dc-disc-x");
        let discs = [disc.clone(), disc];
        let set = state_stem("dc-disc-x", &discs, &[[1; 32], [2; 32]]);
        assert!(set.starts_with("dc-set-") && set.len() == 7 + 64, "{set}");
        assert_eq!(set, state_stem("dc-disc-y", &discs, &[[1; 32], [2; 32]]));
        assert_ne!(set, state_stem("dc-disc-x", &discs, &[[2; 32], [1; 32]]));
    }

    #[test]
    fn board_source_follows_region_precedence() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("disc.gdi");
        fs::write(
            &path,
            "3\n1 0 4 2048 low.bin 0\n2 1 0 2352 audio.raw 0\n3 45000 4 2048 high.bin 0\n",
        )
        .unwrap();
        fs::write(dir.path().join("low.bin"), [0; 2048]).unwrap();
        fs::write(dir.path().join("audio.raw"), [0; 2352]).unwrap();
        let mut boot = [0; 2048];
        boot[..16].copy_from_slice(b"SEGA SEGAKATANA ");
        boot[0x30..0x38].copy_from_slice(b"  E     ");
        fs::write(dir.path().join("high.bin"), boot).unwrap();
        let disc = stream_disc(&path, &ImportOptions::new(), &StreamOptions::default()).unwrap();
        let resolved = |config: &Config, key| {
            let choice = console(config, key, disc.toc());
            (choice.profile.region, choice.source)
        };
        let mut config = Config::default();
        let europe = (ConsoleRegion::Europe, BoardSource::Header);
        assert_eq!(resolved(&config, "game"), europe);
        config.options.insert(REGION_KEY.into(), "japan".into());
        let japan = (ConsoleRegion::Japan, BoardSource::Explicit);
        assert_eq!(resolved(&config, "game"), japan);
        let own = config.game_options.entry("game".into()).or_default();
        own.insert(REGION_KEY.into(), "usa".into());
        assert_eq!(
            resolved(&config, "game"),
            (ConsoleRegion::NorthAmerica, BoardSource::Explicit)
        );
        assert_eq!(resolved(&config, "other"), japan);
        for value in ["auto", "invalid"] {
            let own = config.game_options.entry("game".into()).or_default();
            own.insert(REGION_KEY.into(), value.into());
            assert_eq!(resolved(&config, "game"), europe);
        }
    }

    #[test]
    fn television_standard_is_independent_of_region_and_cable() {
        let mut config = Config::default();
        let disc = CdToc::default();
        config.options.insert(BROADCAST_KEY.into(), "pal".into());
        let chosen = console(&config, "game", &disc);
        assert_eq!(chosen.profile.region, ConsoleRegion::NorthAmerica);
        assert_eq!(chosen.profile.broadcast, Broadcast::Pal);
        assert_eq!(chosen.source, BoardSource::Explicit);
        for value in ["auto", "invalid"] {
            config
                .game_options
                .entry("game".into())
                .or_default()
                .insert(BROADCAST_KEY.into(), value.into());
            let choice = console(&config, "game", &disc);
            assert_eq!(choice.profile.broadcast, Broadcast::Ntsc);
            assert_eq!(choice.source, BoardSource::Detected);
        }
        config.options.insert(CABLE_KEY.into(), "vga".into());
        let choice = console(&config, "other", &disc);
        assert_eq!(choice.profile.cable, Cable::Vga);
        assert_eq!(choice.profile.broadcast, Broadcast::Pal);
    }

    #[test]
    fn board_source_counts_only_valid_cable_choices() {
        let mut config = Config::default();
        let disc = CdToc::default();
        config.options.insert(CABLE_KEY.into(), "vga".into());
        let choice = console(&config, "game", &disc);
        assert_eq!(choice.profile.cable, Cable::Vga);
        assert_eq!(choice.source, BoardSource::Explicit);
        for (value, cable, source) in [
            ("rgb", Cable::Rgb, BoardSource::Explicit),
            ("composite", Cable::Composite, BoardSource::Explicit),
            ("invalid", Cable::Composite, BoardSource::Detected),
        ] {
            let own = config.game_options.entry("game".into()).or_default();
            own.insert(CABLE_KEY.into(), value.into());
            let choice = console(&config, "game", &disc);
            assert_eq!((choice.profile.cable, choice.source), (cable, source));
        }
    }

    #[test]
    fn staged_board_source_follows_the_boot_rom_choice() {
        let folders = Folders::legacy("root".into());
        let mut config = Config::default();
        let slot = firmware::Slot::DcBoot.key();
        crate::bios::set_path(&mut config, slot, Some(""));
        let automatic = console(&config, "game", &CdToc::default());
        assert_eq!(automatic.profile.region, ConsoleRegion::NorthAmerica);
        assert_eq!(automatic.profile.cable, Cable::Composite);
        assert_eq!(automatic.bios, None);
        assert_eq!(
            synthetic(&folders, &config).board.source,
            BoardSource::Detected
        );
        crate::bios::set_path(&mut config, slot, Some("chosen.bin"));
        let choice = console(&config, "game", &CdToc::default());
        assert_eq!(choice.bios, Some(Path::new("chosen.bin")));
        assert_eq!(
            synthetic(&folders, &config).board.source,
            BoardSource::Explicit
        );
    }

    #[test]
    fn the_console_has_the_titles_of_its_discs() {
        let folders = Folders::legacy("root".into());
        let staged = synthetic(&folders, &Config::default());
        assert_eq!(staged.dc_titles().unwrap(), ["Disc 1"]);
        assert!(!staged.save_enabled);
    }

    #[test]
    fn host_code_is_off_and_has_no_row_in_the_settings() {
        let mut config = Config::default();
        assert!(!host_code(&config, "game"));
        for (value, on) in [("on", true), ("off", false), ("", false)] {
            config.options.insert(HOST_CODE_KEY.into(), value.into());
            assert_eq!(host_code(&config, "game"), on);
        }
        let (_, rows) = options();
        assert!(rows.iter().all(|row| row.key != HOST_CODE_KEY));
    }

    #[test]
    fn renderer_and_resolution_options_default_to_exact_native_software() {
        let (_, rows) = options();
        let renderer = rows
            .iter()
            .find(|row| row.key == RENDERER_KEY)
            .expect("dc.renderer option");
        assert_eq!(renderer.category.as_deref(), Some(VIDEO));
        assert_eq!(renderer.default, "software");
        assert!(renderer.takes_effect_on_load);
        assert_eq!(
            renderer.enhancement,
            Some(EnhancementClass::InformedPresentation)
        );
        assert!(!renderer.allowed_in_integrity_mode());
        // Current Exact-only availability advertises only executable values.
        let renderer_keys: Vec<&str> = renderer.values.iter().map(|v| v.key.as_str()).collect();
        assert_eq!(renderer_keys, ["software"]);

        let resolution = rows
            .iter()
            .find(|row| row.key == INTERNAL_RESOLUTION_KEY)
            .expect("dc.internal_resolution option");
        assert_eq!(resolution.category.as_deref(), Some(VIDEO));
        assert_eq!(resolution.default, "1x");
        assert!(resolution.takes_effect_on_load);
        assert_eq!(
            resolution.enhancement,
            Some(EnhancementClass::InformedPresentation)
        );
        assert!(!resolution.allowed_in_integrity_mode());
        let scale_keys: Vec<&str> = resolution.values.iter().map(|v| v.key.as_str()).collect();
        assert_eq!(scale_keys, ["1x"]);

        // Play without GPU also stays honestly limited to software / 1x.
        let [play_no_gpu_renderer, play_no_gpu_res] = render_options_for_availability(true, false);
        assert_eq!(
            play_no_gpu_renderer
                .values
                .iter()
                .map(|v| v.key.as_str())
                .collect::<Vec<_>>(),
            ["software"]
        );
        assert_eq!(
            play_no_gpu_res
                .values
                .iter()
                .map(|v| v.key.as_str())
                .collect::<Vec<_>>(),
            ["1x"]
        );

        // Play + GPU exposes both renderers and the scales that the GPU draws.
        let [unlocked_renderer, unlocked_res] = render_options_for_availability(true, true);
        assert_eq!(
            unlocked_renderer
                .values
                .iter()
                .map(|v| v.key.as_str())
                .collect::<Vec<_>>(),
            ["software", "gpu"]
        );
        assert_eq!(
            unlocked_res
                .values
                .iter()
                .map(|v| v.key.as_str())
                .collect::<Vec<_>>(),
            ["1x", "2x", "3x", "4x"]
        );

        let config = Config::default();
        assert_eq!(
            requested_renderer(&config, "game"),
            RendererChoice::Software
        );
        assert_eq!(
            requested_internal_resolution(&config, "game"),
            ResolutionScale::NATIVE
        );
        let resolved = render_config(&config, "game");
        assert_eq!(resolved.effective_renderer, RendererChoice::Software);
        assert_eq!(resolved.effective_scale(), ResolutionScale::NATIVE);
        assert_eq!(resolved.fallback, None);
    }

    #[test]
    fn renderer_and_resolution_parse_round_trip_and_respect_game_overrides() {
        let mut config = Config::default();
        config.options.insert(RENDERER_KEY.into(), "gpu".into());
        config
            .options
            .insert(INTERNAL_RESOLUTION_KEY.into(), "4x".into());
        assert_eq!(requested_renderer(&config, "other"), RendererChoice::Gpu);
        assert_eq!(
            requested_internal_resolution(&config, "other"),
            ResolutionScale::new(4).unwrap()
        );

        let set_game = |config: &mut Config, key: &str, value: &str| {
            config
                .game_options
                .entry("game".into())
                .or_default()
                .insert(key.into(), value.into());
        };
        set_game(&mut config, RENDERER_KEY, "software");
        set_game(&mut config, INTERNAL_RESOLUTION_KEY, "8x");
        assert_eq!(
            requested_renderer(&config, "game"),
            RendererChoice::Software
        );
        assert_eq!(
            requested_internal_resolution(&config, "game"),
            ResolutionScale::new(8).unwrap()
        );

        // Invalid values fall back safely to software / 1x native.
        set_game(&mut config, RENDERER_KEY, "invalid");
        set_game(&mut config, INTERNAL_RESOLUTION_KEY, "16x");
        assert_eq!(
            requested_renderer(&config, "game"),
            RendererChoice::Software
        );
        assert_eq!(
            requested_internal_resolution(&config, "game"),
            ResolutionScale::NATIVE
        );

        // Every published choice round-trips cleanly.
        for (key, _) in RENDERERS {
            set_game(&mut config, RENDERER_KEY, key);
            assert_eq!(requested_renderer(&config, "game").key(), key);
        }
        for (key, _) in INTERNAL_RESOLUTIONS {
            set_game(&mut config, INTERNAL_RESOLUTION_KEY, key);
            assert_eq!(
                requested_internal_resolution(&config, "game").to_string(),
                key
            );
        }
    }

    #[test]
    fn exact_profile_forces_native_software_and_reports_fallback_while_play_scales() {
        use top_gfx::draw3d::{BackendKind, MetalDeviceCapabilities, StaticMetalProbe};
        use top_gfx::pvr2::{Pvr2RenderOptions, TranslateError};

        let mut config = Config::default();
        config.options.insert(RENDERER_KEY.into(), "gpu".into());
        config
            .options
            .insert(INTERNAL_RESOLUTION_KEY.into(), "4x".into());

        let scale_4x = ResolutionScale::new(4).unwrap();
        assert_eq!(
            Pvr2RenderOptions::new(ExecutionProfile::Exact, scale_4x),
            Err(TranslateError::ScaleForbiddenInExact(scale_4x))
        );
        assert_eq!(
            Pvr2RenderOptions::new(ExecutionProfile::Fast, scale_4x),
            Err(TranslateError::ScaleRequiresPlayProfile {
                scale: scale_4x,
                profile: ExecutionProfile::Fast,
            })
        );

        let metal_probe = StaticMetalProbe(MetalDeviceCapabilities::APPLE_SILICON_REFERENCE);

        // Exact rejects >1x and GPU, enforcing 1x software with clear fallback status.
        let exact =
            render_config_with_probe(&config, "game", ExecutionProfile::Exact, &metal_probe);
        assert_eq!(exact.effective_renderer, RendererChoice::Software);
        assert_eq!(exact.effective_backend, BackendKind::SoftwareReference);
        assert_eq!(exact.effective_scale(), ResolutionScale::NATIVE);
        assert_eq!(exact.render_options, Pvr2RenderOptions::exact());
        assert_eq!(
            exact.fallback,
            Some(RenderFallback::ExactProfileForcesSoftwareNative)
        );
        let exact_translate = exact.to_translate_config(640, 480).unwrap();
        assert!(exact_translate.exact_profile);
        assert_eq!(exact_translate.scale, ResolutionScale::NATIVE);

        // Staged board status in Exact reflects software 1x and includes the fallback note.
        let folders = Folders::legacy("root".into());
        let staged = synthetic(&folders, &config);
        assert!(
            staged.board.short.contains("Software 1x"),
            "{}",
            staged.board.short
        );
        assert!(
            staged.board.full.contains(&fallback_text(
                &top_i18n::LocaleSnapshot::source(),
                RenderFallback::ExactProfileForcesSoftwareNative,
            )),
            "{}",
            staged.board.full
        );

        // Play permits the full 1x..=8x scale ladder and builds matching TranslateConfig.
        for (key, _) in INTERNAL_RESOLUTIONS {
            config
                .options
                .insert(INTERNAL_RESOLUTION_KEY.into(), key.into());
            let play =
                render_config_with_probe(&config, "game", ExecutionProfile::Play, &metal_probe);
            let expected_scale = requested_internal_resolution(&config, "game");
            assert_eq!(play.effective_renderer, RendererChoice::Gpu);
            assert_eq!(play.effective_backend, BackendKind::Metal);
            assert_eq!(play.effective_scale(), expected_scale);
            assert_eq!(play.fallback, None);
            let cfg = play.to_translate_config(640, 480).unwrap();
            assert_eq!(cfg.scale, expected_scale);
            assert!(!cfg.exact_profile);
        }
    }

    #[test]
    fn fast_and_unavailable_gpu_fall_back_to_native_1x_software() {
        use top_gfx::draw3d::{
            BackendKind, MetalDeviceCapabilities, MetalFallbackReason, StaticMetalProbe,
        };

        let mut config = Config::default();
        config.options.insert(RENDERER_KEY.into(), "gpu".into());
        config
            .options
            .insert(INTERNAL_RESOLUTION_KEY.into(), "8x".into());
        let metal_probe = StaticMetalProbe(MetalDeviceCapabilities::APPLE_SILICON_REFERENCE);

        // Play with NullMetalProbe honestly falls back to native 1x SoftwareReference.
        let no_metal =
            render_config_with_probe(&config, "game", ExecutionProfile::Play, &NullMetalProbe);
        assert_eq!(no_metal.requested_renderer, RendererChoice::Gpu);
        assert_eq!(no_metal.requested_scale, ResolutionScale::new(8).unwrap());
        assert_eq!(no_metal.effective_renderer, RendererChoice::Software);
        assert_eq!(no_metal.effective_backend, BackendKind::SoftwareReference);
        assert_eq!(no_metal.effective_scale(), ResolutionScale::NATIVE);
        assert_eq!(
            no_metal.fallback,
            Some(RenderFallback::GpuBackendFallback(
                MetalFallbackReason::NoMetalDevice
            ))
        );

        // Fast rejects both GPU and >1x scaling, falling back to native 1x software.
        let fast = render_config_with_probe(&config, "game", ExecutionProfile::Fast, &metal_probe);
        assert_eq!(fast.effective_renderer, RendererChoice::Software);
        assert_eq!(fast.effective_backend, BackendKind::SoftwareReference);
        assert_eq!(fast.effective_scale(), ResolutionScale::NATIVE);
        assert_eq!(fast.fallback, Some(RenderFallback::PlayProfileRequired));
    }

    #[test]
    fn the_board_status_names_what_draws() {
        let folders = Folders::legacy("root".into());
        let mut board = synthetic(&folders, &Config::default()).board;
        // The test host has no GPU, so say what a host with one says.
        board.short = board.short.replace("Software 1x", "GPU 4x");
        board.full = board.full.replace("Software 1x", "GPU 4x");
        for tag in ["en-US", "de", "es", "ja", "pt-BR"] {
            let locale = top_i18n::LocaleSnapshot::for_tag(tag);
            for id in ["dc-renderer-device", "dc-renderer-stopped"] {
                assert!(locale.has_message(id), "{tag} missing {id}");
            }
        }
        let locale = top_i18n::LocaleSnapshot::source();
        let device = DrawnBy::Device("Test GPU".into());
        assert_eq!(show_renderer(&locale, &mut board, &device), None);
        assert!(board.short.ends_with("GPU 4x"), "{}", board.short);
        assert!(board.full.contains("Test GPU"), "{}", board.full);

        let lost = DrawnBy::Software("device removed".into());
        let notice = show_renderer(&locale, &mut board, &lost).unwrap();
        assert!(notice.contains("device removed"), "{notice}");
        assert!(board.short.ends_with("Software 1x"), "{}", board.short);
        assert!(!board.full.contains("GPU 4x"), "{}", board.full);
        assert!(board.full.ends_with(&notice), "{}", board.full);
    }

    #[test]
    fn fallback_messages_exist_in_all_shipped_locales() {
        use top_gfx::draw3d::MetalFallbackReason;

        let cases = [
            RenderFallback::ExactProfileForcesSoftwareNative,
            RenderFallback::PlayProfileRequired,
            RenderFallback::SoftwareRendererNativeOnly,
            RenderFallback::GpuScaleLimited,
            RenderFallback::GpuBackendFallback(MetalFallbackReason::NoMetalDevice),
            RenderFallback::GpuBackendFallback(MetalFallbackReason::MissingFloat32DepthStencil),
            RenderFallback::GpuBackendFallback(MetalFallbackReason::InvalidTarget),
        ];
        for tag in ["en-US", "de", "es", "ja", "pt-BR"] {
            let locale = top_i18n::LocaleSnapshot::for_tag(tag);
            for fallback in cases {
                let id = fallback.message_id();
                assert!(locale.has_message(id), "{tag} missing {id}");
                let text = fallback_text(&locale, fallback);
                assert!(!text.is_empty(), "{tag} empty {id}");
            }
        }
    }
}
