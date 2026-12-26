// SPDX-License-Identifier: MPL-2.0
//! ADR-0017 T2c and T3, using authored PAC bus writes and admitted top-mmi-synth sides.
use super::*;
use std::{
    num::{NonZeroU8, NonZeroU64},
    sync::atomic::{AtomicUsize, Ordering},
};
use top_core::{CdRegion, LdSide, VbiTable};
use top_host_api::{
    AudioSink, CoreSession, Effect, EffectSink, ExecutionPhase, FrameOutputs, HostEvent,
    HostEventKind, MediaControl, PcmBatch, RunControl, RunOutcome, StateContext, StateError,
    StateSink, StateSource, Time, VideoOut,
};
use top_session::{
    IntegrityClaim,
    mld::{Checkpoint, ClaimError, MldSession, ReplayError},
};

const RETAINED: RunControl = RunControl {
    video: true,
    audio: true,
    audio_never_needed: false,
    phase: ExecutionPhase::Retained,
};

#[path = "../../../../testroms/mld/pac_video.rs"]
mod pac_video;
use pac_video::firmware;
mod t3;

struct Fixture {
    media: Arc<MmiSet>,
    dir: tempfile::TempDir,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t2c.mmi");
        let mut spec = top_mmi_synth::MmiSpec::two_side_reversed_cav_clv();
        // Keep only the regular CAV codes. The drive continues beyond the
        // first displayed picture while the hold prevents a picture change.
        for side in &mut spec.sides {
            side.video.vbi_overrides.clear();
            side.video.stop_active_pictures.clear();
        }
        top_mmi_synth::write_mmi_to_path(&path, &spec).unwrap();
        Self {
            media: Arc::new(MmiSet::open(&path, dir.path()).unwrap()),
            dir,
        }
    }

    fn sides(&self) -> Vec<LdSide> {
        self.media.sides().iter().map(LdSide::from).collect()
    }

    fn start(&self, hold: bool, video: bool) -> (MldSession, Option<Arc<AtomicUsize>>) {
        let worker = video.then(|| DecodeWorker::new(Arc::clone(&self.media)).unwrap());
        let decodes = worker.as_ref().map(|worker| Arc::clone(&worker.decodes));
        let session = Self::start_with(
            hold,
            self.sides(),
            worker.map(|worker| Box::new(worker) as Box<dyn Worker>),
        );
        (session, decodes)
    }

    fn start_with(hold: bool, sides: Vec<LdSide>, worker: Option<Box<dyn Worker>>) -> MldSession {
        MldSession::from_authored_pac(firmware(hold), instance(), sides, Some(0), worker).unwrap()
    }
}

fn instance() -> NonZeroU64 {
    static NEXT_INSTANCE: AtomicUsize = AtomicUsize::new(1);
    let id = NEXT_INSTANCE.fetch_add(1, Ordering::Relaxed) as u64;
    NonZeroU64::new(id).unwrap()
}

/// A session that plays a disc and draws nothing.
pub(crate) fn playing() -> MldSession {
    Fixture::new().start(true, false).0
}

struct Pcm(Vec<[i16; 2]>);
impl AudioSink for Pcm {
    fn push(&mut self, pcm: PcmBatch<'_>) {
        self.0.extend_from_slice(pcm.frames);
    }
}

struct NoEffects;
impl EffectSink for NoEffects {
    fn stage(&mut self, _: Effect) {
        panic!("authored program emits no effects");
    }
}

#[derive(Debug, Eq, PartialEq)]
struct Sample {
    checkpoint: Checkpoint,
    pcm: Vec<[i16; 2]>,
    rgb: Option<u64>,
}

fn run(session: &mut MldSession, video: bool) -> Sample {
    run_with_effects(session, video, &mut NoEffects)
}

fn run_with_effects(session: &mut MldSession, video: bool, effects: &mut dyn EffectSink) -> Sample {
    let mut pcm = Pcm(Vec::new());
    let outcome = session.run_frame(
        RunControl { video, ..RETAINED },
        &mut FrameOutputs {
            video: VideoOut::None,
            audio: &mut pcm,
            effects,
        },
    );
    assert_eq!(outcome, RunOutcome::FrameDone);
    // The driver does this after each field.
    session.capture_rewind().unwrap();
    Sample {
        checkpoint: session.checkpoint().unwrap(),
        pcm: pcm.0,
        rgb: session
            .resolved_video()
            .map(|result| result.unwrap().digest()),
    }
}

#[derive(Default)]
struct Bytes(Vec<u8>);
impl StateSink for Bytes {
    fn write(&mut self, bytes: &[u8]) -> Result<(), StateError> {
        self.0.extend_from_slice(bytes);
        Ok(())
    }
}

fn save(session: &mut MldSession, ctx: StateContext) -> Bytes {
    let mut bytes = Bytes::default();
    session.save_state(ctx, &mut bytes).unwrap();
    bytes
}

#[test]
fn t2c_seek_restores_all_forms_and_cold_decode_resolves_the_held_picture() {
    let fixture = Fixture::new();
    let (mut original, _) = fixture.start(true, true);
    for _ in 0..8 {
        run(&mut original, false);
    }
    let (remaining, _) = original.authored_pac_position();
    assert!((8..=12).contains(&remaining), "seek dwell {remaining}");
    let anchor = original.state_hash().unwrap();
    let mut slot = original.save_slot().unwrap();
    let positional = save(&mut original, StateContext::SameBinary);
    let portable = save(&mut original, StateContext::File);

    let expected: Vec<_> = (0..20).map(|_| run(&mut original, true)).collect();
    let held = fixture.media.sides()[0].identity();
    assert!(original.authored_pac_position().1 > 4);
    assert!(
        expected
            .iter()
            .flat_map(|sample| &sample.pcm)
            .any(|pair| *pair != [0; 2])
    );

    for ctx in [
        None,
        Some(StateContext::SameBinary),
        Some(StateContext::File),
    ] {
        let (mut restored, _) = fixture.start(true, ctx == Some(StateContext::File));
        match ctx {
            None => restored.load_slot(&mut slot).unwrap(),
            Some(ctx) => {
                let bytes = if ctx == StateContext::File {
                    &portable
                } else {
                    &positional
                };
                restored
                    .load_state(ctx, StateSource::Bytes(&bytes.0))
                    .unwrap();
            }
        }
        assert_eq!(restored.state_hash().unwrap(), anchor, "{ctx:?}");
        for sample in &expected {
            let video = ctx == Some(StateContext::File);
            let restored = run(&mut restored, video);
            assert_eq!(restored.checkpoint, sample.checkpoint);
            assert_eq!(restored.pcm, sample.pcm);
            if video {
                assert_eq!(restored.rgb, sample.rgb);
            }
        }
    }

    // Open a new worker after saving under hold. The transport is already
    // past the first picture even though the saved field still selects it.
    let previous = expected.last().unwrap().rgb.unwrap();
    let held_file = save(&mut original, StateContext::File);
    let (mut cold, decodes) = fixture.start(true, true);
    let decodes = decodes.unwrap();
    assert_eq!(decodes.load(Ordering::Relaxed), 0);
    cold.load_state(StateContext::File, StateSource::Bytes(&held_file.0))
        .unwrap();
    let cold_frame = run(&mut cold, true);
    assert_eq!(cold_frame.rgb, Some(previous));
    assert_eq!(cold_frame, run(&mut original, true));
    assert_eq!(decodes.load(Ordering::Relaxed), 1);

    let (mut request_session, _) = fixture.start(true, false);
    request_session
        .load_state(StateContext::File, StateSource::Bytes(&held_file.0))
        .unwrap();
    run(&mut request_session, true);
    let request = request_session.take_mld_request().unwrap();
    let keys: Vec<_> = request.keys().collect();
    assert!(!keys.is_empty());
    assert!(keys.iter().all(|key| *key
        == PictureKey {
            side: held,
            region: LdRegion::Active,
            index: 0
        }));
}

#[test]
fn t2c_prediction_and_rewind_match_the_retained_field_and_discard_future() {
    let fixture = Fixture::new();
    let (mut straight, _) = fixture.start(true, true);
    let (mut session, decodes) = fixture.start(true, true);
    let decodes = decodes.unwrap();
    assert!(session.configure_rewind(24 * 1024 * 1024, 12));
    session.set_run_ahead_depth(Some(NonZeroU8::MIN)).unwrap();
    let mut prior = None;
    for field in 0..23 {
        let expected = run(&mut straight, true);
        let actual = run(&mut session, true);
        assert_eq!(actual.checkpoint, expected.checkpoint);
        assert_eq!(actual.pcm, expected.pcm);
        if let Some(prediction) = prior {
            assert_eq!(Some(prediction), expected.rgb);
        }
        if field == 0 {
            assert!(session.save_store_write().is_none());
        } else if field == 1 {
            let write = session.save_store_write().unwrap();
            assert_eq!(write.pages()[0].bytes[0], 0x35);
            let id = write.id();
            assert!(session.acknowledge_save_store(id, top_session::WriteAck::Complete));
        }
        prior = actual.rgb;
    }
    assert_eq!(decodes.load(Ordering::Relaxed), 1);

    // Rewind onto a field with a sample still pending in the machine. The
    // retained picture/evidence at the anchor must replace the prediction.
    let pad = HostEvent {
        at: Some(Time::md(session.cut().edge + 2_000_000)),
        kind: HostEventKind::Pad {
            port: 0,
            buttons: 0x10,
        },
    };
    straight.push_event(pad.clone()).unwrap();
    session.push_event(pad).unwrap();
    let anchor = run(&mut straight, true);
    run(&mut session, true);
    let next = run(&mut straight, true);
    assert_eq!(run(&mut session, true).checkpoint, next.checkpoint);
    let compressed_future = session.capture_rewind().unwrap().unwrap().compress();
    session.begin_swap_movie();
    session.set_ejected(true).unwrap();
    session.set_image_index(1).unwrap();
    session.set_ejected(false).unwrap();
    run(&mut session, true);
    session.rewind(2).unwrap();
    assert_eq!(session.checkpoint().unwrap(), anchor.checkpoint);
    assert_eq!(
        session.resolved_video().unwrap().unwrap().digest(),
        anchor.rgb.unwrap()
    );
    assert_eq!(session.image_index(), 0);
    assert_eq!(session.finish_swap_movie(), None);
    if let Some(result) = compressed_future {
        assert!(!session.accept_rewind(result));
    }
    let rerun = run(&mut session, true);
    assert_eq!(rerun.checkpoint, next.checkpoint);
    assert_eq!(rerun.pcm, next.pcm);
}

#[test]
fn t2c_ordered_media_and_vbi_are_load_keys_compositor_only_a_replay_key() {
    let fixture = Fixture::new();
    let (mut first, _) = fixture.start(true, false);
    let first_frame = run(&mut first, false);
    let (mut slot, positional, portable) = (
        first.save_slot().unwrap(),
        save(&mut first, StateContext::Netplay),
        save(&mut first, StateContext::File),
    );
    let mut reordered = fixture.sides();
    reordered.reverse();
    for (i, side) in reordered.iter_mut().enumerate() {
        side.sequence = u32::try_from(i).unwrap() + 1;
    }
    let mut changed_vbi = fixture.sides();
    let mut pictures = changed_vbi[0].vbi.pictures().to_vec();
    pictures[0].field_a.code ^= 1;
    changed_vbi[0].vbi = VbiTable::new(pictures.into_boxed_slice());
    for sides in [reordered, changed_vbi] {
        let mut foreign = Fixture::start_with(true, sides, None);
        let before = foreign.state_hash().unwrap();
        assert_eq!(foreign.load_slot(&mut slot), Err(StateError::Incompatible));
        for (ctx, bytes) in [
            (StateContext::Netplay, &positional),
            (StateContext::File, &portable),
        ] {
            assert_eq!(
                foreign.load_state(ctx, StateSource::Bytes(&bytes.0)),
                Err(StateError::Incompatible)
            );
        }
        assert_eq!(foreign.state_hash().unwrap(), before);
        assert_eq!(foreign.cut(), Time::md(0));
        assert!(foreign.save_store_write().is_none());
    }
    let identity = first.replay_identity();
    let mut different = identity;
    different.compositor += 1;
    let (mut peer, _) = fixture.start(true, false);
    assert_eq!(run(&mut peer, false), first_frame);
    assert_eq!(
        peer.check_replay(different, first_frame.checkpoint),
        Err(ReplayError::Identity)
    );
    peer.load_state(StateContext::File, StateSource::Bytes(&portable.0))
        .unwrap();
    let next = run(&mut first, false);
    assert_eq!(run(&mut peer, false), next);
    assert!(peer.check_replay(identity, next.checkpoint).is_ok());
    let mut mismatched = next.checkpoint;
    mismatched.evidence.as_mut().unwrap().aud1 = None;
    let Err(ReplayError::Diverged(report)) = peer.check_replay(identity, mismatched) else {
        panic!("missing audio evidence passed the peer/movie check");
    };
    assert_eq!(report.actual_cut, next.checkpoint.cut);
    assert_eq!(report.actual_evidence, next.checkpoint.evidence);

    let (mut unsupported, _) = fixture.start(true, false);
    let initial = unsupported.state_hash().unwrap();
    let backup = unsupported.initial_backup_digest();
    for claim in [
        IntegrityClaim::Verify,
        IntegrityClaim::Hardcore,
        IntegrityClaim::Ranked,
    ] {
        assert!(matches!(
            unsupported.enter_integrity_claim(claim, identity, initial, backup),
            Err(ClaimError::Unsupported(_))
        ));
    }
}

#[test]
fn t2c_recorded_tray_and_side_events_use_exact_cuts_and_order() {
    let fixture = Fixture::new();
    let (mut source, _) = fixture.start(true, false);
    let (mut replay, _) = fixture.start(true, false);
    run(&mut source, false);
    run(&mut replay, false);
    source.begin_swap_movie();
    assert!(source.set_image_index(1).is_err());
    let cut = source.cut();
    assert!(
        source
            .push_event(HostEvent {
                at: Some(Time::md(cut.edge - 1)),
                kind: HostEventKind::DiscEjected(true)
            })
            .is_err()
    );
    source.set_ejected(true).unwrap();
    assert!(source.set_ejected(true).is_err());
    source.set_image_index(1).unwrap();
    source.set_ejected(false).unwrap();
    let movie = source.finish_swap_movie().unwrap();
    assert_eq!(movie.events.len(), 3);
    for i in 0..movie.events.len() {
        assert_eq!(movie.events[i].at, cut);
        replay.replay_swap_event(&movie, i).unwrap();
    }
    assert_eq!(replay.image_index(), 1);
    assert_eq!(run(&mut source, false), run(&mut replay, false));

    assert!(source.configure_rewind(12 * 1024 * 1024, 4));
    source.begin_swap_movie();
    source.set_ejected(true).unwrap();
    let recorded_cut = source.cut();
    run(&mut source, false);
    source.set_image_index(0).unwrap();
    source.set_ejected(false).unwrap();
    run(&mut source, false);
    source.rewind(2).unwrap();
    assert_eq!(source.cut(), recorded_cut);
    assert!(source.ejected());
    assert_eq!(source.image_index(), 1);
    let movie = source.finish_swap_movie().unwrap();
    assert_eq!(movie.events.len(), 1);
    assert_eq!(movie.events[0].swap, top_session::CdSwap::Tray(true));
}

struct KeyLog {
    worker: DecodeWorker,
    keys: Arc<std::sync::Mutex<Vec<PictureKey>>>,
}

impl Worker for KeyLog {
    fn present(&mut self, request: Request) -> Completion {
        let mut seen = self.keys.lock().unwrap();
        for key in request.keys() {
            if !seen.contains(&key) {
                seen.push(key);
            }
        }
        drop(seen);
        self.worker.present(request)
    }
}

#[test]
fn t2c_changed_picture_prediction_and_oldest_rewind_anchor() {
    let fixture = Fixture::new();
    let (mut straight, _) = fixture.start(false, true);
    let worker = DecodeWorker::new(Arc::clone(&fixture.media)).unwrap();
    let decodes = Arc::clone(&worker.decodes);
    let keys = Arc::default();
    let mut session = Fixture::start_with(
        false,
        fixture.sides(),
        Some(Box::new(KeyLog {
            worker,
            keys: Arc::clone(&keys),
        })),
    );
    session.set_run_ahead_depth(Some(NonZeroU8::MIN)).unwrap();
    let mut current = run(&mut straight, true);
    let mut previous_distinct = 0;
    for _ in 0..32 {
        let next = run(&mut straight, true);
        let prediction = run(&mut session, true);
        assert_eq!(prediction.checkpoint, current.checkpoint);
        assert_eq!(prediction.pcm, current.pcm);
        assert_eq!(prediction.rgb, next.rgb);
        let distinct = keys.lock().unwrap().len();
        assert_eq!(decodes.load(Ordering::Relaxed), distinct);
        if previous_distinct == 1 && distinct == 2 {
            assert_ne!(current.rgb, next.rgb);
            // The ring is starting while the displayed picture is ahead.
            // Its first anchor must carry the actual retained picture.
            assert!(session.configure_rewind(12 * 1024 * 1024, 4));
            session.set_run_ahead_depth(None).unwrap();
            assert_eq!(run(&mut session, true), next);
            session.rewind(1).unwrap();
            assert_eq!(session.checkpoint().unwrap(), current.checkpoint);
            assert_eq!(
                session.resolved_video().unwrap().unwrap().digest(),
                current.rgb.unwrap(),
            );
            assert_eq!(run(&mut session, true), next);
            assert_eq!(keys.lock().unwrap().len(), 2);
            assert_eq!(decodes.load(Ordering::Relaxed), 2);
            return;
        }
        current = next;
        previous_distinct = distinct;
    }
    panic!("expected CAV playback to select two visibly different pictures");
}

fn flush_bram(session: &mut MldSession, path: &std::path::Path, backup: bool) {
    use crate::io_worker::SaveWorker;
    let write = session.save_store_write().unwrap();
    assert_eq!(write.backup_before_write(), backup);
    let mut image = std::fs::read(path).unwrap_or_else(|error| {
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
        assert_eq!(
            write
                .pages()
                .iter()
                .map(|page| page.bytes.len())
                .sum::<usize>(),
            top_core::CD_BRAM_LEN
        );
        vec![0; top_core::CD_BRAM_LEN]
    });
    for page in write.pages() {
        image[page.offset..page.offset + page.bytes.len()].copy_from_slice(&page.bytes);
    }
    let id = write.id();
    let worker = SaveWorker::start_writing(path.to_path_buf()).unwrap();
    worker.write_bram((id, image), backup).unwrap();
    let (ack, result) = worker.replies.recv().unwrap();
    result.unwrap();
    assert_eq!(ack, id);
    assert!(session.acknowledge_save_store(id, top_session::WriteAck::Complete));
    worker.close().unwrap();
}

#[test]
fn t2c_bram_restore_backs_up_the_regional_file_and_creates_a_missing_one() {
    use std::fs;
    use top_core::CD_BRAM_LEN;

    let fixture = Fixture::new();
    let (mut session, _) = fixture.start(true, false);
    let path = fixture.dir.path().join(CdRegion::Usa.bram_filename());
    let blank = [0; CD_BRAM_LEN];
    fs::write(&path, blank).unwrap();
    session.load_initial_cd_bram(&blank).unwrap();
    run(&mut session, false);
    let mut before_write = session.save_slot().unwrap();
    assert!(session.configure_rewind(12 * 1024 * 1024, 4));
    run(&mut session, false);
    flush_bram(&mut session, &path, false);
    let game_save = fs::read(&path).unwrap();
    assert_eq!(game_save[0], 0x35);
    let after_write = save(&mut session, StateContext::File);

    session.rewind(1).unwrap();
    flush_bram(&mut session, &path, true);
    assert_eq!(fs::read(&path).unwrap(), blank);

    run(&mut session, false);
    flush_bram(&mut session, &path, false);
    session.load_slot(&mut before_write).unwrap();
    flush_bram(&mut session, &path, true);
    assert_eq!(fs::read(&path).unwrap(), blank);

    let backups = fs::read_dir(fixture.dir.path().join("backups"))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert_eq!(backups.len(), 2);
    for backup in backups {
        assert_eq!(fs::read(backup.path()).unwrap(), game_save);
    }

    let missing_dir = tempfile::tempdir().unwrap();
    let missing = missing_dir.path().join(CdRegion::Usa.bram_filename());
    let (mut restored, _) = fixture.start(true, false);
    restored
        .load_state(StateContext::File, StateSource::Bytes(&after_write.0))
        .unwrap();
    flush_bram(&mut restored, &missing, true);
    assert_eq!(fs::read(missing).unwrap(), game_save);
    assert!(!missing_dir.path().join("backups").exists());
}
