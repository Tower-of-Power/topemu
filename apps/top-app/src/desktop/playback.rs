// SPDX-License-Identifier: MPL-2.0
use std::{fmt::Write as _, io};

use top_runtime::{
    Command, FastForwardSpeed, PlaybackConfig, RewindState, Status,
    config::Config,
    input::{self, Control},
};
use top_ui::settings::{PlaybackPage, RewindLine};

use super::Desktop;
use crate::library;

pub(super) const REWIND_ENABLED: &str = "rewind_enabled";
pub(super) const REWIND_SECONDS: &str = "rewind_seconds";
pub(super) const REWIND_MEMORY: &str = "rewind_memory_mib";
pub(super) const REWIND_CONTROLLER: &str = "rewind_controller";
pub(super) const FAST_FORWARD_SPEED: &str = "fast_forward_speed";

pub(super) fn speed(cap: Option<u32>) -> FastForwardSpeed {
    match cap {
        Some(2) => FastForwardSpeed::Double,
        Some(3) => FastForwardSpeed::Triple,
        Some(4) => FastForwardSpeed::Quadruple,
        Some(8) => FastForwardSpeed::Octuple,
        _ => FastForwardSpeed::Unlimited,
    }
}

pub(super) fn config(config: &Config) -> PlaybackConfig {
    let value = |key| config.options.get(key).map(String::as_str);
    PlaybackConfig {
        rewind_enabled: value(REWIND_ENABLED).and_then(|v| v.parse().ok()),
        rewind_seconds: value(REWIND_SECONDS)
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or(PlaybackConfig::default().rewind_seconds)
            .clamp(1, PlaybackConfig::MAX_REWIND_SECONDS),
        rewind_bytes: value(REWIND_MEMORY)
            .and_then(|v| v.parse().ok())
            .filter(|mib| PlaybackConfig::REWIND_MIB.contains(mib))
            .map_or(PlaybackConfig::REWIND_BYTES, |mib| mib << 20),
        fast_forward_speed: speed(value(FAST_FORWARD_SPEED).and_then(|v| v.parse().ok())),
    }
}

/// What the settings page says about the history of the running game.
fn line(config: PlaybackConfig, status: &Status) -> RewindLine {
    match status.rewind_state {
        RewindState::Off | RewindState::Unavailable => RewindLine::Hidden,
        RewindState::OffByDefault => RewindLine::OffByDefault,
        RewindState::StoppedForMemory => RewindLine::StoppedForMemory,
        RewindState::StoppedForTime => RewindLine::StoppedForTime,
        RewindState::On => {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // At most 120.
            let kept = status.rewind_seconds().unwrap_or(0.).clamp(1., 120.) as u32;
            if status.rewind_memory_limited && kept < config.rewind_seconds {
                RewindLine::Short { kept }
            } else {
                RewindLine::Full {
                    used_mib: status.rewind_storage.1.div_ceil(1 << 20),
                }
            }
        }
    }
}

pub(super) fn page<'a>(
    config: PlaybackConfig,
    status: Option<&Status>,
    rewind_controller: Option<&'a str>,
) -> PlaybackPage<'a> {
    let off = status.is_some_and(|status| status.rewind_state == RewindState::OffByDefault);
    PlaybackPage {
        rewind_enabled: config.rewind_enabled.unwrap_or(!off),
        rewind_seconds: config.rewind_seconds,
        maximum_seconds: PlaybackConfig::MAX_REWIND_SECONDS,
        rewind_mib: config.rewind_bytes >> 20,
        memory_choices: &PlaybackConfig::REWIND_MIB,
        rewind_line: status.map_or(RewindLine::Hidden, |status| line(config, status)),
        fast_forward_speed: config.fast_forward_speed.multiplier(),
        rewind_controller,
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct Holds {
    pub(super) rewind: bool,
    pub(super) fast_forward: bool,
}

#[derive(Default)]
pub(super) struct Buttons {
    pub(super) shell: Holds,
    pub(super) pad_rewind: bool,
    pub(super) fast_forward_latched: bool,
}

impl Buttons {
    pub(super) fn effective(&self) -> Holds {
        Holds {
            rewind: self.shell.rewind || self.pad_rewind,
            fast_forward: self.shell.fast_forward || self.fast_forward_latched,
        }
    }

    pub(super) fn update(
        &mut self,
        change: impl FnOnce(&mut Self),
        mut send: impl FnMut(Command) -> io::Result<u64>,
    ) -> io::Result<()> {
        let previous = self.effective();
        change(self);
        let next = self.effective();
        if previous.rewind != next.rewind {
            send(Command::RewindHold(next.rewind))?;
        }
        if previous.fast_forward != next.fast_forward {
            send(Command::FastForward(next.fast_forward))?;
        }
        Ok(())
    }
}

impl<I: input::InputProvider + Clone + 'static> Desktop<I> {
    pub(super) fn capture_rewind_controller(&mut self, pressed: &[Control]) -> bool {
        let Some(&control) = pressed
            .iter()
            .find(|control| matches!(control, Control::Gamepad(..) | Control::Key(0x29 | 0x4c)))
        else {
            return false;
        };
        let mut outcome = match control {
            Control::Key(0x29) => "Cancelled. Rewind binding is unchanged.".to_owned(),
            Control::Key(_) => {
                self.rewind_controller = None;
                self.config.settings.options.remove(REWIND_CONTROLLER);
                self.save_config();
                "Rewind has no controller binding.".to_owned()
            }
            Control::Gamepad(slot, button) => {
                self.rewind_controller = Some(control);
                let value = serde_json::to_string(&control).expect("serializable gamepad button");
                self.config
                    .settings
                    .options
                    .insert(REWIND_CONTROLLER.into(), value);
                self.save_config();
                format!("Rewind is now {}.", library::pad_label(slot, button))
            }
        };
        if matches!(control, Control::Gamepad(..))
            && let Some(binding) = self
                .live_bindings()
                .into_iter()
                .find(|binding| binding.control == control)
        {
            let _ = write!(
                outcome,
                " It also presses {}.",
                library::row_name(self.live_layout(), binding.port, binding.button)
            );
        }
        self.settings_window.finish_capture(outcome);
        true
    }
    pub(super) fn playback_edit(&mut self, key: &str, value: String) {
        self.config.settings.options.insert(key.into(), value);
        self.save_config();
        if let Some(game) = &mut self.game
            && let Err(error) = game
                .core
                .send(Command::SetPlayback(config(&self.config.settings)))
        {
            self.report(error);
        }
        if matches!(key, REWIND_ENABLED | REWIND_SECONDS | REWIND_MEMORY)
            && let Err(error) = self.bench_playback_edit()
        {
            self.report(error);
        }
    }
}

impl Desktop {
    pub(super) fn poll_playback(&mut self, can_play: bool) -> io::Result<()> {
        let accepts_holds = can_play && !self.ui_owns_input();
        let pad_rewind = accepts_holds
            && self
                .rewind_controller
                .is_some_and(|control| self.input.is_pressed(control));
        if !accepts_holds {
            self.shell.release_playback_keys();
        }
        if self.bench().is_some() {
            // Both screens go back together.
            return self.bench_holds(|buttons| {
                buttons.pad_rewind = pad_rewind;
                if !accepts_holds {
                    buttons.shell = Holds::default();
                }
            });
        }
        // In compare, the pad's Rewind belongs to the active screen.
        let active = self.compare_active();
        let screens = [
            self.game.as_mut(),
            self.compare
                .as_mut()
                .map(super::compare::Compare::running_mut),
        ];
        for (screen, game) in top_ui::shell::Screen::BOTH.into_iter().zip(screens) {
            let Some(game) = game else { continue };
            let takes_pad = active.is_none_or(|active| active == screen);
            game.playback.update(
                |buttons| {
                    buttons.pad_rewind = pad_rewind
                        && takes_pad
                        && (game
                            .cd
                            .as_ref()
                            .is_none_or(|cd| cd.reading.kind.supports_rewind()));
                    if !accepts_holds {
                        buttons.shell = Holds::default();
                    }
                },
                |command| game.core.send(command),
            )?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rewind_line_follows_the_running_game() {
        let config = PlaybackConfig::default();
        let mut status = Status {
            content_rate: Some(top_host_api::Ratio {
                numerator: 60,
                denominator: std::num::NonZeroU64::MIN,
            }),
            rewind_state: RewindState::On,
            rewind_spacing: 2,
            rewind_fields: 200,
            rewind_storage: (201, (140 << 20) - 5),
            ..Status::default()
        };
        // Still filling, or full: both keep the length that was asked for.
        assert_eq!(line(config, &status), RewindLine::Full { used_mib: 140 });
        status.rewind_memory_limited = true;
        assert_eq!(line(config, &status), RewindLine::Short { kept: 6 });
        status.rewind_fields = 300;
        assert_eq!(line(config, &status), RewindLine::Full { used_mib: 140 });
        for (state, shown) in [
            (RewindState::Off, RewindLine::Hidden),
            (RewindState::Unavailable, RewindLine::Hidden),
            (RewindState::OffByDefault, RewindLine::OffByDefault),
            (RewindState::StoppedForMemory, RewindLine::StoppedForMemory),
            (RewindState::StoppedForTime, RewindLine::StoppedForTime),
        ] {
            status.rewind_state = state;
            assert_eq!(line(config, &status), shown);
            let on = state != RewindState::OffByDefault;
            assert_eq!(page(config, Some(&status), None).rewind_enabled, on);
        }
        assert_eq!(page(config, None, None).rewind_line, RewindLine::Hidden);
    }

    #[test]
    fn only_an_offered_memory_size_is_taken_from_the_file() {
        for (stored, bytes) in [
            ("2048", 2048 << 20),
            ("100", PlaybackConfig::REWIND_BYTES),
            ("much", PlaybackConfig::REWIND_BYTES),
        ] {
            let mut file = Config::default();
            file.options.insert(REWIND_MEMORY.into(), stored.into());
            assert_eq!(super::config(&file).rewind_bytes, bytes);
        }
    }

    #[test]
    fn hold_and_toggle_keep_independent_fast_forward_state() {
        let mut buttons = Buttons::default();
        let mut changes = Vec::new();
        let mut send = |command| {
            changes.push(command);
            Ok(0)
        };
        buttons
            .update(|b| b.shell.fast_forward = true, &mut send)
            .unwrap();
        buttons
            .update(|b| b.fast_forward_latched = true, &mut send)
            .unwrap();
        buttons
            .update(|b| b.shell.fast_forward = false, &mut send)
            .unwrap();
        buttons
            .update(|b| b.fast_forward_latched = false, &mut send)
            .unwrap();
        assert!(matches!(
            changes.as_slice(),
            [Command::FastForward(true), Command::FastForward(false)]
        ));
    }
}
