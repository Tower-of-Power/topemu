// SPDX-License-Identifier: MPL-2.0
use egui::Ui;
use top_i18n::t;

use super::{ShellModel, SlotNumber};
use crate::design;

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
}

#[derive(Clone, Copy, Debug)]
pub struct AudioState {
    pub band: AudioBand,
    /// Playback may be silent during pause or priming in any band.
    pub muted: bool,
}

#[derive(Clone, Copy, Debug, Default)]
#[allow(clippy::struct_excessive_bools)] // Independent indicators can appear together.
pub struct ShellStatus<'a> {
    pub loose_cartridge: bool,
    pub no_disc: bool,
    pub can_link_gg: bool,
    pub mars_view: Option<top_host_api::S32xView>,
    pub linked_gg: Option<super::GgPresentation>,
    pub sms_vdp: bool,
    pub cd: Option<&'a DiscReading>,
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
    /// Outer option is active, inner option is the configured cap.
    pub fast_forward: Option<Option<u32>>,
    /// The current answer from the session's debugger probe.
    pub debugger_armed: bool,
    /// IDs and registry titles of hacks reached since the game started or reset.
    pub fired_hacks: &'a [(&'a str, &'a str)],
    /// The cartridge board the game runs on (Q94).
    pub board: Option<&'a BoardReading<'a>>,
    /// Why the chosen shader preset was turned off, if it was. View has
    /// the command that turns it back on (Q88).
    pub shader_off: Option<&'a str>,
    /// Compact `RetroAchievements` status bar pill reading, if configured.
    pub achievements: Option<&'a crate::achievements::StatusPill<'a>>,
}

impl ShellStatus<'_> {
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
    X32Cd { exact: bool },
    MegaLd,
    NeoGeoCd,
}

impl DiscKind {
    #[must_use]
    pub const fn supports_rewind(self) -> bool {
        !matches!(self, Self::MegaCd | Self::X32Cd { .. })
    }

    pub(super) const fn debugger_notice(self) -> Option<&'static str> {
        match self {
            Self::MegaCd => Some("Rewind, run-ahead and debugger unavailable."),
            Self::X32Cd { exact: true } => Some("Rewind and run-ahead unavailable."),
            Self::X32Cd { exact: false } => Some("The 32X CD debugger requires Exact."),
            Self::MegaLd => Some("Mega LD debugger unavailable."),
            Self::NeoGeoCd => None,
        }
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
    /// The Atari 2600's console switches, while one is running. They sit here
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
    /// An Atari 2600 scheme named by the file's suffix.
    FileName,
    /// An Atari 2600 scheme read from the image itself.
    Detected,
}

impl BoardSource {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::CartridgeFiles => "Cartridge files",
            Self::Linear => "Plain linear",
            Self::Header => "Inferred from header",
            Self::Unverified => "Unverified",
            Self::SaveDisabled => "Saves disabled",
            Self::Exception => "Known exception",
            Self::Revision => "Verified revision",
            Self::Explicit | Self::Converter => "Explicit",
            Self::Catalogue => "Catalogue",
            Self::FileName => "File name",
            Self::Detected => "Detected",
        }
    }

    const fn description(self) -> &'static str {
        match self {
            Self::CartridgeFiles => "identified from cartridge configuration files",
            Self::Linear => "plain linear board",
            Self::Header => "inferred from the cartridge's header",
            Self::Unverified => "unverified board, using the ordinary header rules",
            Self::SaveDisabled => "save hardware unknown — saves disabled",
            Self::Exception => "matched a known board exception",
            Self::Revision => "matched a verified board revision",
            Self::Explicit | Self::Converter => "chosen in this game's settings",
            Self::Catalogue => "named by the cartridge catalogue",
            Self::FileName => "named by the file name",
            Self::Detected => "read from the cartridge image",
        }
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
        .chain(launching.map(launching_chip))
        .collect();
    {
        let out = &mut out;
        media_chips(out, &status);
        // "Ready" would contradict a launch in progress.
        if (scan.is_none() || model.game.is_some()) && (launching.is_none() || model.game.is_some())
        {
            speed(out, model, games);
        }
        playback(out, model);
        video(out, &status, player);
        if let Some(audio) = status.audio {
            self::audio(out, audio, status.rewinding, player);
        }
        if status.save_failures > 0 {
            let count = status.save_failures;
            let (label, said) = if count == 1 {
                (
                    "Save RAM: 1 failed write".to_owned(),
                    "The last write of save RAM failed. It will be retried.".to_owned(),
                )
            } else {
                (
                    format!("Save RAM: {count} failed writes"),
                    format!("The last {count} writes of save RAM failed. They will be retried."),
                )
            };
            chip(out, label, said, Tone::Error);
        }
        if let Some(reason) = status.shader_off {
            chip(
                out,
                "Shader off",
                format!("{reason} View, Turn the shader back on, tries it again."),
                Tone::Warning,
            );
        }
        if status.audio_enhanced {
            chip(
                out,
                "Audio mix",
                "An alternate mix profile or source mute is active.",
                Tone::Primary,
            );
        }
        if status.integrity {
            chip(
                out,
                "Integrity mode",
                "Loads, rewind and hack changes are refused.",
                Tone::Primary,
            );
        }
        debug_status(out, model);
        hacks(out, status.fired_hacks);
        if model.game.is_some() && !player {
            chip(
                out,
                format!("Slot {}", slot.get()),
                "The selected save slot.",
                Tone::Quiet,
            );
        }
        // The Player view shows a board only when it is in doubt.
        if let Some(board) = status.board.filter(|board| {
            model.game.is_some() && (!player || matches!(board.source.tone(), Tone::Warning))
        }) {
            out.push(board_chip(board));
        }
        if let Some(pill) = status.achievements {
            out.push(achievements_chip(pill));
        }
    }
    out
}

fn achievements_chip(pill: &crate::achievements::StatusPill<'_>) -> Chip {
    let label = pill.pill_text();
    let short = (label != pill.state.pill_label()).then(|| pill.state.pill_label().to_owned());
    Chip {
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
                format!("Video {backend} (fallback)"),
                format!("The preferred video backend failed. Drawing with {backend}."),
                Tone::Warning,
            );
        } else if !player {
            out.push(Chip {
                label: format!("Video {backend}"),
                short: Some(backend.to_owned()),
                description: format!("Drawing with {backend}."),
                tone: Tone::Quiet,
                command: None,
            });
        }
    }
}

fn launching_chip(launching: &super::Launching) -> Chip {
    Chip {
        label: super::launching_label(launching),
        short: None,
        description: format!(
            "TopEmu is preparing {}. It starts as soon as it is ready, \
             or a dialog says why it could not.",
            launching.title
        ),
        tone: Tone::Primary,
        command: None,
    }
}

fn board_chip(board: &BoardReading<'_>) -> Chip {
    let tone = board.source.tone();
    let converter = board.source == BoardSource::Converter;
    // An Atari 2600 cartridge has a bank-switching scheme, not a board, and
    // its reading already says where the scheme came from.
    let scheme = board.console.is_some();
    Chip {
        label: if converter {
            board.short.to_owned()
        } else if scheme {
            format!("Scheme {} · {}", board.short, board.source.label())
        } else {
            format!("Board {} · {}", board.short, board.source.label())
        },
        short: matches!(tone, Tone::Quiet).then(|| board.short.to_owned()),
        description: if converter || scheme {
            board.full.to_owned()
        } else {
            format!(
                "Cartridge board: {}, {}.",
                board.full,
                board.source.description()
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
            "Debug-modified",
            "External debug edits have changed this session.",
            Tone::Warning,
        );
    }
    if model.status.debugger_armed {
        chip(
            out,
            "DBG",
            "The debugger is armed: a breakpoint or a step can stop the game.",
            Tone::Warning,
        );
    }
}

fn playback(out: &mut Vec<Chip>, model: &ShellModel<'_>) {
    let status = model.status;
    // The Player view shows the history only while rewinding, or when the
    // RAM budget has cut it short.
    if let Some(seconds) = status.rewind_seconds.filter(|_| {
        model.audience.is_developer() || status.rewinding || status.rewind_memory_limited
    }) {
        let verb = if status.rewinding {
            "Rewinding"
        } else {
            "Rewind"
        };
        let limited = status.rewind_memory_limited;
        chip(
            out,
            format!(
                "{verb} {seconds:.1} s{}",
                if limited { " · RAM limit" } else { "" }
            ),
            if limited {
                "The rewind RAM budget has shortened the available history."
            } else {
                "Rewind time remaining."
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
            cap.map_or_else(
                || {
                    status.speed.filter(|speed| speed.ratio > 0.0).map_or_else(
                        || "FF Unlimited".into(),
                        |speed| format!("FF ×{:.1}", speed.ratio),
                    )
                },
                |cap| format!("FF ×{cap}"),
            ),
            "Fast-forward is on.",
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
    chip(
        out,
        // The emulator's approximations (HACK-00xx), never fan ROM hacks.
        if fired.len() == 1 {
            t!("shell-chip-accuracy-workaround")
        } else {
            t!("shell-chip-accuracy-workarounds")
        },
        format!(
            "The emulator used approximations for behavior that still needs to be measured on real hardware. {names}."
        ),
        Tone::Quiet,
    );
}

fn speed(out: &mut Vec<Chip>, model: &ShellModel<'_>, games: usize) {
    let player = !model.audience.is_developer();
    match (model.game, model.status.speed) {
        // The Player view's idle bar counts the library instead (F3).
        (None, _) if player => chip(
            out,
            t!("shell-chip-game-count", count = games),
            "No game is running.",
            Tone::Quiet,
        ),
        (None, _) => chip(out, "Ready", "No game is running.", Tone::Quiet),
        (Some(game), _) if game.paused => {
            chip(out, "Paused", "The game is paused.", Tone::Primary);
        }
        _ if model.status.rewinding => {}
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
                SpeedBand::Full => (Tone::Quiet, "full speed"),
                SpeedBand::Slow => (Tone::Warning, "below full speed"),
            };
            chip(
                out,
                format!("Speed {percent}"),
                format!("Running at {percent}, {said}."),
                tone,
            );
        }
        _ if player => {}
        _ => chip(out, "Speed …", "Measuring the speed.", Tone::Quiet),
    }
}

fn audio(out: &mut Vec<Chip>, audio: AudioState, rewinding: bool, player: bool) {
    let (label, said, tone) = match (audio.band, audio.muted) {
        (AudioBand::Muted, _) => ("Audio muted", "Audio playback is off.", Tone::Error),
        (_, true) if rewinding => ("Audio muted", "Audio is silent during rewind.", Tone::Quiet),
        (_, true) => (
            "Audio muted",
            "Audio is silent while paused or starting.",
            Tone::Quiet,
        ),
        (AudioBand::PitchChanging, false) => (
            "Audio slowed",
            "Audio is slowed to match, so it sounds lower.",
            Tone::Warning,
        ),
        (AudioBand::Recovering, false) => (
            "Audio recovering",
            "Game speed is back in range. Audio is settling.",
            Tone::Quiet,
        ),
        (AudioBand::SpeedingUp, false) => (
            "Audio sped up",
            "Audio runs faster with the game, so it sounds higher.",
            Tone::Quiet,
        ),
        (AudioBand::Dynamic, false) => ("Audio on", "Audio is playing.", Tone::Quiet),
    };
    // Muted playback is an Error tone and stays. The quiet readings
    // (audio on, silent while paused or rewinding, settling) are what the
    // other chips already say, so the Player view leaves them out.
    if player && matches!(tone, Tone::Quiet) {
        return;
    }
    chip(out, label, said, tone);
}

pub(super) struct Chip {
    label: String,
    short: Option<String>,
    description: String,
    tone: Tone,
    command: Option<super::ShellCommand>,
}

impl Chip {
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
            Some((true, _, _)) => "Tray open".into(),
            Some((false, count, index)) if count == index => "No disc".into(),
            Some((false, _, index)) if disc.kind == DiscKind::MegaLd => disc
                .titles
                .get(index as usize)
                .unwrap_or(&disc.short)
                .clone(),
            Some((false, count, index)) if count > 1 => format!("Disc {}", index + 1),
            _ => disc.short.clone(),
        };
        chip(out, label, &disc.detail, Tone::Primary);
        if disc.video_fault {
            chip(
                out,
                "LaserDisc video unavailable",
                "The requested LaserDisc picture could not be decoded.",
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
        chip(out, &reading.short, &reading.detail, tone);
    }
}

fn scan_chip(scan: &str) -> Chip {
    Chip {
        label: scan.into(),
        short: None,
        description: scan.into(),
        tone: Tone::Primary,
        command: None,
    }
}

fn chip(out: &mut Vec<Chip>, label: impl Into<String>, description: impl Into<String>, tone: Tone) {
    out.push(Chip {
        label: label.into(),
        short: None,
        description: description.into(),
        tone,
        command: None,
    });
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
    let mut placed: Vec<_> = chips
        .into_iter()
        .map(|chip| {
            let laid = design::Chip::new(&chip.label, chip.tone.design()).layout(ui.painter());
            Placed { chip, laid }
        })
        .collect();
    let needed = |items: &[Placed]| {
        items
            .iter()
            .map(|item| item.laid.size().x + spacing.x)
            .sum::<f32>()
            - spacing.x
    };
    if needed(&placed) > width {
        // Preserve the text size, row height and all warnings. Only shorten
        // quiet readings, keeping full names for tooltips and screen readers.
        for item in &mut placed {
            if let Some(text) = &item.chip.short {
                item.laid = design::Chip::new(text, item.chip.tone.design()).layout(ui.painter());
            }
        }
        if needed(&placed) > width {
            for item in &mut placed {
                item.laid.tighten();
            }
        }
    } else {
        for item in &mut placed {
            item.chip.short = None;
        }
    }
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
}

#[cfg(test)]
mod hover_tests {
    use super::*;
    use egui::{Context, Event, Pos2, RawInput, Rect, accesskit};

    fn hacks_chip() -> Chip {
        let mut out = Vec::new();
        hacks(&mut out, &[("H-001", "First"), ("H-002", "Second")]);
        out.remove(0)
    }

    #[test]
    fn hover_text_carries_the_description_and_the_hidden_full_label() {
        let mut chip = hacks_chip();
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
