// SPDX-License-Identifier: MPL-2.0
//! The `files` form, over an ISO 9660 volume the test writes.

use super::*;
use crate::disc::overlay::OverlayProblem as P;

/// Blocks of the volume. Those not listed here are zero and free: 34, 36 to
/// 39 and 41 to 46. The path tables are zero as well and are not free.
const PRIMARY: u32 = 16;
const LITTLE_PATHS: u32 = 19;
const BIG_PATHS: u32 = 20;
const ROOT: u32 = 21;
const TEXT: u32 = 22;
const SUB: u32 = 23;
const STORY: u32 = 24;
const NAMES: u32 = 26;
const PIECES: u32 = 27;
/// One block, a gap of one, and the second block.
const INTERLEAVED: u32 = 29;
const PAIR: u32 = 32;
const TAIL: u32 = 35;
const UNLISTED: u32 = 40;
const END: u32 = 47;
const FREE: u32 = 11;

const OLD_STORY: [u8; 3000] = [0x11; 3000];

struct Iso {
    /// `TEXT/STORY.BIN`, also named `ALIAS.BIN`, and its first block.
    story: (u32, Vec<u8>),
    second_tree: bool,
    /// The folder `TEXT/SUB` lists itself as a folder in it.
    looped: bool,
}

impl Default for Iso {
    fn default() -> Self {
        Self {
            story: (STORY, OLD_STORY.to_vec()),
            second_tree: false,
            looped: false,
        }
    }
}

fn both(value: u32) -> [u8; 8] {
    let mut bytes = [0; 8];
    bytes[..4].copy_from_slice(&value.to_le_bytes());
    bytes[4..].copy_from_slice(&value.to_be_bytes());
    bytes
}

fn record(name: &[u8], start: u32, bytes: usize, flags: u8, unit_gap: [u8; 2]) -> Vec<u8> {
    let length = (33 + name.len()).next_multiple_of(2);
    let mut record = vec![0; length];
    record[0] = u8::try_from(length).unwrap();
    record[2..10].copy_from_slice(&both(start));
    record[10..18].copy_from_slice(&both(u32::try_from(bytes).unwrap()));
    record[25] = flags;
    record[26..28].copy_from_slice(&unit_gap);
    record[32] = u8::try_from(name.len()).unwrap();
    record[33..33 + name.len()].copy_from_slice(name);
    record
}

fn file(name: &str, start: u32, bytes: usize) -> Vec<u8> {
    record(name.as_bytes(), start, bytes, 0, [0; 2])
}

fn folder(name: &[u8], block: u32) -> Vec<u8> {
    record(name, block, PAYLOAD, 2, [0; 2])
}

impl Iso {
    fn image(&self) -> Vec<u8> {
        let mut image = vec![0; END as usize * PAYLOAD];
        let mut put = |block: u32, bytes: &[u8]| {
            let at = block as usize * PAYLOAD;
            image[at..at + bytes.len()].copy_from_slice(bytes);
        };
        let descriptor = |kind: u8| {
            let mut block = [0; PAYLOAD];
            block[0] = kind;
            block[1..7].copy_from_slice(b"CD001\x01");
            block[80..88].copy_from_slice(&both(END));
            block[128..132].copy_from_slice(&[0, 8, 8, 0]);
            block[132..140].copy_from_slice(&both(10));
            block[140..144].copy_from_slice(&LITTLE_PATHS.to_le_bytes());
            block[148..152].copy_from_slice(&BIG_PATHS.to_be_bytes());
            block[156..190].copy_from_slice(&folder(&[0], ROOT));
            block
        };
        put(PRIMARY, &descriptor(1));
        put(
            PRIMARY + 1,
            &descriptor(if self.second_tree { 2 } else { 255 }),
        );
        put(PRIMARY + 2, &descriptor(255));

        let (story, contents) = &self.story;
        let story = |name| file(name, *story, contents.len());
        let root = [
            folder(&[0], ROOT),
            folder(&[1], ROOT),
            file("A.BIN;1", PAIR, 2 * PAYLOAD),
            story("ALIAS.BIN;1"),
            file("B.BIN;1", PAIR + 1, 100),
            record(b"BIG.STR;1", PIECES, PAYLOAD, 0x80, [0; 2]),
            record(b"BIG.STR;1", PIECES + 1, 100, 0, [0; 2]),
            file("EMPTY.BIN;1", 0, 0),
            record(b"MIX.STR;1", INTERLEAVED, 2 * PAYLOAD, 0, [1, 1]),
            file("NIL.BIN;1", 0, 0),
            file("OUT.DA;1", END + 100, 10),
            folder(b"TEXT", TEXT),
            file("TWO.BIN;2", 0, 0),
            file("TWO.BIN;1", 0, 0),
        ];
        put(ROOT, &root.concat());
        let text = [
            folder(&[0], TEXT),
            folder(&[1], ROOT),
            file("NAMES.BIN;1", NAMES, PAYLOAD),
            story("STORY.BIN;1"),
            folder(b"SUB", SUB),
        ];
        put(TEXT, &text.concat());
        let mut sub = vec![folder(&[0], SUB), folder(&[1], TEXT)];
        if self.looped {
            sub.push(folder(b"LOOP", SUB));
        }
        sub.push(file("TAIL.BIN;1", TAIL, 10));
        put(SUB, &sub.concat());

        if self.story.0 != STORY {
            // What a move leaves behind.
            put(STORY, &OLD_STORY);
        }
        put(self.story.0, contents);
        for block in [
            NAMES,
            PIECES,
            PIECES + 1,
            INTERLEAVED,
            INTERLEAVED + 2,
            PAIR,
            PAIR + 1,
            TAIL,
            UNLISTED,
        ] {
            put(block, &[u8::try_from(block).unwrap(); 10]);
        }
        image
    }
}

struct Discs {
    dir: TempDir,
}

impl Discs {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
        }
    }

    fn disc(iso: &Iso) -> ResidentDisc {
        crate::import_cooked_iso(&iso.image()).unwrap()
    }

    fn pack(&self, disc: [u8; 32], files: &[(&str, &str, &[u8])]) -> Pack {
        let folder = self.dir.path().join("pack");
        fs::create_dir_all(&folder).unwrap();
        let mut tables = String::new();
        for (index, (path, more, bytes)) in files.iter().enumerate() {
            fs::write(folder.join(format!("f{index}")), bytes).unwrap();
            let _ = write!(
                tables,
                "[[file]]\npath = \"{path}\"\nwith = \"f{index}\"\n{more}\n"
            );
        }
        let manifest = manifest(disc, &tables).replace(
            "form = \"sectors\"",
            "form = \"files\"\nvolume = \"iso9660\"",
        );
        fs::write(folder.join("pack.toml"), manifest).unwrap();
        Pack::open(&folder)
            .map_err(|errors| format!("{errors:?}"))
            .unwrap()
    }

    fn lay(
        &self,
        iso: &Iso,
        files: &[(&str, &str, &[u8])],
    ) -> Result<(ResidentDisc, FilesReport), OverlayError> {
        let disc = Self::disc(iso);
        let pack = self.pack(disc.fingerprint(), files);
        let (disc, mut reports) = overlay_disc_with_report(
            disc,
            &mut [pack],
            &ImportOptions::new(),
            &StreamOptions::default(),
        )?;
        assert_eq!(reports.len(), 1);
        Ok((disc, reports.remove(0)))
    }

    fn refusal(&self, iso: &Iso, files: &[(&str, &str, &[u8])]) -> OverlayProblem {
        let error = self.lay(iso, files).err().expect("a refused overlay");
        error.problem
    }
}

const PATH: &str = "TEXT/STORY.BIN";
const IN_PLACE: &str = "place = \"in-place\"";

#[test]
fn a_file_that_fits_gives_the_disc_mastered_with_it() {
    let discs = Discs::new();
    // Shorter by a block, the same size, up to the end of its blocks, empty.
    for length in [1000, 3000, 4096, 0] {
        let new = vec![0x22; length];
        for place in ["", IN_PLACE] {
            let (result, report) = discs.lay(&Iso::default(), &[(PATH, place, &new)]).unwrap();
            let mastered = Discs::disc(&Iso {
                story: (STORY, new.clone()),
                ..Iso::default()
            });
            assert_eq!(identity(&result), identity(&mastered), "{length} bytes");
            assert_eq!(
                report,
                FilesReport {
                    pack: "Test".into(),
                    files: vec![PlacedFile {
                        path: PATH.into(),
                        aliases: vec!["ALIAS.BIN".into()],
                        placement: Placement::InPlace { block: STORY },
                    }],
                    free_blocks: FREE,
                }
            );
        }
    }
}

#[test]
fn a_file_that_outgrows_its_blocks_moves_to_the_lowest_run() {
    let discs = Discs::new();
    let new = vec![0x33; 5000];
    let (result, report) = discs.lay(&Iso::default(), &[(PATH, "", &new)]).unwrap();
    let mastered = Discs::disc(&Iso {
        story: (36, new),
        ..Iso::default()
    });
    assert_eq!(identity(&result), identity(&mastered));
    assert_eq!(
        report.files[0].placement,
        Placement::Moved {
            from: STORY,
            to: 36
        }
    );
    assert_eq!(report.free_blocks, FREE - 3);
    let text = report.to_string();
    assert!(text.contains("moved from block 24 to block 36; also named `ALIAS.BIN`"));
    assert!(text.contains("Free blocks left: 8\nWarning: many disc games"));
    // The old extent stays.
    assert_eq!(frame(&result, STORY).raw[16..2064], [0x11; PAYLOAD]);
}

#[test]
fn a_block_is_given_only_once() {
    let discs = Discs::new();
    let files: [(&str, &str, &[u8]); 4] = [
        (PATH, "", &[1; 3 * PAYLOAD]),
        // Block 39 alone is left of the first run.
        ("TEXT/NAMES.BIN", "", &[2; PAYLOAD + 1]),
        ("EMPTY.BIN;1", "", &[3; 10]),
        // The blocks an earlier file left are not free.
        ("TEXT/SUB/TAIL.BIN", "", &[4; 2 * PAYLOAD]),
    ];
    let (result, report) = discs.lay(&Iso::default(), &files).unwrap();
    let to: Vec<_> = report.files.iter().map(|file| file.placement).collect();
    let moved = |from, to| Placement::Moved { from, to };
    assert_eq!(
        to,
        [
            moved(STORY, 36),
            moved(NAMES, 41),
            moved(0, 34),
            moved(TAIL, 43)
        ]
    );
    // Other empty files record the same block and are not names of this one.
    assert!(report.files[2].aliases.is_empty());
    assert_eq!(report.free_blocks, FREE - 8);
    for (block, byte) in [(36, 1), (38, 1), (41, 2), (34, 3), (43, 4), (44, 4)] {
        assert_eq!(frame(&result, block).raw[16], byte, "block {block}");
    }
    assert_eq!(frame(&result, 42).raw[16..18], [2, 0]);
}

#[test]
fn a_file_without_room_is_refused() {
    let discs = Discs::new();
    let cases = [
        ("", 7 * PAYLOAD, 5, Some(6), 2048),
        (IN_PLACE, 5000, 1, None, 904),
    ];
    for (place, length, more, longest, excess) in cases {
        assert_eq!(
            discs.refusal(&Iso::default(), &[(PATH, place, &vec![1; length])]),
            P::NoRoom {
                path: PATH.into(),
                more,
                longest,
                excess,
            }
        );
    }
}

#[test]
fn paths_that_name_no_replaceable_file_are_refused() {
    let discs = Discs::new();
    let refusal = |path: &str| discs.refusal(&Iso::default(), &[(path, "", &[1])]);
    for (name, other) in [("A.BIN", "B.BIN"), ("B.BIN", "A.BIN")] {
        let other = Some(other.into());
        let path = name.into();
        assert_eq!(refusal(name), P::SharedExtent { path, other });
    }
    for name in ["BIG.STR", "MIX.STR"] {
        assert_eq!(refusal(name), P::NotPlainFile { path: name.into() });
    }
    for path in ["TEXT/STORY.BIM", "TEXT/story.bin", "TEXT/NONE/A.BIN"] {
        assert_eq!(
            refusal(path),
            P::NoSuchFile {
                path: path.into(),
                folder: "TEXT".into(),
                holds: vec!["NAMES.BIN".into(), "STORY.BIN".into(), "SUB".into()],
            }
        );
    }
    let path = "TEXT".into();
    assert_eq!(refusal("TEXT"), P::IsFolder { path });
    let path = "OUT.DA".into();
    assert_eq!(refusal("OUT.DA"), P::OutsideTrack { path });
    let path = "TWO.BIN".into();
    assert_eq!(refusal("TWO.BIN"), P::SameName { path });
    // A version tells the two files apart.
    assert!(
        discs
            .lay(&Iso::default(), &[("TWO.BIN;1", "", &[1])])
            .is_ok()
    );

    let twice: [(&str, &str, &[u8]); 2] = [(PATH, "", &[1]), ("ALIAS.BIN", "", &[2])];
    let path = "ALIAS.BIN".into();
    assert_eq!(
        discs.refusal(&Iso::default(), &twice),
        P::ReplacedTwice { path }
    );
    let looped = Iso {
        looped: true,
        ..Iso::default()
    };
    assert_eq!(discs.refusal(&looped, &[(PATH, "", &[1])]), P::BadVolume);
}

#[test]
fn a_second_directory_tree_forbids_moving_only() {
    let discs = Discs::new();
    let iso = Iso {
        second_tree: true,
        ..Iso::default()
    };
    assert!(discs.lay(&iso, &[(PATH, "", &[1; 4096])]).is_ok());
    assert_eq!(
        discs.refusal(&iso, &[(PATH, "", &[1; 4097])]),
        P::SecondTree { path: PATH.into() }
    );
}

#[test]
fn a_volume_outside_a_mode1_first_track_is_refused() {
    let discs = Discs::new();
    let dir = discs.dir.path();
    let sectors: Vec<u8> = Iso::default()
        .image()
        .chunks(PAYLOAD)
        .zip(PROGRAM..)
        .flat_map(|(user, frame)| coding::cook_mode1(user, frame).unwrap())
        .collect();
    fs::write(dir.join("audio.bin"), &sectors).unwrap();
    let cue = dir.join("disc.cue");
    fs::write(
        &cue,
        "FILE \"audio.bin\" BINARY\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n",
    )
    .unwrap();
    let disc = import_cue(&cue, &ImportOptions::new()).unwrap();
    let mut packs = [discs.pack(disc.fingerprint(), &[(PATH, "", &[1])])];
    let error = overlay_disc(
        disc,
        &mut packs,
        &ImportOptions::new(),
        &StreamOptions::default(),
    );
    assert_eq!(error.err().unwrap().problem, P::NotMode1Track);
}

#[test]
fn a_sector_with_wrong_codes_is_not_replaced() {
    let discs = Discs::new();
    let dir = discs.dir.path();
    let mut sectors: Vec<u8> = Iso::default()
        .image()
        .chunks(PAYLOAD)
        .zip(PROGRAM..)
        .flat_map(|(user, frame)| coding::cook_mode1(user, frame).unwrap())
        .collect();
    // The EDC of the file's second sector.
    sectors[(STORY as usize + 1) * SECTOR + 2064] ^= 1;
    fs::write(dir.join("data.bin"), &sectors).unwrap();
    let cue = dir.join("disc.cue");
    fs::write(
        &cue,
        "FILE \"data.bin\" BINARY\nTRACK 01 MODE1/2352\nINDEX 01 00:00:00\n",
    )
    .unwrap();
    let run = |path: &str, length: usize| {
        let disc = import_cue(&cue, &ImportOptions::new()).unwrap();
        let mut packs = [discs.pack(disc.fingerprint(), &[(path, "", &vec![1; length])])];
        overlay_disc(
            disc,
            &mut packs,
            &ImportOptions::new(),
            &StreamOptions::default(),
        )
        .map(|_| ())
        .map_err(|error| error.problem)
    };
    assert_eq!(
        run(PATH, 1),
        Err(P::MarkedSector {
            path: PATH.into(),
            sector: STORY + 1
        })
    );
    // It stays as it is when the file moves, or is another one.
    assert_eq!(run(PATH, 5000), Ok(()));
    assert_eq!(run("TEXT/NAMES.BIN", 1), Ok(()));
}

#[test]
fn a_files_link_names_the_base_and_reads_the_disc_beneath() {
    let discs = Discs::new();
    let disc = Discs::disc(&Iso::default());
    let base = disc.fingerprint();
    // The first link fills the run of blocks 36 to 39.
    let first = discs.dir.path().join("first");
    fs::create_dir(&first).unwrap();
    fs::write(
        first.join("pack.toml"),
        manifest(base, &table(37, "mode1", "f")),
    )
    .unwrap();
    fs::write(first.join("f"), [9; PAYLOAD]).unwrap();
    let files = discs.pack(base, &[(PATH, "", &[1; 5000])]);
    let (result, reports) = overlay_disc_with_report(
        disc,
        &mut [Pack::open(&first).ok().unwrap(), files],
        &ImportOptions::new(),
        &StreamOptions::default(),
    )
    .unwrap();
    assert_eq!(
        reports[0].files[0].placement,
        Placement::Moved {
            from: STORY,
            to: 41
        }
    );
    assert_eq!(frame(&result, 37).raw[16..2064], [9; PAYLOAD]);
}

#[test]
fn a_layer_too_large_for_memory_goes_to_the_cache_folder() {
    let discs = Discs::new();
    let new = [0x44; 5000];
    let (held, _) = discs.lay(&Iso::default(), &[(PATH, "", &new)]).unwrap();
    let options = ImportOptions::new();
    let run = |streaming: &StreamOptions| {
        let disc = Discs::disc(&Iso::default());
        let mut pack = discs.pack(disc.fingerprint(), &[(PATH, "", &new)]);
        let mut chain = Chain::new(&disc, &options, streaming);
        chain.room = 0;
        chain.link(disc, &mut pack)
    };
    let spooled = run(&StreamOptions {
        cache_dir: Some(discs.dir.path().join("cache")),
        ..StreamOptions::default()
    })
    .unwrap();
    assert_eq!(identity(&spooled), identity(&held));
    assert_eq!(spooled.ngcd_evidence_digest(), held.ngcd_evidence_digest());
    for block in 0..END {
        assert_eq!(frame(&spooled, block).raw, frame(&held, block).raw);
    }
    let error = run(&StreamOptions::default()).err().unwrap();
    assert!(matches!(error.problem, P::TooLarge { .. }));
}

#[test]
fn preloaded_overlay_spool_needs_no_cache_folder() {
    let discs = Discs::new();
    let new = [0x44; 5000];
    let (held, _) = discs.lay(&Iso::default(), &[(PATH, "", &new)]).unwrap();
    let disc = Discs::disc(&Iso::default());
    let mut pack = discs.pack(disc.fingerprint(), &[(PATH, "", &new)]);
    let options = ImportOptions::new();
    let streaming = StreamOptions {
        preload: Some(crate::GamePreload::default()),
        ..StreamOptions::default()
    };
    let mut chain = Chain::new(&disc, &options, &streaming);
    chain.room = 0;
    let loaded = chain.link(disc, &mut pack).unwrap();
    assert_eq!(identity(&loaded), identity(&held));
    for block in 0..END {
        assert_eq!(frame(&loaded, block).raw, frame(&held, block).raw);
    }
}
