// SPDX-License-Identifier: MPL-2.0
use alloc::{vec, vec::Vec};
use core::num::{NonZeroU8, NonZeroU64};

use top_host_api::{
    AudioSink, ControlError, CoreSession, DebugError, Effect, EffectSink, EventError,
    ExecutionPhase, FrameOutputs, HostEvent, HostEventKind, MediaControl, PcmBatch, PortSet,
    ResetKind, RunControl, RunOutcome, StateContext, StateError, Time, VideoOut,
};

use super::{input::pad_word, *};
use crate::IntegrityClaim;

#[path = "../../../../testroms/pcfx/v810.rs"]
mod fixture;

fn bios() -> PcfxBios {
    PcfxBios::synthetic(fixture::mailbox_image().into_boxed_slice()).unwrap()
}

fn boot(fxbmp: bool) -> PcfxSession {
    let boot = PcfxBoot::disc(bios(), fxbmp, Vec::new());
    PcfxSession::boot(boot, NonZeroU64::MIN).unwrap()
}

/// Two discs that differ only in length.
fn discs() -> Vec<top_core::CdMedia> {
    let disc = |lead_out| {
        let track = top_core::CdTrack {
            start: 0,
            index_one: 150,
            data: false,
        };
        top_core::CdMedia::try_new(vec![track].into_boxed_slice(), lead_out).unwrap()
    };
    vec![disc(152), disc(153)]
}

fn boot_discs() -> PcfxSession {
    let boot = PcfxBoot::disc(bios(), false, discs());
    PcfxSession::boot(boot, NonZeroU64::MIN).unwrap()
}

#[derive(Default)]
struct Collect {
    audio: usize,
}

impl AudioSink for Collect {
    fn push(&mut self, batch: PcmBatch<'_>) {
        self.audio += batch.frames.len();
    }
}

struct Ignore;

impl EffectSink for Ignore {
    fn stage(&mut self, _: Effect) {}
}

/// Run one retained field; returns the picture size and the sample count.
fn field(session: &mut PcfxSession) -> ((u32, u32), usize) {
    let mut audio = Collect::default();
    let mut effects = Ignore;
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut audio,
        effects: &mut effects,
    };
    let control = RunControl {
        video: true,
        audio: true,
        audio_never_needed: false,
        phase: ExecutionPhase::Retained,
    };
    assert_eq!(session.run_frame(control, &mut out), RunOutcome::FrameDone);
    let size = match out.video {
        VideoOut::Software(frame) => (frame.width, frame.height),
        _ => panic!("no picture"),
    };
    (size, audio.audio)
}

fn pad(session: &mut PcfxSession, buttons: u16) -> Result<(), EventError> {
    session.push_event(HostEvent {
        at: None,
        kind: HostEventKind::Pad { port: 0, buttons },
    })
}

#[test]
fn boots_with_a_pad_and_delivers_fields() {
    let mut session = boot(false);
    assert_eq!(session.device(0), Some(1));
    assert_eq!(session.device(1), Some(0));
    assert_eq!(session.device(2), None);
    assert!(session.media().is_none());
    assert!(session.slot_ready());
    let (size, samples) = field(&mut session);
    assert_eq!(size, (1024, 240));
    assert!(samples > 0);
    assert!(session.slot_ready());
    assert!(session.digests().is_some());
    assert!(session.take_field_cadence().is_some());
}

#[test]
fn interlaced_fields_declare_one_rate() {
    assert_interlaced_rate(4);
}

#[test]
#[ignore = "600-field headless cadence measurement"]
fn interlaced_rate_replay() {
    assert_interlaced_rate(600);
}

fn assert_interlaced_rate(fields: u64) {
    let mut asm = fixture::Asm::new();
    asm.op32(0x3d, 0, 0, 0x300); // OUT.H: select the encoder's control register.
    asm.op32(0x28, 0, 1, 2); // MOVEA: interlaced display mode.
    asm.op32(0x3d, 0, 1, 0x304); // OUT.H: write the mode.
    asm.op16(0x1a, 0, 0); // HALT.
    let bios = PcfxBios::synthetic(fixture::boot_image(&asm.finish()).into_boxed_slice()).unwrap();
    let mut session =
        PcfxSession::boot(PcfxBoot::disc(bios, false, Vec::new()), NonZeroU64::MIN).unwrap();

    let advance = |session: &mut PcfxSession| {
        let control = RunControl {
            video: false,
            audio: false,
            audio_never_needed: false,
            phase: ExecutionPhase::Retained,
        };
        let mut out = FrameOutputs {
            video: VideoOut::None,
            audio: &mut Collect::default(),
            effects: &mut Ignore,
        };
        assert_eq!(session.run_frame(control, &mut out), RunOutcome::FrameDone);
        session.take_field_cadence().unwrap()
    };

    let line = PcfxTimebase::LINE;
    advance(&mut session); // Finish the power-on field and enter interlace.
    assert_eq!(advance(&mut session), (262 * line, true));
    let mut rate = session.av_info().fps;
    let mut changes = 0;
    for field in 0..fields {
        assert_eq!(advance(&mut session), ((263 - field % 2) * line, true));
        let next = session.av_info().fps;
        assert_eq!(session.fixed_field_ticks(), next.denominator.get());
        changes += usize::from(next != rate);
        rate = next;
    }
    assert_eq!(changes, 0, "declared rate changes in {fields} fields");
    assert_eq!(rate.denominator.get(), 525 * line / 2);
}

#[test]
fn discs_are_swapped_through_the_tray() {
    let mut session = boot_discs();
    assert!(!session.ejected());
    assert_eq!((session.image_count(), session.image_index()), (2, 0));
    // A disc is chosen only with the tray open.
    assert_eq!(session.set_image_index(1), Err(ControlError::Refused));
    session.set_ejected(true).unwrap();
    assert!(session.ejected());
    assert_eq!(session.image_index(), 0);
    field(&mut session);
    let open = session.save_bytes(StateContext::File).unwrap();
    assert_eq!(session.set_image_index(2), Err(ControlError::Unsupported));
    session.set_image_index(1).unwrap();
    session.set_ejected(false).unwrap();
    field(&mut session);
    assert!(!session.ejected());
    assert_eq!(session.image_index(), 1);
    session.load_bytes(StateContext::File, &open).unwrap();
    assert!(session.ejected());
    assert_eq!(session.image_index(), 0);

    // Another disc set is another machine.
    assert!(boot(false).load_bytes(StateContext::File, &open).is_err());
    assert!(boot(false).media().is_none());
}

#[test]
fn a_console_powers_on_with_the_chosen_disc_and_devices() {
    let ports = [PcfxPortDevice::Mouse, PcfxPortDevice::Pad];
    let start = |first| {
        let boot = PcfxBoot::disc(bios(), false, discs()).starting_with(ports, first);
        PcfxSession::boot(boot, NonZeroU64::MIN)
    };
    let mut session = start(1).unwrap();
    assert!(!session.ejected());
    assert_eq!(session.image_index(), 1);
    assert_eq!((session.device(0), session.device(1)), (Some(2), Some(1)));

    // A power cycle queues the same start, in the same order.
    let before = session.state_hash().unwrap();
    field(&mut session);
    assert_eq!(session.image_index(), 1);
    session.reset(ResetKind::PowerOn).unwrap();
    assert_eq!(session.state_hash().unwrap(), before);

    assert_eq!(start(2).err(), Some(PcfxBiosError::DiscSet));
    let empty = PcfxBoot::disc(bios(), false, Vec::new()).starting_with(ports, 1);
    let refused = PcfxSession::boot(empty, NonZeroU64::MIN).err();
    assert_eq!(refused, Some(PcfxBiosError::DiscSet));
}

#[test]
fn a_movie_gets_what_the_console_started_with() {
    let mut card = vec![0; PcfxSaveStore::FxBmp.capacity()];
    card[7] = 9;
    let formatted = boot(true);
    let internal = formatted.backup(PcfxSaveStore::Internal).unwrap().0;
    let named: Vec<_> = (1u8..)
        .zip(discs())
        .map(|(seed, disc)| disc.with_fingerprint([seed; 32]))
        .collect();
    let ports = [PcfxPortDevice::Pad, PcfxPortDevice::Mouse];
    let mut session = PcfxSession::boot_with_backups(
        PcfxBoot::disc(bios(), true, named).starting_with(ports, 1),
        NonZeroU64::MIN,
        Some(internal),
        Some(&card),
    )
    .unwrap();
    let media = session.movie_media().unwrap();
    assert_eq!(media.discs, [([1; 32], 152), ([2; 32], 153)]);
    assert_eq!((media.first, media.ports), (Some(1), ports));
    // A memory that starts as the console formats it is no save.
    assert_eq!(media.saves, [None, Some(card.into_boxed_slice())]);
    assert_eq!(media.bios.bytes, 1 << 20);

    // Later changes are records of the movie.
    session.set_device(0, 0).unwrap();
    session.set_ejected(true).unwrap();
    field(&mut session);
    session.reset(ResetKind::PowerOn).unwrap();
    assert_eq!(session.movie_media().unwrap(), media);
    assert_eq!(session.unrecordable_part(), None);

    // Nothing tells which file a disc without a fingerprint is.
    let unnamed = boot_discs();
    assert_eq!(unnamed.movie_media(), None);
    assert!(unnamed.unrecordable_part().is_some());
}

#[test]
fn host_pad_bits_follow_the_board_layout() {
    // (libretro id, board bit)
    for (host, guest) in [
        (8, 0),
        (0, 1),
        (1, 2),
        (9, 3),
        (10, 4),
        (11, 5),
        (2, 6),
        (3, 7),
        (4, 8),
        (7, 9),
        (5, 10),
        (6, 11),
        (12, 12),
        (13, 14),
    ] {
        assert_eq!(pad_word(1 << host), 1 << guest, "host bit {host}");
    }
}

#[test]
fn mouse_needs_a_mouse_in_its_port() {
    let mut session = boot(false);
    let motion = |port| HostEvent {
        at: None,
        kind: HostEventKind::Mouse {
            port,
            dx: 4,
            dy: -2,
            buttons: 1,
        },
    };
    assert_eq!(session.push_event(motion(0)), Err(EventError::Unsupported));
    assert_eq!(pad(&mut session, 1), Ok(()));
    // Hosts poll both seats; an empty one drops the pad.
    assert_eq!(
        session.push_event(HostEvent {
            at: None,
            kind: HostEventKind::Pad {
                port: 1,
                buttons: 1
            },
        }),
        Ok(())
    );
    session.set_device(1, 2).unwrap();
    assert_eq!(session.device(1), Some(2));
    assert_eq!(session.push_event(motion(1)), Ok(()));
}

#[test]
fn states_replay_identically_and_reject_other_identities() {
    for context in [StateContext::File, StateContext::SameBinary] {
        let mut session = boot(true);
        field(&mut session);
        pad(&mut session, 1 << 8).unwrap();
        let state = session.save_bytes(context).unwrap();
        field(&mut session);
        let expected = (session.state_hash().unwrap(), session.digests());
        session.load_bytes(context, &state).unwrap();
        field(&mut session);
        assert_eq!((session.state_hash().unwrap(), session.digests()), expected);

        let mut corrupt = state.clone();
        *corrupt.last_mut().unwrap() ^= 1;
        let cut = session.cut();
        assert_eq!(
            session.load_bytes(context, &corrupt),
            Err(StateError::Invalid)
        );
        assert_eq!(session.cut(), cut);
    }
    let state = boot(true).save_bytes(StateContext::File).unwrap();
    assert!(boot(false).load_bytes(StateContext::File, &state).is_err());
    assert_eq!(
        boot(true).save_bytes(StateContext::Netplay),
        Err(StateError::Unsupported)
    );
}

#[test]
fn rewind_returns_to_an_earlier_field() {
    let mut session = boot(false);
    assert!(session.configure_rewind(16 << 20, 8));
    field(&mut session);
    let capture = session.capture_rewind().unwrap().unwrap();
    assert!(session.accept_rewind(capture.compress().unwrap()));
    let (cut, hash) = (session.cut(), session.state_hash().unwrap());
    field(&mut session);
    let capture = session.capture_rewind().unwrap().unwrap();
    assert!(session.accept_rewind(capture.compress().unwrap()));
    session.rewind(1).unwrap();
    assert_eq!(session.cut(), cut);
    assert_eq!(session.state_hash().unwrap(), hash);
}

#[test]
fn run_ahead_leaves_the_retained_timeline_unchanged() {
    let mut plain = boot(false);
    let mut ahead = boot(false);
    ahead.set_run_ahead(NonZeroU8::new(2)).unwrap();
    for _ in 0..3 {
        let expected = field(&mut plain);
        assert_eq!(field(&mut ahead), expected);
        assert_eq!(ahead.cut(), plain.cut());
        assert_eq!(ahead.digests(), plain.digests());
        assert_eq!(ahead.state_hash().unwrap(), plain.state_hash().unwrap());
    }
}

#[test]
fn power_cycle_keeps_what_is_plugged_in() {
    let mut session = boot(true);
    session.set_device(1, 2).unwrap();
    field(&mut session);
    let cells = session.backup(PcfxSaveStore::Internal).unwrap().0.to_vec();
    session.reset(ResetKind::PowerOn).unwrap();
    assert_eq!(session.cut(), Time::pcfx(0));
    assert_eq!(session.device(0), Some(1));
    assert_eq!(session.device(1), Some(2));
    assert_eq!(
        session.backup(PcfxSaveStore::Internal).unwrap().0,
        cells.as_slice()
    );
}

#[test]
fn fixture_firmware_earns_no_integrity_claim() {
    let mut session = boot(false);
    assert!(matches!(
        session.enter_integrity_claim(IntegrityClaim::Hardcore),
        Err(DebugError::IntegrityOption(_))
    ));
    assert!(!session.integrity_mode());
}

mod debugger;

mod audio_cd;

fn upload(first: u8, last: u8) -> PcfxSession {
    let a = fixture::huexe_image(0xe00, 1, &[first]);
    let b = fixture::huexe_image(0xe00, 1, &[last]);
    let mut asm = fixture::Asm::new();
    asm.op16(0x1a, 0, 0);
    let code = fixture::huexe_image(0x8000, 2, &asm.finish());
    let program = HuExeProgram::parse([a, b, code]).unwrap();
    let bios = bios();
    let system = System::pcfx_power_on_with_program(
        PcfxProfile::fxga(&bios, true),
        bios,
        NonZeroU64::MIN,
        &program,
    )
    .unwrap();
    PcfxSession::from_pcfx_system(system)
}

#[test]
fn fxga_upload_states_rewind_and_power_cycle_share_launch_identity() {
    let mut session = upload(1, 2);
    let initial = session.save_bytes(StateContext::File).unwrap();
    let mut different = upload(2, 1);
    assert_ne!(session.launch_fingerprint(), different.launch_fingerprint());
    assert!(different.load_bytes(StateContext::File, &initial).is_err());

    field(&mut session);
    assert!(session.configure_rewind(32 << 20, 8));
    let before = session.state_hash().unwrap();
    let capture = session.capture_rewind().unwrap().unwrap();
    assert!(session.accept_rewind(capture.compress().unwrap()));
    field(&mut session);
    let capture = session.capture_rewind().unwrap().unwrap();
    assert!(session.accept_rewind(capture.compress().unwrap()));
    session.rewind(1).unwrap();
    assert_eq!(session.state_hash().unwrap(), before);

    assert!(session.system.pcfx_edit_storage(&[
        (top_core::pcfx::PcfxStorage::InternalBackup, 64, &[0x21]),
        (top_core::pcfx::PcfxStorage::FxBmp, 64, &[0x43]),
    ]));
    session.reset(ResetKind::PowerOn).unwrap();
    assert_eq!(session.system.pcfx_v810().pc(), 0x8000);
    assert_eq!(session.system.pcfx_dram()[0xe00], 2);
    assert_eq!(session.backup(PcfxSaveStore::Internal).unwrap().0[64], 0x21);
    assert_eq!(session.backup(PcfxSaveStore::FxBmp).unwrap().0[64], 0x43);
}

#[test]
fn fxga_debugger_inspects_buffers_and_shares_opt_in_command_capture() {
    use top_core::pcfx::{PcfxSpace, PcfxWidth};
    use top_host_api::{PcfxAuroraRequest, PcfxChip, PcfxEventKind};

    assert!(!boot(false).pcfx_aurora_supported());
    let mut card = upload(1, 2);
    assert!(card.pcfx_aurora_supported());
    let before = card.state_hash().unwrap();
    for (request, width, height) in [
        (PcfxAuroraRequest::Display(0), 256, 240),
        (PcfxAuroraRequest::Display(1), 256, 240),
        (PcfxAuroraRequest::Depth, 256, 240),
        (PcfxAuroraRequest::Texture(15), 256, 256),
    ] {
        let view = card.pcfx_aurora_view(request).unwrap();
        let image = view.image.unwrap();
        assert_eq!((image.image.width, image.image.height), (width, height));
        assert_eq!(image.words.len(), usize::from(width) * usize::from(height));
    }
    assert_eq!(card.state_hash().unwrap(), before);

    card.set_pcfx_events(true).unwrap();
    card.system
        .submit_pcfx(
            card.cut(),
            PcfxHostEvent::Write {
                space: PcfxSpace::Io,
                address: 0x0050_0000,
                width: PcfxWidth::Word,
                data: 0xbeef_a201,
            },
        )
        .unwrap();
    let _ = field(&mut card);
    let fifo = card.pcfx_aurora_view(PcfxAuroraRequest::Fifo).unwrap();
    assert!(fifo.fifo.is_empty());
    assert_eq!(fifo.recent_commands.len(), 1);
    assert!(matches!(
        fifo.recent_commands[0].kind,
        PcfxEventKind::AuroraCommand {
            opcode: 10,
            option: 2,
            words: 0,
            ..
        }
    ));
    let events = card.pcfx_events_view().unwrap();
    assert!(events.aurora);
    let mut captured = events.fields.iter().flat_map(|field| field.events.iter());
    assert!(captured.clone().any(|event| matches!(
        event.kind,
        PcfxEventKind::Write {
            chip: PcfxChip::Aurora,
            port: 0,
            ..
        }
    )));
    assert!(captured.any(|event| *event == fifo.recent_commands[0]));
}

#[test]
fn run_ahead_does_not_alter_the_machine() {
    let mut session = boot(false);
    session.set_run_ahead(NonZeroU8::new(2)).unwrap();
    let entries = top_host_api::entry_list(&[], &session.integrity());
    assert!(
        entries
            .iter()
            .all(|entry| entry.class != top_host_api::EnhancementClass::MachineAltering)
    );
    assert!(
        entries
            .iter()
            .any(|entry| entry.class == top_host_api::EnhancementClass::InformedPresentation)
    );
    // A movie binds to the configuration, so run-ahead is not part of it.
    session.set_run_ahead(None).unwrap();
    let plain = top_host_api::entry_list(&[], &session.integrity());
    let configuration = |entries: &[top_host_api::wire::Entry]| {
        entries
            .iter()
            .filter(|entry| entry.class == top_host_api::EnhancementClass::Configuration)
            .map(|entry| entry.id.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(configuration(&entries), configuration(&plain));
}
