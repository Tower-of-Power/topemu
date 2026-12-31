// SPDX-License-Identifier: MPL-2.0
//! Session tests on project-authored bytes only: the paired reset stub and
//! tiny guest programs, no firmware and no game.
use super::*;
use crate::{inspect_slot, ngp_saves::cartridge_key};
use top_core::{
    cartridge::ngp::{Evidence, Timing},
    ngp::{
        BIOS_LEN,
        persist::{MemFiles, Pumped, Store},
    },
};
use top_host_api::{
    EffectSink,
    clock::{CivilTime, HostInstant},
};

/// Saturday, 2024-06-15 10:29:59.
const CAL: [u8; 7] = [0x24, 0x06, 0x15, 0x10, 0x29, 0x59, 6];
const WALL: CivilTime = CivilTime::new(1_718_447_399).unwrap();
/// 2025-01-02 03:04:05.
const LATER: CivilTime = CivilTime::new(1_735_787_045).unwrap();
const NOW: u64 = 1_800_000_000;
const FIELD: u64 = 204_970;

/// The host at `utc` in a zone where the player's wall shows [`WALL`].
fn host(utc: u64) -> ClockChoice {
    host_at(utc, WALL)
}

fn host_at(utc: u64, wall: CivilTime) -> ClockChoice {
    let ahead = i128::from(wall.seconds()) - i128::from(utc);
    ClockChoice::Host(HostInstant {
        utc,
        offset_seconds: ahead.try_into().unwrap(),
    })
}

/// The paired reset stub of the synthetic fixtures, and optionally a BIOS-space
/// shutdown routine the cartridge jumps to.
pub(super) fn bios(shutdown: bool) -> Vec<u8> {
    let mut bios = vec![0xff; BIOS_LEN];
    let reset = [
        6, 7, 0x47, 0, 0x6c, 0, 0, 0x08, 0x3c, 0x20, 0x08, 0x3d, 0xff, 0x08, 0x3e, 0x80, 0x08,
        0x3f, 0x7f, 0x08, 0x5c, 0xff, 0x08, 0x5d, 0xff, 0x08, 0x68, 0x17, 0x08, 0x69, 0x17, 0x08,
        0x6a, 0x10, 0xf1, 0, 0x40, 0, 0, 0xe2, 0x1c, 0, 0x20, 0x20, 0xb0, 0xd8,
    ];
    bios[..reset.len()].copy_from_slice(&reset);
    bios[0xff00..0xff04].copy_from_slice(&[0, 0, 0xff, 0]);
    if shutdown {
        let store = |address: u8, value: u8| [0xf1, address, 0, 0, value];
        let mut code = Vec::new();
        for (address, value) in [(0x6e, 4), (0x6f, 0xb1), (0xb6, 0x05), (0xb6, 0x50)] {
            code.extend(store(address, value));
        }
        code.extend([0x05, 0x68, 0xfe]);
        bios[0x200..0x200 + code.len()].copy_from_slice(&code);
    }
    bios
}

/// A cartridge whose entry runs `program`.
pub(super) fn cart(title: &[u8; 12], program: &[u8]) -> Vec<u8> {
    let mut cart = vec![0xff; 0x8_0000];
    cart[..64].fill(0);
    cart[..28].copy_from_slice(b" LICENSED BY SNK CORPORATION");
    cart[28..32].copy_from_slice(&0x20_0040u32.to_le_bytes());
    cart[35] = 16;
    cart[36..48].copy_from_slice(title);
    cart[64..64 + program.len()].copy_from_slice(program);
    cart
}

pub(super) fn cartridge(image: Vec<u8>) -> Cartridge {
    Cartridge {
        image: image.into(),
        evidence: Evidence::Auto,
        timing: Timing::IMMEDIATE,
    }
}

/// `LD (4000+n),value` and a loop.
fn writes(n: u8, value: u8) -> Vec<u8> {
    vec![0xf1, n, 0x40, 0, value, 0x68, 0xfe]
}

fn game() -> Cartridge {
    cartridge(cart(b"TOPEMU GAME1", &writes(0, 0xa5)))
}

pub(super) fn boot_with(
    model: Model,
    firmware: Vec<u8>,
    game: Cartridge,
    clock: ClockChoice,
    loaded: Option<&Loaded>,
) -> NgpSession {
    NgpSession::boot(NgpBoot {
        model,
        bios: Some(firmware.into()),
        cartridge: Some(game),
        clock,
        loaded,
        factory: false,
        instance: NonZeroU64::MIN,
    })
    .expect("the synthetic boot opens")
}

fn session() -> NgpSession {
    boot_with(
        Model::Ngpc,
        bios(false),
        game(),
        ClockChoice::Fixed(WALL),
        None,
    )
}

#[derive(Default, Debug, Eq, PartialEq)]
struct Audio {
    first: Option<u64>,
    frames: Vec<[i16; 2]>,
}

impl AudioSink for Audio {
    fn push(&mut self, batch: PcmBatch<'_>) {
        let first = *self.first.get_or_insert(batch.first);
        assert_eq!(batch.first, first + self.frames.len() as u64);
        assert_eq!(batch.rate, PCM_RATE);
        self.frames.extend_from_slice(batch.frames);
    }
}

#[derive(Default)]
struct Effects(Vec<Effect>);

impl EffectSink for Effects {
    fn stage(&mut self, effect: Effect) {
        self.0.push(effect);
    }
}

struct Field {
    pcm: Audio,
    picture: u64,
    info: FieldInfo,
    effects: Vec<Effect>,
}

fn run(session: &mut NgpSession, phase: ExecutionPhase) -> Field {
    let mut pcm = Audio::default();
    let mut effects = Effects::default();
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut pcm,
        effects: &mut effects,
    };
    assert_eq!(
        session.run_frame(
            RunControl {
                video: true,
                audio: true,
                audio_never_needed: false,
                phase
            },
            &mut out
        ),
        RunOutcome::FrameDone,
    );
    let VideoOut::Software(frame) = out.video else {
        panic!("a field has a picture")
    };
    assert_eq!(frame.format, PixelFormat::Xrgb8888);
    assert_eq!((frame.width, frame.height, frame.pitch), (160, 152, 640));
    let picture = top_state::xxh64(0, frame.pixels);
    let info = *frame.field.expect("a field header");
    Field {
        pcm,
        picture,
        info,
        effects: effects.0,
    }
}

fn retained(session: &mut NgpSession) -> Field {
    run(session, ExecutionPhase::Retained)
}

/// One retained field, for the sibling tests that only need the machine to run.
pub(super) fn run_retained_field(session: &mut NgpSession) {
    retained(session);
}

#[derive(Default)]
struct Bytes(Vec<u8>);

impl StateSink for Bytes {
    fn write(&mut self, bytes: &[u8]) -> Result<(), StateError> {
        self.0.extend_from_slice(bytes);
        Ok(())
    }
}

fn save(session: &mut NgpSession, context: StateContext) -> Vec<u8> {
    let mut bytes = Bytes::default();
    session.save_state(context, &mut bytes).unwrap();
    bytes.0
}

fn pad(session: &mut NgpSession, buttons: u16) {
    session
        .push_event(HostEvent {
            at: None,
            kind: HostEventKind::Pad { port: 0, buttons },
        })
        .unwrap();
}

fn pairs(through: u64) -> usize {
    usize::try_from(through.div_ceil(256)).unwrap()
}

/// A store holding nothing, and the load a boot of `game` reads from it.
fn empty_store(game: &Cartridge) -> (Store<MemFiles>, Loaded) {
    let mut store = Store::new(MemFiles::default());
    let key = cartridge_key(Some(game)).unwrap();
    let loaded = store.load(Model::Ngpc as u8, key).unwrap();
    (store, loaded)
}

#[test]
fn a_field_runs_to_the_vblank_entry_with_pcm_video_and_digests() {
    let mut s = session();
    let first = retained(&mut s);
    assert_eq!(s.cut(), Time::ngp(FIELD));
    assert_eq!(
        (first.info.index, first.info.aligned, first.info.complete),
        (0, true, true)
    );
    assert_eq!((first.info.start, first.info.end), (Time::ngp(0), s.cut()));
    assert_eq!(first.pcm.first, Some(0));
    assert_eq!(first.pcm.frames.len(), pairs(FIELD));
    assert!(s.digests().is_some());
    let second = retained(&mut s);
    assert_eq!(s.cut(), Time::ngp(2 * FIELD));
    assert_eq!(second.info.index, 1);
    // `[0, T)` holds exactly `ceil(T / 256)` pairs, so the next field resumes
    // at the pair after the last one of the first.
    assert_eq!(second.pcm.first, Some(FIELD.div_ceil(256)));
    assert_eq!(
        first.pcm.frames.len() + second.pcm.frames.len(),
        pairs(2 * FIELD)
    );
    assert_eq!(s.av_info().fps, FPS);
}

#[test]
fn the_pad_maps_the_stick_buttons_and_option_and_inputs_are_checked() {
    let (up, b, a, option) = (1 << 4, 1 << 0, 1 << 8, 1 << 3);
    assert_eq!(pad_bits(up | b | a | option), 0x01 | 0x20 | 0x10 | 0x40);
    assert_eq!(pad_bits(1 << 5 | 1 << 6 | 1 << 7), 0x02 | 0x04 | 0x08);
    // Select and the unused ids reach no button.
    assert_eq!(pad_bits(1 << 2 | 1 << 1 | 1 << 9), 0);
    let mut s = session();
    assert_eq!(
        s.push_event(HostEvent {
            at: None,
            kind: HostEventKind::Pad {
                port: 1,
                buttons: 0
            },
        }),
        Err(EventError::Unsupported)
    );
    assert_eq!(
        s.submit_input(Time::md(0), Input::Reset),
        Err(EventError::Unsupported)
    );
    assert_eq!(
        s.reset(ResetKind::PowerOn),
        Err(EventError::Unsupported),
        "a power-on is a new session"
    );
    retained(&mut s);
    assert_eq!(
        s.submit_input(Time::ngp(5), Input::Reset),
        Err(EventError::Past)
    );
    pad(&mut s, 1 << 8);
    s.reset(ResetKind::Soft).unwrap();
    assert!(s.cold_boot_invalidated);
}

#[test]
fn memory_and_options_describe_the_resolved_console() {
    let mut s = session();
    retained(&mut s);
    assert_eq!(s.memory().descriptors().len(), 2);
    assert_eq!(s.memory().view(0).map(<[u8]>::len), Some(0x3000));
    assert_eq!(s.memory().view(1).map(<[u8]>::len), Some(0x1000));
    assert_eq!(s.memory().view(2), None);
    assert_eq!(s.memory().view(0).unwrap()[0], 0xa5);
    assert_eq!(s.options().value(NGP_MODEL_KEY), Some("ngpc"));
    assert_eq!(s.options().value(NGP_RTC_KEY), Some("fixed"));
    assert_eq!(s.options().value(NGP_RUN_AHEAD_KEY), Some("0"));
    for def in s.options().schema() {
        assert!(
            def.values.iter().any(|value| value.key == def.default),
            "{} offers its own default",
            def.key
        );
    }
    assert_eq!(s.ports().device(0), Some(JOYPAD));
    assert_eq!(s.ports().device(1), None);
    assert_eq!(s.ports().set_device(0, 4), Err(ControlError::Unsupported));
    let report = s.integrity();
    assert!(
        report
            .options
            .iter()
            .any(|(key, value)| key == "ngp.firmware_class" && value == "unrecognized")
    );
    assert!(report.enhancements.is_empty());
}

#[test]
#[allow(clippy::too_many_lines)]
fn positional_file_and_slot_states_restore_exactly_and_refuse_atomically() {
    let mut source = session();
    retained(&mut source);
    retained(&mut source);
    let positional = save(&mut source, StateContext::SameBinary);
    let file = save(&mut source, StateContext::File);
    let named = source.save_named_slot("generated").unwrap();
    let third = retained(&mut source);
    let reference = source.state_hash().unwrap();
    let digests = source.digests();

    for (context, bytes) in [
        (StateContext::SameBinary, &positional),
        (StateContext::File, &file),
        (StateContext::File, &named),
    ] {
        let mut restored = session();
        restored
            .load_state(context, StateSource::Bytes(bytes))
            .unwrap();
        assert_eq!(restored.cut(), Time::ngp(2 * FIELD));
        let again = retained(&mut restored);
        assert_eq!(restored.state_hash().unwrap(), reference);
        assert_eq!(restored.digests(), digests);
        assert_eq!(again.pcm, third.pcm);
        assert_eq!(again.picture, third.picture);
    }

    // The slot lists without a machine.
    let mut directory = top_state::file::Directory::try_new(256).unwrap();
    let info = inspect_slot(&named, &mut directory).unwrap();
    assert_eq!(info.label, "generated");
    assert_eq!(info.thumbnail_rgb.len(), 96 * 72 * 3);

    // Refusals change nothing.
    let mut target = session();
    retained(&mut target);
    let before = target.state_hash().unwrap();
    let cut = target.cut();
    let truncated = |bytes: &[u8]| bytes[..bytes.len() - 1].to_vec();
    let mut bad_positional = positional.clone();
    bad_positional[4] ^= 0x80; // envelope version
    let mut bad_file = file.clone();
    bad_file[4] ^= 0x80; // envelope version
    let rejected = [
        (StateContext::SameBinary, bad_positional),
        (StateContext::SameBinary, truncated(&positional)),
        (StateContext::SameBinary, Vec::new()),
        (StateContext::File, bad_file),
        (StateContext::File, truncated(&file)),
        (StateContext::File, Vec::new()),
    ];
    for (context, bytes) in rejected {
        assert!(
            target
                .load_state(context, StateSource::Bytes(&bytes))
                .is_err(),
            "{context:?} refuses {} bytes",
            bytes.len()
        );
        assert_eq!(target.cut(), cut);
        assert_eq!(target.state_hash().unwrap(), before);
    }
    assert_eq!(
        target.load_state(
            StateContext::SameInstanceManaged,
            StateSource::Bytes(&positional)
        ),
        Err(StateError::Unsupported)
    );

    // Another console, another cartridge and another firmware are other
    // machines: the identity check refuses them, in both forms. The clock of
    // the launch is not part of the identity
    // (`a_file_of_an_earlier_launch_loads_and_keeps_its_own_clock`).
    let others = vec![
        boot_with(
            Model::Ngp,
            bios(false),
            game(),
            ClockChoice::Fixed(WALL),
            None,
        ),
        boot_with(
            Model::Ngpc,
            bios(false),
            cartridge(cart(b"TOPEMU GAME2", &writes(1, 0xb5))),
            ClockChoice::Fixed(WALL),
            None,
        ),
        boot_with(
            Model::Ngpc,
            {
                let mut other = bios(false);
                other[0x300] = 0x5a;
                other
            },
            game(),
            ClockChoice::Fixed(WALL),
            None,
        ),
    ];
    for mut other in others {
        let kept = other.state_hash().unwrap();
        for (context, bytes) in [
            (StateContext::SameBinary, &positional),
            (StateContext::File, &file),
        ] {
            assert!(
                other
                    .load_state(context, StateSource::Bytes(bytes))
                    .is_err()
            );
        }
        assert_eq!(other.state_hash().unwrap(), kept);
    }
    // A File off a field cut does not exist, and neither does its slot.
    let mut partial = session();
    assert!(matches!(
        partial
            .system
            .run_until(&mut Play, Time::ngp(FIELD / 2), &mut partial.recovery),
        top_core::RunOutcome::Reached(_)
    ));
    assert!(!partial.slot_ready());
    let mut sink = Bytes::default();
    assert!(matches!(
        partial.save_state(StateContext::File, &mut sink),
        Err(StateError::Invalid)
    ));
    assert_eq!(partial.save_named_slot("x"), Err(StateError::Invalid));
    assert!(sink.0.is_empty());
}

#[test]
fn run_ahead_shows_the_future_and_leaves_the_machine_and_the_writer_alone() {
    let game = game();
    let (_, loaded) = empty_store(&game);
    let mut plain = boot_with(
        Model::Ngpc,
        bios(false),
        self::game(),
        host(NOW),
        Some(&loaded),
    );
    let mut ahead = boot_with(
        Model::Ngpc,
        bios(false),
        self::game(),
        host(NOW),
        Some(&loaded),
    );
    ahead
        .push_event(HostEvent {
            at: None,
            kind: HostEventKind::Option {
                key: NGP_RUN_AHEAD_KEY.into(),
                value: "2".into(),
            },
        })
        .unwrap();
    assert_eq!(ahead.options().value(NGP_RUN_AHEAD_KEY), Some("2"));
    let a = retained(&mut plain);
    let b = retained(&mut ahead);
    // The retained machine, its audio and its digests are the same.
    assert_eq!(ahead.cut(), plain.cut());
    assert_eq!(a.pcm, b.pcm);
    // The picture of the prediction is the one of the last predicted field.
    assert_eq!(
        (b.info.index, b.info.start, b.info.end),
        (2, Time::ngp(2 * FIELD), Time::ngp(3 * FIELD))
    );
    assert!(b.info.aligned && b.info.complete);
    assert_eq!(a.info.index, 0);
    assert_eq!(plain.cut(), Time::ngp(FIELD));
    assert_eq!(ahead.digests(), plain.digests());
    assert_eq!(ahead.state_hash().unwrap(), plain.state_hash().unwrap());
    // The prediction never reached the writer: its newest image is the one of
    // the retained cut, down to the calendar phase.
    let expected = ahead.system.ngp_capture(NOW);
    let held = ahead.saves_mut().unwrap().newest().cloned().unwrap();
    assert_eq!(held, expected);
    // Under a claim the prediction is off and the option refuses.
    ahead.identity.firmware = NgpFirmwareClass::Stock;
    assert_eq!(
        ahead.enter_integrity_claim(IntegrityClaim::Hardcore),
        Err(DebugError::IntegrityRequiresColdBoot)
    );
}

#[test]
fn only_confirmed_fields_feed_the_writer_and_a_store_round_trips() {
    let game = game();
    let (mut store, loaded) = empty_store(&game);
    let mut s = boot_with(
        Model::Ngpc,
        bios(false),
        self::game(),
        host(NOW),
        Some(&loaded),
    );
    // A replay or speculative field never confirms.
    run(&mut s, ExecutionPhase::Replay);
    assert!(s.saves_mut().unwrap().newest().is_none());
    // The host moved a day while the console ran for two fields: the anchor
    // leaves the difference to the next start.
    s.set_anchor(NOW + 86_400);
    retained(&mut s);
    let newest = s.saves_mut().unwrap().newest().cloned().unwrap();
    assert_eq!(newest.profile.anchor, NOW);
    assert_eq!(newest.profile.work[0], 0xa5);
    assert_eq!(
        s.saves_mut().unwrap().writer().pump(&mut store),
        Ok(Pumped::Committed)
    );
    // Reopen an hour later: the RAM is in place and the elapsed time recorded.
    let key = cartridge_key(Some(&self::game())).unwrap();
    let loaded = store.load(Model::Ngpc as u8, key).unwrap();
    let again = boot_with(
        Model::Ngpc,
        bios(false),
        self::game(),
        host(NOW + 3_600),
        Some(&loaded),
    );
    assert_eq!(again.system.ngp_peek(0x4000), 0xa5);
    assert_eq!(
        again.system.ngp_boot_record()[8..16],
        3_600u64.to_be_bytes()
    );
    // Restore factory profile: a virgin console with the cartridge save kept.
    let reset = NgpSession::boot(NgpBoot {
        model: Model::Ngpc,
        bios: Some(bios(false).into()),
        cartridge: Some(self::game()),
        clock: host(NOW + 3_600),
        loaded: Some(&loaded),
        factory: true,
        instance: NonZeroU64::MIN,
    })
    .unwrap();
    assert_eq!(reset.system.ngp_peek(0x4000), 0);
    assert_eq!(reset.system.ngp_boot_record()[8..16], 0u64.to_be_bytes());
}

#[test]
fn a_factory_reset_publishes_a_new_profile_and_leaves_every_cartridge_alone() {
    let a = game();
    let b = cartridge(cart(b"TOPEMU GAME2", &writes(1, 0xb5)));
    let clock = host(NOW);
    // Game B plays and saves: the shared profile and B's cartridge head.
    let (mut store, loaded_b) = empty_store(&b);
    let mut first = boot_with(Model::Ngpc, bios(false), b, clock, Some(&loaded_b));
    retained(&mut first);
    assert_eq!(
        first.saves_mut().unwrap().writer().pump(&mut store),
        Ok(Pumped::Committed)
    );
    let key_a = cartridge_key(Some(&a)).unwrap();
    let key_b = cartridge_key(Some(&cartridge(cart(b"TOPEMU GAME2", &writes(1, 0xb5))))).unwrap();
    let head_b = store.load(Model::Ngpc as u8, key_b).unwrap().expected;
    let before = store.files().files.clone();
    // Game A boots from B's profile, with the factory option.
    let loaded_a = store.load(Model::Ngpc as u8, key_a).unwrap();
    assert!(loaded_a.profile.is_some());
    let mut reset = NgpSession::boot(NgpBoot {
        model: Model::Ngpc,
        bios: Some(bios(false).into()),
        cartridge: Some(a),
        clock,
        loaded: Some(&loaded_a),
        factory: true,
        instance: NonZeroU64::MIN,
    })
    .unwrap();
    assert_eq!(
        reset.system.ngp_peek(0x4001),
        0,
        "B's profile is not loaded"
    );
    retained(&mut reset);
    assert_eq!(
        reset.saves_mut().unwrap().writer().pump(&mut store),
        Ok(Pumped::Committed)
    );
    // Every earlier member is as it was and B's cartridge head did not move.
    for (name, bytes) in &before {
        if !name.ends_with(".manifest") {
            assert_eq!(store.files().files.get(name), Some(bytes), "{name}");
        }
    }
    let after_b = store.load(Model::Ngpc as u8, key_b).unwrap().expected;
    assert_eq!(after_b.cart, head_b.cart);
    assert!(after_b.profile > head_b.profile, "a new profile generation");
    // A normal reopen of A now finds the virgin profile A's boot wrote.
    let reopened = store.load(Model::Ngpc as u8, key_a).unwrap();
    let body = persist::ProfileBody::open(&reopened.profile.unwrap())
        .unwrap()
        .0;
    assert_eq!((body.work[0], body.work[1]), (0xa5, 0));
}

#[test]
fn external_restores_detach_the_writer_and_a_private_rollback_does_not() {
    let game = game();
    let (_, loaded) = empty_store(&game);
    let mut s = boot_with(
        Model::Ngpc,
        bios(false),
        self::game(),
        host(NOW),
        Some(&loaded),
    );
    retained(&mut s);
    let mut slot = s.new_slot();
    s.save_slot(&mut slot).unwrap();
    let bytes = save(&mut s, StateContext::SameBinary);
    retained(&mut s);
    s.load_slot(&mut slot).unwrap();
    assert_eq!(s.cut(), Time::ngp(FIELD));
    assert!(!s.saves_mut().unwrap().detached());
    assert!(s.take_save_notice().is_none());
    // The field after a rollback confirms again.
    retained(&mut s);
    assert!(!s.saves_mut().unwrap().detached());
    // Bytes of unknown provenance detach even though they match.
    s.load_state(StateContext::SameBinary, StateSource::Bytes(&bytes))
        .unwrap();
    assert!(s.saves_mut().unwrap().detached());
    let field = retained(&mut s);
    assert_eq!(field.effects.len(), 1, "the notice goes out once");
    assert!(matches!(
        field.effects[0].kind,
        EffectKind::Message(Message {
            level: MessageLevel::Warn,
            ..
        })
    ));
    assert!(s.take_save_notice().is_none());
    // A refused load detaches nothing.
    let (_, fresh) = empty_store(&self::game());
    let mut intact = boot_with(
        Model::Ngpc,
        bios(false),
        self::game(),
        ClockChoice::Fixed(WALL),
        Some(&fresh),
    );
    assert!(
        intact
            .load_state(StateContext::SameBinary, StateSource::Bytes(&[0; 16]))
            .is_err()
    );
    assert!(!intact.saves_mut().unwrap().detached());
}

#[test]
fn a_speculative_field_keeps_the_timeline_off_the_writer_until_a_restore() {
    let (_, loaded) = empty_store(&game());
    let mut s = boot_with(Model::Ngpc, bios(false), game(), host(NOW), Some(&loaded));
    let mut slot = s.new_slot();
    s.save_slot(&mut slot).unwrap();
    run(&mut s, ExecutionPhase::Speculative);
    retained(&mut s);
    assert!(s.saves_mut().unwrap().newest().is_none());
    // Rolling back to a state of this timeline makes it ordinary again.
    s.load_slot(&mut slot).unwrap();
    retained(&mut s);
    assert!(s.saves_mut().unwrap().newest().is_some());
}

#[test]
fn rewind_steps_back_exactly_and_keeps_saves_attached() {
    let game = game();
    let (_, loaded) = empty_store(&game);
    let mut s = boot_with(
        Model::Ngpc,
        bios(false),
        self::game(),
        host(NOW),
        Some(&loaded),
    );
    assert!(!s.enable_rewind(1024), "the state must fit the limit");
    assert!(s.enable_rewind(1 << 28));
    retained(&mut s);
    let first_end = s.cut();
    let first_hash = s.state_hash().unwrap();
    // The host keeps the field, and the worker gets those bytes.
    let capture = s.capture_rewind().unwrap().unwrap();
    assert!(s.accept_rewind(capture.compress().unwrap()));
    // A replayed field confirms nothing and takes no checkpoint.
    run(&mut s, ExecutionPhase::Replay);
    let second_hash = s.state_hash().unwrap();
    assert!(s.rewind_available() >= 1);
    assert_eq!(s.rewind(3), Err(StateError::Invalid));
    s.rewind(1).unwrap();
    assert_eq!(s.cut(), first_end);
    assert_eq!(s.state_hash().unwrap(), first_hash);
    assert!(!s.saves_mut().unwrap().detached());
    retained(&mut s);
    assert_eq!(s.state_hash().unwrap(), second_hash);
}

#[test]
fn rewind_keeps_ngp_saves_attached_and_replaces_queued_future() {
    use top_core::ngp::persist::ProfileBody;

    let game = game();
    let (mut store, loaded) = empty_store(&game);
    let key = cartridge_key(Some(&game)).unwrap();
    let read_work_byte = |store: &mut Store<MemFiles>, offset: usize| {
        let loaded = store.load(Model::Ngpc as u8, key).unwrap();
        let (body, _) = ProfileBody::open(loaded.profile.as_deref().unwrap()).unwrap();
        body.work[offset]
    };
    let mut d = boot_with(
        Model::Ngpc,
        bios(false),
        self::game(),
        host(NOW),
        Some(&loaded),
    );
    assert!(d.enable_rewind(1 << 28));
    retained(&mut d);
    d.capture_rewind().unwrap().unwrap();
    let state_file = save(&mut d, StateContext::File);
    let support = d.set_cheats(top_cheats::Patches::from_patches([
        top_cheats::Patch::RamByte {
            address: 0x4010,
            value: 0x77,
        },
    ]));
    assert_eq!(
        support,
        top_cheats::Support {
            rom: false,
            ram: true
        }
    );
    retained(&mut d);
    d.capture_rewind().unwrap().unwrap();
    assert_eq!(d.system.ngp_memory(NgpMemory::Work)[0x10], 0x77);
    assert_eq!(
        d.saves_mut().unwrap().writer().pump(&mut store),
        Ok(Pumped::Committed)
    );
    assert_eq!(read_work_byte(&mut store, 0x10), 0x77);
    assert!(!d.saves_mut().unwrap().detached());

    d.rewind(1).unwrap();
    assert!(!d.saves_mut().unwrap().detached());
    assert!(d.take_save_notice().is_none());
    assert_eq!(d.system.ngp_memory(NgpMemory::Work)[0x10], 0x00);
    // Restored image is queued at once on rewind, before the next field runs.
    assert_eq!(
        d.saves_mut().unwrap().writer().pump(&mut store),
        Ok(Pumped::Committed)
    );
    assert_eq!(read_work_byte(&mut store, 0x10), 0x00);

    // Rewinding with a queued future save drops it; nothing is written.
    d.set_cheats(top_cheats::Patches::from_patches([
        top_cheats::Patch::RamByte {
            address: 0x4010,
            value: 0x66,
        },
    ]));
    retained(&mut d);
    d.rewind(1).unwrap();
    assert_eq!(
        d.saves_mut().unwrap().writer().pump(&mut store),
        Ok(Pumped::Idle)
    );
    assert_eq!(read_work_byte(&mut store, 0x10), 0x00);

    d.set_cheats(top_cheats::Patches::from_patches([
        top_cheats::Patch::RamByte {
            address: 0x4010,
            value: 0x88,
        },
    ]));
    retained(&mut d);
    assert_eq!(
        d.saves_mut().unwrap().writer().pump(&mut store),
        Ok(Pumped::Committed)
    );
    assert_eq!(read_work_byte(&mut store, 0x10), 0x88);

    d.load_state(StateContext::File, StateSource::Bytes(&state_file))
        .unwrap();
    assert!(d.saves_mut().unwrap().detached());
    assert!(d.take_save_notice().is_some());
    assert!(d.take_save_notice().is_none());
    retained(&mut d);
    assert_eq!(
        d.saves_mut().unwrap().writer().pump(&mut store),
        Ok(Pumped::Idle)
    );
    assert_eq!(read_work_byte(&mut store, 0x10), 0x88);
}

#[test]
fn index_cheats_apply_on_every_field_and_a_mismatched_rom_hash_is_refused() {
    let rom = [0x3c; 20];
    let codes = ["4030:5a", "7004:1234"];
    let entry = top_cheats::IndexEntry {
        served_for: rom,
        validated: Some(rom),
        kind: "ram",
        codes: &codes,
    };
    let system = top_cheats::System::NeoGeoPocket;
    // A different ROM refuses the whole entry: nothing reaches the session.
    assert_eq!(
        top_cheats::admit_index_entry(system, &[0x4d; 20], &entry),
        Err(top_cheats::AdmitError::HashMismatch)
    );
    let mut s = session();
    retained(&mut s);
    let patches = top_cheats::admit_index_entry(system, &rom, &entry).unwrap();
    let support = s.set_cheats(top_cheats::Patches::from_patches(patches));
    assert!(support.ram && !support.rom);
    assert!(s.apply_cheats_field());
    assert_eq!(s.system.ngp_memory(NgpMemory::Work)[0x30], 0x5a);
    let shared = s.system.ngp_memory(NgpMemory::Shared);
    assert_eq!((shared[4], shared[5]), (0x34, 0x12));
    // The game overwrites the byte; the next field writes it again.
    s.system
        .ngp_debug_write(&[NgpMemoryWrite {
            space: NgpMemory::Work,
            offset: 0x30,
            bytes: vec![0],
        }])
        .unwrap();
    assert!(s.apply_cheats_field());
    assert_eq!(s.system.ngp_memory(NgpMemory::Work)[0x30], 0x5a);
}

#[test]
fn cheats_write_whole_words_inside_one_view_and_say_what_they_cannot_do() {
    let mut s = session();
    retained(&mut s);
    let patches = top_cheats::Patches::from_patches([
        top_cheats::Patch::RamByte {
            address: 0x4020,
            value: 0x11,
        },
        top_cheats::Patch::RamWord {
            address: 0x4022,
            value: 0x3344,
        },
        // The last byte of work RAM and the first of shared RAM are two views.
        top_cheats::Patch::RamWord {
            address: 0x6fff,
            value: 0xaabb,
        },
        top_cheats::Patch::RamByte {
            address: 0x8000,
            value: 0x99,
        },
        top_cheats::Patch::RomByte {
            address: 0,
            value: 1,
            compare: None,
        },
    ]);
    let support = s.set_cheats(patches);
    assert!(support.ram && !support.rom);
    assert!(s.apply_cheats_field());
    let work = s.system.ngp_memory(NgpMemory::Work);
    assert_eq!((work[0x20], work[0x22], work[0x23]), (0x11, 0x44, 0x33));
    assert_eq!(work[0x2fff], 0, "a word never straddles two views");
    assert_eq!(s.system.ngp_memory(NgpMemory::Shared)[0], 0);
    assert!(!s.apply_cheats_field(), "nothing changes the second time");
    assert!(
        s.integrity()
            .enhancements
            .contains(&EnhancementClass::MachineAltering)
    );
    // An applied field writes them again after the guest overwrote them.
    retained(&mut s);
    assert_eq!(s.system.ngp_memory(NgpMemory::Work)[0x20], 0x11);
}

#[test]
#[allow(clippy::too_many_lines)]
fn integrity_claims_refuse_what_the_adr_refuses_and_close_the_gates() {
    // A synthetic boot and unrecognized firmware are not stock.
    let mut synthetic = NgpSession::from_system(
        System::ngp_testboot(
            Model::Ngpc,
            bios(false).into(),
            cart(b"TOPEMU GAME1", &writes(0, 0xa5)).into(),
            NonZeroU64::MIN,
        )
        .unwrap(),
    );
    assert_eq!(synthetic.model(), Model::Ngpc);
    assert_eq!(
        synthetic.enter_integrity_claim(IntegrityClaim::Hardcore),
        Err(DebugError::IntegrityOption(CLAIM_SYNTHETIC))
    );
    let mut unknown = session();
    for claim in [
        IntegrityClaim::Hardcore,
        IntegrityClaim::Ranked,
        IntegrityClaim::Verify,
    ] {
        assert_eq!(
            unknown.enter_integrity_claim(claim),
            Err(DebugError::IntegrityOption(CLAIM_FIRMWARE))
        );
    }
    assert_eq!(unknown.active_integrity_claim(), None);
    for class in [NgpFirmwareClass::Diagnostic, NgpFirmwareClass::Unrecognized] {
        unknown.identity.firmware = class;
        assert!(
            unknown
                .enter_integrity_claim(IntegrityClaim::Verify)
                .is_err()
        );
    }

    // With stock firmware: cheats, then a user-entered clock seed.
    let mut s = session();
    s.identity.firmware = NgpFirmwareClass::Stock;
    s.set_cheats(top_cheats::Patches::from_patches([
        top_cheats::Patch::RamByte {
            address: 0x4010,
            value: 1,
        },
    ]));
    assert_eq!(
        s.enter_integrity_claim(IntegrityClaim::Verify),
        Err(DebugError::IntegrityOption(CLAIM_CHEATS))
    );
    s.set_cheats(top_cheats::Patches::new());
    for claim in [IntegrityClaim::Hardcore, IntegrityClaim::Ranked] {
        assert_eq!(
            s.enter_integrity_claim(claim),
            Err(DebugError::IntegrityOption(CLAIM_SEED))
        );
    }
    // Verify admits the recorded custom calendar and then takes no live input.
    s.enter_integrity_claim(IntegrityClaim::Verify).unwrap();
    assert_eq!(s.active_integrity_claim(), Some(IntegrityClaim::Verify));
    assert_eq!(
        s.submit_input(Time::ngp(0), Input::Reset),
        Err(EventError::Refused)
    );
    assert_eq!(s.request_close(), Err(EventError::Refused));
    gates_are_closed(&mut s);
    s.leave_integrity_claim();
    assert!(s.submit_input(Time::ngp(0), Input::Pad(1)).is_ok());

    // The prescribed fixed calendar is admitted by every claim, at cut zero.
    let mut hardcore = boot_with(
        Model::Ngpc,
        bios(false),
        game(),
        ClockChoice::Fixed(CivilTime::Y2000),
        None,
    );
    hardcore.identity.firmware = NgpFirmwareClass::Stock;
    hardcore.enable_rewind(1 << 28);
    hardcore.set_run_ahead(NonZeroU8::new(1));
    hardcore
        .enter_integrity_claim(IntegrityClaim::Hardcore)
        .unwrap();
    assert!(hardcore.submit_input(Time::ngp(0), Input::Pad(0)).is_ok());
    gates_are_closed(&mut hardcore);
    assert_eq!(hardcore.rewind_storage(), (0, 0, false));
    // Entering later, or after any input, is refused.
    let mut late = boot_with(
        Model::Ngpc,
        bios(false),
        game(),
        ClockChoice::Fixed(CivilTime::Y2000),
        None,
    );
    late.identity.firmware = NgpFirmwareClass::Stock;
    retained(&mut late);
    assert_eq!(
        late.enter_integrity_claim(IntegrityClaim::Hardcore),
        Err(DebugError::IntegrityRequiresColdBoot)
    );
}

/// Every route that changes the timeline or the machine is refused under a claim.
fn gates_are_closed(s: &mut NgpSession) {
    let mut slot = s.new_slot();
    s.save_slot(&mut slot).unwrap();
    assert_eq!(s.load_slot(&mut slot), Err(StateError::Refused));
    s.set_run_ahead(NonZeroU8::new(2));
    assert_eq!(s.options().value(NGP_RUN_AHEAD_KEY), Some("0"));
    let positional = save(s, StateContext::SameBinary);
    assert_eq!(
        s.load_state(StateContext::SameBinary, StateSource::Bytes(&positional)),
        Err(StateError::Refused)
    );
    assert_eq!(s.rewind(1), Err(StateError::Refused));
    assert!(!s.enable_rewind(1 << 28));
    assert_eq!(
        s.push_event(HostEvent {
            at: None,
            kind: HostEventKind::Option {
                key: NGP_RUN_AHEAD_KEY.into(),
                value: "1".into(),
            },
        }),
        Err(EventError::Refused)
    );
    let support = s.set_cheats(top_cheats::Patches::from_patches([
        top_cheats::Patch::RamByte {
            address: 0x4010,
            value: 1,
        },
    ]));
    assert_eq!(
        support,
        top_cheats::Support {
            rom: false,
            ram: false
        }
    );
    assert!(s.cheats().is_empty());
    assert!(!s.apply_cheats_field());
}

/// A File of one launch loads in the next one, whose host date, console
/// settings and cartridge save all differ (#2279).
#[test]
#[allow(clippy::large_stack_arrays)]
fn a_file_of_an_earlier_launch_loads_and_keeps_its_own_clock() {
    let next = |now, wall, loaded: Option<&Loaded>| {
        boot_with(Model::Ngpc, bios(false), game(), host_at(now, wall), loaded)
    };
    let (mut store, loaded) = empty_store(&game());
    let mut first = next(NOW, WALL, Some(&loaded));
    retained(&mut first);
    let file = save(&mut first, StateContext::File);
    // The first launch publishes its console profile, so the second one starts
    // from a retained profile with a day of off time.
    let saves = first.saves_mut().unwrap();
    assert_eq!(saves.writer().pump(&mut store), Ok(Pumped::Committed));
    let key = cartridge_key(Some(&game())).unwrap();
    let loaded = store.load(Model::Ngpc as u8, key).unwrap();
    assert!(loaded.profile.is_some());

    for mut second in [
        next(NOW + 86_400, LATER, Some(&loaded)),
        next(NOW + 86_400, LATER, None),
        boot_with(
            Model::Ngpc,
            bios(false),
            game(),
            ClockChoice::Fixed(LATER),
            None,
        ),
    ] {
        assert_ne!(
            first.system.ngp_boot_record(),
            second.system.ngp_boot_record()
        );
        second
            .load_state(StateContext::File, StateSource::Bytes(&file))
            .unwrap();
        // The saved calendar, not this launch's.
        let clock = |s: &NgpSession| [0x91, 0x92, 0x93].map(|at| s.system.ngp_peek(at));
        assert_eq!(clock(&second), CAL[..3]);
        if let Some(saves) = second.saves_mut() {
            assert!(saves.detached());
        }
        let mut same = next(NOW, WALL, None);
        same.load_state(StateContext::File, StateSource::Bytes(&file))
            .unwrap();
        for _ in 0..70 {
            retained(&mut same);
            retained(&mut second);
        }
        assert_eq!(same.state_hash().unwrap(), second.state_hash().unwrap());
        // A file written after the load belongs to this machine too.
        let again = save(&mut second, StateContext::File);
        next(NOW, WALL, None)
            .load_state(StateContext::File, StateSource::Bytes(&again))
            .unwrap();
    }

    // Another cartridge is still another machine.
    let mut other = boot_with(
        Model::Ngpc,
        bios(false),
        cartridge(cart(b"TOPEMU GAME2", &writes(0, 0x5a))),
        ClockChoice::Fixed(WALL),
        None,
    );
    assert_eq!(
        other.load_state(StateContext::File, StateSource::Bytes(&file)),
        Err(StateError::Incompatible)
    );
}

/// The synthetic BIOS with a routine at `$FF0200` that programs `$42` at
/// `$210010`, for a cartridge that jumps to it: the CPU never fetches from the
/// chip it commands.
fn flash_bios() -> Vec<u8> {
    let mut code = Vec::new();
    for (address, value) in [
        (0x20_5555_u32, 0xaa),
        (0x20_2aaa, 0x55),
        (0x20_5555, 0xa0),
        (0x21_0010, 0x42),
    ] {
        let [low, middle, high, _] = address.to_le_bytes();
        code.extend([0xf2, low, middle, high, 0, value]);
    }
    code.extend([0x68, 0xfe]);
    let mut bios = bios(false);
    bios[0x200..0x200 + code.len()].copy_from_slice(&code);
    bios
}

#[test]
fn a_console_starts_again_from_what_it_started_with() {
    // The first launch leaves a console profile and a cartridge save.
    let game = || cartridge(cart(b"TOPEMU SAVED", &[0x1b, 0x00, 0x02, 0xff]));
    let (mut store, loaded) = empty_store(&game());
    let boot = |now, wall, loaded: Option<&Loaded>| {
        boot_with(
            Model::Ngpc,
            flash_bios(),
            game(),
            host_at(now, wall),
            loaded,
        )
    };
    let mut first = boot(NOW, WALL, Some(&loaded));
    // A new cartridge is pristine, with or without a store.
    for session in [&first, &boot(NOW, WALL, None)] {
        let cold = session.cold().unwrap();
        assert_eq!((&cold.start.profile, &cold.flash), (&None, &None));
        assert_eq!(session.fitted(), Some((Evidence::Auto, Timing::IMMEDIATE)));
    }
    retained(&mut first);
    let saves = first.saves_mut().unwrap();
    assert_eq!(saves.writer().pump(&mut store), Ok(Pumped::Committed));
    let key = cartridge_key(Some(&game())).unwrap();
    let loaded = store.load(Model::Ngpc as u8, key).unwrap();

    // The second one starts from both, a day later.
    let mut second = boot(NOW + 86_400, LATER, Some(&loaded));
    let cold = second.cold().unwrap().clone();
    assert!(cold.start.profile.is_some());
    assert_eq!(cold.clock.away(CLOCK_ROLE), Some(86_400));
    let patch = cold.flash.clone().expect("the cartridge has a save");
    // The one byte that the game wrote is in it, as the difference to $FF, and
    // no text of the game.
    assert!(patch.contains(&(0x42 ^ 0xff)));
    assert!(!patch.windows(6).any(|bytes| bytes == b"TOPEMU"));

    let again = |cold: &NgpCold, image| {
        NgpSession::replay(
            Model::Ngpc,
            Some(flash_bios().into()),
            image,
            cold.clone(),
            NonZeroU64::MIN,
        )
    };
    let mut replay = again(&cold, Some(game())).unwrap();
    assert_eq!(replay.cold(), Some(&cold));
    assert!(replay.saves_mut().is_none(), "it has no store");
    assert_eq!(replay.clock_reading(), second.clock_reading());
    // Past the press of Power that every launch queues.
    for _ in 0..130 {
        assert_eq!(second.state_hash().unwrap(), replay.state_hash().unwrap());
        retained(&mut second);
        retained(&mut replay);
    }
    // Without the save it is another machine.
    let bare = NgpCold {
        flash: None,
        ..cold.clone()
    };
    let mut bare = again(&bare, Some(game())).unwrap();
    let mut fresh = again(&cold, Some(game())).unwrap();
    assert_ne!(bare.state_hash().unwrap(), fresh.state_hash().unwrap());

    // The save belongs to its cartridge.
    let other = cartridge(cart(b"TOPEMU GAME2", &writes(0, 1)));
    for image in [Some(other), None] {
        assert_eq!(
            again(&cold, image).err(),
            Some(NgpBootError::Boot(BootError::Flash))
        );
    }
    // A machine that was booted elsewhere has no such record.
    let system = System::ngp_boot(
        Model::Ngpc,
        flash_bios().into(),
        Some(game()),
        &Start::FIXED,
        NonZeroU64::MIN,
    )
    .unwrap();
    let wrapped = NgpSession::from_system(system);
    assert!(wrapped.cold().is_none() && wrapped.fitted().is_none());
}

#[test]
fn only_a_movie_feeds_a_session_under_verify() {
    let here = DevicePath::CONSOLE;
    let event = |kind| HostEvent { at: None, kind };
    let kinds = [
        HostEventKind::Pad {
            port: 0,
            buttons: 1 << 8,
        },
        HostEventKind::Clock {
            path: here,
            act: ClockAct::Advance(60),
        },
        HostEventKind::Option {
            key: NGP_POWER_KEY.into(),
            value: "press".into(),
        },
        HostEventKind::Reset(ResetKind::Soft),
    ];
    let mut live = session();
    let mut s = session();
    s.identity.firmware = NgpFirmwareClass::Stock;
    let hold = s.enter_verify().unwrap();
    assert!(s.holds_verify());
    assert_eq!(s.enter_verify().unwrap_err(), DebugError::Refused);
    let before = s.state_hash().unwrap();
    for kind in &kinds {
        assert_eq!(
            s.push_event(event(kind.clone())),
            Err(EventError::Refused),
            "{kind:?}"
        );
    }
    assert_eq!(s.press_power(), Err(EventError::Refused));
    assert_eq!(s.state_hash().unwrap(), before);
    // The same events, live and fed, give the same machine.
    for kind in kinds {
        live.push_event(event(kind.clone())).unwrap();
        s.feed_verified(&hold, event(kind)).unwrap();
        retained(&mut live);
        retained(&mut s);
        assert_eq!(s.state_hash().unwrap(), live.state_hash().unwrap());
    }
    // The console has one pad, and it is built in.
    let plug = |device| HostEventKind::PortDevice { port: 0, device };
    assert_eq!(s.feed_verified(&hold, event(plug(JOYPAD))), Ok(()));
    assert_eq!(
        s.feed_verified(&hold, event(plug(9))),
        Err(EventError::Unsupported)
    );

    s.leave_verify(hold);
    assert!(!s.holds_verify());
    s.press_power().unwrap();
    assert_eq!(
        s.enter_verify().unwrap_err(),
        DebugError::IntegrityRequiresColdBoot
    );
}

#[test]
fn a_bios_shutdown_ends_the_session_and_commits_the_terminal_cut() {
    let down = cartridge(cart(b"TOPEMU DOWN1", &[0x1b, 0x00, 0x02, 0xff, 0x68, 0xfe]));
    let (mut store, loaded) = empty_store(&down);
    let mut s = boot_with(
        Model::Ngpc,
        bios(true),
        cartridge(cart(b"TOPEMU DOWN1", &[0x1b, 0x00, 0x02, 0xff, 0x68, 0xfe])),
        host(NOW),
        Some(&loaded),
    );
    assert_eq!(s.ended(), None);
    let mut fields = 0;
    while s.ended().is_none() {
        retained(&mut s);
        fields += 1;
        assert!(fields < 4, "the shutdown routine ran");
    }
    assert_eq!(s.ended(), Some(NgpEnd::Shutdown));
    let saves = s.saves_mut().unwrap();
    assert_eq!(saves.writer().pump(&mut store), Ok(Pumped::Committed));
    assert!(saves.writer().finished());
}

#[test]
fn a_frontend_close_presses_power_and_fences_publication() {
    let game = game();
    let (_, loaded) = empty_store(&game);
    let mut s = boot_with(
        Model::Ngpc,
        bios(false),
        self::game(),
        host(NOW),
        Some(&loaded),
    );
    retained(&mut s);
    s.request_close().unwrap();
    assert!(s.cold_boot_invalidated);
    let writer = s.saves_mut().unwrap().writer();
    assert_eq!(
        writer.fence().deadline(),
        Some(FIELD + top_core::ngp::persist::FENCE_TICKS)
    );
    // A session with no writer still presses Power.
    let mut bare = session();
    retained(&mut bare);
    bare.request_close().unwrap();
    assert_eq!(bare.ended(), None);
}

#[test]
fn a_store_that_does_not_fit_refuses_the_boot_and_a_member_past_its_head_is_not_trusted() {
    let game = game();
    let (mut store, loaded) = empty_store(&game);
    let mut s = boot_with(
        Model::Ngpc,
        bios(false),
        self::game(),
        host(NOW),
        Some(&loaded),
    );
    retained(&mut s);
    s.saves_mut().unwrap().writer().pump(&mut store).unwrap();
    let key = cartridge_key(Some(&self::game())).unwrap();
    let mut saved = store.load(Model::Ngpc as u8, key).unwrap();
    let boot = |model, loaded: &Loaded| {
        NgpSession::boot(NgpBoot {
            model,
            bios: Some(bios(false).into()),
            cartridge: Some(self::game()),
            clock: ClockChoice::Fixed(WALL),
            loaded: Some(loaded),
            factory: false,
            instance: NonZeroU64::MIN,
        })
        .err()
    };
    // The Pocket Color's profile never boots a Pocket.
    assert_eq!(
        boot(Model::Ngp, &saved),
        Some(NgpBootError::Open(OpenError::Model))
    );
    assert_eq!(boot(Model::Ngpc, &saved), None);
    // A member newer than the head the manifest named is a store that
    // disagrees with itself.
    saved.expected = persist::Expected::default();
    assert_eq!(
        boot(Model::Ngpc, &saved),
        Some(NgpBootError::Open(OpenError::Generation))
    );
}

#[test]
fn the_firmware_classes_come_from_the_catalogue_hashes() {
    assert_eq!(hex20("470781ddb614d4eca11e5a3d8a97be0e04314af6")[0], 0x47);
    assert_eq!(hex20("50db9b1c267baf88a0d969dea4f72d92e46cdfaf")[19], 0xaf);
    let s = session();
    assert_eq!(s.replay_identity().firmware, NgpFirmwareClass::Unrecognized);
    assert_eq!(s.replay_identity().model, Model::Ngpc);
    assert_eq!(s.replay_identity().behaviour_epoch, 10);
    assert_eq!(NgpFirmwareClass::Stock.as_str(), "stock");
    assert_eq!(NgpFirmwareClass::Hle.as_str(), "hle");
}

#[test]
fn hle_bios_boots_without_dump_reports_enhancement_and_refuses_every_claim() {
    let mut s = NgpSession::boot(NgpBoot {
        model: Model::Ngpc,
        bios: None,
        cartridge: Some(game()),
        clock: ClockChoice::Fixed(WALL),
        loaded: None,
        factory: false,
        instance: NonZeroU64::MIN,
    })
    .expect("HLE BIOS boots a cartridge without firmware bytes");
    assert_eq!(s.replay_identity().firmware, NgpFirmwareClass::Hle);
    assert_eq!(s.options().value(NGP_HLE_BIOS_KEY), Some("on"));
    let row = s
        .options()
        .schema()
        .iter()
        .find(|row| row.key == NGP_HLE_BIOS_KEY)
        .expect("ngp.hle_bios is in the option schema");
    assert_eq!(row.default, "off");
    assert!(row.takes_effect_on_load);
    assert_eq!(row.enhancement, Some(EnhancementClass::MachineAltering));
    assert!(!row.allowed_in_integrity_mode());

    // Run report names the enhancement and marks the session MachineAltering.
    let report = s.integrity();
    assert!(
        report
            .enhancements
            .contains(&EnhancementClass::MachineAltering)
    );
    assert_eq!(
        report
            .options
            .iter()
            .find(|(k, _)| k == NGP_HLE_BIOS_KEY)
            .map(|(_, v)| v.as_str()),
        Some("on")
    );
    assert_eq!(
        report
            .options
            .iter()
            .find(|(k, _)| k == "ngp.firmware_class")
            .map(|(_, v)| v.as_str()),
        Some("hle")
    );

    // Every integrity claim is refused.
    for claim in [
        IntegrityClaim::Hardcore,
        IntegrityClaim::Ranked,
        IntegrityClaim::Verify,
    ] {
        assert!(
            matches!(
                s.enter_integrity_claim(claim),
                Err(DebugError::IntegrityOption(_))
            ),
            "{claim:?} must refuse HLE BIOS"
        );
    }

    // One retained field runs the cartridge entry and writes $A5 to $4000.
    retained(&mut s);
    assert_eq!(s.system.ngp_peek(0x4000), 0xa5);

    // HLE BIOS without a cartridge is refused cleanly.
    assert!(matches!(
        NgpSession::boot(NgpBoot {
            model: Model::Ngpc,
            bios: None,
            cartridge: None,
            clock: ClockChoice::Fixed(WALL),
            loaded: None,
            factory: false,
            instance: NonZeroU64::MIN,
        }),
        Err(NgpBootError::Boot(BootError::Cartridge))
    ));
}

/// Whether the Power button is down (`$B1` bit 0, active low).
fn power_down(session: &NgpSession) -> bool {
    session.system.ngp_peek(0xb1) & 1 == 0
}

/// Run `fields` fields and name the ones that ended with Power down, counted
/// from the first field of this call.
fn power_fields(session: &mut NgpSession, fields: u64) -> Vec<u64> {
    (0..fields)
        .filter(|_| {
            retained(session);
            power_down(session)
        })
        .collect()
}

fn press_power(session: &mut NgpSession) {
    session
        .push_event(HostEvent {
            at: None,
            kind: HostEventKind::Option {
                key: NGP_POWER_KEY.into(),
                value: "press".into(),
            },
        })
        .unwrap();
}

#[test]
fn a_launch_holds_power_once_long_enough_for_a_stock_bios() {
    let mut s = session();
    assert!(!s.cold_boot_invalidated, "the press is part of the launch");
    // An event due at a cut is applied by the field that starts there.
    let held: Vec<u64> = (90..120).collect();
    assert_eq!(power_fields(&mut s, 200), held);

    // A state taken during the hold finishes it, and one taken after it does
    // not press again.
    let mut s = session();
    power_fields(&mut s, 100);
    let during = save(&mut s, StateContext::File);
    power_fields(&mut s, 30);
    let after = save(&mut s, StateContext::File);
    let mut fresh = session();
    fresh
        .load_state(StateContext::File, StateSource::Bytes(&during))
        .unwrap();
    assert_eq!(power_fields(&mut fresh, 150), (0..20).collect::<Vec<_>>());
    let mut fresh = session();
    fresh
        .load_state(StateContext::File, StateSource::Bytes(&after))
        .unwrap();
    assert!(power_fields(&mut fresh, 150).is_empty());
}

#[test]
fn a_soft_reset_switches_a_stock_bios_on_again() {
    let mut s = session();
    power_fields(&mut s, 130);
    s.reset(ResetKind::Soft).unwrap();
    assert_eq!(power_fields(&mut s, 200), (90..120).collect::<Vec<_>>());
}

#[test]
fn a_command_that_does_not_fit_in_the_queue_leaves_nothing_behind() {
    type Command = fn(&mut NgpSession) -> Result<(), EventError>;
    let (_, loaded) = empty_store(&game());
    // Pads far ahead, until `limit` or until the queue is full.
    let fill = |s: &mut NgpSession, limit: usize| {
        let far = s.cut().edge + 1_000 * FIELD;
        let pads = (far..).take(limit);
        pads.take_while(|&at| s.submit_input(Time::ngp(at), Input::Pad(1)).is_ok())
            .count()
    };
    let commands: [(&str, usize, Command); 3] = [
        ("reset", 3, |s| s.reset(ResetKind::Soft)),
        ("power", 2, NgpSession::press_power),
        ("close", 2, NgpSession::request_close),
    ];
    for loaded in [None, Some(&loaded)] {
        let boot = || boot_with(Model::Ngpc, bios(false), game(), host(NOW), loaded);
        let room = fill(&mut boot(), usize::MAX);
        for (name, places, command) in commands {
            let mut s = boot();
            fill(&mut s, room - places + 1);
            let before = s.state_hash().unwrap();
            assert_eq!(command(&mut s), Err(EventError::Full), "{name}");
            assert_eq!(s.state_hash().unwrap(), before, "{name}");
            if let Some(saves) = s.saves_mut() {
                assert_eq!(saves.writer().fence().deadline(), None, "{name}");
            }

            let mut s = boot();
            fill(&mut s, room - places);
            assert_eq!(command(&mut s), Ok(()), "{name}");
        }
    }
}

#[test]
fn power_switches_a_waiting_console_on_without_closing_it() {
    let game = game();
    let (_, loaded) = empty_store(&game);
    let mut s = boot_with(
        Model::Ngpc,
        bios(false),
        game,
        ClockChoice::Fixed(WALL),
        Some(&loaded),
    );
    power_fields(&mut s, 130);
    assert!(!s.system.ngp_powered_on());
    press_power(&mut s);
    assert_eq!(s.saves_mut().unwrap().writer().fence().deadline(), None);
    assert_eq!(power_fields(&mut s, 60), (0..30).collect::<Vec<_>>());
    assert_eq!(s.ended(), None);
}

/// A running stock BIOS shuts down at the 31st `VBlank` with Power down.
#[test]
fn a_close_holds_power_past_the_shutdown_count() {
    let mut s = session();
    power_fields(&mut s, 130);
    s.request_close().unwrap();
    assert_eq!(power_fields(&mut s, 60), (0..40).collect::<Vec<_>>());
}

#[test]
fn the_hle_bios_gets_no_launch_press_and_power_closes_it() {
    let mut s = NgpSession::boot(NgpBoot {
        model: Model::Ngpc,
        bios: None,
        cartridge: Some(game()),
        clock: ClockChoice::Fixed(WALL),
        loaded: None,
        factory: false,
        instance: NonZeroU64::MIN,
    })
    .unwrap();
    assert!(power_fields(&mut s, 130).is_empty());
    s.reset(ResetKind::Soft).unwrap();
    assert!(power_fields(&mut s, 130).is_empty());
    assert_eq!(s.ended(), None, "nothing switched the console off");
    assert_eq!(s.system.ngp_peek(0x4000), 0xa5);
    press_power(&mut s);
    retained(&mut s);
    assert_eq!(s.ended(), Some(NgpEnd::Shutdown));
}

fn lcd(session: &mut NgpSession, key: &str, value: &str) {
    session
        .push_event(HostEvent {
            at: None,
            kind: HostEventKind::Option {
                key: key.into(),
                value: value.into(),
            },
        })
        .unwrap();
}

/// One field, without assuming the presented size. The raw panel stays
/// 160×152 inside the session; the host picture may be the grid.
fn presented(session: &mut NgpSession) -> ((u32, u32), Vec<u8>, Option<crate::FrameDigests>) {
    let mut pcm = Audio::default();
    let mut effects = Effects::default();
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut pcm,
        effects: &mut effects,
    };
    assert_eq!(
        session.run_frame(
            RunControl {
                video: true,
                audio: true,
                audio_never_needed: false,
                phase: ExecutionPhase::Retained,
            },
            &mut out
        ),
        RunOutcome::FrameDone
    );
    let (size, pixels) = {
        let VideoOut::Software(frame) = out.video else {
            panic!("a field has a picture");
        };
        ((frame.width, frame.height), frame.pixels.to_vec())
    };
    (size, pixels, session.digests())
}

#[test]
fn lcd_effects_are_presentation_and_a_claim_shows_the_raw_panel() {
    let mut plain = session();
    let mut fancy = session();
    assert_eq!(fancy.options().value(NGP_LCD_GRID_KEY), Some("off"));
    assert_eq!(fancy.options().value(NGP_LCD_GHOSTING_KEY), Some("off"));
    assert!(
        fancy
            .options()
            .schema()
            .iter()
            .filter(|row| row.key == NGP_LCD_GRID_KEY || row.key == NGP_LCD_GHOSTING_KEY)
            .all(|row| {
                row.enhancement == Some(EnhancementClass::FinalPresentation)
                    && !row.takes_effect_on_load
                    && row.default == "off"
            })
    );
    lcd(&mut fancy, NGP_LCD_GRID_KEY, "on");
    lcd(&mut fancy, NGP_LCD_GHOSTING_KEY, "on");
    assert_eq!(
        fancy.push_event(HostEvent {
            at: None,
            kind: HostEventKind::Option {
                key: NGP_LCD_GRID_KEY.into(),
                value: "mesh".into(),
            },
        }),
        Err(EventError::Unsupported)
    );
    fancy.identity.firmware = NgpFirmwareClass::Stock;
    fancy.enter_integrity_claim(IntegrityClaim::Verify).unwrap();
    let raw = presented(&mut plain);
    let strict = presented(&mut fancy);
    assert_eq!(strict.0, (160, 152), "a claim shows the raw panel");
    assert_eq!(strict.2, raw.2, "presentation does not change VID2");
    assert_eq!(strict.1, raw.1);
    assert!(
        !fancy
            .integrity()
            .enhancements
            .contains(&EnhancementClass::FinalPresentation),
        "the effects are off while the claim holds"
    );
    assert_eq!(
        fancy
            .integrity()
            .options
            .iter()
            .find(|(k, _)| k == NGP_LCD_GRID_KEY)
            .map(|(_, v)| v.as_str()),
        Some("on")
    );
    fancy.leave_integrity_claim();
    let raw = presented(&mut plain);
    let (size, pixels, digests) = presented(&mut fancy);
    assert_eq!(digests, raw.2);
    assert_eq!(size, (320, 304));
    assert_eq!(fancy.av_info().width, 320);
    assert_eq!(fancy.av_info().aspect, ASPECT);
    let source = fancy.retained_picture().unwrap();
    assert_eq!((source.width, source.height), (160, 152));
    for y in 0..152 {
        for x in 0..160 {
            let from = y * source.pitch as usize + x * 4;
            let color: [u8; 4] = source.pixels[from..from + 4].try_into().unwrap();
            let seam = color.map(|lane| lane / 4);
            let cell = |cx, cy| -> [u8; 4] {
                let at = (cy * 320 + cx) * 4;
                pixels[at..at + 4].try_into().unwrap()
            };
            assert_eq!(cell(x * 2, y * 2), color);
            assert_eq!(cell(x * 2 + 1, y * 2), seam);
        }
    }
    assert!(
        fancy
            .integrity()
            .enhancements
            .contains(&EnhancementClass::FinalPresentation)
    );
    assert!(fancy.display.history_valid());
    fancy.restored_timeline();
    assert!(!fancy.display.history_valid());
}

#[test]
fn gate_p_conformance_ngp() {
    for claim in [
        IntegrityClaim::Hardcore,
        IntegrityClaim::Ranked,
        IntegrityClaim::Verify,
    ] {
        let mut s = boot_with(
            Model::Ngpc,
            bios(false),
            game(),
            ClockChoice::Fixed(CivilTime::Y2000),
            None,
        );
        s.identity.firmware = NgpFirmwareClass::Stock;
        s.enter_integrity_claim(claim).unwrap();
        assert_eq!(s.active_integrity_claim(), Some(claim));
        assert!(s.integrity_mode());
        let mut saved = Bytes::default();
        assert_eq!(
            s.save_state(StateContext::SameBinary, &mut saved),
            Ok(StateToken::Unmanaged)
        );
        assert_eq!(
            s.load_state(StateContext::SameBinary, StateSource::Bytes(&saved.0)),
            Err(StateError::Refused)
        );
        let mut slot = s.new_slot();
        s.save_slot(&mut slot).unwrap();
        assert_eq!(s.load_slot(&mut slot), Err(StateError::Refused));
        assert_eq!(s.rewind(1), Err(StateError::Refused));
        assert!(!s.configure_rewind(1 << 20, 8));
        assert_eq!(
            s.push_event(HostEvent {
                at: None,
                kind: HostEventKind::Option {
                    key: NGP_RUN_AHEAD_KEY.into(),
                    value: "1".into(),
                },
            }),
            Err(EventError::Refused)
        );
        assert!(
            !s.set_cheats(top_cheats::Patches::from_patches([
                top_cheats::Patch::RamByte {
                    address: 0x4010,
                    value: 1,
                },
            ]))
            .ram
        );
        assert_eq!(s.active_integrity_claim(), Some(claim));

        s.leave_integrity_claim();
        assert_eq!(s.active_integrity_claim(), None);
        assert!(!s.integrity_mode());
        assert_eq!(
            s.enter_integrity_claim(claim),
            Err(DebugError::IntegrityRequiresColdBoot)
        );
        s.load_state(StateContext::SameBinary, StateSource::Bytes(&saved.0))
            .unwrap();
        assert_eq!(s.active_integrity_claim(), None);
    }

    let mut mode = boot_with(
        Model::Ngpc,
        bios(false),
        game(),
        ClockChoice::Fixed(CivilTime::Y2000),
        None,
    );
    mode.identity.firmware = NgpFirmwareClass::Stock;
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
}

#[test]
fn a_clock_event_is_admitted_at_the_cut() {
    let event = |at, path, act| HostEvent {
        at,
        kind: HostEventKind::Clock { path, act },
    };
    let here = DevicePath::CONSOLE;
    let mut a = session();
    retained(&mut a);
    retained(&mut a);
    a.push_event(event(None, here, ClockAct::Set(LATER)))
        .unwrap();
    a.push_event(event(None, here, ClockAct::Advance(60)))
        .unwrap();
    assert_eq!(
        a.system.ngp_rtc_view().calendar,
        [0x25, 0x01, 0x02, 0x03, 0x05, 0x05, 0x14]
    );
    for (at, path, error) in [
        (FIELD, here, EventError::Past),
        (3 * FIELD, here, EventError::Refused),
        (2 * FIELD, DevicePath::port(0), EventError::Unsupported),
    ] {
        assert_eq!(
            a.push_event(event(Some(Time::ngp(at)), path, ClockAct::Advance(1))),
            Err(error)
        );
    }

    let mut changed = session();
    changed
        .push_event(event(None, here, ClockAct::Advance(1)))
        .unwrap();
    assert!(changed.cold_boot_invalidated);
    for claim in [
        IntegrityClaim::Hardcore,
        IntegrityClaim::Ranked,
        IntegrityClaim::Verify,
    ] {
        let mut claimed = session();
        claimed.claim = Some(claim);
        assert_eq!(
            claimed.push_event(event(None, here, ClockAct::Advance(1))),
            Err(EventError::Refused)
        );
    }
}
