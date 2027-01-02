// SPDX-License-Identifier: MPL-2.0
use egui::Ui;
use top_i18n::t;

use super::{ShellModel, SlotNumber};
use crate::design;

mod wswan;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SpeedBand {
    Full,
    Slow,
}

#[derive(Clone, Copy, Debug)]
pub struct SpeedReading {
    /// Emulated seconds per host second, as measured by the runtime.
    pub ratio: f64,
    /// The band of the measured speed against the configured threshold.
    /// This can differ from the current playback band during hysteresis.
    pub band: SpeedBand,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AudioBand {
    Dynamic,
    PitchChanging,
    Recovering,
    SpeedingUp,
    Muted,
    /// Two machines run side by side and the other one has the sound.
    OtherScreen,
}

#[derive(Clone, Copy, Debug)]
pub struct AudioState {
    pub band: AudioBand,
    /// Playback may be silent during pause or priming in any band.
    pub muted: bool,
}

/// Active hosted libretro core metadata shown in the status bar.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HostedCoreReading<'a> {
    pub name: &'a str,
    pub version: &'a str,
    pub serialization_note: Option<&'a str>,
}

/// A save memory of a running PC Engine that the player can import or export.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PceSave {
    BackupRam,
    TennokoeBank,
    MemoryBase,
}

impl PceSave {
    pub const ALL: [Self; 3] = [Self::BackupRam, Self::TennokoeBank, Self::MemoryBase];
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MovieMode {
    Editing,
    Recording,
    Playing,
    /// Played to its end, and paused there.
    Ended,
}

/// Whether a command that records a movie can run, or why it cannot.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MovieOffer {
    Ready,
    /// This machine cannot record.
    NotHere,
    /// This part of the machine keeps it from recording.
    Part(&'static str),
    /// Another execution profile than Accurate runs.
    LighterExecution,
    /// The game talks to an outside line.
    OutsideLine,
    /// Only a recording from power-on takes cheats.
    Cheats,
    /// The debugger, or a cheat that is off now, changed the machine.
    Modified,
    /// The game cannot be started again from its file.
    NoRestart,
}

impl MovieOffer {
    fn reason(self) -> Option<String> {
        Some(match self {
            Self::Ready => return None,
            Self::NotHere => t!("shell-movie-no-system"),
            Self::Part(part) => t!("shell-movie-no-part", part = part),
            Self::LighterExecution => t!("shell-movie-no-lighter"),
            Self::OutsideLine => t!("shell-movie-no-line"),
            Self::Cheats => t!("shell-movie-no-cheats"),
            Self::Modified => t!("shell-movie-no-modified"),
            Self::NoRestart => t!("shell-movie-no-restart"),
        })
    }
}

/// A movie command as the Tools menu and the palette list it.
pub(super) struct MovieItem {
    pub(super) label: String,
    /// Why the command cannot run now.
    pub(super) refused: Option<String>,
    /// What to know before the command runs.
    pub(super) help: Option<String>,
    pub(super) command: super::ShellCommand,
}

/// Where the movie that records or plays stands.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MovieReading {
    pub mode: MovieMode,
    /// Complete fields since the movie's start.
    pub turn: u64,
    /// The field where the movie ends.
    pub end: u64,
    pub rerecords: u64,
    /// The debugger changed the machine during the recording.
    pub tainted: bool,
    /// The game is not compared with the movie, or not any more.
    pub unchecked: bool,
    /// The game went another way than the movie.
    pub diverged: bool,
}

/// The panel offering the start keys and a compact list of their host bindings.
/// An empty list still offers the mouse.
#[derive(Debug)]
pub struct StartKeys {
    pub device: &'static top_host_api::DeviceKeys,
    pub bindings: String,
}

#[derive(Clone, Copy, Debug, Default)]
#[allow(clippy::struct_excessive_bools)] // Independent indicators can appear together.
pub struct ShellStatus<'a> {
    pub wswan_panel: Option<top_host_api::wswan::Panel>,
    pub loose_cartridge: bool,
    pub no_disc: bool,
    /// The running game started from a patched ROM the host still holds.
    pub patched_rom: bool,
    /// Recording the running game from here on. `None` without a game.
    pub record_movie: Option<MovieOffer>,
    /// Starting the running game again and recording from its power-on.
    pub record_movie_start: Option<MovieOffer>,
    /// The running game can start again as the machine of a movie.
    pub can_play_movie: bool,
    /// The movie that records or plays.
    pub movie: Option<MovieReading>,
    pub can_link_handhelds: bool,
    pub can_link_gg: bool,
    pub mars_view: Option<top_host_api::S32xView>,
    pub linked_gg: Option<super::GgPresentation>,
    pub sms_vdp: bool,
    pub cd: Option<&'a DiscReading>,
    /// Which save memories a running PC Engine has, in [`PceSave::ALL`] order.
    pub pce_saves: [bool; 3],
    /// The running GBA cartridge is an e-Reader.
    pub ereader: bool,
    /// The running console has slots for memory cards.
    pub memory_cards: bool,
    /// The running machine has a clock that can be shown and changed.
    pub clock: bool,
    /// Saves of the running game no longer reach their files.
    pub saves_detached: bool,
    pub mdplus: Option<(&'a DiscReading, bool)>,
    pub speed: Option<SpeedReading>,
    pub recording_seconds: Option<f64>,
    pub video_backend: Option<&'a str>,
    pub video_fallback: bool,
    pub audio: Option<AudioState>,
    /// Consecutive save-RAM failures, cleared by a successful write.
    pub save_failures: u64,
    pub integrity: bool,
    pub events_open: bool,
    pub audio_enhanced: bool,
    /// Older field boundaries the running session can restore.
    pub rewind_fields: usize,
    pub rewind_seconds: Option<f64>,
    pub rewind_memory_limited: bool,
    pub rewinding: bool,
    /// Time was just locked and the games are not yet where they were
    /// (`top_runtime::bench::BenchState::rejoining`). What moves, saves or
    /// loads them is dimmed.
    pub rejoining: bool,
    /// This machine waits while the one beside it plays (ADR-0040 §2.9.1).
    pub waiting: bool,
    /// Outer option is active, inner option is the configured cap.
    pub fast_forward: Option<Option<u32>>,
    /// The current answer from the session's debugger probe.
    pub debugger_armed: bool,
    /// IDs and registry titles of hacks reached since the game started or reset.
    pub fired_hacks: &'a [(&'a str, &'a str)],
    /// The cartridge board the game runs on (Q94).
    pub board: Option<&'a BoardReading<'a>>,
    /// The running game's controller has a keypad, offered on screen.
    pub keypad: bool,
    /// The running machine has controls on its case, offered on screen.
    pub console_panel: bool,
    /// The buttons on the console's case that start a game, with what presses
    /// them, while the player has not used them.
    pub start_buttons: Option<&'a str>,
    pub start_keys: Option<&'a StartKeys>,
    /// An Atari 5200 game is running: joystick calibration is offered.
    pub stick_calibration: bool,
    /// Why the chosen shader preset was turned off, if it was. View has
    /// the command that turns it back on (Q88).
    pub shader_off: Option<&'a str>,
    /// Compact `RetroAchievements` status bar pill reading, if configured.
    pub achievements: Option<&'a crate::achievements::StatusPill<'a>>,
    /// Compact hosted libretro core chip reading, when a hosted core is active.
    pub hosted_core: Option<HostedCoreReading<'a>>,
}

impl ShellStatus<'_> {
    /// The commands that start a recording, or the one that ends the movie.
    pub(super) fn movie_items(&self) -> Vec<MovieItem> {
        use super::ShellCommand::{RecordMovieFromStart, ToggleMovie};
        if let Some(movie) = self.movie {
            let label = match movie.mode {
                MovieMode::Editing => t!("shell-roll-finish"),
                MovieMode::Recording => t!("shell-menu-stop-movie"),
                MovieMode::Playing | MovieMode::Ended => t!("shell-menu-stop-playback"),
            };
            return vec![MovieItem {
                label,
                refused: None,
                help: None,
                command: ToggleMovie,
            }];
        }
        let here = self.record_movie.map(|offer| MovieItem {
            label: t!("shell-menu-record-movie"),
            refused: offer.reason(),
            help: Some(t!("shell-menu-record-movie-help")),
            command: ToggleMovie,
        });
        let start = self.record_movie_start.map(|offer| MovieItem {
            label: t!("shell-menu-record-movie-start"),
            refused: offer.reason(),
            help: Some(t!("shell-menu-record-movie-start-help")),
            command: RecordMovieFromStart,
        });
        here.into_iter().chain(start).collect()
    }

    /// The running Atari 2600's console switches.
    #[must_use]
    pub fn console(&self) -> Option<super::ConsoleReading> {
        self.board.and_then(|board| board.console)
    }

    /// A Neo Geo Pocket or Pocket Color game is running.
    #[must_use]
    pub fn pocket(&self) -> bool {
        self.board.is_some_and(|board| board.pocket)
    }

    /// A Neo Geo AES or MVS cartridge game is running.
    #[must_use]
    pub fn neogeo(&self) -> bool {
        self.board.is_some_and(|board| board.neogeo.is_some())
    }

    /// A Neo Geo MVS arcade cabinet game is running.
    #[must_use]
    pub fn neogeo_mvs(&self) -> bool {
        self.board
            .and_then(|board| board.neogeo)
            .is_some_and(|ng| ng.is_mvs)
    }

    /// The running Supercharger's cassette deck.
    #[must_use]
    pub fn tape(&self) -> Option<top_host_api::TapeStatus> {
        self.board.and_then(|board| board.tape)
    }

    pub(super) fn rewind_supported(&self) -> bool {
        self.cd.is_none_or(|disc| disc.kind.supports_rewind())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DiscKind {
    MegaCd,
    X32Cd {
        exact: bool,
    },
    MegaLd,
    NeoGeoCd,
    Tdo,
    /// PC-FX, with whether an FX-BMP card is fitted.
    PcFx {
        fxbmp: bool,
    },
    /// `PlayStation`.
    Psx,
    /// Sega Dreamcast.
    Dc,
    Fds,
}

impl DiscKind {
    /// Whether the system keeps a rewind history. The list is explicit so that a
    /// new kind has to decide. A `PlayStation` state is megabytes: its history
    /// waits for ADR-0071 step 4.
    #[must_use]
    pub const fn supports_rewind(self) -> bool {
        match self {
            Self::MegaCd
            | Self::X32Cd { .. }
            | Self::MegaLd
            | Self::NeoGeoCd
            | Self::Tdo
            | Self::PcFx { .. }
            | Self::Fds => true,
            Self::Psx | Self::Dc => false,
        }
    }

    pub(super) fn debugger_notice(self) -> Option<String> {
        let id = match self {
            Self::MegaCd => "shell-debugger-notice-mega-cd",
            Self::X32Cd { exact: true } => "shell-debugger-notice-32x-cd",
            Self::X32Cd { exact: false } => "shell-debugger-notice-32x-cd-exact",
            Self::MegaLd => "shell-debugger-notice-mega-ld",
            Self::NeoGeoCd | Self::Tdo | Self::PcFx { .. } | Self::Psx | Self::Dc | Self::Fds => {
                return None;
            }
        };
        Some(t!(id))
    }
}

#[derive(Debug)]
pub struct DiscReading {
    pub kind: DiscKind,
    pub video_fault: bool,
    pub tray: Option<(bool, u32, u32)>,
    pub titles: Vec<String>,
    pub short: String,
    pub detail: String,
}

/// Neo Geo cartridge board metadata carried in [`BoardReading`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NeoGeoBoardReading {
    pub is_mvs: bool,
    pub has_card_slot: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct BoardReading<'a> {
    /// A few words for the chip: "SRAM", "SSF + EEPROM".
    pub short: &'a str,
    /// The whole board, for the chip's description.
    pub full: &'a str,
    pub source: BoardSource,
    /// The Atari 2600's or 7800's console switches, while one is running. They sit here
    /// because the shell's model is passed by value and must stay small.
    pub console: Option<super::ConsoleReading>,
    /// The Supercharger's cassette deck, while one is running.
    pub tape: Option<top_host_api::TapeStatus>,
    /// A Neo Geo Pocket or Pocket Color game is running: its Power switch is
    /// offered. It sits here for the same reason as the console switches.
    pub pocket: bool,
    /// A Neo Geo AES or MVS cartridge game is running.
    pub neogeo: Option<NeoGeoBoardReading>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BoardSource {
    CartridgeFiles,
    Linear,
    Header,
    Unverified,
    SaveDisabled,
    Exception,
    Revision,
    Explicit,
    Converter,
    /// An Atari 2600 scheme the catalogue names.
    Catalogue,
    /// The console board selected at launch and the accessory the card powers.
    Odyssey {
        run: &'static str,
        rifle: bool,
    },
    /// An Atari 2600 scheme named by the file's suffix.
    FileName,
    /// An Atari 2600 scheme or a disc's console, read from the image itself
    /// or found by running it.
    Detected,
}

impl BoardSource {
    /// The message id of the reading's source; `-description` follows it
    /// for the chip's description.
    const fn message_id(self) -> &'static str {
        match self {
            Self::CartridgeFiles => "shell-board-source-cartridge-files",
            Self::Linear => "shell-board-source-linear",
            Self::Header => "shell-board-source-header",
            Self::Unverified => "shell-board-source-unverified",
            Self::SaveDisabled => "shell-board-source-save-disabled",
            Self::Exception => "shell-board-source-exception",
            Self::Revision => "shell-board-source-revision",
            Self::Explicit | Self::Converter => "shell-board-source-explicit",
            Self::Catalogue => "shell-board-source-catalogue",
            Self::Odyssey { .. } => "shell-board-source-odyssey",
            Self::FileName => "shell-board-source-file-name",
            Self::Detected => "shell-board-source-detected",
        }
    }

    /// Where the reading came from, in the interface language.
    #[must_use]
    pub fn label(self) -> String {
        t!(self.message_id())
    }

    fn description(self) -> String {
        t!(&format!("{}-description", self.message_id()))
    }

    const fn tone(self) -> Tone {
        match self {
            Self::Explicit | Self::Converter => Tone::Primary,
            Self::SaveDisabled | Self::Unverified => Tone::Warning,
            _ => Tone::Quiet,
        }
    }
}

#[derive(Clone, Copy)]
enum Tone {
    /// A healthy reading: present, but not asking for attention.
    Quiet,
    /// A state the user chose, such as a pause or integrity mode.
    Primary,
    Warning,
    Error,
}

impl Tone {
    const fn design(self) -> design::Tone {
        match self {
            Self::Quiet => design::Tone::Neutral,
            Self::Primary => design::Tone::Accent,
            Self::Warning => design::Tone::Warning,
            Self::Error => design::Tone::Danger,
        }
    }
}

/// The chips, in section 6's order, each a function of the model alone.
///
/// The Developer view lists every reading. The Player view lists only what
/// is abnormal or active (UX-A3, plan r3 §2.1 F3): slow speed,
/// fast-forward, rewinding, a pause, muted audio, failed saves, a shader
/// turned off, accuracy workarounds, the media, the modes the player chose
/// and the `RetroAchievements` pill. Healthy readings (the video backend,
/// audio on, full speed, the slot and a well-known board) are left out,
/// and the idle bar counts the library's `games` instead of saying "Ready".
pub(super) fn chips(
    model: &ShellModel<'_>,
    slot: SlotNumber,
    scan: Option<&str>,
    launching: Option<&super::Launching>,
    games: usize,
) -> Vec<Chip> {
    let status = model.status;
    let player = !model.audience.is_developer();
    let mut out: Vec<_> = (scan.map(scan_chip).into_iter())
        .chain(launching.into_iter().flat_map(launching_chips))
        .collect();
    {
        let out = &mut out;
        if model.background.is_none() && model.game.is_some_and(|game| !game.paused) {
            if let Some(buttons) = status.start_buttons {
                out.push(start_chip(buttons));
            } else if let Some(keys) = status.start_keys
                && status.keypad
                && !status
                    .movie
                    .is_some_and(|movie| movie.mode == MovieMode::Playing)
            {
                out.push(start_keys_chip(keys));
            }
        }
        media_chips(out, &status);
        if let Some(panel) = status.wswan_panel {
            out.push(wswan::chip(panel));
        }
        // "Ready" would contradict a launch in progress.
        if (scan.is_none() || model.game.is_some()) && (launching.is_none() || model.game.is_some())
        {
            speed(out, model, games);
        }
        if let Some(movie) = status.movie {
            out.push(movie_chip(movie));
        }
        playback(out, model);
        video(out, &status, player);
        if let Some(audio) = status.audio {
            self::audio(out, audio, status.rewinding, player);
        }
        if status.save_failures > 0 {
            let count = status.save_failures;
            chip(
                out,
                Kind::Saves,
                t!("shell-chip-save-failures", count = count),
                t!("shell-chip-save-failures-description", count = count),
                Tone::Error,
            );
        }
        if let Some(reason) = status.shader_off {
            chip(
                out,
                Kind::Shader,
                t!("shell-chip-shader-off"),
                t!("shell-chip-shader-off-description", reason = reason),
                Tone::Warning,
            );
        }
        if status.audio_enhanced {
            chip(
                out,
                Kind::AudioMix,
                t!("shell-chip-audio-mix"),
                t!("shell-chip-audio-mix-description"),
                Tone::Primary,
            );
        }
        if status.integrity {
            chip(
                out,
                Kind::Integrity,
                t!("shell-chip-integrity"),
                t!("shell-chip-integrity-description"),
                Tone::Primary,
            );
        }
        debug_status(out, model);
        hacks(out, status.fired_hacks);
        if model.game.is_some() && !player {
            chip(
                out,
                Kind::Slot,
                t!("shell-chip-slot", slot = slot.get()),
                t!("shell-chip-slot-description"),
                Tone::Quiet,
            );
        }
        // The Player view shows a board only when it is in doubt.
        if let Some(board) = status.board.filter(|board| {
            model.game.is_some() && (!player || matches!(board.source.tone(), Tone::Warning))
        }) {
            out.push(board_chip(board));
        }
        if let Some(hosted) = status.hosted_core {
            out.push(hosted_core_chip(hosted));
        }
        if let Some(pill) = status.achievements {
            out.push(achievements_chip(pill));
        }
    }
    out
}

fn hosted_core_chip(hosted: HostedCoreReading<'_>) -> Chip {
    let label = if hosted.version.is_empty() {
        t!("shell-chip-hosted-core", name = hosted.name)
    } else {
        t!(
            "shell-chip-hosted-core-version",
            name = hosted.name,
            version = hosted.version
        )
    };
    let base = if hosted.version.is_empty() {
        t!("shell-chip-hosted-core-description", name = hosted.name)
    } else {
        t!(
            "shell-chip-hosted-core-version-description",
            name = hosted.name,
            version = hosted.version
        )
    };
    let description = match hosted.serialization_note {
        Some(note) => t!(
            "shell-chip-hosted-core-serialization",
            base = base.as_str(),
            note = note
        ),
        None => base,
    };
    let short = (!hosted.name.is_empty() && label != hosted.name).then(|| hosted.name.to_owned());
    let tone = if hosted.serialization_note.is_some() {
        Tone::Warning
    } else {
        Tone::Primary
    };
    Chip {
        kind: Kind::HostedCore,
        label,
        short,
        description,
        tone,
        command: None,
    }
}

fn achievements_chip(pill: &crate::achievements::StatusPill<'_>) -> Chip {
    let label = pill.pill_text();
    let name = pill.state.pill_name();
    let short = (label != name).then_some(name);
    Chip {
        kind: Kind::Achievements,
        label,
        short,
        description: pill.tooltip_text(),
        tone: match pill.state.tone() {
            design::Tone::Neutral => Tone::Quiet,
            design::Tone::Accent | design::Tone::Success => Tone::Primary,
            design::Tone::Warning => Tone::Warning,
            design::Tone::Danger => Tone::Error,
        },
        command: Some(super::ShellCommand::OpenAchievements),
    }
}

fn video(out: &mut Vec<Chip>, status: &ShellStatus<'_>, player: bool) {
    if let Some(backend) = status.video_backend {
        if status.video_fallback {
            chip(
                out,
                Kind::Video,
                t!("shell-chip-video-fallback", backend = backend),
                t!("shell-chip-video-fallback-description", backend = backend),
                Tone::Warning,
            );
        } else if !player {
            out.push(Chip {
                kind: Kind::Video,
                label: t!("shell-chip-video", backend = backend),
                short: Some(backend.to_owned()),
                description: t!("shell-chip-video-description", backend = backend),
                tone: Tone::Quiet,
                command: None,
            });
        }
    }
}

/// What loads and why it waits, and the button that gives it up.
fn launching_chips(launching: &super::Launching) -> [Chip; 2] {
    let title = launching.title.as_str();
    let (short, description) = match &launching.cloud_file {
        Some(file) => (
            Some(t!("shell-chip-loading", title = title)),
            t!(
                "shell-chip-loading-cloud-description",
                title = title,
                file = file.as_str()
            ),
        ),
        None => (None, t!("shell-chip-loading-description", title = title)),
    };
    [
        Chip {
            kind: Kind::Host,
            label: super::launching_label(launching),
            short,
            description,
            tone: Tone::Primary,
            command: None,
        },
        Chip {
            kind: Kind::Host,
            label: t!("dialog-cancel-launch"),
            short: None,
            description: t!("shell-chip-cancel-launch-description", title = title),
            tone: Tone::Primary,
            command: Some(super::ShellCommand::CancelLaunch),
        },
    ]
}

fn board_chip(board: &BoardReading<'_>) -> Chip {
    let tone = board.source.tone();
    // The card connects pins on the console. It has no cartridge board.
    if let BoardSource::Odyssey { run, rifle } = board.source {
        let short = t!(&format!("option-odyssey-run-{run}"));
        let mut description = format!("{short}\n{}", board.source.description());
        if rifle {
            description.push('\n');
            description.push_str(&t!("shell-odyssey-rifle"));
        }
        return Chip {
            kind: Kind::Board,
            label: t!(
                "shell-chip-board",
                short = short.as_str(),
                source = board.source.label()
            ),
            short: Some(short),
            description,
            tone,
            command: None,
        };
    }
    let converter = board.source == BoardSource::Converter;
    // An Atari 2600 cartridge has a bank-switching scheme, not a board, and
    // its reading already says where the scheme came from.
    let scheme = board.console.is_some();
    Chip {
        kind: Kind::Board,
        label: if converter {
            board.short.to_owned()
        } else if scheme {
            t!(
                "shell-chip-scheme",
                short = board.short,
                source = board.source.label()
            )
        } else {
            t!(
                "shell-chip-board",
                short = board.short,
                source = board.source.label()
            )
        },
        short: matches!(tone, Tone::Quiet).then(|| board.short.to_owned()),
        description: if converter || scheme {
            board.full.to_owned()
        } else {
            t!(
                "shell-chip-board-description",
                board = board.full,
                source = board.source.description()
            )
        },
        tone,
        command: None,
    }
}

fn debug_status(out: &mut Vec<Chip>, model: &ShellModel<'_>) {
    if model.debug_modified {
        chip(
            out,
            Kind::Debugger,
            t!("shell-chip-debug-modified"),
            t!("shell-chip-debug-modified-description"),
            Tone::Warning,
        );
    }
    if model.status.debugger_armed {
        chip(
            out,
            Kind::Debugger,
            t!("shell-chip-debugger-armed"),
            t!("shell-chip-debugger-armed-description"),
            Tone::Warning,
        );
    }
}

/// The buttons on the console's own case, which the player cannot know from the
/// picture. It does not say that the console waits for one: nothing knows that.
fn start_chip(buttons: &str) -> Chip {
    Chip {
        kind: Kind::Start,
        label: t!("shell-chip-start-buttons", buttons = buttons),
        short: Some(t!("shell-chip-start-buttons-short")),
        description: t!("shell-chip-start-buttons-description"),
        tone: Tone::Primary,
        command: Some(super::ShellCommand::ToggleConsolePanel),
    }
}

fn start_keys_chip(keys: &StartKeys) -> Chip {
    let panel = crate::keypad::title(keys.device);
    let short = t!("shell-chip-start-keys-short", panel = panel.as_str());
    let custom = format!("shell-chip-start-keys-{}", keys.device.key);
    let label = if keys.bindings.is_empty() {
        short.clone()
    } else if top_i18n::active().has_message(&custom) {
        t!(&custom, keys = keys.bindings.as_str(), panel = panel)
    } else {
        t!(
            "shell-chip-start-keys",
            keys = keys.bindings.as_str(),
            panel = panel
        )
    };
    Chip {
        kind: Kind::Start,
        label,
        short: Some(short),
        description: t!("shell-chip-start-keys-description"),
        tone: Tone::Primary,
        command: Some(super::ShellCommand::ToggleKeypad),
    }
}

fn movie_chip(movie: MovieReading) -> Chip {
    let (label, mut description) = match movie.mode {
        MovieMode::Editing => (t!("shell-roll-title"), t!("shell-roll-finish")),
        MovieMode::Recording => (
            t!("shell-chip-movie", turn = movie.turn),
            t!(
                "shell-chip-movie-description",
                turn = movie.turn,
                rerecords = movie.rerecords
            ),
        ),
        MovieMode::Playing => (
            t!("shell-chip-movie-playing", turn = movie.turn),
            t!(
                "shell-chip-movie-playing-description",
                turn = movie.turn,
                end = movie.end,
                rerecords = movie.rerecords
            ),
        ),
        MovieMode::Ended => (
            t!("shell-chip-movie-ended"),
            t!("shell-chip-movie-ended-description", end = movie.end),
        ),
    };
    let notes = [
        (movie.tainted, "shell-chip-movie-tainted"),
        (movie.diverged, "shell-chip-movie-diverged"),
        (
            movie.unchecked && !movie.diverged,
            "shell-chip-movie-unchecked",
        ),
    ];
    for (_, note) in notes.into_iter().filter(|(shown, _)| *shown) {
        description.push(' ');
        description.push_str(&t!(note));
    }
    Chip {
        kind: Kind::Movie,
        label,
        short: None,
        description,
        tone: if notes.iter().any(|(shown, _)| *shown) {
            Tone::Warning
        } else {
            Tone::Primary
        },
        command: Some(super::ShellCommand::ToggleMovie),
    }
}

fn playback(out: &mut Vec<Chip>, model: &ShellModel<'_>) {
    let status = model.status;
    // The Player view shows the history only while rewinding, or when the
    // RAM budget has cut it short.
    if let Some(seconds) = status.rewind_seconds.filter(|_| {
        model.audience.is_developer() || status.rewinding || status.rewind_memory_limited
    }) {
        let limited = status.rewind_memory_limited;
        let label = match (status.rewinding, limited) {
            (false, false) => "shell-chip-rewind",
            (true, false) => "shell-chip-rewinding",
            (false, true) => "shell-chip-rewind-limited",
            (true, true) => "shell-chip-rewinding-limited",
        };
        chip(
            out,
            Kind::Rewind,
            t!(label, seconds = format!("{seconds:.1}")),
            if limited {
                t!("shell-chip-rewind-limited-description")
            } else {
                t!("shell-chip-rewind-description")
            },
            if limited { Tone::Warning } else { Tone::Quiet },
        );
    }
    if let Some(cap) = status.fast_forward
        && !status.rewinding
        && model.game.is_some_and(|game| !game.paused)
    {
        chip(
            out,
            Kind::FastForward,
            cap.map_or_else(
                || {
                    status.speed.filter(|speed| speed.ratio > 0.0).map_or_else(
                        || t!("shell-chip-fast-forward-unlimited"),
                        |speed| {
                            t!(
                                "shell-chip-fast-forward",
                                speed = format!("{:.1}", speed.ratio)
                            )
                        },
                    )
                },
                |cap| t!("shell-chip-fast-forward", speed = cap.to_string()),
            ),
            t!("shell-chip-fast-forward-description"),
            Tone::Primary,
        );
    }
}

fn hacks(out: &mut Vec<Chip>, fired: &[(&str, &str)]) {
    if fired.is_empty() {
        return;
    }
    let names = fired
        .iter()
        .map(|(id, title)| format!("{id} {title}"))
        .collect::<Vec<_>>()
        .join(", ");
    let (label, short) = if fired.len() == 1 {
        (
            t!("shell-chip-accuracy-workaround"),
            t!("shell-chip-accuracy-workaround-short"),
        )
    } else {
        (
            t!("shell-chip-accuracy-workarounds"),
            t!("shell-chip-accuracy-workarounds-short"),
        )
    };
    out.push(Chip {
        kind: Kind::Workarounds,
        // The emulator's approximations (HACK-00xx), never fan ROM hacks.
        short: (label != short).then_some(short),
        label,
        description: t!("shell-chip-accuracy-workarounds-description", names = names),
        tone: Tone::Quiet,
        command: None,
    });
}

fn speed(out: &mut Vec<Chip>, model: &ShellModel<'_>, games: usize) {
    let player = !model.audience.is_developer();
    match (model.game, model.status.speed) {
        // The Player view's idle bar counts the library instead (F3).
        (None, _) if player => chip(
            out,
            Kind::Speed,
            t!("shell-chip-game-count", count = games),
            t!("shell-chip-idle-description"),
            Tone::Quiet,
        ),
        (None, _) => chip(
            out,
            Kind::Speed,
            t!("shell-chip-ready"),
            t!("shell-chip-idle-description"),
            Tone::Quiet,
        ),
        (Some(game), _) if game.paused => {
            chip(
                out,
                Kind::Speed,
                t!("shell-chip-paused"),
                t!("shell-chip-paused-description"),
                Tone::Primary,
            );
        }
        _ if model.status.rewinding => {}
        _ if model.status.waiting => chip(
            out,
            Kind::Speed,
            t!("shell-compare-waiting"),
            t!("shell-chip-waiting-description"),
            Tone::Primary,
        ),
        // Full speed is the healthy reading the Player view leaves out.
        (
            _,
            Some(SpeedReading {
                band: SpeedBand::Full,
                ..
            }),
        ) if player => {}
        (_, Some(SpeedReading { ratio, band })) => {
            let percent = format!("{:.0} %", ratio * 100.);
            let (tone, said) = match band {
                SpeedBand::Full => (Tone::Quiet, "shell-chip-speed-full-description"),
                SpeedBand::Slow => (Tone::Warning, "shell-chip-speed-slow-description"),
            };
            chip(
                out,
                Kind::Speed,
                t!("shell-chip-speed", percent = percent.as_str()),
                t!(said, percent = percent.as_str()),
                tone,
            );
        }
        _ if player => {}
        _ => chip(
            out,
            Kind::Speed,
            t!("shell-chip-speed-measuring"),
            t!("shell-chip-speed-measuring-description"),
            Tone::Quiet,
        ),
    }
}

fn audio(out: &mut Vec<Chip>, audio: AudioState, rewinding: bool, player: bool) {
    let (label, said, tone) = match (audio.band, audio.muted) {
        (AudioBand::Muted, _) => (
            "shell-chip-audio-muted",
            "shell-chip-audio-off-description",
            Tone::Error,
        ),
        (AudioBand::OtherScreen, _) => (
            "shell-chip-audio-muted",
            "shell-chip-audio-other-screen-description",
            Tone::Quiet,
        ),
        (_, true) if rewinding => (
            "shell-chip-audio-muted",
            "shell-chip-audio-rewind-description",
            Tone::Quiet,
        ),
        (_, true) => (
            "shell-chip-audio-muted",
            "shell-chip-audio-paused-description",
            Tone::Quiet,
        ),
        (AudioBand::PitchChanging, false) => (
            "shell-chip-audio-slowed",
            "shell-chip-audio-slowed-description",
            Tone::Warning,
        ),
        (AudioBand::Recovering, false) => (
            "shell-chip-audio-recovering",
            "shell-chip-audio-recovering-description",
            Tone::Quiet,
        ),
        (AudioBand::SpeedingUp, false) => (
            "shell-chip-audio-sped-up",
            "shell-chip-audio-sped-up-description",
            Tone::Quiet,
        ),
        (AudioBand::Dynamic, false) => (
            "shell-chip-audio-on",
            "shell-chip-audio-on-description",
            Tone::Quiet,
        ),
    };
    // Muted playback is an Error tone and stays. The quiet readings
    // (audio on, silent while paused or rewinding, settling) are what the
    // other chips already say, so the Player view leaves them out.
    if player && matches!(tone, Tone::Quiet) {
        return;
    }
    chip(out, Kind::Audio, t!(label), t!(said), tone);
}

/// What a chip tells, the least important first. This is the order in which
/// chips leave a bar that is too narrow for all of them ([`row`]).
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum Kind {
    Video,
    AudioMix,
    Slot,
    HostedCore,
    Board,
    Workarounds,
    Achievements,
    Integrity,
    Media,
    Panel,
    Rewind,
    Audio,
    Debugger,
    Shader,
    Movie,
    /// What the host does beside the game: a scan or a launch.
    Host,
    FastForward,
    Speed,
    /// The buttons of the case that start a game.
    Start,
    Saves,
    /// Stands for the chips that left. It never leaves itself.
    More,
}

pub(super) struct Chip {
    kind: Kind,
    label: String,
    short: Option<String>,
    description: String,
    tone: Tone,
    command: Option<super::ShellCommand>,
}

impl Chip {
    /// The chip with the lowest value leaves a narrow bar first. A warning
    /// stays longer than every healthy reading, so that no degraded mode
    /// hides behind one.
    const fn importance(&self) -> (u8, Kind) {
        let severity = match self.tone {
            Tone::Quiet | Tone::Primary => 0,
            Tone::Warning => 1,
            Tone::Error => 2,
        };
        (severity, self.kind)
    }

    /// What hovering the chip says. Pointer users have no screen reader to
    /// read the description, so the tooltip carries it (#218). A chip
    /// drawn with its short text also names its full label first. Nothing
    /// is shown when the tooltip would only repeat the visible text.
    fn hover_text(&self) -> Option<String> {
        let same = self.description == self.label;
        match (&self.short, same) {
            (Some(_), true) => Some(self.label.clone()),
            (Some(_), false) => Some(format!("{}\n{}", self.label, self.description)),
            (None, true) => None,
            (None, false) => Some(self.description.clone()),
        }
    }
}

/// Mounted disc and MD+ pack chips; MD+ warnings use the warning tone.
fn media_chips(out: &mut Vec<Chip>, status: &ShellStatus<'_>) {
    if let Some(disc) = status.cd {
        let label = match disc.tray {
            Some((true, _, _)) if disc.kind == DiscKind::Fds => t!("shell-chip-disk-ejected"),
            Some((true, _, _)) => t!("shell-chip-tray-open"),
            Some((false, count, index)) if disc.kind != DiscKind::Fds && count == index => {
                t!("shell-menu-no-disc")
            }
            Some((false, _, index)) if matches!(disc.kind, DiscKind::MegaLd | DiscKind::Fds) => {
                disc.titles
                    .get(index as usize)
                    .unwrap_or(&disc.short)
                    .clone()
            }
            Some((false, count, index)) if count > 1 => {
                t!("shell-menu-disc-number", number = index + 1)
            }
            _ => disc.short.clone(),
        };
        chip(out, Kind::Media, label, &disc.detail, Tone::Primary);
        if disc.video_fault {
            chip(
                out,
                Kind::Media,
                t!("shell-chip-laserdisc-video"),
                t!("shell-chip-laserdisc-video-description"),
                Tone::Warning,
            );
        }
    }
    if let Some((reading, warning)) = status.mdplus {
        let tone = if warning {
            Tone::Warning
        } else {
            Tone::Primary
        };
        chip(out, Kind::Media, &reading.short, &reading.detail, tone);
    }
}

fn scan_chip(scan: &str) -> Chip {
    Chip {
        kind: Kind::Host,
        label: scan.into(),
        short: None,
        description: scan.into(),
        tone: Tone::Primary,
        command: None,
    }
}

fn chip(
    out: &mut Vec<Chip>,
    kind: Kind,
    label: impl Into<String>,
    description: impl Into<String>,
    tone: Tone,
) {
    out.push(Chip {
        kind,
        label: label.into(),
        short: None,
        description: description.into(),
        tone,
        command: None,
    });
}

/// The chips laid out for `width`. Short of room, quiet readings take their
/// short text and then every chip loses padding. The result can still be too
/// wide.
fn place(ui: &Ui, chips: Vec<Chip>, width: f32) -> Vec<Placed> {
    let mut placed: Vec<_> = chips
        .into_iter()
        .map(|chip| Placed::new(ui, chip))
        .collect();
    if needed(ui, &placed) > width {
        // Preserve the text size, row height and all warnings. Only shorten
        // quiet readings, keeping full names for tooltips and screen readers.
        for item in &mut placed {
            if let Some(text) = &item.chip.short {
                item.laid = design::Chip::new(text, item.chip.tone.design()).layout(ui.painter());
            }
        }
        if needed(ui, &placed) > width {
            for item in &mut placed {
                item.laid.tighten();
            }
        }
    } else {
        for item in &mut placed {
            item.chip.short = None;
        }
    }
    placed
}

/// The width of the chips side by side.
fn needed(ui: &Ui, items: &[Placed]) -> f32 {
    let gap = ui.spacing().item_spacing.x;
    items
        .iter()
        .map(|item| item.laid.size().x + gap)
        .sum::<f32>()
        - gap
}

/// The chips that fit in one row of `width`, for a bar that cannot grow: the
/// bar of one of two machines. The least important chips leave first
/// ([`Chip::importance`]). A last chip counts them, and its tooltip lists them.
pub(super) fn row(ui: &Ui, chips: Vec<Chip>, width: f32) -> Vec<Placed> {
    let mut placed = place(ui, chips, width);
    // The chips that left, with their place in the bar.
    let mut left: Vec<(usize, Chip)> = Vec::new();
    let mut order: Vec<usize> = (0..placed.len()).collect();
    while needed(ui, &placed) > width {
        placed.truncate(order.len());
        // Of equals, the one further right.
        let Some(at) = (0..placed.len())
            .rev()
            .min_by_key(|&index| placed[index].chip.importance())
        else {
            // Not even the count fits.
            return Vec::new();
        };
        left.push((order.remove(at), placed.remove(at).chip));
        left.sort_by_key(|(index, _)| *index);
        let mut more = Placed::new(ui, more_chip(&left));
        more.laid.tighten();
        placed.push(more);
    }
    placed
}

/// The chip that stands for those that left a narrow bar.
fn more_chip(left: &[(usize, Chip)]) -> Chip {
    let list: Vec<_> = left
        .iter()
        .map(|(_, chip)| {
            if chip.description == chip.label {
                chip.label.clone()
            } else {
                format!("{} — {}", chip.label, chip.description)
            }
        })
        .collect();
    let worst = left
        .iter()
        .map(|(_, chip)| chip)
        .max_by_key(|chip| chip.importance());
    Chip {
        kind: Kind::More,
        label: t!("shell-chip-more", count = left.len()),
        short: None,
        description: list.join("\n"),
        tone: worst.map_or(Tone::Quiet, |chip| chip.tone),
        command: None,
    }
}

/// The height of a bar with one row of chips.
pub(super) fn row_height(panel: egui::Margin) -> f32 {
    design::size::CHIP + panel.sum().y
}

/// The chips broken into lines that fit in `width`, and the bar's height
/// with the panel's margins. A chip that does not fit starts another line
/// rather than going off the edge, where a degraded mode would be hidden
/// (section 6). A panel sizes itself from the previous pass, and
/// `horizontal_wrapped` does not wrap a framed chip, so the shell lays the
/// lines out here and gives the panel their height in the same pass.
#[allow(clippy::cast_precision_loss)]
pub(super) fn lines(
    ui: &Ui,
    chips: Vec<Chip>,
    width: f32,
    panel: egui::Margin,
) -> (Vec<Vec<Placed>>, f32) {
    let spacing = ui.spacing().item_spacing;
    let width = width - panel.sum().x;
    let placed = place(ui, chips, width);
    let mut lines: Vec<Vec<Placed>> = Vec::new();
    let (mut used, mut tallest) = (0_f32, 0_f32);
    for placed in placed {
        let size = placed.laid.size();
        tallest = tallest.max(size.y);
        match lines.last_mut() {
            Some(line) if used + spacing.x + size.x <= width => {
                used += spacing.x + size.x;
                line.push(placed);
            }
            _ => {
                used = size.x;
                lines.push(vec![placed]);
            }
        }
    }
    let count = lines.len().max(1) as f32;
    let height = count * tallest + (count - 1.) * spacing.y + panel.sum().y;
    (lines, height)
}

/// A chip with its text laid out for the line it was placed on.
pub(super) struct Placed {
    chip: Chip,
    laid: design::LaidChip,
}

impl Placed {
    fn new(ui: &Ui, chip: Chip) -> Self {
        let laid = design::Chip::new(&chip.label, chip.tone.design()).layout(ui.painter());
        Self { chip, laid }
    }
}

pub(super) fn show(ui: &mut Ui, lines: Vec<Vec<Placed>>) -> Vec<super::ShellCommand> {
    let mut commands = Vec::new();
    for line in lines {
        ui.horizontal(|ui| {
            for Placed { chip, laid } in line {
                let mut label = if chip.command.is_some() {
                    laid.show_button(ui, &chip.label)
                } else {
                    laid.show(ui, &chip.label)
                };
                if let Some(text) = chip.hover_text() {
                    label = label.on_hover_text(text);
                }
                ui.ctx().accesskit_node_builder(label.id, |node| {
                    node.set_description(chip.description);
                });
                if label.clicked()
                    && let Some(command) = chip.command
                {
                    commands.push(command);
                }
            }
        });
    }
    commands
}

#[cfg(test)]
mod mdplus_tests {
    use super::*;
    #[test]
    fn closed_empty_tray_overrides_the_original_disc_title() {
        let disc = DiscReading {
            kind: DiscKind::MegaCd,
            video_fault: false,
            tray: Some((false, 2, 2)),
            titles: vec!["Game".into()],
            short: "Game".into(),
            detail: "Set".into(),
        };
        let mut result = Vec::new();
        media_chips(
            &mut result,
            &ShellStatus {
                cd: Some(&disc),
                ..ShellStatus::default()
            },
        );
        assert_eq!(result[0].label, "No disc");
    }

    #[test]
    fn fds_disk_chip_shows_selected_side_and_ejected_state() {
        let mut disc = DiscReading {
            kind: DiscKind::Fds,
            video_fault: false,
            tray: Some((false, 2, 0)),
            titles: vec!["Side A".into(), "Side B".into()],
            short: "Side A".into(),
            detail: "Famicom Disk System".into(),
        };
        let mut chips = Vec::new();
        media_chips(
            &mut chips,
            &ShellStatus {
                cd: Some(&disc),
                ..ShellStatus::default()
            },
        );
        assert_eq!(chips[0].label, "Side A");

        disc.tray = Some((false, 2, 1));
        chips.clear();
        media_chips(
            &mut chips,
            &ShellStatus {
                cd: Some(&disc),
                ..ShellStatus::default()
            },
        );
        assert_eq!(chips[0].label, "Side B");

        disc.tray = Some((true, 2, 1));
        chips.clear();
        media_chips(
            &mut chips,
            &ShellStatus {
                cd: Some(&disc),
                ..ShellStatus::default()
            },
        );
        assert_eq!(chips[0].label, "Disk ejected");
    }

    #[test]
    fn mdplus_chip_uses_warning_tone_and_preserves_the_plain_reason() {
        let reading = DiscReading {
            kind: DiscKind::MegaCd,
            video_fault: false,
            tray: None,
            titles: Vec::new(),
            short: "MD+ · MegaSD 1.04".into(),
            detail: "track.wav is missing.".into(),
        };
        for warning in [false, true] {
            let model = ShellModel {
                status: ShellStatus {
                    mdplus: Some((&reading, warning)),
                    ..ShellStatus::default()
                },
                ..ShellModel::default()
            };
            let chip = chips(&model, SlotNumber::default(), None, None, 0).remove(0);
            assert_eq!(chip.label, reading.short);
            assert_eq!(chip.description, reading.detail);
            assert_eq!(matches!(chip.tone, Tone::Warning), warning);
        }
    }

    #[test]
    fn a_movie_chip_names_its_turn_and_warns_of_what_weakens_the_movie() {
        let plain = MovieReading {
            mode: MovieMode::Recording,
            turn: 42,
            end: 99,
            rerecords: 3,
            tainted: false,
            unchecked: false,
            diverged: false,
        };
        for mode in [MovieMode::Recording, MovieMode::Playing] {
            let chip = movie_chip(MovieReading { mode, ..plain });
            assert!(chip.label.contains("42"));
            assert!(chip.description.contains('3'));
            assert!(matches!(chip.tone, Tone::Primary));
            assert_eq!(chip.command, Some(super::super::ShellCommand::ToggleMovie));
        }
        let mode = MovieMode::Ended;
        let chip = movie_chip(MovieReading { mode, ..plain });
        assert!(chip.description.contains("99"));
        for weak in [
            MovieReading {
                tainted: true,
                ..plain
            },
            MovieReading {
                unchecked: true,
                ..plain
            },
            MovieReading {
                diverged: true,
                unchecked: true,
                ..plain
            },
        ] {
            assert!(matches!(movie_chip(weak).tone, Tone::Warning));
        }
    }
}

#[cfg(test)]
mod hover_tests {
    use super::*;
    use egui::{Context, Event, Pos2, RawInput, Rect, accesskit};

    #[test]
    fn odyssey_board_and_rifle_help_follow_the_interface_language() {
        for language in top_i18n::installed() {
            let locale = top_i18n::LocaleSnapshot::for_tag(language.tag);
            for (run, rifle) in [("blak-1", false), ("blak-2", true), ("bk12", true)] {
                let board = BoardReading {
                    short: "diagnostic label",
                    full: "diagnostic detail",
                    source: BoardSource::Odyssey { run, rifle },
                    console: None,
                    tape: None,
                    pocket: false,
                    neogeo: None,
                };
                let chip = top_i18n::with_locale(&locale, || board_chip(&board));
                let label = locale.t(&format!("option-odyssey-run-{run}"));
                assert_eq!(chip.short.as_deref(), Some(label.as_str()));
                assert!(chip.label.contains(&locale.t("shell-board-source-odyssey")));
                let help = locale.t("shell-board-source-odyssey-description");
                assert!(chip.description.contains(&help));
                let aim = locale.t("shell-odyssey-rifle");
                assert_eq!(chip.description.contains(&aim), rifle);
            }
        }
    }

    fn hacks_chip() -> Chip {
        let mut out = Vec::new();
        hacks(&mut out, &[("H-001", "First"), ("H-002", "Second")]);
        out.remove(0)
    }

    #[test]
    fn hover_text_carries_the_description_and_the_hidden_full_label() {
        let mut chip = hacks_chip();
        chip.short = None;
        let hover = chip.hover_text().unwrap();
        assert_eq!(hover, chip.description);
        assert!(hover.contains("H-001 First, H-002 Second"));

        chip.short = Some("H".into());
        assert_eq!(
            chip.hover_text().unwrap(),
            format!("Accuracy workarounds\n{}", chip.description)
        );

        let scan = scan_chip("Scanning 3 of 9");
        assert_eq!(scan.hover_text(), None);
        let shortened = Chip {
            short: Some("Scan".into()),
            ..scan_chip("Scanning 3 of 9")
        };
        assert_eq!(shortened.hover_text().as_deref(), Some("Scanning 3 of 9"));
    }

    /// Runs one headless pass of the status bar and returns its tree.
    fn pass(ctx: &Context, time: f64, events: Vec<Event>) -> accesskit::TreeUpdate {
        let mut output = ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(800., 200.))),
                time: Some(time),
                focused: true,
                events,
                ..RawInput::default()
            },
            |ui| {
                let (lines, _) = lines(ui, vec![hacks_chip()], 800., egui::Margin::ZERO);
                let _ = show(ui, lines);
            },
        );
        output.textures_delta.clear();
        output.platform_output.accesskit_update.unwrap()
    }

    #[test]
    fn hovering_a_chip_shows_its_description_and_keeps_it_for_screen_readers() {
        let ctx = Context::default();
        crate::install_fonts(&ctx);
        ctx.enable_accesskit();
        let description = hacks_chip().description;
        let first = pass(&ctx, 0., Vec::new());
        let (_, node) = first
            .nodes
            .iter()
            .find(|(_, node)| node.label().or(node.value()) == Some("Accuracy workarounds"))
            .expect("the chip is in the tree");
        assert_eq!(node.description(), Some(description.as_str()));
        let r = node.bounds().unwrap();
        #[allow(clippy::cast_possible_truncation)]
        let centre = Pos2::new(
            f64::midpoint(r.x0, r.x1) as f32,
            f64::midpoint(r.y0, r.y1) as f32,
        );
        let says = |tree: &accesskit::TreeUpdate| {
            tree.nodes
                .iter()
                .any(|(_, node)| node.label().or(node.value()) == Some(description.as_str()))
        };
        assert!(!says(&first), "no tooltip before hovering");
        let mut tree = pass(&ctx, 0.1, vec![Event::PointerMoved(centre)]);
        for frame in 2..20 {
            if says(&tree) {
                break;
            }
            tree = pass(&ctx, f64::from(frame) * 0.1, Vec::new());
        }
        assert!(says(&tree), "hovering shows the description as a tooltip");
    }
}

#[cfg(test)]
mod achievements_status_tests {
    use super::*;
    use crate::achievements::{AchievementsState, StatusPill};
    use egui::{Context, Event, PointerButton, Pos2, RawInput, Rect};

    #[test]
    fn achievements_pill_covers_all_states_and_emits_open_command() {
        let states = [
            (AchievementsState::SignedOut, "RA: Signed out"),
            (AchievementsState::Connecting, "RA: Connecting"),
            (AchievementsState::Softcore, "RA: Softcore"),
            (AchievementsState::Hardcore, "RA: Hardcore"),
            (AchievementsState::Ineligible, "RA: Ineligible"),
            (AchievementsState::Offline, "RA: Offline"),
        ];
        for (state, expected) in states {
            let pill_reading = StatusPill {
                state,
                rich_presence: None,
                detail: None,
            };
            let model = ShellModel {
                status: ShellStatus {
                    achievements: Some(&pill_reading),
                    ..ShellStatus::default()
                },
                ..ShellModel::default()
            };
            let found = chips(&model, SlotNumber::default(), None, None, 0);
            let pill = found
                .iter()
                .find(|chip| chip.command == Some(super::super::ShellCommand::OpenAchievements))
                .expect("achievements pill present");
            assert_eq!(pill.label, expected);
        }

        let ctx = Context::default();
        crate::install_fonts(&ctx);
        ctx.enable_accesskit();

        let pill = achievements_chip(&StatusPill {
            state: AchievementsState::Hardcore,
            rich_presence: Some("Zone 1"),
            detail: None,
        });
        let run = |events: Vec<Event>| {
            let mut emitted = Vec::new();
            let mut output = ctx.run_ui(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(800., 200.))),
                    focused: true,
                    events,
                    ..RawInput::default()
                },
                |ui| {
                    let chip_copy = Chip {
                        kind: pill.kind,
                        label: pill.label.clone(),
                        short: pill.short.clone(),
                        description: pill.description.clone(),
                        tone: pill.tone,
                        command: pill.command,
                    };
                    let (laid, _) = lines(ui, vec![chip_copy], 800., egui::Margin::ZERO);
                    emitted = show(ui, laid);
                },
            );
            output.textures_delta.clear();
            (emitted, output.platform_output.accesskit_update.unwrap())
        };

        let (_, first) = run(Vec::new());
        let (_, node) = first
            .nodes
            .iter()
            .find(|(_, node)| node.label() == Some("RA: Hardcore · Zone 1"))
            .expect("achievements pill button in tree");
        let r = node.bounds().unwrap();
        #[allow(clippy::cast_possible_truncation)]
        let centre = Pos2::new(
            f64::midpoint(r.x0, r.x1) as f32,
            f64::midpoint(r.y0, r.y1) as f32,
        );
        let (commands, _) = run(vec![
            Event::PointerMoved(centre),
            Event::PointerButton {
                pos: centre,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
            Event::PointerButton {
                pos: centre,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
        assert_eq!(commands, vec![super::super::ShellCommand::OpenAchievements]);
    }
}

#[cfg(test)]
mod row_tests {
    use super::*;
    use crate::shell::{Audience, GameId, RunningGame, SLOT_COUNT};
    use egui::{Context, Pos2, RawInput, Rect};

    /// Every kind of healthy reading, and one warning.
    fn busy() -> Vec<Chip> {
        let disc = DiscReading {
            kind: DiscKind::MegaCd,
            video_fault: false,
            tray: None,
            titles: Vec::new(),
            short: "Disc".into(),
            detail: "A synthetic disc".into(),
        };
        let slots = [None; SLOT_COUNT];
        let model = ShellModel {
            audience: Audience::Developer,
            game: Some(RunningGame {
                id: GameId(1),
                paused: false,
                slot_ready: true,
                debug_stop: false,
                slots: &slots,
                video: None,
            }),
            status: ShellStatus {
                cd: Some(&disc),
                speed: Some(SpeedReading {
                    ratio: 1.,
                    band: SpeedBand::Full,
                }),
                rewind_seconds: Some(12.),
                video_backend: Some("OpenGL"),
                audio: Some(AudioState {
                    band: AudioBand::Dynamic,
                    muted: false,
                }),
                debugger_armed: true,
                ..ShellStatus::default()
            },
            ..ShellModel::default()
        };
        chips(&model, SlotNumber::default(), None, None, 0)
    }

    fn with_ui(run: impl FnMut(&mut Ui)) {
        let ctx = Context::default();
        crate::install_fonts(&ctx);
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(2000., 200.))),
            ..RawInput::default()
        };
        ctx.run_ui(input, run).textures_delta.clear();
    }

    #[test]
    fn chips_leave_a_narrow_bar_by_a_fixed_priority() {
        // The bar from left to right, and the order in which it empties. The
        // warning comes last although a healthy debugger chip would not.
        let bar = [
            Kind::Media,
            Kind::Speed,
            Kind::Rewind,
            Kind::Video,
            Kind::Audio,
            Kind::Debugger,
            Kind::Slot,
        ];
        let leaving = [
            Kind::Video,
            Kind::Slot,
            Kind::Media,
            Kind::Rewind,
            Kind::Audio,
            Kind::Speed,
            Kind::Debugger,
        ];
        with_ui(|ui| {
            let kinds = |row: &[Placed]| -> Vec<Kind> {
                row.iter().map(|placed| placed.chip.kind).collect()
            };
            let all = row(ui, busy(), 2000.);
            assert_eq!(kinds(&all), bar);
            let mut seen = vec![0];
            for width in (0_u16..700).rev() {
                let width = f32::from(width);
                let placed = row(ui, busy(), width);
                assert!(needed(ui, &placed) <= width.max(0.), "cut at {width}");
                if placed.is_empty() {
                    break;
                }
                let gone = placed
                    .iter()
                    .find(|placed| placed.chip.kind == Kind::More)
                    .map_or(0, |_| bar.len() + 1 - placed.len());
                let mut expected: Vec<_> = bar
                    .into_iter()
                    .filter(|kind| !leaving[..gone].contains(kind))
                    .collect();
                if gone > 0 {
                    expected.push(Kind::More);
                    let more = placed.last().expect("the count");
                    assert_eq!(more.chip.label, format!("+{gone}"));
                    assert_eq!(more.chip.description.lines().count(), gone);
                }
                assert_eq!(kinds(&placed), expected, "at {width}");
                if seen.last() != Some(&gone) {
                    seen.push(gone);
                }
            }
            assert_eq!(seen.last(), Some(&bar.len()), "{seen:?}");
        });
    }

    #[test]
    fn the_count_lists_the_chips_that_left_with_what_they_say() {
        let chips = busy();
        let left: Vec<_> = chips.into_iter().enumerate().take(2).collect();
        let more = more_chip(&left);
        let list: Vec<_> = more.description.lines().collect();
        assert_eq!(list[0], "Disc — A synthetic disc");
        assert!(list[1].starts_with("Speed 100 % — "), "{list:?}");
        assert_eq!(more.hover_text().as_deref(), Some(&*more.description));
    }
}
