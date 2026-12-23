// SPDX-License-Identifier: MPL-2.0
//! VCDIFF patches: the worked example of RFC 3284 section 3, one file written
//! by the xdelta 3.2.2 command line tool, and malformed files. The data is
//! synthetic.
use top_content::patch::{
    Applied, HashSubject, MAX_OUTPUT_BYTES, PatchError, PatchFormat, apply, apply_reporting, detect,
};

const FILE: [u8; 5] = [0xd6, 0xc3, 0xc4, 0, 0];

fn integer(value: usize, out: &mut Vec<u8>) {
    let mut shift = 63;
    while shift > 0 && value >> shift == 0 {
        shift -= 7;
    }
    while shift > 0 {
        out.push(u8::try_from((value >> shift) & 127).unwrap() | 128);
        shift -= 7;
    }
    out.push(u8::try_from(value & 127).unwrap());
}

/// A window without compressed sections. `segment` is the indicator bit, the
/// length and the position.
struct Window<'a> {
    segment: Option<(u8, usize, usize)>,
    len: usize,
    checksum: Option<u32>,
    data: &'a [u8],
    codes: &'a [u8],
    addresses: &'a [u8],
}

impl Window<'_> {
    fn write(&self, out: &mut Vec<u8>) {
        let mut body = Vec::new();
        integer(self.len, &mut body);
        body.push(0);
        for section in [self.data, self.codes, self.addresses] {
            integer(section.len(), &mut body);
        }
        if let Some(checksum) = self.checksum {
            body.extend(checksum.to_be_bytes());
        }
        for section in [self.data, self.codes, self.addresses] {
            body.extend(section);
        }
        out.push(self.segment.map_or(0, |s| s.0) | if self.checksum.is_some() { 4 } else { 0 });
        if let Some((_, len, position)) = self.segment {
            integer(len, out);
            integer(position, out);
        }
        integer(body.len(), out);
        out.extend(body);
    }

    fn file(&self) -> Vec<u8> {
        let mut file = FILE.to_vec();
        self.write(&mut file);
        file
    }
}

const RFC_BASE: &[u8] = b"abcdefghijklmnop";
const RFC_RESULT: &[u8] = b"abcdwxyzefghefghefghefghzzzz";
/// Python: `zlib.adler32(RFC_RESULT)`.
const RFC_ADLER32: u32 = 0xa7fc_0bbd;

/// COPY 4 at 0, ADD 4, COPY 4 at 4, COPY 12 at 24, RUN 4.
fn rfc_window() -> Window<'static> {
    Window {
        segment: Some((1, 16, 0)),
        len: 28,
        checksum: Some(RFC_ADLER32),
        data: b"wxyzz",
        codes: &[20, 5, 20, 28, 0, 4],
        addresses: &[0, 4, 24],
    }
}

fn run(base: &[u8], patch: &[u8]) -> Result<Vec<u8>, PatchError> {
    apply(PatchFormat::Vcdiff, base, patch)
}

#[test]
fn the_worked_example_of_the_rfc() {
    let mut window = rfc_window();
    let file = window.file();
    assert_eq!(detect(&file), Some(PatchFormat::Vcdiff));
    assert_eq!(
        apply_reporting(PatchFormat::Vcdiff, RFC_BASE, &file),
        Ok(Applied {
            bytes: RFC_RESULT.to_vec(),
            checked: true
        })
    );
    window.checksum = None;
    let applied = apply_reporting(PatchFormat::Vcdiff, RFC_BASE, &window.file()).unwrap();
    assert_eq!(applied.bytes, RFC_RESULT);
    assert!(!applied.checked);
}

#[test]
fn a_wrong_base_fails_the_checksum_or_the_size() {
    let file = rfc_window().file();
    assert_eq!(
        run(b"Abcdefghijklmnop", &file),
        Err(PatchError::Adler32Mismatch(HashSubject::Result))
    );
    assert_eq!(run(b"abcdefgh", &file), Err(PatchError::SizeMismatch));
}

#[test]
fn an_application_header_is_skipped() {
    let mut file = rfc_window().file();
    file[4] = 4;
    file.splice(5..5, *b"\x03a/b");
    assert_eq!(run(RFC_BASE, &file).unwrap(), RFC_RESULT);
}

#[test]
fn a_window_may_copy_from_the_output_of_earlier_ones() {
    let mut file = rfc_window().file();
    // COPY 4 at address 0 of a segment that starts at output offset 4.
    Window {
        segment: Some((2, 8, 4)),
        len: 4,
        checksum: None,
        data: b"",
        codes: &[20],
        addresses: &[0],
    }
    .write(&mut file);
    let applied = apply_reporting(PatchFormat::Vcdiff, RFC_BASE, &file).unwrap();
    assert_eq!(applied.bytes, [RFC_RESULT, b"wxyz"].concat());
    assert!(!applied.checked, "one window has no checksum");
}

#[test]
fn every_address_mode_finds_its_address() {
    let base: Vec<u8> = (0..=255).collect();
    let window = Window {
        segment: Some((1, 256, 0)),
        len: 20,
        checksum: None,
        data: b"",
        // COPY 4 in the modes SELF, HERE, near 0, near 1 and same 0.
        codes: &[20, 36, 52, 68, 116],
        // 10; 260 - 160 = 100; 10 + 5 = 15; 100 + 1 = 101; the address 15.
        addresses: &[10, 0x81, 0x20, 5, 1, 15],
    };
    let expected: Vec<u8> = [10u8, 100, 15, 101, 15]
        .into_iter()
        .flat_map(|first| first..first + 4)
        .collect();
    assert_eq!(run(&base, &window.file()).unwrap(), expected);
}

/// The generator that made the base of `XDELTA`.
fn noise(len: usize) -> Vec<u8> {
    let mut state = 0x1234_5678u32;
    (0..len)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state.to_le_bytes()[0]
        })
        .collect()
}

/// `xdelta3 -e -W 16384 -A= -s base result`: two windows whose sections are
/// all compressed with LZMA, so the second goes on with the streams of the
/// first.
const XDELTA: &str = "\
d6c3c400010205f53a008271818000074d8110810799de012350fd377a585a000000ff12d941020021010c0000008f98\
419ce0004f002d5d0038184aeec52f99827f1b969151a97fada9cf6a1db931d2e87e778394fd9238fab9cc6de90764b4\
5f9261a2b0008467fd377a585a000000ff12d941020021010c0000008f98419ce00266006f5d000997804f13bb4cc54a\
727db2a11c7273d2c4883d66d03a2692cded24f4be94cd0867f01b96544416207ab73657b71f8a3ff9dc754c41f7df24\
e7815d9c60f92d61443ab531a8053fbdc142bb2fff05c90cd1ecd524e56cab4c39326be121646bd579270114d66322e3\
1a5d728dee008352fd377a585a000000ff12d941020021010c0000008f98419ce001d100665d000000621a7418b60969\
e4a0f69c5334195723d9884fca7acf2d136a6b4b6ecdfade978f7a391862d5f78fe1ae616bc747c9d6674b1cca754e0f\
74fbeca2bfcd7d19f74847063f18d6a087c48db1a0d964f1c108d420a9263e400c315d12ad051461016101e600059977\
f53a639c20071e271479938f9346800045001700a992a560472b1b38a816bee85d8c4297eabef0b3d563328106800085\
001f000c63d8ade672d0768b3b8d838316e237efa7bf15974d095feb0f032494f5d859800058000d00001bd9ad1afc12\
e7c5a9100a0c";

#[test]
fn a_file_of_the_xdelta_tool_with_lzma_sections() {
    let base = noise(20_000);
    let mut result = Vec::new();
    for (block, bytes) in base.chunks(100).enumerate() {
        result.extend(&bytes[..90]);
        result.extend(format!("patched text {:05};", block * 100).bytes());
    }
    result.truncate(20_000);
    let patch: Vec<u8> = (0..XDELTA.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&XDELTA[at..at + 2], 16).unwrap())
        .collect();
    let applied = apply_reporting(PatchFormat::Vcdiff, &base, &patch).unwrap();
    assert!(applied.checked);
    assert!(applied.bytes == result, "the result differs");

    // Every cut is refused, except the one between the windows.
    let first = apply(PatchFormat::Vcdiff, &base, &patch[..381]).unwrap();
    assert_eq!(first, result[..16_384]);
    for end in (0..patch.len()).filter(|end| *end != 381) {
        assert!(run(&base, &patch[..end]).is_err(), "cut at {end}");
    }
    for at in 0..patch.len() {
        let mut damaged = patch.clone();
        damaged[at] ^= 0x10;
        // A checksum covers each window: no damage gives another result.
        if let Ok(output) = run(&base, &damaged) {
            assert!(output == result, "damage at {at}");
        }
    }
}

#[test]
fn what_is_not_supported_is_named() {
    let mut file = rfc_window().file();
    file[4] = 2;
    assert!(matches!(
        run(RFC_BASE, &file),
        Err(PatchError::Unsupported(_))
    ));
    // Compressor 1 in the header is harmless until a section uses it.
    let mut file = rfc_window().file();
    file[4] = 1;
    file.insert(5, 1);
    assert_eq!(run(RFC_BASE, &file).unwrap(), RFC_RESULT);
    // Header 6, window indicator, segment 2, length 1, output length 1.
    file[11] = 1;
    assert!(matches!(
        run(RFC_BASE, &file),
        Err(PatchError::Unsupported(_))
    ));
}

#[test]
fn malformed_windows_are_refused() {
    let valid = rfc_window;
    for (name, window) in [
        (
            "both segment bits",
            Window {
                segment: Some((3, 16, 0)),
                ..valid()
            },
        ),
        (
            "unknown window bit",
            Window {
                segment: Some((9, 16, 0)),
                ..valid()
            },
        ),
        (
            "segment of no output",
            Window {
                segment: Some((2, 16, 0)),
                ..valid()
            },
        ),
        ("window too short", Window { len: 27, ..valid() }),
        ("window too long", Window { len: 29, ..valid() }),
        (
            "data left over",
            Window {
                data: b"wxyzz!",
                ..valid()
            },
        ),
        (
            "address left over",
            Window {
                addresses: &[0, 4, 24, 0],
                ..valid()
            },
        ),
        (
            "address ahead",
            Window {
                addresses: &[0, 4, 28],
                ..valid()
            },
        ),
        (
            "copy over the segment's end",
            Window {
                addresses: &[0, 14, 24],
                ..valid()
            },
        ),
    ] {
        assert!(run(RFC_BASE, &window.file()).is_err(), "{name}");
    }
    assert_eq!(run(RFC_BASE, &FILE), Err(PatchError::Truncated));
    let huge = Window {
        len: MAX_OUTPUT_BYTES + 1,
        ..valid()
    };
    assert_eq!(run(RFC_BASE, &huge.file()), Err(PatchError::OutputTooLarge));
}
