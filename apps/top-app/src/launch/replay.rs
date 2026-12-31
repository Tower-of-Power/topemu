// SPDX-License-Identifier: MPL-2.0
//! Starting a game together with a movie (ADR-0042 §2.10): one that records
//! from power-on, or one that plays on the machine of its manifest.
use std::{io, sync::Arc};

use top_content::Family;
use top_i18n::t;
use top_runtime::{
    Clock, FrameReceiver, Runtime, RuntimeOptions,
    launch::{
        md::{self, MdMedia},
        sms::{self, SmsMedia},
        x32::{self, X32Media},
    },
    movie::BenchMovie,
};

use super::{Config, Launch, MarsBoard, MdLaunch, Refusal, SmsLaunch, Staged};
use crate::{GameRuntime, folders::Folders};

/// What a start does with a movie.
pub(crate) enum MovieAtStart {
    Record,
    Play(Arc<BenchMovie>),
}

/// A staged launch that can start again as the machine of a movie. The
/// runtime it starts has no save path, so a playback writes nothing to the
/// user's files. `bytes` is the staged image.
pub(super) trait Replays<C> {
    fn replay(
        &self,
        movie: Arc<BenchMovie>,
        clock: C,
        options: RuntimeOptions,
        bytes: Vec<u8>,
    ) -> io::Result<(Runtime, FrameReceiver)>;
}

impl Staged {
    /// How this game plays a movie. A family that learns to do it gets its
    /// line here; whether a game can record is asked of the runtime.
    fn replayer<C: Clock + Send + 'static>(&self) -> Option<&dyn Replays<C>> {
        let replayer: &dyn Replays<C> = match &self.launch {
            Launch::Md(md) if md.replays(self) => &**md,
            Launch::A2600(start) => &**start,
            Launch::A5200(start) => &**start,
            Launch::A7800(start) => &**start,
            Launch::Channelf(start) => &**start,
            Launch::Gb(start) if !start.super_game_boy() => &**start,
            Launch::Lynx(start) => &**start,
            Launch::NeoGeo(start) => &**start,
            Launch::Odyssey(start) => &**start,
            Launch::Pce(start) => &**start,
            // An SG-1000 or SC-3000 starts the same way and has no row.
            Launch::Sms(start) if !start.settings.board().is_discrete_ti() => start,
            Launch::Snes(start) if start.replays() => &**start,
            _ => return None,
        };
        Some(replayer)
    }

    /// Whether [`Self::set_movie`] takes a movie of this game.
    pub(crate) fn can_replay(&self) -> bool {
        self.replayer::<top_runtime::MonotonicClock>().is_some()
    }

    /// Prepare a replay using the recorded machine and the local media.
    pub(crate) fn set_movie(
        &mut self,
        movie: BenchMovie,
        config: &Config,
        folders: &Folders,
    ) -> io::Result<()> {
        if !self.can_replay() {
            return Err(io::Error::other(t!("shell-notice-movie-not-here")));
        }
        if let Launch::Channelf(start) = &mut self.launch {
            start.fit_movie(&movie)?;
        }
        if let Launch::Sms(start) = &mut self.launch {
            let folder = folders.default_bios();
            start.bios = sms::movie_bios(&movie).and_then(|(board, sha256)| {
                crate::bios::sms_movie_firmware(board, sha256, config, &folder)
            });
        }
        if let Launch::Snes(start) = &mut self.launch {
            start.fit_movie(&movie, config, folders)?;
        }
        self.movie = Some(MovieAtStart::Play(Arc::new(movie)));
        Ok(())
    }

    /// Record from power-on, with the player's save.
    pub(crate) fn record_from_start(&mut self) {
        self.movie = Some(MovieAtStart::Record);
    }

    /// The movie that this start is to play.
    pub(crate) fn movie(&self) -> Option<&BenchMovie> {
        match &self.movie {
            Some(MovieAtStart::Play(movie)) => Some(movie),
            Some(MovieAtStart::Record) | None => None,
        }
    }

    /// Whether this start is to record from its power-on.
    pub(crate) const fn records(&self) -> bool {
        matches!(self.movie, Some(MovieAtStart::Record))
    }

    #[allow(clippy::result_large_err)] // Cold launch-error path.
    pub(super) fn spawn_replay(
        &self,
        clock: impl Clock + Send + 'static,
        options: RuntimeOptions,
        movie: &Arc<BenchMovie>,
    ) -> Result<GameRuntime, Refusal> {
        self.replayer()
            .ok_or_else(|| io::Error::other(t!("shell-notice-movie-not-here")))
            .and_then(|start| start.replay(movie.clone(), clock, options, self.bytes.clone()))
            .map(GameRuntime::new)
            .map_err(|error| self.refusal(&error))
    }
}

impl MdLaunch {
    /// A cartridge alone, without a modem, a flash cartridge or tracks. The
    /// Fast board of the 32X is for local play only.
    const fn replays(&self, staged: &Staged) -> bool {
        matches!(staged.family, Family::MegaDrive | Family::S32x)
            && staged.mdplus.is_none()
            && self.xband.is_none()
            && self.pro.is_none()
            && !matches!(self.mars, Some(MarsBoard::Cooperative))
    }
}

impl<C: Clock + Send + 'static> Replays<C> for MdLaunch {
    fn replay(
        &self,
        movie: Arc<BenchMovie>,
        clock: C,
        options: RuntimeOptions,
        bytes: Vec<u8>,
    ) -> io::Result<(Runtime, FrameReceiver)> {
        let settings = self.settings.clone();
        let symbols = self.symbols.symbols.clone();
        // Another image than the movie's is left aside by its hash, so what
        // the user has is offered whatever the settings say.
        let tmss = self.firmware.tmss(&settings)?;
        if self.mars.is_some() {
            let firmware = top_runtime::firmware::mars_bios(&self.firmware.mars)?;
            return Runtime::spawn_with(clock, None, options, move |_| {
                let media = X32Media {
                    cartridge: &bytes,
                    tmss: &tmss,
                    firmware: &firmware,
                };
                x32::from_movie(&movie, media, &settings).map_err(refused)
            });
        }
        let svp = match &self.firmware.svp {
            Some(path) => crate::svp_irom(path)?,
            None => Vec::new(),
        };
        Runtime::spawn_with(clock, None, options, move |_| {
            let media = MdMedia {
                cartridge: &bytes,
                tmss: &tmss,
                svp: &svp,
                ..MdMedia::default()
            };
            let mut session = md::from_movie(&movie, media, &settings).map_err(refused)?;
            *session.symbols() = symbols;
            Ok(session)
        })
    }
}

impl<C: Clock + Send + 'static> Replays<C> for SmsLaunch {
    fn replay(
        &self,
        movie: Arc<BenchMovie>,
        clock: C,
        options: RuntimeOptions,
        bytes: Vec<u8>,
    ) -> io::Result<(Runtime, FrameReceiver)> {
        let settings = self.settings.clone();
        let bios = self.bios.clone();
        Runtime::spawn_with(clock, None, options, move |_| {
            let media = SmsMedia {
                cartridge: &bytes,
                bios: bios.as_ref(),
            };
            sms::from_movie(&movie, media, &settings).map_err(refused)
        })
    }
}

/// Why the machine of a movie does not start, as the launch reports it.
#[allow(clippy::needless_pass_by_value)] // For `map_err`.
pub(super) fn refused(error: impl std::fmt::Display) -> io::Error {
    io::Error::other(error.to_string())
}
