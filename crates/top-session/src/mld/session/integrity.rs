// SPDX-License-Identifier: MPL-2.0
//! ADR-0005 admission and evidence for sealed movie and confirmed peer inputs.
use alloc::{boxed::Box, vec::Vec};
use top_core::{CdBiosStatus, CdMachine, SegaPacBios, Slot};
use top_host_api::{
    AudioSink, CoreSession, Effect, EffectSink, EnhancementClass, EventError, ExecutionPhase,
    HostEvent, HostEventKind, IntegrityReport, PcmBatch, RunControl, RunOutcome, StateError, Time,
};

use super::{Discard, MldSession};
use crate::{IntegrityClaim, MdSettings, mld::Evidence, system::stopped};

/// Compatibility keys for a PAC replay or peer handshake. Presentation
/// revisions participate here and never enter a machine snapshot.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ReplayIdentity {
    pub machine: [u8; 16],
    pub firmware: [u8; 32],
    pub ordered_media: [u8; 32],
    pub schema: u64,
    pub behaviour_epoch: u32,
    pub video_evidence: [u8; 4],
    pub compositor: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Checkpoint {
    pub cut: Time,
    pub state: u64,
    pub evidence: Option<Evidence>,
}

/// Both values are from the same emulated cut when the run reaches it.
/// A stopped field reports its actual earlier cut and missing evidence.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CheckpointMismatch {
    pub expected: Checkpoint,
    pub actual_cut: Time,
    pub actual_state: Option<u64>,
    pub actual_evidence: Option<Evidence>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ClaimError {
    Unsupported(&'static str),
    RequiresColdBoot,
    Identity,
    InitialState,
    FrameNotReady,
    Event(EventError),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ReplayError {
    Identity,
    Diverged(Box<CheckpointMismatch>),
}

pub(super) struct Claim {
    kind: IntegrityClaim,
    expected: Option<Checkpoint>,
    rollback: Slot<CdMachine>,
}

impl MldSession {
    #[must_use]
    pub fn replay_identity(&self) -> ReplayIdentity {
        let media = self.mounted_media();
        ReplayIdentity {
            machine: media.machine_fingerprint,
            firmware: media.bios.sha256,
            ordered_media: media.media_digest,
            schema: self.cd.system.cd_state_schema(),
            behaviour_epoch: self.cd.behaviour_epoch(),
            video_evidence: crate::mld::VIDEO_TAG,
            compositor: crate::mld::COMPOSITOR_REVISION,
        }
    }

    #[must_use]
    pub const fn initial_backup_digest(&self) -> [u8; 32] {
        self.initial_backup
    }

    /// # Errors
    /// Refuses a provisional cut.
    pub fn checkpoint(&mut self) -> Result<Checkpoint, StateError> {
        Ok(Checkpoint {
            cut: self.cut(),
            state: self.state_hash()?,
            evidence: self.evidence(),
        })
    }

    /// Check a recorded movie or confirmed peer cut against this session.
    ///
    /// # Errors
    /// Refuses incompatible state/evidence revisions and reports the first cut
    /// with a different state hash or missing or different MLD1 and AUD1.
    pub fn check_replay(
        &mut self,
        identity: ReplayIdentity,
        expected: Checkpoint,
    ) -> Result<(), ReplayError> {
        if identity != self.replay_identity() {
            return Err(ReplayError::Identity);
        }
        self.check_checkpoint(expected)
            .map_err(ReplayError::Diverged)
    }

    fn check_checkpoint(&mut self, expected: Checkpoint) -> Result<(), Box<CheckpointMismatch>> {
        let actual = CheckpointMismatch {
            expected,
            actual_cut: self.cut(),
            actual_state: self.state_hash().ok(),
            actual_evidence: self.evidence(),
        };
        if actual.actual_cut == expected.cut
            && actual.actual_state == Some(expected.state)
            && actual.actual_evidence == expected.evidence
            && expected.evidence.is_some_and(Evidence::complete)
        {
            Ok(())
        } else {
            Err(Box::new(actual))
        }
    }

    /// # Errors
    /// Requires verified PAC firmware/media and the default resolved machine
    /// profile. The claim must match the cold boot, including durable bytes.
    pub fn enter_integrity_claim(
        &mut self,
        kind: IntegrityClaim,
        identity: ReplayIdentity,
        initial_state: u64,
        initial_backup: [u8; 32],
    ) -> Result<(), ClaimError> {
        let refusal = if let Some(reason) = self.claim_refusal_reason(kind) {
            ClaimError::Unsupported(reason)
        } else if self.claim.is_some() || self.cd.integrity_gate.is_tainted(self.cut().edge) {
            ClaimError::RequiresColdBoot
        } else if identity != self.replay_identity() {
            ClaimError::Identity
        } else if self.state_hash().ok() != Some(initial_state)
            || self.initial_backup_digest() != initial_backup
        {
            ClaimError::InitialState
        } else {
            crate::execution::check_session(self, kind)
                .map_err(|error| ClaimError::Unsupported(error.reason()))?;
            self.start_claim(kind);
            return Ok(());
        };
        self.claim_refusal = Some((kind, refusal));
        Err(refusal)
    }

    fn start_claim(&mut self, kind: IntegrityClaim) {
        self.rewind = None;
        self.prediction = None;
        self.depth = None;
        self.cd.clear_cheats_for_integrity();
        self.cd.palette = None;
        self.cd.staging.swap_movie = None;
        self.cd.integrity_gate.enter(kind);
        self.cd.system.set_audio_mix(top_core::MdAudioMix::VA3);
        self.cd
            .system
            .set_board_filter(top_core::MdBoardFilter::COMMON);
        self.claim = Some(Claim {
            kind,
            expected: None,
            rollback: self.cd.system.slot(),
        });
        self.claim_failure = None;
        self.claim_refusal = None;
    }

    #[must_use]
    pub fn claim_refusal_reason(&self, kind: IntegrityClaim) -> Option<&'static str> {
        let bios = self.mounted_media().bios;
        let options = self.cd.system.md_options();
        if kind == IntegrityClaim::Hardcore {
            Some("No Mega LD build/content profile is approved for Hardcore")
        } else if bios.status != CdBiosStatus::Verified
            || SegaPacBios::identify(bios.sha256).is_none()
        {
            Some("The PAC firmware is unverified")
        } else if !self.cd.system.cd_disc_set_verified() {
            Some("The ordered Mega LD side set is unverified")
        } else if options.strict_video
            || options.video_hacks.is_some()
            || self.mounted_media().profile.is_none()
            || !self.cd.integrity().enhancements.is_empty()
        {
            Some("The PAC profile or options are outside the approved defaults")
        } else {
            None
        }
    }

    #[must_use]
    pub fn active_integrity_claim(&self) -> Option<IntegrityClaim> {
        self.claim.as_ref().map(|claim| claim.kind)
    }

    #[must_use]
    pub fn claim_failure(&self) -> Option<&CheckpointMismatch> {
        self.claim_failure.as_deref()
    }

    pub fn leave_integrity_claim(&mut self) {
        if self.claim.take().is_some() {
            self.cd.integrity_gate.leave();
            self.cd.system.set_audio_mix(self.cd.settings.audio_mix());
            self.cd
                .system
                .set_board_filter(self.cd.settings.board_filter());
            self.journal.discard();
        }
    }

    /// Delegate integrity mode changes to the claim gate. Entering requires
    /// [`Self::enter_integrity_claim`] with replay identity and initial state.
    ///
    /// # Errors
    /// Refuses entering Hardcore or starting a claim without its identity.
    pub fn set_integrity_mode(&mut self, enabled: bool) -> Result<(), top_host_api::DebugError> {
        if enabled {
            if self.claim.is_some() {
                return Ok(());
            }
            Err(top_host_api::DebugError::IntegrityOption(
                self.claim_refusal_reason(IntegrityClaim::Hardcore)
                    .unwrap_or("No Mega LD build/content profile is approved for Hardcore"),
            ))
        } else {
            self.leave_integrity_claim();
            Ok(())
        }
    }

    /// Queue the next field from the claim's input source. Verify consumes
    /// the sealed movie log. Ranked consumes local and peer-confirmed input in
    /// agreed order. Media operations are stamped at the current cut.
    ///
    /// # Errors
    /// Refuses a second packet for the cut, a checkpoint for a different cut
    /// or an event that the claim or the emulated port cannot admit.
    pub fn prepare_claim_frame(
        &mut self,
        expected: Checkpoint,
        events: &[HostEvent],
    ) -> Result<(), ClaimError> {
        if self
            .claim
            .as_ref()
            .is_none_or(|claim| claim.expected.is_some())
            || self
                .cd
                .system
                .predict_field()
                .is_none_or(|field| Time::md(field.end) != expected.cut)
        {
            return Err(ClaimError::FrameNotReady);
        }
        if !events.is_empty() {
            self.admit_claim_events(events)?;
        }
        self.claim
            .as_mut()
            .ok_or(ClaimError::FrameNotReady)?
            .expected = Some(expected);
        Ok(())
    }

    fn admit_claim_events(&mut self, events: &[HostEvent]) -> Result<(), ClaimError> {
        let claim = self.claim.as_mut().ok_or(ClaimError::FrameNotReady)?;
        self.cd
            .system
            .save(&mut claim.rollback)
            .map_err(|_| ClaimError::FrameNotReady)?;
        let settings = self.cd.settings.clone();
        let movie_len = self
            .cd
            .staging
            .swap_movie
            .as_ref()
            .map(|movie| movie.events.len());
        for event in events {
            let accepted = match &event.kind {
                HostEventKind::Option { key, .. } if !crate::PAD_KEYS.contains(&key.as_str()) => {
                    Err(EventError::Refused)
                }
                _ => self.apply_input(event.clone()),
            };
            if let Err(error) = accepted {
                self.cd
                    .system
                    .load(&mut self.claim.as_mut().unwrap().rollback)
                    .expect("pre-admission PAC Slot");
                self.cd.settings = settings;
                if let (Some(movie), Some(len)) = (&mut self.cd.staging.swap_movie, movie_len) {
                    movie.events.truncate(len);
                }
                return Err(ClaimError::Event(error));
            }
        }
        Ok(())
    }

    pub(super) fn run_claim_pass(
        &mut self,
        ctl: RunControl,
        audio: &mut dyn AudioSink,
        effects: &mut dyn EffectSink,
    ) -> RunOutcome {
        let expected = self.claim.as_ref().and_then(|claim| claim.expected);
        let Some(expected) = expected.filter(|_| ctl.phase == ExecutionPhase::Retained) else {
            let cut = self.cut();
            return RunOutcome::Stopped(stopped(cut, cut));
        };
        // Gate confirmation before output delivery and persistence.
        let mut pending = ClaimEffects::default();
        let result = self.run_pass(
            RunControl {
                video: true,
                audio: false,
                phase: ExecutionPhase::Replay,
                ..ctl
            },
            ExecutionPhase::Retained,
            &mut Discard,
            &mut pending,
            false,
        );
        let picture = self.take_mld_request();
        if let Err(mismatch) = self.check_checkpoint(expected) {
            self.claim_failure = Some(mismatch);
            self.leave_integrity_claim();
            return match result {
                RunOutcome::FrameDone => {
                    let mut reason = stopped(self.cut(), expected.cut);
                    reason.field_finalized = true;
                    RunOutcome::Stopped(reason)
                }
                stopped @ RunOutcome::Stopped(_) => stopped,
            };
        }
        self.claim.as_mut().unwrap().expected = None;
        self.cd.staging.confirm_cd_bram(&self.cd.system);
        for effect in pending.0 {
            effects.stage(effect);
        }
        let pcm = &self.cd.capture.pcm;
        if ctl.audio && !pcm.frames.is_empty() {
            audio.push(PcmBatch {
                first: pcm.first,
                frames: &pcm.frames,
                rate: crate::md::PCM_RATE,
            });
        }
        if result == RunOutcome::FrameDone {
            self.remember_field(picture.clone());
        }
        if let Some(request) = picture.filter(|_| ctl.video) {
            self.output_mut().publish(request);
        }
        result
    }

    pub(super) fn report_claim(&self, report: &mut IntegrityReport) {
        if let Some(kind) = self.active_integrity_claim() {
            report
                .options
                .push(("mld_claim".into(), alloc::format!("{kind:?}")));
        }
        if let Some((kind, error)) = self.claim_refusal {
            let reason = match error {
                ClaimError::Unsupported(reason) => reason.into(),
                error => alloc::format!("{error:?}"),
            };
            report
                .options
                .push((alloc::format!("mld_{kind:?}_refusal"), reason));
        }
        if let Some(mismatch) = self.claim_failure() {
            report
                .options
                .push(("mld_divergence".into(), alloc::format!("{mismatch:?}")));
        }
    }
}

pub(super) fn final_presentation(settings: &MdSettings, event: &HostEventKind) -> bool {
    if let HostEventKind::Option { key, .. } = event {
        return settings
            .definition(key)
            .is_some_and(|option| option.enhancement == Some(EnhancementClass::FinalPresentation));
    }
    false
}

#[derive(Default)]
struct ClaimEffects(Vec<Effect>);
impl EffectSink for ClaimEffects {
    fn stage(&mut self, effect: Effect) {
        self.0.push(effect);
    }
}

#[cfg(all(test, feature = "pac-test-fixtures"))]
mod tests {
    use super::*;
    use crate::mld::{Completion, Decoder, PictureKey, Request, Worker};
    use alloc::vec;
    use core::num::{NonZeroU8, NonZeroU64};
    use top_core::{
        Board, CD_BIOS_LEN, CdBios, CdModel, CdRegion, MdOptions, Mode2Config, WordRamProfile,
    };
    use top_host_api::{FrameOutputs, MediaControl, StateContext, StateSource, VideoOut};

    struct EmptyPictures;

    impl Decoder for EmptyPictures {
        fn picture(&mut self, _: PictureKey) -> Option<&[u8]> {
            None
        }
    }

    impl Worker for EmptyPictures {
        fn present(&mut self, request: Request) -> Completion {
            request.project(self)
        }
    }

    fn session(instance: NonZeroU64) -> MldSession {
        session_with(instance, &[0x60, 0xfe])
    }

    fn session_with(instance: NonZeroU64, program: &[u8]) -> MldSession {
        let mut bytes = vec![0; CD_BIOS_LEN];
        bytes[..8].copy_from_slice(&[0, 0xff, 0xff, 0xf0, 0, 0, 2, 0]);
        bytes[0x70..0x72].copy_from_slice(&[0xff, 0xff]);
        bytes[0x200..0x200 + program.len()].copy_from_slice(program);
        MldSession::from_authored_pac(
            Mode2Config {
                board: Board::EARLY_NTSC,
                options: MdOptions::default(),
                bios: CdBios::new(
                    bytes.into_boxed_slice(),
                    CdRegion::Usa,
                    CdModel::Model1,
                    CdBiosStatus::Candidate,
                )
                .unwrap(),
                phase: 0,
                drive_phase: 0,
                strict: false,
                word: WordRamProfile::default(),
            },
            instance,
            Vec::new(),
            None,
            Some(Box::new(EmptyPictures)),
        )
        .unwrap()
    }

    fn run(session: &mut MldSession) -> RunOutcome {
        run_phase(session, ExecutionPhase::Retained)
    }

    fn run_phase(session: &mut MldSession, phase: ExecutionPhase) -> RunOutcome {
        session.run_frame(
            RunControl {
                video: true,
                audio: false,
                audio_never_needed: false,
                phase,
            },
            &mut FrameOutputs {
                video: VideoOut::None,
                audio: &mut Discard,
                effects: &mut Discard,
            },
        )
    }

    fn claim_refusals(session: &MldSession) -> Vec<alloc::string::String> {
        session
            .integrity()
            .options
            .into_iter()
            .filter_map(|(key, _)| {
                (key.starts_with("mld_") && key.ends_with("_refusal")).then_some(key)
            })
            .collect()
    }

    fn check_refused_phases(session: &mut MldSession, expected: Checkpoint) {
        let rgb = session.resolved_video().unwrap().unwrap().digest();
        for phase in [ExecutionPhase::Replay, ExecutionPhase::Speculative] {
            assert!(matches!(run_phase(session, phase), RunOutcome::Stopped(_)));
            assert_eq!(session.checkpoint().unwrap(), expected);
            assert_eq!(session.resolved_video().unwrap().unwrap().digest(), rgb);
        }
    }

    #[test]
    fn verify_and_ranked_gate_inputs_and_end_at_the_first_missing_digest() {
        for kind in [IntegrityClaim::Verify, IntegrityClaim::Ranked] {
            let mut record = session(NonZeroU64::MIN);
            let mut check = session(NonZeroU64::new(2).unwrap());
            check.set_run_ahead_depth(Some(NonZeroU8::MIN)).unwrap();
            let initial = check.state_hash().unwrap();
            assert!(claim_refusals(&check).is_empty());
            assert!(matches!(
                check.enter_integrity_claim(
                    kind,
                    check.replay_identity(),
                    initial,
                    check.initial_backup_digest()
                ),
                Err(ClaimError::Unsupported(_))
            ));
            assert_eq!(
                claim_refusals(&check),
                [alloc::format!("mld_{kind:?}_refusal")]
            );
            // Exercise the post-admission driver without importing retail firmware.
            check.start_claim(kind);
            assert!(claim_refusals(&check).is_empty());
            assert!(check.run_ahead_depth().is_none());
            assert_eq!(check.rewind(1), Err(StateError::Refused));
            assert_eq!(
                check.load_state(StateContext::File, StateSource::Bytes(&[])),
                Err(StateError::Refused)
            );
            let swap = HostEvent {
                at: Some(check.cut()),
                kind: HostEventKind::DiscEjected(true),
            };
            assert_eq!(check.push_event(swap.clone()), Err(EventError::Refused));
            assert!(matches!(run(&mut check), RunOutcome::Stopped(_)));
            assert_eq!(check.state_hash().unwrap(), initial);

            record.push_event(swap.clone()).unwrap();
            assert_eq!(run(&mut record), RunOutcome::FrameDone);
            let expected = record.checkpoint().unwrap();
            assert!(matches!(
                check.prepare_claim_frame(expected, &[swap.clone(), swap.clone()]),
                Err(ClaimError::Event(_))
            ));
            assert_eq!(check.state_hash().unwrap(), initial);
            assert!(!check.ejected());

            check.prepare_claim_frame(expected, &[swap]).unwrap();
            assert_eq!(run(&mut check), RunOutcome::FrameDone);
            assert_eq!(check.active_integrity_claim(), Some(kind));
            assert!(check.ejected());

            assert_eq!(run(&mut record), RunOutcome::FrameDone);
            let mut missing = record.checkpoint().unwrap();
            missing.evidence.as_mut().unwrap().mld1 = None;
            check.prepare_claim_frame(missing, &[]).unwrap();
            check_refused_phases(&mut check, expected);
            assert!(matches!(run(&mut check), RunOutcome::Stopped(_)));
            assert_eq!(check.active_integrity_claim(), None);
            let mismatch = check.claim_failure().unwrap();
            assert_eq!(mismatch.actual_cut, record.cut());
            assert_eq!(mismatch.expected, missing);
            assert_eq!(mismatch.actual_evidence, record.evidence());
        }
    }

    /// ADR-0071 step 7: the mirror is where a stopped confirmed run starts again,
    /// and the confirmed cut of one hidden field.
    #[test]
    fn a_fault_in_a_hidden_field_leaves_the_history() {
        let outcome = |ahead, rewind| {
            let program = crate::cd_rewind::tests::fault_program();
            let mut s = session_with(NonZeroU64::MIN, &program);
            s.set_run_ahead_depth(NonZeroU8::new(ahead)).unwrap();
            if rewind {
                assert!(s.configure_rewind(64 << 20, 100));
            }
            let mut hashes = Vec::new();
            for next in 1..=4 {
                assert_eq!(run(&mut s), RunOutcome::FrameDone, "field {next}, {ahead}");
                assert_eq!(s.cd.staging.recovery.is_some(), !rewind || ahead > 1);
                let slot = s.prediction.as_ref().map(|state| state.slot.is_some());
                assert_eq!(slot, (ahead > 0).then_some(!rewind || ahead > 1));
                // After the hidden fields, as the driver does it.
                assert_eq!(s.capture_rewind().unwrap().is_some(), rewind);
                hashes.push(s.state_hash().unwrap());
            }
            let RunOutcome::Stopped(reason) = run(&mut s) else {
                panic!("the access did not stop the fifth field")
            };
            assert!(!reason.device_errors.is_empty());
            let stopped = s.state_hash().unwrap();
            if rewind {
                // The cut at power-on and the ends of four fields.
                assert_eq!(s.rewind_available(), 5);
                s.rewind(1).unwrap();
                assert_eq!(s.state_hash().unwrap(), hashes[3]);
                let again = run(&mut s);
                assert!(matches!(again, RunOutcome::Stopped(again) if again.cut == reason.cut));
                assert_eq!(s.state_hash().unwrap(), stopped);
                s.rewind(4).unwrap();
                assert_eq!(s.state_hash().unwrap(), hashes[0]);
            }
            (reason.cut, hashes, stopped)
        };
        let plain = outcome(0, false);
        for (ahead, rewind) in [(1, false), (2, false), (0, true), (1, true), (2, true)] {
            assert_eq!(outcome(ahead, rewind), plain, "ahead {ahead}, {rewind}");
        }
    }

    #[test]
    fn gate_p_conformance_mld() {
        let mut s = session(NonZeroU64::MIN);
        assert!(matches!(
            s.set_integrity_mode(true),
            Err(top_host_api::DebugError::IntegrityOption(_))
        ));
        s.start_claim(IntegrityClaim::Verify);
        assert_eq!(s.active_integrity_claim(), Some(IntegrityClaim::Verify));
        assert_eq!(
            s.push_event(HostEvent {
                at: None,
                kind: HostEventKind::Option {
                    key: crate::settings::RUN_AHEAD_KEY.into(),
                    value: "1".into(),
                },
            }),
            Err(EventError::Refused)
        );
        let mut saved = crate::state::Buffer(Vec::new());
        assert_eq!(
            s.save_state(StateContext::File, &mut saved),
            Ok(top_host_api::StateToken::Unmanaged)
        );
        assert_eq!(
            s.load_state(StateContext::File, StateSource::Bytes(&saved.0)),
            Err(StateError::Refused)
        );
        assert_eq!(s.rewind(1), Err(StateError::Refused));
        assert_eq!(s.active_integrity_claim(), Some(IntegrityClaim::Verify));

        s.leave_integrity_claim();
        assert_eq!(s.active_integrity_claim(), None);
        assert!(s.cd.integrity_gate.is_tainted(s.cut().edge));
        assert_eq!(
            s.cd.integrity_gate.check_entry(s.cut().edge),
            Err(top_host_api::DebugError::IntegrityRequiresColdBoot)
        );
        let initial = s.state_hash().unwrap();
        assert!(matches!(
            s.enter_integrity_claim(
                IntegrityClaim::Verify,
                s.replay_identity(),
                initial,
                s.initial_backup_digest(),
            ),
            Err(ClaimError::Unsupported(_))
        ));
        s.load_state(StateContext::File, StateSource::Bytes(&saved.0))
            .unwrap();
        assert_eq!(s.active_integrity_claim(), None);
    }
}
