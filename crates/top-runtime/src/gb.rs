// SPDX-License-Identifier: MPL-2.0
//! Game Boy headless launch and profile-scoped, atomic save publication.
use std::{
    fs::{self, File},
    io,
    num::NonZeroU64,
    path::{Path, PathBuf},
};
use top_core::cartridge::gb::{self, Image, Options, PreferredModel};
use top_core::{
    System,
    gb::{BootSource, DurableImport, GbConfig, GbExt, GbProfile},
};
use top_host_api::clock::ClockChoice;
use top_session::{GbSession, WriteAck};

/// Launch standalone GB with either the resolved default model or an explicit
/// hardware configuration. An absent configuration uses deterministic handover.
///
/// # Errors
/// Returns resolution, firmware and cartridge errors.
pub fn launch_headless(
    mut rom: Vec<u8>,
    config: Option<GbConfig>,
    instance: NonZeroU64,
) -> Result<GbSession, String> {
    let board = gb::resolve(
        Image::Full(&rom),
        Options {
            assume_gb: true,
            ..Options::default()
        },
    )
    .map_err(|error| format!("Game Boy cartridge resolution: {error:?}"))?
    .profile;
    let config = config.unwrap_or_else(|| {
        if matches!(
            board.preferred_model,
            PreferredModel::Cgb | PreferredModel::CgbDual
        ) {
            GbConfig::cgb_handover()
        } else {
            GbConfig::dmg_handover()
        }
    });
    rom.truncate(board.rom_bytes);
    System::gb_power_on_resolved(config, board, rom.into_boxed_slice(), None, instance)
        .map(GbSession::from_system)
        .map_err(|error| error.to_string())
}

/// Build a configuration for a host-selected profile and firmware.
#[must_use]
pub fn headless_config(profile: GbProfile, boot: BootSource) -> GbConfig {
    GbConfig {
        profile,
        boot,
        ..GbConfig::dmg_handover()
    }
}

/// A writer scoped to a user profile directory and a single cartridge key.
/// The lock is held for the life of the writable session.
pub struct GbSaveStore {
    path: PathBuf,
    _lock: File,
}

impl GbSaveStore {
    /// Open the owned save and seed the session. A missing file leaves the
    /// fresh cartridge intact. `clock` says where its clock starts.
    ///
    /// # Errors
    /// Returns I/O, lock conflict or invalid save data errors.
    pub fn open(
        profile: &Path,
        session: &mut GbSession,
        clock: ClockChoice,
    ) -> io::Result<Option<(Self, Option<DurableImport>)>> {
        let Some(name) = session.save_filename() else {
            return Ok(None);
        };
        fs::create_dir_all(profile)?;
        let path = profile.join(name);
        let lock = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path.with_extension("lock"))?;
        lock_store(&lock)?;
        let bytes = match fs::read(&path) {
            Ok(bytes) => Some(bytes),
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(error),
        };
        let report = match bytes {
            Some(bytes) => session.import_save(&bytes, clock).map(Some),
            None => session.start_clock(clock).map(|()| None),
        }
        .map_err(|error| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("Game Boy save: {error:?}"),
            )
        })?;
        Ok(Some((Self { path, _lock: lock }, report)))
    }

    /// Publish the newest confirmed image. A failed operation returns the
    /// immutable write to the session for retry.
    ///
    /// # Errors
    /// Returns file write, sync or replacement errors.
    pub fn flush(&self, session: &mut GbSession) -> io::Result<bool> {
        let key = session.save_filename();
        if self.path.file_name().and_then(std::ffi::OsStr::to_str) != key {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Game Boy save key mismatch",
            ));
        }
        let Some(write) = session.take_save_write() else {
            return Ok(false);
        };
        let result = crate::atomic_replace(&self.path, write.bytes());
        let ack = if result.is_ok() {
            WriteAck::Complete
        } else {
            WriteAck::Incomplete
        };
        session.acknowledge_save(write.id(), ack);
        result.map(|()| true)
    }
}

#[cfg(any(unix, windows))]
fn lock_store(lock: &File) -> io::Result<()> {
    fs2::FileExt::try_lock_exclusive(lock)
}

#[cfg(not(any(unix, windows)))]
fn lock_store(_: &File) -> io::Result<()> {
    Err(io::Error::from(io::ErrorKind::Unsupported))
}

#[cfg(all(test, any(unix, windows)))]
mod tests {
    use super::*;
    use crate::launch::gb::FIXED_CLOCK;
    use top_cheats::Patch;
    use top_host_api::{
        CoreSession, ExecutionPhase, FrameOutputs, RunControl, RunOutcome, VideoOut,
    };

    struct Sink;
    impl top_host_api::AudioSink for Sink {
        fn push(&mut self, _: top_host_api::PcmBatch<'_>) {}
    }
    impl top_host_api::EffectSink for Sink {
        fn stage(&mut self, _: top_host_api::Effect) {}
    }

    fn session() -> GbSession {
        let mut rom = vec![0; 0x8000];
        // JR -2 at handover, with a battery-backed MBC1 cartridge.
        rom[0x100..0x102].copy_from_slice(&[0x18, 0xfe]);
        rom[0x147] = 3;
        rom[0x149] = 2;
        launch_headless(rom, None, NonZeroU64::MIN).unwrap()
    }

    #[test]
    fn exclusive_store_retries_an_interrupted_publication() {
        let directory = tempfile::tempdir().unwrap();
        let mut first = session();
        let (store, _) = GbSaveStore::open(directory.path(), &mut first, FIXED_CLOCK)
            .unwrap()
            .unwrap();
        let mut second = session();
        assert!(GbSaveStore::open(directory.path(), &mut second, FIXED_CLOCK).is_err());
        first
            .set_cheats(&[Patch::RamByte {
                address: 0xa000,
                value: 17,
            }])
            .unwrap();
        let mut out = FrameOutputs {
            video: VideoOut::None,
            audio: &mut Sink,
            effects: &mut Sink,
        };
        assert_eq!(
            first.run_frame(
                RunControl {
                    video: false,
                    audio: false,
                    audio_never_needed: false,
                    phase: ExecutionPhase::Retained,
                },
                &mut out
            ),
            RunOutcome::FrameDone
        );
        fs::create_dir(&store.path).unwrap();
        assert!(store.flush(&mut first).is_err());
        assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 2);
        fs::remove_dir(&store.path).unwrap();
        assert!(store.flush(&mut first).unwrap());
        assert_eq!(fs::read(&store.path).unwrap()[0], 17);
        drop(store);
        let reopened = GbSaveStore::open(directory.path(), &mut second, FIXED_CLOCK).unwrap();
        assert!(reopened.and_then(|(_, report)| report).is_some());
        assert_eq!(second.system().gb_cart().ram_bytes()[0], 17);
    }
}
