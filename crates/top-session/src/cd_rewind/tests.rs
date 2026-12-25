// SPDX-License-Identifier: MPL-2.0
//! One case per requirement, shared by the Mega CD and 32X CD sessions
//! (`x32cd/tests/rewind.rs`). All media is synthetic.
use super::FieldPicture;
use crate::{
    IntegrityClaim, NativeSession, RewindCapture, RewindResult, SaveWrite, WriteAck,
    rewind::RewindPicture,
};
use alloc::{boxed::Box, vec, vec::Vec};
use core::num::NonZeroU64;
use top_core::{
    CdBios, CdBiosStatus, CdModel, CdRegion, CdToc, CdTrack, MdCd, Mode2Config, System,
    WordRamProfile,
};
use top_host_api::{
    CoreSession, ExecutionPhase, FrameOutputs, HostEvent, HostEventKind, MediaControl, RunControl,
    RunOutcome, StateError, StepUnit, VideoOut,
};

const FIELDS: usize = 10;
const BYTES: usize = 64 << 20;
/// Work RAM offset of the word that only the copied game increments.
const COUNTER: usize = 0x100;

/// A BIOS that starts a sub CPU program, waits, copies a game to work RAM and
/// jumps to it. The sub CPU waits too and then writes `$5A` to backup RAM. The
/// game counts, and paints the backdrop with its count.
pub(crate) fn boot_program() -> Vec<u8> {
    fn long(code: &mut Vec<u16>, address: u32, value: [u16; 2]) {
        let [a, b, c, d] = address.to_be_bytes();
        code.extend([0x23fc, value[0], value[1]]); // MOVE.L #value,address.
        code.extend([u16::from_be_bytes([a, b]), u16::from_be_bytes([c, d])]);
    }
    let sub = [
        0x0007, 0xfff0, 0x0000, 0x0008, // Stack and PC.
        0x203c, 0x0000, 0x7148, 0x5380, 0x66fc, // Wait: D0 = $7148; SUBQ.L; BNE.
        0x13fc, 0x005a, 0x00fe, 0x0001, // MOVE.B #$5A,backup RAM.
        0x60fe, // BRA.S *.
    ];
    let game = [
        0x5279, 0x00ff, 0x0100, // ADDQ.W #1,count.
        0x23fc, 0xc000, 0x0000, 0x00c0, 0x0004, // Address colour 0.
        0x33f9, 0x00ff, 0x0100, 0x00c0, 0x0000, // MOVE.W count,VDP data.
        0x60e4, // BRA.S to the start.
    ];
    let mut code = vec![0x13fc, 2, 0x00a1, 0x2001]; // Request the sub bus.
    for (address, words) in (0x2_0000..).step_by(4).zip(sub.as_chunks::<2>().0) {
        long(&mut code, address, *words);
    }
    code.extend([0x13fc, 1, 0x00a1, 0x2001]); // Release the sub CPU.
    code.extend([0x203c, 0x0000, 0x4e20, 0x5380, 0x66fc]); // Wait in the BIOS.
    for (address, words) in (0xff_0000..).step_by(4).zip(game.as_chunks::<2>().0) {
        long(&mut code, address, *words);
    }
    code.extend([0x4ef9, 0x00ff, 0x0000]); // JMP to the game.
    code.into_iter().flat_map(u16::to_be_bytes).collect()
}

/// Count in work RAM for four fields and a half, then release the sub CPU and
/// read its program RAM, for which the main CPU no longer has the bus. No
/// hardware model answers that, so the run stops.
pub(crate) fn fault_program() -> Vec<u8> {
    let code: [u16; 16] = [
        0x203c, 0x0000, 0x30d4, // MOVE.L #12500,D0.
        0x52b9, 0x00ff, 0x0100, // ADDQ.L #1,count.
        0x5380, 0x66f6, // SUBQ.L #1,D0; BNE to the ADDQ.
        0x13fc, 0x0001, 0x00a1, 0x2001, // MOVE.B #1,$A12001.
        0x3039, 0x0002, 0x0000, // MOVE.W $20000,D0.
        0x60fe, // BRA.S *.
    ];
    code.into_iter().flat_map(u16::to_be_bytes).collect()
}

fn session() -> NativeSession<MdCd> {
    session_with(&boot_program())
}

/// A Mega CD session whose BIOS runs `program` on the main CPU.
pub(crate) fn session_with(program: &[u8]) -> NativeSession<MdCd> {
    let mut rom = vec![0; top_core::CD_BIOS_LEN];
    rom[..8].copy_from_slice(&0x00ff_ff00_0000_0200_u64.to_be_bytes());
    rom[0x200..0x200 + program.len()].copy_from_slice(program);
    let bios = CdBios::new(
        rom.into(),
        CdRegion::Usa,
        CdModel::Model1,
        CdBiosStatus::Candidate,
    )
    .unwrap();
    let discs = [1, 2]
        .map(|id| {
            let track = CdTrack {
                start: 0,
                index_one: 150,
                data: true,
            };
            let toc = CdToc::new(Box::new([track]), 153).unwrap();
            toc.with_fingerprint([id; 32])
        })
        .into();
    let system = System::power_on_mode2_with_discs(
        Mode2Config {
            board: top_core::Board::EARLY_NTSC,
            options: top_core::MdOptions::default(),
            bios,
            phase: 0,
            drive_phase: 0,
            strict: false,
            word: WordRamProfile::default(),
        },
        Box::default(),
        NonZeroU64::MIN,
        discs,
        Some(0),
    )
    .unwrap();
    NativeSession::new_cd(system).unwrap()
}

/// What both sessions offer under the same inherent names.
pub(crate) trait Rewinds: CoreSession + MediaControl {
    fn hash(&mut self) -> top_core::StateHash;
    fn limit(&mut self, bytes: usize, fields: usize) -> bool;
    fn capture(&mut self) -> Option<RewindCapture>;
    fn accept(&mut self, result: RewindResult) -> bool;
    fn back(&mut self, fields: usize) -> Result<(), StateError>;
    fn older(&self) -> usize;
    fn stored(&self) -> (usize, usize, bool);
    fn work_ram(&self) -> &[u8];
    fn bram(&self) -> &[u8];
    fn bram_offer(&mut self) -> Option<SaveWrite>;
    fn bram_saved(&mut self, id: u64) -> bool;
    fn shown(&mut self) -> Option<FieldPicture>;
    fn claim(&mut self, claim: IntegrityClaim);
    fn slot(&mut self) -> Option<Vec<u8>>;
    /// Whether the session holds a recovery slot beside the mirror.
    fn private_slot(&self) -> bool;
    fn load(&mut self, slot: &[u8]);
}

/// The part of [`Rewinds`] whose session methods have the same names.
macro_rules! common {
    () => {
        fn hash(&mut self) -> top_core::StateHash {
            self.state_hash().unwrap()
        }
        fn limit(&mut self, bytes: usize, fields: usize) -> bool {
            self.configure_rewind(bytes, fields)
        }
        fn capture(&mut self) -> Option<$crate::RewindCapture> {
            self.capture_rewind().unwrap()
        }
        fn accept(&mut self, result: $crate::RewindResult) -> bool {
            self.accept_rewind(result)
        }
        fn back(&mut self, fields: usize) -> Result<(), top_host_api::StateError> {
            self.rewind(fields)
        }
        fn older(&self) -> usize {
            self.rewind_available()
        }
        fn stored(&self) -> (usize, usize, bool) {
            self.rewind_storage()
        }
        fn work_ram(&self) -> &[u8] {
            self.system.work_ram()
        }
        fn bram(&self) -> &[u8] {
            self.export_cd_bram()
        }
        fn claim(&mut self, claim: $crate::IntegrityClaim) {
            self.enter_integrity_claim(claim).unwrap();
        }
        fn slot(&mut self) -> Option<Vec<u8>> {
            self.slot_ready().then(|| self.save_slot("").unwrap())
        }
        fn private_slot(&self) -> bool {
            self.staging.recovery.is_some()
        }
    };
}
pub(crate) use common;

impl Rewinds for NativeSession<MdCd> {
    common!();
    fn bram_offer(&mut self) -> Option<SaveWrite> {
        self.save_store_write(crate::SaveStoreId::CdBram).cloned()
    }
    fn bram_saved(&mut self, id: u64) -> bool {
        self.acknowledge_save_store(crate::SaveStoreId::CdBram, id, WriteAck::Complete)
    }
    fn shown(&mut self) -> Option<FieldPicture> {
        FieldPicture::new(&self.picture()?)
    }
    fn load(&mut self, slot: &[u8]) {
        self.load_slot(slot).unwrap();
    }
}

/// Everything a restored cut must bring back.
#[derive(PartialEq)]
struct Cut {
    hash: top_core::StateHash,
    tray: (bool, u32),
    count: [u8; 2],
    bram: u8,
    slot: bool,
    picture: Option<(top_host_api::FieldInfo, crate::HostedRewindPicture)>,
}

impl Cut {
    fn of<S: Rewinds>(s: &mut S) -> Self {
        Self {
            hash: s.hash(),
            tray: (s.ejected(), s.image_index()),
            count: [s.work_ram()[COUNTER], s.work_ram()[COUNTER + 1]],
            bram: s.bram()[0],
            slot: s.slot().is_some(),
            picture: s.shown().map(|picture| picture.restore().unwrap()),
        }
    }
}

struct Sink;
impl top_host_api::AudioSink for Sink {
    fn push(&mut self, _: top_host_api::PcmBatch<'_>) {}
}
impl top_host_api::EffectSink for Sink {
    fn stage(&mut self, _: top_host_api::Effect) {}
}

fn field<S: Rewinds>(s: &mut S) {
    assert_eq!(run(s, ExecutionPhase::Retained), RunOutcome::FrameDone);
}

fn run<S: Rewinds>(s: &mut S, phase: ExecutionPhase) -> RunOutcome {
    let control = RunControl {
        video: true,
        audio: true,
        audio_never_needed: false,
        phase,
    };
    let mut output = FrameOutputs {
        video: VideoOut::None,
        audio: &mut Sink,
        effects: &mut Sink,
    };
    let outcome = s.run_frame(control, &mut output);
    if outcome == RunOutcome::FrameDone {
        assert!(matches!(output.video, VideoOut::Software(_)));
    }
    outcome
}

fn push<S: Rewinds>(s: &mut S, kind: HostEventKind) {
    s.push_event(HostEvent { at: None, kind }).unwrap();
}

fn no_events<S: Rewinds>(_: &mut S, _: usize) {}

/// Run fields `from..FIELDS`, capturing each cut and packing it as the worker does.
fn play<S: Rewinds>(s: &mut S, from: usize, before: impl Fn(&mut S, usize), cuts: &mut Vec<Cut>) {
    let mut counted = None;
    for index in from..FIELDS {
        before(s, index);
        field(s);
        let job = s.capture().expect("each field ends at a new cut");
        assert!(s.capture().is_none(), "one entry per cut");
        let pictures = job.counters().picture_bytes;
        let picture = s.shown().expect("a drawn field").retained_bytes();
        // Packing the previous picture made the count smaller.
        assert!(counted.is_none_or(|before| pictures < before + picture));
        counted = Some(pictures);
        let raw = s.stored().1;
        assert!(s.accept(job.compress().expect("the state packs")));
        assert!(s.stored().1 < raw);
        cuts.push(Cut::of(s));
    }
}

/// Play the script, go back to each target and play the rest again. Entry
/// `n` of the result is the cut after `n` fields.
fn replay<S: Rewinds>(
    s: &mut S,
    before: impl Fn(&mut S, usize) + Copy,
    targets: &[usize],
) -> Vec<Cut> {
    assert!(s.limit(BYTES, 100));
    s.capture().expect("the power-on cut");
    let mut cuts = vec![Cut::of(s)];
    play(s, 0, before, &mut cuts);
    for &target in targets {
        assert_eq!(s.older(), FIELDS);
        s.back(FIELDS - target).unwrap();
        assert!(Cut::of(s) == cuts[target], "restored cut {target}");
        assert_eq!(s.older(), target);
        let mut again = Vec::new();
        play(s, target, before, &mut again);
        assert!(again == cuts[target + 1..], "fields after cut {target}");
    }
    cuts
}

/// The first cut at which `done` holds, which must not be the first or last.
fn change(cuts: &[Cut], done: impl Fn(&Cut) -> bool) -> usize {
    let at = cuts.iter().position(done).expect("the program gets there");
    assert!(at > 1 && at < FIELDS, "changed at cut {at}");
    at
}

pub(crate) fn disc_change<S: Rewinds>(s: &mut S) {
    let swap = |s: &mut S, field| match field {
        3 => {
            push(s, HostEventKind::DiscEjected(true));
            push(s, HostEventKind::DiscIndex(1));
        }
        5 => push(s, HostEventKind::DiscEjected(false)),
        _ => {}
    };
    let cuts = replay(s, swap, &[7, 4, 3, 1]);
    assert_eq!(cuts[3].tray, (false, 0));
    assert_eq!(cuts[4].tray, (true, 1));
    assert_eq!(cuts[7].tray, (false, 1));
}

pub(crate) fn tray_open<S: Rewinds>(s: &mut S) {
    let open = |s: &mut S, field| {
        if field == 4 {
            push(s, HostEventKind::DiscEjected(true));
        }
    };
    let cuts = replay(s, open, &[6, 4]);
    assert_eq!(cuts[4].tray, (false, 0));
    assert_eq!(cuts[5].tray, (true, 0));
}

pub(crate) fn bios_to_game<S: Rewinds>(s: &mut S) {
    let mut probe = Vec::new();
    assert!(s.limit(BYTES, 100));
    s.capture().unwrap();
    probe.push(Cut::of(s));
    play(s, 0, no_events, &mut probe);
    let game = change(&probe, |cut| cut.count != [0; 2]);
    // Back into the BIOS, and forward into the game again.
    s.back(FIELDS - (game - 1)).unwrap();
    assert!(Cut::of(s) == probe[game - 1]);
    assert_eq!(s.work_ram()[..4], [0; 4], "the game is not copied yet");
    let mut again = Vec::new();
    play(s, game - 1, no_events, &mut again);
    assert!(again == probe[game..]);
    // Between two cuts of the running game, whose pictures differ.
    assert_ne!(probe[game + 1].picture, probe[game + 2].picture);
    s.back(FIELDS - (game + 1)).unwrap();
    assert!(Cut::of(s) == probe[game + 1]);
}

pub(crate) fn save_ram_write<S: Rewinds>(s: &mut S) {
    let cuts = replay(s, no_events, &[]);
    let written = change(&cuts, |cut| cut.bram == 0x5a);
    let offer = s.bram_offer().expect("the write reaches the save file");
    assert_eq!(offer.pages()[0].bytes[0], 0x5a);
    assert!(s.bram_saved(offer.id()));
    assert!(s.bram_offer().is_none());

    s.back(FIELDS - (written - 1)).unwrap();
    assert!(Cut::of(s) == cuts[written - 1]);
    assert_eq!(s.bram()[0], 0);
    // The file follows the machine, and keeps a copy of the newer save.
    let offer = s.bram_offer().expect("the older image is offered");
    assert_eq!(offer.pages()[0].bytes[0], 0);
    assert!(offer.backup_before_write());
    assert!(s.bram_saved(offer.id()));

    let mut again = Vec::new();
    play(s, written - 1, no_events, &mut again);
    assert!(again == cuts[written..]);
    let offer = s.bram_offer().expect("the write happens again");
    assert_eq!(offer.pages()[0].bytes[0], 0x5a);
}

/// An input queued at the captured cut is part of it.
pub(crate) fn pending_input<S: Rewinds>(s: &mut S) {
    field(s);
    push(
        s,
        HostEventKind::Pad {
            port: 0,
            buttons: 1,
        },
    );
    assert!(s.limit(BYTES, 100));
    s.capture().unwrap();
    let queued = s.hash();
    let mut hashes = Vec::new();
    for _ in 0..2 {
        field(s);
        s.capture().unwrap();
        hashes.push(s.hash());
    }
    s.back(2).unwrap();
    assert_eq!(s.hash(), queued);
    for expected in hashes {
        field(s);
        assert_eq!(s.hash(), expected);
    }
}

pub(crate) fn claims_refuse<S: Rewinds>(new: impl Fn() -> S) {
    for claim in [
        IntegrityClaim::Hardcore,
        IntegrityClaim::Ranked,
        IntegrityClaim::Verify,
    ] {
        let mut s = new();
        assert!(s.limit(BYTES, 100));
        s.capture().unwrap();
        s.claim(claim);
        assert_eq!(s.stored(), (0, 0, false));
        field(&mut s);
        assert!(s.capture().is_none());
        assert_eq!(s.back(1), Err(StateError::Refused));
        assert!(!s.limit(BYTES, 100));
    }
}

/// A loaded state starts another timeline: its history does not lead there.
pub(crate) fn state_load_clears<S: Rewinds>(s: &mut S) {
    assert!(s.limit(BYTES, 100));
    s.capture().unwrap();
    for _ in 0..3 {
        field(s);
        s.capture().unwrap();
    }
    let slot = s.slot().expect("a whole field");
    let late = {
        field(s);
        s.capture().unwrap()
    };
    assert_eq!(s.older(), 4);
    s.load(&slot);
    assert_eq!((s.older(), s.stored().0), (0, 0));
    assert_eq!(s.back(1), Err(StateError::Invalid));
    // A worker result of the abandoned timeline is not accepted.
    assert!(!s.accept(late.compress().unwrap()));
    assert!(!s.limit(1, 100), "one state does not fit");
    assert!(!s.limit(BYTES, 0));
}

/// ADR-0071 step 7: the mirror is where a stopped confirmed run starts again. A
/// hidden run never saves into it, and no state shows which slot was used.
pub(crate) fn fault_leaves_the_history<S: Rewinds>(new: impl Fn() -> S) {
    let stop = |s: &mut S, phase| {
        let RunOutcome::Stopped(reason) = run(s, phase) else {
            panic!("the access did not stop the fifth field")
        };
        assert!(!reason.device_errors.is_empty());
        (reason.cut, s.hash())
    };
    let mut plain = new();
    for _ in 0..4 {
        field(&mut plain);
    }
    assert!(plain.private_slot());
    let stopped = stop(&mut plain, ExecutionPhase::Retained);

    let mut s = new();
    assert!(s.limit(BYTES, 100));
    s.capture().unwrap();
    let mut cuts = vec![Cut::of(&mut s)];
    for _ in 0..4 {
        field(&mut s);
        s.capture().unwrap();
        cuts.push(Cut::of(&mut s));
    }
    assert!(!s.private_slot(), "the mirror serves a confirmed run");
    assert_eq!(stop(&mut s, ExecutionPhase::Retained), stopped);
    assert_eq!(s.older(), 5);
    s.back(1).unwrap();
    assert!(Cut::of(&mut s) == cuts[4], "after a confirmed stop");

    assert_eq!(stop(&mut s, ExecutionPhase::Speculative), stopped);
    assert!(s.private_slot(), "a hidden run has its own slot");
    s.back(1).unwrap();
    assert!(Cut::of(&mut s) == cuts[4], "after a hidden stop");
    assert_eq!(stop(&mut s, ExecutionPhase::Retained), stopped);
    s.back(4).unwrap();
    assert!(Cut::of(&mut s) == cuts[1], "older cuts");
}

#[test]
fn mega_cd_fault_leaves_the_history() {
    fault_leaves_the_history(|| session_with(&fault_program()));
}

#[test]
fn mega_cd_rewinds_across_a_disc_change() {
    disc_change(&mut session());
}

#[test]
fn mega_cd_rewinds_across_a_tray_open() {
    tray_open(&mut session());
}

#[test]
fn mega_cd_rewinds_across_the_bios_to_game_transition() {
    bios_to_game(&mut session());
}

#[test]
fn mega_cd_rewinds_across_a_save_ram_write() {
    save_ram_write(&mut session());
}

#[test]
fn mega_cd_rewinds_to_a_queued_input() {
    pending_input(&mut session());
}

#[test]
fn mega_cd_claims_refuse_rewind() {
    claims_refuse(session);
}

#[test]
fn mega_cd_state_load_clears_the_history() {
    state_load_clears(&mut session());
}

/// The debugger must not keep a timeline from before the restore.
#[test]
fn mega_cd_rewind_resets_the_debugger_timeline() {
    let mut s = session();
    assert!(s.configure_rewind(BYTES, 10));
    s.capture_rewind().unwrap().unwrap();
    field(&mut s);
    let master = crate::SUB_68K;
    let probe = s.probe().unwrap();
    probe.step(StepUnit::Instruction { master }).unwrap();
    assert!(probe.armed());
    s.rewind(1).unwrap();
    assert!(!s.probe().unwrap().armed());
}
