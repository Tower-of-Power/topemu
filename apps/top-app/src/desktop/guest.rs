// SPDX-License-Identifier: MPL-2.0
//! Guest diagnostics: two modals for a known homebrew mistake that real
//! hardware rejects, with a ready-made prompt (frontend.md, "Guest
//! diagnostics"). The core reports each kind once per session.
use std::collections::VecDeque;

use top_host_api::{
    EnhancementClass, OptionDef, OptionValue,
    guest::{self, GuestCpu, GuestDiagnostic, PromptContext},
};
use top_runtime::{Command, config::Config};
use top_ui::{game_list::GameId, shell::GuestCard};

/// Desktop-only setting; the session has no such option.
pub(crate) const GUEST_DIAGNOSTICS_KEY: &str = "guest_diagnostics";

/// What the prompt says about the launched ROM.
pub(super) struct GuestRom {
    /// SHA-1 of the bytes the session was started with.
    sha1: String,
    symbols: top_session::Symbols,
}

/// Who holds the game's pause while the modals are open.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Hold {
    #[default]
    None,
    /// `NoticePause` sent with this tag; its reply says whether it paused.
    Asked(u64),
    /// The notice paused a running game and resumes it after the last card.
    Owned,
}

/// The cards behind the open one and the pause, for one game.
#[derive(Default)]
pub(super) struct Queue {
    game: Option<GameId>,
    pub waiting: VecDeque<GuestCard>,
    hold: Hold,
    /// Whether the game was paused, as far as the desktop knew, when the
    /// notice asked for its pause: the state a release returns to.
    paused_before: bool,
    /// The last card closed before the pause was acknowledged.
    release_on_reply: bool,
}

impl<I: top_runtime::input::InputProvider + Clone + 'static> super::Desktop<I> {
    pub(super) fn guest_diagnostic(&mut self, diagnostic: &GuestDiagnostic) {
        super::say(&format!("guest diagnostic: {}", diagnostic.kind.id()));
        // Events are drained per runtime, so this is the reporting game.
        let Some(game) = &mut self.game else { return };
        if self.guest.game != Some(game.id) {
            self.guest = Queue {
                game: Some(game.id),
                ..Queue::default()
            };
        }
        if !enabled(&self.config.settings, &game.key) {
            return;
        }
        let card = card(
            diagnostic,
            game.guest_rom.as_ref().map(|rom| rom.sha1.as_str()),
            game.guest_rom.as_ref().map(|rom| &rom.symbols),
        );
        if self
            .shell
            .guest_diagnostic()
            .is_some_and(|(owner, _)| owner == game.id)
        {
            self.guest.waiting.push_back(card);
            return;
        }
        self.shell.show_guest_diagnostic(game.id, card);
        // A pause still waiting for its reply now belongs to this card:
        // the reply must not resume the game behind it.
        self.guest.release_on_reply = false;
        if self.guest.hold == Hold::None {
            self.guest.paused_before = game.paused();
            match game.send_pause(Command::NoticePause, true) {
                Ok(tag) => self.guest.hold = Hold::Asked(tag),
                Err(error) => self.report(error),
            }
        }
    }

    /// The runtime answered `NoticePause`: keep the pause only if it made it.
    pub(super) fn guest_paused(&mut self, tag: u64, paused: bool) {
        if self.guest.hold != Hold::Asked(tag) {
            return;
        }
        self.guest.hold = if paused { Hold::Owned } else { Hold::None };
        if std::mem::take(&mut self.guest.release_on_reply) {
            self.guest_release();
        }
    }

    /// The shell closed a modal: show the next card, or release the pause.
    pub(super) fn guest_closed(&mut self) {
        let Some(game) = self.game.as_ref().filter(|g| self.guest.game == Some(g.id)) else {
            return;
        };
        if let Some(card) = self.guest.waiting.pop_front() {
            self.shell.show_guest_diagnostic(game.id, card);
            return;
        }
        if let Hold::Asked(tag) = self.guest.hold {
            self.guest.release_on_reply = true;
            // The reply now releases the pause it made, so the game goes back
            // to where it was before the notice.
            if let Some(game) = &mut self.game
                && game.pause_intent == Some((tag, true))
            {
                game.pause_intent = Some((tag, self.guest.paused_before));
            }
        } else {
            self.guest_release();
        }
    }

    fn guest_release(&mut self) {
        if std::mem::take(&mut self.guest.hold) == Hold::Owned
            && let Some(game) = &mut self.game
            && let Err(error) = game.send_pause(Command::Resume, false)
        {
            self.report(error);
        }
    }

    /// The player paused or resumed by hand: that pause is theirs now.
    pub(super) fn guest_pause_taken(&mut self) {
        self.guest.hold = Hold::None;
        self.guest.release_on_reply = false;
    }
}

/// Sidecar labels and the launched bytes' hash for cartridge diagnostics.
pub(super) fn rom(staged: &crate::launch::Staged) -> Option<GuestRom> {
    staged
        .md()
        .filter(|_| {
            matches!(
                staged.family,
                top_content::Family::MegaDrive | top_content::Family::S32x
            )
        })
        .map(|md| GuestRom {
            sha1: staged.rom_sha1(),
            symbols: md.symbols.symbols().clone(),
        })
}

pub(crate) fn option() -> OptionDef {
    let value = |key: &str, label: &str| OptionValue {
        key: key.into(),
        label: label.into(),
    };
    OptionDef {
        key: GUEST_DIAGNOSTICS_KEY.into(),
        label: "Homebrew diagnostics".into(),
        description: "Show potential hardware compatibility problems in a game, with a prompt \
                      you can copy for an AI assistant."
            .into(),
        category: Some("machine".into()),
        values: vec![value("off", "Off"), value("on", "On")],
        default: "on".into(),
        takes_effect_on_load: false,
        // A message to the player, never machine state.
        enhancement: Some(EnhancementClass::Configuration),
    }
}

/// The game's override, else the global choice. On unless turned off.
pub(super) fn enabled(config: &Config, game: &str) -> bool {
    config
        .game_options
        .get(game)
        .and_then(|options| options.get(GUEST_DIAGNOSTICS_KEY))
        .or_else(|| config.options.get(GUEST_DIAGNOSTICS_KEY))
        .is_none_or(|value| value != "off")
}

/// Labels from the game's `.sym`, `.map`, `.lst` or `.elf` sidecars, if loaded.
fn label(symbols: Option<&top_session::Symbols>, cpu: GuestCpu, address: u32) -> Option<String> {
    // VDP DMA sources are 68000 bus addresses.
    let cpu = match cpu {
        GuestCpu::M68000 | GuestCpu::VdpDma => top_session::SymbolCpu::M68k,
        GuestCpu::M6507 => return None,
        GuestCpu::Z80 => top_session::SymbolCpu::Z80,
    };
    let (name, offset) = symbols?.resolve(cpu, address)?;
    Some(if offset == 0 {
        name.to_owned()
    } else {
        format!("{name}+0x{offset:X}")
    })
}

pub(crate) fn card(
    diagnostic: &GuestDiagnostic,
    rom_sha1: Option<&str>,
    symbols: Option<&top_session::Symbols>,
) -> GuestCard {
    let notice = guest::notice(diagnostic);
    let symbol = |cpu, address| label(symbols, cpu, address);
    GuestCard {
        title: notice.title.into(),
        body: notice.body,
        prompt: guest::prompt(
            diagnostic,
            &PromptContext {
                rom_sha1,
                symbol: &symbol,
            },
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_host_api::guest::{GuestAccess, GuestCause, GuestDiagnosticKind};

    #[test]
    fn the_card_resolves_sidecar_symbols_and_the_setting_defaults_on() {
        let mut symbols = top_session::Symbols::default();
        symbols
            .add_map("game.sym", "m68k 880840 start_mars")
            .unwrap();
        let diagnostic = GuestDiagnostic {
            kind: GuestDiagnosticKind::X32RvWindowFetch,
            cpu: GuestCpu::M68000,
            access: GuestAccess::Fetch,
            address: 0x88_085a,
            at: 2,
            cause: Some(GuestCause {
                pc: Some(0x88_0850),
                address: 0xa1_5107,
                value: 1,
                at: 1,
            }),
            detail: top_host_api::guest::GuestDetail::None,
        };
        let card = card(&diagnostic, Some("0123"), Some(&symbols));
        assert!(
            card.prompt
                .contains("the instruction at $880850 (start_mars+0x10) writes RV=1"),
            "{}",
            card.prompt
        );
        assert!(card.prompt.contains("$88085A (start_mars+0x1A)"));
        assert!(card.prompt.contains("ROM SHA-1: 0123"));

        let mut config = Config::default();
        assert!(enabled(&config, "game"));
        config
            .options
            .insert(GUEST_DIAGNOSTICS_KEY.into(), "off".into());
        assert!(!enabled(&config, "game"));
        config
            .game_options
            .entry("game".into())
            .or_default()
            .insert(GUEST_DIAGNOSTICS_KEY.into(), "on".into());
        assert!(enabled(&config, "game"));
    }
}
