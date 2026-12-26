// SPDX-License-Identifier: MPL-2.0
//! M2b S3/S4: generated CUE/BIN and cooked ISO, never corpus media.
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::Path,
    sync::{
        Mutex,
        atomic::{AtomicU32, Ordering},
    },
};
use top_content::{ErrorKind, ImportOptions, StreamOptions, import_cue, stream_disc};
use top_core::{Frame, FrameSource};

fn policy(dir: &Path, ahead: bool) -> StreamOptions {
    StreamOptions {
        read_ahead: ahead,
        cache_dir: Some(dir.join("identities")),
        bypass_cache: false,
        preload: None,
    }
}
fn authored(dir: &Path) -> std::path::PathBuf {
    fs::write(dir.join("data.bin"), vec![0x42; 4 * 2048]).unwrap();
    let mut audio = vec![0; 9 * 2352 - 3];
    for (i, byte) in audio.iter_mut().enumerate() {
        *byte = i.to_le_bytes()[0];
    }
    fs::write(dir.join("audio.bin"), audio).unwrap();
    let cue = dir.join("authored.cue");
    fs::write(&cue, "FILE data.bin BINARY\nTRACK 01 MODE1/2048\nINDEX 01 00:00:00\nFILE audio.bin BINARY\nTRACK 02 AUDIO\nFLAGS PRE DCP\nINDEX 00 00:00:00\nINDEX 01 00:00:02\nTRACK 03 AUDIO\nPREGAP 00:00:03\nINDEX 01 00:00:05\nPOSTGAP 00:00:02\n").unwrap();
    cue
}
fn compare(resident: &top_content::ResidentDisc, streamed: &top_content::ResidentDisc) {
    assert!(streamed.toc().sectors().is_empty());
    assert_eq!(streamed.fingerprint(), resident.fingerprint());
    assert_eq!(streamed.toc().media_digest(), resident.toc().media_digest());
    assert_eq!(streamed.manifest().tracks, resident.manifest().tracks);
    assert_eq!(
        streamed.manifest().provenance.files,
        resident.manifest().provenance.files
    );
    let mut digest = Sha256::new();
    for absolute in 0..resident.toc().lead_out() {
        let mut frame = Frame::default();
        streamed.toc().read(absolute, &mut frame).unwrap();
        let sector = &resident.toc().sectors()[absolute as usize];
        assert_eq!(frame.raw, sector.raw, "raw {absolute}");
        assert_eq!(frame.subcode, sector.subcode, "subcode {absolute}");
        digest.update(frame.raw);
        digest.update(frame.subcode);
    }
    assert_eq!(
        <[u8; 32]>::from(digest.finalize()),
        streamed.toc().media_digest()
    );
}
#[test]
fn stored_and_virtual_gaps_partial_audio_and_prefetch_match_resident() {
    let dir = tempfile::tempdir().unwrap();
    let cue = authored(dir.path());
    let resident = import_cue(&cue, &ImportOptions::new()).unwrap();
    for ahead in [false, true] {
        let streamed =
            stream_disc(&cue, &ImportOptions::new(), &policy(dir.path(), ahead)).unwrap();
        compare(&resident, &streamed);
    }
}
#[test]
fn iso_is_the_same_single_cooked_track_including_generated_parity() {
    let dir = tempfile::tempdir().unwrap();
    let cue = authored(dir.path());
    fs::copy(dir.path().join("data.bin"), dir.path().join("data.iso")).unwrap();
    fs::write(
        &cue,
        "FILE data.bin BINARY\nTRACK 01 MODE1/2048\nINDEX 01 00:00:00\n",
    )
    .unwrap();
    let resident = import_cue(&cue, &ImportOptions::new()).unwrap();
    let iso = stream_disc(
        &dir.path().join("data.iso"),
        &ImportOptions::new(),
        &policy(dir.path(), true),
    )
    .unwrap();
    assert_eq!(resident.fingerprint(), iso.fingerprint());
    assert_eq!(resident.toc().media_digest(), iso.toc().media_digest());
    for frame in [0, 149, 150, 153] {
        let mut actual = Frame::default();
        iso.toc().read(frame, &mut actual).unwrap();
        assert_eq!(resident.toc().sectors()[frame as usize].raw, actual.raw);
    }
    fs::write(dir.path().join("data.iso"), [0; 2049]).unwrap();
    assert_eq!(
        stream_disc(
            &dir.path().join("data.iso"),
            &ImportOptions::new(),
            &policy(dir.path(), false)
        )
        .err()
        .unwrap()
        .kind(),
        ErrorKind::InvalidTimeline
    );
}
#[test]
fn identity_pass_is_on_worker_cached_and_invalidated_by_cue_size_and_mtime() {
    let dir = tempfile::tempdir().unwrap();
    let cue = authored(dir.path());
    let caller = std::thread::current().id();
    let calls = AtomicU32::new(0);
    let worker = Mutex::new(None);
    let progress = |_, _| {
        calls.fetch_add(1, Ordering::Relaxed);
        *worker.lock().unwrap() = Some(std::thread::current().id());
    };
    let options = ImportOptions::new().with_progress(&progress);
    let first = stream_disc(&cue, &options, &policy(dir.path(), false))
        .unwrap()
        .fingerprint();
    assert_ne!(worker.lock().unwrap().unwrap(), caller);
    assert!(calls.swap(0, Ordering::Relaxed) > 0);
    assert_eq!(
        stream_disc(&cue, &options, &policy(dir.path(), true))
            .unwrap()
            .fingerprint(),
        first
    );
    assert_eq!(calls.load(Ordering::Relaxed), 0);
    // Same-size replacement changes mtime explicitly, without sleeps.
    let bin = dir.path().join("data.bin");
    let old = fs::metadata(&bin).unwrap().modified().unwrap();
    fs::write(&bin, vec![0x43; 4 * 2048]).unwrap();
    fs::File::options()
        .write(true)
        .open(&bin)
        .unwrap()
        .set_times(fs::FileTimes::new().set_modified(old + std::time::Duration::from_secs(2)))
        .unwrap();
    let second = stream_disc(&cue, &options, &policy(dir.path(), false))
        .unwrap()
        .fingerprint();
    assert_ne!(first, second);
    assert!(calls.swap(0, Ordering::Relaxed) > 0);
    fs::write(&bin, vec![0x43; 5 * 2048]).unwrap();
    assert_ne!(
        stream_disc(&cue, &options, &policy(dir.path(), false))
            .unwrap()
            .fingerprint(),
        second
    );
    assert!(calls.swap(0, Ordering::Relaxed) > 0);
    let text = fs::read_to_string(&cue)
        .unwrap()
        .replace("FLAGS PRE DCP", "FLAGS DCP");
    fs::write(&cue, text).unwrap();
    stream_disc(&cue, &options, &policy(dir.path(), false)).unwrap();
    assert!(calls.load(Ordering::Relaxed) > 0);
}
#[test]
fn uncached_demand_faults_and_recovers_without_inventing_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let cue = authored(dir.path());
    let disc = stream_disc(&cue, &ImportOptions::new(), &policy(dir.path(), false)).unwrap();
    let audio = dir.path().join("audio.bin");
    let moved = dir.path().join("parked.bin");
    fs::rename(&audio, &moved).unwrap();
    let mut frame = Frame::default();
    // Block 128 also contains unavailable audio, but this data sector is valid.
    disc.toc().read(150, &mut frame).unwrap();
    assert!(disc.toc().read(155, &mut frame).is_err());
    fs::rename(&moved, &audio).unwrap();
    disc.toc().read(155, &mut frame).unwrap();
    let expected = import_cue(&cue, &ImportOptions::new()).unwrap();
    assert_eq!(frame.raw, expected.toc().sectors()[155].raw);
}
#[test]
fn cancellation_and_source_mutation_publish_no_identity_cache() {
    let dir = tempfile::tempdir().unwrap();
    let cue = authored(dir.path());
    assert_eq!(
        stream_disc(
            &cue,
            &ImportOptions::cancelling(&|| true),
            &policy(dir.path(), false)
        )
        .err()
        .unwrap()
        .kind(),
        ErrorKind::Cancelled
    );
    let mutate = |done, total| {
        if done == total {
            fs::write(dir.path().join("data.bin"), [0; 2048]).unwrap();
        }
    };
    assert_eq!(
        stream_disc(
            &cue,
            &ImportOptions::new().with_progress(&mutate),
            &policy(dir.path(), false)
        )
        .err()
        .unwrap()
        .kind(),
        ErrorKind::SourceChanged
    );
    assert!(!dir.path().join("identities").exists());
}

#[test]
fn raw_member_above_the_old_resident_cap_streams_without_sector_allocation() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("large.bin");
    // Sparse authored zeros: the filesystem allocates no 300 MiB payload.
    let bytes = (300_u64 * 1024 * 1024 / 2352) * 2352;
    fs::File::create(&bin).unwrap().set_len(bytes).unwrap();
    let cue = dir.path().join("large.cue");
    fs::write(
        &cue,
        "FILE large.bin BINARY\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n",
    )
    .unwrap();
    assert_eq!(
        import_cue(&cue, &ImportOptions::new())
            .err()
            .unwrap()
            .kind(),
        ErrorKind::ResidentLimit
    );
    let disc = stream_disc(&cue, &ImportOptions::new(), &policy(dir.path(), false)).unwrap();
    assert!(disc.toc().sectors().is_empty());
    assert_eq!(u64::from(disc.toc().lead_out()), 150 + bytes / 2352);
    let mut frame = Frame::default();
    disc.toc()
        .read(disc.toc().lead_out() - 1, &mut frame)
        .unwrap();
    assert_eq!(frame.raw, [0; 2352]);
}

#[test]
fn cache_integrity_failures_recompute_and_verify_bypasses_a_valid_entry() {
    let dir = tempfile::tempdir().unwrap();
    let cue = authored(dir.path());
    let calls = AtomicU32::new(0);
    let progress = |_, _| {
        calls.fetch_add(1, Ordering::Relaxed);
    };
    let options = ImportOptions::new().with_progress(&progress);
    let mut streaming = policy(dir.path(), false);
    let first = stream_disc(&cue, &options, &streaming)
        .unwrap()
        .fingerprint();
    assert!(calls.swap(0, Ordering::Relaxed) > 0);
    let path = fs::read_dir(streaming.cache_dir.as_ref().unwrap())
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let correct = fs::read(&path).unwrap();
    // These are all well-formed fields, so structural validation alone would
    // accept a wrong fingerprint, media digest or member hash.
    for offset in [8, 40, 72, correct.len() - 1] {
        let mut bytes = correct.clone();
        bytes[offset] ^= 0x80;
        fs::write(&path, bytes).unwrap();
        let disc = stream_disc(&cue, &options, &streaming).unwrap();
        assert_eq!(disc.fingerprint(), first);
        assert!(calls.swap(0, Ordering::Relaxed) > 0);
        assert_eq!(fs::read(&path).unwrap(), correct);
    }
    stream_disc(&cue, &options, &streaming).unwrap();
    assert_eq!(calls.swap(0, Ordering::Relaxed), 0);
    streaming.bypass_cache = true;
    assert_eq!(
        stream_disc(&cue, &options, &streaming)
            .unwrap()
            .fingerprint(),
        first
    );
    assert!(calls.load(Ordering::Relaxed) > 0);
}

#[cfg(unix)]
#[test]
fn restored_mtime_and_same_size_replacement_do_not_reuse_stale_identity() {
    use std::os::unix::fs::MetadataExt;
    let dir = tempfile::tempdir().unwrap();
    let cue = authored(dir.path());
    let streaming = policy(dir.path(), false);
    let first = stream_disc(&cue, &ImportOptions::new(), &streaming)
        .unwrap()
        .fingerprint();
    let path = dir.path().join("data.bin");
    let original = fs::metadata(&path).unwrap();
    let restore_time = || {
        fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_times(fs::FileTimes::new().set_modified(original.modified().unwrap()))
            .unwrap();
    };
    // In-place update: only ctime changes in the key.
    fs::write(&path, [0x43; 4 * 2048]).unwrap();
    restore_time();
    assert_eq!(fs::metadata(&path).unwrap().ino(), original.ino());
    let second = stream_disc(&cue, &ImportOptions::new(), &streaming)
        .unwrap()
        .fingerprint();
    assert_ne!(first, second);
    // Keep the old inode alive to guarantee the replacement has another one.
    fs::rename(&path, dir.path().join("old.bin")).unwrap();
    fs::write(&path, [0x44; 4 * 2048]).unwrap();
    restore_time();
    assert_ne!(fs::metadata(&path).unwrap().ino(), original.ino());
    assert_ne!(
        stream_disc(&cue, &ImportOptions::new(), &streaming)
            .unwrap()
            .fingerprint(),
        second
    );
}

#[cfg(unix)]
#[test]
fn pre_epoch_mtime_disables_cache_without_refusing_readable_media() {
    let dir = tempfile::tempdir().unwrap();
    let cue = authored(dir.path());
    fs::File::options()
        .write(true)
        .open(dir.path().join("data.bin"))
        .unwrap()
        .set_times(
            fs::FileTimes::new()
                .set_modified(std::time::UNIX_EPOCH - std::time::Duration::from_secs(2)),
        )
        .unwrap();
    let resident = import_cue(&cue, &ImportOptions::new()).unwrap();
    let streamed = stream_disc(&cue, &ImportOptions::new(), &policy(dir.path(), false)).unwrap();
    compare(&resident, &streamed);
    assert!(!dir.path().join("identities").exists());
}

#[test]
fn raw_iso_sync_is_refused_even_when_size_is_divisible_by_2048() {
    let dir = tempfile::tempdir().unwrap();
    let iso = dir.path().join("raw.iso");
    let mut bytes = vec![0; 128 * 2352];
    bytes[1..11].fill(0xff);
    fs::write(&iso, bytes).unwrap();
    let error = stream_disc(&iso, &ImportOptions::new(), &StreamOptions::default())
        .err()
        .unwrap();
    assert_eq!(error.kind(), ErrorKind::UnsupportedFormat);
    assert!(error.to_string().contains("raw 2352-byte image"));
    fs::write(&iso, []).unwrap();
    let error = stream_disc(&iso, &ImportOptions::new(), &StreamOptions::default())
        .err()
        .unwrap();
    assert_eq!(error.kind(), ErrorKind::InvalidTimeline);
    assert!(
        error.to_string().contains("index 01 is outside its extent"),
        "{error}"
    );
    assert!(!error.to_string().contains("initial pregap"));
}

#[cfg(unix)]
#[test]
fn changing_to_a_pre_epoch_mtime_during_admission_still_refuses_source_changes() {
    let dir = tempfile::tempdir().unwrap();
    let cue = authored(dir.path());
    let mutate = |done, total| {
        if done == total {
            let path = dir.path().join("data.bin");
            fs::write(&path, [0x43; 4 * 2048]).unwrap();
            fs::File::options()
                .write(true)
                .open(path)
                .unwrap()
                .set_times(
                    fs::FileTimes::new()
                        .set_modified(std::time::UNIX_EPOCH - std::time::Duration::from_secs(2)),
                )
                .unwrap();
        }
    };
    let error = stream_disc(
        &cue,
        &ImportOptions::new().with_progress(&mutate),
        &policy(dir.path(), false),
    )
    .err()
    .unwrap();
    assert_eq!(error.kind(), ErrorKind::SourceChanged);
    assert!(!dir.path().join("identities").exists());
}

#[test]
fn preloaded_cue_keeps_data_audio_and_identity_after_source_removal() {
    let dir = tempfile::tempdir().unwrap();
    let cue = authored(dir.path());
    let options = ImportOptions::new();
    let resident = import_cue(&cue, &options).unwrap();
    let mut streaming = policy(dir.path(), false);
    let baseline = stream_disc(&cue, &options, &streaming).unwrap();
    compare(&resident, &baseline);
    streaming.preload = Some(top_content::GamePreload::default());
    let loaded = stream_disc(&cue, &options, &streaming).unwrap();
    assert_eq!(streaming.preload.as_ref().unwrap().fallback(), None);
    assert_eq!(
        loaded.ngcd_evidence_digest(),
        baseline.ngcd_evidence_digest()
    );
    assert_eq!(
        loaded.data_track_user_sha256(),
        baseline.data_track_user_sha256()
    );
    assert_eq!(loaded.fingerprint(), baseline.fingerprint());
    assert_eq!(loaded.toc().media_digest(), baseline.toc().media_digest());
    drop(baseline);
    fs::remove_file(cue).unwrap();
    for file in ["data.bin", "audio.bin"] {
        fs::remove_file(dir.path().join(file)).unwrap();
    }
    compare(&resident, &loaded);
}
