// SPDX-License-Identifier: MPL-2.0
//! The session with small programs of our own.

use alloc::string::String;

use top_core::vb::button;
use top_host_api::{ControlError, DeviceInput, DevicePath};

use super::*;
use crate::{WriteAck, save_set::DetachReason};

pub(super) const RETAIN: RunControl = RunControl {
    video: true,
    audio: true,
    audio_never_needed: false,
    phase: ExecutionPhase::Retained,
};

/// Display on, with frame buffer pair 0 shown first (U-4129). A column of the left frame buffer gets pixel value 3 in its
/// first eight dots and the same column of the right one value 1. Then the
/// program starts a pad read and copies the last one to the battery RAM, over
/// and over.
fn rom() -> Box<[u8]> {
    let mut program = vec![
        0xbc80, 0x0006, // MOVHI 0x0006, r0, r4: video registers
        0xbd40, 0x0200, // MOVHI 0x0200, r0, r10: board registers
        0xbd60, 0x0600, // MOVHI 0x0600, r0, r11: battery RAM
        0xbd80, 0x0001, // MOVHI 0x0001, r0, r12: right frame buffer
    ];
    // MOVEA value, r0, r5; ST.H r5, disp[base].
    let mut poke = |base: u16, disp: u16, value: u16| {
        program.extend([0xa0a0, value, 0xd4a0 | base, disp]);
    };
    for (disp, value) in [
        (0xf824, 0x20),
        (0xf826, 0x30),
        (0xf828, 0x18),
        (0xf822, 0x0202),
    ] {
        poke(4, disp, value);
    }
    poke(0, 0, 0xffff);
    poke(12, 0, 0x5555);
    program.extend([
        // Loop, 24 bytes.
        0xa0a0, 0x0084, // MOVEA 0x84, r0, r5
        0xd0aa, 0x0028, // ST.B r5, 0x28[r10]: start a read
        0xc0ca, 0x0010, // LD.B 0x10[r10], r6
        0xd0cb, 0x0000, // ST.B r6, 0[r11]
        0xc0ca, 0x0014, // LD.B 0x14[r10], r6
        0xd0cb, 0x0001, // ST.B r6, 1[r11]
        0x8be8, // BR loop
    ]);
    place(&program)
}

/// A pak image that starts this program at its first byte.
pub(super) fn place(program: &[u16]) -> Box<[u8]> {
    let reset: &[u16] = &[0xbfe0, 0x0700, 0x181f]; // MOVHI 0x0700, r0, r31; JMP [r31]
    let mut rom = vec![0; 0x400].into_boxed_slice();
    for (at, code) in [(0, program), (0x3f0, reset)] {
        for (pair, word) in rom[at..].chunks_exact_mut(2).zip(code) {
            pair.copy_from_slice(&word.to_le_bytes());
        }
    }
    rom
}

fn session() -> VbSession {
    VbSession::boot(rom(), None, NonZeroU64::MIN).unwrap()
}

pub(super) struct Frames(pub u64, pub usize);

impl top_host_api::AudioSink for Frames {
    fn push(&mut self, batch: PcmBatch<'_>) {
        self.0 = batch.first;
        self.1 += batch.frames.len();
    }
}

pub(super) struct NoEffects;

impl top_host_api::EffectSink for NoEffects {
    fn stage(&mut self, _: top_host_api::Effect) {}
}

fn words(frame: &FrameRef<'_>) -> Vec<u32> {
    assert_eq!(frame.pitch, frame.width * 4);
    assert_eq!(frame.pixels.len(), (frame.pitch * frame.height) as usize);
    let words = frame.pixels.chunks_exact(4);
    words
        .map(|word| u32::from_ne_bytes(word.try_into().unwrap()))
        .collect()
}

fn run(session: &mut VbSession) -> (Vec<u32>, Frames) {
    let mut frames = Frames(0, 0);
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut frames,
        effects: &mut NoEffects,
    };
    let outcome = session.run_frame(RETAIN, &mut out);
    assert!(matches!(outcome, RunOutcome::FrameDone));
    let VideoOut::Software(frame) = out.video else {
        panic!("no picture");
    };
    (words(&frame), frames)
}

fn event(session: &mut VbSession, kind: HostEventKind) -> Result<(), EventError> {
    session.push_event(HostEvent { at: None, kind })
}

fn set(session: &mut VbSession, key: &str, value: &str) -> Result<(), EventError> {
    let (key, value) = (String::from(key), String::from(value));
    event(session, HostEventKind::Option { key, value })
}

fn pad(actions: u32) -> HostEventKind {
    HostEventKind::Device {
        path: DevicePath::port(0),
        input: DeviceInput {
            actions,
            ..DeviceInput::default()
        },
    }
}

/// The pad word as the program saw it.
fn seen(session: &VbSession) -> u16 {
    let ram = session.battery_ram().unwrap();
    u16::from_le_bytes([ram[0], ram[1]])
}

/// The first dots of the picture and of its right half.
fn dots(pixels: &[u32]) -> [u32; 2] {
    [pixels[0], pixels.get(384).copied().unwrap_or(0)]
}

#[test]
fn a_frame_has_a_picture_and_its_sound() {
    let mut session = session();
    for index in 0..3 {
        let (pixels, sound) = run(&mut session);
        assert_eq!(pixels.len(), 384 * 224);
        assert_eq!((sound.0, sound.1), (960 * index, 960));
        assert!(session.digests().is_some());
    }
    assert_eq!(session.cut().edge, 3 * 400_000 * 1_323);
    let info = session.av_info();
    assert_eq!([info.width, info.height, info.max_width], [384, 224, 768]);
    assert_eq!(
        info.fps.numerator * 400_000 * 1_323,
        VbSession::ticks_per_second().get()
    );
}

#[test]
fn probe_lends_both_eyes_in_canonical_order_even_when_swapped() {
    use top_host_api::{SourceId, ViewId, ViewSet};

    let mut session = session();
    let probe = session.probe().unwrap();
    assert_eq!(probe.view_set(), ViewSet::StereoPair);
    assert!(probe.field_for_view(ViewId::LEFT).is_none());
    assert!(probe.field_for_view(ViewId::RIGHT).is_none());

    for _ in 0..4 {
        run(&mut session);
    }
    set(&mut session, VB_SWAP_EYES_KEY, "on").unwrap();
    let cut = session.cut();
    let probe = session.probe().unwrap();
    let left = probe.field_for_view(ViewId::LEFT).unwrap();
    let right = probe.field_for_view(ViewId::RIGHT).unwrap();
    assert!(probe.field_for_view(ViewId(2)).is_none());
    assert_eq!(probe.field_info(), Some(left.info));
    assert_eq!(left.info, right.info);
    assert!(left.info.complete && left.info.end == cut);
    assert_eq!(probe.field().unwrap().codes, left.codes);

    let vip = av::SourceId::VbVip;
    for eye in [&left, &right] {
        assert_eq!(eye.lines.len(), 224);
        assert_eq!(eye.spans.len(), 224);
        assert_eq!(eye.codes.len(), 384 * 224);
        assert_eq!(eye.lines[223].source, SourceId(vip as u32));
        assert_eq!(eye.lines[223].raster, 223);
        assert_eq!(eye.lines[223].spans, 223..224);
        assert_eq!(eye.spans[223].first, 223 * 384);
    }
    assert!(left.lines[0].origin.edge < right.lines[0].origin.edge);
    let bright = left.codes[0].light_amount(vip).unwrap();
    let dim = right.codes[0].light_amount(vip).unwrap();
    assert!(bright > dim && dim > 0);

    session.reset(ResetKind::PowerOn).unwrap();
    assert!(session.field().is_none());
    assert!(session.field_for_view(ViewId::RIGHT).is_none());
}

#[test]
fn options_change_the_shown_picture_and_not_the_machine() {
    let mut session = session();
    let twin = {
        let mut twin = self::session();
        for _ in 0..4 {
            run(&mut twin);
        }
        (twin.state_hash().unwrap(), twin.digests())
    };
    for _ in 0..4 {
        run(&mut session);
    }
    let picture = |session: &VbSession| words(&session.retained_picture().unwrap());
    let left = picture(&session);
    let lit = left[0];
    assert!(lit != 0 && lit.trailing_zeros() >= 16, "{lit:#x}");
    // Eight rows are lit in one column.
    assert_eq!(left.iter().filter(|&&dot| dot != 0).count(), 8);

    set(&mut session, VB_3D_KEY, "right").unwrap();
    let dim = picture(&session)[0];
    assert!(dim != 0 && dim < lit, "{dim:#x} {lit:#x}");
    set(&mut session, VB_SWAP_EYES_KEY, "on").unwrap();
    assert_eq!(picture(&session), left);
    set(&mut session, VB_3D_KEY, "side-by-side").unwrap();
    assert_eq!(dots(&picture(&session)), [dim, lit]);
    let info = session.av_info();
    assert_eq!([info.width, info.height], [768, 224]);
    assert_eq!(
        (info.aspect.numerator, info.aspect.denominator.get()),
        (768, 224)
    );
    set(&mut session, VB_SWAP_EYES_KEY, "off").unwrap();
    set(&mut session, VB_3D_KEY, "anaglyph-red-blue").unwrap();
    assert_eq!(picture(&session)[0], lit | dim >> 16);
    set(&mut session, VB_3D_KEY, "left").unwrap();
    set(&mut session, VB_TINT_KEY, "white").unwrap();
    assert_eq!(picture(&session)[0], lit | lit >> 8 | lit >> 16);

    assert_eq!((session.state_hash().unwrap(), session.digests()), twin);
    // The next frame uses the options too.
    let (pixels, _) = run(&mut session);
    assert_eq!(pixels[0], lit | lit >> 8 | lit >> 16);
}

#[test]
fn every_option_is_live_and_a_wrong_value_changes_nothing() {
    let mut session = session();
    let schema = session.schema().to_vec();
    assert_eq!(
        schema
            .iter()
            .map(|row| row.key.as_str())
            .collect::<Vec<_>>(),
        OPTION_KEYS
    );
    for row in schema {
        assert!(!row.takes_effect_on_load);
        assert!(session.redraws_held_picture(&row.key));
        assert_eq!(session.value(&row.key), Some(row.default.as_str()));
        for value in &row.values {
            set(&mut session, &row.key, &value.key).unwrap();
            assert_eq!(session.value(&row.key), Some(value.key.as_str()));
        }
        let held = String::from(session.value(&row.key).unwrap());
        let refused = set(&mut session, &row.key, "none");
        assert_eq!(refused, Err(EventError::Unsupported));
        assert_eq!(session.value(&row.key), Some(held.as_str()));
    }
    assert!(!session.redraws_held_picture("nes.3d"));
    let foreign = set(&mut session, "nes.3d", "left");
    assert_eq!(foreign, Err(EventError::Unsupported));
    assert!(session.retained_picture().is_none());
}

#[test]
fn both_direction_pads_reach_the_program() {
    let mut session = session();
    run(&mut session);
    for (bit, word) in [
        (4, button::LEFT_PAD_UP),
        (7, button::LEFT_PAD_RIGHT),
        (16, button::RIGHT_PAD_UP),
        (17, button::RIGHT_PAD_DOWN),
        (18, button::RIGHT_PAD_LEFT),
        (19, button::RIGHT_PAD_RIGHT),
        (8, button::A),
        (3, button::START),
    ] {
        event(&mut session, pad(1 << bit)).unwrap();
        run(&mut session);
        assert_eq!(seen(&session), word | button::SIGNATURE, "bit {bit}");
        let state = session.device_state(DevicePath::port(0)).unwrap();
        assert_eq!(state.actions, 1 << bit);
    }
}

#[test]
fn an_event_is_checked_before_it_changes_anything() {
    let mut session = session();
    run(&mut session);
    event(&mut session, pad(1)).unwrap();
    let cut = session.cut();
    let at = |edge| Time { edge, ..cut };
    let second = HostEventKind::Device {
        path: DevicePath::port(1),
        input: DeviceInput::default(),
    };
    let old = HostEventKind::Pad {
        port: 0,
        buttons: 2,
    };
    for (at, kind, error) in [
        (cut, second, EventError::Unsupported),
        (cut, old, EventError::Unsupported),
        (cut, pad(1 << 20), EventError::Refused),
        (at(cut.edge + 1), pad(0), EventError::Refused),
        (at(cut.edge - 1), pad(0), EventError::Past),
    ] {
        let at = Some(at);
        assert_eq!(session.push_event(HostEvent { at, kind }), Err(error));
    }
    assert_eq!(session.system().machine().buttons(), button::B);
    assert_eq!(session.set_device(0, VB_PAD), Ok(()));
    assert_eq!(session.set_device(1, VB_PAD), Err(ControlError::Invalid));
}

#[test]
fn a_state_continues_the_run_it_was_saved_in() {
    let mut session = session();
    event(&mut session, pad(1 << 16)).unwrap();
    for _ in 0..2 {
        run(&mut session);
    }
    let bytes = session.save_bytes(StateContext::File).unwrap();
    let after = run(&mut session);
    let hash = session.state_hash().unwrap();
    let digests = session.digests();
    event(&mut session, pad(0)).unwrap();
    session.load_bytes(StateContext::File, &bytes).unwrap();
    assert!(session.retained_picture().is_none() && session.digests().is_none());
    let state = session.device_state(DevicePath::port(0)).unwrap();
    assert_eq!(state.actions, 1 << 16);
    let again = run(&mut session);
    assert_eq!(session.state_hash().unwrap(), hash);
    assert_eq!(session.digests(), digests);
    assert!(again.0 == after.0 && again.1.0 == after.1.0);

    // A damaged file leaves the machine alone.
    let mut damaged = bytes.clone();
    *damaged.last_mut().unwrap() ^= 1;
    assert!(session.load_bytes(StateContext::File, &damaged).is_err());
    assert!(session.load_bytes(StateContext::File, &bytes[1..]).is_err());
    assert_eq!(session.state_hash().unwrap(), hash);
}

#[test]
fn the_battery_keeps_the_ram_for_the_file_and_the_next_start() {
    let mut session = session();
    assert_eq!(session.saves().offer(PAK_SAVE), None);
    event(&mut session, pad(1)).unwrap();
    for _ in 0..2 {
        run(&mut session);
    }
    let offer = session.saves().offer(PAK_SAVE).unwrap();
    let mut file = offer.image.to_vec();
    assert_eq!(session.battery_ram().unwrap(), file);
    assert_eq!(file[0], (button::B | button::SIGNATURE).to_le_bytes()[0]);
    let write = offer.write;
    session
        .saves()
        .acknowledge(PAK_SAVE, write, WriteAck::Complete);
    assert_eq!(session.saves().offer(PAK_SAVE), None);

    file[0x1fff] = 0x5a;
    let next = VbSession::boot(rom(), Some(&file), NonZeroU64::MIN);
    let mut next = next.unwrap();
    assert_eq!(next.battery_ram().unwrap(), file);
    assert_eq!(next.saves().offer(PAK_SAVE), None);
    // The power switch leaves the pak in.
    run(&mut next);
    next.reset(ResetKind::PowerOn).unwrap();
    assert_eq!(
        (next.cut().edge, next.battery_ram().unwrap()[0x1fff]),
        (0, 0x5a)
    );
    assert!(next.retained_picture().is_none());
    assert_eq!(next.saves().detached(PAK_SAVE), None);

    for bytes in [0, 0x1000, 0x2001] {
        let file = vec![0; bytes];
        let refused = VbSession::boot(rom(), Some(&file), NonZeroU64::MIN);
        assert!(matches!(refused, Err(LaunchError::Pak(_))));
    }
}

#[test]
fn a_state_with_other_ram_leaves_the_file_alone() {
    let mut session = session();
    let cold = session.save_bytes(StateContext::File).unwrap();
    session.load_bytes(StateContext::File, &cold).unwrap();
    assert_eq!(session.saves().detached(PAK_SAVE), None);
    event(&mut session, pad(1)).unwrap();
    for _ in 0..2 {
        run(&mut session);
    }
    // A return inside the session's own time changes nothing for the file.
    let own = StateContext::SameInstance;
    let now = session.save_bytes(own).unwrap();
    session.load_bytes(own, &cold).unwrap();
    session.load_bytes(own, &now).unwrap();
    assert_eq!(session.saves().detached(PAK_SAVE), None);
    session.load_bytes(StateContext::File, &cold).unwrap();
    let saves = session.saves();
    assert_eq!(saves.detached(PAK_SAVE), Some(DetachReason::Loaded));
    // What the game had saved before still goes to the file, and no more.
    let offer = saves.offer(PAK_SAVE).unwrap();
    assert_ne!(offer.image[..2], [0; 2]);
    saves.acknowledge(PAK_SAVE, offer.write, WriteAck::Complete);
    assert!(saves.take_notice().is_some() && saves.take_notice().is_none());
    run(&mut session);
    assert_eq!(session.saves().offer(PAK_SAVE), None);
}

/// A console that draws two worlds of one solid character: the whole picture,
/// and 8 by 8 dots in its corner.
pub(super) fn drawing() -> VbSession {
    let mut program = vec![0xbc80, 0x0006]; // MOVHI 0x0006, r0, r4: video registers
    for (disp, value) in [
        (0xf824, 0x20), // BRTA
        (0xf826, 0x30), // BRTB
        (0xf828, 0x18), // BRTC
        (0xf860, 0xe4), // GPLT0
        (0xf842, 2),    // the drawing pass
        (0xf822, 0x0202),
    ] {
        program.extend([0xa0a0, value, 0xd4a4, disp]);
    }
    program.push(0x6800); // HALT
    let mut session = VbSession::boot(place(&program), None, NonZeroU64::MIN).unwrap();
    // Character 0, which every map cell of an empty memory names.
    let mut put = |at, bytes: &[u8]| session.system.vb_edit_memory(at, bytes).unwrap();
    put(0x6000, &[0x55; 16]);
    for (world, words) in [
        (31, [0xc000, 383, 223]),
        (30, [0xc000, 7, 7]),
        (29, [0x0040, 0, 0]),
    ] {
        let at = 0x3_d800 + world * 32;
        for (offset, word) in [0, 14, 16].into_iter().zip(words) {
            put(at + offset, &u16::to_le_bytes(word));
        }
    }
    session
}

#[test]
fn automatic_colours_change_the_picture_and_not_the_machine() {
    let mut plain = drawing();
    let mut coloured = drawing();
    set(&mut coloured, VB_AUTO_COLOUR_KEY, "on").unwrap();
    for _ in 0..5 {
        run(&mut plain);
        run(&mut coloured);
        assert_eq!(plain.state_hash().unwrap(), coloured.state_hash().unwrap());
        assert_eq!(plain.digests(), coloured.digests());
    }
    let dots = |session: &VbSession| words(&session.retained_picture().unwrap());
    let red = dots(&plain);
    let auto = dots(&coloured);
    assert!(red.iter().all(|dot| dot.trailing_zeros() >= 16));
    // The figure and the background have the same level and other colours.
    assert_eq!(red[0], red[100]);
    assert_ne!(auto[0], auto[100]);

    // A colour for each level applies to the held picture. Automatic colours
    // need a frame that was drawn with them.
    set(&mut plain, VB_AUTO_COLOUR_KEY, "on").unwrap();
    assert_eq!(dots(&plain), red);
    set(&mut plain, VB_AUTO_COLOUR_KEY, "off").unwrap();
    set(&mut plain, VB_TINT_KEY, "blue-pink-yellow").unwrap();
    assert_ne!(dots(&plain)[0] & 0xffff, 0);
    let classes = |session: &VbSession| session.integrity().enhancements;
    assert!(classes(&plain).is_empty());
    assert_eq!(classes(&coloured), [EnhancementClass::InformedPresentation]);
}

#[test]
fn a_pack_colours_the_picture_and_not_the_machine() {
    use super::colour_pack::{character_hash, tests::Written};

    const PAINTED: u32 = 0x20_c040;
    let mut plain = drawing();
    let mut painted = drawing();
    let rom = painted.system.machine().parts().pak.rom().to_vec();
    let mut written = Written {
        // World 31 only: world 30 covers the corner.
        worlds: vec![(
            character_hash(&[0x55; 16]),
            31,
            (0..64).map(|pixel| (pixel, PAINTED)).collect(),
        )],
        rom: Some((crc32(&rom), rom.len().try_into().unwrap())),
        ..Written::default()
    };
    painted.use_colour_pack(Some(&written.bytes())).unwrap();
    for _ in 0..5 {
        run(&mut plain);
        run(&mut painted);
        assert_eq!(plain.state_hash().unwrap(), painted.state_hash().unwrap());
        assert_eq!(plain.digests(), painted.digests());
    }
    let dots = |session: &VbSession| words(&session.retained_picture().unwrap());
    let [red, colours] = [dots(&plain), dots(&painted)];
    // The game shows less light than the pack is meant for, so it is darker.
    let [_, r, g, b] = colours[100].to_be_bytes();
    assert!(g > r && g > b && g < 0xc0);
    assert_ne!(colours[0], colours[100]);
    let classes = |session: &VbSession| session.integrity().enhancements;
    assert_eq!(classes(&painted), [EnhancementClass::InformedPresentation]);
    assert!(classes(&plain).is_empty());

    // What the pack leaves has the chosen palette.
    for session in [&mut plain, &mut painted] {
        set(session, VB_TINT_KEY, "blue-pink-yellow").unwrap();
    }
    let [palette, both] = [dots(&plain), dots(&painted)];
    assert_ne!(both[100], palette[100]);
    let [_, r, _, b] = both[0].to_be_bytes();
    assert!(b > r, "blue, and automatic colours would be red");
    for session in [&mut plain, &mut painted] {
        set(session, VB_TINT_KEY, "red").unwrap();
    }

    // Another file is refused and the pack stays.
    written.rom = Some((1, 2));
    for (file, fault) in [
        (written.bytes(), PackFault::OtherGame),
        (Vec::new(), PackFault::Unknown),
    ] {
        assert_eq!(painted.use_colour_pack(Some(&file)), Err(fault));
        assert_eq!(dots(&painted), colours);
    }
    set(&mut painted, VB_PACKS_KEY, "off").unwrap();
    assert_eq!(dots(&painted), red);
    assert!(classes(&painted).is_empty());
    set(&mut painted, VB_PACKS_KEY, "on").unwrap();
    assert_eq!(dots(&painted), colours);
    painted.use_colour_pack(None).unwrap();
    assert_eq!(dots(&painted), red);
}
