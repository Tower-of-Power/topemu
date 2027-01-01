// SPDX-License-Identifier: MPL-2.0
use std::{fmt::Write as _, io, path::PathBuf, time::Duration};
use top_activity::{Area, Level, activity, small_step};
use top_content::{Family, FamilyProvenance, HEAD};
use top_host_api::OptionSet;
use top_runtime::{
    AudioBufferTarget, Clock, Command,
    content::{CARTRIDGE_SYSTEM, CARTRIDGE_SYSTEM_PREFIX, CARTRIDGE_SYSTEMS},
    input,
};
use top_session::{AUTO_BOARD, BOARD_CHOICES, Format, describe_board};
use top_ui::{
    game_list::System,
    settings::{
        ApplySetting, CartridgeCoprocessor, CartridgePage, CartridgeSystemPage, HdrEdit,
        SettingsChange, SettingsEdit, SettingsWindow,
    },
    shell::ShellCommand,
};

use super::{Desktop, Running, playback, recent_saves::ContinuePlaying};
use crate::{launch, load_error, settings, shading};

/// The board of a Mega Drive or Master System cartridge and the menu that
/// overrides it. Any other family is left without a board.
fn cartridge_board(
    page: &mut CartridgePage,
    family: Family,
    config: &top_runtime::config::Config,
    key: &str,
    bytes: &[u8],
) {
    if matches!(family, Family::MegaDrive | Family::S32x) {
        let settings = crate::cartridge_settings(config, key, family, bytes);
        page.choices = BOARD_CHOICES
            .iter()
            .map(|choice| (choice.key.to_owned(), choice.label.to_owned()))
            .collect();
        settings
            .cartridge_board()
            .key
            .clone_into(&mut page.selected);
        if family == Family::S32x {
            page.choices
                .push((top_runtime::pro::KEY.into(), top_runtime::pro::LABEL.into()));
            if launch::pro_selected(config, key) {
                page.selected = top_runtime::pro::KEY.into();
                page.in_use = top_runtime::pro::LABEL.into();
                return;
            }
        }
        (page.in_use, page.problem) = match settings.board_in_use(bytes, Format::Auto) {
            Ok(board) => {
                page.coprocessor = (board.mapper == top_session::CartMapper::Svp)
                    .then_some(CartridgeCoprocessor::Svp);
                (
                    format!(
                        "{} — {}.",
                        launch::board_source(board.provenance).label(),
                        describe_board(&board).trim_end_matches('.')
                    ),
                    false,
                )
            }
            Err(error) => (load_error::board_problem(error), true),
        };
    } else if matches!(
        family,
        Family::MasterSystem | Family::GameGear | Family::Sg1000 | Family::Sc3000
    ) {
        use top_session::SmsBoardChoice;
        let settings = match launch::sms_settings(family, config, key, bytes) {
            Ok(settings) => settings,
            Err(error) => {
                page.in_use = error.to_string();
                page.problem = true;
                return;
            }
        };
        let system = settings.board().cartridge_system();
        let choice = launch::sms_board_choice(config, key).for_system(system);
        let selection = settings.cartridge_board(bytes.len() as u64);
        page.sms_family = true;
        page.supports_enhanced_psg = !settings.board().is_discrete_ti();
        page.choices = SmsBoardChoice::OPTIONS
            .iter()
            .filter(|&&(_, _, choice)| choice.for_system(system) == choice)
            .map(|&(key, label, _)| (key.into(), label.into()))
            .collect();
        page.selected = choice.key().into();
        let source = if selection.inferred() {
            "Inferred from the cartridge size."
        } else {
            "You chose this board."
        };
        page.in_use = settings
            .discrete_cartridge_notice({
                use sha2::{Digest, Sha256};
                top_session::SmsPayloadIdentity {
                    sha256: Sha256::digest(bytes).into(),
                    bytes: bytes.len() as u64,
                }
            })
            .unwrap_or_else(|| format!("{}. {source}", selection.board.label()));
    }
}

/// The Cartridge page of an Atari 2600 game: the scheme in use and the menu
/// that overrides it. A scheme that does not fit the image is refused here,
/// with the reason, before the game is started.
fn a2600_scheme(
    page: &mut CartridgePage,
    config: &top_runtime::config::Config,
    key: &str,
    bytes: &[u8],
    source: &top_content::Source,
) {
    let chosen = launch::a2600::chosen_scheme(config, key);
    page.a2600_scheme = true;
    page.choices = std::iter::once((AUTO_BOARD.to_owned(), "Auto".to_owned()))
        .chain(launch::a2600::scheme_choices())
        .collect();
    page.selected = chosen.map_or_else(|| AUTO_BOARD.to_owned(), |scheme| scheme.id().to_owned());
    let extension = source
        .game_path()
        .extension()
        .map(|extension| extension.to_string_lossy().to_ascii_lowercase());
    match launch::a2600::resolve(config, key, bytes, extension.as_deref()) {
        Ok(resolved) => {
            page.in_use = launch::a2600::board_status(&resolved, chosen.is_some()).full;
        }
        Err(error) => {
            page.in_use = launch::a2600::resolve_problem(error).summary;
            page.problem = true;
        }
    }
}

/// The Atari 5200 cartridge type: Auto, or the one the player forces.
fn a5200_scheme(
    page: &mut CartridgePage,
    config: &top_runtime::config::Config,
    key: &str,
    bytes: &[u8],
) {
    page.a5200_cartridge = true;
    page.choices = std::iter::once((AUTO_BOARD.to_owned(), "Auto".to_owned()))
        .chain(launch::a5200::scheme_choices())
        .collect();
    page.selected = launch::a5200::chosen_scheme(config, key)
        .map_or_else(|| AUTO_BOARD.to_owned(), launch::a5200::scheme_id);
    (page.in_use, page.problem) = launch::a5200::cartridge_status(config, key, bytes);
}

/// The Atari XEGS cartridge type: Auto, or one of the types of the file's
/// size.
fn a8_type(
    page: &mut CartridgePage,
    config: &top_runtime::config::Config,
    key: &str,
    bytes: &[u8],
) {
    page.a5200_cartridge = true;
    page.choices = std::iter::once((AUTO_BOARD.to_owned(), "Auto".to_owned()))
        .chain(launch::a8::type_choices(bytes))
        .collect();
    page.selected = launch::a8::chosen_type(config, key)
        .map_or_else(|| AUTO_BOARD.to_owned(), |id| id.to_string());
    (page.in_use, page.problem) = launch::a8::cartridge_status(config, key, bytes);
}

/// The interface language a config value asks for, resolved against the
/// system locale when it is Auto (ADR-0023).
pub(super) fn interface_locale(language: &str) -> top_i18n::LocaleSnapshot {
    top_i18n::LocaleSnapshot::resolve(top_i18n::LanguageSetting::from_config(language))
}

impl<I: input::InputProvider + Clone + 'static> Desktop<I> {
    /// Only a native Neo Geo session uses the 304-pixel crop (ADR-0005).
    pub(super) fn neogeo_crop_304(&self) -> bool {
        self.game
            .as_ref()
            .filter(|game| game.hosted.is_none() && game.family == Family::NeoGeo)
            .is_some_and(|game| {
                launch::neogeo::crop_304_enabled(&self.config.settings, Some(&game.key))
            })
    }

    /// Save the interface language and draw the next pass in it. No
    /// restart: the bridge binds the new snapshot for every later pass.
    pub(super) fn set_language(&mut self, language: top_i18n::LanguageSetting) {
        self.diagnostic_as(
            Level::Info,
            Area::Settings,
            format_args!(
                "Interface language set to {}",
                match language {
                    top_i18n::LanguageSetting::Auto => "Auto",
                    top_i18n::LanguageSetting::Locale(locale) => locale.tag(),
                }
            ),
        );
        language
            .config_value()
            .clone_into(&mut self.config.settings.language);
        self.save_config();
        let locale = interface_locale(&self.config.settings.language);
        crate::console::set_language(&self.config.settings.language);
        self.options.localize_tdo(&locale);
        let () = top_i18n::with_locale(&locale, || {
            self.bios.refresh_channelf(&self.config.settings);
            self.bios.refresh_pcfx(&self.config.settings);
        });
        self.bridge.set_locale(locale);
        self.cartridge_page = None;
        self.invalidate_library_boards();
        self.refresh_font_fallbacks();
        // The rows of the build are named by catalogue messages.
        if !self.library.built_in().is_empty() {
            let second = self
                .compare
                .as_mut()
                .map(super::compare::Compare::running_mut);
            for game in self.game.iter_mut().chain(second) {
                if let Some(entry) = self.library.declared(&game.locator) {
                    game.title = self.bridge.locale().t(entry.name);
                }
            }
            if let Some(key) = self.settings_window.target()
                && let Some((_, entry)) = self
                    .library
                    .built_in()
                    .iter()
                    .find(|(_, entry)| entry.key == key)
            {
                self.settings_window
                    .set_game_title(self.bridge.locale().t(entry.name));
            }
            self.publish_library();
        }
    }

    /// Where the font packs are.
    pub(super) fn font_packs(&self) -> std::path::PathBuf {
        self.folders
            .path(top_ui::settings::DataFolder::Root, &self.config.settings)
            .join("fonts")
            .join("packs")
    }

    /// The fallback faces of the first frame: those of the system. A pack is
    /// in the player's data folder, so it is read after that frame.
    pub(super) fn set_system_fonts(&mut self) {
        let tag = self.bridge.locale().locale().tag();
        let (faces, wants_pack) = super::fonts::system_fallbacks(tag);
        self.bridge.set_font_fallbacks(faces);
        self.reads.wants_font_pack = wants_pack;
    }

    /// Install the CJK fallback faces for the interface locale: the system
    /// faces with the locale's script first, and a verified font pack from
    /// `<data root>/fonts/packs/` when the host lacks that script. Offline:
    /// nothing is downloaded, and a missing or rejected pack leaves the
    /// bundled Japanese face and the system faces in place.
    pub(super) fn refresh_font_fallbacks(&self) {
        let tag = self.bridge.locale().locale().tag();
        let packs = super::fonts::PackCache::new(self.font_packs(), &super::fonts::Offline);
        let (faces, problem) = super::fonts::cjk_fallbacks(tag, &packs);
        self.bridge.set_font_fallbacks(faces);
        if let Some(problem) = problem {
            self.diagnostic(format_args!("CJK font pack: {problem}"));
        }
    }

    pub(super) fn set_master_volume(&mut self, volume: top_runtime::MasterVolume) {
        self.config.settings.master_volume = volume;
        if let Some(game) = &self.game {
            game.core.runtime.set_master_volume(volume);
        }
        if self.compare.is_some() {
            self.apply_compare_focus();
        }
        self.audio.set_master_volume(volume);
        self.defer_config_save();
        self.notify(
            format!(
                "Volume {}%{}",
                volume.percent(),
                if volume.muted { " (muted)" } else { "" }
            ),
            2.0,
        );
    }

    fn set_audio_buffer_target(&mut self, target: AudioBufferTarget) {
        self.config.settings.audio_buffer_target = target;
        self.audio_config.buffer_target = target;
        let mut errors = Vec::new();
        for game in self.game.iter_mut().chain(
            self.compare
                .iter_mut()
                .map(super::compare::Compare::running_mut),
        ) {
            if let Err(failed) = game.core.send(Command::SetAudioBufferTarget(target)) {
                errors.push(failed);
            }
        }
        for error in errors {
            self.report(error);
        }
        self.defer_config_save();
    }

    pub(super) fn defer_config_save(&mut self) {
        self.config_save_after = Some(self.clock.now() + Duration::from_millis(500));
    }

    pub(super) fn poll_config_save(&mut self, now: Duration) -> bool {
        match self.config.poll_save() {
            Ok(false) => return false,
            Err(error) => {
                self.report(error);
                return true;
            }
            Ok(true) => {}
        }
        if self
            .config_save_after
            .is_some_and(|deadline| now >= deadline)
        {
            self.config_save_after = None;
            activity!(Debug, Settings, "Save the settings in the background");
            if let Err(error) = self.config.save_async() {
                self.report(error);
                return true;
            }
        }
        false
    }

    pub(super) fn save_config(&mut self) {
        let _step = small_step!(Settings, "Save the settings");
        if let Err(error) = self.config.save() {
            self.report(error);
        }
    }
    /// Apply what the settings window asked for on its last pass. Returns
    /// whether to show the folder picker.
    pub(super) fn settings_edits(&mut self, edits: Vec<SettingsEdit>) -> bool {
        let drawn = self.config.settings.content_paths.clone();
        let mut browse = false;
        for edit in edits {
            browse |= self.settings_edit(edit, &drawn);
        }
        browse
    }
    #[allow(clippy::too_many_lines)] // Keep settings edit routing and dismissal rules together.
    pub(super) fn settings_edit(&mut self, edit: SettingsEdit, drawn: &[PathBuf]) -> bool {
        match edit {
            SettingsEdit::Execution(edit) => {
                if let Err(error) = self.edit_profile(edit) {
                    self.report(error);
                }
            }
            SettingsEdit::BrowseLocation(location) => self.pick_location = Some(location),
            SettingsEdit::ResetLocation(location) => self.change_location(location, None),
            SettingsEdit::Folder(edit) => return self.folder_edit(edit, drawn),
            SettingsEdit::Bios(edit) => {
                self.diagnostic_as(
                    Level::Info,
                    Area::Settings,
                    format_args!("BIOS preference changed"),
                );
                let result = top_i18n::with_locale(self.bridge.locale(), || {
                    self.bios.edit(edit, &mut self.config)
                });
                if let Err(error) = result {
                    self.report(error);
                }
            }
            SettingsEdit::Achievements(edit) => {
                let outcome = self.achievements.apply_settings_edit(
                    edit,
                    &mut self.config,
                    self.game.is_some(),
                );
                for line in self.achievements.drain_logs() {
                    self.diagnostic(format_args!("{line}"));
                }
                match outcome {
                    super::achievements::EditOutcome::None => {}
                    super::achievements::EditOutcome::SaveConfig => self.save_config(),
                    super::achievements::EditOutcome::LeaveHardcore => {
                        self.save_config();
                        let send_err = if let Some(game) = &mut self.game {
                            let err = game.core.send(Command::SetIntegrityMode(false)).err();
                            game.refresh = true;
                            err
                        } else {
                            None
                        };
                        if let Some(error) = send_err {
                            self.report(error);
                        }
                    }
                    super::achievements::EditOutcome::RequestHardcore => {
                        self.save_config();
                    }
                }
            }
            SettingsEdit::Libretro(edit) => self.libretro_edit(edit),
            SettingsEdit::Binding(edit) => {
                self.diagnostic_as(
                    Level::Info,
                    Area::Settings,
                    format_args!("Controller bindings changed"),
                );
                self.binding_edit(edit);
            }
            SettingsEdit::Hotkey { index, shortcut } => self.hotkey_edit(index, shortcut),
            SettingsEdit::SolarLight(light) => {
                if let Some(host) = self
                    .game
                    .as_mut()
                    .and_then(|game| game.gba_sensors.as_mut())
                {
                    host.solar = light;
                }
            }
            SettingsEdit::MasterVolume(percent) => {
                self.set_master_volume(top_runtime::MasterVolume::new(
                    percent,
                    self.config.settings.master_volume.muted,
                ));
            }
            SettingsEdit::AudioDriver(driver) => self.set_audio_driver(driver),
            SettingsEdit::AudioDevice(device) => self.set_audio_device(device),
            SettingsEdit::AudioLatency(milliseconds) => self.set_audio_latency(milliseconds),
            SettingsEdit::Vsync(enabled) => self.set_vsync(enabled),
            SettingsEdit::Hdr(edit) => {
                let config = &mut self.config.settings;
                match edit {
                    HdrEdit::Mode(mode) => config.auto_hdr = mode,
                    HdrEdit::PaperWhite(nits) => config.hdr_paper_white_nits = nits,
                    HdrEdit::Peak(nits) => config.hdr_peak_nits = nits,
                }
                self.save_config();
            }
            SettingsEdit::GameHdr {
                game,
                edit,
                inherit,
            } => {
                use top_runtime::config::{AUTO_HDR, HDR_PAPER_WHITE, HDR_PEAK, hdr_mode_key};
                let level =
                    |nits: Option<u16>| nits.map_or_else(|| "auto".into(), |n| n.to_string());
                let (key, value) = match edit {
                    HdrEdit::Mode(mode) => (AUTO_HDR, hdr_mode_key(mode).to_owned()),
                    HdrEdit::PaperWhite(nits) => (HDR_PAPER_WHITE, level(nits)),
                    HdrEdit::Peak(nits) => (HDR_PEAK, level(nits)),
                };
                let games = &mut self.config.settings.game_options;
                if inherit {
                    if let Some(options) = games.get_mut(&game) {
                        options.remove(key);
                        if options.is_empty() {
                            games.remove(&game);
                        }
                    }
                } else {
                    games.entry(game).or_default().insert(key.into(), value);
                }
                self.save_config();
            }
            SettingsEdit::BrowseShaderFile => self.pick_shader = true,
            SettingsEdit::ClearShaderFile => self.set_shader_file(None),
            SettingsEdit::SaveDiagnosticLogs(enabled) => self.set_diagnostic_logs(enabled),
            SettingsEdit::ConsoleWindow(enabled) => self.set_console_window(enabled),
            SettingsEdit::AudioMuted(muted) => {
                self.set_master_volume(top_runtime::MasterVolume::new(
                    self.config.settings.master_volume.percent(),
                    muted,
                ));
            }
            SettingsEdit::AudioBufferTarget(ms) => {
                if let Some(target) = AudioBufferTarget::from_ms(ms) {
                    self.set_audio_buffer_target(target);
                }
            }
            SettingsEdit::ChangeXbandGame => self.change_xband_game(),
            SettingsEdit::Language(language) => self.set_language(language),
            SettingsEdit::RewindEnabled(enabled) => {
                self.playback_edit(playback::REWIND_ENABLED, enabled.to_string());
            }
            SettingsEdit::RewindSeconds(seconds) => {
                self.playback_edit(playback::REWIND_SECONDS, seconds.to_string());
            }
            SettingsEdit::RewindMemory(mib) => {
                self.playback_edit(playback::REWIND_MEMORY, mib.to_string());
            }
            SettingsEdit::FastForwardSpeed(cap) => {
                self.playback_edit(
                    playback::FAST_FORWARD_SPEED,
                    cap.map_or_else(|| "unlimited".into(), |cap| cap.to_string()),
                );
            }
            SettingsEdit::CartridgeSystem { game, choice } => {
                if let Err(error) = self.set_cartridge_system(&game, choice) {
                    self.report(error);
                }
            }
            SettingsEdit::MdPlus { game, action } => match action.as_str() {
                "choose" => self.browse_mdplus(&game),
                "off" | "ask" => {
                    if let Err(e) =
                        self.save_mdplus_choice(&game, (action == "off").then_some("off"))
                    {
                        self.report(e);
                    }
                }
                "1.03" | "1.04" => {
                    if let Err(error) =
                        self.save_mdplus_option(&game, super::mdplus::FIRMWARE, Some(&action))
                    {
                        self.report(error);
                    }
                }
                _ => {}
            },
            SettingsEdit::Pro { game, edit } => self.edit_pro(game, edit),
            SettingsEdit::PcbSelection {
                game,
                slot,
                protect,
            } => {
                if let Err(error) = self.set_pcb_selection(&game, slot, protect) {
                    self.report(error);
                }
            }
            SettingsEdit::PcbSlotFile { slot, clear } => {
                if let Some(slot) = top_session::PcbSlot::new(slot) {
                    let saves = self
                        .folders
                        .path(top_ui::settings::DataFolder::Saves, &self.config.settings);
                    if let Err(error) = top_runtime::x32cd::erase_pcb_slot(
                        &saves,
                        top_session::PcbCapacity::Mib16,
                        slot,
                        clear,
                    ) {
                        self.report(error);
                    }
                    self.cartridge_page = None;
                }
            }
            SettingsEdit::Audience(audience) => self.set_audience(audience),
            SettingsEdit::PreloadGameInRam(enabled) => {
                self.config.settings.preload_game_in_ram = enabled;
                self.save_config();
            }
            SettingsEdit::StartInLivingRoom(enabled) => {
                self.config.settings.start_in_living_room = enabled;
                self.save_config();
            }
            SettingsEdit::LivingRoomSounds(enabled) => {
                self.config.settings.living_room_sounds = enabled;
                self.save_config();
            }
            SettingsEdit::CartridgeBoard { game, choice } => {
                if choice == AUTO_BOARD {
                    self.config.settings.game_boards.remove(&game);
                } else {
                    self.config.settings.game_boards.insert(game, choice);
                }
                self.invalidate_library_details();
                self.save_config();
            }
            SettingsEdit::OpenTdoNvram => self.open_tdo_nvram(),
            SettingsEdit::OpenJagSaves => self.open_jag_saves(),
            SettingsEdit::PrepareNgcdUniverseCard => self.prepare_ngcd_universe_card(),
        }
        false
    }

    fn prepare_ngcd_universe_card(&mut self) {
        if self.ngcd_card_prep.is_some() {
            self.report("Neo Geo CD memory card preparation is already in progress.");
            return;
        }
        if self.game.as_ref().is_some_and(|game| game.ngcd) {
            self.report(
                "Close the running Neo Geo CD game before preparing the shared memory card.",
            );
            return;
        }
        let key = self.settings_window.game().unwrap_or_default();
        let default_bios = self.folders.default_bios();
        let bios_dir =
            crate::bios::path(&self.config.settings, crate::bios::FOLDER).unwrap_or(&default_bios);
        let save_dir = self
            .folders
            .path(top_ui::settings::DataFolder::Saves, &self.config.settings);
        let job = match launch::ngcd::stage_universe_card_prep(
            &self.config.settings,
            key,
            bios_dir,
            save_dir,
        ) {
            Ok(job) => job,
            Err(problem) => {
                self.bios.invalidate_ngcd_status();
                self.report(problem.summary);
                return;
            }
        };
        let (send, receive) = std::sync::mpsc::channel();
        let wake = self.frame_wake.clone();
        match std::thread::Builder::new()
            .name("top-ngcd-card-prep".into())
            .spawn(move || {
                let result = launch::ngcd::run_universe_card_prep(job);
                let _ = send.send(result);
                if let Some(wake) = wake {
                    wake();
                }
            }) {
            Ok(_) => {
                self.ngcd_card_prep = Some(receive);
                self.notify(
                    "Preparing Neo Geo CD memory card for Universe BIOS on CDZ…".into(),
                    6.,
                );
            }
            Err(error) => {
                self.report(format!(
                    "Could not start Neo Geo CD card preparation: {error}"
                ));
            }
        }
    }
    fn set_pcb_selection(&mut self, game: &str, slot: Option<u8>, protect: bool) -> io::Result<()> {
        let Some(source) = self
            .known
            .get(game)
            .filter(|_| launch::x32cd_game_key(game))
        else {
            return Ok(());
        };
        let paths = top_runtime::mdcd::disc_set_paths(&source.path)?;
        let previous = self.config.settings.game_options.clone();
        let slot = slot.and_then(top_session::PcbSlot::new);
        for path in paths {
            crate::disc_target::Member::new(&path, None).set_pcb(
                &mut self.config.settings,
                slot,
                protect,
            );
        }
        if let Err(error) = self.config.save() {
            self.config.settings.game_options = previous;
            return Err(error);
        }
        self.cartridge_page = None;
        Ok(())
    }

    pub(super) fn set_cartridge_system(&mut self, game: &str, choice: String) -> io::Result<()> {
        let Some(source) = self.known.get(game).cloned() else {
            return Ok(());
        };
        let (bytes, _) = launch::read(&source)?;
        if crate::game_key(&bytes) != game {
            return Err(io::Error::other(
                "The cartridge file changed. Open it again.",
            ));
        }
        let previous = self.config.settings.game_options.get(game).cloned();
        let options = self
            .config
            .settings
            .game_options
            .entry(game.into())
            .or_default();
        if choice == "auto" {
            options.remove(CARTRIDGE_SYSTEM);
            options.remove(CARTRIDGE_SYSTEM_PREFIX);
        } else {
            options.insert(CARTRIDGE_SYSTEM.into(), choice);
            options.insert(
                CARTRIDGE_SYSTEM_PREFIX.into(),
                crate::game_key(&bytes[..bytes.len().min(HEAD)]),
            );
        }
        if options.is_empty() {
            self.config.settings.game_options.remove(game);
        }
        if let Err(error) = self.config.save() {
            if let Some(previous) = previous {
                self.config
                    .settings
                    .game_options
                    .insert(game.into(), previous);
            } else {
                self.config.settings.game_options.remove(game);
            }
            return Err(error);
        }
        self.library
            .update_cartridge(&source, &bytes, &self.config.settings);
        self.library_scan_finished();
        self.invalidate_library_details();
        self.publish_library();
        Ok(())
    }

    /// The Cartridge page for the game whose settings are open, rebuilt
    /// when the game or its choice changes.
    pub(super) fn refresh_cartridge_page(&mut self) {
        let Some(key) = self.settings_window.game().map(str::to_owned) else {
            self.cartridge_page = None;
            return;
        };
        if launch::ngcd::game_key(&key)
            || launch::tdo::game_key(&key)
            || launch::pcfx::game_key(&key)
            || launch::psx::game_key(&key)
            || top_runtime::content_key::is_a8_console(&key)
            || launch::mld::is_game_key(&key)
            || launch::jag::cd_game_key(&key)
            || self
                .game
                .as_ref()
                .is_some_and(|game| game.key == key && game.hosted.is_some())
        {
            self.cartridge_page = None;
            return;
        }
        if self.refresh_xband_cartridge_page(&key) {
            return;
        }
        self.refresh_single_cartridge_page(key);
    }

    #[allow(clippy::too_many_lines)] // Build the selected cartridge or disc page from one revision.
    fn refresh_single_cartridge_page(&mut self, key: String) {
        let config = &self.config.settings;
        let system = launch::system_choice(config, &key);
        let mdplus = super::mdplus::option(config, &key, super::mdplus::OPTION);
        let mdplus_firmware =
            super::mdplus::option(config, &key, super::mdplus::FIRMWARE).unwrap_or("1.04");
        let launch_options = cartridge_launch_options(config, &key, system);
        let revision = cartridge_revision(
            config,
            &key,
            system,
            mdplus,
            mdplus_firmware,
            &launch_options,
        );
        if self
            .cartridge_page
            .as_ref()
            .is_some_and(|(k, c, ..)| *k == key && *c == revision)
        {
            return;
        }
        let Some(path) = self.known.get(&key) else {
            self.cartridge_page = None;
            return;
        };
        let mut page = launch_page(config, &key, launch_options);
        let mut family = None;
        self.cartridge_sms_board = None;
        if let Some((set_family, set)) = top_runtime::family::source_set(path) {
            page.in_use = set.title.into();
            self.cartridge_page = Some((key, revision, page, Some(set_family)));
            return;
        }
        if path.member.is_none() && top_runtime::content_key::is_neogeo_set(&key) {
            page.neogeo_board = true;
            page.choices = launch::neogeo::board_choices();
            page.selected = config
                .game_boards
                .get(&key)
                .map_or_else(|| AUTO_BOARD.to_owned(), Clone::clone);
            let aes_only = launch::neogeo::scan_file(&path.path).is_some_and(|info| info.aes_only);
            match launch::neogeo::resolve_variant(config, &key, aes_only) {
                Ok((variant, auto)) => {
                    page.in_use = if auto {
                        format!("{} (Auto)", variant.name())
                    } else {
                        variant.name().to_owned()
                    };
                    page.problem = false;
                }
                Err(problem) => {
                    page.in_use = problem.summary;
                    page.problem = true;
                }
            }
            self.cartridge_page = Some((key, revision, page, Some(Family::NeoGeo)));
            return;
        }
        if path.member.is_none() && launch::disc_launch_path(&path.path) {
            let x32cd = launch::x32cd_game_key(&key);
            page.in_use = if x32cd { "32X CD" } else { "Mega CD" }.into();
            if x32cd {
                let pro = launch::pro_selected(config, &key);
                page.x32cd_pro = Some(pro);
                if pro {
                    page.in_use = top_runtime::pro::LABEL.into();
                    page.pro = Some(self.pro_page(&key));
                } else {
                    page.pcb = Some(self.pcb_page(&path.path));
                }
            }
            self.cartridge_page = Some((key, revision, page, Some(Family::MegaDrive)));
            return;
        }
        match launch::read(path) {
            Err(error) => {
                page.in_use = load_error::unreadable(&error).summary;
                page.problem = true;
            }
            Ok((bytes, source)) => match launch::resolve(&source, &bytes, config, &key) {
                Ok(launch) => {
                    let resolution = launch.payload;
                    if matches!(
                        resolution.family,
                        Family::MasterSystem | Family::GameGear | Family::Sc3000 | Family::Sg1000
                    ) && !launch.pbc
                    {
                        self.cartridge_sms_board =
                            launch::sms_settings(resolution.family, config, &key, &bytes)
                                .ok()
                                .map(|settings| settings.board());
                    }
                    family = Some(if launch.pbc {
                        Family::MegaDrive
                    } else {
                        resolution.family
                    });
                    if resolution.family == Family::MegaDrive && !launch.pbc {
                        page.mdplus = Some(mdplus_reading(mdplus, mdplus_firmware));
                    } else if resolution.family == Family::S32x
                        && (launch::pro_selected(config, &key)
                            || launch::mode1::cartridge_model(config, &source, &key, &bytes)
                                .is_ok_and(|model| model.is_some()))
                    {
                        page.mdplus = Some(mdplus_reading(mdplus, ""));
                        page.pro = Some(self.pro_page(&key));
                    }
                    let pbc = launch.pbc.then(|| launch::PbcStart::new(config, &key));
                    if resolution.family != Family::MegaDrive || system.is_some() {
                        page.system = Some(CartridgeSystemPage {
                            choices: CARTRIDGE_SYSTEMS,
                            selected: system.unwrap_or("auto").into(),
                            status: match &pbc {
                                Some(Ok(pbc)) => pbc.status(),
                                Some(Err(error)) => error.to_string(),
                                None => launch::system_status(resolution).full,
                            },
                            problem: match &pbc {
                                Some(pbc) => pbc.is_err(),
                                None => {
                                    resolution.conflicting_hints
                                        && resolution.provenance == FamilyProvenance::Explicit
                                }
                            },
                        });
                    }
                    if resolution.family == Family::Atari2600 {
                        a2600_scheme(&mut page, config, &key, &bytes, &source);
                    } else if resolution.family == Family::Atari5200 {
                        a5200_scheme(&mut page, config, &key, &bytes);
                    } else if resolution.family == Family::Atari8Bit {
                        a8_type(&mut page, config, &key, &bytes);
                    } else if resolution.family.is_game_boy() {
                        (page.in_use, page.problem) =
                            launch::gb::cartridge_status(config, &key, &bytes, &source);
                    } else if resolution.family == Family::Atari7800 {
                        launch::a7800::cartridge_page(&mut page, config, &key, &bytes);
                    } else if resolution.family == Family::Jaguar {
                        (page.in_use, page.problem) =
                            launch::jag::cartridge_status(config, &key, &bytes, &source);
                    } else if resolution.family == Family::Coleco {
                        (page.in_use, page.problem) =
                            launch::coleco::cartridge_status(config, &key, &bytes);
                    } else if resolution.family == Family::Lynx {
                        (page.in_use, page.problem) =
                            launch::lynx::cartridge_status(config, &key, &bytes);
                    } else if let Some(line) = top_i18n::with_locale(self.bridge.locale(), || {
                        launch::family::medium_line(config, &key, resolution.family, &bytes)
                    }) {
                        (page.in_use, page.problem) = line;
                    } else if resolution.family == Family::GameBoyAdvance {
                        (page.in_use, page.problem) =
                            launch::gba::cartridge_status(config, &key, &bytes);
                    } else if resolution.family.is_pc_engine() {
                        page.in_use = launch::pce::describe_board_short(config, &key, &bytes)
                            .unwrap_or_default();
                    } else if resolution.family == Family::Snes {
                        let remembered =
                            super::xband::remembered(config, &key).map(|source| source.title());
                        launch::snes::cartridge_page(&mut page, &source, &bytes, remembered);
                    } else if matches!(resolution.family, Family::Nes | Family::Fds) {
                        launch::nes::cartridge_page(&mut page, config, &key, &bytes);
                    } else if pbc
                        .as_ref()
                        .is_none_or(|pbc| pbc.as_ref().is_ok_and(|pbc| !pbc.card()))
                    {
                        cartridge_board(&mut page, resolution.family, config, &key, &bytes);
                    }
                }
                Err(error) => {
                    page.system = Some(CartridgeSystemPage {
                        choices: CARTRIDGE_SYSTEMS,
                        selected: system.unwrap_or("auto").into(),
                        status: load_error::family_problem(error).summary,
                        problem: true,
                    });
                }
            },
        }
        self.cartridge_page = Some((key, revision, page, family));
    }

    fn pcb_page(&self, path: &std::path::Path) -> top_ui::settings::PcbPage {
        let config = &self.config.settings;
        let pcb = top_runtime::mdcd::disc_set_paths(path)
            .ok()
            .and_then(|paths| {
                paths
                    .first()
                    .and_then(|path| crate::disc_target::Member::new(path, None).pcb(config))
            });
        let saves = self
            .folders
            .path(top_ui::settings::DataFolder::Saves, config);
        let battery =
            pcb.map(|pcb| top_runtime::x32cd::pcb_slot_path(&saves, pcb.capacity, pcb.slot));
        let occupied = battery.as_ref().is_some_and(|path| path.exists());
        let mounted = battery.is_some()
            && self
                .game
                .as_ref()
                .is_some_and(|game| game.pcb_path == battery);
        top_ui::settings::PcbPage {
            slot: pcb.map(|pcb| pcb.slot.number()),
            protected: pcb.is_some_and(|pcb| pcb.write_protected),
            occupied,
            mounted,
        }
    }

    fn refresh_xband_cartridge_page(&mut self, key: &str) -> bool {
        let Some(game) = self.game.as_ref().filter(|game| game.key == key) else {
            return false;
        };
        let Some((pair, modem)) = game.xband.as_ref().zip(game.locator.file()) else {
            return false;
        };
        let page = CartridgePage {
            xband: Some((modem.title(), pair.game.title())),
            ..CartridgePage::default()
        };
        self.cartridge_page = Some((key.to_owned(), String::new(), page, Some(game.family)));
        true
    }

    /// The `CompuMate` keyboard fills both jacks. When a jack now resolves to
    /// it, the other jack is stored as it too, and when it resolves to anything
    /// else, a keyboard stored for the other jack is freed, so that the stored
    /// choices read as the machine does.
    /// Only the edited scope is paired: a global keyboard with a per-game choice
    /// for the other jack stays as stored until power-on makes it a keyboard.
    fn pair_keyboard_jacks(&mut self, game: Option<&str>, jack: usize) {
        let [this, other] = [jack, 1 - jack].map(|index| top_session::A2600_PORT_KEYS[index]);
        let value = if self.port_setting(game, this) == Some("compumate") {
            "compumate"
        } else if self.port_setting(game, other) == Some("compumate") {
            "none"
        } else {
            return;
        };
        let options = match game {
            Some(game) => self
                .config
                .settings
                .game_options
                .entry(game.to_owned())
                .or_default(),
            None => &mut self.config.settings.options,
        };
        options.insert(other.to_owned(), value.to_owned());
    }

    /// The game whose settings are open, if it is a Mega Drive family one.
    pub(super) fn shown_console(&self) -> Option<&launch::GameConsole> {
        self.consoles.get(self.settings_window.game()?)
    }

    #[allow(clippy::too_many_lines)] // Keep each settings change with its persistence and runtime effects.
    pub(super) fn apply(&mut self, mut change: SettingsChange) -> io::Result<()> {
        // Only validated host edits may set profiles. Never send these rows
        // to the live machine as a generic core option.
        if change.key.starts_with("execution_profile.")
            || matches!(
                change.key.as_str(),
                top_host_api::JAG_EXECUTION_PROFILE_KEY
                    | top_session::TDO_EXECUTION_KEY
                    | top_session::X32CD_PROFILE_KEY
            )
        {
            return Ok(());
        }
        if MACHINE_KEYS.contains(&change.key.as_str())
            && let Some(console) = change.game.as_ref().and_then(|key| self.consoles.get(key))
            && let Some(machine) = &console.machine_key
        {
            change.game = Some(machine.clone());
        }
        self.diagnostic_as(
            Level::Info,
            Area::Settings,
            format_args!(
                "Setting changed for {}: {} = {:?} ({:?})",
                if change.game.is_some() {
                    "a game"
                } else {
                    "all games"
                },
                change.key,
                change.value,
                change.apply,
            ),
        );
        // The global High Score Cartridge choice is a typed setting, which the
        // command-line hosts read too. A game's own choice is an option.
        if change.game.is_none() && change.key == top_runtime::launch::a7800::A7800_HSC_KEY {
            self.config.settings.a7800_hsc = change
                .value
                .as_deref()
                .and_then(top_runtime::launch::a7800::HscChoice::from_key)
                .unwrap_or_default();
            self.config.settings.options.remove(&change.key);
            return Ok(());
        }
        let cd_region_changed =
            change.game.is_none() && MACHINE_KEYS.contains(&change.key.as_str());
        if let Some(game) = &mut self.game
            && let Some(hosted) = &mut game.hosted
            && change.game.as_deref() == Some(game.key.as_str())
        {
            let target = if hosted.no_game {
                self.config
                    .settings
                    .libretro
                    .core_options
                    .entry(hosted.core_id.clone())
                    .or_default()
            } else {
                self.config
                    .settings
                    .game_options
                    .entry(game.key.clone())
                    .or_default()
            };
            let key = change.key.clone();
            let cleared = change.value.is_none();
            if let Some(value) = change.value {
                target.insert(change.key, value);
            } else {
                target.remove(&change.key);
            }
            if hosted.no_game {
                if self
                    .config
                    .settings
                    .libretro
                    .core_options
                    .get(&hosted.core_id)
                    .is_some_and(std::collections::BTreeMap::is_empty)
                {
                    self.config
                        .settings
                        .libretro
                        .core_options
                        .remove(&hosted.core_id);
                }
            } else if self
                .config
                .settings
                .game_options
                .get(&game.key)
                .is_some_and(std::collections::BTreeMap::is_empty)
            {
                self.config.settings.game_options.remove(&game.key);
            }
            let live_event = match change.apply {
                ApplySetting::Live(event) | ApplySetting::FinalPresentation(event) => Some(event),
                ApplySetting::Stored if hosted.no_game && cleared => hosted
                    .snapshot
                    .options
                    .iter()
                    .find(|option| option.key == key && !option.takes_effect_on_load)
                    .map(|option| top_host_api::HostEvent {
                        at: None,
                        kind: top_host_api::HostEventKind::Option {
                            key,
                            value: option.default.clone(),
                        },
                    }),
                _ => None,
            };
            if let Some(event) = live_event {
                game.core.send(Command::Input(event))?;
                if let Ok(rx) = game.core.runtime.hosted_snapshot() {
                    hosted.snapshot_rx = Some(rx);
                }
            }
            return Ok(());
        }
        let a2600_jack = top_session::A2600_PORT_KEYS
            .iter()
            .position(|&key| key == change.key);
        let scope = change.game.clone();
        let options = if let Some(key) = change.game {
            self.config.settings.game_options.entry(key).or_default()
        } else {
            &mut self.config.settings.options
        };
        // `shader`, a system's `shader.<system id>` (#1223), the dither rows
        // and these interlace rows are the desktop's own presentation choices.
        let shader = shading::is_shader_key(&change.key)
            || matches!(
                change.key.as_str(),
                shading::DITHER_MD
                    | shading::DITHER_SMS
                    | shading::DITHER_32X
                    | shading::DITHER_GG
                    | shading::INTERLACE_TDO
                    | shading::INTERLACE_SNES
                    | shading::INTERLACE_PSX
            );
        let ngcd_run_ahead = change.key == top_session::NGCD_RUN_AHEAD_KEY;
        let neogeo_crop = change.key == top_session::NEOGEO_CROP_304_KEY;
        let neogeo_dip_bit = match change.key.as_str() {
            top_session::NEOGEO_DIP_FREE_PLAY_KEY => Some(6u8),
            top_session::NEOGEO_DIP_FREEZE_KEY => Some(7u8),
            _ => None,
        };
        let desktop_only = change.key == super::guest::GUEST_DIAGNOSTICS_KEY;
        let turns_off = desktop_only && change.value.as_deref() == Some("off");
        let sms_aperture = change.key == top_session::SMS_APERTURE_KEY;
        let a2600_key = change.key.starts_with("a2600_");
        let a7800_key = change.key.starts_with("a7800_");
        let gb_key = change.key.starts_with("gb.");
        let lynx_key = change.key.starts_with("lynx.");
        let odyssey2_key = change.key.starts_with("odyssey2.");
        let advance_key = change.key.starts_with("gba.");
        let ngp_key = change.key.starts_with("ngp.");
        let snes_key = change.key.starts_with("snes.");
        let nes_key = change.key.starts_with("nes.");
        let pce_key = change.key.starts_with("pce.");
        let a5200_key = change.key.starts_with("a5200.");
        let a8_key = change.key.starts_with("a8.");
        let md_port = top_session::PAD_KEYS.contains(&change.key.as_str());
        let sms_port = top_session::SMS_PORT_KEYS.contains(&change.key.as_str());
        let sms_3d = matches!(
            change.key.as_str(),
            top_session::SMS_3D_KEY
                | top_session::SMS_GLASSES_KEY
                | top_session::SMS_SWAP_EYES_KEY
                | top_session::SMS_ANAGLYPH_COLOUR_KEY
        );
        let changed_key = change.key.clone();
        if let Some(value) = change.value {
            options.insert(change.key, value);
        } else {
            options.remove(&change.key);
        }
        if matches!(
            changed_key.as_str(),
            launch::tdo::MODEL | launch::tdo::CLOCK | launch::tdo::FIRMWARE
        ) {
            self.invalidate_library_details();
            self.continue_playing = ContinuePlaying::default();
            self.shell.library.set_recent_saves([]);
            self.library_data.check_saves();
        }
        if scope.is_none()
            && matches!(
                changed_key.as_str(),
                launch::tdo::MODEL | launch::tdo::FIRMWARE
            )
        {
            self.bios.refresh_tdo(&self.config.settings);
        }
        if scope.is_none() && changed_key == top_runtime::family::channelf::MODEL_KEY {
            let () = top_i18n::with_locale(self.bridge.locale(), || {
                self.bios.refresh_channelf(&self.config.settings);
            });
        }
        if let Some(jack) = a2600_jack {
            self.pair_keyboard_jacks(scope.as_deref(), jack);
        }
        let names_changed = super::names::follows(&changed_key);
        if names_changed || changed_key == top_runtime::family::odyssey2::ODYSSEY2_VOICE_KEY {
            self.invalidate_library_boards();
        }
        if cd_region_changed || names_changed {
            self.publish_library();
        }
        if changed_key == top_session::INTERLACE_KEY {
            // The session records the choice and the desktop draws it.
            self.refresh_shader();
        }
        if shader {
            // The desktop draws it; the session has no such option. The
            // running game re-reads its own system's entry, so an edit for
            // another system leaves its picture as it is.
            self.refresh_shader();
            return Ok(());
        }
        if neogeo_crop {
            self.presenter.neogeo_crop_304 = self.neogeo_crop_304();
            return Ok(());
        }
        if let Some(bit) = neogeo_dip_bit {
            if let Some(game) = &mut self.game
                && game.family == Family::NeoGeo
            {
                let on = launch::neogeo::option(&self.config.settings, &game.key, &changed_key)
                    == Some("on");
                game.core.send(Command::NeoGeoCabinet(
                    top_runtime::NeoGeoCabinetAction::SetLiveDip { bit, on },
                ))?;
            }
            return Ok(());
        }
        if desktop_only {
            if turns_off && self.shell.guest_diagnostic().is_some() {
                self.shell.clear_guest_diagnostic();
            }
            return Ok(());
        }
        if changed_key == top_session::NES_PALETTE_FILE_KEY
            && let Some(game) = &mut self.game
            && matches!(game.family, Family::Nes | Family::Fds)
        {
            if let Some(path) = launch::nes::option(
                &self.config.settings,
                &game.key,
                top_session::NES_PALETTE_FILE_KEY,
            )
            .filter(|path| !path.is_empty())
            {
                let (bytes, _) = top_runtime::nes::load_pal_file(std::path::Path::new(path))
                    .map_err(|error| io::Error::other(error.to_string()))?;
                game.core.send(Command::Input(top_host_api::HostEvent {
                    at: None,
                    kind: top_host_api::HostEventKind::Option {
                        key: top_session::NES_PALETTE_DATA_KEY.into(),
                        value: top_session::encode_pal_hex(&bytes),
                    },
                }))?;
                game.refresh = true;
            }
            return Ok(());
        }
        if let Some(port) = launch::tdo::PORTS
            .iter()
            .position(|&key| key == changed_key)
        {
            for game in self.game.iter_mut().chain(
                self.compare
                    .iter_mut()
                    .map(super::compare::Compare::running_mut),
            ) {
                if launch::tdo::game_key(&game.key)
                    && scope.as_ref().is_none_or(|key| key == &game.key)
                {
                    let [one, two] = launch::tdo::ports(&self.config.settings, &game.key);
                    let (port, device) = if port == 0 { (0, one) } else { (1, two) };
                    game.core.send(Command::SetPortDevice { port, device })?;
                    game.refresh = true;
                }
            }
            return Ok(());
        }
        if launch::jag::PORTS.contains(&changed_key.as_str()) {
            for game in self.game.iter_mut().chain(
                self.compare
                    .iter_mut()
                    .map(super::compare::Compare::running_mut),
            ) {
                if game.family == Family::Jaguar
                    && scope.as_ref().is_none_or(|key| key == &game.key)
                {
                    let devices = launch::jag::ports(&self.config.settings, &game.key);
                    for ((key, port), device) in
                        launch::jag::PORTS.into_iter().zip([0, 1]).zip(devices)
                    {
                        if key == changed_key {
                            game.core.send(Command::SetPortDevice { port, device })?;
                            game.refresh = true;
                        }
                    }
                }
            }
            return Ok(());
        }
        // The controllers in an Atari 5200's jacks are read at start.
        if launch::a5200::PORT_KEYS.contains(&changed_key.as_str()) {
            return Ok(());
        }
        // What is plugged into the XEGS changes while it runs.
        if launch::a8::PORT_KEYS.contains(&changed_key.as_str())
            || changed_key == launch::a8::KEYBOARD_KEY
        {
            return self.apply_a8_devices(scope.as_deref(), &changed_key);
        }
        if let Some(port) = launch::pcfx::PORTS
            .iter()
            .position(|&key| key == changed_key)
        {
            for game in self.game.iter_mut().chain(
                self.compare
                    .iter_mut()
                    .map(super::compare::Compare::running_mut),
            ) {
                if launch::pcfx::game_key(&game.key)
                    && scope.as_ref().is_none_or(|key| key == &game.key)
                {
                    let [one, two] = launch::pcfx::ports(&self.config.settings, &game.key);
                    let (port, device) = if port == 0 { (0, one) } else { (1, two) };
                    game.core.send(Command::SetPortDevice { port, device })?;
                    game.refresh = true;
                }
            }
            return Ok(());
        }
        if let ApplySetting::Live(event) | ApplySetting::FinalPresentation(event) = change.apply
            && let Some(game) = &mut self.game
            && self
                .options
                .for_system(running_system(game))
                .schema()
                .iter()
                .any(|def| def.key == changed_key)
            && (a2600_key == (game.hardware_family == Family::Atari2600))
            && (a7800_key == (game.hardware_family == Family::Atari7800))
            && (a5200_key == (game.family == Family::Atari5200))
            && (a8_key == (game.family == Family::Atari8Bit))
            && (gb_key == game.family.is_game_boy())
            && (lynx_key == (game.family == Family::Lynx))
            && (odyssey2_key == (game.family == Family::Odyssey2))
            && (advance_key == (game.family == Family::GameBoyAdvance))
            && (ngp_key == game.family.is_pocket())
            && (snes_key == (game.family == Family::Snes))
            && (nes_key == matches!(game.family, Family::Nes | Family::Fds))
            && (pce_key == game.family.is_pc_engine())
            && (!ngcd_run_ahead || game.ngcd)
            && (!game.ngcd || ngcd_run_ahead)
            && (!sms_aperture
                || matches!(
                    game.family,
                    Family::MasterSystem | Family::Sg1000 | Family::Sc3000
                ) && !game.is_pbc())
            && (!(sms_3d || sms_port) || game.family == Family::MasterSystem && !game.is_pbc())
            && (!md_port
                || matches!(game.family, Family::MegaDrive | Family::S32x) && !game.is_pbc())
        {
            game.core.send(Command::Input(event))?;
            game.refresh = true;
        }
        Ok(())
    }
}

fn mdplus_reading(pack: Option<&str>, firmware: &str) -> (String, String) {
    let pack = match pack {
        Some("off") => "MD+ music is off.",
        Some(path) => path,
        None if firmware.is_empty() => "No MD+ pack selected.",
        None => "Ask when a pack is found.",
    };
    (pack.into(), firmware.into())
}

fn launch_page(
    config: &top_runtime::config::Config,
    key: &str,
    launch_options: Vec<top_host_api::OptionDef>,
) -> CartridgePage {
    CartridgePage {
        launch_options: launch_options
            .into_iter()
            .map(|option| {
                let value = launch::pbc_option(config, key, &option.key).map(str::to_owned);
                (option, value)
            })
            .collect(),
        ..CartridgePage::default()
    }
}

fn cartridge_revision(
    config: &top_runtime::config::Config,
    key: &str,
    system: Option<&str>,
    mdplus: Option<&str>,
    mdplus_firmware: &str,
    options: &[top_host_api::OptionDef],
) -> String {
    let choice = config
        .game_boards
        .get(key)
        .map_or(AUTO_BOARD, String::as_str);
    let mut revision = format!(
        "{}:{choice}:{mdplus:?}:{mdplus_firmware}",
        system.unwrap_or("auto")
    );
    for option in options {
        let _ = write!(
            revision,
            ":{:?}",
            launch::pbc_option(config, key, &option.key)
        );
    }
    // The 7800 page adds its sound chip row after the image resolves, and
    // names the High Score Cartridge when it is plugged in.
    let _ = write!(
        revision,
        ":{:?}:{:?}:{:?}",
        launch::pbc_option(config, key, top_runtime::launch::a7800::A7800_SOUND_KEY),
        launch::pbc_option(config, key, top_runtime::launch::a7800::A7800_HSC_KEY),
        config.a7800_hsc
    );
    revision
}

fn cartridge_launch_options(
    config: &top_runtime::config::Config,
    key: &str,
    system: Option<&str>,
) -> Vec<top_host_api::OptionDef> {
    if system != Some(top_content::PBC_KEY) {
        return Vec::new();
    }
    settings(config, key)
        .schema()
        .iter()
        .filter(|option| option.key == top_session::MD_REGION_KEY)
        .cloned()
        .chain(top_session::PbcLaunch::options())
        .collect()
}

/// The choices that decide which machine a Mega CD disc runs on. The game's
/// key follows that machine, so they are kept under the disc's own key.
pub(super) const MACHINE_KEYS: [&str; 5] = {
    use top_runtime::firmware::Slot;
    [
        top_session::MD_REGION_KEY,
        top_session::MD_BOARD_KEY,
        Slot::CdUsa.key(),
        Slot::CdJapan.key(),
        Slot::CdEurope.key(),
    ]
};

type GameOptions = std::collections::BTreeMap<String, std::collections::BTreeMap<String, String>>;

/// A disc without a BIOS has its settings open before its machine, and so its
/// own key, is known. What was changed then moves to the game when it starts.
/// [`MACHINE_KEYS`] stay with the disc.
pub(super) fn adopt_disc_options(options: &mut GameOptions, disc: &str, game: &str) {
    let Some(kept) = options.get_mut(disc) else {
        return;
    };
    let (stay, moved): (
        std::collections::BTreeMap<_, _>,
        std::collections::BTreeMap<_, _>,
    ) = std::mem::take(kept)
        .into_iter()
        .partition(|(name, _)| MACHINE_KEYS.contains(&name.as_str()));
    if stay.is_empty() {
        options.remove(disc);
    } else {
        *kept = stay;
    }
    if !moved.is_empty() {
        options.entry(game.to_owned()).or_default().extend(moved);
    }
}

/// Per-game options as the settings window reads them, by the game's key.
pub(super) fn per_game_options<'a>(
    options: &'a GameOptions,
    console: Option<&launch::GameConsole>,
) -> std::borrow::Cow<'a, GameOptions> {
    let Some((key, machine)) =
        console.and_then(|console| Some((&console.key, console.machine_key.as_ref()?)))
    else {
        return std::borrow::Cow::Borrowed(options);
    };
    let mut shown = options.clone();
    let row = shown.entry(key.clone()).or_default();
    for name in MACHINE_KEYS {
        match options.get(machine).and_then(|kept| kept.get(name)) {
            Some(value) => row.insert(name.into(), value.clone()),
            None => row.remove(name),
        };
    }
    if row.is_empty() {
        shown.remove(key);
    }
    std::borrow::Cow::Owned(shown)
}

pub(super) fn running_system(game: &Running) -> System {
    if game.hosted.is_some() {
        System::MegaDrive
    } else if matches!(game.family, Family::Tdo | Family::Pcfx) {
        game.family.system()
    } else if launch::psx::game_key(&game.key) {
        System::Psx
    } else if launch::dc::game_key(&game.key) {
        System::Dc
    } else if launch::jag::cd_game_key(&game.key) {
        System::JaguarCd
    } else if game.ngcd {
        System::NeoGeoCd
    } else if game.cd.as_ref().is_some_and(|cd| cd.x32cd) {
        System::X32Cd
    } else if launch::mld::is_game_key(&game.key) {
        System::MegaLd
    } else if launch::pceld::game_key(&game.key) {
        System::PcEngineLd
    } else if launch::pcecd::game_key(&game.key) {
        System::PcEngineCd
    } else if game.family == Family::Fds {
        System::Fds
    } else if game.cd.is_some() {
        System::MegaCd
    } else if game.is_pbc() {
        System::MegaDrive
    } else {
        game.family.system()
    }
}

/// The system the library lists this file under because it ran there.
/// `None` when no file started or a hosted core, which names no system, ran it.
pub(super) fn listed_system(game: &Running) -> Option<System> {
    if game.hosted.is_some() || game.no_disc {
        None
    } else if game
        .locator
        .file()
        .is_some_and(|file| crate::library::disc_scan_path(&file.path))
    {
        Some(running_system(game))
    } else if game.is_pbc() {
        Some(System::MasterSystem)
    } else {
        // A cartridge paired with a disc is still that cartridge.
        Some(game.family.system())
    }
}

pub(super) fn open_settings(
    settings: &mut SettingsWindow,
    output: &top_ui::shell::ShellOutput,
    game: Option<&Running>,
    library_system: System,
) {
    let Some(opener) = output.settings_opener.as_ref() else {
        return;
    };
    if output.commands.contains(&ShellCommand::OpenAchievements) {
        return;
    }
    if output
        .commands
        .contains(&ShellCommand::OpenLibretroSettings)
    {
        settings.open_libretro(opener);
        return;
    }
    if output.commands.contains(&ShellCommand::OpenControls) {
        // All Games has no Controls tab of its own: open Mega Drive's, as
        // the BIOS shortcut below does (UX-A7 #1222 nit 3).
        let system = game.map_or_else(
            || {
                if library_system == System::All {
                    System::MegaDrive
                } else {
                    library_system
                }
            },
            running_system,
        );
        settings.open_controls_for(opener, system);
    } else if output.commands.contains(&ShellCommand::OpenBios) {
        let system = game.map_or_else(
            || {
                if library_system == System::All {
                    System::MegaDrive
                } else {
                    library_system
                }
            },
            running_system,
        );
        settings.open_bios_for(opener, system);
    } else if output.commands.contains(&ShellCommand::OpenGameSettings) {
        if let Some(game) = game.filter(|game| !game.no_disc) {
            if settings.game() == Some(game.key.as_str()) {
                settings.close();
            } else if game.xband.is_some() {
                settings.open_cartridge(opener, game.key.clone(), game.title.clone());
            } else {
                settings.open_game(opener, game.key.clone(), game.title.clone());
            }
        }
    } else if !output
        .commands
        .iter()
        .any(|command| matches!(command, ShellCommand::OpenLibraryGameSettings(_)))
    {
        if settings.is_open()
            && (settings.game().is_none() || game.is_some_and(|g| g.hosted.is_some()))
        {
            settings.close();
        } else {
            settings.open_global(opener);
        }
    }
}

#[cfg(test)]
mod wide_board_tests {
    use super::*;

    #[test] // single-source compatibility selection, owner policy.
    fn automatic_wide_ssf_chip_is_unverified() {
        use std::io::{Seek, SeekFrom, Write};
        let cache = std::path::PathBuf::from(std::env::var_os("HOME").unwrap()).join(".cache");
        let mut fixture = tempfile::NamedTempFile::new_in(cache).unwrap();
        fixture.as_file().set_len(0x208_0000).unwrap();
        fixture.seek(SeekFrom::Start(0x100)).unwrap();
        fixture.write_all(b"SEGA MEGA DRIVE ").unwrap();
        let bytes = std::fs::read(fixture.path()).unwrap();
        let config = top_runtime::config::Config::default();
        let mut page = CartridgePage::default();
        cartridge_board(&mut page, Family::MegaDrive, &config, "wide-auto", &bytes);
        assert_eq!(page.selected, AUTO_BOARD);
        assert!(!page.problem);
        assert!(page.in_use.starts_with("Unverified — Wide SSF mapper"));
        let board = top_session::select_board(&bytes, Format::Raw, false, None).unwrap();
        assert_eq!(top_session::short_board(&board), "Wide SSF (unverified)");
        assert_eq!(
            launch::board_source(board.provenance),
            top_ui::shell::BoardSource::Unverified
        );
    }

    #[test] // single-source compatibility profile; 32 MiB is only an automatic threshold.
    fn explicit_wide_ssf_accepts_small_aligned_and_partial_images() {
        let mut config = top_runtime::config::Config::default();
        config
            .game_boards
            .insert("wide-small".into(), "ssf-wide8".into());
        for len in [1, 0x8_0000, 0x8_0001] {
            let mut bytes = vec![0; len];
            if len >= 0x110 {
                bytes[0x100..0x110].copy_from_slice(b"SEGA MEGA DRIVE ");
            }
            let mut page = CartridgePage::default();
            cartridge_board(&mut page, Family::MegaDrive, &config, "wide-small", &bytes);
            assert!(!page.problem, "{}", page.in_use);
            assert_eq!(page.selected, "ssf-wide8");
            assert!(!page.in_use.contains("more than 32 MiB"));
            assert!(page.in_use.contains("Not verified on hardware"));
        }
    }

    #[test] // single-source compatibility profile, not hardware verified.
    fn wide_ssf_menu_and_chip_show_unverified_profile() {
        let mut bytes = vec![0; 0x8_0000];
        bytes[0x100..0x110].copy_from_slice(b"SEGA MEGA DRIVE ");
        let mut config = top_runtime::config::Config::default();
        config
            .game_boards
            .insert("wide-test".into(), "ssf-wide8".into());
        let mut page = CartridgePage::default();
        cartridge_board(&mut page, Family::MegaDrive, &config, "wide-test", &bytes);
        assert!(
            page.choices
                .iter()
                .any(|(key, label)| key == "ssf-wide8" && label.contains("unverified"))
        );
        assert_eq!(page.selected, "ssf-wide8");
        assert!(!page.problem);
        assert!(page.in_use.ends_with("Not verified on hardware."));
        assert!(!page.in_use.ends_with(".."));
        let board = top_session::select_board(
            &bytes,
            Format::Raw,
            false,
            top_session::board_choice("ssf-wide8")
                .unwrap()
                .board(&bytes, Format::Raw, false)
                .unwrap(),
        )
        .unwrap();
        assert_eq!(top_session::short_board(&board), "Wide SSF (unverified)");
    }
}

#[cfg(test)]
#[test]
fn svp_setting_follows_the_selected_cartridge_board() {
    let mut rom = crate::load_error::tests::synthetic_cartridge();
    let config = top_runtime::config::Config::default();
    let mut page = CartridgePage::default();
    cartridge_board(&mut page, Family::MegaDrive, &config, "cart", &rom);
    assert_eq!(page.coprocessor, None);
    rom[0x1c8..0x1ca].copy_from_slice(b"SV");
    cartridge_board(&mut page, Family::MegaDrive, &config, "cart", &rom);
    assert_eq!(page.coprocessor, Some(CartridgeCoprocessor::Svp));
    let mut config = config;
    config.game_boards.insert("cart".into(), "rom".into());
    cartridge_board(&mut page, Family::MegaDrive, &config, "cart", &rom);
    assert_eq!(page.coprocessor, None);
}
