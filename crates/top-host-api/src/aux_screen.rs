// SPDX-License-Identifier: MPL-2.0
//! Host-facing contract for docked parts with their own screen, optional
//! speaker and optional buttons (ADR-0078).
//!
//! A session without auxiliary-screen parts returns `None` from
//! [`CoreSession::aux`](crate::CoreSession::aux) at zero cost. A session with
//! one or more docked parts (such as a Dreamcast Visual Memory Unit or a
//! `PlayStation` `PocketStation`) exposes them through [`AuxTap`], keyed by
//! [`DevicePath`].

use crate::{DevicePath, FrameRef, controls::is_key};

pub use top_bus::av::{
    AuxAspect, AuxAudioBatch, AuxPixelFormat, AuxRotation, AuxScreenDesc, AuxScreenRef,
    MAX_AUX_ICONS, aux_audio_digest,
};

/// Corner of the main picture viewport for [`AuxPlacement::Inset`].
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum AuxCorner {
    TopLeft,
    #[default]
    TopRight,
    BottomLeft,
    BottomRight,
}

/// Side strip beside the main picture for [`AuxPlacement::Side`].
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum AuxSide {
    Left,
    #[default]
    Right,
}

/// Where the host displays a docked part's auxiliary screen (ADR-0078 §7).
///
/// Final presentation only: never part of machine state, savestates, movies
/// or canonical digests. Placement preferences are stored in host settings,
/// not on [`AuxTap`].
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum AuxPlacement {
    #[default]
    Hidden,
    Inset(AuxCorner),
    Side(AuxSide),
}

impl AuxPlacement {
    pub const ALL: [Self; 7] = [
        Self::Hidden,
        Self::Inset(AuxCorner::TopLeft),
        Self::Inset(AuxCorner::TopRight),
        Self::Inset(AuxCorner::BottomLeft),
        Self::Inset(AuxCorner::BottomRight),
        Self::Side(AuxSide::Left),
        Self::Side(AuxSide::Right),
    ];

    /// Stable settings/option key for this placement.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Hidden => "hidden",
            Self::Inset(AuxCorner::TopLeft) => "inset-top-left",
            Self::Inset(AuxCorner::TopRight) => "inset-top-right",
            Self::Inset(AuxCorner::BottomLeft) => "inset-bottom-left",
            Self::Inset(AuxCorner::BottomRight) => "inset-bottom-right",
            Self::Side(AuxSide::Left) => "side-left",
            Self::Side(AuxSide::Right) => "side-right",
        }
    }

    /// Parse a placement from its stable settings/option key.
    #[must_use]
    pub fn parse(key: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|placement| placement.key() == key)
    }
}

/// Fault in an [`AuxSurfaceInfo`] declaration.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AuxDeclarationError {
    /// The [`DevicePath`] has a gap between socket levels.
    Path,
    /// The part key breaks the stable key rule (lowercase ASCII, digits, `-`,
    /// at least one letter, and not a reserved settings word).
    Key,
    /// The English label is empty or whitespace-only.
    Label,
    /// The [`AuxScreenDesc`] has zero dimensions, more than 32 icons, or an
    /// overflowing byte size.
    Screen,
}

/// Static descriptor of one auxiliary-screen part currently attached to a
/// session (ADR-0078 §6).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AuxSurfaceInfo {
    /// Where the part sits in the peripheral tree.
    pub path: DevicePath,
    /// Stable part kind key (for example `"vmu"` or `"pocketstation"`).
    pub key: &'static str,
    /// English display name; the host looks for a translation first.
    pub label: &'static str,
    /// Canonical native screen geometry, pixel format, mounting rotation and
    /// annunciator icon count.
    pub screen: AuxScreenDesc,
    /// Whether the part has an auxiliary speaker stream.
    pub has_speaker: bool,
}

impl AuxSurfaceInfo {
    /// Check that this declaration satisfies every invariant.
    ///
    /// # Errors
    /// Reports the first invalid field.
    pub fn validate(&self) -> Result<(), AuxDeclarationError> {
        if !self.path.is_valid() {
            return Err(AuxDeclarationError::Path);
        }
        if !is_key(self.key) {
            return Err(AuxDeclarationError::Key);
        }
        if self.label.trim().is_empty() {
            return Err(AuxDeclarationError::Label);
        }
        if !self.screen.is_valid() {
            return Err(AuxDeclarationError::Screen);
        }
        Ok(())
    }
}

/// Presentation picture of one auxiliary screen at the current cut
/// (ADR-0078 §6).
///
/// When powered, [`Self::Software`] always carries the retained [`FrameRef`]
/// so captures, debuggers and presenters can all inspect pixels without
/// consuming each other's view. Use [`AuxView::unchanged`] as the
/// by-construction skip-upload hint (ADR-0063 §12.4).
#[derive(Debug, Eq, PartialEq)]
pub enum AuxPicture<'a> {
    /// The part's display is powered off or has not produced a picture yet.
    Off,
    /// Resolved host-ready software picture (after mounting rotation and
    /// presentation palette/contrast).
    Software(FrameRef<'a>),
}

/// One docked part's presentation view at the current cut (ADR-0078 §6).
#[derive(Debug, Eq, PartialEq)]
pub struct AuxView<'a> {
    pub info: AuxSurfaceInfo,
    /// Active annunciator icon bitmask (`icons & !info.screen.valid_icons_mask() == 0`).
    pub icons: u32,
    /// Resolved host picture for inset/side presentation or per-part capture.
    pub picture: AuxPicture<'a>,
    /// `true` only when [`Self::picture`] is [`AuxPicture::Software`] and
    /// identical by construction to the view last acknowledged via
    /// [`AuxTap::mark_presented`] on this timeline (ADR-0063 §12.4).
    ///
    /// Never computed by pixel comparison. Cleared to `false` on any display
    /// commit (pixels, power or icons), power-on, reset, state load, rewind,
    /// presentation option change, speculative run-ahead mutation, or hot-plug
    /// attach/replace of this path.
    pub unchanged: bool,
    /// Canonical hardware screen snapshot for evidence or per-part native
    /// capture (never contains host tint, mounting rotation or overlays).
    pub canonical: Option<AuxScreenRef<'a>>,
}

/// Receives auxiliary speaker PCM batches from [`AuxTap::drain_audio`].
pub trait AuxAudioSink {
    fn push(&mut self, batch: AuxAudioBatch<'_>);
}

impl AuxAudioSink for () {
    fn push(&mut self, _: AuxAudioBatch<'_>) {}
}

/// Optional host boundary for docked parts with their own screen and/or
/// speaker (ADR-0078 §6). Placement preferences live in host settings rather
/// than on this trait.
pub trait AuxTap {
    /// Currently attached auxiliary-screen parts, ordered canonically by
    /// [`DevicePath`].
    fn surfaces(&self) -> &[AuxSurfaceInfo];

    /// Read-only view of the attached part at `path` at the current cut, or
    /// `None` if no auxiliary-screen part is attached there.
    ///
    /// Calling `view` never mutates presentation tracking, so captures,
    /// debuggers and presenters can inspect the same cut in any order.
    fn view(&self, path: DevicePath) -> Option<AuxView<'_>>;

    /// Record that the host presenter has displayed or uploaded the current
    /// view for `path`, allowing subsequent unchanged cuts to report
    /// [`AuxView::unchanged`] as `true`.
    fn mark_presented(&mut self, path: DevicePath);

    /// Drain completed canonical auxiliary speaker PCM batches produced since
    /// the last drain, ordered by `(path, first)`, on the host machine's
    /// power-on audio grid.
    ///
    /// Returns `true` if the drained interval was complete. If any batch in
    /// the interval was invalid or non-monotonic, emits nothing, clears the
    /// buffer for the next interval and returns `false`.
    fn drain_audio(&mut self, sink: &mut dyn AuxAudioSink) -> bool;
}

#[cfg(test)]
mod tests {
    use alloc::{string::String, vec::Vec};
    use core::num::NonZeroU64;

    use super::*;
    use crate::{
        AvInfo, ControlError, CoreInfo, CoreSession, EventError, FrameOutputs, HostEvent,
        IntegrityReport, LayerTap, Level, MediaControl, MemoryDescriptor, MemoryMap,
        OptionCategory, OptionDef, OptionSet, PortDevice, PortSet, Probe, Ratio, ResetKind,
        RunControl, RunOutcome, SessionCaps, StateContext, StateError, StateSink, StateSource,
        StateToken, VideoOut,
    };

    const VMU_INFO: AuxSurfaceInfo = AuxSurfaceInfo {
        path: DevicePath {
            port: 0,
            sockets: [1, 0, 0],
        },
        key: "vmu",
        label: "Visual Memory",
        screen: AuxScreenDesc {
            width: 48,
            height: 32,
            format: AuxPixelFormat::Mono,
            aspect: AuxAspect::SQUARE,
            mounting: AuxRotation::R180,
            icon_count: 4,
        },
        has_speaker: true,
    };

    #[test]
    fn placement_keys_round_trip_and_default_is_hidden() {
        assert_eq!(AuxPlacement::default(), AuxPlacement::Hidden);
        for (i, placement) in AuxPlacement::ALL.into_iter().enumerate() {
            let key = placement.key();
            assert_eq!(AuxPlacement::parse(key), Some(placement));
            for other in &AuxPlacement::ALL[..i] {
                assert_ne!(other.key(), key);
            }
        }
        assert_eq!(AuxPlacement::parse("unknown"), None);
        assert_eq!(AuxPlacement::parse(""), None);
    }

    #[test]
    fn surface_info_validation_enforces_all_invariants() {
        assert_eq!(VMU_INFO.validate(), Ok(()));
        assert_eq!(
            AuxSurfaceInfo {
                path: DevicePath {
                    port: 0,
                    sockets: [0, 1, 0],
                },
                ..VMU_INFO
            }
            .validate(),
            Err(AuxDeclarationError::Path)
        );
        for bad_key in ["", "VMU", "123", "layout", "vmu.1"] {
            assert_eq!(
                AuxSurfaceInfo {
                    key: bad_key,
                    ..VMU_INFO
                }
                .validate(),
                Err(AuxDeclarationError::Key),
                "{bad_key}"
            );
        }
        for bad_label in ["", "   ", "\t\n"] {
            assert_eq!(
                AuxSurfaceInfo {
                    label: bad_label,
                    ..VMU_INFO
                }
                .validate(),
                Err(AuxDeclarationError::Label)
            );
        }
        assert_eq!(
            AuxSurfaceInfo {
                screen: AuxScreenDesc {
                    width: 0,
                    ..VMU_INFO.screen
                },
                ..VMU_INFO
            }
            .validate(),
            Err(AuxDeclarationError::Screen)
        );
    }

    struct StubSession {
        info: CoreInfo,
        caps: SessionCaps,
    }

    impl OptionSet for StubSession {
        fn categories(&self) -> &[OptionCategory] {
            &[]
        }
        fn schema(&self) -> &[OptionDef] {
            &[]
        }
        fn value(&self, _: &str) -> Option<&str> {
            None
        }
    }

    impl PortSet for StubSession {
        fn devices(&self, _: u32) -> &[PortDevice] {
            &[]
        }
        fn device(&self, _: u32) -> Option<u32> {
            None
        }
        fn set_device(&mut self, _: u32, _: u32) -> Result<(), ControlError> {
            Err(ControlError::Unsupported)
        }
    }

    impl MemoryMap for StubSession {
        fn descriptors(&self) -> &[MemoryDescriptor] {
            &[]
        }
        fn view(&self, _: usize) -> Option<&[u8]> {
            None
        }
    }

    impl CoreSession for StubSession {
        fn info(&self) -> &CoreInfo {
            &self.info
        }
        fn caps(&self) -> &SessionCaps {
            &self.caps
        }
        fn av_info(&self) -> AvInfo {
            let one = Ratio {
                numerator: 1,
                denominator: NonZeroU64::new(1).unwrap(),
            };
            AvInfo {
                width: 320,
                height: 240,
                max_width: 320,
                max_height: 240,
                aspect: one,
                fps: one,
                sample_rate: one,
            }
        }
        fn options(&mut self) -> &mut dyn OptionSet {
            self
        }
        fn ports(&mut self) -> &mut dyn PortSet {
            self
        }
        fn media(&mut self) -> Option<&mut dyn MediaControl> {
            None
        }
        fn memory(&self) -> &dyn MemoryMap {
            self
        }
        fn levels(&self) -> Option<&[Level]> {
            None
        }
        fn push_event(&mut self, _: HostEvent) -> Result<(), EventError> {
            Err(EventError::Unsupported)
        }
        fn run_frame<'frame>(
            &'frame mut self,
            _: RunControl,
            out: &mut FrameOutputs<'_, 'frame>,
        ) -> RunOutcome {
            out.video = VideoOut::None;
            RunOutcome::FrameDone
        }
        fn save_state(
            &mut self,
            _: StateContext,
            _: &mut dyn StateSink,
        ) -> Result<StateToken, StateError> {
            Err(StateError::Unsupported)
        }
        fn load_state(&mut self, _: StateContext, _: StateSource<'_>) -> Result<(), StateError> {
            Err(StateError::Unsupported)
        }
        fn release_state(&mut self, _: StateToken) {}
        fn reset(&mut self, _: ResetKind) -> Result<(), EventError> {
            Err(EventError::Unsupported)
        }
        fn integrity(&self) -> IntegrityReport {
            IntegrityReport::default()
        }
        fn probe(&mut self) -> Option<&mut dyn Probe> {
            None
        }
        fn layers(&mut self) -> Option<&mut dyn LayerTap> {
            None
        }
    }

    fn stub() -> StubSession {
        StubSession {
            info: CoreInfo {
                name: String::from("stub"),
                version: String::from("0"),
                build_id: String::from("0"),
                systems: Vec::new(),
                content_types: Vec::new(),
            },
            caps: SessionCaps::default(),
        }
    }

    #[test]
    fn core_session_aux_defaults_to_none() {
        assert!(stub().aux().is_none());
    }

    #[test]
    fn core_session_machine_status_defaults_to_none() {
        let session: &dyn CoreSession = &stub();
        assert_eq!(session.machine_status(), None);
    }
}
