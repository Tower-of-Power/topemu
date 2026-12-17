// SPDX-License-Identifier: MPL-2.0
//! Neo Geo cartridge oracle qualification (I-NG-ORACLE0, issue #831).
//!
//! This is the test harness for the pinned MAME oracle and the qualification
//! note of what it can and cannot tell us. It reads the committed manifest
//! `testroms/neogeo/oracle.manifest`. The region dumps and traces behind the
//! manifest are private and never enter the repository. With
//! `TOP_CORPUS_DIR` set the harness also re-hashes them.
//!
//! # Used in
//!
//! Every M-NG cut that wants an oracle verdict: the cartridge importer
//! (I-NG-PREP1, S-NG-CART), the protection transforms (S-NG-PROT, whole-region
//! hashes), the 68000 and Z80 cores (instruction traces) and the board bring-up.
//! The procedure lives in `tools/neogeo_oracle.py` and `tools/neogeo_oracle.lua`.
//!
//! # Overview
//!
//! The oracle is MAME. MAME-for-ai (commit `38d342ae`) is its headless MCP
//! wrapper. Its tools read a CPU's bus, registers and breakpoints, but it has no
//! region read, no trace and no way to pass `-hashpath` or `-bios`. The harness
//! therefore drives MAME directly with a Lua script of our own and uses the
//! same headless options as MAME-for-ai. Geolith is a playback oracle only:
//! it runs `.neo` files that `TopEmu` exports, so it shows that bytes play and
//! never that a transform decrypts them (S-NG-PROT quirk 22).
//!
//! # Pinned build and options
//!
//! ```text
//! mame 0.289 (mame0289-dirty), Arch Linux package mame 0.289-1
//! binary SHA-256 ee1c59ba..094dba (full value in the manifest)
//! -debug -debugger none -video none -sound none -nothrottle -skip_gameinfo
//! -seconds_to_run 600 -autoboot_delay 0 -autoboot_script tools/neogeo_oracle.lua
//! -hashpath <our own software list "neogeo">  -rompath <BIOS dir>;<set dir>
//! boards: `neogeo` with `-bios euro` (MVS), `aes` with `-bios asia`
//! ```
//!
//! The synthetic cartridge is loaded through a software list written for it
//! (`tools/neogeo_oracle.py`), not through a set in the arcade tree. Regions are
//! the six files of `testroms/neogeo`.
//!
//! # What the oracle exposes (measured)
//!
//! 1. **Whole regions.** MAME's Lua `memory.regions` holds every cartridge region
//!    under the slot tag: `:cslot1:maincpu` (P), `:cslot1:fixed` (S),
//!    `:cslot1:audiocpu` (M1), `:cslot1:ymsnd:adpcma` (V-A),
//!    `:cslot1:ymsnd:adpcmb` (V-B) and `:cslot1:sprites` (C). Real sets, such as
//!    the control below, use the same tags. The machine's own `:maincpu`,
//!    `:fixed`, `:audiocpu` and `:sprites` hold the system, not the cartridge
//!    (`:maincpu` read as `$FF` throughout). A readback through a CPU bus is not
//!    enough, see 5.
//! 2. **Read point.** The harness reads at emulated time `0.000`, with the
//!    debugger stopped and the 68000 not yet executed. A second dump after the
//!    traces is byte for byte equal, so no region changes at run time for this
//!    cartridge. Driver-side transforms ran before that point: for the control
//!    (see 4) the P region differs from its members at once.
//! 3. **Byte order and length.** `read_u8` over a region returns bytes in
//!    address order. P is declared 16 bits wide, big endian, and its dump equals
//!    the fixture P file. A P member stored word swapped and loaded with the
//!    swap flag gives the same P hash (`synthetic-mvs-wordswap`), so the region
//!    is normalized big-endian P (S-NG-CART layout quirk 4). The other five are
//!    8-bit regions: bytes in member order. Lengths equal the data-area sizes
//!    the software list declares, with no padding added by the loader. For
//!    real sets the region keeps its declared length (control: P 6 MiB, S
//!    128 KiB, V-A 16 MiB, C 64 MiB), V-B is an absent region when the list has
//!    no ADPCM-B area (layout quirk 11), and the M1 region is `0x50000` bytes
//!    for a `0x20000` byte member, so a compare must take M1 at the member
//!    length (layout quirk 10).
//! 4. **Post-transform control.** `kof98` (P member scrambled at load, S-NG-PROT
//!    T9) loads P as 6 MiB. Its region does not equal its members after a
//!    word swap: the first difference is at `0x802` (the first 2 KiB are
//!    untouched, as the spec says) and MiB 0 to 4 differ while MiB 5 is equal.
//!    That is the shape the T9 text predicts. The control proves that a region
//!    read sees the bytes after the transform. It does not validate any
//!    transform: no `TopEmu` code ran against it, and only the hash of one title
//!    is recorded (confidence: one title, structure only).
//! 5. **Bus views and their limits.** The 68000 fixed window equals P from
//!    `$80`. Its first `$80` bytes are the BIOS vectors, not P (S-NG-SYS system
//!    latch). The Z80 bus at time zero shows the BIOS sound ROM on the MVS
//!    board and the cartridge M1 on the AES board (S-NG-SYS quirk 12). The
//!    ADPCM-A and B buses show V-A and V-B from address 0. Reads of the 68000
//!    window beyond the loaded P are not repeatable when the software list
//!    declares only the P data: two exploratory runs of a 128 KiB P area (not in
//!    the manifest) disagreed on part of the bytes past it. The harness cap is
//!    the P length. In an exploratory run with the same file in a declared
//!    1 MiB area, the region past the data read as zero, the window equalled
//!    the region from `$80` and two runs agreed (U-2418). A fixture that wants
//!    that answer must declare the full area.
//! 6. **Traces.** The debugger `trace` command with the `noloop` flag logs one
//!    line per instruction before it executes, and `step #N` (a leading `#`
//!    means decimal) stops after exactly N instructions. The harness starts the
//!    68000 trace at reset and logs 20,000 instructions. Line `n + 1` is the
//!    state after instruction `n` retired. The Z80 trace is started when the
//!    68000 stops, after `focus :audiocpu` and one poll, and logs 5,000
//!    instructions. A Z80 trace set while the 68000 is the stepped CPU logs
//!    nothing, so the Z80 window does not start at the Z80's first fetch.
//!    Two runs of the same command give identical traces, regions and buses.
//! 7. **Clock.** The `clocks` lines of the manifest, taken from `mame -listxml`,
//!    show the same 68000, Z80 and YM2610 clocks and the same pixel clock for
//!    `neogeo` and `aes`, that is one master clock for both boards. U-2478 covers what the AES crystal is.
//!    Whether the instruction timing inside a frame matches hardware is not
//!    measured here.
//!
//! # The synthetic cartridge does not boot on the BIOS
//!
//! 8. The oracle runs the cartridge and the BIOS executes, but neither the MVS
//!    BIOS (`euro`) nor the AES BIOS (`asia`) hands control to the cartridge in
//!    60 emulated seconds (the `boot` lines). The control, `kof98`, reaches its
//!    first entry at `$122` after 4.73 s with the same probe. An exploratory
//!    read watch (not in the manifest) showed the BIOS reading the header bytes
//!    `$100..$106`, then `$182` and `$184`, and, when the pointer at `$182` was
//!    pointed into P, one read at that address, and no start. The fixture
//!    carries the `NEO-GEO` tag and the entry jumps but fills `$182` with `$FF`.
//!    So the cartridge program, the mailbox and the Z80 handshake were never
//!    exercised and U-2415 stays open. What the BIOS requires of the header
//!    is U-2449. An attempt to force the 68000 into the cartridge at the
//!    crosshatch screen did not run cartridge code either and is not used.
//!    Confidence: one board, one BIOS version per board.
//!
//! # Known unknowns
//!
//! - U-2415: fixture register assumptions, still unqualified (8).
//! - U-2418: P past the loaded data, which the oracle shows only with a full
//!   declared area (5).
//! - U-2449: what the BIOS requires of a cartridge header (8).
//!
//! # References
//!
//! 1. MAME 0.289 as installed (see the manifest), used as a black box through
//!    its Lua and debugger-command interface. No source was read for this
//!    entry. Confidence: observed on this build only.
//! 2. MAME-for-ai `38d342ae`, `src/mame_for_ai/daemon.py` (the tool list) and
//!    its skills `mame-emulator`, `mame-debug` and `mame-arcade-crypto`.
//! 3. `testroms/neogeo/README.md` (fixture), `crates/top-content/src/neogeo/prepared.rs`
//!    (container), `crates/top-content/src/firmware/neogeo.rs` (BIOS identity).

use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

const REGIONS: [&str; 6] = ["P", "S", "M1", "VA", "VB", "C"];

fn repo_file(relative: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(relative)
}

fn hex(bytes: &[u8]) -> String {
    let mut out = String::new();
    for b in bytes {
        write!(out, "{b:02x}").unwrap();
    }
    out
}

fn sha256_hex(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

/// One manifest line: its kind, its words, and its `key=value` fields.
struct Line {
    kind: String,
    words: Vec<String>,
    fields: BTreeMap<String, String>,
}

fn parse(text: &str) -> Vec<Line> {
    text.lines()
        .filter(|l| !l.is_empty())
        .map(|l| {
            let mut parts = l.split_whitespace();
            let kind = parts.next().unwrap().to_string();
            let mut words = Vec::new();
            let mut fields = BTreeMap::new();
            for part in parts {
                match part.split_once('=') {
                    Some((k, v)) => {
                        fields.insert(k.to_string(), v.to_string());
                    }
                    None => words.push(part.to_string()),
                }
            }
            Line {
                kind,
                words,
                fields,
            }
        })
        .collect()
}

fn manifest() -> Vec<Line> {
    parse(&std::fs::read_to_string(repo_file("testroms/neogeo/oracle.manifest")).unwrap())
}

/// The region hashes and lengths of the committed fixture manifest.
fn fixture() -> BTreeMap<String, (usize, String)> {
    let text = std::fs::read_to_string(repo_file("testroms/neogeo/expected.manifest")).unwrap();
    let mut map = BTreeMap::new();
    for line in text.lines() {
        let mut p = line.split_whitespace();
        if let (Some(name), Some(len), Some(hash), None) = (p.next(), p.next(), p.next(), p.next())
            && REGIONS.contains(&name)
        {
            map.insert(name.to_string(), (len.parse().unwrap(), hash.to_string()));
        }
    }
    map
}

fn runs_with_regions(lines: &[Line]) -> Vec<String> {
    let names: std::collections::BTreeSet<String> = lines
        .iter()
        .filter(|l| l.kind == "region")
        .map(|l| l.words[0].clone())
        .collect();
    names.into_iter().collect()
}

#[test]
fn every_synthetic_run_saw_exactly_the_fixture_regions() {
    let lines = manifest();
    let fixture = fixture();
    assert_eq!(fixture.len(), 6, "expected.manifest lists six regions");
    let runs = runs_with_regions(&lines);
    assert!(
        runs.len() >= 3,
        "MVS, word-swapped MVS and AES runs: {runs:?}"
    );
    for run in &runs {
        for name in REGIONS {
            let line = lines
                .iter()
                .find(|l| l.kind == "region" && l.words[0] == *run && l.words[1] == name)
                .unwrap_or_else(|| panic!("{run} lacks region {name}"));
            assert!(!line.fields.contains_key("absent"), "{run} {name} absent");
            let (length, hash) = &fixture[name];
            assert_eq!(line.fields["length"], length.to_string(), "{run} {name}");
            assert_eq!(&line.fields["sha256"], hash, "{run} {name}");
            assert_eq!(line.fields["matches-fixture"], "yes", "{run} {name}");
            assert_eq!(line.fields["unchanged-at-end"], "yes", "{run} {name}");
        }
    }
}

#[test]
fn p_is_normalized_big_endian_and_the_other_regions_are_bytes() {
    let lines = manifest();
    for line in lines
        .iter()
        .filter(|l| l.kind == "region" && !l.fields.contains_key("absent"))
    {
        match line.words[1].as_str() {
            "P" => {
                assert_eq!(line.fields["width"], "16");
                assert_eq!(line.fields["order"], "big-endian");
            }
            _ => assert_eq!(line.fields["width"], "8"),
        }
    }
    // A word-swapped member loaded with the swap flag gives the same P hash.
    let hash = |run: &str| {
        lines
            .iter()
            .find(|l| l.kind == "region" && l.words[0] == run && l.words[1] == "P")
            .map(|l| l.fields["sha256"].clone())
    };
    assert_eq!(hash("synthetic-mvs"), hash("synthetic-mvs-wordswap"));
    assert!(hash("synthetic-mvs").is_some());
}

#[test]
fn traces_have_the_requested_length_and_repeat() {
    let lines = manifest();
    let traces: Vec<_> = lines.iter().filter(|l| l.kind == "trace").collect();
    assert!(traces.len() >= 4, "m68k and z80 for MVS and AES");
    for t in traces {
        let expected = match t.words[1].as_str() {
            "m68k" => "20000",
            "z80" => "5000",
            other => panic!("unexpected trace CPU {other}"),
        };
        assert_eq!(t.fields["requested"], expected, "{}", t.words[0]);
        assert_eq!(t.fields["instructions"], expected, "{}", t.words[0]);
        assert_eq!(t.fields["file-sha256"].len(), 64);
    }
    assert!(
        lines
            .iter()
            .any(|l| l.kind == "repeat" && l.fields["identical"] == "yes"),
        "the capture must repeat byte for byte"
    );
}

#[test]
fn the_boot_probe_can_say_reached_and_the_synthetic_result_is_recorded() {
    let lines = manifest();
    let boot = |name: &str| {
        lines
            .iter()
            .find(|l| l.kind == "boot" && l.words[0] == name)
            .unwrap_or_else(|| panic!("no boot line for {name}"))
            .fields["result"]
            .clone()
    };
    // The probe must be able to say "reached": a real game does. The synthetic
    // result is recorded as data (U-2449); this test does not pin it.
    assert_eq!(boot("control-kof98"), "reached");
    for run in ["synthetic-mvs", "synthetic-aes"] {
        // Recorded as data, not pinned: I-NG-ORACLE1 flips it.
        assert!(matches!(boot(run).as_str(), "reached" | "not-reached"));
    }
}

#[test]
fn both_boards_have_declared_clocks() {
    let lines = manifest();
    let clock = |system: &str| {
        lines
            .iter()
            .find(|l| l.kind == "clocks" && l.words[0] == system)
            .unwrap_or_else(|| panic!("no clocks line for {system}"))
            .fields
            .clone()
    };
    assert_eq!(clock("neogeo"), clock("aes"));
    assert_eq!(clock("aes")["maincpu"], "12000000");
    assert_eq!(clock("aes")["audiocpu"], "4000000");
}

#[test]
fn the_control_shows_the_region_is_post_transform() {
    let lines = manifest();
    let control = lines
        .iter()
        .find(|l| l.kind == "control" && l.words.get(1).map(String::as_str) == Some("P"))
        .expect("a control line for P");
    assert_eq!(control.fields["differs-from-members"], "yes");
    assert_eq!(control.fields["length"], (6 * 1024 * 1024).to_string());
    assert_ne!(
        control.fields["region-sha256"],
        control.fields["members-word-swapped-sha256"]
    );
}

#[test]
fn the_manifest_holds_hashes_and_no_bytes() {
    let text = std::fs::read_to_string(repo_file("testroms/neogeo/oracle.manifest")).unwrap();
    assert!(text.starts_with("topemu-neogeo-oracle 1\n"));
    for line in text.lines() {
        assert!(
            line.len() < 1000,
            "line too long for a hash manifest: {line}"
        );
        assert!(!line.contains("/home/"), "no local path in a manifest");
    }
}

/// With the private corpus available, re-hash the dumps and traces and compare
/// them with the manifest. Skipped when `TOP_CORPUS_DIR` is not set.
#[test]
fn private_dumps_match_the_manifest_when_present() {
    let Some(corpus) = std::env::var_os("TOP_CORPUS_DIR") else {
        return;
    };
    let root = Path::new(&corpus).join("neogeo-oracle/mame-0289");
    if !root.is_dir() {
        return;
    }
    let lines = manifest();
    for line in lines
        .iter()
        .filter(|l| l.kind == "region" && !l.fields.contains_key("absent"))
    {
        let run = &line.words[0];
        let tag = line.fields["tag"].trim_start_matches(':').replace(':', "_");
        let path = root
            .join(run)
            .join("regions.start")
            .join(format!("{tag}.bin"));
        let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        assert_eq!(
            bytes.len().to_string(),
            line.fields["length"],
            "{run} {tag}"
        );
        assert_eq!(sha256_hex(&bytes), line.fields["sha256"], "{run} {tag}");
    }
    for line in lines.iter().filter(|l| l.kind == "bus") {
        let path = root
            .join(&line.words[0])
            .join("bus")
            .join(format!("{}.bin", line.words[1]));
        let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        assert_eq!(
            bytes.len().to_string(),
            line.fields["length"],
            "{}",
            path.display()
        );
        assert_eq!(
            sha256_hex(&bytes),
            line.fields["sha256"],
            "{}",
            path.display()
        );
    }
    for line in lines.iter().filter(|l| l.kind == "trace") {
        let path = root
            .join(&line.words[0])
            .join(format!("{}.trace", line.words[1]));
        let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        assert_eq!(
            sha256_hex(&bytes),
            line.fields["file-sha256"],
            "{}",
            path.display()
        );
    }
}
