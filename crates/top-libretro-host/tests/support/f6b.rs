// SPDX-License-Identifier: MPL-2.0
//! F6b, frontend plan §3.4 on L1: items 3 to 8, 10b, 12 and 13, and item
//! 11 for state. The L2 run over the assembled workloads reuses the
//! workload-generic items.

use std::{
    ffi::{CStr, c_char},
    ptr,
};

use top_core::{
    Board, MdOptions, PAGE, Play, RunOutcome as CoreOutcome, System,
    av::{FieldWriter, PixelCode, SourceLine, SourceSpan},
};
use top_host_api::{StateContext, StateError, StateSink, StateSource, Time};
use top_libretro_host::MemoryRegion;
use xxhash_rust::xxh64::xxh64;

use super::*;

const CONTEXTS: [StateContext; 4] = [
    StateContext::File,
    StateContext::SameInstance,
    StateContext::SameBinary,
    StateContext::Netplay,
];
const WORK_RAM: usize = 0xff_0000;
const SAVE_BYTES: usize = 0x2000;

/// An original cartridge program for the memory and state items, assembled
/// with binutils' `m68k-elf-as -m68000` and pasted as words. It uses no
/// stack, so a host may write any work-RAM byte. Each pass of its loop:
///
/// - copies `$FF2000..$FF23FF` to `$FF3000..`, each byte XOR its index;
/// - enables the odd-lane save RAM (`$A130F1` = 1), copies save bytes 0..63
///   to `$FF4000..`, each XOR its index, and writes their complement to
///   save bytes 64..127;
/// - counts its passes in the word at `$FF5000`;
/// - turns port 1's B button into the backdrop colour and a PSG level.
#[allow(clippy::too_many_lines)] // One instruction word per line.
pub fn memory_program() -> Vec<u8> {
    let code: [u16; 93] = [
        0x33fc, 0x8144, 0x00c0, 0x0004, // move.w #$8144,$C00004: display on
        0x33fc, 0x8c81, 0x00c0, 0x0004, // move.w #$8C81,$C00004: H40
        0x13fc, 0x0040, 0x00a1, 0x0009, // move.b #$40,$A10009: TH is an output
        0x13fc, 0x0040, 0x00a1, 0x0003, // move.b #$40,$A10003: TH high
        0x13fc, 0x0080, 0x00c0, 0x0011, // move.b #$80,$C00011: PSG tone 0
        0x13fc, 0x0013, 0x00c0, 0x0011, // move.b #$13,$C00011
        0x13fc, 0x0001, 0x00a1, 0x30f1, // move.b #1,$A130F1: save RAM on
        // loop:
        0x41f9, 0x00ff, 0x2000, // lea $FF2000,a0
        0x43f9, 0x00ff, 0x3000, // lea $FF3000,a1
        0x323c, 0x03ff, // move.w #1023,d1
        0x7400, // moveq #0,d2
        // copy:
        0x1018, // move.b (a0)+,d0
        0xb500, // eor.b d2,d0
        0x12c0, // move.b d0,(a1)+
        0x5202, // addq.b #1,d2
        0x51c9, 0xfff6, // dbra d1,copy
        0x41f9, 0x0020, 0x0001, // lea $200001,a0
        0x45f9, 0x0020, 0x0081, // lea $200081,a2
        0x43f9, 0x00ff, 0x4000, // lea $FF4000,a1
        0x323c, 0x003f, // move.w #63,d1
        0x7400, // moveq #0,d2
        // sram:
        0x1010, // move.b (a0),d0
        0x5488, // addq.l #2,a0
        0xb500, // eor.b d2,d0
        0x12c0, // move.b d0,(a1)+
        0x4600, // not.b d0
        0x1480, // move.b d0,(a2)
        0x548a, // addq.l #2,a2
        0x5202, // addq.b #1,d2
        0x51c9, 0xffee, // dbra d1,sram
        0x5279, 0x00ff, 0x5000, // addq.w #1,$FF5000
        0x1039, 0x00a1, 0x0003, // move.b $A10003,d0
        0x0240, 0x0010, // andi.w #$10,d0
        0x23fc, 0xc000, 0x0000, 0x00c0, 0x0004, // CRAM write, index 0
        0x3600, // move.w d0,d3
        0xd643, // add.w d3,d3
        0x0043, 0x0a82, // ori.w #$0A82,d3
        0x33c3, 0x00c0, 0x0000, // move.w d3,$C00000
        0xe848, // lsr.w #4,d0
        0x0040, 0x0092, // ori.w #$92,d0
        0x13c0, 0x00c0, 0x0011, // move.b d0,$C00011
        0x6000, 0xff80, // bra loop
    ];
    let mut image = vec![0; 0x800];
    image[..8].copy_from_slice(&[0x00, 0xff, 0x10, 0x00, 0, 0, 2, 0]);
    image[0x100..0x104].copy_from_slice(b"SEGA");
    // "RA", odd lane, retained: 8 KiB of save RAM at $200001..$203FFF.
    image[0x1b0..0x1bc].copy_from_slice(&[
        b'R', b'A', 0xf8, 0x20, 0x00, 0x20, 0x00, 0x01, 0x00, 0x20, 0x3f, 0xff,
    ]);
    for (out, word) in image[0x200..].chunks_exact_mut(2).zip(code) {
        out.copy_from_slice(&word.to_be_bytes());
    }
    image
}

/// Bytes where no byte equals its neighbour, so a swapped or shifted
/// mapping cannot read back the same value.
fn asymmetric(len: usize, step: usize, salt: u8) -> Vec<u8> {
    let mut bytes: Vec<u8> = Vec::with_capacity(len);
    for i in 0..len {
        #[allow(clippy::cast_possible_truncation)] // Wrapping is the pattern.
        let mut value = (i * step + i / 256 * 13) as u8 ^ salt;
        if bytes.last() == Some(&value) {
            value = value.wrapping_add(1);
        }
        bytes.push(value);
    }
    assert!(bytes.windows(2).all(|pair| pair[0] != pair[1]));
    bytes
}

struct Bytes(Vec<u8>);

impl StateSink for Bytes {
    fn write(&mut self, bytes: &[u8]) -> Result<(), StateError> {
        self.0.extend_from_slice(bytes);
        Ok(())
    }
}

pub(super) fn native_state(session: &mut dyn CoreSession, context: StateContext) -> Vec<u8> {
    let mut bytes = Bytes(Vec::new());
    session.save_state(context, &mut bytes).unwrap();
    bytes.0
}

/// `retro_serialize` into a host buffer that starts as a non-zero pattern.
pub(super) fn serialize(core: &mut LibretroSession, context: StateContext) -> Vec<u8> {
    let size = core.state_size(context).unwrap();
    let mut buffer = vec![0xa5; size];
    core.serialize_into(context, &mut buffer).unwrap();
    buffer
}

/// The used prefix of a File image, read from its chunk frames by this
/// test's own walker (`docs/specs/STATE-FILE-FORMAT.md` §1, §2).
fn file_len(bytes: &[u8]) -> usize {
    let mut at = 22;
    loop {
        let len = u32::from_be_bytes(bytes[at + 19..at + 23].try_into().unwrap()) as usize;
        let end = &bytes[at..at + 4] == b"END ";
        at += 23 + len + 8;
        if end {
            return at;
        }
    }
}

fn image(bytes: &[u8], positional: usize) -> (StateContext, &[u8]) {
    if bytes.starts_with(b"TOPS") {
        (StateContext::File, &bytes[..file_len(bytes)])
    } else {
        assert!(bytes.starts_with(b"TOPP"));
        (StateContext::SameBinary, &bytes[..positional])
    }
}

/// Item 10b's oracle: load exported bytes into a native session and hash.
fn hash_of(rom: &[u8], pal: bool, bytes: &[u8]) -> u64 {
    let mut check = native(rom, pal, true);
    let (context, image) = image(bytes, check.positional_len());
    check
        .load_state(context, StateSource::Bytes(image))
        .unwrap();
    check.state_hash().unwrap()
}

fn config(pal: bool) -> HostConfig {
    let mut config = HostConfig::default();
    if pal {
        config.variables.insert("md_region".into(), c"pal".into());
    }
    config
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Output {
    picture: VideoDigest,
    frames: Vec<[i16; 2]>,
    first: u64,
}

fn step(session: &mut dyn CoreSession, ctl: RunControl) -> Output {
    let mut audio = Audio::default();
    let picture = match run(session, ctl, &mut audio) {
        VideoOut::Software(frame) => digest(frame),
        VideoOut::None => VideoDigest::None,
        _ => VideoDigest::Duplicate,
    };
    let first = audio.first;
    Output {
        picture,
        frames: audio.frames,
        first,
    }
}

/// Q18: a hosted PCM index does not follow a load. Compare the payloads,
/// and hash both sides from the straight run's index.
fn assert_same(straight: &[Output], other: &[Output], what: &str) {
    assert_eq!(straight.len(), other.len(), "{what}");
    for (index, (expected, actual)) in straight.iter().zip(other).enumerate() {
        assert_eq!(expected.picture, actual.picture, "{what}: picture {index}");
        assert_eq!(expected.frames, actual.frames, "{what}: PCM {index}");
        assert_eq!(
            top_core::av::audio_digest(expected.first, &expected.frames),
            top_core::av::audio_digest(expected.first, &actual.frames),
            "{what}: AUD1 {index}"
        );
    }
}

fn script(seed: u64) -> InputScript {
    let mut script = InputScript::default();
    for field in (3..FIELDS + 200).step_by(5) {
        script.set_pad(field, 0, u16::from((field / 5 + seed) % 2 == 1));
    }
    script
}

fn load_native(session: &mut NativeSession<Md>, bytes: &[u8]) {
    let (context, image) = image(bytes, session.positional_len());
    session
        .load_state(context, StateSource::Bytes(image))
        .unwrap();
}

trait Drive {
    /// Give the session `field`'s input, as its host would.
    fn drive(&mut self, script: &InputScript, field: u64) -> &mut dyn CoreSession;
}

impl Drive for LibretroSession {
    fn drive(&mut self, script: &InputScript, field: u64) -> &mut dyn CoreSession {
        script.apply(field, self).unwrap();
        self
    }
}

impl Drive for NativeSession<Md> {
    fn drive(&mut self, script: &InputScript, field: u64) -> &mut dyn CoreSession {
        script.apply(field, self).unwrap();
        self
    }
}

fn play(
    session: &mut impl Drive,
    script: &InputScript,
    fields: std::ops::Range<u64>,
) -> Vec<Output> {
    fields
        .map(|field| step(session.drive(script, field), PLAY))
        .collect()
}

/// Item 3 at one cut: the used prefix is the native File image, and every
/// remaining byte of the prefilled host buffer is zero.
pub fn state_bytes(
    core: &mut LibretroSession,
    reference: &mut NativeSession<Md>,
    size: &mut Option<usize>,
) {
    let buffer = serialize(core, StateContext::File);
    assert_eq!(
        *size.get_or_insert(buffer.len()),
        buffer.len(),
        "the size never changes"
    );
    let expected = native_state(reference, StateContext::File);
    assert_eq!(&buffer[..expected.len()], expected.as_slice());
    assert!(buffer[expected.len()..].iter().all(|&byte| byte == 0));
}

/// Item 10b: the bytes a host exports after the scripted run load into the
/// native reference with the straight run's state hash.
pub fn exported_state(
    core: &mut LibretroSession,
    reference: &mut NativeSession<Md>,
    rom: &[u8],
    pal: bool,
) {
    let bytes = serialize(core, StateContext::File);
    assert_eq!(hash_of(rom, pal, &bytes), reference.state_hash().unwrap());
}

/// Item 4: save in one context, run K fields, load the full buffer while
/// the host reports a different context, run K fields again.
fn round_trips(rom: &[u8], pal: bool, decline: bool) {
    const K: u64 = 30;
    let input = script(1);
    let mut core = hosted(
        rom,
        HostConfig {
            decline_environment: decline,
            ..config(pal)
        },
    )
    .unwrap();
    let mut field = 0;
    for (index, &save) in CONTEXTS.iter().enumerate() {
        let load = CONTEXTS[(index + 1) % CONTEXTS.len()];
        play(&mut core, &input, field..field + 37);
        field += 37;
        let buffer = serialize(&mut core, save);
        let straight = play(&mut core, &input, field..field + K);
        core.load_state(load, StateSource::Bytes(&buffer)).unwrap();
        let again = play(&mut core, &input, field..field + K);
        assert_same(&straight, &again, &format!("{save:?} loaded as {load:?}"));
        field += K;
    }
}

fn corrupt_chunk(image: &[u8], f: impl Fn(&[u8], u8) -> Option<(usize, Vec<u8>)>) -> Vec<u8> {
    let mut out = image.to_vec();
    let mut at = 22;
    loop {
        let len = u32::from_be_bytes(out[at + 19..at + 23].try_into().unwrap()) as usize;
        let payload = at + 23..at + 23 + len;
        assert!(&out[at..at + 4] != b"END ", "no chunk to corrupt");
        if let Some((offset, value)) = f(&out[payload.clone()], out[at + 8]) {
            out[payload.start + offset..payload.start + offset + value.len()]
                .copy_from_slice(&value);
            let sum = xxh64(&out[at..payload.end], 0);
            out[payload.end..payload.end + 8].copy_from_slice(&sum.to_be_bytes());
            return out;
        }
        at = payload.end + 8;
    }
}

/// The first field of `wire` in a File struct encoding, searching nested
/// structs: `(field_id:u16 wire:u8 len:u32 value)*` (§4).
fn find_wire(bytes: &[u8], wire: u8) -> Option<(usize, usize)> {
    let mut at = 0;
    while at + 7 <= bytes.len() {
        let kind = bytes[at + 2];
        let len = u32::from_be_bytes(bytes[at + 3..at + 7].try_into().unwrap()) as usize;
        let value = at + 7..at + 7 + len;
        if kind == wire {
            return Some((value.start, len));
        }
        if kind == 12 {
            if let Some((offset, len)) = find_wire(&bytes[value.clone()], wire) {
                return Some((value.start + offset, len));
            }
        }
        at = value.end;
    }
    None
}

/// Item 5 and the libretro edges: every forged or short buffer returns
/// false, the live state is the same before and after, and the following
/// output equals a straight run's. `retro_unserialize` is called through
/// the pass-through adapter, so this is our core's own refusal (Q19).
#[allow(clippy::too_many_lines)] // One list of forged buffers.
fn refused_loads(rom: &[u8], pal: bool, decline: bool) {
    let input = script(2);
    let mut core = hosted(
        rom,
        HostConfig {
            decline_environment: decline,
            ..config(pal)
        },
    )
    .unwrap();
    let mut reference = native(rom, pal, true);
    play(&mut core, &input, 0..50);
    play(&mut reference, &input, 0..50);
    let file = serialize(&mut core, StateContext::File);
    // From the lockstep reference: a declining host cannot ask for one.
    let positional = native_state(&mut reference, StateContext::SameInstance);
    play(&mut core, &input, 50..61);
    play(&mut reference, &input, 50..61);
    let live = serialize(&mut core, StateContext::File);
    let live_hash = hash_of(rom, pal, &live);
    let mirror = core
        .memory_data(abi::RETRO_MEMORY_SYSTEM_RAM)
        .map(|bytes| bytes.to_vec());
    let save_mirror = core
        .memory_data(abi::RETRO_MEMORY_SAVE_RAM)
        .map(|bytes| bytes.to_vec());

    let used = file_len(&file);
    let mut forged: Vec<(&str, Vec<u8>, StateContext)> = vec![
        ("empty", Vec::new(), StateContext::File),
        ("three bytes", file[..3].to_vec(), StateContext::File),
        ("header only", file[..22].to_vec(), StateContext::File),
        (
            "truncated payload",
            file[..used - 100].to_vec(),
            StateContext::File,
        ),
    ];
    let mut past = file.clone();
    past[22 + 19..22 + 23].copy_from_slice(&u32::MAX.to_be_bytes());
    forged.push(("chunk length past the buffer", past, StateContext::File));
    let mut end = file.clone();
    end[used - 31..used - 27].copy_from_slice(b"ENDX");
    forged.push(("no END chunk", end, StateContext::File));
    let enumerated = corrupt_chunk(&file, |payload, kind| {
        let (offset, len) = (kind == 1).then(|| find_wire(payload, 13)).flatten()?;
        Some((offset, vec![0xff; len]))
    });
    forged.push((
        "undeclared enum, checksum repaired",
        enumerated.clone(),
        StateContext::File,
    ));
    forged.push((
        "undeclared enum, positional context",
        enumerated,
        StateContext::SameInstance,
    ));
    let boolean = corrupt_chunk(&file, |payload, kind| {
        let (offset, _) = (kind == 1).then(|| find_wire(payload, 9)).flatten()?;
        Some((offset, vec![2]))
    });
    forged.push(("bool of 2, checksum repaired", boolean, StateContext::File));
    let mut sum = file.clone();
    sum[22 + 23] ^= 1;
    forged.push(("checksum mismatch", sum, StateContext::File));
    let mut magic = file.clone();
    magic[..4].copy_from_slice(b"TOPX");
    forged.push(("unknown magic", magic, StateContext::File));
    let positional_len = reference.positional_len();
    assert_eq!(positional.len(), positional_len);
    assert!(positional_len <= core.state_size(StateContext::SameInstance).unwrap());
    forged.push((
        "short positional",
        positional[..positional_len - 1].to_vec(),
        StateContext::SameInstance,
    ));
    let mut envelope = positional.clone();
    envelope[9] ^= 0x80;
    forged.push((
        "positional length field",
        envelope,
        StateContext::SameBinary,
    ));
    let mut foreign = native(rom, !pal, true);
    let foreign_positional = native_state(&mut foreign, StateContext::SameInstance);
    forged.push((
        "positional of another board",
        foreign_positional,
        StateContext::Netplay,
    ));
    let foreign_file = native_state(&mut foreign, StateContext::File);
    forged.push(("file of another board", foreign_file, StateContext::File));
    let mut cartridge = native(&program(0x81), pal, true);
    let cartridge_file = native_state(&mut cartridge, StateContext::File);
    forged.push((
        "file of another cartridge",
        cartridge_file,
        StateContext::File,
    ));
    let cartridge_positional = native_state(&mut cartridge, StateContext::SameInstance);
    forged.push((
        "positional of another cartridge",
        cartridge_positional,
        StateContext::SameBinary,
    ));
    let mut bad_end_count = file.clone();
    let end_at = used - 35;
    assert_eq!(&bad_end_count[end_at..end_at + 4], b"END ");
    bad_end_count[end_at + 23..end_at + 27].copy_from_slice(&999u32.to_be_bytes());
    let end_sum = xxh64(&bad_end_count[end_at..end_at + 27], 0);
    bad_end_count[end_at + 27..end_at + 35].copy_from_slice(&end_sum.to_be_bytes());
    forged.push((
        "bad END count, checksum repaired",
        bad_end_count,
        StateContext::File,
    ));
    let mut padded = file.clone();
    padded.truncate(used);
    padded[used - 40] ^= 0x10;
    padded.resize(file.len(), 0);
    forged.push((
        "padded buffer around a damaged image",
        padded,
        StateContext::File,
    ));
    let mut padded_bad_pos = positional.clone();
    padded_bad_pos[9] ^= 0x80;
    padded_bad_pos.resize(file.len(), 0);
    forged.push((
        "padded buffer around a damaged positional image",
        padded_bad_pos,
        StateContext::SameBinary,
    ));

    for (what, bytes, context) in &forged {
        assert_eq!(
            core.load_state(*context, StateSource::Bytes(bytes)),
            Err(StateError::Invalid),
            "{what}"
        );
        assert_eq!(serialize(&mut core, StateContext::File), live, "{what}");
        assert_eq!(
            core.memory_data(abi::RETRO_MEMORY_SYSTEM_RAM)
                .map(|bytes| bytes.to_vec()),
            mirror,
            "{what}"
        );
        assert_eq!(
            core.memory_data(abi::RETRO_MEMORY_SAVE_RAM)
                .map(|bytes| bytes.to_vec()),
            save_mirror,
            "{what}"
        );
    }
    assert_eq!(
        hash_of(rom, pal, &serialize(&mut core, StateContext::File)),
        live_hash
    );
    let straight = play(&mut reference, &input, 61..81);
    let after = play(&mut core, &input, 61..81);
    for (expected, actual) in straight.iter().zip(&after) {
        // A declining host gets 0RGB1555, whose pictures F6a's items 2 and
        // 11 compare pixel by pixel; here the machine state decides.
        if !decline {
            assert_eq!(expected.picture, actual.picture);
        }
        assert_eq!(expected.frames, actual.frames);
    }
    assert_eq!(
        hash_of(rom, pal, &serialize(&mut core, StateContext::File)),
        reference.state_hash().unwrap()
    );

    // The libretro edges that load: a padded buffer with a non-zero tail
    // after END, and a valid image under a context other than its own.
    let mut tail = file.clone();
    tail[used..].fill(0x77);
    let mut padded_positional = positional.clone();
    padded_positional.resize(file.len(), 0x77);
    for (what, bytes, context) in [
        ("padding that is not zero", &tail, StateContext::File),
        (
            "a padded positional image",
            &padded_positional,
            StateContext::SameBinary,
        ),
        (
            "a File image in a positional context",
            &file,
            StateContext::Netplay,
        ),
        (
            "a positional image in the normal context",
            &positional,
            StateContext::File,
        ),
    ] {
        core.load_state(context, StateSource::Bytes(bytes))
            .unwrap_or_else(|error| panic!("{what}: {error:?}"));
        assert_eq!(
            hash_of(rom, pal, &serialize(&mut core, StateContext::File)),
            hash_of(rom, pal, &file),
            "{what}"
        );
    }
}

/// Item 6: run-ahead as a host does it, at depth `n`, with the input
/// changing on every iteration.
fn run_ahead(rom: &[u8], n: u64) {
    const ITERATIONS: u64 = 40;
    let mut core = hosted(rom, HostConfig::default()).unwrap();
    let mut reference = native(rom, false, true);
    let mut input = InputScript::default();
    for iteration in 0..ITERATIONS {
        input.set_pad(iteration, 0, u16::from(iteration % 2 == 1));
    }
    let retained = RunControl {
        video: false,
        ..PLAY
    };
    for iteration in 0..ITERATIONS {
        input.apply(iteration, &mut core).unwrap();
        let heard = step(&mut core, retained);
        let straight = step(reference.drive(&input, iteration), PLAY);
        assert_eq!(heard.frames, straight.frames, "retained audio, once");
        assert_eq!(
            core.audio_stats().calls,
            usize::from(!straight.frames.is_empty()),
            "one batch per retained field that has samples"
        );
        let slot = serialize(&mut core, StateContext::SameInstance);
        let expected = native_state(&mut reference, StateContext::SameInstance);
        assert_eq!(
            &slot[..expected.len()],
            expected.as_slice(),
            "retained state stream"
        );

        let mut predicted = native(rom, false, true);
        load_native(&mut predicted, &expected);
        let mut presented = VideoDigest::None;
        let mut oracle = VideoDigest::None;
        for k in 0..n {
            let ctl = RunControl {
                video: k + 1 == n,
                audio: false,
                audio_never_needed: false,
                phase: ExecutionPhase::Speculative,
            };
            let output = step(&mut core, ctl);
            assert!(output.frames.is_empty());
            assert_eq!(core.audio_stats().calls, 0, "no predicted audio");
            presented = output.picture;
            oracle = step(predicted.drive(&input, iteration), PLAY).picture;
        }
        assert_ne!(presented, VideoDigest::None);
        assert_eq!(
            presented, oracle,
            "iteration {iteration}: the scripted prediction"
        );
        core.load_state(StateContext::SameInstance, StateSource::Bytes(&slot))
            .unwrap();
    }
    assert_eq!(
        serialize(&mut core, StateContext::File)[..],
        serialize_native_padded(&mut reference, core.state_size(StateContext::File).unwrap())[..]
    );
}

fn serialize_native_padded(reference: &mut NativeSession<Md>, size: usize) -> Vec<u8> {
    let mut bytes = native_state(reference, StateContext::File);
    bytes.resize(size, 0);
    bytes
}

/// Item 7: two images of the library, run out of step; a Positional state
/// from one continues in the other as in a single instance.
fn two_images(rom: &[u8]) {
    let mut first = hosted(rom, HostConfig::default()).unwrap();
    let mut second = hosted_from("TOP_F6B_CORE_COPY", rom, HostConfig::default()).unwrap();
    let input = script(3);
    let other = script(4);
    play(&mut first, &input, 0..50);
    play(&mut second, &other, 0..20);
    let one = first
        .memory_data(abi::RETRO_MEMORY_SYSTEM_RAM)
        .unwrap()
        .as_ptr();
    let two = second
        .memory_data(abi::RETRO_MEMORY_SYSTEM_RAM)
        .unwrap()
        .as_ptr();
    assert_ne!(one, two, "each image has its own mirrors");
    let counter = |core: &mut LibretroSession| {
        core.memory_data(abi::RETRO_MEMORY_SYSTEM_RAM).unwrap()[0x5000..0x5002].to_vec()
    };
    assert_ne!(counter(&mut first), counter(&mut second));
    let state = serialize(&mut first, StateContext::SameBinary);
    second
        .load_state(StateContext::SameBinary, StateSource::Bytes(&state))
        .unwrap();
    assert_eq!(counter(&mut first), counter(&mut second));
    let single = play(&mut first, &input, 50..90);
    let continued = play(&mut second, &input, 50..90);
    assert_same(&single, &continued, "second image");
    assert_eq!(
        serialize(&mut first, StateContext::File),
        serialize(&mut second, StateContext::File)
    );
}

/// Item 8: serialise every field, restore in reverse, each restored state
/// reproduces its successor; then branch with a different input and
/// compare with straight play from power-on under that input.
fn rewind(rom: &[u8], pal: bool) {
    const BRANCH: u64 = 300;
    let input = script(5);
    let mut core = hosted(rom, config(pal)).unwrap();
    let mut states = Vec::new();
    let mut outputs = Vec::new();
    for field in 0..FIELDS {
        states.push(serialize(&mut core, StateContext::File));
        outputs.extend(play(&mut core, &input, field..field + 1));
    }
    let mut partial = 0;
    for (field, (state, output)) in (0..FIELDS)
        .zip(states.iter().zip(&outputs))
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
    {
        core.load_state(StateContext::File, StateSource::Bytes(state))
            .unwrap();
        let again = play(&mut core, &input, field..field + 1);
        if (&again[0].picture, &again[0].frames) == (&output.picture, &output.frames) {
            continue;
        }
        // A load whose next field does not start at a field edge gives a
        // field the session marks incomplete: no digest, and a picture
        // without the history a load drops. Field 1 of the L1 guest is such
        // a field: the 264-tick rest after its H40 write. The native
        // session does the same with the same bytes, which is what the
        // adapter owes.
        let mut shadow = native(rom, pal, true);
        load_native(&mut shadow, state);
        let native_again = play(&mut shadow, &input, field..field + 1);
        assert_eq!(
            shadow.digests(),
            None,
            "rewound field {field} differs from its straight run"
        );
        assert_eq!(
            again[0].frames, output.frames,
            "rewound field {field} PCM still equals its straight run"
        );
        assert_same(
            &native_again,
            &again,
            &format!("rewound field {field}, native load"),
        );
        partial += 1;
    }
    assert!(partial <= 1, "{partial} rewound fields were incomplete");
    // The branch input agrees with `input` before the branch point and
    // differs from it after.
    let mut branch = input.clone();
    for field in BRANCH..BRANCH + 60 {
        branch.set_pad(field, 0, u16::from(field % 3 == 0));
    }
    let at = usize::try_from(BRANCH).unwrap();
    core.load_state(StateContext::File, StateSource::Bytes(&states[at]))
        .unwrap();
    let branched = play(&mut core, &branch, BRANCH..BRANCH + 60);
    let mut straight = native(rom, pal, true);
    let reference = play(&mut straight, &branch, 0..BRANCH + 60);
    assert_same(&reference[at..], &branched, "branch");
}

/// Item 12. The guest reads the save bytes a host wrote before the first
/// run, and reads back each work-RAM byte at the address the map names.
#[allow(clippy::too_many_lines)] // One scripted sequence.
fn memory() {
    let rom = memory_program();
    let mut core = hosted(&rom, HostConfig::default()).unwrap();
    let mut reference = native(&rom, false, true);

    let map = core.memory_map().expect("SET_MEMORY_MAPS at load");
    let work = &map[0];
    assert_eq!(
        (
            work.flags,
            work.start,
            work.len,
            work.select,
            work.offset,
            work.addrspace.as_str()
        ),
        (abi::RETRO_MEMDESC_SYSTEM_RAM, WORK_RAM, 0x1_0000, 0, 0, "")
    );
    let save = &map[1];
    assert_eq!(
        (save.flags, save.start, save.len, save.addrspace.as_str()),
        (abi::RETRO_MEMDESC_SAVE_RAM, 0, SAVE_BYTES, "SRAM")
    );
    assert_eq!(map.len(), 2);
    let descriptors = core.memory().descriptors().to_vec();
    assert_eq!(descriptors.len(), 2);
    assert!(!descriptors[0].big_endian && !descriptors[1].big_endian);
    assert_ne!(descriptors[0].space, descriptors[1].space);
    let (work_ptr, save_ptr) = (work.ptr, save.ptr);
    assert_eq!(
        core.memory_data(abi::RETRO_MEMORY_SYSTEM_RAM)
            .unwrap()
            .as_ptr() as usize,
        work_ptr
    );
    assert_eq!(
        core.memory_data(abi::RETRO_MEMORY_SAVE_RAM)
            .unwrap()
            .as_ptr() as usize,
        save_ptr
    );
    assert_eq!(core.memory_data(1), None, "no RTC");
    assert_eq!(
        core.memory_data(0x100 | abi::RETRO_MEMORY_SAVE_RAM),
        None,
        "subsystem memory ids do not alias SAVE_RAM"
    );

    // Before the first run: a save file through the save-RAM pointer, and
    // an asymmetric pattern through the address the memory map names.
    let pattern = asymmetric(0x1_0000, 7, 0x5a);
    let file = asymmetric(SAVE_BYTES, 11, 0x33);
    core.memory_data(abi::RETRO_MEMORY_SAVE_RAM)
        .unwrap()
        .copy_from_slice(&file);
    let mapped = |address: usize, region: &MemoryRegion| address & !region.disconnect;
    // Write the pattern 16-bit word-swapped (`offset ^ 1`) per U-0082 so the
    // guest observes `pattern` in native 68000 big-endian order.
    for (offset, &byte) in pattern.iter().enumerate() {
        let address = WORK_RAM + (offset ^ 1);
        let host = work.ptr + work.offset + mapped(address, work) - work.start;
        // SAFETY: the core lends its mirror for the session; between runs.
        unsafe { (host as *mut u8).write(byte) };
    }
    reference.import_save(&file).unwrap();
    for (page, bytes) in pattern.chunks(PAGE).enumerate() {
        let _ = reference
            .import_ram(top_core::MdMemoryRegion::WorkRam, page, bytes)
            .unwrap();
    }
    let ext = Ext::new(&core);
    assert_eq!(Ext::count(ext.integrity().outside_writes), 0);

    let expected = step(&mut reference, PLAY);
    let actual = step(&mut core, PLAY);
    assert_eq!(expected.picture, actual.picture);
    assert_eq!(expected.frames, actual.frames);
    let view = core.memory().view(0).unwrap().to_vec();
    for i in 0..1024 {
        #[allow(clippy::cast_possible_truncation)]
        let index = i as u8;
        assert_eq!(
            view[(0x3000 + i) ^ 1],
            pattern[0x2000 + i] ^ index,
            "work RAM byte {i}"
        );
    }
    for i in 0..64 {
        #[allow(clippy::cast_possible_truncation)]
        let index = i as u8;
        assert_eq!(
            view[(0x4000 + i) ^ 1],
            file[i] ^ index,
            "save byte {i} as the game read it"
        );
    }
    let save_out = core.memory().view(1).unwrap().to_vec();
    assert_eq!(save_out, top_run_sram(&rom, &file, 1), "top-run --sram-out");
    assert_eq!(
        Some(save_out.as_slice()),
        reference.memory_region(top_core::MdMemoryRegion::SaveRam)
    );
    let expected_work = reference
        .memory_region(top_core::MdMemoryRegion::WorkRam)
        .unwrap();
    let mut swapped_expected = vec![0u8; expected_work.len()];
    for (i, &byte) in expected_work.iter().enumerate() {
        swapped_expected[i ^ 1] = byte;
    }
    assert_eq!(view, swapped_expected);
    let pages = (0x1_0000 / PAGE) as u64;
    assert_eq!(
        Ext::count(ext.integrity().outside_writes),
        pages,
        "one import per changed page"
    );
    assert_eq!(reference.outside_writes(), pages);

    // A write between runs reaches the guest at the next run; a save-RAM
    // replacement after the first run is an outside write.
    core.memory_data(abi::RETRO_MEMORY_SYSTEM_RAM).unwrap()[0x2005] ^= 0xff;
    core.memory_data(abi::RETRO_MEMORY_SAVE_RAM).unwrap()[3] ^= 0xff;
    // Field 1 is the 264-tick remainder after the guest selects H40, so
    // the guest's next full pass ends in field 2.
    step(&mut core, PLAY);
    step(&mut core, PLAY);
    let view = core.memory().view(0).unwrap().to_vec();
    // Mirror offset 0x2005 maps to guest offset 0x2004 (`offset ^ 1`, U-0082).
    assert_eq!(view[0x3005], !pattern[0x2004] ^ 4);
    assert_eq!(view[0x4003], !file[3] ^ 3);
    assert_eq!(Ext::count(ext.integrity().outside_writes), pages + 2);

    // After a successful retro_unserialize, before any run, the mirrors
    // already hold the restored state.
    for context in [StateContext::File, StateContext::SameInstance] {
        play(&mut core, &script(6), 2..10);
        let state = serialize(&mut core, context);
        let work = core.memory().view(0).unwrap().to_vec();
        let save = core.memory().view(1).unwrap().to_vec();
        play(&mut core, &script(6), 10..15);
        core.memory_data(abi::RETRO_MEMORY_SAVE_RAM).unwrap()[0] ^= 0xff;
        assert_ne!(core.memory().view(0).unwrap(), work.as_slice());
        core.load_state(context, StateSource::Bytes(&state))
            .unwrap();
        assert_eq!(
            core.memory().view(0).unwrap(),
            work.as_slice(),
            "{context:?}"
        );
        assert_eq!(
            core.memory().view(1).unwrap(),
            save.as_slice(),
            "{context:?}"
        );
    }
}

/// `top-run IMAGE FIELDS --sram-in` then `--sram-out`, as its main loop runs.
fn top_run_sram(rom: &[u8], save: &[u8], fields: u64) -> Vec<u8> {
    let mut md = System::<Md>::load_image(
        Board::EARLY_NTSC,
        rom,
        Format::Auto,
        Box::new([]),
        &[],
        MdOptions::default(),
        NonZeroU64::MIN,
    )
    .unwrap();
    md.import_save(save).unwrap();
    let mut lines = vec![SourceLine::default(); 520];
    let mut spans = vec![SourceSpan::default(); 220_000];
    let mut codes = vec![PixelCode(0); 220_000];
    let mut recovery = md.slot();
    for _ in 0..fields {
        let interval = md.predict_field().unwrap();
        let mut video = FieldWriter::new(&mut lines, &mut spans, &mut codes);
        let outcome = md.run_with_sinks(
            &mut Play,
            Time::md(interval.end),
            &mut recovery,
            &mut video,
            &mut (),
        );
        assert_eq!(outcome, CoreOutcome::Reached(Time::md(interval.end)));
    }
    md.export_save().unwrap().to_vec()
}

struct Ext {
    query: abi::TopExtQuery,
}

impl Ext {
    fn new(core: &LibretroSession) -> Self {
        Self {
            query: core
                .top_ext_query()
                .expect("SET_PROC_ADDRESS_CALLBACK registered"),
        }
    }

    fn table(&self, name: &CStr, major: u32) -> *const abi::TopExtHeader {
        // SAFETY: the query takes a NUL-terminated name at any time.
        unsafe { (self.query)(name.as_ptr(), major) }
    }

    fn integrity(&self) -> &'static abi::TopIntegrityV1 {
        let table = self.table(c"top_integrity", 1);
        assert!(!table.is_null());
        // SAFETY: a non-null major-1 table is static data in the image,
        // which the test keeps loaded while it uses the table.
        #[allow(clippy::cast_ptr_alignment)] // The header is the first member.
        let table = unsafe { &*table.cast::<abi::TopIntegrityV1>() };
        assert_eq!((table.header.major, table.header.minor), (1, 1));
        assert!(table.header.size as usize >= size_of::<abi::TopIntegrityV1>());
        table
    }

    fn hacks(&self) -> &'static abi::TopHacksV1 {
        let table = self.table(c"top_hacks", 1);
        assert!(!table.is_null());
        // SAFETY: as above.
        #[allow(clippy::cast_ptr_alignment)] // The header is the first member.
        let table = unsafe { &*table.cast::<abi::TopHacksV1>() };
        assert_eq!((table.header.major, table.header.minor), (1, 0));
        assert!(table.header.size as usize >= size_of::<abi::TopHacksV1>());
        table
    }

    fn count(function: Option<abi::TopExtCount>) -> u64 {
        let mut value = u64::MAX;
        // SAFETY: a table function with a writable output.
        assert_eq!(
            unsafe { function.unwrap()(&raw mut value) },
            abi::TOP_EXT_OK
        );
        value
    }

    fn text(function: Option<abi::TopExtText>) -> String {
        let mut text: *const c_char = ptr::null();
        let mut length = 0;
        // SAFETY: a table function with writable outputs.
        assert_eq!(
            unsafe { function.unwrap()(&raw mut text, &raw mut length) },
            abi::TOP_EXT_OK
        );
        // SAFETY: the lent buffer is valid until the next call into the table.
        let text = unsafe { CStr::from_ptr(text) }.to_str().unwrap().to_owned();
        assert_eq!(text.len(), length);
        text
    }
}

#[test]
fn mix_reports_informed_presentation() {
    let _lock = lock();
    let mut core = hosted(&memory_program(), HostConfig::default()).unwrap();
    let report = Ext::new(&core).integrity().report;
    let input = script(7);
    for (field, key, value, enhanced) in [
        (0, "md_mix_profile", "cdx", true),
        (1, "md_mix_profile", "custom", true),
        (2, "md_mix_profile", "model1_va3", false),
        (3, "md_dac", "off", true),
        (4, "md_dac", "on", false),
        (5, "md_board_filter", "off", true),
        (6, "md_board_filter", "on", false),
    ] {
        core.push_event(HostEvent {
            at: None,
            kind: HostEventKind::Option {
                key: key.into(),
                value: value.into(),
            },
        })
        .unwrap();
        play(&mut core, &input, field..field + 1);
        let text = Ext::text(report);
        assert_eq!(
            text.contains("enhancement\tInformedPresentation\n"),
            enhanced
        );
        if value == "custom" {
            assert!(text.contains("option\tmd_psg_volume\t60\n"));
            assert!(text.contains("option\tmd_custom_board\tcdx\n"));
        }
    }
}

/// Item 13 and the messages of 3.1.
#[allow(clippy::too_many_lines)] // One scripted sequence.
fn extension_and_messages() {
    let rom = memory_program();
    let input = script(7);
    let mut core = hosted(&rom, HostConfig::default()).unwrap();
    let mut reference = native(&rom, false, true);
    let ext = Ext::new(&core);
    assert!(
        ext.table(c"top_probe", 1).is_null(),
        "not before the debugger"
    );
    assert!(ext.table(c"top_integrity", 2).is_null());
    let integrity = ext.integrity();
    let hacks = ext.hacks();
    assert_eq!(Ext::count(integrity.mode), 0);
    assert_eq!(Ext::count(integrity.audio_dropped), 0);
    let report = Ext::text(integrity.report);
    assert!(
        report.contains("option\tdac_profile\tloopback/1\n"),
        "{report}"
    );
    assert!(report.contains("option\tmd_region\tntsc\n"), "{report}");
    let enabled: Vec<_> = report
        .lines()
        .filter_map(|line| line.strip_prefix("hack\t"))
        .collect();
    let list = Ext::text(hacks.list);
    assert_eq!(list.lines().count(), 12, "{list}");
    assert!(
        list.lines()
            .any(|line| line == "HACK-0013\toff\tNative Mode 4 timing"),
        "{list}"
    );
    assert!(!list.contains("HACK-0012"), "{list}");
    // The option defaults to on. The active-hack list marks it off for this
    // cartridge because it has no SVP boot to replace.
    assert!(report.contains("option\tHACK-0010\ton\n"), "{report}");
    assert!(
        list.lines()
            .any(|line| line == "HACK-0010\toff\tSVP cartridge boot"),
        "{list}"
    );
    for line in list.lines() {
        let [id, state, _label] = line.split('\t').collect::<Vec<_>>()[..] else {
            panic!("{line}");
        };
        assert_eq!(state == "on", enabled.contains(&id), "{line}");
    }

    let messages = core.messages();
    assert_eq!(messages.len(), 1, "{messages:?}");
    let message = &messages[0];
    assert!(
        message.text.starts_with("TopEmu: running with "),
        "{message:?}"
    );
    assert_eq!(
        (
            message.duration,
            message.level,
            message.target,
            message.kind,
            message.progress
        ),
        (
            3000,
            1,
            abi::RETRO_MESSAGE_TARGET_ALL,
            abi::RETRO_MESSAGE_TYPE_NOTIFICATION,
            -1
        )
    );
    for id in &enabled {
        assert!(message.text.contains(id), "{message:?}");
    }

    // Extension calls between every run change no digest, and a hack
    // toggle is announced once and changes nothing before the next load.
    for field in 0..120 {
        if field == 40 {
            core.push_event(HostEvent {
                at: None,
                kind: HostEventKind::Option {
                    key: "HACK-0003".into(),
                    value: if enabled.contains(&"HACK-0003") {
                        "off"
                    } else {
                        "on"
                    }
                    .into(),
                },
            })
            .unwrap();
        }
        let _ = Ext::text(integrity.report);
        let _ = Ext::text(hacks.list);
        let _ = Ext::count(integrity.outside_writes);
        let expected = play(&mut reference, &input, field..field + 1);
        let actual = play(&mut core, &input, field..field + 1);
        assert_same(&expected, &actual, "with extension calls");
    }
    let messages = core.messages();
    assert_eq!(messages.len(), 2, "{messages:?}");
    assert!(
        messages[1]
            .text
            .starts_with("TopEmu: HACK-0003 (First blank schedule) "),
        "{:?}",
        messages[1]
    );
    assert!(messages[1].text.ends_with(" at the next content load."));
    assert_eq!(
        Ext::text(hacks.list),
        list,
        "the toggle applies at the next load"
    );
    let with_calls = serialize(&mut core, StateContext::File);
    drop(core);

    // The same run with no extension call at all.
    let mut quiet = hosted(&rom, HostConfig::default()).unwrap();
    for field in 0..120 {
        if field == 40 {
            quiet
                .push_event(HostEvent {
                    at: None,
                    kind: HostEventKind::Option {
                        key: "HACK-0003".into(),
                        value: if enabled.contains(&"HACK-0003") {
                            "off"
                        } else {
                            "on"
                        }
                        .into(),
                    },
                })
                .unwrap();
        }
        play(&mut quiet, &input, field..field + 1);
    }
    assert_eq!(serialize(&mut quiet, StateContext::File), with_calls);
    drop(quiet);

    // A host that declines everything gets no registration and no message.
    let declined = hosted(
        &rom,
        HostConfig {
            decline_environment: true,
            ..HostConfig::default()
        },
    )
    .unwrap();
    assert!(declined.top_ext_query().is_none());
    assert!(declined.messages().is_empty());
    assert!(declined.memory_map().is_none());
}

/// The state items on one workload, as L1 and L2 both run them.
pub fn workload(rom: &[u8], pal: bool) {
    round_trips(rom, pal, false);
    refused_loads(rom, pal, false);
    rewind(rom, pal);
}

pub fn l1_state() {
    let rom = memory_program();
    memory();
    extension_and_messages();
    workload(&rom, false);
    // Item 11 for state: a host that declines every optional call still
    // round-trips (NORMAL fallback) and refuses forged buffers.
    round_trips(&rom, false, true);
    refused_loads(&rom, false, true);
    run_ahead(&rom, 1);
    run_ahead(&rom, 2);
    two_images(&rom);
}

/// L2: item 1 against the native session, items 3 and 10b, and the save
/// RAM at the end, on one assembled workload.
pub fn l2_streams(rom: &[u8], pal: bool) {
    let input = script(8);
    let mut core = hosted(rom, config(pal)).unwrap();
    let mut reference = native(rom, pal, true);
    assert_av(reference.av_info(), core.av_info());
    let mut size = None;
    for field in 0..FIELDS {
        let expected = play(&mut reference, &input, field..field + 1);
        let actual = play(&mut core, &input, field..field + 1);
        assert_same(&expected, &actual, &format!("field {field}"));
        if [0, 300, FIELDS - 1].contains(&field) {
            state_bytes(&mut core, &mut reference, &mut size);
        }
    }
    exported_state(&mut core, &mut reference, rom, pal);
    assert_eq!(
        core.memory_data(abi::RETRO_MEMORY_SAVE_RAM)
            .map(|bytes| bytes.to_vec()),
        reference
            .memory_region(top_core::MdMemoryRegion::SaveRam)
            .map(<[u8]>::to_vec)
    );
}

#[test]
fn unchanged_pad_after_load_is_byte_exact() {
    let _lock = lock();
    // BRA.S * at the reset vector: the guest never touches either port.
    let mut rom = program(0x81);
    rom[0x200..0x202].copy_from_slice(&0x60fe_u16.to_be_bytes());
    let mut core = hosted(&rom, HostConfig::default()).unwrap();
    let mut held = InputScript::default();
    held.set_pad(0, 0, 1);
    held.set_pad(0, 1, 2);
    step(core.drive(&held, 0), PLAY);
    let context = StateContext::SameInstance;
    let saved = serialize(&mut core, context);
    step(core.drive(&held, 1), PLAY);
    let straight = serialize(&mut core, context);

    core.load_state(context, StateSource::Bytes(&saved))
        .unwrap();
    step(core.drive(&held, 1), PLAY);
    assert!(
        serialize(&mut core, context) == straight,
        "unchanged pad after load"
    );

    // Compare the following field against the same straight timeline while
    // changing only L2/R2/L3/R3 on the two ports.
    step(core.drive(&held, 2), PLAY);
    let expected = serialize(&mut core, context);
    core.load_state(context, StateSource::Bytes(&saved))
        .unwrap();
    step(core.drive(&held, 1), PLAY);
    held.set_pad(2, 0, 0x5001);
    held.set_pad(2, 1, 0xa002);
    step(core.drive(&held, 2), PLAY);
    assert!(
        serialize(&mut core, context) == expected,
        "unmapped buttons"
    );
}
