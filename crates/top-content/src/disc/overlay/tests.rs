// SPDX-License-Identifier: MPL-2.0
//! Every disc and pack here is built by the test or by the authored generator
//! `testroms/mcd/disc.py`.

use std::{
    fmt::Write as _,
    fs,
    io::{Cursor, Write as _},
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicU32, Ordering},
};

use tempfile::TempDir;
use zip::{ZipWriter, write::SimpleFileOptions};

mod files;

use super::*;
use crate::{import_cue, stream_disc};

type Files<'a> = &'a [(&'a str, &'a [u8])];

/// Four Mode 1 sectors, then a virtual pregap of two and four of audio.
const DATA: u32 = 4;
const AUDIO: u32 = 6;
const END: u32 = 10;

fn hex(hash: [u8; 32]) -> String {
    hash.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}

/// The program sectors of the small disc: data, then audio.
fn image() -> (Vec<u8>, Vec<u8>) {
    let data = (0..DATA)
        .flat_map(|lba| {
            let user = [u8::try_from(lba + 1).unwrap(); PAYLOAD];
            coding::cook_mode1(&user, lba + PROGRAM).unwrap()
        })
        .collect();
    let audio = (0..4 * SECTOR)
        .map(|at| u8::try_from(at % 251).unwrap())
        .collect();
    (data, audio)
}

fn write_disc(dir: &Path, data: &[u8], audio: &[u8]) -> PathBuf {
    fs::create_dir_all(dir).unwrap();
    fs::write(dir.join("data.bin"), data).unwrap();
    fs::write(dir.join("audio.bin"), audio).unwrap();
    let cue = dir.join("disc.cue");
    fs::write(
        &cue,
        "FILE \"data.bin\" BINARY\nTRACK 01 MODE1/2352\nINDEX 01 00:00:00\n\
         FILE \"audio.bin\" BINARY\nTRACK 02 AUDIO\nFLAGS DCP\nPREGAP 00:00:02\n\
         INDEX 01 00:00:00\nINDEX 02 00:00:01\n",
    )
    .unwrap();
    cue
}

struct Fixture {
    dir: TempDir,
    cue: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let (data, audio) = image();
        let cue = write_disc(&dir.path().join("disc"), &data, &audio);
        Self { dir, cue }
    }

    fn disc(&self) -> ResidentDisc {
        stream_disc(&self.cue, &ImportOptions::new(), &StreamOptions::default()).unwrap()
    }

    /// A pack folder for `disc` with these tables and files.
    fn pack(&self, name: &str, disc: [u8; 32], tables: &str, files: Files<'_>) -> PathBuf {
        let folder = self.dir.path().join(name);
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("pack.toml"), manifest(disc, tables)).unwrap();
        for (path, bytes) in files {
            fs::write(folder.join(path), bytes).unwrap();
        }
        folder
    }

    /// Lay one pack with these tables over the disc.
    fn lay(&self, tables: &str, files: Files<'_>) -> Result<ResidentDisc, OverlayError> {
        let disc = self.disc();
        let pack = self.pack("pack", disc.fingerprint(), tables, files);
        lay(disc, &[&pack])
    }

    fn refusal(&self, tables: &str, files: Files<'_>) -> OverlayError {
        self.lay(tables, files).err().expect("a refused overlay")
    }
}

fn manifest(disc: [u8; 32], tables: &str) -> String {
    format!(
        "format = 1\nkind = \"overlay\"\n[pack]\nid = \"test\"\nname = \"Test\"\nversion = \"1\"\n\
         [[game]]\ndisc = \"{}\"\n[overlay]\nform = \"sectors\"\n{tables}",
        hex(disc)
    )
}

fn table(lba: u32, mode: &str, file: &str) -> String {
    format!("[[sectors]]\nlba = {lba}\nmode = \"{mode}\"\nfile = \"{file}\"\n")
}

fn lay(disc: ResidentDisc, packs: &[&Path]) -> Result<ResidentDisc, OverlayError> {
    lay_with(
        disc,
        packs,
        &ImportOptions::new(),
        &StreamOptions::default(),
    )
}

fn lay_with(
    disc: ResidentDisc,
    packs: &[&Path],
    options: &ImportOptions<'_>,
    streaming: &StreamOptions,
) -> Result<ResidentDisc, OverlayError> {
    let mut packs: Vec<_> = packs
        .iter()
        .map(|path| {
            Pack::open(path)
                .map_err(|errors| format!("{errors:?}"))
                .unwrap()
        })
        .collect();
    overlay_disc(disc, &mut packs, options, streaming)
}

fn frame(disc: &ResidentDisc, lba: u32) -> Frame {
    let mut frame = Frame::default();
    disc.toc()
        .read_normalized(lba + PROGRAM, &mut frame)
        .unwrap();
    frame
}

fn identity(disc: &ResidentDisc) -> ([u8; 32], [u8; 32]) {
    (disc.fingerprint(), disc.toc().media_digest())
}

#[test]
fn a_mode1_sector_is_framed_for_its_position() {
    let fixture = Fixture::new();
    let user: Vec<u8> = (0..2 * PAYLOAD)
        .map(|at| u8::try_from(at % 253).unwrap())
        .collect();
    let result = fixture
        .lay(&table(1, "mode1", "menu.bin"), &[("menu.bin", &user)])
        .unwrap();
    let base = fixture.disc();
    for lba in 0..END {
        let (old, new) = (frame(&base, lba), frame(&result, lba));
        assert_eq!(old.subcode, new.subcode);
        assert_eq!(old.kind, new.kind);
        if !(1..3).contains(&lba) {
            assert_eq!(old.raw, new.raw, "sector {lba}");
            continue;
        }
        let at = (lba as usize - 1) * PAYLOAD;
        assert_eq!(new.raw[..12], coding::SYNC);
        // 00:02:01 and 00:02:02, Mode 1.
        assert_eq!(new.raw[12..16], [0, 2, u8::try_from(lba).unwrap(), 1]);
        assert_eq!(new.raw[16..2064], user[at..at + PAYLOAD]);
        // Sync, address, mode, EDC and ECC.
        assert_eq!(
            coding::header_anomaly(&new.raw, lba + PROGRAM).unwrap(),
            None
        );
    }
}

#[test]
fn the_result_is_the_disc_an_image_with_those_sectors_holds() {
    let fixture = Fixture::new();
    let (mut data, mut audio) = image();
    let user = [0xa5; PAYLOAD];
    let samples = [0x5a; SECTOR];
    data[2 * SECTOR..3 * SECTOR].copy_from_slice(&coding::cook_mode1(&user, 2 + PROGRAM).unwrap());
    audio[SECTOR..2 * SECTOR].copy_from_slice(&samples);
    let patched = write_disc(&fixture.dir.path().join("patched"), &data, &audio);
    let patched = stream_disc(&patched, &ImportOptions::new(), &StreamOptions::default()).unwrap();

    let tables = table(2, "mode1", "menu.bin") + &table(AUDIO + 1, "raw", "jingle.raw");
    let files: Files<'_> = &[("menu.bin", &user), ("jingle.raw", &samples)];
    let result = fixture.lay(&tables, files).unwrap();
    assert_eq!(identity(&result), identity(&patched));
    assert_eq!(
        result.data_track_user_sha256(),
        patched.data_track_user_sha256()
    );
    // One sector of the data track was built from 2,048 bytes.
    assert!(patched.data_track_raw_sha1().is_some());
    assert_eq!(result.data_track_raw_sha1(), None);
    // The hashes are published to the core as well.
    assert_eq!(result.toc().fingerprint(), Some(patched.fingerprint()));

    // The copy flag of the second track reaches the core.
    for disc in [&patched, &result] {
        assert_eq!(
            [0, 1].map(|track| disc.toc().control(track)),
            [Some(4), Some(2)]
        );
    }

    // Two computes agree, and so does a resident import.
    assert_eq!(
        identity(&fixture.lay(&tables, files).unwrap()),
        identity(&result)
    );
    let resident = import_cue(&fixture.cue, &ImportOptions::new()).unwrap();
    let pack = fixture.dir.path().join("pack");
    assert_eq!(
        identity(&lay(resident, &[&pack]).unwrap()),
        identity(&result)
    );
}

#[test]
fn an_audio_sector_and_a_virtual_pregap_take_raw_bytes() {
    let fixture = Fixture::new();
    let samples = [0x11; SECTOR];
    let tables = table(DATA, "raw", "a.raw") + &table(END - 1, "raw", "a.raw");
    let result = fixture.lay(&tables, &[("a.raw", &samples)]).unwrap();
    for lba in [DATA, END - 1] {
        let sector = frame(&result, lba);
        assert_eq!(sector.raw, samples);
        assert_eq!(sector.kind, SectorKind::Audio);
        assert_eq!(sector.subcode, frame(&fixture.disc(), lba).subcode);
        let evidence = result.toc().evidence().unwrap();
        assert_eq!(
            evidence.sector_evidence(lba + PROGRAM).unwrap().main,
            MainChannelEvidence::SuppliedRaw
        );
    }
}

#[test]
fn the_timeline_is_the_one_of_the_base() {
    let fixture = Fixture::new();
    let base = fixture.disc();
    let result = fixture
        .lay(&table(0, "mode1", "a.bin"), &[("a.bin", &[9; PAYLOAD])])
        .unwrap();
    assert_ne!(result.fingerprint(), base.fingerprint());
    assert_eq!(result.manifest().tracks, base.manifest().tracks);
    assert_eq!(result.manifest().lead_out, base.manifest().lead_out);
    assert_eq!(result.toc().layout(), base.toc().layout());
    assert_eq!(result.toc().lead_out(), END + PROGRAM);
}

#[test]
fn replacing_sectors_with_themselves_keeps_the_identity() {
    let fixture = Fixture::new();
    let base = fixture.disc();
    let (data, _) = image();
    let result = fixture
        .lay(&table(0, "raw", "same.raw"), &[("same.raw", &data)])
        .unwrap();
    assert_eq!(identity(&result), identity(&base));
    assert_eq!(result.ngcd_evidence_digest(), base.ngcd_evidence_digest());
    assert_eq!(result.data_track_raw_sha1(), base.data_track_raw_sha1());
}

#[test]
fn a_later_link_wins_and_names_the_disc_beneath_it() {
    let fixture = Fixture::new();
    let base = fixture.disc().fingerprint();
    let tables = table(1, "mode1", "a.bin");
    let first = fixture.pack("first", base, &tables, &[("a.bin", &[1; 2 * PAYLOAD])]);
    let middle = lay(fixture.disc(), &[&first]).unwrap().fingerprint();
    let second = fixture.pack("second", middle, &tables, &[("a.bin", &[2; PAYLOAD])]);

    let result = lay(fixture.disc(), &[&first, &second]).unwrap();
    assert_eq!(frame(&result, 1).raw[16..2064], [2; PAYLOAD]);
    assert_eq!(frame(&result, 2).raw[16..2064], [1; PAYLOAD]);

    // The second link was made for the first one's result, not for the base.
    let error = lay(fixture.disc(), &[&second]).err().unwrap();
    assert_eq!(
        error.problem,
        OverlayProblem::OtherDisc {
            found: base,
            listed: vec![middle]
        }
    );
    assert!(error.to_string().contains(&hex(base)));
    assert!(error.to_string().contains(&hex(middle)));
}

#[test]
fn sectors_that_do_not_fit_the_disc_are_refused() {
    use OverlayProblem as P;

    let fixture = Fixture::new();
    let user: &[u8] = &[0; PAYLOAD];
    let raw: &[u8] = &[0; SECTOR];
    let past = |sector| P::PastEnd { sector, end: END };
    let cases: [(String, &[u8], P); 10] = [
        (
            table(AUDIO, "mode1", "f"),
            user,
            P::AudioSector { sector: AUDIO },
        ),
        (
            table(DATA, "mode1", "f"),
            user,
            P::AudioSector { sector: DATA },
        ),
        (table(END, "raw", "f"), raw, past(u64::from(END))),
        (table(u32::MAX, "raw", "f"), raw, past(u64::from(u32::MAX))),
        // The second sector of the file is the one past the end.
        (
            table(END - 1, "raw", "f"),
            &[0; 2 * SECTOR],
            past(u64::from(END)),
        ),
        (
            table(0, "mode1", "f"),
            &[0; 4100],
            P::PartialSector {
                path: "f".into(),
                length: 4100,
                size: 2048,
            },
        ),
        (
            table(0, "raw", "f"),
            user,
            P::PartialSector {
                path: "f".into(),
                length: 2048,
                size: 2352,
            },
        ),
        (table(0, "raw", "f"), &[], P::EmptyFile { path: "f".into() }),
        (
            table(0, "raw", "f") + &table(0, "raw", "f"),
            raw,
            P::Overlap { sector: 0 },
        ),
        (
            table(0, "raw", "f") + &table(END, "raw", "f"),
            raw,
            past(u64::from(END)),
        ),
    ];
    for (tables, bytes, expected) in cases {
        let error = fixture.refusal(&tables, &[("f", bytes)]);
        assert_eq!(error.problem, expected);
        assert!(error.line.is_some());
    }
    let error = fixture.refusal(&table(0, "mode1", "f"), &[("f", &[0; 4100])]);
    assert_eq!(
        error.to_string(),
        "Test, `pack.toml` line 11: `f` is 4100 bytes: 4 more than 2 sectors of 2048."
    );
}

#[test]
fn a_chain_has_a_memory_limit() {
    let fixture = Fixture::new();
    let disc = fixture.disc();
    let files: Files<'_> = &[("f", &[0; 2 * SECTOR])];
    let path = fixture.pack("pack", disc.fingerprint(), &table(0, "raw", "f"), files);
    let mut pack = Pack::open(&path).unwrap();
    let (options, streaming) = (ImportOptions::new(), StreamOptions::default());
    let mut chain = Chain::new(&disc, &options, &streaming);
    chain.room = 3 * SECTOR as u64;
    let disc = chain.link(disc, &mut pack).unwrap();
    // Any disc will do for the second link: its own is the one it lists.
    let path = fixture.pack("next", disc.fingerprint(), &table(0, "raw", "f"), files);
    let error = chain
        .link(disc, &mut Pack::open(&path).unwrap())
        .err()
        .unwrap();
    assert!(matches!(error.problem, OverlayProblem::TooLarge { .. }));
}

#[test]
fn an_expected_result_is_checked() {
    let fixture = Fixture::new();
    let files: Files<'_> = &[("a.bin", &[7; PAYLOAD])];
    let table = table(0, "mode1", "a.bin");
    let found = fixture.lay(&table, files).unwrap().fingerprint();
    let expecting = |hash| format!("result = \"{}\"\n{table}", hex(hash));
    assert!(fixture.lay(&expecting(found), files).is_ok());
    assert_eq!(
        fixture.refusal(&expecting([3; 32]), files).problem,
        OverlayProblem::Result {
            found,
            expected: [3; 32]
        }
    );
}

#[test]
fn other_packs_are_refused() {
    let fixture = Fixture::new();
    let sha1 = "0f1e2d3c4b5a69788796a5b4c3d2e1f00f1e2d3c";
    let common = |kind| {
        format!(
            "format = 1\nkind = \"{kind}\"\n[pack]\nid = \"t\"\nname = \"T\"\nversion = \"1\"\n[[game]]\n"
        )
    };
    let disc = hex(fixture.disc().fingerprint());
    let cases = [
        (
            format!(
                "{}rom-sha1 = \"{sha1}\"\n[overlay]\nform = \"bytes\"\n[[bytes]]\nat = 0\nfile = \"f\"\n",
                common("overlay")
            ),
            OverlayProblem::RomOverlay,
        ),
        (
            format!(
                "{}disc = \"{disc}\"\n[overlay]\nform = \"files\"\nvolume = \"iso9660\"\n[[file]]\npath = \"A\"\nwith = \"f\"\n",
                common("overlay")
            ),
            // Its first track is too short for a volume.
            OverlayProblem::NoVolume,
        ),
        (
            format!(
                "{}rom-sha1 = \"{sha1}\"\n[graphics]\nsystem = \"md\"\nscale = 1\ncolours = \"game\"\n",
                common("graphics")
            ),
            OverlayProblem::NotAnOverlay,
        ),
    ];
    for (index, (manifest, expected)) in cases.into_iter().enumerate() {
        let folder = fixture.dir.path().join(format!("other-{index}"));
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("pack.toml"), manifest).unwrap();
        fs::write(folder.join("f"), [0]).unwrap();
        let error = lay(fixture.disc(), &[&folder]).err().unwrap();
        assert_eq!(error.problem, expected);
    }
}

#[test]
fn a_zipped_pack_gives_the_same_disc() {
    let fixture = Fixture::new();
    let disc = fixture.disc();
    let user = [0x42; 3 * PAYLOAD];
    let tables = table(1, "mode1", "a.bin");
    let folder = fixture.pack("pack", disc.fingerprint(), &tables, &[("a.bin", &user)]);
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for name in ["pack.toml", "a.bin"] {
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(&fs::read(folder.join(name)).unwrap())
            .unwrap();
    }
    let zipped = fixture.dir.path().join("pack.zip");
    fs::write(&zipped, zip.finish().unwrap().into_inner()).unwrap();
    assert_eq!(
        identity(&lay(disc, &[&zipped]).unwrap()),
        identity(&lay(fixture.disc(), &[&folder]).unwrap())
    );
}

#[test]
fn the_identity_cache_follows_the_chain() {
    let fixture = Fixture::new();
    let cache = StreamOptions {
        cache_dir: Some(fixture.dir.path().join("cache")),
        ..StreamOptions::default()
    };
    let tables = table(0, "mode1", "a.bin");
    let base = fixture.disc().fingerprint();
    // Whether the disc was read from end to end to find its identity.
    let run = |bytes: &[u8]| {
        let pack = fixture.pack("pack", base, &tables, &[("a.bin", bytes)]);
        let passes = AtomicU32::new(0);
        let progress = |done: u32, total: u32| {
            if done == total {
                passes.fetch_add(1, Ordering::Relaxed);
            }
        };
        let options = ImportOptions::new().with_progress(&progress);
        let result = lay_with(fixture.disc(), &[&pack], &options, &cache).unwrap();
        (
            passes.load(Ordering::Relaxed),
            identity(&result),
            result.ngcd_evidence_digest(),
            result.data_track_user_sha256(),
        )
    };
    let first = run(&[1; PAYLOAD]);
    assert_eq!(first.0, 1);
    assert_eq!(run(&[1; PAYLOAD]), (0, first.1, first.2, first.3));
    let changed = run(&[2; PAYLOAD]);
    assert_eq!(changed.0, 1);
    assert_ne!(changed.1, first.1);
}

#[test]
fn a_cooked_and_a_raw_image_do_not_share_a_cache_entry() {
    let fixture = Fixture::new();
    let dir = fixture.dir.path();
    let user = [6; 3 * PAYLOAD];
    fs::write(dir.join("cooked.iso"), user).unwrap();
    let raw: Vec<u8> = (0..3)
        .flat_map(|lba| coding::cook_mode1(&user[..PAYLOAD], lba + PROGRAM).unwrap())
        .collect();
    fs::write(dir.join("raw.bin"), raw).unwrap();
    fs::write(
        dir.join("raw.cue"),
        "FILE \"raw.bin\" BINARY\nTRACK 01 MODE1/2352\nINDEX 01 00:00:00\n",
    )
    .unwrap();
    let cache = StreamOptions {
        cache_dir: Some(dir.join("cache")),
        ..StreamOptions::default()
    };
    let options = ImportOptions::new();
    let run = |name: &str, streaming: &StreamOptions| {
        let disc = stream_disc(&dir.join(name), &options, &StreamOptions::default()).unwrap();
        let tables = table(1, "mode1", "a.bin");
        let pack = fixture.pack(
            "pack",
            disc.fingerprint(),
            &tables,
            &[("a.bin", &[8; PAYLOAD])],
        );
        lay_with(disc, &[&pack], &options, streaming).unwrap()
    };
    let cooked = run("cooked.iso", &cache);
    let raw = run("raw.cue", &cache);
    assert_eq!(identity(&cooked), identity(&raw));
    assert_ne!(cooked.ngcd_evidence_digest(), raw.ngcd_evidence_digest());
    assert_eq!(
        raw.ngcd_evidence_digest(),
        run("raw.cue", &StreamOptions::default()).ngcd_evidence_digest()
    );
}

#[test]
fn a_cancelled_overlay_returns_no_disc() {
    let fixture = Fixture::new();
    let disc = fixture.disc();
    let tables = table(0, "raw", "f");
    let pack = fixture.pack("pack", disc.fingerprint(), &tables, &[("f", &[0; SECTOR])]);
    let options = ImportOptions::cancelling(&|| true);
    let error = lay_with(disc, &[&pack], &options, &StreamOptions::default())
        .err()
        .unwrap();
    let OverlayProblem::Disc(error) = error.problem else {
        panic!("{error}");
    };
    assert_eq!(error.kind(), ErrorKind::Cancelled);
}

#[test]
fn without_packs_the_media_is_untouched() {
    let fixture = Fixture::new();
    let disc = import_cue(&fixture.cue, &ImportOptions::new()).unwrap();
    let before = (identity(&disc), disc.toc().sectors().as_ptr());
    let disc = lay(disc, &[]).unwrap();
    // A layer would have emptied the resident sectors.
    assert_eq!((identity(&disc), disc.toc().sectors().as_ptr()), before);
}

/// The authored disc of `testroms/mcd/DISC.md`. The importer has no Mode 2
/// track type, so the XA track is declared `MODE1/2352`, which keeps its bytes.
#[test]
fn the_authored_disc_takes_mode1_xa_and_audio_sectors() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("disc");
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testroms/mcd/disc.py");
    let status = Command::new("python3")
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .arg(script)
        .arg(&out)
        .status()
        .unwrap();
    assert!(status.success());
    let sheet = fs::read_to_string(out.join("fixture.cue")).unwrap();
    let cue = out.join("disc.cue");
    fs::write(&cue, sheet.replace("MODE2/2352", "MODE1/2352")).unwrap();
    let fixture = Fixture { dir, cue };

    let base = fixture.disc();
    assert_eq!(base.manifest().lead_out, 177);
    let mut xa = frame(&base, 9).raw;
    assert_eq!(xa[15], 2);
    xa[100] ^= 0xff;
    let user = [0x77; PAYLOAD];
    let samples = [0x22; SECTOR];
    let tables = table(3, "mode1", "user") + &table(9, "raw", "xa") + &table(19, "raw", "audio");
    let files: Files<'_> = &[("user", &user), ("xa", &xa), ("audio", &samples)];
    let result = fixture.lay(&tables, files).unwrap();
    assert_eq!(frame(&result, 3).raw[16..2064], user);
    assert_eq!(
        coding::header_anomaly(&frame(&result, 3).raw, 153).unwrap(),
        None
    );
    assert_eq!(frame(&result, 9).raw, xa);
    assert_eq!(frame(&result, 19).raw, samples);
    assert_eq!(result.manifest().tracks, base.manifest().tracks);
    for lba in 0..27 {
        assert_eq!(frame(&result, lba).subcode, frame(&base, lba).subcode);
    }

    let mode2 = fixture.refusal(&table(9, "mode1", "user"), &[("user", &user)]);
    assert_eq!(mode2.problem, OverlayProblem::Mode2Sector { sector: 9 });
}
