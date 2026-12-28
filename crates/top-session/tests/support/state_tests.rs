// SPDX-License-Identifier: MPL-2.0
use super::*;
use crate::{GuardError, WriteAck, guarded_load, inspect_slot};
use std::io::{Read, Write};
use std::process::{Command, Stdio};
use top_state::file::Directory;

fn native() -> NativeSession<Md> {
    NativeSession::new(load(&idle(), false, 1))
}

fn hash(s: &mut NativeSession<Md>) -> u64 {
    let (mut scratch, mut cache) = s.system.hash_tools();
    s.system.state_hash(&mut scratch, &mut cache).unwrap()
}

fn step(s: &mut NativeSession<Md>, phase: ExecutionPhase) -> FrameDigests {
    let mut sink = Sink {
        first: s.system.audio_position(),
        frames: Vec::new(),
    };
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut sink,
        effects: &mut Effects,
    };
    assert_eq!(
        s.run_frame(RunControl { phase, ..RUN }, &mut out),
        RunOutcome::FrameDone
    );
    s.digests().unwrap()
}

#[derive(Default)]
struct Bytes(Vec<u8>);
impl StateSink for Bytes {
    fn write(&mut self, data: &[u8]) -> Result<(), StateError> {
        self.0.extend_from_slice(data);
        Ok(())
    }
}

fn save(s: &mut NativeSession<Md>, ctx: StateContext) -> Vec<u8> {
    let mut bytes = Bytes::default();
    assert_eq!(s.save_state(ctx, &mut bytes), Ok(StateToken::Unmanaged));
    bytes.0
}

#[test]
fn native_mode4_field_and_file_resume_with_retained_h40() {
    let mut rom = idle();
    // Load the register words through the 68000 control port, then stop the CPU.
    let mut program = vec![0x41f9_u16, 0x00c0, 4];
    for register in [0x8104, 0x8c81, 0x8004, 0x8140] {
        program.extend([0x30bc, register]);
    }
    program.extend([0x4e72, 0x2700]);
    for (dst, word) in rom[0x200..].chunks_exact_mut(2).zip(program) {
        dst.copy_from_slice(&word.to_be_bytes());
    }
    for pal in [false, true] {
        let mut session = NativeSession::new(load(&rom, pal, 1));
        step(&mut session, RUN.phase);
        step(&mut session, RUN.phase);
        assert_eq!(session.video_columns(), 32);
        assert_eq!(session.system.video_active_area().1, 192);
        let saved = save(&mut session, StateContext::File);
        let mut resumed = NativeSession::new(load(&rom, pal, 2));
        resumed
            .load_state(StateContext::File, StateSource::Bytes(&saved))
            .unwrap();
        let start = session.cut().edge;
        assert_eq!(step(&mut resumed, RUN.phase), step(&mut session, RUN.phase));
        assert_eq!(
            session.cut().edge - start,
            10_260 * if pal { 313 } else { 262 }
        );
        assert_eq!(hash(&mut resumed), hash(&mut session));
        assert!(
            crate::settings::fired_video_hack_titles(session.fired_video_hacks())
                .all(|(id, _)| id != "HACK-0013")
        );
    }
}

#[test]
fn deferred_slot_thumbnail_matches_the_resolved_field_bytes() {
    let (mut direct, mut deferred) = (native(), native());
    direct.set_dac_profile(SYNTHETIC);
    deferred.set_dac_profile(SYNTHETIC);
    deferred.defer_video(None);
    let mut directory = Directory::new(128);
    for _ in 0..2 {
        assert_eq!(step(&mut direct, RUN.phase), step(&mut deferred, RUN.phase));
        assert!(deferred.surface_digest().is_none());
        let expected = direct.save_slot("field").unwrap();
        let actual = deferred.save_slot("field").unwrap();
        let expected = inspect_slot(&expected, &mut directory)
            .unwrap()
            .thumbnail_rgb
            .to_vec();
        assert!(expected.iter().any(|&v| v != 0));
        assert_eq!(
            inspect_slot(&actual, &mut directory).unwrap().thumbnail_rgb,
            expected
        );
    }
}

#[test]
fn deferred_video_off_seals_nothing() {
    let mut s = native();
    s.set_dac_profile(SYNTHETIC);
    s.defer_video(None);
    let mut sink = Sink {
        first: s.system.audio_position(),
        frames: Vec::new(),
    };
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut sink,
        effects: &mut Effects,
    };
    let ctl = RunControl {
        video: false,
        ..RUN
    };
    assert_eq!(s.run_frame(ctl, &mut out), RunOutcome::FrameDone);
    assert_eq!(out.video, VideoOut::None);
    assert!(s.sealed_video().is_none() && s.staging.deferred.latest.is_none());
    step(&mut s, RUN.phase);
    assert!(s.sealed_video().is_some());
}

#[test]
fn deferred_partial_field_after_load_or_profile_change_keeps_no_older_rows() {
    const OTHER: DacProfile = DacProfile {
        id: "test/2",
        tables: &[DacTable {
            source: SourceId(0),
            colour_bits: 0,
            rgb: &[0x0044_5566],
        }],
    };
    for load in [true, false] {
        let mut s = native();
        s.set_dac_profile(SYNTHETIC);
        s.defer_video(None);
        step(&mut s, RUN.phase);
        let pos = save(&mut s, StateContext::SameInstance);
        step(&mut s, RUN.phase);
        let profile = if load {
            s.load_state(StateContext::SameInstance, StateSource::Bytes(&pos))
                .unwrap();
            SYNTHETIC
        } else {
            s.set_dac_profile(OTHER);
            OTHER
        };
        s.pause_handle().unwrap().request();
        let mut sink = Sink {
            first: s.system.audio_position(),
            frames: Vec::new(),
        };
        let mut out = FrameOutputs {
            video: VideoOut::None,
            audio: &mut sink,
            effects: &mut Effects,
        };
        assert!(matches!(s.run_frame(RUN, &mut out), RunOutcome::Stopped(_)));
        let field = s.field().unwrap();
        let rows = s.system.video_field_rows(field.info.parity);
        assert!(!field.info.complete && field.lines.len() < usize::from(rows.0) + 1);
        // The session clears its picture on both changes, so rows the
        // partial field lacks are blank, never the older picture's.
        let mut expected = Surface::md();
        expected.set_md_raster_order(rows.0, rows.1);
        expected.resolve(&field, profile);
        expected.set_active_area(s.crop_active.then(|| s.system.video_active_area()));
        let packet = s.sealed_video().unwrap();
        let mut shown = Surface::md();
        assert_eq!(packet.resolve(&mut shown), expected.frame(&field.info));
    }
}

/// `slot_ready` is the shell's reason to disable Save (reference 334, Q89): it holds
/// exactly where `save_slot` encodes.
#[test]
fn slot_ready_answers_what_save_slot_does() {
    use top_host_api::{Probe, StepUnit};
    let run = |s: &mut NativeSession<Md>| {
        let mut sink = Sink {
            first: s.system.audio_position(),
            frames: Vec::new(),
        };
        let mut out = FrameOutputs {
            video: VideoOut::None,
            audio: &mut sink,
            effects: &mut Effects,
        };
        s.run_frame(RUN, &mut out)
    };
    // `BRA.S *` in place of the idle program's STOP, so instructions retire.
    let mut rom = idle();
    rom[0x200..0x202].copy_from_slice(&[0x60, 0xfe]);
    let mut s = NativeSession::new(load(&rom, false, 1));
    assert!(!s.slot_ready());
    step(&mut s, RUN.phase);
    assert!(s.slot_ready());
    s.step(StepUnit::Instruction {
        master: crate::M68K,
    })
    .unwrap();
    let RunOutcome::Stopped(stop) = run(&mut s) else {
        panic!("an instruction step stops");
    };
    assert!(!stop.field_finalized);
    assert!(!s.slot_ready());
    assert!(matches!(s.save_slot("inside"), Err(StateError::Invalid)));
    // Step field runs to the end of this field, where a save is possible.
    s.step(StepUnit::Field).unwrap();
    assert!(matches!(run(&mut s), RunOutcome::Stopped(_)));
    assert!(s.slot_ready());
    let bytes = s.save_slot("at the end").unwrap();
    // A load lands on that field boundary but drops the completed picture,
    // so a save is refused there too: the shell's reason must name the
    // picture, not the cut (reference 337).
    let boundary = s.cut();
    s.load_slot(&bytes).unwrap();
    assert_eq!(s.cut(), boundary);
    assert!(!s.slot_ready());
    assert!(matches!(
        s.save_slot("after load"),
        Err(StateError::Invalid)
    ));
    step(&mut s, RUN.phase);
    assert!(s.slot_ready());
}

#[test]
fn slot_listing_replay_and_one_level_of_undo() {
    let mut s = native();
    assert!(s.save_slot("before first field").is_err());
    step(&mut s, RUN.phase);
    let bytes = s.save_slot("slot one").unwrap();
    let mut directory = Directory::new(128);
    let info = inspect_slot(&bytes, &mut directory).unwrap();
    assert_eq!(
        (info.field, info.label, info.content),
        (0, "slot one", s.system.content_hash())
    );
    assert_eq!(info.thumbnail_rgb.len(), 96 * 72 * 3);
    let expected = [step(&mut s, RUN.phase), step(&mut s, RUN.phase)];
    let at_load = hash(&mut s);
    let pos = save(&mut s, StateContext::SameBinary);
    s.load_slot(&bytes).unwrap();
    assert!(s.surface_digest().is_none());
    let mut damaged = bytes.clone();
    damaged.push(0);
    assert!(inspect_slot(&damaged, &mut directory).is_err());
    assert!(s.load_slot(&damaged).is_err());
    assert_eq!(expected, [step(&mut s, RUN.phase), step(&mut s, RUN.phase)]);
    step(&mut s, RUN.phase);
    s.undo_load().unwrap();
    assert_eq!((s.next_index, hash(&mut s)), (3, at_load));
    assert!(s.undo_load().is_err());
    let expected = step(&mut s, RUN.phase);
    s.load_state(StateContext::Netplay, StateSource::Bytes(&pos))
        .unwrap();
    assert_eq!(expected, step(&mut s, RUN.phase));
}

#[test]
fn refused_native_load_preserves_live_hash_for_both_forms() {
    let mut s = native();
    step(&mut s, RUN.phase);
    let mut file = save(&mut s, StateContext::File);
    let mut pos = save(&mut s, StateContext::SameInstance);
    // Corrupt a late checksum and the Positional clock domain, respectively.
    *file.last_mut().unwrap() ^= 1;
    pos[38] = 1;
    step(&mut s, RUN.phase);
    let expected = hash(&mut s);
    assert!(s.caps().preserves_state_on_load_failure);
    for (ctx, image) in [
        (StateContext::File, file),
        (StateContext::SameInstance, pos),
    ] {
        assert!(matches!(
            guarded_load(&mut s, ctx, StateSource::Bytes(&image)),
            Err(GuardError::Load(_))
        ));
        assert_eq!(hash(&mut s), expected);
    }
}

// Replace the chunk `tag` of the File image `into` with the same chunk of
// `from`, an image of the same machine at another instant. Each chunk
// carries its own checksum, so only the composition's checks can tell.
fn transplant(into: &mut [u8], from: &[u8], tag: [u8; 4]) {
    let find = |bytes: &[u8]| {
        let mut at = 22;
        loop {
            let len = u32::from_be_bytes(bytes[at + 19..at + 23].try_into().unwrap()) as usize;
            if bytes[at..at + 4] == tag {
                break at..at + 23 + len + 8;
            }
            at += 23 + len + 8;
        }
    };
    let (to, src) = (find(into), find(from));
    assert_eq!(to.len(), src.len());
    into[to].copy_from_slice(&from[src]);
}

// reference 174 O11 on every load path: a slot and a File whose 68000 comes from an
// earlier instant, and a Positional image whose cut does, are refused by
// `validate_image` before commit. The machine, the field numbering and the
// undo of the last slot load survive.
#[test]
fn images_mixing_two_instants_are_refused_on_every_load_path() {
    let mut s = native();
    let mut images = Vec::new();
    for _ in 0..2 {
        step(&mut s, RUN.phase);
        let cut = s.cut().edge;
        images.push((
            cut,
            s.save_slot("").unwrap(),
            save(&mut s, StateContext::File),
            save(&mut s, StateContext::SameInstance),
        ));
    }
    let [
        (early, early_slot, early_file, _),
        (late, mut slot, mut file, mut pos),
    ] = <[_; 2]>::try_from(images).unwrap();
    transplant(&mut slot, &early_slot, *b"M68K");
    transplant(&mut file, &early_file, *b"M68K");
    let at = pos[38..48]
        .windows(8)
        .position(|edge| edge == late.to_be_bytes())
        .unwrap()
        + 38;
    pos[at..at + 8].copy_from_slice(&early.to_be_bytes());

    let before_load = (s.next_index, hash(&mut s));
    s.load_slot(&early_slot).unwrap();
    step(&mut s, RUN.phase);
    let live = (s.next_index, s.cut(), hash(&mut s));
    // The composition's check is what refuses them.
    let mut tools = s.system.file_tools(0).unwrap();
    assert_eq!(
        s.system.load_file(&file, &mut tools).unwrap_err(),
        top_state::file::Error::Scalar(top_state::StateError::InvalidScalar)
    );
    let mut scratch = s.system.state_scratch();
    assert_eq!(
        s.system.decode(&pos, &mut scratch),
        Err(top_state::StateError::InvalidScalar)
    );
    assert_eq!(s.load_slot(&slot), Err(StateError::Invalid));
    for (ctx, image) in [
        (StateContext::File, &file),
        (StateContext::SameInstance, &pos),
    ] {
        assert_eq!(
            guarded_load(&mut s, ctx, StateSource::Bytes(image)),
            Err(GuardError::Load(StateError::Invalid)),
            "{ctx:?}"
        );
    }
    assert_eq!((s.next_index, s.cut(), hash(&mut s)), live);
    s.undo_load().unwrap();
    assert_eq!((s.next_index, hash(&mut s)), before_load);
}

#[test]
fn closing_integrity_mode_detaches_the_debugger() {
    use top_host_api::{Probe, Rule, RuleSelector, StepUnit};

    let mut session = native();
    session
        .set_rule(Rule {
            source: crate::M68K,
            selector: RuleSelector::Instruction { pc: 0x200 },
        })
        .unwrap();
    session
        .step(StepUnit::Instruction {
            master: crate::M68K,
        })
        .unwrap();
    session.pause_handle().unwrap().request();
    assert!(session.armed());
    session.set_integrity_mode(true).unwrap();
    assert!(session.integrity_mode());
    assert!(!session.armed());
    assert!(session.rules().is_empty());
    assert!(session.probe().is_none());
    let cut = session.cut();
    step(&mut session, RUN.phase);
    assert!(session.cut().edge > cut.edge);
    session.set_integrity_mode(false).unwrap();
    assert!(!session.armed());
    assert!(session.probe().is_some());
}

#[test]
fn all_mutation_entries_check_the_forced_gate() {
    let mut s = native();
    step(&mut s, RUN.phase);
    let bytes = s.save_slot("").unwrap();
    s.load_slot(&bytes).unwrap();
    let at = hash(&mut s);
    s.integrity_gate.forced = true;
    // ADR-0005 §10.3: a hack toggle is machine-altering.
    assert_eq!(
        s.push_event(HostEvent {
            at: None,
            kind: HostEventKind::Option {
                key: "md_strict_video".into(),
                value: "on".into(),
            },
        }),
        Err(EventError::Refused)
    );
    for ctx in [
        StateContext::File,
        StateContext::SameInstance,
        StateContext::SameBinary,
        StateContext::Netplay,
        StateContext::SameInstanceManaged,
    ] {
        assert_eq!(
            s.load_state(ctx, StateSource::Bytes(&bytes)),
            Err(StateError::Refused)
        );
    }
    assert_eq!(s.load_slot(&bytes), Err(StateError::Refused));
    assert_eq!(s.undo_load(), Err(StateError::Refused));
    assert_eq!(hash(&mut s), at);
    assert_eq!(s.settings().value("md_strict_video"), Some("off"));
    // Recorded host events stay admitted: pads, a warm reset, a port change
    // and a configuration option.
    for kind in [
        HostEventKind::Pad {
            port: 0,
            buttons: 1,
        },
        HostEventKind::Reset(ResetKind::Soft),
        HostEventKind::Option {
            key: "md_region".into(),
            value: "pal".into(),
        },
        // Final presentation is admitted too.
        HostEventKind::Option {
            key: "dac_profile".into(),
            value: PLACEHOLDER.id.into(),
        },
    ] {
        assert_eq!(s.push_event(HostEvent { at: None, kind }), Ok(()));
    }
    assert_eq!(s.ports().set_device(0, 513), Ok(()));
    // A state save carries no authority and stays admitted.
    save(&mut s, StateContext::File);
    s.integrity_gate.forced = false;
    s.undo_load().unwrap();
}

#[test]
fn session1_existing_md_file_from_origin_main() {
    // Produced at d882140f6105488861efb0f66f566992753f67c3 by running one
    // retained field with native()'s synthetic idle() cartridge and then
    // calling save(&mut session, StateContext::File).
    let fixture = include_bytes!("../fixtures/md-file-d882140f.topstate");
    let mut session = native();
    let boot = session.cut();
    session
        .load_state(StateContext::File, StateSource::Bytes(fixture))
        .unwrap();
    assert!(session.cut().edge > boot.edge);
    let saved = save(&mut session, StateContext::File);
    // MACH v4 adds the selector. A migrated v3 image must produce a
    // canonical current image and preserve its complete machine state.
    let mut restored = native();
    restored
        .load_state(StateContext::File, StateSource::Bytes(&saved))
        .unwrap();
    assert_eq!(hash(&mut restored), hash(&mut session));
    assert_eq!(save(&mut restored, StateContext::File), saved);
}

#[test]
fn fresh_process_file_round_trip() {
    const CHILD: &str = "TOP_F3B_FILE_READER";
    let mut s = native();
    if env::var_os(CHILD).is_some() {
        let mut bytes = Vec::new();
        std::io::stdin().read_to_end(&mut bytes).unwrap();
        let (expected, file) = bytes.split_first_chunk::<8>().unwrap();
        s.load_state(StateContext::File, StateSource::Bytes(file))
            .unwrap();
        assert_eq!(hash(&mut s), u64::from_be_bytes(*expected));
        assert_eq!(save(&mut s, StateContext::File), file);
        return;
    }
    step(&mut s, RUN.phase);
    let mut child = Command::new(env::current_exe().unwrap())
        .args([
            "--exact",
            "md::tests::state_tests::fresh_process_file_round_trip",
        ])
        .env(CHILD, "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut pipe = child.stdin.take().unwrap();
    pipe.write_all(&hash(&mut s).to_be_bytes()).unwrap();
    pipe.write_all(&save(&mut s, StateContext::File)).unwrap();
    drop(pipe);
    let result = child.wait_with_output().unwrap();
    assert!(
        result.status.success(),
        "{}",
        alloc::string::String::from_utf8_lossy(&result.stdout)
    );
    assert!(result.stdout.windows(8).any(|s| s == b"1 passed"));
}

// Single-source boot countdown and SPI model (top-cart mapper §6, U-0168).
#[test]
fn pier_solar_override_runs_banked_code_and_persists_spi_writes() {
    use top_core::{
        MdLoadError,
        cartridge::{CartError, ProfileReason},
    };

    let mut rom = fixture::header();
    rom[4..8].copy_from_slice(&0x200_u32.to_be_bytes());
    rom.resize(0x200, 0);
    rom[0x100..0x110].copy_from_slice(b"SEGA MEGA DRIVE ");
    rom[0x183..0x18e].copy_from_slice(b"T-574023-01");
    // Three MOVE.B $018100,D0 reads open the image. Select bank 15
    // in the first window and jump there. Only that bank writes the save.
    for _ in 0..3 {
        fixture::emit(&mut rom, &[0x1039, 0x0001, 0x8100]);
    }
    fixture::write(&mut rom, 0xa1_3001, 2, false);
    fixture::write(&mut rom, 0xa1_3003, 0xff, false);
    fixture::emit(&mut rom, &[0x4ef9, 0x0028, 0]);
    rom.resize(0x78_0000, 0);
    // WREN, then WRITE to the last address of the compatibility EEPROM.
    for command in [&[6_u16][..], &[2, 0xff, 0xff, 0x5a]] {
        for &byte in command {
            for bit in (0..8).rev() {
                let pins = 4 | ((byte >> bit) & 1);
                fixture::write(&mut rom, 0xa1_3009, pins, false);
                fixture::write(&mut rom, 0xa1_3009, pins | 2, false);
            }
        }
        fixture::write(&mut rom, 0xa1_3009, 12, false);
    }
    fixture::emit(&mut rom, &[0x60fe]);
    rom.resize(0x80_0000, 0);

    let mut settings = MdSettings::new(Board::EARLY_NTSC, MdOptions::default());
    assert_eq!(
        settings.board_in_use(&rom, Format::Raw),
        Err(MdLoadError::NeedsBoardProfile(ProfileReason::SerialEeprom))
    );
    assert!(settings.set_cartridge_board("pier-solar"));
    let load = |save: Option<&[u8]>| {
        settings.load_with_save(&rom, Format::Raw, Box::new([]), &[], NonZeroU64::MIN, save)
    };
    let mut session = load(None).unwrap();
    let mut expected = vec![0xff; 0x1_0000];
    assert_eq!(session.persisted_save(), expected);
    step(&mut session, RUN.phase);
    let write = session.save_write().unwrap();
    assert_eq!(write.pages().len(), 1);
    assert_eq!(write.pages()[0].offset, expected.len() - top_state::PAGE);
    let id = write.id();
    assert_eq!(session.persisted_save(), expected);
    assert!(session.acknowledge_save(id, WriteAck::Complete));
    expected[0xffff] = 0x5a;
    assert_eq!(session.persisted_save(), expected);
    let mut reopened = load(Some(session.persisted_save())).unwrap();
    assert_eq!(reopened.persisted_save(), expected);
    assert_eq!(reopened.system.export_save().unwrap(), expected);
    step(&mut reopened, RUN.phase);
    assert!(reopened.save_write().is_none());
    assert!(matches!(
        load(Some(&expected[..4096])),
        Err(MdLoadError::Cartridge(CartError::SaveLength))
    ));
}

#[test]
fn only_wholly_acknowledged_confirmed_pages_advance_the_image() {
    let mut rom = idle();
    rom[0x1b0..0x1bc].copy_from_slice(b"RA\xe0\x20\x00\x20\x00\x00\x00\x20\x2f\xff");
    let mut s = NativeSession::new(load(&rom, false, 1));
    let before = s.persisted_save().to_vec();
    let mut changed = before.clone();
    changed[0] ^= 1;
    changed[2 * top_state::PAGE] ^= 1;
    s.system.import_save(&changed).unwrap();
    step(&mut s, ExecutionPhase::Speculative);
    assert!(s.save_write().is_none());
    step(&mut s, RUN.phase);
    let first = s.save_write().unwrap().clone();
    assert_eq!(
        first.pages().iter().map(|p| p.offset).collect::<Vec<_>>(),
        [0, 2 * top_state::PAGE]
    );
    assert_eq!(s.persisted_save(), before);
    assert_eq!(s.save_write(), Some(&first));
    assert!(s.acknowledge_save(first.id(), WriteAck::Incomplete));
    let retry = s.save_write().unwrap().clone();
    assert_eq!(retry.pages(), first.pages());
    assert_eq!(s.persisted_save(), before);
    s.system.import_save(&before).unwrap();
    step(&mut s, RUN.phase);
    assert!(!s.acknowledge_save(first.id(), WriteAck::Complete));
    assert!(s.acknowledge_save(retry.id(), WriteAck::Complete));
    assert_eq!(s.persisted_save(), changed);
    assert!(s.save_write().is_some());
}

// A hosted core whose rejected load can change the machine, and whose edge
// callbacks deliberately arrive in reverse order.
struct Hosted {
    session: NativeSession<Md>,
    fail_restore: bool,
    saves: usize,
    loads: usize,
}

impl Hosted {
    fn new() -> Self {
        let mut session = native();
        session.caps.preserves_state_on_load_failure = false;
        Self {
            session,
            fail_restore: false,
            saves: 0,
            loads: 0,
        }
    }
}

impl CoreSession for Hosted {
    fn caps(&self) -> &SessionCaps {
        self.session.caps()
    }
    fn info(&self) -> &CoreInfo {
        self.session.info()
    }
    fn av_info(&self) -> AvInfo {
        self.session.av_info()
    }
    fn options(&mut self) -> &mut dyn OptionSet {
        self.session.options()
    }
    fn ports(&mut self) -> &mut dyn PortSet {
        self.session.ports()
    }
    fn media(&mut self) -> Option<&mut dyn MediaControl> {
        None
    }
    fn memory(&self) -> &dyn MemoryMap {
        self.session.memory()
    }
    fn levels(&self) -> Option<&[Level]> {
        self.session.levels()
    }
    fn push_event(&mut self, ev: HostEvent) -> Result<(), EventError> {
        self.session.push_event(ev)
    }
    fn reset(&mut self, kind: ResetKind) -> Result<(), EventError> {
        self.session.reset(kind)
    }
    fn integrity(&self) -> IntegrityReport {
        self.session.integrity()
    }
    fn probe(&mut self) -> Option<&mut dyn Probe> {
        None
    }
    fn layers(&mut self) -> Option<&mut dyn LayerTap> {
        None
    }
    fn run_frame<'frame>(
        &'frame mut self,
        ctl: RunControl,
        out: &mut FrameOutputs<'_, 'frame>,
    ) -> RunOutcome {
        for ordinal in [2, 0, 1] {
            out.effects.stage(Effect {
                time: self.session.cut(),
                source: SourceId(0),
                ordinal,
                kind: top_host_api::EffectKind::Message(top_host_api::Message {
                    text: "edge".into(),
                    duration_ms: 1000,
                    priority: 1,
                    level: top_host_api::MessageLevel::Info,
                    target: top_host_api::MessageTarget::Osd,
                    kind: top_host_api::MessageType::Notification,
                    progress: -1,
                }),
            });
        }
        self.session.run_frame(ctl, out)
    }
    fn save_state(
        &mut self,
        ctx: StateContext,
        sink: &mut dyn StateSink,
    ) -> Result<StateToken, StateError> {
        self.saves += 1;
        self.session.save_state(ctx, sink)
    }
    fn load_state(&mut self, ctx: StateContext, src: StateSource<'_>) -> Result<(), StateError> {
        self.loads += 1;
        if src == StateSource::Bytes(b"bad") || self.fail_restore {
            step(&mut self.session, RUN.phase);
            return Err(StateError::Invalid);
        }
        self.session.load_state(ctx, src)
    }
    fn release_state(&mut self, token: StateToken) {
        self.session.release_state(token);
    }
}

#[test]
fn guarded_host_restores_damage_and_reports_failed_restoration() {
    let mut host = Hosted::new();
    let before = hash(&mut host.session);
    let load =
        |host: &mut Hosted| guarded_load(host, StateContext::Netplay, StateSource::Bytes(b"bad"));
    assert_eq!(load(&mut host), Err(GuardError::Load(StateError::Invalid)));
    assert_eq!(hash(&mut host.session), before);
    assert_eq!((host.saves, host.loads), (1, 2));
    host.fail_restore = true;
    assert_eq!(
        load(&mut host),
        Err(GuardError::Restore {
            load: StateError::Invalid,
            restore: StateError::Invalid
        })
    );
    assert_ne!(hash(&mut host.session), before);
}

#[test]
fn journal_confirms_retained_edges_in_order_only_at_field_end() {
    struct Edges(Vec<u16>);
    impl EffectSink for Edges {
        fn stage(&mut self, effect: Effect) {
            self.0.push(effect.ordinal);
        }
    }

    let mut host = Hosted::new();
    let mut journal = crate::EffectJournal::default();
    let mut edges = Edges(Vec::new());
    let mut sink = Sink {
        first: 0,
        frames: Vec::new(),
    };
    for phase in [
        ExecutionPhase::Speculative,
        ExecutionPhase::Replay,
        ExecutionPhase::Retained,
    ] {
        let mut out = FrameOutputs {
            video: VideoOut::None,
            audio: &mut sink,
            effects: &mut edges,
        };
        assert_eq!(
            journal.run_frame(
                7,
                &mut host,
                RunControl {
                    phase,
                    audio: false,
                    video: false,
                    ..RUN
                },
                &mut out
            ),
            RunOutcome::FrameDone
        );
        if phase == ExecutionPhase::Retained {
            assert_eq!(journal.confirmed_field(), Some(7));
            assert_eq!(edges.0, [0, 1, 2]);
        } else {
            assert_eq!(journal.confirmed_field(), None);
            assert!(edges.0.is_empty());
        }
    }
}

/// A session chunk's tag, version and payload.
type Chunk<'a> = ([u8; 4], u16, &'a [u8]);

fn forge(s: &NativeSession<Md>, chunks: &[Chunk<'_>]) -> Vec<u8> {
    use top_state::file::{Key, SessionChunk};
    let chunks: Vec<_> = chunks
        .iter()
        .map(|&(tag, version, payload)| SessionChunk {
            key: Key {
                tag,
                path: [0; 4],
                kind: 0x80,
            },
            version,
            layout: 0,
            payload,
        })
        .collect();
    let mut tools = s.system.file_tools(2).unwrap();
    let extra: usize = chunks.iter().map(|c| c.encoded_len().unwrap()).sum();
    let mut bytes = vec![0; tools.size_bound() + extra];
    let used = s
        .system
        .save_file_with_session(&mut bytes, &mut tools, &chunks)
        .unwrap();
    bytes.truncate(used);
    bytes
}

// Every image below is a valid core File: only its META or THMB is wrong,
// so a load that skipped the metadata checks would succeed.
#[test]
fn malformed_slot_metadata_is_refused_before_the_machine_is_touched() {
    let mut s = native();
    step(&mut s, RUN.phase);
    let earlier = s.save_slot("earlier").unwrap();
    step(&mut s, RUN.phase);
    let before_load = (s.next_index, hash(&mut s));
    s.load_slot(&earlier).unwrap();
    step(&mut s, RUN.phase);
    let at = (s.next_index, hash(&mut s));
    let mut meta = 0_u64.to_be_bytes().to_vec();
    meta.extend_from_slice(&s.system.content_hash());
    meta.extend_from_slice(b"label");
    let thumb = vec![0; 96 * 72 * 3];
    let mut other = meta.clone();
    other[8] ^= 1;
    let mut not_utf8 = meta.clone();
    not_utf8.push(0xff);
    let (m, t) = (*b"META", *b"THMB");
    let cases: [(&[Chunk<'_>], StateError); 7] = [
        (&[(t, 1, &thumb)], StateError::Invalid),
        (&[(m, 1, &meta)], StateError::Invalid),
        (&[(m, 1, &meta[..39]), (t, 1, &thumb)], StateError::Invalid),
        (&[(m, 1, &not_utf8), (t, 1, &thumb)], StateError::Invalid),
        (&[(m, 1, &meta), (t, 1, &thumb[1..])], StateError::Invalid),
        (&[(m, 2, &meta), (t, 1, &thumb)], StateError::Incompatible),
        (&[(m, 1, &other), (t, 1, &thumb)], StateError::Incompatible),
    ];
    let mut directory = Directory::new(128);
    for (i, (chunks, expected)) in cases.into_iter().enumerate() {
        let bytes = forge(&s, chunks);
        assert_eq!(s.load_slot(&bytes), Err(expected), "case {i}");
        assert_eq!((s.next_index, hash(&mut s)), at, "case {i}");
        // Only the content check belongs to the load; the listing shows it.
        assert_eq!(inspect_slot(&bytes, &mut directory).is_ok(), i == 6);
    }
    // The undo of the earlier load survived every refusal.
    s.undo_load().unwrap();
    assert_eq!((s.next_index, hash(&mut s)), before_load);
    // Positive control: the same forge with good metadata loads.
    let good = forge(&s, &[(m, 1, &meta), (t, 1, &thumb)]);
    assert_eq!(inspect_slot(&good, &mut directory).unwrap().label, "label");
    s.load_slot(&good).unwrap();
    assert_eq!(s.next_index, 1);
    // A later load of any other kind retires the undo.
    let file = save(&mut s, StateContext::File);
    s.load_state(StateContext::File, StateSource::Bytes(&file))
        .unwrap();
    assert_eq!(s.undo_load(), Err(StateError::Invalid));
}

#[test]
fn finalized_debug_stop_confirms_the_open_effect_journal_and_save_pages() {
    #[derive(Default)]
    struct Published(Vec<Effect>);
    impl EffectSink for Published {
        fn stage(&mut self, effect: Effect) {
            self.0.push(effect);
        }
    }

    let mut rom = idle();
    rom[0x1b0..0x1bc].copy_from_slice(b"RA\xe0\x20\x00\x20\x00\x00\x00\x20\x2f\xff");
    let mut host = Hosted::new();
    host.session = NativeSession::new(load(&rom, false, 1));
    let mut expected = NativeSession::new(load(&rom, false, 2));
    let mut save = expected.persisted_save().to_vec();
    save[0] ^= 1;
    for session in [&mut host.session, &mut expected] {
        session.system.import_save(&save).unwrap();
    }
    let mut journal = crate::EffectJournal::default();
    let mut published = Published::default();
    let mut sink = Sink {
        first: 0,
        frames: Vec::new(),
    };
    let run = |host: &mut Hosted,
               journal: &mut crate::EffectJournal,
               published: &mut Published,
               sink: &mut Sink| {
        journal.run_frame(
            0,
            host,
            RUN,
            &mut FrameOutputs {
                video: VideoOut::None,
                audio: sink,
                effects: published,
            },
        )
    };
    host.session
        .set_rule(top_host_api::Rule {
            source: crate::M68K,
            selector: top_host_api::RuleSelector::Instruction { pc: 0x200 },
        })
        .unwrap();
    host.session.step(top_host_api::StepUnit::Field).unwrap();
    assert!(
        matches!(run(&mut host,&mut journal,&mut published,&mut sink),RunOutcome::Stopped(s) if !s.field_finalized)
    );
    assert!(published.0.is_empty() && host.session.save_write().is_none());
    assert!(
        matches!(run(&mut host,&mut journal,&mut published,&mut sink),RunOutcome::Stopped(s) if s.field_finalized)
    );
    assert_eq!(journal.confirmed_field(), Some(0));
    assert_eq!(
        published.0.iter().map(|e| e.ordinal).collect::<Vec<_>>(),
        [0, 1, 2, 0, 1, 2]
    );
    assert_eq!(host.session.digests(), Some(step(&mut expected, RUN.phase)));
    assert_eq!(
        host.session.save_write().unwrap().pages(),
        expected.save_write().unwrap().pages()
    );
}

#[test]
fn rewind_replays_dirty_pages_and_digests_on_a_new_branch() {
    let mut rom = fixture::header();
    // Increment a word in work RAM on every iteration.
    fixture::emit(&mut rom, &[0x5279, 0x00ff, 0x0000, 0x60f8]);
    let mut s = NativeSession::new(load(&rom, false, 1));
    s.set_dac_profile(SYNTHETIC);
    s.defer_video(None);
    assert!(s.enable_rewind(8 * 1024 * 1024));
    // The first cut is the mirror itself, so the worker has no bytes to pack.
    let initial = s.capture_rewind().unwrap().unwrap();
    assert!(initial.bytes().is_empty());
    let mut digests = Vec::new();
    let mut states = vec![save(&mut s, StateContext::SameInstance)];
    let mut prefix = None;
    let mut suffix = None;
    let mut target_picture = None;
    let shown = |s: &NativeSession<Md>| {
        let field = s.sealed_video().unwrap();
        let mut surface = crate::Surface::md();
        let frame = field.resolve(&mut surface);
        (field.info, frame.width, frame.height, frame.pixels.to_vec())
    };
    for field in 0..6 {
        digests.push(step(&mut s, RUN.phase));
        states.push(save(&mut s, StateContext::SameInstance));
        let capture = s.capture_rewind().unwrap().unwrap();
        assert!(capture.bytes().len() < s.positional_len());
        if field == 1 {
            prefix = capture.compress();
        } else if field == 5 {
            suffix = capture.compress();
        } else if field % 2 == 0 {
            assert!(s.accept_rewind(capture.compress().unwrap()));
        }
        if field == 2 {
            target_picture = Some((shown(&s), s.sealed_video().unwrap()));
        }
    }

    assert_eq!(s.rewind_available(), 6);
    let unchanged = s.cut();
    assert_eq!(s.rewind(7), Err(StateError::Invalid));
    assert_eq!(s.cut(), unchanged);
    s.integrity_gate.forced = true;
    assert_eq!(s.rewind(3), Err(StateError::Refused));
    s.integrity_gate.forced = false;
    assert!(s.sealed_video().is_some());
    s.rewind(3).unwrap();
    assert_eq!(s.rewind_available(), 3);
    // The field index and the matching picture return with the machine.
    assert_eq!(s.next_index, 3);
    let (picture, field) = target_picture.unwrap();
    assert_eq!(shown(&s), picture);
    // The worker had packed this one, so it comes back as another allocation.
    assert!(!alloc::sync::Arc::ptr_eq(
        &s.sealed_video().unwrap(),
        &field
    ));
    assert_eq!(save(&mut s, StateContext::SameInstance), states[3]);
    // A late result still packs a cut that is kept.
    assert!(s.accept_rewind(prefix.unwrap()));

    for index in 3..6 {
        assert_eq!(step(&mut s, RUN.phase), digests[index]);
        assert_eq!(save(&mut s, StateContext::SameInstance), states[index + 1]);
        s.capture_rewind().unwrap().unwrap();
    }
    assert!(!s.accept_rewind(suffix.unwrap()));
    s.rewind(6).unwrap();
    assert_eq!(save(&mut s, StateContext::SameInstance), states[0]);
    assert_eq!(s.rewind_available(), 0);
    assert_eq!(s.next_index, 0);
}

#[test]
fn rewind_budget_drops_the_oldest_cuts_and_refuses_their_worker_results() {
    let mut s = native();
    let bound = s.positional_len() + 16 * 1024;
    assert!(!s.enable_rewind(s.positional_len() - 1));
    assert!(s.enable_rewind(bound));
    s.capture_rewind().unwrap().unwrap();
    let mut evicted = None;
    let mut cuts = Vec::new();
    for _ in 0..10 {
        step(&mut s, RUN.phase);
        let capture = s.capture_rewind().unwrap().unwrap();
        evicted = evicted.or_else(|| capture.compress());
        assert!(s.rewind_storage().1 <= bound);
        cuts.push(s.cut());
    }
    assert!(!s.accept_rewind(evicted.unwrap()));
    assert!(s.rewind_storage().2);
    let fields = s.rewind_available();
    assert!(fields < 10);
    if fields != 0 {
        s.rewind(fields).unwrap();
        assert_eq!(s.cut(), cuts[cuts.len() - 1 - fields]);
    }
}

#[test]
fn rewind_field_bound_drops_the_oldest_cuts() {
    let mut s = native();
    assert!(s.configure_rewind(8 * 1024 * 1024, 3));
    s.capture_rewind().unwrap().unwrap();
    let mut cuts = Vec::new();
    for _ in 0..8 {
        step(&mut s, RUN.phase);
        s.capture_rewind().unwrap().unwrap();
        cuts.push(s.cut());
    }
    let (stored, _, limited) = s.rewind_storage();
    assert_eq!(stored, 4);
    assert!(!limited);
    assert_eq!(s.rewind_available(), 3);
    // A longer bound does not bring dropped cuts back.
    assert!(s.configure_rewind(8 * 1024 * 1024, 6));
    assert_eq!(s.rewind_available(), 3);
    assert!(s.configure_rewind(8 * 1024 * 1024, 3));
    assert_eq!(s.rewind_available(), 3);
    for (available, cut) in (0..3).rev().zip(cuts[4..7].iter().rev()) {
        s.rewind(1).unwrap();
        assert_eq!(s.cut(), *cut);
        assert_eq!(s.rewind_available(), available);
    }
    assert_eq!(s.rewind(1), Err(StateError::Invalid));
}

#[test]
fn rewind_corrects_an_older_offer_acknowledged_after_restore() {
    let mut rom = idle();
    rom[0x1b0..0x1bc].copy_from_slice(b"RA\xe0\x20\x00\x20\x00\x00\x00\x20\x2f\xff");
    let mut s = NativeSession::new(load(&rom, false, 1));
    let before = s.persisted_save().to_vec();
    let mut after = before.clone();
    after[0] ^= 1;
    assert!(s.enable_rewind(8 * 1024 * 1024));
    s.capture_rewind().unwrap().unwrap();
    s.system.import_save(&after).unwrap();
    step(&mut s, RUN.phase);
    s.capture_rewind().unwrap().unwrap();
    let offered = s.save_write().unwrap().clone();

    s.rewind(1).unwrap();
    assert!(s.acknowledge_save(offered.id(), WriteAck::Complete));
    assert_eq!(s.persisted_save(), after);
    let correction = s.save_write().unwrap();
    assert_eq!(correction.pages()[0].bytes[0], before[0]);
    let id = correction.id();
    assert!(s.acknowledge_save(id, WriteAck::Complete));
    assert_eq!(s.persisted_save(), before);
}

#[test]
fn player_pause_at_each_third_completes_the_field_and_resumes_without_a_gap() {
    use top_host_api::{Probe as _, Rule, RuleSelector};

    for request_at in [0, 896_040, 1_792_080] {
        let (mut reference, mut paused) = (native(), native());
        // A non-firing breakpoint must not swallow a player pause at field end.
        paused
            .set_rule(Rule {
                source: crate::VDP,
                selector: RuleSelector::Field { index: 99 },
            })
            .unwrap();
        let expected = step(&mut reference, RUN.phase);
        let handle = paused.pause_handle().unwrap();
        let mut sink = Sink {
            first: 0,
            frames: Vec::new(),
        };
        let result = paused.run_frame_parts(
            RUN,
            &mut FrameOutputs {
                video: VideoOut::None,
                audio: &mut sink,
                effects: &mut Effects,
            },
            |at, target| {
                if at.edge == request_at {
                    handle.request_field_boundary();
                }
                Time::md((at.edge + 896_040).min(target.edge))
            },
        );
        let RunOutcome::Stopped(stop) = result else {
            panic!("player pause must stop at field completion");
        };
        assert!(stop.field_finalized);
        assert_eq!(stop.cut, stop.field_target);
        assert_eq!(paused.cut(), reference.cut());
        assert_eq!(paused.digests(), Some(expected));
        assert!(paused.slot_ready());
        assert!(paused.save_slot("paused").is_ok());
        assert_eq!(
            paused.system.audio_position(),
            reference.system.audio_position()
        );
        assert_eq!(sink.frames.len() as u64, paused.system.audio_position());
        assert_eq!(hash(&mut paused), hash(&mut reference));
        for _ in 0..2 {
            assert_eq!(
                step(&mut paused, RUN.phase),
                step(&mut reference, RUN.phase)
            );
            assert_eq!(hash(&mut paused), hash(&mut reference));
        }
    }
}

fn irq_line(edge: u64, slot: u16) -> crate::ObservationFact {
    crate::ObservationFact {
        claim: top_host_api::observe::CLAIM_IRQ_VINT,
        kind: top_host_api::observe::KIND_IRQ_LINE,
        phase: top_host_api::observe::Phase::Device,
        source: top_host_api::observe::SOURCE_VDP,
        initiator: None,
        receiver: Some(top_host_api::observe::SOURCE_M68000),
        at: top_host_api::Time::md(edge),
        stage: top_host_api::observe::Stage::DeviceChange,
        application_order: 0,
        slot,
        subevent: 0,
        context: top_host_api::observe::Context::default(),
        instruction: top_host_api::observe::CapturedBytes::default(),
        peek: top_host_api::observe::CapturedBytes::default(),
    }
}

#[test]
fn capture_on_matches_capture_off_for_state_video_audio_and_save() {
    let mut off = native();
    let mut on = native();
    on.attach_observation(11).unwrap();
    assert_eq!(step(&mut off, RUN.phase), step(&mut on, RUN.phase));
    assert_eq!(hash(&mut off), hash(&mut on));
    let populated = on.observation().unwrap().latest.unwrap().clone();
    assert!(
        populated
            .records
            .iter()
            .any(|r| r.claim == top_core::observe::CLAIM_RASTER_LINE)
    );
    assert!(
        populated
            .records
            .windows(2)
            .all(|pair| pair[0].key < pair[1].key)
    );
    let revision = populated.header.revision;
    assert_eq!(
        step(&mut off, ExecutionPhase::Speculative),
        step(&mut on, ExecutionPhase::Speculative)
    );
    assert_eq!(hash(&mut off), hash(&mut on));
    assert_eq!(
        on.observation().unwrap().latest.unwrap().header.revision,
        revision,
        "a speculative pass publishes nothing"
    );
    // A pause stop and resume replay the retained prefix: no duplicate or
    // missing records, and the machines stay in lockstep.
    off.pause_handle().unwrap().request();
    on.pause_handle().unwrap().request();
    for session in [&mut off, &mut on] {
        let mut sink = Sink {
            first: session.system.audio_position(),
            frames: Vec::new(),
        };
        let mut out = FrameOutputs {
            video: VideoOut::None,
            audio: &mut sink,
            effects: &mut Effects,
        };
        assert!(matches!(
            session.run_frame(RUN, &mut out),
            RunOutcome::Stopped(_)
        ));
    }
    assert_eq!(hash(&mut off), hash(&mut on));
    assert_eq!(step(&mut off, RUN.phase), step(&mut on, RUN.phase));
    assert_eq!(hash(&mut off), hash(&mut on));
    let resumed = on.observation().unwrap().latest.unwrap();
    assert!(
        resumed
            .records
            .windows(2)
            .all(|pair| pair[0].key < pair[1].key)
    );
    for _ in 0..1 {
        assert_eq!(step(&mut off, RUN.phase), step(&mut on, RUN.phase));
        assert_eq!(hash(&mut off), hash(&mut on));
    }
    let image = save(&mut off, StateContext::SameInstance);
    assert_eq!(image, save(&mut on, StateContext::SameInstance));
    assert_eq!(step(&mut off, RUN.phase), step(&mut on, RUN.phase));
    assert_eq!(hash(&mut off), hash(&mut on));
    off.load_state(StateContext::SameInstance, StateSource::Bytes(&image))
        .unwrap();
    on.load_state(StateContext::SameInstance, StateSource::Bytes(&image))
        .unwrap();
    assert_eq!(hash(&mut off), hash(&mut on));
    assert_eq!(step(&mut off, RUN.phase), step(&mut on, RUN.phase));
    assert_eq!(hash(&mut off), hash(&mut on));
    assert_eq!(
        save(&mut off, StateContext::SameInstance),
        save(&mut on, StateContext::SameInstance)
    );
    // The mid-capture load began a new epoch: coverage restarts empty and
    // the pre-load facts do not reappear under new identities.
    let view = on.observation().unwrap();
    let restarted = view.latest.expect("retained field publishes");
    assert!(restarted.header.epoch > populated.header.epoch);
    assert!(!restarted.records.is_empty());
    assert!(
        restarted
            .records
            .iter()
            .all(|r| r.at.edge >= restarted.header.coverage_start.edge)
    );
}

#[test]
fn failed_load_keeps_the_observation_epoch() {
    let mut session = native();
    session.attach_observation(4).unwrap();
    step(&mut session, RUN.phase);
    let epoch = session.observation().unwrap().epoch;
    let before = hash(&mut session);
    assert!(
        session
            .load_state(StateContext::SameInstance, StateSource::Bytes(&[1, 2, 3]))
            .is_err()
    );
    assert_eq!(session.observation().unwrap().epoch, epoch);
    assert_eq!(hash(&mut session), before);
}

#[test]
fn user_rewind_drops_the_observation_future() {
    let mut session = native();
    session.attach_observation(9).unwrap();
    assert!(session.enable_rewind(8 * 1024 * 1024));
    session.capture_rewind().unwrap().unwrap();
    step(&mut session, RUN.phase);
    session.capture_rewind().unwrap().unwrap();
    let epoch = session.observation().unwrap().epoch;
    let retained = session
        .observation()
        .unwrap()
        .latest
        .unwrap()
        .records
        .clone();
    assert!(!retained.is_empty());
    let future = u64::MAX - 1;
    assert_eq!(
        session.admit_observation(irq_line(future, top_host_api::observe::SLOT_Z80_INT)),
        crate::Admit::Stored
    );
    session.rewind(1).unwrap();
    let view = session.observation().unwrap();
    assert!(view.epoch > epoch);
    assert!(view.unknown_before);
    let latest = view.latest.unwrap();
    // \u00a74: coverage restarts at the restored cut; no old receipt is
    // republished under the new epoch's identities.
    assert!(latest.records.is_empty());
    assert!(latest.header.unknown_before);
    assert_eq!(
        latest.header.discontinuity,
        Some(top_host_api::observe::Discontinuity::Rewind)
    );
    step(&mut session, RUN.phase);
    assert_eq!(
        session.observation().unwrap().latest.unwrap().records,
        retained
    );
}

#[test]
fn scheduled_soft_reset_starts_the_observation_epoch_when_it_executes() {
    let mut session = native();
    session.attach_observation(17).unwrap();
    step(&mut session, RUN.phase);
    let epoch = session.observation().unwrap().epoch;
    let future = session.cut();
    session
        .push_event(HostEvent {
            at: Some(top_host_api::Time::md(future.edge + 1_000)),
            kind: HostEventKind::Reset(ResetKind::Soft),
        })
        .unwrap();
    // Admission alone does not begin the epoch.
    assert_eq!(session.observation().unwrap().epoch, epoch);
    step(&mut session, RUN.phase);
    let view = session.observation().unwrap();
    assert_eq!(view.epoch, epoch + 1);
    assert_eq!(
        view.latest.unwrap().header.discontinuity,
        Some(top_host_api::observe::Discontinuity::Reset)
    );
}

#[test]
fn two_queued_resets_and_a_reset_exactly_at_the_cut() {
    let mut session = native();
    session.attach_observation(19).unwrap();
    step(&mut session, RUN.phase);
    let epoch = session.observation().unwrap().epoch;
    let cut = session.cut();
    for offset in [10u64, 20] {
        session
            .push_event(HostEvent {
                at: Some(top_host_api::Time::md(cut.edge + offset)),
                kind: HostEventKind::Reset(ResetKind::Soft),
            })
            .unwrap();
    }
    assert_eq!(session.observation().unwrap().epoch, epoch);
    step(&mut session, RUN.phase);
    // Both queued pulses executed inside the field: two new epochs.
    assert_eq!(session.observation().unwrap().epoch, epoch + 2);

    // A reset exactly at the exclusive field target has not executed.
    let target = session.system.predict_field().unwrap().end;
    session
        .push_event(HostEvent {
            at: Some(top_host_api::Time::md(target)),
            kind: HostEventKind::Reset(ResetKind::Soft),
        })
        .unwrap();
    step(&mut session, RUN.phase);
    assert_eq!(session.observation().unwrap().epoch, epoch + 2);
    step(&mut session, RUN.phase);
    assert_eq!(session.observation().unwrap().epoch, epoch + 3);
    assert_eq!(
        session
            .observation()
            .unwrap()
            .latest
            .unwrap()
            .header
            .discontinuity,
        Some(top_host_api::observe::Discontinuity::Reset)
    );
}

fn queue_reset(session: &mut NativeSession<Md>, edge: u64) {
    session
        .push_event(HostEvent {
            at: Some(Time::md(edge)),
            kind: HostEventKind::Reset(ResetKind::Soft),
        })
        .unwrap();
}

fn assert_reset_epoch(session: &NativeSession<Md>, epoch: u64, edge: u64) {
    let packet = session.observation().unwrap().latest.unwrap();
    assert_eq!(packet.header.epoch, epoch);
    assert_eq!(packet.header.coverage_start, Time::md(edge));
    if session.cut().edge - edge > 11_000 {
        assert!(
            packet
                .records
                .iter()
                .any(|r| r.claim == top_core::observe::CLAIM_RASTER_LINE)
        );
    }
    assert!(packet.records.iter().all(|r| r.at.edge >= edge));
    assert_eq!(
        packet.header.discontinuity,
        Some(top_host_api::observe::Discontinuity::Reset)
    );
}

#[test]
fn out_of_order_reset_submissions_advance_at_their_respective_cuts() {
    let mut session = native();
    session.attach_observation(23).unwrap();
    let epoch = session.observation().unwrap().epoch;
    queue_reset(&mut session, 200);
    queue_reset(&mut session, 100);
    let handle = session.pause_handle().unwrap();
    let mut sink = Sink {
        first: 0,
        frames: Vec::new(),
    };
    for (cut, expected_epoch, reset) in [(150, epoch + 1, 100), (250, epoch + 2, 200)] {
        let result = session.run_frame_parts(
            RUN,
            &mut FrameOutputs {
                video: VideoOut::None,
                audio: &mut sink,
                effects: &mut Effects,
            },
            |_, _| {
                handle.request();
                Time::md(cut)
            },
        );
        assert!(matches!(result, RunOutcome::Stopped(reason) if reason.cut == Time::md(cut)));
        assert_reset_epoch(&session, expected_epoch, reset);
    }
}

#[test]
fn loaded_future_reset_executes_again() {
    let mut session = native();
    session.attach_observation(29).unwrap();
    queue_reset(&mut session, 1_000);
    let image = save(&mut session, StateContext::SameInstance);
    step(&mut session, RUN.phase);
    session
        .load_state(StateContext::SameInstance, StateSource::Bytes(&image))
        .unwrap();
    let epoch = session.observation().unwrap().epoch;
    step(&mut session, RUN.phase);
    assert_reset_epoch(&session, epoch + 1, 1_000);
}

#[test]
fn undo_load_restores_the_reset_from_the_replaced_timeline() {
    let mut session = native();
    session.attach_observation(30).unwrap();
    step(&mut session, RUN.phase);
    let slot = session.save_slot("before reset").unwrap();
    let reset = session.cut().edge + 1_000;
    queue_reset(&mut session, reset);
    session.load_slot(&slot).unwrap();
    assert!(session.staging.observation_resets.is_empty());
    session.undo_load().unwrap();
    let epoch = session.observation().unwrap().epoch;
    step(&mut session, RUN.phase);
    assert_reset_epoch(&session, epoch + 1, reset);
}

#[test]
fn rewound_future_reset_executes_again() {
    let mut session = native();
    session.attach_observation(31).unwrap();
    assert!(session.enable_rewind(8 * 1024 * 1024));
    queue_reset(&mut session, 1_000);
    session.capture_rewind().unwrap().unwrap();
    step(&mut session, RUN.phase);
    session.rewind(1).unwrap();
    let epoch = session.observation().unwrap().epoch;
    step(&mut session, RUN.phase);
    assert_reset_epoch(&session, epoch + 1, 1_000);
}

#[test]
fn active_capture_suspends_prediction_and_still_publishes() {
    let mut session = native();
    session.attach_observation(5).unwrap();
    let mut journal = crate::EffectJournal::default();
    let mut audio = Sink {
        first: 0,
        frames: Vec::new(),
    };
    let outcome = session.run_native_field(
        std::num::NonZeroU8::new(1),
        &mut journal,
        0,
        RUN,
        &mut FrameOutputs {
            video: VideoOut::None,
            audio: &mut audio,
            effects: &mut Effects,
        },
    );
    assert_eq!(outcome, RunOutcome::FrameDone);
    assert!(session.predicted_video().is_none());
    let latest = session.observation().unwrap().latest.unwrap();
    assert!(latest.header.revision >= 1);
    assert!(
        latest
            .records
            .iter()
            .any(|r| r.claim == top_core::observe::CLAIM_RASTER_LINE)
    );
    assert!(!latest.header.confirmed);
}

#[test]
fn soft_reset_and_detach_reattach_start_new_observation_epochs() {
    let mut session = native();
    session.attach_observation(13).unwrap();
    step(&mut session, RUN.phase);
    let epoch = session.observation().unwrap().epoch;
    session
        .push_event(HostEvent {
            at: None,
            kind: HostEventKind::Reset(ResetKind::Soft),
        })
        .unwrap();
    let after_reset = session.observation().unwrap();
    assert_eq!(after_reset.epoch, epoch + 1);
    assert_eq!(
        after_reset.latest.unwrap().header.discontinuity,
        Some(top_host_api::observe::Discontinuity::Reset)
    );
    session.detach_observation();
    assert!(!session.observation().unwrap().active);
    assert_eq!(
        session.admit_observation(irq_line(1, top_host_api::observe::SLOT_IPL)),
        crate::Admit::Inactive
    );
    session.attach_observation(13).unwrap();
    let reattached = session.observation().unwrap();
    assert!(reattached.active);
    assert!(reattached.epoch > epoch + 1);
    step(&mut session, RUN.phase);
    assert!(session.observation().unwrap().latest.is_some());
}

#[test]
fn detached_history_survives_load_rewind_and_resets_until_reattachment() {
    use top_host_api::observe::{AdmissionError, CapturePlan, JOURNAL_BYTES};
    let mut session = native();
    session.attach_observation(31).unwrap();
    queue_reset(&mut session, 1_000);
    session.detach_observation();
    let detached = session.observation().unwrap().latest.unwrap().clone();
    assert!(session.enable_rewind(8 * 1024 * 1024));
    let image = save(&mut session, StateContext::SameInstance);
    session.capture_rewind().unwrap().unwrap();
    step(&mut session, RUN.phase);
    session.rewind(1).unwrap();
    session
        .load_state(StateContext::SameInstance, StateSource::Bytes(&image))
        .unwrap();
    let now = session.cut().edge;
    queue_reset(&mut session, now);
    // Restore the queued reset again and add a second while detached.
    session
        .load_state(StateContext::SameInstance, StateSource::Bytes(&image))
        .unwrap();
    queue_reset(&mut session, 2_000);
    assert!(session.staging.observation_resets.is_empty());
    assert_eq!(
        session.attach_observation_with(31, CapturePlan::DEFAULT, JOURNAL_BYTES + 1),
        Err(AdmissionError::Exhausted)
    );
    let view = session.observation().unwrap();
    assert!(!view.active);
    assert_eq!(view.epoch, detached.header.epoch);
    assert_eq!(view.latest, Some(&detached));
    session.attach_observation(31).unwrap();
    assert_eq!(
        session.staging.observation_resets,
        [Time::md(1_000), Time::md(2_000)]
    );
    let epoch = session.observation().unwrap().epoch;
    assert_eq!(epoch, detached.header.epoch + 1);
    step(&mut session, RUN.phase);
    assert_reset_epoch(&session, epoch + 2, 2_000);
}

#[test]
fn replacing_a_journal_budget_preserves_the_frozen_selection() {
    use top_host_api::observe::{CapturePlan, JOURNAL_BYTES};
    let mut session = native();
    session.attach_observation(17).unwrap();
    session.admit_observation(irq_line(1, top_host_api::observe::SLOT_IPL));
    step(&mut session, RUN.phase);
    session.freeze_observation();
    let frozen = session.observation().unwrap().frozen.unwrap().clone();
    assert!(frozen.records.iter().any(|r| r.at == Time::md(1)));
    for budget in [0, JOURNAL_BYTES] {
        session
            .attach_observation_with(17, CapturePlan::DEFAULT, budget)
            .unwrap();
        let view = session.observation().unwrap();
        assert_eq!(view.packet_capacity == 0, budget == 0);
        assert_eq!(view.frozen, Some(&frozen));
        assert!(view.latest.is_none());
    }
}

fn observation_program() -> Vec<u8> {
    let mut rom = fixture::header();
    let mut sound = vec![0x31, 0, 0x20, 0xed, 0x56, 0xfb]; // LD SP,$2000 / IM 1 / EI
    for (addr, byte) in [
        (0x7f04_u16, 0x40),
        (0x7f04, 0),
        (0x7f00, 0x5a),
        (0x4002, 0x28),
        (0x4003, 0x11),
        (0x7f11, 0x9f),
    ] {
        let [lo, hi] = addr.to_le_bytes();
        sound.extend([0x3e, byte, 0x32, lo, hi]); // LD A,n / LD (nn),A
    }
    sound.extend([0x76, 0x18, 0xfd]);
    sound.resize(0x38, 0);
    sound.extend([0xfb, 0xed, 0x4d]);
    fixture::sound_boot(&mut rom, &sound);
    let release = rom.split_off(rom.len() - 8);
    for (addr, value, word) in [
        (0xa0_4000, 0x28, false),
        (0xa0_4001, 0x11, false),
        (0xc0_0011, 0x91, false),
        (0xc0_0004, 0x8124, true),
        (0xc0_0004, 0x8b08, true),
        (0xa1_0003, 0, false),
        (0xa1_0009, 0xc0, false),
        (0xc0_0004, 0xc004, true),
        (0xc0_0004, 0, true),
        (0xc0_0000, 0x0eee, true),
    ] {
        fixture::write(&mut rom, addr, value, word);
    }
    rom.extend(release);
    fixture::emit(&mut rom, &[0x46fc, 0x2000, 0x4e72, 0x2000, 0x60fa]);
    let handler = u32::try_from(rom.len()).unwrap();
    fixture::emit(&mut rom, &[0x4e73]);
    for vector in [0x68, 0x70, 0x78] {
        rom[vector..vector + 4].copy_from_slice(&handler.to_be_bytes());
    }
    rom
}

/// Both masters write chip ports, then sleep until a VDP interrupt. Expectations
/// here describe the authored software fixture under the current board model.
#[test]
#[allow(clippy::too_many_lines)] // The fixture and its schema oracle are read together.
fn observed_claims_follow_their_issuing_cpu_and_capture_edge() {
    use Stage::{BusEffect, BusackDrive, CpuDecision, DeviceChange};
    use top_core::observe::*;
    use top_host_api::observe::{CapturePlan, CategoryMask, JOURNAL_BYTES};
    let rom = observation_program();
    for reverse_priority in [false, true] {
        let board = Board {
            reverse_priority,
            ..Board::EARLY_NTSC
        };
        let mut session = NativeSession::new(fixture::machine(board, &rom, 1));
        session
            .attach_observation_with(
                1,
                CapturePlan {
                    categories: CategoryMask::ALL,
                    ..CapturePlan::DEFAULT
                },
                JOURNAL_BYTES,
            )
            .unwrap();
        step(&mut session, RUN.phase);
        let pulse = 2_298_270;
        let pause = session.pause_handle().unwrap();
        let mut audio = Sink {
            first: session.system.audio_position(),
            frames: Vec::new(),
        };
        for (cut, slots) in [(pulse, &[][..]), (pulse + 1, &[4, 5, 6][..])] {
            let result = session.run_frame_parts(
                RUN,
                &mut FrameOutputs {
                    video: VideoOut::None,
                    audio: &mut audio,
                    effects: &mut Effects,
                },
                |_, _| {
                    pause.request();
                    Time::md(cut)
                },
            );
            assert!(matches!(result, RunOutcome::Stopped(reason) if reason.cut == Time::md(cut)));
            let packet = session.observation().unwrap().latest.unwrap();
            let at_pulse: Vec<_> = packet
                .records
                .iter()
                .filter(|r| r.at == Time::md(pulse))
                .map(|r| r.key.slot)
                .collect();
            assert_eq!(at_pulse, slots);
        }
        let result = session.run_frame(
            RUN,
            &mut FrameOutputs {
                video: VideoOut::None,
                audio: &mut audio,
                effects: &mut Effects,
            },
        );
        assert_eq!(result, RunOutcome::FrameDone);
        let packet = session.observation().unwrap().latest.unwrap();
        assert_eq!(packet.header.gap.dropped, 0);
        let records = &packet.records;
        assert!(records.windows(2).all(|w| w[0].key < w[1].key));
        let main = if reverse_priority { 255 } else { 0 };
        let z80 = if reverse_priority { 254 } else { 1 };
        for (tick, stage, order, source, slot, claim) in [
            (1176, BusEffect, main, 0x102, 0x140, CLAIM_Z80_REQUEST),
            (1620, BusackDrive, 0, 0x102, 0x141, CLAIM_Z80_GRANT),
            (7980, DeviceChange, 0, 0x100, 0, CLAIM_RASTER_LINE),
            (7980, DeviceChange, 0, 0x100, 3, CLAIM_IRQ_HINT),
            (29106, BusEffect, main, 1, 0x120, CLAIM_YM_PORT),
            (30009, BusEffect, main, 1, 0x121, CLAIM_PSG_PORT),
            (31689, BusEffect, main, 0x100, 2, CLAIM_IRQ_EXT),
            (32109, BusEffect, main, 1, 0x102, CLAIM_VDP_CONTROL),
            (32991, BusEffect, main, 1, 0x101, CLAIM_VDP_DATA),
            (33831, CpuDecision, 0, 1, 0x113, CLAIM_IRQ_ACCEPT),
            (34230, BusEffect, main, 1, 0x112, CLAIM_IRQ_ACK),
            (34860, CpuDecision, 0, 1, 0x114, CLAIM_IRQ_ACCEPT),
            (35415, BusEffect, z80, 2, 0x102, CLAIM_VDP_CONTROL),
            (37485, BusEffect, z80, 2, 0x101, CLAIM_VDP_DATA),
            (38520, BusEffect, z80, 2, 0x120, CLAIM_YM_PORT),
            (40320, BusEffect, z80, 2, 0x121, CLAIM_PSG_PORT),
            (2_295_960, DeviceChange, 0, 0x100, 1, CLAIM_RASTER_VBLANK),
            (2_298_270, DeviceChange, 0, 0x100, 4, CLAIM_IRQ_VINT),
            (2_298_270, DeviceChange, 0, 0x100, 5, CLAIM_IRQ_VINT),
            (2_298_270, DeviceChange, 0, 0x100, 6, CLAIM_IRQ_Z80),
            (2_298_330, CpuDecision, 0, 2, 0x113, CLAIM_IRQ_ACCEPT),
            (2_298_960, CpuDecision, 0, 2, 0x114, CLAIM_IRQ_ACCEPT),
            (2_306_220, DeviceChange, 0, 0x100, 6, CLAIM_IRQ_Z80),
        ] {
            let r = records
                .iter()
                .find(|r| r.at == Time::md(tick) && r.key.slot == slot && r.source == source)
                .expect(claim);
            assert_eq!(
                (
                    r.key.stage,
                    r.key.application_order,
                    r.key.subevent,
                    r.claim
                ),
                (stage, order, 0, claim)
            );
        }
        let data: Vec<_> = records.iter().filter(|r| r.kind == KIND_VDP_DATA).collect();
        assert_eq!(data.len(), 2);
        for (r, word, addr, code, destination, logical, bytes) in [
            (
                data[0],
                0x0eee,
                4,
                3,
                Destination::Cram,
                0xc0_0000,
                &[0x33, 0xfc, 0x0e, 0xee, 0, 0xc0, 0, 0][..],
            ),
            (
                data[1],
                0x5a5a,
                64,
                1,
                Destination::Vram,
                0x7f00,
                &[0x32, 0, 0x7f][..],
            ),
        ] {
            assert_eq!(
                r.context.detail,
                Detail::Data {
                    word,
                    command: Command {
                        address: addr,
                        code,
                        second: false
                    },
                    destination
                }
            );
            let b = r.context.beat.unwrap();
            assert_eq!((b.request.addr, b.route), (logical, 0xc0_0000));
            assert_eq!(r.instruction.view(), bytes);
            assert_eq!(r.instruction.tag, ByteTag::Complete);
            assert_eq!(r.phase, Phase::Effect);
        }
        let ack = records
            .iter()
            .find(|r| r.at == Time::md(34230) && r.key.slot == 5)
            .unwrap();
        assert_eq!(ack.claim, CLAIM_IRQ_ACK);
        assert!(ack.context.beat.is_some());
        let Detail::Ipl {
            causes,
            before,
            after,
        } = ack.context.detail
        else {
            panic!("IPL")
        };
        assert_eq!((before.ipl, after.ipl), (2, 0));
        assert_eq!(
            causes.transactions[0].unwrap().sequence,
            ack.context.beat.unwrap().request.seq
        );
        for claim in [CLAIM_IRQ_ACK, CLAIM_IRQ_EXT] {
            assert_ne!(
                causes.claims & (1 << top_host_api::observe::claim_index(claim).unwrap()),
                0
            );
        }
        let ym: Vec<_> = records
            .iter()
            .filter_map(|r| match r.context.detail {
                Detail::Ym { port, byte } => Some((r.source, port, byte)),
                _ => None,
            })
            .collect();
        assert_eq!(ym, [(1, 0, 0x28), (1, 1, 0x11), (2, 2, 0x28), (2, 3, 0x11)]);
        let psg: Vec<_> = records
            .iter()
            .filter_map(|r| match r.context.detail {
                Detail::Psg { byte, .. } => Some((r.source, byte)),
                _ => None,
            })
            .collect();
        assert_eq!(psg, [(1, 0x91), (2, 0x9f)]);

        for claim in CLAIMS {
            assert!(records.iter().any(|r| r.claim == claim), "{claim}");
        }
    }
}

#[test]
fn observed_fifo_beats_preserve_long_writes_invalid_targets_and_the_z80_bank() {
    use top_core::observe::{
        ByteTag, ControlWrite, Destination, Detail, KIND_VDP_DATA, SOURCE_M68000, SOURCE_Z80,
    };

    let mut rom = fixture::header();
    let mut sound = Vec::new();
    for bit in 0..9 {
        sound.extend([0x3e, u8::from(bit >= 7), 0x32, 0x00, 0x60]);
    }
    sound.extend([0x3e, 0x5a, 0x32, 0x00, 0x80, 0x76]); // $180:$0000 -> VDP data
    fixture::sound_boot(&mut rom, &sound);
    let release = rom.split_off(rom.len() - 8);
    for word in [0x8144, 0x8f02, 0xc004, 0] {
        fixture::write(&mut rom, 0xc0_0004, word, true);
    }
    fixture::emit(&mut rom, &[0x207c, 0x00c0, 0, 0x203c, 0x1234, 0x5678]); // A0=data, D0=value
    fixture::emit(&mut rom, &[0x2080; 12]); // MOVE.L D0,(A0) saturates the FIFO
    for word in [0, 0] {
        fixture::write(&mut rom, 0xc0_0004, word, true);
    } // read command
    fixture::write(&mut rom, 0xc0_0001, 0x92, false);
    rom.extend(release);
    fixture::emit(&mut rom, &[0x4e72, 0x2700]);
    let mut session = NativeSession::new(fixture::machine(Board::EARLY_NTSC, &rom, 1));
    session.attach_observation(1).unwrap();
    step(&mut session, RUN.phase);
    let packet = session.observation().unwrap().latest.unwrap();
    assert_eq!(packet.header.gap.dropped, 0);
    let data: Vec<_> = packet
        .records
        .iter()
        .filter(|r| r.kind == KIND_VDP_DATA)
        .collect();
    assert_eq!(data.len(), 26);
    for (index, r) in data[..24].iter().enumerate() {
        let beat = r.context.beat.unwrap();
        let Detail::Data {
            word,
            command,
            destination,
        } = r.context.detail
        else {
            panic!("data")
        };
        assert_eq!(r.source, SOURCE_M68000);
        assert_eq!(word, [0x1234, 0x5678][index % 2]);
        assert_eq!(command.address, 4 + 2 * u32::try_from(index).unwrap());
        assert_eq!(destination, Destination::Cram);
        assert_eq!(beat.request.addr, [0xc0_0000, 0xc0_0002][index % 2]);
        assert_eq!(r.instruction.view(), &[0x20, 0x80]);
        assert_eq!(r.instruction.tag, ByteTag::Complete);
        if index % 2 != 0 {
            assert_eq!(r.context.start, data[index - 1].context.start);
            assert_ne!(
                beat.request.seq,
                data[index - 1].context.beat.unwrap().request.seq
            );
        }
    }
    // A held FIFO beat outlasts an unstalled beat; retries have no extra records.
    let waits: Vec<_> = data[..24]
        .iter()
        .map(|r| r.at.edge - r.context.beat.unwrap().grant)
        .collect();
    assert!(waits.iter().max() > waits.iter().min(), "{waits:?}");
    for (r, source, delivered) in [
        (data[24], SOURCE_M68000, 0x9292),
        (data[25], SOURCE_Z80, 0x5a5a),
    ] {
        assert_eq!(r.source, source);
        assert!(
            matches!(r.context.detail, Detail::Data { word, destination: Destination::Invalid, .. } if word == delivered)
        );
    }
    let z80 = data[25];
    let b = z80.context.beat.unwrap();
    assert_eq!(
        (b.request.addr, b.route, b.bank),
        (0x8000, 0xc0_0000, Some(0x180))
    );
    assert_eq!(z80.context.start.unwrap().bank, Some(0x180));
    assert_eq!(z80.instruction.view(), &[0x32, 0, 0x80]);
    let controls: Vec<_> = packet
        .records
        .iter()
        .filter_map(|r| match r.context.detail {
            Detail::Control { result, .. } => Some(result),
            _ => None,
        })
        .collect();
    assert_eq!(
        controls[2..],
        [
            ControlWrite::First,
            ControlWrite::Command,
            ControlWrite::First,
            ControlWrite::Command
        ]
    );
}

fn a5_rule(
    source: SourceId,
    trigger: top_host_api::RuleTrigger,
    expr: &str,
    mark: bool,
    every: u32,
    once: bool,
) -> top_host_api::Rule {
    use top_host_api::{Rule, RuleAction, RuleOptions, RuleSelector};
    Rule {
        source,
        selector: RuleSelector::Conditional {
            trigger,
            options: RuleOptions {
                condition: Some(expr.into()),
                action: if mark {
                    RuleAction::Mark
                } else {
                    RuleAction::Stop
                },
                every: core::num::NonZeroU32::new(every),
                once,
            },
        },
    }
}

fn a5_frame(session: &mut NativeSession<Md>) -> RunOutcome {
    struct Ignore;
    impl top_host_api::AudioSink for Ignore {
        fn push(&mut self, _: PcmBatch<'_>) {}
    }
    session.run_frame(
        RUN,
        &mut FrameOutputs {
            video: VideoOut::None,
            audio: &mut Ignore,
            effects: &mut Effects,
        },
    )
}

fn a5_stop(session: &mut NativeSession<Md>) -> StopReason {
    for _ in 0..3 {
        if let RunOutcome::Stopped(reason) = a5_frame(session) {
            return reason;
        }
    }
    panic!("expected conditional stop");
}

#[test]
fn a5_vdp_value_line_once_and_replay_both_cpus() {
    use top_host_api::{RuleTrigger::Event, observe::*};
    let rom = observation_program();
    for (source, expr, edge) in [
        (
            crate::M68K,
            "value == $0eee && line == 3 && cpu == 1",
            32991,
        ),
        (
            crate::Z80,
            "value == $5a5a && line == 3 && z80.A == $5a",
            37485,
        ),
    ] {
        let new = || NativeSession::new(fixture::machine(Board::EARLY_NTSC, &rom, 1));
        let (mut session, mut direct) = (new(), new());
        // Saturate the viewer on one run and leave it off on the other.
        if source == crate::Z80 {
            session
                .attach_observation_with(1, CapturePlan::DEFAULT, 0)
                .unwrap();
        }
        let rule = a5_rule(
            source,
            Event {
                kind: KIND_VDP_DATA,
                claim: Some(CLAIM_VDP_DATA),
            },
            expr,
            false,
            1,
            true,
        );
        let id = session.set_rule(rule.clone()).unwrap();
        let tie = session.set_rule(rule).unwrap();
        let stop = a5_stop(&mut session);
        assert_eq!(stop.cut, Time::md(edge + 1));
        assert_eq!(
            stop.stops.iter().map(|s| s.rule_id).collect::<Vec<_>>(),
            [id, tie]
        );
        for s in &stop.stops {
            assert_eq!((s.source, s.at, s.pending), (source, Time::md(edge), false));
            assert_eq!(
                s.detail,
                top_host_api::StopDetail::Event {
                    kind: KIND_VDP_DATA,
                    claim: CLAIM_VDP_DATA
                }
            );
        }
        let mut straight = fixture::machine(Board::EARLY_NTSC, &rom, 2);
        let mut slot = straight.slot();
        assert_eq!(
            straight.run_with_sinks(&mut Play, stop.cut, &mut slot, &mut (), &mut ()),
            top_core::RunOutcome::Reached(stop.cut)
        );
        let (mut scratch, mut cache) = straight.hash_tools();
        assert_eq!(
            hash(&mut session),
            straight.state_hash(&mut scratch, &mut cache).unwrap()
        );
        assert!(!session.armed());
        assert_eq!(session.rule_hits().len(), 2);
        while direct.cut().edge < stop.cut.edge {
            step(&mut direct, RUN.phase);
        }
        assert_eq!(a5_frame(&mut session), RunOutcome::FrameDone);
        assert_eq!(direct.cut(), session.cut());
        assert_eq!(direct.digests(), session.digests());
        assert_eq!(
            save(&mut direct, StateContext::File),
            save(&mut session, StateContext::File)
        );
        assert_eq!(session.rule_status(id).unwrap().matches, 1);
    }
}

#[test]
fn a5_raster_marks_unavailable_counts_and_rewind() {
    use top_host_api::{ANY_EVENT_SOURCE, RuleHitCategory, RuleTrigger::Event, observe::*};
    let (mut session, mut reference) = (native(), native());
    let line = Event {
        kind: KIND_LINE_START,
        claim: None,
    };
    let mark = session
        .set_rule(a5_rule(ANY_EVENT_SOURCE, line, "line >= 0", true, 3, true))
        .unwrap();
    let err = session
        .set_rule(a5_rule(
            ANY_EVENT_SOURCE,
            line,
            "peek8(m68k,$c00004)",
            false,
            1,
            false,
        ))
        .unwrap();
    let miss = session
        .set_rule(a5_rule(
            ANY_EVENT_SOURCE,
            line,
            "line == 999",
            false,
            1,
            false,
        ))
        .unwrap();
    assert!(session.enable_rewind(8 * 1024 * 1024));
    session.capture_rewind().unwrap().unwrap();
    for _ in 0..2 {
        assert_eq!(
            step(&mut session, RUN.phase),
            step(&mut reference, RUN.phase)
        );
        assert_eq!(hash(&mut session), hash(&mut reference));
        assert_eq!(
            save(&mut session, StateContext::File),
            save(&mut reference, StateContext::File)
        );
    }
    let report = session.rule_hits();
    assert_eq!(report.len(), 2);
    assert_eq!(report[0].rule_id, err);
    assert!(matches!(
        report[0].category,
        RuleHitCategory::Unavailable { offset: 0, .. }
    ));
    assert_eq!(
        (report[1].rule_id, report[1].category),
        (mark, RuleHitCategory::Mark)
    );
    assert_eq!(session.rule_status(err).unwrap().matches, 0);
    assert_eq!(session.rule_status(mark).unwrap().matches, 3);
    assert_eq!(session.rule_status(miss).unwrap().matches, 0);
    session.capture_rewind().unwrap().unwrap();
    session.rewind(1).unwrap();
    assert!(session.rule_hits().is_empty());
    assert_eq!(
        session.rule_status(mark).unwrap(),
        top_host_api::RuleStatus::default()
    );
    let speculative_stop = session
        .set_rule(a5_rule(ANY_EVENT_SOURCE, line, "line >= 0", false, 1, true))
        .unwrap();
    step(&mut session, ExecutionPhase::Speculative);
    assert_eq!(
        session.rule_status(speculative_stop).unwrap(),
        top_host_api::RuleStatus::default()
    );
    assert!(session.rule_hits().is_empty());
    assert!(!session.rule_status(err).unwrap().disabled);
}

#[test]
fn a5_raster_stop_interrupted_step_and_conditional_pc() {
    use top_host_api::{ANY_EVENT_SOURCE, RuleTrigger, observe::*};
    let mut rom = fixture::header();
    fixture::emit(&mut rom, &[0x7003, 0x5280, 0x60fc]); // MOVEQ #3,D0; ADDQ.L #1,D0; BRA back
    let mut session = NativeSession::new(fixture::machine(Board::EARLY_NTSC, &rom, 1));
    let pc = RuleTrigger::Pc(0x102);
    let mark = session
        .set_rule(a5_rule(crate::M68K, pc, "m68k.D0 < 5", true, 2, true))
        .unwrap();
    let id = session
        .set_rule(a5_rule(
            crate::M68K,
            pc,
            "m68k.D0 == 5 && pc == $102",
            false,
            1,
            true,
        ))
        .unwrap();
    let hit = a5_stop(&mut session);
    assert_eq!(hit.stops.len(), 1);
    assert_eq!(hit.stops[0].rule_id, id);
    assert_eq!(session.rule_status(mark).unwrap().matches, 2);
    let invalid = a5_rule(crate::M68K, pc, "(", false, 1, false);
    assert!(session.replace_rule(id, invalid).is_err());
    assert_eq!(session.rule_status(id).unwrap().actions, 1);
    let replacement = session
        .replace_rule(id, a5_rule(crate::M68K, pc, "0", true, 1, false))
        .unwrap();
    assert_ne!(replacement, id);
    assert!(session.rule_status(id).is_none());
    session.clear_rule(replacement).unwrap();
    let line = session
        .set_rule(a5_rule(
            ANY_EVENT_SOURCE,
            RuleTrigger::Event {
                kind: KIND_LINE_START,
                claim: Some(CLAIM_RASTER_LINE),
            },
            "line == 3",
            false,
            1,
            true,
        ))
        .unwrap();
    let step_id = session
        .step(top_host_api::StepUnit::Instruction { master: crate::Z80 })
        .unwrap();
    let hit = a5_stop(&mut session);
    assert_eq!(hit.stops[0].rule_id, line);
    assert!(hit.step_pending);
    assert_eq!(hit.cut.edge, hit.stops[0].at.edge + 1);
    assert!(hit.stops.iter().all(|s| s.rule_id != step_id));
    assert_eq!(session.rule_hits().len(), 2);
    assert!(session.rule_hits().iter().all(|hit| hit.rule_id != id));
}

#[test]
fn a5_dense_marks_retain_order_across_batches() {
    use top_host_api::{ANY_EVENT_SOURCE, RuleTrigger, observe::KIND_LINE_START};
    let (mut session, mut reference) = (native(), native());
    let rule = a5_rule(
        ANY_EVENT_SOURCE,
        RuleTrigger::Event {
            kind: KIND_LINE_START,
            claim: None,
        },
        "1",
        true,
        1,
        false,
    );
    let ids: Vec<_> = (0..16)
        .map(|_| session.set_rule(rule.clone()).unwrap())
        .collect();
    assert_eq!(
        step(&mut session, RUN.phase),
        step(&mut reference, RUN.phase)
    );
    assert_eq!(
        save(&mut session, StateContext::File),
        save(&mut reference, StateContext::File)
    );
    let count = session.rule_status(ids[0]).unwrap().actions;
    assert!(count > 200);
    for id in &ids {
        assert_eq!(session.rule_status(*id).unwrap().actions, count);
    }
    let log = session.rule_hits();
    assert_eq!(log.len(), 128);
    for line in log.chunks_exact(ids.len()) {
        assert!(line.iter().all(|hit| hit.at == line[0].at));
        assert!(line.iter().map(|hit| hit.rule_id).eq(ids.iter().copied()));
    }
}

#[test]
fn verify_takes_its_input_from_the_movie_only() {
    use crate::VerifyGate as _;

    let mut s = native();
    let hold = s.enter_verify().unwrap();
    assert_eq!(s.sample_pad(0, 1), Err(EventError::Refused));
    assert_eq!(
        s.sample_converter_pause(s.cut(), true),
        Err(EventError::Refused)
    );
    let option = |key: &str, value: &str| HostEvent {
        at: None,
        kind: HostEventKind::Option {
            key: key.into(),
            value: value.into(),
        },
    };
    let plug = option(crate::PAD_KEYS[1], "none");
    assert_eq!(s.push_event(plug), Err(EventError::Refused));
    let input = HostEventKind::Pad {
        port: 0,
        buttons: 1,
    };
    crate::verify::proof::only_the_movie_reaches(&mut s, hold, &input, true);

    // A hold is worth nothing once its claim is over.
    let mut s = native();
    let hold = s.enter_verify().unwrap();
    s.leave_integrity_claim();
    let input = HostEvent {
        at: None,
        kind: input,
    };
    assert_eq!(s.feed_verified(&hold, input), Err(EventError::Refused));
}

#[test]
#[allow(clippy::too_many_lines)] // One replay fixture covers all of the gate checks.
fn gate_p_conformance_md() {
    use crate::{IntegrityClaim, PaletteEdit};
    use top_host_api::{DebugError, Rule, RuleSelector};

    for claim in [
        IntegrityClaim::Hardcore,
        IntegrityClaim::Ranked,
        IntegrityClaim::Verify,
    ] {
        let mut s = native();
        assert!(s.enable_rewind(8 * 1024 * 1024));
        s.set_rule(Rule {
            source: crate::M68K,
            selector: RuleSelector::Instruction { pc: 0x200 },
        })
        .unwrap();
        let _pause = s.pause_handle().unwrap();
        s.capture_palette_pixels(true).unwrap();
        s.attach_observation(1).unwrap();
        s.enter_integrity_claim(claim).unwrap();
        assert_eq!(s.active_integrity_claim(), Some(claim));
        assert!(s.integrity_mode());
        assert!(!s.armed());
        assert!(s.rules().is_empty());
        assert!(s.probe().is_none());
        assert_eq!(s.pause_handle().err(), Some(DebugError::Refused));
        assert!(s.attach_observation(2).is_err());
        assert_eq!(s.capture_palette_pixels(true), Err(DebugError::Refused));
        assert_eq!(
            s.edit_palette(PaletteEdit::Set {
                index: 1,
                word: 0x222,
                locked: false,
            }),
            Err(DebugError::Refused)
        );
        let saved = save(&mut s, StateContext::File);
        assert_eq!(
            s.load_state(StateContext::File, StateSource::Bytes(&saved)),
            Err(StateError::Refused)
        );
        assert_eq!(s.rewind(1), Err(StateError::Refused));
        assert_eq!(
            s.import_ram(top_core::MdMemoryRegion::WorkRam, 0, &[0; top_state::PAGE]),
            Err(top_core::RamImportError::UnexposedRegion)
        );
        assert_eq!(
            s.set_cheats(top_cheats::Patches::from_patches([
                top_cheats::Patch::RamByte {
                    address: 0xff_0000,
                    value: 1,
                },
            ])),
            top_cheats::Support {
                rom: false,
                ram: false,
            }
        );
        assert_eq!(
            s.push_event(HostEvent {
                at: None,
                kind: HostEventKind::Option {
                    key: "md_strict_video".into(),
                    value: "on".into(),
                },
            }),
            Err(EventError::Refused)
        );
        // Refused operations never drop the active claim.
        assert_eq!(s.active_integrity_claim(), Some(claim));

        s.leave_integrity_claim();
        assert_eq!(s.active_integrity_claim(), None);
        assert!(!s.integrity_mode());
        assert_eq!(
            s.enter_integrity_claim(claim),
            Err(DebugError::IntegrityRequiresColdBoot)
        );
        s.load_state(StateContext::File, StateSource::Bytes(&saved))
            .unwrap();
        assert_eq!(s.active_integrity_claim(), None);
    }

    // `set_integrity_mode` delegates cleanly and leaving taints cold-boot entry.
    let mut mode = native();
    mode.set_integrity_mode(true).unwrap();
    assert_eq!(
        mode.active_integrity_claim(),
        Some(IntegrityClaim::Hardcore)
    );
    mode.set_integrity_mode(false).unwrap();
    assert_eq!(mode.active_integrity_claim(), None);
    assert_eq!(
        mode.enter_integrity_claim(IntegrityClaim::Hardcore),
        Err(DebugError::IntegrityRequiresColdBoot)
    );

    // Entry after advancing past cut 0 or tainting via import/cheat fails,
    // and `set_integrity_mode(true)` closes the gate without minting a claim.
    let mut advanced = native();
    step(&mut advanced, RUN.phase);
    assert_eq!(
        advanced.enter_integrity_claim(IntegrityClaim::Hardcore),
        Err(DebugError::IntegrityRequiresColdBoot)
    );
    advanced.set_integrity_mode(true).unwrap();
    assert!(advanced.integrity_mode());
    assert_eq!(advanced.active_integrity_claim(), None);

    let mut cheated = native();
    let support = cheated.set_cheats(top_cheats::Patches::from_patches([
        top_cheats::Patch::RamByte {
            address: 0xff_0000,
            value: 1,
        },
    ]));
    assert!(support.ram);
    assert!(matches!(
        cheated.enter_integrity_claim(IntegrityClaim::Hardcore),
        Err(DebugError::IntegrityOption(_))
    ));
}
