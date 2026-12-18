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
//! # The synthetic cartridge boots on both BIOS images
//!
//! 8. **Acceptance.** Both BIOS images check the `NEO-GEO` tag at `$100`,
//!    read the pointer at `$182` (it must be even) and compare 122 bytes there
//!    with a block held in the BIOS's own ROM. That block is vendor material
//!    and is not in this repository. The fixture holds a zero-filled hole of
//!    that size at P `$10000` (above the first 64 KiB, so the stage 2 word sum
//!    is the same with or without the fill). `tools/neogeo_oracle.py` first runs
//!    a probe with the hole empty: it taps the pointer target, takes the BIOS
//!    ROM address the same comparing instruction reads next, and reads the block
//!    from the BIOS bus into its private work directory. It then boots a private
//!    copy of the fixture with the hole filled. The `fill` lines record that
//!    this happened and that the block equals the SHA-1 the harness guards; the
//!    block itself is never printed or kept. The committed P image, its hash and
//!    `expected.manifest` do not depend on a BIOS revision. Any other harness
//!    that boots this fixture on a real BIOS copy must do the same.
//! 9. **Interrupt vector and AES table.** The BIOS calls the entry `$122` from
//!    its vertical-blank interrupt, so vector 25 of the cartridge table is the
//!    BIOS entry `$C00438`; with every vector set to the cartridge's `fault`
//!    the first interrupt lands there before the program starts. The AES BIOS
//!    also copies a settings block through a table of three pointers at `$116`
//!    (Japan, USA, Europe) and restarts forever when they are `$FF`. The
//!    fixture's own 64-byte block satisfies it.
//! 10. **Result.** With the hole filled, both boards reach `$122` (`boot` lines
//!     `reached`: 4.731 s on the MVS board, 0.085 s on the AES board), and after
//!     five emulated seconds the mailbox reads magic `TNGC`, version 1, stage 4,
//!     status 1, replies `$5B` and `$58` (`mailbox` lines). The `cart-trace`
//!     lines pin, by hash, the first 20,000 instructions of the cartridge's own
//!     code on each board (the state before each instruction, starting at its
//!     `start` routine); the MVS capture repeats byte for byte
//!     (`repeat synthetic-mvs-cart`). Each run uses a fresh MAME home directory:
//!     a second boot on the same backup RAM takes another path and another time.
//!     The 20,000 instructions end inside the stage 2 loop; the mailbox shows
//!     the end state. Confidence: two boards, one BIOS version per board; the
//!     block compare was seen on every BIOS image of the maintainer's pool.
//!
//! 11. **Graphics fetch comparison (I-NG-LSPC2, #877).** The oracle pins the
//!     SHA-256 of the S and C regions it held. A test rebuilds both from the
//!     fixture's own formulas (`testroms/neogeo/mkregions.py`), requires the two
//!     hashes to equal the oracle's, and then reads every tile through the
//!     cartridge fetch adapter. The expected pens come from a decode written
//!     from the specification tables (LSPC §3 and §9.3) in the test, never from
//!     the adapter. The oracle records no pixels, so what the comparison proves is
//!     that the adapter reads the bytes MAME held, in the documented order and
//!     with the documented mirror. Confidence: one fixture, bytes and order only.
//!
//! # ADPCM-B tone (I-NG-OPNB2)
//!
//! 12. **The YM2610 ADPCM-B voice.** The variant `synthetic-adpcmb-v1`
//!     (`testroms/neogeo/expected-adpcmb.manifest`: the same P, S, V-A and C, an
//!     M1 whose command 2 plays one ADPCM-B block, and a V-B whose first block is
//!     a triangle tone) boots on the MVS board like the base fixture (stage 4,
//!     status 1). MAME's `-wavwrite` records its mixed output, also with
//!     `-sound none` (SDL needs its dummy drivers on a machine without a display).
//!     `tools/neogeo_adpcm_b.py` is an independent model of the OPNB header section
//!     8.3. Slid over the wave of the burst, the resampled model correlates at
//!     0.999999 and MAME's gain on it is 0.9798, which is MAME's 0.98 for the YM2610
//!     (OPNB 8.6). So the nibble decode, the step law, the phase carry, the
//!     interpolation and the level scale agree with MAME for this block. They differ
//!     as the OPNB 8.4 table predicts at the end: MAME holds the last level
//!     (here -1,999) where the contract returns to zero. The `oracle-adpcm-b.manifest`
//!     also pins the model's frames by SHA-256, and `top-opnb` pins the same
//!     frames by XXH64 (`adpcm_b_tests.rs`). The AES board was not run for it (the maintainer's
//!     pool on the oracle machine has no `aes.zip`). Confidence: one block, one
//!     board, one MAME build.
//!
//! # Known unknowns
//!
//! - U-2470 to U-2474: which end, flag and latch rules ADPCM-B follows on a real
//!   board; the oracle fixes the shared decode and not those (12).
//! - U-2415: fixture register assumptions; narrowed, the palette and LSPC writes
//!   of stage 3 are not read back (10).
//! - U-2418: P past the loaded data, which the oracle shows only with a full
//!   declared area (5).
//! - U-2449: what the BIOS requires of a cartridge header; settled for this
//!   fixture, the block stays BIOS-supplied (8, 9).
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
    // A real game reaches its first entry, and so does the synthetic
    // cartridge once the BIOS-supplied block is in its hole (U-2449).
    assert_eq!(boot("control-kof98"), "reached");
    for run in ["synthetic-mvs", "synthetic-aes"] {
        assert_eq!(boot(run), "reached", "{run}");
    }
}

#[test]
fn the_cartridge_program_reaches_the_mailbox_on_both_boards() {
    let lines = manifest();
    for run in ["synthetic-mvs", "synthetic-aes"] {
        let mailbox = lines
            .iter()
            .find(|l| l.kind == "mailbox" && l.words[0] == run)
            .unwrap_or_else(|| panic!("no mailbox line for {run}"));
        // TNGC, layout version 1, last stage 4, status 1 (pass), no failure
        // detail, and the Z80 replies of both commands (command xor $5A).
        assert_eq!(mailbox.fields["magic"], "544e4743", "{run}");
        assert_eq!(mailbox.fields["version"], "1", "{run}");
        assert_eq!(mailbox.fields["stage"], "4", "{run}");
        assert_eq!(mailbox.fields["status"], "1", "{run}");
        assert_eq!(mailbox.fields["detail"], "0", "{run}");
        assert_eq!(mailbox.fields["reply"], "5b", "{run}");
        assert_eq!(mailbox.fields["reply2"], "58", "{run}");
        let trace = lines
            .iter()
            .find(|l| l.kind == "cart-trace" && l.words[0] == run)
            .unwrap_or_else(|| panic!("no cartridge trace for {run}"));
        assert_eq!(trace.fields["requested"], "20000", "{run}");
        assert_eq!(trace.fields["instructions"], "20000", "{run}");
        assert_eq!(trace.fields["file-sha256"].len(), 64, "{run}");
    }
    // Both boards ran the same program over the same P sum.
    let psum = |run: &str| {
        lines
            .iter()
            .find(|l| l.kind == "mailbox" && l.words[0] == run)
            .unwrap()
            .fields["psum"]
            .clone()
    };
    assert_eq!(psum("synthetic-mvs"), psum("synthetic-aes"));
    assert!(
        lines.iter().any(|l| l.kind == "repeat"
            && l.words[0] == "synthetic-mvs-cart"
            && l.fields["identical"] == "yes"),
        "the cartridge trace must repeat byte for byte"
    );
}

#[test]
fn the_bios_block_is_filled_at_run_time_and_recorded_without_bytes() {
    let lines = manifest();
    for run in ["synthetic-mvs", "synthetic-aes"] {
        let fill = lines
            .iter()
            .find(|l| l.kind == "fill" && l.words[0] == run)
            .unwrap_or_else(|| panic!("no fill line for {run}"));
        assert_eq!(fill.fields["hole"], "010000", "{run}");
        assert_eq!(fill.fields["length"], "122", "{run}");
        assert_eq!(fill.fields["source"], "bios-run-time", "{run}");
        assert_eq!(fill.fields["bios-address-even"], "yes", "{run}");
        assert_eq!(fill.fields["block-sha1-matches-known"], "yes", "{run}");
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
    for line in lines.iter().filter(|l| l.kind == "cart-trace") {
        let path = root.join(&line.words[0]).join("cart.trace");
        let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        assert_eq!(
            sha256_hex(&bytes),
            line.fields["file-sha256"],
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

fn adpcm_manifest() -> Vec<Line> {
    parse(&std::fs::read_to_string(repo_file("testroms/neogeo/oracle-adpcm-b.manifest")).unwrap())
}

/// I-NG-OPNB2: the ADPCM-B variant of the fixture and what MAME rendered for it.
#[test]
fn the_adpcm_b_tone_run_matches_the_model_and_the_variant_fixture() {
    let lines = adpcm_manifest();
    let find = |kind: &str| {
        lines
            .iter()
            .find(|l| l.kind == kind)
            .unwrap_or_else(|| panic!("no {kind} line"))
    };
    // The run used exactly the committed variant.
    let text =
        std::fs::read_to_string(repo_file("testroms/neogeo/expected-adpcmb.manifest")).unwrap();
    let mut variant = BTreeMap::new();
    for line in text.lines() {
        let mut p = line.split_whitespace();
        if let (Some(name), Some(_), Some(hash), None) = (p.next(), p.next(), p.next(), p.next())
            && REGIONS.contains(&name)
        {
            variant.insert(name.to_string(), hash.to_string());
        }
    }
    assert_eq!(variant.len(), 6);
    assert_eq!(find("fixture").fields["recipe"], "synthetic-adpcmb-v1");
    for (name, hash) in &variant {
        assert_eq!(find("fixture").fields[name], *hash, "{name}");
    }
    // The base fixture keeps its identity: only M1 and V-B differ.
    let base = fixture();
    for name in ["P", "S", "VA", "C"] {
        assert_eq!(
            base[name].1, variant[name],
            "{name} is shared with the base"
        );
    }
    for name in ["M1", "VB"] {
        assert_ne!(base[name].1, variant[name], "{name} is the variant's own");
    }
    let boot = find("boot");
    assert_eq!(boot.fields["result"], "reached");
    assert_eq!(boot.fields["mailbox-status"], "1");
    assert_eq!(boot.fields["stage"], "4");
    let fit = find("fit");
    let correlation: f64 = fit.fields["correlation"].parse().unwrap();
    let gain: f64 = fit.fields["gain"].parse().unwrap();
    assert!(correlation >= 0.9999, "{correlation}");
    assert!((0.97..=0.99).contains(&gain), "{gain}");
    assert_eq!(find("repeat").fields["identical"], "yes");
    let wave = lines
        .iter()
        .find(|l| l.kind == "wave" && l.fields.contains_key("silent-before"))
        .unwrap();
    assert_eq!(wave.fields["silent-before"], "yes");
    // The tail is the documented divergence: MAME holds a level, the contract is zero.
    assert_eq!(find("tail").fields["model-after-end"], "0");
    assert!(
        find("tail").fields["wave-holds-level"]
            .parse::<i32>()
            .unwrap()
            != 0
    );
    // The model's frames, the ones `top-opnb` pins by XXH64.
    assert_eq!(
        find("model").fields["sha256"],
        "1f646545d264a91d0a458a2d35946a63dc25de0e1349f8af6f4d7dda7ea9d479"
    );
}

/// The S region of the synthetic cartridge: tile 0 blank, tile 1 solid pen 1,
/// the rest a position-dependent pattern. The formula is the one in
/// `testroms/neogeo/mkregions.py`.
fn synthetic_s() -> Vec<u8> {
    let mut rom = vec![0u8; 32 * 1024];
    for tile in 1..rom.len() / 32 {
        for i in 0..32 {
            rom[tile * 32 + i] = if tile == 1 {
                0x11
            } else {
                u8::try_from((tile * 5 + i * 3) & 0xff).unwrap()
            };
        }
    }
    rom
}

/// The C region of the synthetic cartridge, the layout-agnostic pattern.
fn synthetic_c() -> Vec<u8> {
    (0..128 * 1024usize)
        .map(|i| u8::try_from((i * 11 + 3) & 0xff).unwrap())
        .collect()
}

/// A fix pen decoded from LSPC §3: the four pairs of a tile row come from
/// offsets `$10+r`, `$18+r`, `$00+r` and `$08+r`, low nibble first.
fn reference_fix_pen(s: &[u8], tile: usize, row: usize, col: usize) -> u16 {
    let base = [0x10, 0x18, 0x00, 0x08][col / 2];
    let byte = s[(tile * 32 + base + row) % s.len()];
    u16::from(if col.is_multiple_of(2) {
        byte & 15
    } else {
        byte >> 4
    })
}

/// A sprite pen decoded from the §9.3 table: the right half (pixels 8 to 15)
/// is the first 64 bytes of the tile and the left half the second 64, four
/// bytes per row feed pen bits 0, 2, 1 and 3 in that order, bit 0 of a byte is
/// the left-most pixel of its half.
fn reference_sprite_pen(c: &[u8], tile: usize, row: usize, col: usize) -> u16 {
    let half = if col >= 8 { 0 } else { 0x40 };
    let at = (tile * 128 + half + row * 4) % c.len();
    let pen_bit_of_byte = [0, 2, 1, 3];
    let mut pen = 0;
    for (k, &bit) in pen_bit_of_byte.iter().enumerate() {
        pen |= u16::from((c[at + k] >> (col % 8)) & 1) << bit;
    }
    pen
}

#[test]
fn the_fetch_adapter_reads_the_regions_the_oracle_held() {
    use top_core::neogeo::{Fetch, FixBank, fetch::CartridgeFetch};
    let (s, c) = (synthetic_s(), synthetic_c());
    // The bytes below are the bytes MAME held, on every synthetic run.
    let lines = manifest();
    let runs = runs_with_regions(&lines);
    for run in runs.iter().filter(|r| r.starts_with("synthetic-")) {
        for (name, bytes) in [("S", &s), ("C", &c)] {
            let line = lines
                .iter()
                .find(|l| l.kind == "region" && l.words[0] == *run && l.words[1] == name)
                .unwrap();
            assert_eq!(line.fields["sha256"], sha256_hex(bytes), "{run} {name}");
            assert_eq!(
                line.fields["length"],
                bytes.len().to_string(),
                "{run} {name}"
            );
        }
    }
    let fetch = CartridgeFetch {
        sprites: &c,
        fix: &s,
        zoom: &[],
        banking: FixBank::None,
    };
    // Every fix tile, and the mirror of the 32 KiB source past 1,024 tiles.
    for tile in 0..2048usize {
        for row in 0..8 {
            for col in 0..8 {
                assert_eq!(
                    fetch.fix_pen(u16::try_from(tile).unwrap(), 0, row, col),
                    reference_fix_pen(&s, tile, row, col),
                    "fix tile {tile} row {row} col {col}"
                );
            }
        }
    }
    // Every sprite tile of the 1,024 the region holds, and the mirror of the
    // 20-bit number past it (a power-of-two image repeats).
    for tile in (0..1024usize).chain([1024, 1025, 0x1_0000, 0xf_ffff]) {
        for row in 0..16 {
            for col in 0..16 {
                assert_eq!(
                    fetch.sprite_pen(u32::try_from(tile).unwrap(), row, col),
                    reference_sprite_pen(&c, tile % 1024, row, col),
                    "sprite tile {tile} row {row} col {col}"
                );
            }
        }
    }
    // The fixture's own description of S: tile 0 blank, tile 1 solid pen 1.
    for (row, col) in (0..8).flat_map(|row| (0..8).map(move |col| (row, col))) {
        assert_eq!(fetch.fix_pen(0, 0, row, col), 0);
        assert_eq!(fetch.fix_pen(1, 0, row, col), 1);
    }
}
