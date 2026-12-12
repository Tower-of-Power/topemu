// SPDX-License-Identifier: MPL-2.0
use top_core::{
    Board, Cursor, DeltaSink, FileChunkKey, FileError, Inspect, Md, MdMachine, MdMemoryRegion,
    MdScalars, MemClass, MemId, PAGE, Play, RamImport, RamImportError, RunOutcome, SessionChunk,
    Silent, StateError, System, TableKind, Time, ack,
};

mod support;

fn machine(instance: u64) -> System<Md> {
    let mut rom = support::header();
    support::sound_boot(&mut rom, &[0x21, 0x00, 0x10, 0x34, 0x18, 0xfd]);
    support::emit(&mut rom, &[0x5279, 0x00ff, 0x0000, 0x60f8]);
    support::machine(Board::EARLY_NTSC, &rom, instance)
}

fn hash(md: &mut System<Md>) -> u64 {
    let (mut scratch, mut cache) = md.hash_tools();
    md.state_hash(&mut scratch, &mut cache).unwrap()
}

#[test]
fn positional_recovers_a_running_cut_across_instances() {
    let mut writer = machine(1);
    let mut reader = machine(2);
    let mut scratch = writer.state_scratch();
    let mut bytes = vec![0; writer.positional_len()];
    assert_eq!(reader.positional_len(), bytes.len());
    let at = Time::md(32_009);
    assert_eq!(
        writer.run_until(&mut Play, at, &mut writer.slot()),
        RunOutcome::Reached(at)
    );
    writer.encode(&mut bytes, &mut scratch).unwrap();

    let before = hash(&mut reader);
    assert_eq!(
        reader.decode(&bytes[..bytes.len() - 1], &mut scratch),
        Err(StateError::Truncated)
    );
    let mut bad_cut = bytes.clone();
    bad_cut[38] = 1; // CD clock domain in the Positional envelope.
    assert_eq!(
        reader.decode(&bad_cut, &mut scratch),
        Err(StateError::InvalidScalar)
    );
    assert_eq!(reader.cut(), Time::md(0));
    assert_eq!(hash(&mut reader), before);

    reader.decode(&bytes, &mut scratch).unwrap();
    assert_eq!(reader.cut(), at);
    assert_eq!(hash(&mut reader), hash(&mut writer));

    let target = Time::md(50_103);
    assert_eq!(
        writer.run_until(&mut Play, target, &mut writer.slot()),
        RunOutcome::Reached(target)
    );
    assert_eq!(
        reader.run_until(
            &mut Inspect::trace(Silent, TableKind::Exact),
            target,
            &mut reader.slot()
        ),
        RunOutcome::Reached(target)
    );
    assert_eq!(hash(&mut reader), hash(&mut writer));
    let levels: &[top_core::av::Level] = reader.levels();
    assert!(levels.is_empty());
}

/// ADR-0003 §5: a Positional image has one length for a built machine and
/// restores the cut exactly, wherever the cut falls inside an instruction
/// or a bus cycle of either CPU.
#[test]
fn positional_is_exact_and_one_length_at_irregular_cuts() {
    let mut writer = machine(1);
    let mut reader = machine(2);
    let mut scratch = writer.state_scratch();
    let len = writer.positional_len();
    let mut bytes = vec![0xa5; len + 7];
    let mut again = vec![0x5a; len];
    let (mut cut, mut step) = (0_u64, 1_u64);
    for round in 0..96_u64 {
        cut += step;
        step = (step * 7 + 3) % 4099 + 1;
        let at = Time::md(cut);
        assert_eq!(
            writer.run_until(&mut Play, at, &mut writer.slot()),
            RunOutcome::Reached(at)
        );
        // A libretro buffer is longer than the image: the spare bytes
        // are zeroed on the way out and ignored on the way in.
        writer.encode(&mut bytes, &mut scratch).unwrap();
        assert_eq!(bytes[len..], [0; 7]);
        reader.decode(&bytes, &mut scratch).unwrap();
        assert_eq!(reader.cut(), at);
        assert_eq!(hash(&mut reader), hash(&mut writer), "cut {cut}");
        // One state has one encoding, in another instance too.
        reader.encode(&mut again, &mut scratch).unwrap();
        assert!(again == bytes[..len], "cut {cut}");
        if round % 8 == 0 {
            // The image resumes under either table.
            cut += 1 + (round * 37) % 3000;
            let to = Time::md(cut);
            assert_eq!(
                reader.run_until(
                    &mut Inspect::trace(Silent, TableKind::Exact),
                    to,
                    &mut reader.slot()
                ),
                RunOutcome::Reached(to)
            );
            assert_eq!(
                writer.run_until(&mut Play, to, &mut writer.slot()),
                RunOutcome::Reached(to)
            );
            assert_eq!(hash(&mut reader), hash(&mut writer), "after {cut}");
        }
    }
}

#[test]
fn a_positional_image_of_another_cartridge_is_refused_before_commit() {
    let mut md = machine(1);
    let at = Time::md(32_009);
    assert_eq!(
        md.run_until(&mut Play, at, &mut md.slot()),
        RunOutcome::Reached(at)
    );
    let mut scratch = md.state_scratch();
    let mut bytes = vec![0; md.positional_len()];
    md.encode(&mut bytes, &mut scratch).unwrap();

    // The same board with one more instruction in the ROM.
    let mut rom = support::header();
    support::sound_boot(&mut rom, &[0x21, 0x00, 0x10, 0x34, 0x18, 0xfd]);
    support::emit(&mut rom, &[0x4e71, 0x5279, 0x00ff, 0x0000, 0x60f6]);
    let mut other = support::machine(Board::EARLY_NTSC, &rom, 2);
    assert_eq!(other.positional_len(), bytes.len());
    let cut = Time::md(977);
    assert_eq!(
        other.run_until(&mut Play, cut, &mut other.slot()),
        RunOutcome::Reached(cut)
    );
    let before = hash(&mut other);
    assert_eq!(
        other.decode(&bytes, &mut scratch),
        Err(StateError::Identity)
    );
    // A File image is not a Positional one.
    let mut tools = md.file_tools(0).unwrap();
    let mut file = vec![0; tools.size_bound().max(bytes.len())];
    md.save_file(&mut file, &mut tools).unwrap();
    assert_eq!(md.decode(&file, &mut scratch), Err(StateError::Envelope));
    assert_eq!(other.decode(&file, &mut scratch), Err(StateError::Envelope));
    assert_eq!(other.cut(), cut);
    assert_eq!(hash(&mut other), before);
    assert_eq!(md.cut(), at);
}

#[derive(Default)]
struct Pages(Vec<(MemId, usize, Vec<u8>)>);

impl DeltaSink<MdMachine> for Pages {
    fn scalars(&mut self, _: &MdScalars) {}
    fn page(&mut self, id: MemId, _: MemClass, page: usize, bytes: &[u8]) {
        self.0.push((id, page, bytes.to_vec()));
    }
}

#[test]
fn mirror_import_stamps_only_the_changed_page_and_reports_it() {
    let mut md = machine(1);
    let cut = Time::md(32_009);
    assert_eq!(
        md.run_until(&mut Play, cut, &mut md.slot()),
        RunOutcome::Reached(cut)
    );
    let mut slot = md.slot();
    let (mut scratch, mut cache) = md.hash_tools();
    md.save(&mut slot).unwrap();
    let before = md.state_hash(&mut scratch, &mut cache).unwrap();
    let mut cursor = Cursor::default();
    let mut pages = Pages::default();
    let pending = md.delta(&cursor, &mut pages, &mut scratch).unwrap();
    ack(&mut cursor, pending);
    assert!(!pages.0.is_empty());
    pages.0.clear();

    let region = MdMemoryRegion::WorkRam;
    let page = 5;
    let start = page * PAGE;
    let ram = md.memory(region).unwrap();
    assert_eq!(ram, md.work_ram());
    assert_eq!(md.memory(MdMemoryRegion::SoundRam), Some(md.sound_ram()));
    assert_eq!(md.memory(MdMemoryRegion::SaveRam), None);
    let original = ram[start..start + PAGE].to_vec();
    let mut changed = original.clone();
    changed[7] ^= 0x5a;
    assert_eq!(md.import_ram(region, page, &original), Ok(None));
    assert_eq!(
        md.import_ram(region, page, &changed[..PAGE - 1]),
        Err(RamImportError::InvalidLength)
    );
    assert_eq!(
        md.import_ram(MdMemoryRegion::SaveRam, 0, &changed),
        Err(RamImportError::UnexposedRegion)
    );
    assert_eq!(
        md.import_ram(region, usize::MAX, &changed),
        Err(RamImportError::InvalidPage)
    );
    assert_eq!(md.cut(), cut);
    assert_eq!(md.state_hash(&mut scratch, &mut cache).unwrap(), before);
    let _ = md.delta(&cursor, &mut pages, &mut scratch).unwrap();
    assert!(pages.0.is_empty());

    assert_eq!(
        md.import_ram(region, page, &changed),
        Ok(Some(RamImport { cut, region, page }))
    );
    assert_eq!(&md.work_ram()[start..start + PAGE], changed);
    let after = md.state_hash(&mut scratch, &mut cache).unwrap();
    assert_ne!(after, before);
    assert_eq!(after, hash(&mut md));
    md.save(&mut slot).unwrap();
    let _ = md.delta(&cursor, &mut pages, &mut scratch).unwrap();
    assert_eq!(pages.0.len(), 1);
    assert_eq!(pages.0[0].1, page);
    assert_eq!(pages.0[0].2, changed);
    let mut again = Pages::default();
    let pending = md.delta(&cursor, &mut again, &mut scratch).unwrap();
    assert_eq!(again.0, pages.0);
    ack(&mut cursor, pending);
    pages.0.clear();
    let _ = md.delta(&cursor, &mut pages, &mut scratch).unwrap();
    assert!(pages.0.is_empty());

    let _ = md.import_ram(region, page, &original).unwrap();
    md.load(&mut slot).unwrap();
    assert_eq!(&md.work_ram()[start..start + PAGE], changed);
    assert_eq!(hash(&mut md), after);
}

#[test]
fn file_session_chunks_round_trip_without_entering_machine_state() {
    let mut md = machine(1);
    let cut = Time::md(32_009);
    assert_eq!(
        md.run_until(&mut Play, cut, &mut md.slot()),
        RunOutcome::Reached(cut)
    );
    let expected = hash(&mut md);
    let chunk = SessionChunk {
        key: FileChunkKey {
            tag: *b"META",
            path: [0; 4],
            kind: 0x80,
        },
        version: 3,
        layout: 0x1234,
        payload: b"metadata\0\0",
    };
    let mut tools = md.file_tools(1).unwrap();
    let mut bytes = vec![0; tools.size_bound() + chunk.encoded_len().unwrap()];
    assert_eq!(
        md.save_file_with_session(&mut bytes, &mut tools, &[chunk, chunk]),
        Err(FileError::Duplicate(chunk.key))
    );
    let core_kind = SessionChunk {
        key: FileChunkKey {
            kind: 0x7f,
            ..chunk.key
        },
        ..chunk
    };
    assert_eq!(
        md.save_file_with_session(&mut bytes, &mut tools, &[core_kind]),
        Err(FileError::Unknown(core_kind.key))
    );
    let used = md
        .save_file_with_session(&mut bytes, &mut tools, &[chunk])
        .unwrap();
    let mut fresh = machine(2);
    let mut without_room = fresh.file_tools(0).unwrap();
    assert_eq!(
        fresh.load_file(&bytes[..used], &mut without_room),
        Err(FileError::Capacity)
    );
    let (report, chunks) = fresh
        .load_file_with_session(&bytes[..used], &mut tools)
        .unwrap();
    assert_eq!(report.compatibility, top_core::Compatibility::Exact);
    assert_eq!(chunks.collect::<Vec<_>>(), [chunk]);
    assert_eq!(fresh.cut(), cut);
    assert_eq!(hash(&mut fresh), expected);
}
