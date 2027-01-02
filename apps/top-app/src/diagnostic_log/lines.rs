// SPDX-License-Identifier: MPL-2.0
//! What the commands to the running game and its answers say, for the log of
//! the game and for the console window.

use top_activity::{Area, Level};
use top_host_api::HostEventKind;
use top_runtime::{Command, Discontinuity, Event};

use super::Log;

/// One line, and where the console window files it.
#[derive(Debug)]
pub(super) struct Line {
    level: Level,
    /// `None` for what the console window gets from somewhere else.
    area: Option<Area>,
    text: String,
}

impl Line {
    fn new(level: Level, area: Area, text: String) -> Self {
        Self {
            level,
            area: Some(area),
            text,
        }
    }

    fn write(&self, log: Option<&Log>) {
        let text = &self.text;
        if let Some(area) = self.area {
            top_activity::report(self.level, area, format_args!("{text}"));
        }
        if let Some(log) = log {
            log.detail(format_args!("{text}"));
        }
    }
}

/// Write what `command` asks of the game.
pub(crate) fn sent(log: Option<&Log>, tag: u64, command: &Command) {
    if (log.is_some() || top_activity::enabled())
        && let Some(line) = of_command(tag, command)
    {
        line.write(log);
    }
}

/// Write what the game answered or reported.
pub(crate) fn received(log: Option<&Log>, event: &Event) {
    if (log.is_some() || top_activity::enabled())
        && let Some(line) = of_event(event)
    {
        line.write(log);
    }
}

/// Only what a player or a setting does now and then: commands that go out
/// with every field say nothing.
fn of_command(tag: u64, command: &Command) -> Option<Line> {
    let (level, area, text) = match command {
        Command::Input(event) => {
            let level = match &event.kind {
                HostEventKind::Option { .. } => Level::Debug,
                HostEventKind::Reset(_)
                | HostEventKind::DiscIndex(_)
                | HostEventKind::DiscEjected(_) => Level::Info,
                _ => return None,
            };
            (level, Area::Game, format!("{:?}", event.kind))
        }
        Command::Save { label } => (Level::Info, Area::States, format!("save state ({label})")),
        Command::Load(_) => (Level::Info, Area::States, "load state".into()),
        Command::UndoLoad => (Level::Info, Area::States, "undo state load".into()),
        Command::Pause
        | Command::UserPause
        | Command::NoticePause
        | Command::Resume
        | Command::FastForward(_)
        | Command::RewindHold(_)
        | Command::SetIntegrityMode(_) => (Level::Info, Area::Game, format!("{command:?}")),
        Command::Rewind { .. } | Command::SetPlayback(_) => {
            (Level::Debug, Area::Game, format!("{command:?}"))
        }
        _ => return None,
    };
    Some(Line::new(level, area, format!("Command {tag}: {text}")))
}

fn of_event(event: &Event) -> Option<Line> {
    let (level, area, text) = match event {
        Event::Command {
            tag,
            result: Err(error),
        } => (
            Level::Warn,
            Area::Game,
            format!("Command {tag} failed: {error:?}"),
        ),
        Event::Stopped(stop) => (
            Level::Info,
            Area::Runtime,
            format!("Stopped at {:?}: {:?}", stop.cut, stop.device_errors),
        ),
        Event::Discontinuity(change) if !matches!(change, Discontinuity::Slip { .. }) => {
            (Level::Debug, Area::Runtime, format!("Runtime: {change:?}"))
        }
        Event::SaveFailed(error) => (Level::Error, Area::States, format!("Save failed: {error}")),
        Event::SaveDetached(notice) => (
            Level::Warn,
            Area::States,
            format!("Save detached: {notice:?}"),
        ),
        Event::ConsoleOff(off) => (Level::Info, Area::Runtime, format!("Console off: {off:?}")),
        Event::RewindCaptureFailed(error) => (
            Level::Warn,
            Area::Runtime,
            format!("Rewind capture failed: {error:?}"),
        ),
        Event::InputFailed(error) => (Level::Warn, Area::Input, format!("Input failed: {error:?}")),
        Event::HardwareFrameUnsupported => (
            Level::Error,
            Area::Video,
            "Runtime stopped: unsupported hardware frame".into(),
        ),
        Event::GuestDiagnostic(diagnostic) => {
            // The desktop says it on the console as well.
            return Some(Line {
                level: Level::Warn,
                area: None,
                text: format!("Guest diagnostic: {diagnostic:?}"),
            });
        }
        Event::Renderer(drawn_by) => (Level::Info, Area::Video, format!("Renderer: {drawn_by:?}")),
        // Its message may contain a private gateway or dial string.
        Event::MegaNetDialFailed(_) => (Level::Warn, Area::Network, "Mega Net: dial failed".into()),
        _ => return None,
    };
    Some(Line::new(level, area, text))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(line: Option<Line>) -> (Level, Option<Area>, String) {
        let line = line.expect("a line");
        (line.level, line.area, line.text)
    }

    #[test]
    fn a_state_command_is_filed_under_the_states() {
        let save = Command::Save {
            label: "Slot 1".into(),
        };
        assert_eq!(
            said(of_command(7, &save)),
            (
                Level::Info,
                Some(Area::States),
                "Command 7: save state (Slot 1)".into()
            )
        );
        // The bytes of the state are never written.
        assert_eq!(
            said(of_command(8, &Command::Load(vec![1, 2, 3]))).2,
            "Command 8: load state"
        );
    }

    #[test]
    fn commands_of_every_field_say_nothing() {
        assert!(of_command(1, &Command::CapturePalettePixels(true)).is_none());
        assert!(of_command(1, &Command::NativeCapture).is_none());
    }

    #[test]
    fn a_failed_save_is_an_error() {
        let failed = Event::SaveFailed(std::io::Error::other("disk full"));
        assert_eq!(
            said(of_event(&failed)),
            (
                Level::Error,
                Some(Area::States),
                "Save failed: disk full".into()
            )
        );
    }

    #[test]
    fn a_failed_dial_keeps_its_message_to_itself() {
        let failed = Event::MegaNetDialFailed("gateway.example 5551234".into());
        assert_eq!(said(of_event(&failed)).2, "Mega Net: dial failed");
    }
}
