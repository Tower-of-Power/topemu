// SPDX-License-Identifier: MPL-2.0
//! The Atari XEGS on the desktop: the answer to the cartridge type dialog, the
//! keyboard peripheral and its on-screen keys.

use top_host_api::HostEvent;
use top_runtime::{
    Command,
    input::{InputProvider, a8 as a8_input},
};
use top_ui::a8_keyboard::{A8Keyboard, A8KeyboardAction, A8KeyboardModel};

use super::Desktop;
use crate::launch::a8 as launch;

/// The screens' state. A closed or replaced game starts it over.
#[derive(Default)]
pub(super) struct A8Desk {
    pub keyboard: A8Keyboard,
}

impl<I: InputProvider + Clone + 'static> Desktop<I> {
    /// The running game is an XEGS of our own.
    pub(super) fn xegs_game(&self) -> bool {
        self.game.as_ref().is_some_and(|game| {
            game.hosted.is_none() && game.family == top_content::Family::Atari8Bit
        })
    }

    /// Save the cartridge type the player picked for an XEGS file that fits
    /// several, and open it again.
    pub(super) fn apply_a8_type_choice(
        &mut self,
        source: &top_content::Source,
        key: &str,
        type_id: u32,
    ) {
        self.config
            .settings
            .game_boards
            .insert(key.to_owned(), type_id.to_string());
        self.invalidate_library_details();
        self.save_config();
        self.request_open_source(source);
    }

    /// Plug the keyboard of the running console in or out, and remember it for
    /// the game.
    pub(super) fn set_xegs_keyboard(&mut self, attached: bool) {
        if !self.xegs_game() {
            return;
        }
        let Some(key) = self.game.as_ref().map(|game| game.key.clone()) else {
            return;
        };
        let value = if attached { "attached" } else { "detached" };
        self.config
            .settings
            .game_options
            .entry(key)
            .or_default()
            .insert(launch::KEYBOARD_KEY.into(), value.into());
        self.save_config();
        self.plug_xegs_keyboard(attached);
    }

    /// Tell the running console about its keyboard.
    pub(super) fn plug_xegs_keyboard(&mut self, attached: bool) {
        self.send_a8(a8_input::event(
            None,
            top_host_api::a8::Input::KeyboardConnected(attached),
        ));
    }

    fn send_a8(&mut self, event: HostEvent) {
        if !self.xegs_game() {
            return;
        }
        let Some(game) = &mut self.game else {
            return;
        };
        if let Err(error) = game.core.send(Command::Input(event)) {
            self.report(error);
        }
    }

    /// Apply a changed port or keyboard setting to the running console.
    pub(super) fn apply_a8_devices(
        &mut self,
        scope: Option<&str>,
        changed: &str,
    ) -> std::io::Result<()> {
        if !self.xegs_game() {
            return Ok(());
        }
        let Some(game) = &mut self.game else {
            return Ok(());
        };
        if scope.is_some_and(|key| key != game.key) {
            return Ok(());
        }
        let config = &self.config.settings;
        if let Some(port) = launch::PORT_KEYS.iter().position(|&key| key == changed) {
            let device = launch::ports(config, Some(&game.key))[port];
            let port = u32::from(port != 0);
            game.core.send(Command::SetPortDevice { port, device })?;
            game.refresh = true;
        } else {
            let attached = launch::keyboard(config, &game.key);
            self.plug_xegs_keyboard(attached);
        }
        Ok(())
    }

    pub(super) fn reset_a8_controls(&mut self, game: &str) {
        let config = &mut self.config.settings;
        let Some(options) = config.game_options.get_mut(game) else {
            return;
        };
        let before = options.len();
        let ports = launch::PORT_KEYS.map(|key| options.remove(key).is_some());
        options.retain(|key, _| !key.starts_with("input."));
        if before == options.len() {
            return;
        }
        if options.is_empty() {
            config.game_options.remove(game);
        }
        self.bindings_changed();
        for (port, changed) in launch::PORT_KEYS.into_iter().zip(ports) {
            if changed && let Err(error) = self.apply_a8_devices(Some(game), port) {
                self.report(error);
            }
        }
    }

    /// Act on what the on-screen keyboard asked for.
    pub(super) fn handle_a8_keyboard(&mut self, actions: Vec<A8KeyboardAction>) {
        for action in actions {
            match action {
                A8KeyboardAction::Input(key) => self.send_a8(a8_input::event(None, key)),
                A8KeyboardAction::Attach => self.set_xegs_keyboard(true),
                A8KeyboardAction::SetTyping(active) => {
                    self.set_typing(active.then_some(top_host_api::DevicePath::CONSOLE));
                }
                A8KeyboardAction::Close => {}
            }
        }
    }

    /// What the on-screen keyboard reads this pass, while it is open.
    pub(super) fn a8_keyboard_model(&self) -> Option<A8KeyboardModel> {
        if !self.a8.keyboard.is_open() || !self.xegs_game() {
            return None;
        }
        let game = self.game.as_ref()?;
        let attached = game.core.runtime.status().a8_keyboard?;
        let typing = game.typing == Some(top_host_api::DevicePath::CONSOLE);
        Some(A8KeyboardModel { attached, typing })
    }
}
