// SPDX-License-Identifier: MPL-2.0
//! Launch parameters, settings snapshots and runtime integration for trusted
//! in-process libretro software cores (ADR-0006).

use std::{collections::BTreeMap, path::PathBuf};
use top_host_api::{CoreInfo, OptionCategory, OptionDef, OptionSet};
use top_libretro_host::SerializationQuirks;

/// Content presented to a hosted core according to its loading contract.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum HostedContent {
    NoGame,
    Path(PathBuf),
    Data {
        path: Option<PathBuf>,
        bytes: Vec<u8>,
    },
}

/// Parameters for opening a trusted libretro core.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HostedLaunch {
    pub core_path: PathBuf,
    pub content: HostedContent,
    pub system_dir: Option<PathBuf>,
    pub save_dir: Option<PathBuf>,
    pub assets_dir: Option<PathBuf>,
    pub variables: BTreeMap<String, String>,
    pub username: Option<String>,
}

/// Owned core metadata and current settings, readable outside the core thread.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HostedCoreSnapshot {
    pub info: CoreInfo,
    pub categories: Vec<OptionCategory>,
    pub options: Vec<OptionDef>,
    pub values: BTreeMap<String, String>,
    pub visibility: BTreeMap<String, bool>,
    pub quirks: SerializationQuirks,
    pub has_disk_control: bool,
    /// Labels in media index order. An empty string represents an unnamed disc.
    pub disc_labels: Vec<String>,
    pub rewind_supported: bool,
    pub file_saves_supported: bool,
}

impl HostedCoreSnapshot {
    /// Libretro options are visible by default until the core hides them.
    #[must_use]
    pub fn is_visible(&self, key: &str) -> bool {
        self.visibility.get(key).copied().unwrap_or(true)
    }
}

impl OptionSet for HostedCoreSnapshot {
    fn categories(&self) -> &[OptionCategory] {
        &self.categories
    }

    fn schema(&self) -> &[OptionDef] {
        &self.options
    }

    fn value(&self, key: &str) -> Option<&str> {
        self.values.get(key).map(String::as_str).or_else(|| {
            self.options
                .iter()
                .find(|option| option.key == key)
                .map(|option| option.default.as_str())
        })
    }
}

#[cfg(any(unix, windows))]
pub use native::HostedRuntimeSession;

#[cfg(any(unix, windows))]
mod native {
    use super::{HostedContent, HostedCoreSnapshot, HostedLaunch};
    use crate::{
        CdTrayStatus, RuntimeSession,
        session::{RuntimeRewind, StateBytes},
    };
    use std::{ffi::CString, io, num::NonZeroU64, path::Path};
    use top_gfx::Rotation;
    use top_host_api::{
        CoreSession, ExecutionPhase, FrameOutputs, FrameRef, PortSet, Ratio, RunControl,
        RunOutcome, StateContext, StateError, StateSource, Time, VideoOut,
    };
    use top_libretro_host::{Content, HostConfig, LibretroSession, LoadError, MemoryRegion};
    use top_session::{
        EffectJournal, GuardError, HostedRewindPicture, HostedRewindRing, RewindCapture,
        RewindResult, WriteAck, guarded_load,
    };

    // libretro.h: memory ID accepted by retro_get_memory_data/size.
    const RETRO_MEMORY_SYSTEM_RAM: u32 = 2;

    /// A hosted session tied to the thread that loaded the library.
    pub struct HostedRuntimeSession {
        session: LibretroSession,
        rewind: HostedRewindRing,
        frame_index: u64,
        last_persisted_sram: Option<Vec<u8>>,
        pending_sram: Option<(u64, Vec<u8>)>,
        next_sram_id: u64,
        sram_needs_sample: bool,
        undo_state: Option<Vec<u8>>,
        last_picture: Option<HostedRewindPicture>,
        rewind_enabled: bool,
        rewind_capable: bool,
    }

    fn c_path(path: Option<&Path>) -> io::Result<Option<CString>> {
        path.map(|path| CString::new(path.as_os_str().as_encoded_bytes()))
            .transpose()
            .map_err(invalid_string)
    }

    fn invalid_string(error: std::ffi::NulError) -> io::Error {
        io::Error::new(io::ErrorKind::InvalidInput, error)
    }

    fn load_error(error: LoadError) -> io::Error {
        if matches!(error, LoadError::HardwareRenderUnsupported(_)) {
            io::Error::new(io::ErrorKind::Unsupported, error)
        } else {
            io::Error::other(error)
        }
    }

    impl HostedRuntimeSession {
        pub(crate) fn for_comparison(launch: &HostedLaunch) -> io::Result<Self> {
            // A core can read or write its own preferences during load, even
            // when the frontend supplies no initial save RAM.
            let mut hosted = Self::open_with_saves(launch, None, None)?;
            hosted.session.require_video();
            Ok(hosted)
        }

        /// Open a trusted native core on the calling thread. The caller must
        /// select a library they trust to run in process and honor the libretro ABI.
        ///
        /// # Errors
        /// Returns invalid input for embedded NULs, or a wrapped `LoadError`
        /// if the library cannot be loaded or rejects the content.
        pub fn open(launch: &HostedLaunch, initial_sram: Option<&[u8]>) -> io::Result<Self> {
            Self::open_with_saves(launch, initial_sram, launch.save_dir.as_deref())
        }

        fn open_with_saves(
            launch: &HostedLaunch,
            initial_sram: Option<&[u8]>,
            save_dir: Option<&Path>,
        ) -> io::Result<Self> {
            let config = HostConfig {
                system_directory: c_path(launch.system_dir.as_deref())?,
                save_directory: c_path(save_dir)?,
                assets_directory: c_path(launch.assets_dir.as_deref())?,
                variables: launch
                    .variables
                    .iter()
                    .map(|(key, value)| {
                        CString::new(value.as_str()).map(|value| (key.clone(), value))
                    })
                    .collect::<Result<_, _>>()
                    .map_err(invalid_string)?,
                username: launch
                    .username
                    .as_deref()
                    .map(CString::new)
                    .transpose()
                    .map_err(invalid_string)?,
                ..HostConfig::default()
            };
            let content = match &launch.content {
                HostedContent::NoGame => Content::NoGame,
                HostedContent::Path(path) => Content::Path(
                    CString::new(path.as_os_str().as_encoded_bytes()).map_err(invalid_string)?,
                ),
                HostedContent::Data { path, bytes } => Content::Data {
                    path: c_path(path.as_deref())?,
                    bytes: bytes.clone(),
                },
            };
            let mut session = load(launch, content, config)?;
            let last_persisted_sram = initial_sram.and_then(|bytes| {
                session.load_save_ram(bytes);
                session.save_ram().map(<[u8]>::to_vec)
            });
            let rewind_capable =
                !session.serialization_quirks().must_initialize && session.can_rewind();
            Ok(Self {
                session,
                rewind: HostedRewindRing::new(0, 0),
                frame_index: 0,
                last_persisted_sram,
                pending_sram: None,
                next_sram_id: 0,
                sram_needs_sample: false,
                undo_state: None,
                last_picture: None,
                rewind_enabled: false,
                rewind_capable,
            })
        }

        /// Take a fresh settings, media and feature snapshot at the current cut.
        #[must_use]
        pub fn snapshot(&mut self) -> HostedCoreSnapshot {
            let info = self.session.info().clone();
            let option_set = self.session.options();
            let categories = option_set.categories().to_vec();
            let options = option_set.schema().to_vec();
            let values = self.session.core_options_snapshot().into_iter().collect();
            let visibility = options
                .iter()
                .map(|option| {
                    (
                        option.key.clone(),
                        self.session.is_option_visible(&option.key),
                    )
                })
                .collect();
            let quirks = self.session.serialization_quirks();
            let disc_count = self.session.media().map(|media| media.image_count());
            let disc_labels = (0..disc_count.unwrap_or_default())
                .map(|index| self.session.disc_label(index).unwrap_or_default())
                .collect();
            let initialized = !quirks.must_initialize || self.frame_index != 0;
            HostedCoreSnapshot {
                info,
                categories,
                options,
                values,
                visibility,
                quirks,
                has_disk_control: disc_count.is_some(),
                disc_labels,
                rewind_supported: initialized && self.session.can_rewind(),
                file_saves_supported: initialized && self.session.can_save_to_file(),
            }
        }

        /// Copy the published map descriptors, system RAM and save RAM.
        #[must_use]
        pub fn memory_snapshot(&mut self) -> (Vec<MemoryRegion>, Vec<u8>, Vec<u8>) {
            (
                self.session.memory_map_snapshot(),
                self.session
                    .memory_data(RETRO_MEMORY_SYSTEM_RAM)
                    .map_or_else(Vec::new, |bytes| bytes.to_vec()),
                self.session
                    .save_ram()
                    .map_or_else(Vec::new, <[u8]>::to_vec),
            )
        }

        fn same_instance_state(&mut self) -> Result<Vec<u8>, StateError> {
            let mut state = StateBytes(Vec::new());
            self.session
                .save_state(StateContext::SameInstance, &mut state)?;
            Ok(state.0)
        }

        fn clear_history(&mut self) {
            self.rewind.clear();
            self.last_picture = None;
            self.sram_needs_sample = false;
        }

        fn sample_save_ram(&mut self) {
            if self.pending_sram.is_some() || !std::mem::take(&mut self.sram_needs_sample) {
                return;
            }
            let persisted = self.last_persisted_sram.as_deref();
            if let Some(sram) = self
                .session
                .save_ram()
                .filter(|sram| !sram.is_empty() && persisted != Some(*sram))
            {
                self.next_sram_id = self.next_sram_id.wrapping_add(1);
                self.pending_sram = Some((self.next_sram_id, sram.to_vec()));
            }
        }
    }

    #[allow(unsafe_code)]
    fn load(
        launch: &HostedLaunch,
        content: Content,
        config: HostConfig,
    ) -> io::Result<LibretroSession> {
        // SAFETY: ADR-0006 §2.1 requires the caller to select trusted native
        // code that honors the libretro ABI, including same-thread callbacks.
        unsafe { LibretroSession::load(&launch.core_path, content, config) }.map_err(load_error)
    }

    impl RuntimeSession for HostedRuntimeSession {
        fn core(&mut self) -> &mut dyn CoreSession {
            &mut self.session
        }

        fn hosted_achievement_memory(&mut self) -> Option<top_libretro_host::HostedMemoryView<'_>> {
            Some(self.session.hosted_memory_view())
        }

        fn cut(&self) -> Time {
            Time {
                edge: self.frame_index,
                ..Time::default()
            }
        }

        fn ticks_per_second_ratio(&self) -> Ratio {
            self.session.av_info().fps
        }

        fn ticks_per_second(&self) -> NonZeroU64 {
            let fps = self.ticks_per_second_ratio();
            NonZeroU64::new(fps.numerator / fps.denominator.get()).unwrap_or(NonZeroU64::MIN)
        }

        fn run_field<'frame>(
            &'frame mut self,
            journal: &mut EffectJournal,
            index: u64,
            control: RunControl,
            out: &mut FrameOutputs<'_, 'frame>,
        ) -> RunOutcome {
            let outcome = journal.run_frame(index, &mut self.session, control, out);
            if outcome == RunOutcome::FrameDone && control.phase != ExecutionPhase::Speculative {
                self.frame_index = self.frame_index.saturating_add(1);
            }
            if control.phase == ExecutionPhase::Retained && outcome == RunOutcome::FrameDone {
                self.sram_needs_sample = true;
                if let (true, VideoOut::Software(frame)) = (self.rewind_enabled, &out.video) {
                    self.last_picture = Some(HostedRewindPicture {
                        width: frame.width,
                        height: frame.height,
                        pitch: frame.pitch,
                        format: frame.format,
                        aspect: frame.aspect,
                        pixels: frame.pixels.into(),
                    });
                }
            }
            outcome
        }

        fn finish_field(&mut self) {
            self.sample_save_ram();
        }

        fn restored_picture(&self) -> Option<FrameRef<'_>> {
            self.last_picture
                .as_ref()
                .map(HostedRewindPicture::as_frame)
        }

        fn rewind_session(&mut self) -> Option<&mut dyn RuntimeRewind> {
            if self.rewind_capable || self.session.serialization_quirks().must_initialize {
                Some(self)
            } else {
                None
            }
        }

        fn cd_tray(&mut self) -> Option<CdTrayStatus> {
            let media = self.session.media()?;
            CdTrayStatus::new(media.ejected(), media.image_count(), media.image_index())
        }

        fn video_rotation(&self) -> Rotation {
            match self.session.rotation() {
                1 => Rotation::R90,
                2 => Rotation::R180,
                3 => Rotation::R270,
                _ => Rotation::R0,
            }
        }

        fn core_shutdown_requested(&self) -> bool {
            self.session.shutdown_requested()
        }

        fn hosted_snapshot(&mut self) -> Option<HostedCoreSnapshot> {
            Some(self.snapshot())
        }

        fn port_one_device(&self) -> Option<u32> {
            self.session.device(0)
        }

        fn port_two_device(&self) -> Option<u32> {
            self.session.device(1)
        }

        fn slot_ready(&self) -> bool {
            self.frame_index != 0 && !self.session.serialization_quirks().single_session
        }

        fn load_user(&mut self, bytes: &[u8]) -> Result<(), GuardError> {
            let undo = self.same_instance_state().ok();
            guarded_load(
                &mut self.session,
                StateContext::File,
                StateSource::Bytes(bytes),
            )?;
            self.undo_state = undo;
            self.clear_history();
            Ok(())
        }

        fn undo_user_load(&mut self) -> Result<(), StateError> {
            let undo = self.undo_state.as_deref().ok_or(StateError::Unsupported)?;
            self.session
                .load_state(StateContext::SameInstance, StateSource::Bytes(undo))?;
            self.undo_state = None;
            self.clear_history();
            Ok(())
        }

        fn save_ram_write(&mut self) -> Option<(u64, Vec<u8>)> {
            self.sample_save_ram();
            self.pending_sram.clone()
        }

        fn acknowledge_save_ram(&mut self, id: u64, ack: WriteAck) {
            if ack == WriteAck::Complete
                && self
                    .pending_sram
                    .as_ref()
                    .is_some_and(|(pending, _)| *pending == id)
            {
                self.last_persisted_sram = self.pending_sram.take().map(|(_, bytes)| bytes);
            }
        }
    }

    impl RuntimeRewind for HostedRuntimeSession {
        fn integrity_mode(&self) -> bool {
            false
        }

        fn configure_rewind(&mut self, bytes: usize, fields: usize) -> bool {
            self.rewind_enabled = self.rewind.configure(bytes, fields);
            self.rewind_enabled
        }

        fn disable_rewind(&mut self) {
            self.rewind_enabled = false;
            self.rewind.disable();
            self.last_picture = None;
        }

        fn rewind_available(&self) -> usize {
            self.rewind.available(self.cut())
        }

        fn rewind_storage(&self) -> (usize, usize, bool) {
            self.rewind.usage()
        }

        fn capture_rewind(&mut self) -> Result<Option<RewindCapture>, StateError> {
            let initializing =
                self.session.serialization_quirks().must_initialize && !self.rewind_capable;
            if !self.rewind_enabled || (initializing && self.frame_index == 0) {
                return Ok(None);
            }
            let bytes = match self.same_instance_state() {
                Ok(bytes) => bytes,
                Err(StateError::Unsupported | StateError::Invalid) if initializing => {
                    return Ok(None);
                }
                Err(error) => return Err(error),
            };
            self.rewind_capable = true;
            let cut = self.cut();
            Ok(self.rewind.capture(cut, &bytes, self.last_picture.clone()))
        }

        fn accept_rewind(&mut self, result: RewindResult) -> bool {
            self.rewind.accept(result)
        }

        fn rewind(&mut self, fields: usize) -> Result<(), StateError> {
            let (cut, bytes, picture) = self.rewind.rewind(self.cut(), fields)?;
            self.session
                .load_state(StateContext::SameInstance, StateSource::Bytes(&bytes))?;
            self.frame_index = cut.edge;
            self.last_picture = picture;
            self.sram_needs_sample = false;
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_exposes_option_schema_values_and_visibility() {
        let option = |key: &str| OptionDef {
            key: key.into(),
            label: key.into(),
            description: String::new(),
            category: Some("video".into()),
            values: Vec::new(),
            default: "auto".into(),
            takes_effect_on_load: false,
            enhancement: None,
        };
        let snapshot = HostedCoreSnapshot {
            info: CoreInfo {
                name: "Fixture core".into(),
                version: "1".into(),
                build_id: "fixture".into(),
                systems: Vec::new(),
                content_types: Vec::new(),
            },
            categories: vec![OptionCategory {
                key: "video".into(),
                label: "Video".into(),
                description: String::new(),
            }],
            options: vec![option("filter"), option("region")],
            values: BTreeMap::from([("filter".into(), "sharp".into())]),
            visibility: BTreeMap::from([("filter".into(), false)]),
            quirks: SerializationQuirks::default(),
            has_disk_control: false,
            disc_labels: Vec::new(),
            rewind_supported: true,
            file_saves_supported: true,
        };
        let options: &dyn OptionSet = &snapshot;
        assert_eq!(options.categories(), snapshot.categories.as_slice());
        assert_eq!(options.schema(), snapshot.options.as_slice());
        assert_eq!(options.value("filter"), Some("sharp"));
        assert_eq!(options.value("region"), Some("auto"));
        assert_eq!(options.value("unknown"), None);
        assert!(!snapshot.is_visible("filter"));
        assert!(snapshot.is_visible("region"));
    }
}
