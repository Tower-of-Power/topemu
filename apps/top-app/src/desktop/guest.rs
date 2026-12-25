// SPDX-License-Identifier: MPL-2.0
//! Guest diagnostics: a known homebrew mistake that real hardware rejects,
//! with a ready-made prompt. The core reports each kind once per session.
//!
//! Nothing here pauses the game or opens a modal (UX-A1, plan r3 §2.5 D1):
//! the shell lists the card as a quiet note in the game's Details in every
//! view. The Developer view also shows it as a toast, but only for an image
//! that looks like the player's own build ([`GuestImage::own_build`]).
use top_host_api::{
    EnhancementClass, OptionDef, OptionValue,
    guest::{self, GuestCpu, GuestDiagnostic, PromptContext},
};
use top_runtime::config::Config;
use top_ui::shell::GuestCard;

/// Desktop-only setting; the session has no such option.
pub(crate) const GUEST_DIAGNOSTICS_KEY: &str = "guest_diagnostics";

/// What the prompt says about the launched ROM.
pub(super) struct GuestRom {
    /// SHA-1 of the bytes the session was started with.
    sha1: String,
    symbols: top_session::Symbols,
    gba_symbols: Option<top_session::gba_symbols::GbaSymbols>,
}

/// What tells the player's own build from a released game.
#[derive(Clone, Copy)]
pub(super) struct GuestImage {
    /// Symbols or source lines were loaded with the image.
    pub symbols: bool,
    /// Whether the image is a known release. `None` when its system has no
    /// release catalogue.
    pub release: Option<bool>,
}

impl GuestImage {
    pub(super) fn of(staged: &crate::launch::Staged) -> Self {
        Self {
            symbols: staged.has_symbols(),
            release: staged.catalogued_release(),
        }
    }

    /// Whether advice for the author of the image belongs over the picture.
    ///
    /// A system without a release catalogue cannot tell a new build from a
    /// released game, so there a build with no symbols beside it gets the
    /// note in Details and the debugger's list, and no toast.
    const fn own_build(self) -> bool {
        self.symbols || matches!(self.release, Some(false))
    }
}

impl<I: top_runtime::input::InputProvider + Clone + 'static> super::Desktop<I> {
    /// Hand the running game's diagnostic to the shell, unless the player
    /// turned diagnostics off. The game keeps running.
    pub(super) fn guest_diagnostic(&mut self, diagnostic: &GuestDiagnostic) {
        super::say(&format!("guest diagnostic: {}", diagnostic.kind.id()));
        // Events are drained per runtime, so this is the reporting game.
        let Some(game) = &self.game else { return };
        if !enabled(&self.config.settings, &game.key) {
            return;
        }
        let rom = game.guest_rom.as_ref();
        let card = if let Some(symbols) = rom.and_then(|rom| rom.gba_symbols.as_ref()) {
            card_with_symbol(
                diagnostic,
                rom.map(|rom| rom.sha1.as_str()),
                &|cpu, address| {
                    (cpu == GuestCpu::Arm7Tdmi).then_some(())?;
                    gba_label(symbols, address)
                },
            )
        } else {
            card(
                diagnostic,
                rom.map(|rom| rom.sha1.as_str()),
                rom.map(|rom| &rom.symbols),
            )
        };
        // A game the published database names is a release too. A game it
        // does not name may be anything: it lists few games.
        let mut image = game.guest_image;
        if game
            .cheat_sha1
            .as_deref()
            .and_then(super::cheats::sha1_key)
            .is_some_and(|sha1| self.shell.library.database_by_sha1(sha1).is_some())
        {
            image.release = Some(true);
        }
        if image.own_build() {
            self.shell.show_guest_diagnostic(game.id, card);
        } else {
            self.shell.note_guest_diagnostic(game.id, card);
        }
    }
}

/// Sidecar labels and the launched bytes' hash for cartridge diagnostics.
pub(super) fn rom(staged: &crate::launch::Staged) -> Option<GuestRom> {
    if let Some((symbols, _)) = staged.gba_symbols() {
        return Some(GuestRom {
            sha1: staged.rom_sha1(),
            symbols: top_session::Symbols::default(),
            gba_symbols: Some(symbols.clone()),
        });
    }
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
            gba_symbols: None,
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
        category: Some("general".into()),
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
        GuestCpu::M65SC02 => top_session::SymbolCpu::M65sc02,
        GuestCpu::M6507
        | GuestCpu::Sm83
        | GuestCpu::W65C816
        | GuestCpu::Spc700
        | GuestCpu::Rp2a03
        | GuestCpu::Rp2a07
        | GuestCpu::Arm60
        | GuestCpu::Arm7Tdmi
        | GuestCpu::MadamCel
        | GuestCpu::Dspp
        | GuestCpu::Sally
        | GuestCpu::V810
        | GuestCpu::MariaDma
        | GuestCpu::JagGpu
        | GuestCpu::JagDsp
        | GuestCpu::JagOp
        | GuestCpu::JagBlitter
        | GuestCpu::Tlcs900h => return None,
        GuestCpu::Z80 => top_session::SymbolCpu::Z80,
    };
    let (name, offset) = symbols?.resolve(cpu, address)?;
    Some(if offset == 0 {
        name.to_owned()
    } else {
        format!("{name}+0x{offset:X}")
    })
}

fn gba_label(symbols: &top_session::gba_symbols::GbaSymbols, address: u32) -> Option<String> {
    let label = symbols.resolve(address).map(|(name, offset)| {
        if offset == 0 {
            name.into()
        } else {
            format!("{name}+0x{offset:X}")
        }
    });
    let line = symbols.source().line_for(address);
    match (label, line) {
        (Some(label), Some((file, line))) => Some(format!("{label}, {file}:{line}")),
        (Some(label), None) => Some(label),
        (None, Some((file, line))) => Some(format!("{file}:{line}")),
        (None, None) => None,
    }
}

pub(crate) fn card(
    diagnostic: &GuestDiagnostic,
    rom_sha1: Option<&str>,
    symbols: Option<&top_session::Symbols>,
) -> GuestCard {
    card_with_symbol(diagnostic, rom_sha1, &|cpu, address| {
        label(symbols, cpu, address)
    })
}

fn card_with_symbol(
    diagnostic: &GuestDiagnostic,
    rom_sha1: Option<&str>,
    symbol: &dyn Fn(GuestCpu, u32) -> Option<String>,
) -> GuestCard {
    let (title, body) = if diagnostic.kind.is_jag() {
        let rule = format!("debug-jag-fault-{}", diagnostic.kind.id());
        let location = top_i18n::t!(
            "debug-jag-fault-at",
            cpu = diagnostic.cpu.name(),
            address = format!("${:06X}", diagnostic.address),
        );
        (location, top_i18n::t!(&rule))
    } else {
        let notice = guest::notice(diagnostic);
        (notice.title.into(), notice.body)
    };
    GuestCard {
        title,
        body,
        prompt: guest::prompt(diagnostic, &PromptContext { rom_sha1, symbol }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_host_api::guest::{GuestAccess, GuestCause, GuestDiagnosticKind};

    #[test]
    fn only_an_own_build_puts_advice_over_the_picture() {
        let own = |symbols, release| GuestImage { symbols, release }.own_build();
        // Known release, then unknown image, then a system with no catalogue.
        assert!(!own(false, Some(true)));
        assert!(own(false, Some(false)));
        assert!(!own(false, None));
        // Symbols beside the image always decide.
        for release in [None, Some(false), Some(true)] {
            assert!(own(true, release));
        }
    }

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
