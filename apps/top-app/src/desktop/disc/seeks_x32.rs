// SPDX-License-Identifier: MPL-2.0
//! A disc on a plain Mega CD whose program looks for a 32X (#4461).
//!
//! Homebrew built with a usual CD loader says nothing about the 32X in its
//! header, so it starts on a Mega CD. The session reports the search. Early
//! in a run the desktop stores the answer and starts the disc again on the
//! 32X CD. When a firmware image is missing, that start is refused with the
//! dialog that names it, and the Mega CD keeps running.
//!
//! The restart is an ordinary start of the disc, the same as after a change
//! of "Disc system" by hand: the running game is held and its backup RAM is
//! written first, and a failed write keeps it running. While a movie records
//! or plays, the player only gets a message and nothing is stored.
//!
//! Known limits. The session reports what its program does while it runs. A
//! state or a rewind that lands after the identification was read shows
//! nothing; the answer that the first run stored covers the next start. A
//! session reports once, so a rewind across the search does not repeat it.
//! The other sign, an access to `$A15100`, stops the 68000: nothing
//! acknowledges `$A15000-$BFFFFF` without the adapter. That is how the Mega
//! Drive bus model already behaved (single-source, references 2 and 8 of
//! `crates/top-md/src/decode.rs`), and this feature changes no bus behaviour.
use top_host_api::Time;
use top_i18n::t;
use top_runtime::input::InputProvider;

use super::Desktop;

/// How much emulated time a restart may discard. A 32X CD program looks for
/// the adapter as soon as it starts, so this only has to cover the firmware's
/// own screens, which wait for the player. Later there may be progress to
/// lose, and the search may be for an optional extra.
const EARLY_SECONDS: u64 = 120;
/// Reference ticks in a second: three for each NTSC master clock. PAL is 1 %
/// less.
const TICKS_PER_SECOND: u64 = 53_693_175 * 3;

impl<I: InputProvider + Clone + 'static> Desktop<I> {
    pub(in crate::desktop) fn disc_seeks_x32(&mut self, at: Time) {
        let Some(game) = &self.game else { return };
        // A cartridge with the CD unit has no disc targets. It is the
        // cartridge that asks there.
        let Some(targets) = game
            .cd
            .as_ref()
            .filter(|cd| !cd.x32cd && !cd.targets.is_empty())
            .map(|cd| &cd.targets)
        else {
            return;
        };
        let Some(source) = game.locator.file().cloned() else {
            return;
        };
        if crate::disc_target::is_chosen(targets, &self.config.settings) {
            return;
        }
        if at.edge > EARLY_SECONDS * TICKS_PER_SECOND || game.core.runtime.status().movie.is_some()
        {
            self.notify(t!("md-disc-x32-late"), 8.);
            return;
        }
        if let Err(error) = self.edit_disc_target(&source, crate::disc_target::Member::set_detected)
        {
            self.report(error);
            return;
        }
        self.notify(t!("md-disc-x32-detected"), 6.);
        // The player already asked for another game.
        if self.loading.is_none() && self.starting.is_none() {
            self.request_open_source(source);
        }
    }
}
