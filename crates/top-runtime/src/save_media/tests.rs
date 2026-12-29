// SPDX-License-Identifier: MPL-2.0
use std::{num::NonZeroU64, sync::Mutex};

use top_host_api::{
    CoreSession, DevicePath, SaveDecl, SaveId, Time,
    saves::{ClockPart, FirstImage, SaveForm, SaveOwner, SaveSize},
};
use top_session::save_set::{Lineage, SaveNotice};
use top_test_pattern::TestPatternSession;

use super::*;
use crate::{EventReceiver, tests::Scratch};

const EEPROM: SaveId = SaveId {
    console: 0,
    decl: 0,
    at: DevicePath::CONSOLE,
};
const FLASH: SaveId = SaveId { decl: 1, ..EEPROM };

struct Session {
    core: TestPatternSession,
    set: SaveSet,
    store: Option<SaveStore>,
    clock: Option<Vec<u8>>,
}

impl RuntimeSession for Session {
    fn core(&mut self) -> &mut dyn CoreSession {
        &mut self.core
    }
    fn cut(&self) -> Time {
        Time::md(0)
    }
    fn ticks_per_second(&self) -> NonZeroU64 {
        NonZeroU64::MIN
    }
    fn saves(&mut self) -> Option<&mut SaveSet> {
        Some(&mut self.set)
    }
    fn take_save_store(&mut self) -> Option<SaveStore> {
        self.store.take()
    }
    fn save_clock(&mut self, _: SaveId, utc: u64) -> Option<Vec<u8>> {
        assert!(utc > 1_600_000_000);
        self.clock.clone()
    }
}

fn files(stem: &str, clock: bool) -> SaveFiles {
    SaveFiles {
        memory: Some(format!("{stem}.sav")),
        clock: clock.then(|| format!("{stem}.rtc")),
    }
}

/// A machine with a console memory of four bytes, "a.sav", and a cartridge with
/// a clock, "b.sav" and "b.rtc".
fn start(dir: &Path) -> Session {
    let mut store = SaveStore::open(dir.to_owned()).unwrap();
    let mut set = SaveSet::new();
    for (id, files) in [(EEPROM, files("a", false)), (FLASH, files("b", true))] {
        let found = store.attach(id, &files, FileSize::Exactly(4)).unwrap();
        set.add(id, found.memory.as_deref().unwrap_or(&[0; 4]));
        if let Some(why) = found.detached {
            set.detach(id, why);
        }
    }
    Session {
        core: TestPatternSession::new(),
        set,
        store: Some(store),
        clock: None,
    }
}

fn media(session: &mut Session) -> SaveMedia {
    SaveMedia::take(session).unwrap().unwrap()
}

fn read(dir: &Path, name: &str) -> Vec<u8> {
    fs::read(dir.join(name)).unwrap()
}

/// The copies of "a.sav", oldest first.
fn copies(dir: &Path) -> Vec<Vec<u8>> {
    let Ok(list) = fs::read_dir(dir.join("backups")) else {
        return Vec::new();
    };
    let mut paths: Vec<_> = list.map(|entry| entry.unwrap().path()).collect();
    paths.retain(|path| path.extension().unwrap() == "sav");
    paths.sort();
    paths
        .into_iter()
        .map(|path| fs::read(path).unwrap())
        .collect()
}

fn failed(events: &EventReceiver) -> usize {
    std::iter::from_fn(|| events.try_recv().ok())
        .filter(|event| matches!(event, Event::SaveFailed(_)))
        .count()
}

#[test]
fn a_session_writes_what_changed_and_the_next_one_reads_it() {
    let dir = Scratch::new();
    let mut session = start(&dir.0);
    let mut media = media(&mut session);
    media.commit(Duration::ZERO, &mut session).unwrap();
    assert!(!dir.0.join("a.sav").exists(), "a first image makes no file");
    session.set.confirm(EEPROM, &[1; 4]);
    media.commit(Duration::ZERO, &mut session).unwrap();
    session.set.confirm(EEPROM, &[2; 4]);
    media.commit(Duration::ZERO, &mut session).unwrap();
    media.close(&mut session).unwrap();
    assert_eq!(read(&dir.0, "a.sav"), [2; 4]);
    assert!(!dir.0.join("b.sav").exists());
    assert_eq!(copies(&dir.0), [[1; 4]], "the first existing file");

    let mut session = start(&dir.0);
    assert_eq!(session.set.image(EEPROM), Some(&[2; 4][..]));
    let mut media = self::media(&mut session);
    for value in 3..6 {
        session.set.confirm(EEPROM, &[value; 4]);
        media.commit(Duration::ZERO, &mut session).unwrap();
    }
    media.close(&mut session).unwrap();
    assert_eq!(copies(&dir.0), [[1; 4], [2; 4]], "one for a session");
}

#[test]
fn a_taken_lock_detaches_until_the_player_keeps_the_saves() {
    let dir = Scratch::new();
    fs::write(dir.0.join("a.sav"), [7; 4]).unwrap();
    let mut first = start(&dir.0);
    let mut second = start(&dir.0);
    assert_eq!(second.set.image(EEPROM), Some(&[7; 4][..]));
    assert_eq!(second.set.detached(EEPROM), Some(DetachReason::Locked));
    let mut theirs = media(&mut first);
    let mut ours = media(&mut second);

    second.set.confirm(EEPROM, &[9; 4]);
    ours.commit(Duration::ZERO, &mut second).unwrap();
    assert!(second.set.keep(EEPROM, &[9; 4]));
    ours.commit(Duration::ZERO, &mut second).unwrap();
    assert_eq!(read(&dir.0, "a.sav"), [7; 4], "still locked");
    assert_eq!(second.set.detached(EEPROM), Some(DetachReason::Locked));

    first.set.confirm(EEPROM, &[8; 4]);
    theirs.commit(Duration::ZERO, &mut first).unwrap();
    theirs.close(&mut first).unwrap();
    assert!(second.set.keep(EEPROM, &[9; 4]));
    ours.commit(Duration::ZERO, &mut second).unwrap();
    ours.close(&mut second).unwrap();
    assert_eq!(read(&dir.0, "a.sav"), [9; 4]);
    assert_eq!(copies(&dir.0), [[7; 4], [8; 4]]);
}

#[test]
fn a_factory_reset_touches_one_medium_and_keeps_a_copy() {
    let dir = Scratch::new();
    for (name, bytes) in [("a.sav", [7; 4]), ("b.sav", [8; 4]), ("b.rtc", [9; 4])] {
        fs::write(dir.0.join(name), bytes).unwrap();
    }
    let mut session = start(&dir.0);
    let media = media(&mut session);
    let error = reset(&dir.0, &files("b", true)).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::ResourceBusy);
    assert_eq!(read(&dir.0, "b.sav"), [8; 4], "a machine has it");
    media.close(&mut session).unwrap();

    assert!(reset(&dir.0, &files("b", true)).unwrap());
    assert!(!dir.0.join("b.sav").exists());
    assert!(!dir.0.join("b.rtc").exists());
    assert_eq!(copies(&dir.0), [[8; 4]]);
    let clock = |entry: &fs::DirEntry| entry.path().extension().unwrap() == "rtc";
    let backups = fs::read_dir(dir.0.join("backups")).unwrap();
    assert_eq!(backups.map(Result::unwrap).filter(clock).count(), 1);
    assert_eq!(read(&dir.0, "a.sav"), [7; 4], "another medium");

    assert!(!reset(&dir.0, &files("b", true)).unwrap(), "no file");
    let session = start(&dir.0);
    assert_eq!(session.set.image(FLASH), Some(&[0; 4][..]));
}

#[test]
fn a_replaced_file_is_left_and_the_player_is_told_once() {
    let dir = Scratch::new();
    let mut session = start(&dir.0);
    let mut media = media(&mut session);
    let (events, inbox) = crate::events::channel();
    // A file that came where there was none, and one that changed.
    fs::write(dir.0.join("a.sav"), [5; 4]).unwrap();
    session.set.confirm(FLASH, &[1; 4]);
    media.commit(Duration::ZERO, &mut session).unwrap();
    fs::write(dir.0.join("b.sav"), [6; 4]).unwrap();
    for id in [EEPROM, FLASH] {
        session.set.confirm(id, &[2; 4]);
    }
    media.commit(Duration::ZERO, &mut session).unwrap();
    session.set.confirm(EEPROM, &[3; 4]);
    media.commit(Duration::ZERO, &mut session).unwrap();
    publish_notices(&mut session, &events);
    assert_eq!(read(&dir.0, "a.sav"), [5; 4]);
    assert_eq!(read(&dir.0, "b.sav"), [6; 4]);
    let told: Vec<_> = std::iter::from_fn(|| inbox.try_recv().ok())
        .map(|event| match event {
            Event::SaveDetached(notice) => (notice.id, notice.detached),
            event => panic!("{event:?}"),
        })
        .collect();
    assert_eq!(
        told,
        [
            (EEPROM, DetachReason::Replaced),
            (FLASH, DetachReason::Replaced)
        ]
    );
    media.close(&mut session).unwrap();
}

#[test]
fn a_replaced_clock_file_keeps_the_memory_from_being_written() {
    let dir = Scratch::new();
    let mut session = start(&dir.0);
    let mut media = media(&mut session);
    session.set.confirm(FLASH, &[1; 4]);
    session.clock = Some(vec![1]);
    media.commit(Duration::ZERO, &mut session).unwrap();
    fs::write(dir.0.join("b.rtc"), [9]).unwrap();
    session.set.confirm(FLASH, &[2; 4]);
    session.clock = Some(vec![2]);
    media.commit(Duration::ZERO, &mut session).unwrap();
    assert_eq!(session.set.detached(FLASH), Some(DetachReason::Replaced));
    assert_eq!(read(&dir.0, "b.sav"), [1; 4]);
    assert_eq!(read(&dir.0, "b.rtc"), [9]);
    media.close(&mut session).unwrap();
}

#[test]
fn a_crash_between_the_copy_and_the_rename_loses_nothing() {
    let dir = Scratch::new();
    fs::write(dir.0.join("a.sav"), [1; 4]).unwrap();
    let mut session = start(&dir.0);
    let store = session.store.take().unwrap();
    let mut media = store
        .start_with(Box::new(|_, _| Err(io::Error::other("no power"))))
        .unwrap();
    session.set.confirm(EEPROM, &[2; 4]);
    for _ in 0..2 {
        assert!(media.commit(Duration::ZERO, &mut session).is_err());
    }
    media.close(&mut session).unwrap();
    assert_eq!(read(&dir.0, "a.sav"), [1; 4]);
    assert_eq!(
        copies(&dir.0),
        [[1; 4]],
        "a second try makes no second copy"
    );
}

#[test]
fn without_a_copy_there_is_no_write() {
    let dir = Scratch::new();
    fs::write(dir.0.join("a.sav"), [1; 4]).unwrap();
    fs::write(dir.0.join("backups"), b"in the way").unwrap();
    let mut session = start(&dir.0);
    let mut media = media(&mut session);
    session.set.confirm(EEPROM, &[2; 4]);
    let error = media.commit(Duration::ZERO, &mut session).unwrap_err();
    assert_eq!(
        crate::save_error_path(&error),
        Some(dir.0.join("a.sav").as_path())
    );
    assert_eq!(read(&dir.0, "a.sav"), [1; 4]);
    media.close(&mut session).unwrap();
}

#[test]
fn a_write_that_failed_after_the_rename_is_not_taken_for_a_foreign_one() {
    let dir = Scratch::new();
    let mut session = start(&dir.0);
    let mut fail = true;
    let store = session.store.take().unwrap();
    let mut media = store
        .start_with(Box::new(move |path, bytes| {
            fs::write(path, bytes)?;
            if path.extension().unwrap() == "rtc" && std::mem::take(&mut fail) {
                return Err(io::Error::other("no sync"));
            }
            Ok(())
        }))
        .unwrap();
    session.set.confirm(FLASH, &[1; 4]);
    session.clock = Some(vec![1]);
    assert!(media.commit(Duration::ZERO, &mut session).is_err());
    session.clock = Some(vec![2]);
    media.commit(Duration::ZERO, &mut session).unwrap();
    assert_eq!(session.set.detached(FLASH), None);
    assert_eq!(read(&dir.0, "b.rtc"), [2]);
    media.close(&mut session).unwrap();
}

#[test]
fn the_clock_part_follows_the_memory_and_goes_at_a_commit() {
    let dir = Scratch::new();
    let mut session = start(&dir.0);
    let order = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&order);
    let store = session.store.take().unwrap();
    let mut media = store
        .start_with(Box::new(move |path, bytes| {
            let extension = path.extension().unwrap().to_str().unwrap().to_owned();
            seen.lock().unwrap().push(extension);
            atomic_replace(path, bytes)
        }))
        .unwrap();
    session.set.confirm(FLASH, &[1; 4]);
    media.commit(Duration::ZERO, &mut session).unwrap();
    assert!(!dir.0.join("b.rtc").exists(), "the encoder said keep");
    session.clock = Some(vec![1]);
    media.commit(Duration::ZERO, &mut session).unwrap();
    assert_eq!(read(&dir.0, "b.rtc"), [1], "the memory is the same");
    session.clock = Some(vec![2]);
    session.set.confirm(FLASH, &[2; 4]);
    media.commit(Duration::ZERO, &mut session).unwrap();
    assert_eq!(*order.lock().unwrap(), ["sav", "rtc", "sav", "rtc"]);

    session.set.detach(FLASH, DetachReason::Loaded);
    session.clock = Some(vec![3]);
    media.commit(Duration::ZERO, &mut session).unwrap();
    assert_eq!(read(&dir.0, "b.rtc"), [2], "a detached one rests");
    media.close(&mut session).unwrap();
}

#[test]
fn a_file_that_does_not_fit_is_named_and_stays() {
    let dir = Scratch::new();
    let path = dir.0.join("a.sav");
    fs::write(&path, [1; 5]).unwrap();
    let mut store = SaveStore::open(dir.0.clone()).unwrap();
    let error = store
        .attach(EEPROM, &files("a", false), FileSize::Exactly(4))
        .unwrap_err();
    assert_eq!(crate::save_error_path(&error), Some(path.as_path()));
    drop(store);

    // The player starts without it.
    let mut store = SaveStore::open(SaveFolder {
        path: dir.0.clone(),
        leave_unfit: true,
    })
    .unwrap();
    let found = store
        .attach(EEPROM, &files("a", false), FileSize::Exactly(4))
        .unwrap();
    assert_eq!(found.detached, Some(DetachReason::Unfit));
    assert!(found.memory.is_none());
    assert!(
        store
            .attach(EEPROM, &files("a", false), FileSize::UpTo(5))
            .is_err(),
        "attached already"
    );
    let mut set = SaveSet::new();
    set.add(EEPROM, &[0; 4]);
    set.detach(EEPROM, DetachReason::Unfit);
    let mut session = Session {
        core: TestPatternSession::new(),
        set,
        store: Some(store),
        clock: None,
    };
    let mut media = media(&mut session);
    session.set.confirm(EEPROM, &[2; 4]);
    media.commit(Duration::ZERO, &mut session).unwrap();
    assert_eq!(read(&dir.0, "a.sav"), [1; 5]);
    assert!(session.set.keep(EEPROM, &[2; 4]));
    media.commit(Duration::ZERO, &mut session).unwrap();
    media.close(&mut session).unwrap();
    assert_eq!(read(&dir.0, "a.sav"), [2; 4]);
    assert_eq!(copies(&dir.0), [[1; 5]]);
}

#[test]
fn a_medium_is_written_when_it_rests_and_at_the_latest_after_three_seconds() {
    let dir = Scratch::new();
    let mut session = start(&dir.0);
    let mut media = media(&mut session);
    let (events, _inbox) = crate::events::channel();
    let ms = Duration::from_millis;
    // One change, and nothing before half a second is over.
    session.set.confirm(EEPROM, &[1; 4]);
    media.poll(ms(0), &mut session, &events).unwrap();
    assert_eq!(media.deadline(), Some(ms(500)));
    media.poll(ms(499), &mut session, &events).unwrap();
    assert!(media.under_way.is_empty());
    media.poll(ms(500), &mut session, &events).unwrap();
    assert!(media.under_way.contains(&EEPROM.into()));
    assert_eq!(media.deadline(), None);
    media.settle(ms(500), &mut session, &events);
    assert_eq!(read(&dir.0, "a.sav"), [1; 4]);
    // A guest that writes all the time.
    for step in 0..30_u8 {
        session.set.confirm(EEPROM, &[step + 2; 4]);
        media
            .poll(ms(1000 + u64::from(step) * 100), &mut session, &events)
            .unwrap();
        assert!(media.under_way.is_empty(), "{step}");
    }
    assert_eq!(media.deadline(), Some(ms(4000)));
    media.poll(ms(4000), &mut session, &events).unwrap();
    assert!(media.under_way.contains(&EEPROM.into()));
    // What comes back in time needs no write.
    media.settle(ms(4000), &mut session, &events);
    session.set.confirm(EEPROM, &[0; 4]);
    media.poll(ms(5000), &mut session, &events).unwrap();
    session.set.confirm(EEPROM, &[31; 4]);
    media.poll(ms(9000), &mut session, &events).unwrap();
    assert_eq!(media.deadline(), None);
    media.close(&mut session).unwrap();
}

#[test]
fn a_failing_medium_is_tried_less_and_less_and_holds_up_no_other() {
    let dir = Scratch::new();
    let mut session = start(&dir.0);
    let store = session.store.take().unwrap();
    let mut media = store
        .start_with(Box::new(|path, bytes| {
            if path.file_name().unwrap() == "a.sav" {
                return Err(io::Error::other("bad sector"));
            }
            atomic_replace(path, bytes)
        }))
        .unwrap();
    let (events, inbox) = crate::events::channel();
    for id in [EEPROM, FLASH] {
        session.set.confirm(id, &[1; 4]);
    }
    let mut now = Duration::ZERO;
    media.poll(now, &mut session, &events).unwrap();
    now += REST;
    for (times, pause) in (1..).zip([1, 2, 4, 8, 16, 32, 60, 60]) {
        media.poll(now, &mut session, &events).unwrap();
        assert!(media.under_way.contains(&EEPROM.into()), "{times}");
        media.settle(now, &mut session, &events);
        assert_eq!((media.failures(), failed(&inbox)), (times, 1));
        media.poll(now, &mut session, &events).unwrap();
        now += Duration::from_secs(pause);
        assert_eq!(media.deadline(), Some(now));
    }
    assert_eq!(read(&dir.0, "b.sav"), [1; 4]);
    media.close(&mut session).unwrap();
}

const CARD: [SaveDecl; 1] = [SaveDecl {
    key: "card",
    label: "Memory card",
    owner: SaveOwner::Unit,
    size: SaveSize::Fixed(4),
    form: SaveForm::Raw,
    clock: ClockPart::None,
    extension: "mcr",
    first: FirstImage::Fill(0),
}];

/// The card with this number, for slot 2 or 3.
fn card(number: u8, slot: u8) -> Unit {
    let at = SaveId {
        console: 0,
        decl: 0,
        at: DevicePath::port(slot.into()),
    };
    Unit::new("vb", &CARD, at, 1, [number; 16], false).unwrap()
}

/// What the driver and a session do with a card that goes in.
fn put_in(
    media: &mut SaveMedia,
    session: &mut Session,
    unit: &Unit,
    events: &EventSender,
) -> Vec<u8> {
    let found = media
        .open_unit(unit, Duration::ZERO, session, events)
        .unwrap();
    let image = found.memory.unwrap_or_else(|| unit.first.clone());
    assert!(session.set.put_in(unit.at, unit.tag, &image));
    if let Some(why) = found.detached {
        session.set.detach(SaveKey::Unit(unit.tag), why);
    }
    image
}

/// Whether another machine could have the card now.
fn free(dir: &Path, unit: &Unit) -> bool {
    let name = unit.files.memory.as_ref().unwrap();
    matches!(lock(&dir.join(name)), Lock::Held { .. })
}

#[test]
fn a_card_is_locked_while_it_is_in_and_until_its_last_bytes_are_written() {
    let dir = Scratch::new();
    let mut session = start(&dir.0);
    let mut media = media(&mut session);
    let (events, _inbox) = crate::events::channel();
    let one = card(1, 2);
    let name = one.files.memory.clone().unwrap();
    assert_eq!(put_in(&mut media, &mut session, &one, &events), [0; 4]);
    media.poll(Duration::ZERO, &mut session, &events).unwrap();
    assert!(!free(&dir.0, &one));

    // Out with bytes that wait: written at once, although they did not rest.
    session.set.confirm(one.at, &[1; 4]);
    assert_eq!(session.set.take_out(one.at), Some(one.tag));
    media.poll(Duration::ZERO, &mut session, &events).unwrap();
    assert!(media.under_way.contains(&SaveKey::Unit(one.tag)));
    media.settle(Duration::ZERO, &mut session, &events);
    assert_eq!(read(&dir.0, &name), [1; 4]);
    assert!(!free(&dir.0, &one));
    media.poll(Duration::ZERO, &mut session, &events).unwrap();
    media.settle(Duration::ZERO, &mut session, &events);
    assert!(free(&dir.0, &one));
    assert_eq!(session.set.image(SaveKey::Unit(one.tag)), None);

    // Another machine wrote it since. In the other slot it has those bytes.
    fs::write(dir.0.join(&name), [2; 4]).unwrap();
    let one = card(1, 3);
    assert_eq!(put_in(&mut media, &mut session, &one, &events), [2; 4]);
    session.set.confirm(one.at, &[3; 4]);
    media.commit(Duration::ZERO, &mut session).unwrap();
    media.close(&mut session).unwrap();
    assert_eq!(read(&dir.0, &name), [3; 4]);
    assert!(free(&dir.0, &one));
}

#[test]
fn a_card_that_comes_back_early_has_the_bytes_of_the_session() {
    let dir = Scratch::new();
    let mut session = start(&dir.0);
    let mut media = media(&mut session);
    let (events, _inbox) = crate::events::channel();
    let one = card(1, 2);
    put_in(&mut media, &mut session, &one, &events);
    session.set.confirm(one.at, &[1; 4]);
    session.set.take_out(one.at);
    assert_eq!(put_in(&mut media, &mut session, &one, &events), [1; 4]);
    assert!(session.set.detached(SaveKey::Unit(one.tag)).is_none());
    // Out again, written, and back while the file is still closing.
    session.set.take_out(one.at);
    media.poll(Duration::ZERO, &mut session, &events).unwrap();
    media.settle(Duration::ZERO, &mut session, &events);
    media.poll(Duration::ZERO, &mut session, &events).unwrap();
    assert!(media.under_way.contains(&SaveKey::Unit(one.tag)));
    assert_eq!(put_in(&mut media, &mut session, &one, &events), [1; 4]);
    assert!(session.set.detached(SaveKey::Unit(one.tag)).is_none());
    media.close(&mut session).unwrap();
}

#[test]
fn a_card_that_does_not_go_in_leaves_nothing_open() {
    let dir = Scratch::new();
    let mut session = start(&dir.0);
    let mut media = media(&mut session);
    let (events, _inbox) = crate::events::channel();
    let one = card(1, 2);
    // The machine refuses it.
    media
        .open_unit(&one, Duration::ZERO, &mut session, &events)
        .unwrap();
    media.refused(one.tag, &mut session).unwrap();
    media.settle(Duration::ZERO, &mut session, &events);
    assert!(free(&dir.0, &one));
    // A file of another length stays as it is.
    let path = dir.0.join(one.files.memory.as_ref().unwrap());
    fs::write(&path, [9; 3]).unwrap();
    let error = media
        .open_unit(&one, Duration::ZERO, &mut session, &events)
        .unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    assert!(free(&dir.0, &one));
    // Another machine has it: it goes in and is written nowhere.
    fs::write(&path, [4; 4]).unwrap();
    let other = lock(&path);
    assert_eq!(put_in(&mut media, &mut session, &one, &events), [4; 4]);
    assert_eq!(
        session.set.detached(SaveKey::Unit(one.tag)),
        Some(DetachReason::Locked)
    );
    session.set.confirm(one.at, &[5; 4]);
    media.commit(Duration::ZERO, &mut session).unwrap();
    assert_eq!(fs::read(&path).unwrap(), [4; 4]);
    drop(other);
    media.close(&mut session).unwrap();
}

/// A session that captures a clock/sidecar snapshot per confirmed revision,
/// mirroring ADR-0070 §3.1 media with a `ClockPart::Beside` file.
struct RevisionSession {
    core: TestPatternSession,
    set: SaveSet,
    store: Option<SaveStore>,
    live_clock: Option<Vec<u8>>,
    snapshots: BTreeMap<u64, (Vec<u8>, Vec<u8>)>,
    requested: Vec<(u64, Vec<u8>)>,
}

impl RevisionSession {
    fn start(dir: &Path, sidecar: &[u8], initial_clock: Option<Vec<u8>>) -> Self {
        let mut store = SaveStore::open(dir.to_owned()).unwrap();
        let mut set = SaveSet::new();
        let found = store
            .attach(FLASH, &files("b", true), FileSize::Exactly(4))
            .unwrap();
        set.add_with_sidecar(FLASH, found.memory.as_deref().unwrap_or(&[0; 4]), sidecar);
        if let Some(why) = found.detached {
            set.detach(FLASH, why);
        }
        let mut snapshots = BTreeMap::new();
        if let Some(clock) = initial_clock.clone() {
            snapshots.insert(0, (sidecar.to_vec(), clock));
        }
        Self {
            core: TestPatternSession::new(),
            set,
            store: Some(store),
            live_clock: initial_clock,
            snapshots,
            requested: Vec::new(),
        }
    }

    fn confirm(&mut self, image: &[u8], sidecar: &[u8], clock: Vec<u8>) {
        self.live_clock = Some(clock.clone());
        self.set.confirm_with_sidecar(FLASH, image, sidecar);
        if self.set.detached(FLASH).is_none()
            && let Some(revision) = self.set.revision(FLASH)
        {
            self.snapshots.insert(revision, (sidecar.to_vec(), clock));
        }
    }

    fn touch_clock(&mut self, clock: Vec<u8>) {
        self.live_clock = Some(clock.clone());
        self.set.touch(FLASH);
        if self.set.detached(FLASH).is_none()
            && let Some(revision) = self.set.revision(FLASH)
            && let Some(sidecar) = self.set.sidecar(FLASH).map(<[u8]>::to_vec)
        {
            self.snapshots.insert(revision, (sidecar, clock));
        }
    }
}

impl RuntimeSession for RevisionSession {
    fn core(&mut self) -> &mut dyn CoreSession {
        &mut self.core
    }
    fn cut(&self) -> Time {
        Time::md(0)
    }
    fn ticks_per_second(&self) -> NonZeroU64 {
        NonZeroU64::MIN
    }
    fn saves(&mut self) -> Option<&mut SaveSet> {
        Some(&mut self.set)
    }
    fn take_save_store(&mut self) -> Option<SaveStore> {
        self.store.take()
    }
    fn save_clock(&mut self, _: SaveId, utc: u64) -> Option<Vec<u8>> {
        assert!(utc > 1_600_000_000);
        self.live_clock.clone()
    }
    fn save_clock_revision(
        &mut self,
        _: SaveId,
        revision: u64,
        sidecar: &[u8],
        utc: u64,
    ) -> Option<Vec<u8>> {
        assert!(utc > 1_600_000_000);
        self.requested.push((revision, sidecar.to_vec()));
        let (expected_sidecar, clock) = self.snapshots.get(&revision)?;
        assert_eq!(sidecar, expected_sidecar.as_slice());
        Some(clock.clone())
    }
    fn save_kept(&mut self, _: SaveId, revision: u64) {
        if let Some(clock) = self.live_clock.clone()
            && let Some(sidecar) = self.set.sidecar(FLASH).map(<[u8]>::to_vec)
        {
            self.snapshots.insert(revision, (sidecar, clock));
        }
    }
}

#[test]
fn a_retried_offer_pairs_with_its_original_clock_revision() {
    let dir = Scratch::new();
    let mut session = RevisionSession::start(&dir.0, &[0x00, 0x00], None);
    let writes = Arc::new(Mutex::new(Vec::<(String, Vec<u8>)>::new()));
    let seen = Arc::clone(&writes);
    let mut fail_first_sav = true;
    let store = session.store.take().unwrap();
    let mut media = store
        .start_with(Box::new(move |path, bytes| {
            let ext = path.extension().unwrap().to_str().unwrap().to_owned();
            seen.lock().unwrap().push((ext.clone(), bytes.to_vec()));
            if ext == "sav" && std::mem::take(&mut fail_first_sav) {
                return Err(io::Error::other("transient failure"));
            }
            atomic_replace(path, bytes)
        }))
        .unwrap();
    let (events, _inbox) = crate::events::channel();

    // Confirm revision 1 and start its write, which fails on the first attempt.
    session.confirm(&[1; 4], &[0x11, 0x22], vec![10, 0x11, 0x22]);
    media.poll(Duration::ZERO, &mut session, &events).unwrap();
    media.poll(REST, &mut session, &events).unwrap();
    assert!(media.under_way.contains(&FLASH.into()));

    // Before revision 1 finishes, guest advances to revision 2.
    session.confirm(&[2; 4], &[0x33, 0x44], vec![20, 0x33, 0x44]);
    media.settle(REST, &mut session, &events);
    assert_eq!(session.set.pending_revision(FLASH), Some(1));
    assert_eq!(session.set.revision(FLASH), Some(2));

    // Commit retries revision 1 with revision 1's clock, then writes revision 2.
    media.commit(REST, &mut session).unwrap();
    media.close(&mut session).unwrap();

    assert_eq!(
        session.requested,
        [
            (1, vec![0x11, 0x22]),
            (1, vec![0x11, 0x22]),
            (2, vec![0x33, 0x44]),
        ]
    );
    assert_eq!(
        *writes.lock().unwrap(),
        [
            ("sav".to_owned(), vec![1; 4]),
            ("sav".to_owned(), vec![1; 4]),
            ("rtc".to_owned(), vec![10, 0x11, 0x22]),
            ("sav".to_owned(), vec![2; 4]),
            ("rtc".to_owned(), vec![20, 0x33, 0x44]),
        ]
    );
    assert_eq!(read(&dir.0, "b.sav"), [2; 4]);
    assert_eq!(read(&dir.0, "b.rtc"), [20, 0x33, 0x44]);
}

#[test]
fn a_default_clock_encoder_suppresses_stale_clock_on_retry_and_preload_flush() {
    let dir = Scratch::new();
    let mut session = start(&dir.0);
    let writes = Arc::new(Mutex::new(Vec::<(String, Vec<u8>)>::new()));
    let seen = Arc::clone(&writes);
    let mut fail_first_sav = true;
    let store = session.store.take().unwrap();
    let mut media = store
        .start_with(Box::new(move |path, bytes| {
            let ext = path.extension().unwrap().to_str().unwrap().to_owned();
            seen.lock().unwrap().push((ext.clone(), bytes.to_vec()));
            if ext == "sav" && std::mem::take(&mut fail_first_sav) {
                return Err(io::Error::other("transient failure"));
            }
            atomic_replace(path, bytes)
        }))
        .unwrap();
    let (events, _inbox) = crate::events::channel();

    // Revision 1 fails while revision 2 moves the live clock forward.
    session.set.confirm(FLASH, &[1; 4]);
    session.clock = Some(vec![11]);
    media.poll(Duration::ZERO, &mut session, &events).unwrap();
    media.poll(REST, &mut session, &events).unwrap();
    session.set.confirm(FLASH, &[2; 4]);
    session.clock = Some(vec![22]);
    media.settle(REST, &mut session, &events);

    // Retry of revision 1 must not pair live clock [22] with RAM [1; 4];
    // pass 1 then flushes revision 2 with [22].
    media.commit(REST, &mut session).unwrap();
    assert_eq!(
        *writes.lock().unwrap(),
        [
            ("sav".to_owned(), vec![1; 4]),
            ("sav".to_owned(), vec![1; 4]),
            ("sav".to_owned(), vec![2; 4]),
            ("rtc".to_owned(), vec![22]),
        ]
    );

    // Pre-load flush after foreign detach must not write the foreign live clock.
    session.set.confirm(FLASH, &[3; 4]);
    session.clock = Some(vec![33]);
    session.set.restored(FLASH, &[9; 4], Lineage::Foreign);
    session.clock = Some(vec![99]);
    media.commit(REST, &mut session).unwrap();
    media.close(&mut session).unwrap();

    assert_eq!(read(&dir.0, "b.sav"), [3; 4]);
    assert_eq!(read(&dir.0, "b.rtc"), [22]);
}

#[test]
fn a_preload_flush_after_foreign_detach_uses_preload_clock_snapshot() {
    let dir = Scratch::new();
    fs::write(dir.0.join("b.sav"), [0; 4]).unwrap();
    fs::write(dir.0.join("b.rtc"), [10, 0x00]).unwrap();
    let mut session = RevisionSession::start(&dir.0, &[0x00], Some(vec![10, 0x00]));
    let mut media = SaveMedia::take(&mut session).unwrap().unwrap();

    // Pre-load confirmed change waits in SaveSet.
    session.confirm(&[1; 4], &[0x11], vec![11, 0x11]);

    // Foreign savestate loads and detaches before the pre-load write reaches disk.
    session.live_clock = Some(vec![99, 0x99]);
    session
        .set
        .restored_with_sidecar(FLASH, &[9; 4], &[0x99], Lineage::Foreign);
    assert_eq!(session.set.detached(FLASH), Some(DetachReason::Loaded));

    // Further detached gameplay must not overwrite the pre-load snapshot or disk.
    session.confirm(&[8; 4], &[0x88], vec![88, 0x88]);
    media.commit(Duration::ZERO, &mut session).unwrap();
    assert_eq!(session.requested, [(1, vec![0x11])]);
    assert_eq!(read(&dir.0, "b.sav"), [1; 4]);
    assert_eq!(read(&dir.0, "b.rtc"), [11, 0x11]);

    // Later commits keep disk frozen on the flushed pre-load state.
    session.confirm(&[7; 4], &[0x77], vec![77, 0x77]);
    media.commit(Duration::ZERO, &mut session).unwrap();
    media.close(&mut session).unwrap();
    assert_eq!(read(&dir.0, "b.sav"), [1; 4]);
    assert_eq!(read(&dir.0, "b.rtc"), [11, 0x11]);
}

#[test]
fn a_foreign_load_with_identical_ram_and_different_sidecar_leaves_host_sidecar_intact() {
    let dir = Scratch::new();
    let host_ram = [1; 4];
    let host_settings = [0xAA, 0xBB, 0xCC, 0xDD];
    let host_rtc = vec![10, 0xAA, 0xBB, 0xCC, 0xDD];
    fs::write(dir.0.join("b.sav"), host_ram).unwrap();
    fs::write(dir.0.join("b.rtc"), &host_rtc).unwrap();

    let mut session = RevisionSession::start(&dir.0, &host_settings, Some(host_rtc.clone()));
    let mut media = SaveMedia::take(&mut session).unwrap().unwrap();

    // Imported state has identical RAM bytes but different SMPC settings bytes.
    let foreign_settings = [0x01, 0x02, 0x03, 0x04];
    session.live_clock = Some(vec![55, 0x01, 0x02, 0x03, 0x04]);
    session
        .set
        .restored_with_sidecar(FLASH, &host_ram, &foreign_settings, Lineage::Foreign);
    assert_eq!(session.set.detached(FLASH), Some(DetachReason::Loaded));
    assert_eq!(
        session.set.take_notice(),
        Some(SaveNotice {
            id: FLASH,
            detached: DetachReason::Loaded,
        })
    );

    // Committing while detached leaves both host RAM and host sidecar untouched.
    session.confirm(
        &[2; 4],
        &[0x05, 0x06, 0x07, 0x08],
        vec![66, 0x05, 0x06, 0x07, 0x08],
    );
    media.commit(Duration::ZERO, &mut session).unwrap();
    assert_eq!(read(&dir.0, "b.sav"), host_ram);
    assert_eq!(read(&dir.0, "b.rtc"), host_rtc);

    // Explicitly keeping the detached saves backs up and replaces both files.
    assert!(session.set.keep(FLASH, &[2; 4]));
    let kept_revision = session.set.revision(FLASH).unwrap();
    session.save_kept(FLASH, kept_revision);
    media.commit(Duration::ZERO, &mut session).unwrap();
    media.close(&mut session).unwrap();

    assert_eq!(read(&dir.0, "b.sav"), [2; 4]);
    assert_eq!(read(&dir.0, "b.rtc"), [66, 0x05, 0x06, 0x07, 0x08]);
}

#[test]
fn a_clock_touch_behind_a_failed_retry_writes_both_revisions_in_order() {
    let dir = Scratch::new();
    let mut session = RevisionSession::start(&dir.0, &[0x00], None);
    let writes = Arc::new(Mutex::new(Vec::<(String, Vec<u8>)>::new()));
    let seen = Arc::clone(&writes);
    let mut fail_first_sav = true;
    let store = session.store.take().unwrap();
    let mut media = store
        .start_with(Box::new(move |path, bytes| {
            let ext = path.extension().unwrap().to_str().unwrap().to_owned();
            seen.lock().unwrap().push((ext.clone(), bytes.to_vec()));
            if ext == "sav" && std::mem::take(&mut fail_first_sav) {
                return Err(io::Error::other("transient failure"));
            }
            atomic_replace(path, bytes)
        }))
        .unwrap();
    let (events, _inbox) = crate::events::channel();

    // Revision 1 starts writing and fails while a clock-only touch bumps to rev 2.
    session.confirm(&[1; 4], &[0x11], vec![10, 0x11]);
    media.poll(Duration::ZERO, &mut session, &events).unwrap();
    media.poll(REST, &mut session, &events).unwrap();
    session.touch_clock(vec![20, 0x11]);
    media.settle(REST, &mut session, &events);
    assert_eq!(session.set.pending_revision(FLASH), Some(1));
    assert_eq!(session.set.revision(FLASH), Some(2));

    // Commit retries revision 1 with rev 1's clock, then flushes rev 2's clock.
    media.commit(REST, &mut session).unwrap();
    media.close(&mut session).unwrap();

    assert_eq!(
        session.requested,
        [(1, vec![0x11]), (1, vec![0x11]), (2, vec![0x11])]
    );
    assert_eq!(
        *writes.lock().unwrap(),
        [
            ("sav".to_owned(), vec![1; 4]),
            ("sav".to_owned(), vec![1; 4]),
            ("rtc".to_owned(), vec![10, 0x11]),
            ("rtc".to_owned(), vec![20, 0x11]),
        ]
    );
    assert_eq!(read(&dir.0, "b.sav"), [1; 4]);
    assert_eq!(read(&dir.0, "b.rtc"), [20, 0x11]);
}

#[test]
fn sector_writes_survive_restart_and_a_foreign_load_waits_for_keep() {
    use top_overlay::{Geometry, SectorPool};

    let dir = Scratch::new();
    let original = dir.0.join("original.bin");
    let base: Vec<u8> = (0_u32..16).flat_map(|i| digest(&i.to_be_bytes())).collect();
    fs::write(&original, &base).unwrap();
    let source = crate::attachment::image_medium("card", &base);
    let geometry = Geometry::new(source.size, 256, 1).unwrap();
    let files = SaveFiles {
        memory: Some("card.topw".into()),
        clock: None,
    };
    let mut store = SaveStore::open(dir.0.clone()).unwrap();
    let attached = store
        .attach_sector_overlay(FLASH, &files, "test", &source, geometry)
        .unwrap();
    assert!(attached.memory.is_none());
    let mut pool = SectorPool::new(geometry).unwrap();
    let mut first = vec![0];
    first.extend_from_slice(pool.body());
    let mut set = SaveSet::new();
    set.add(FLASH, &first);
    let mut session = Session {
        core: TestPatternSession::new(),
        set,
        store: Some(store),
        clock: None,
    };
    let mut writer = media(&mut session);
    writer.commit(Duration::ZERO, &mut session).unwrap();
    assert!(!dir.0.join("card.topw").exists());
    let mut data = base[256..].to_vec();
    data[8] ^= 1;
    pool.write(1, &data, |_| Some(&base[256..])).unwrap();
    assert_eq!(pool.body().len(), geometry.max_body() as usize);
    let mut changed = vec![1];
    changed.extend_from_slice(pool.body());
    session.set.confirm(FLASH, &changed);
    writer.commit(Duration::ZERO, &mut session).unwrap();
    let saved = read(&dir.0, "card.topw");
    assert!(
        !base
            .windows(16)
            .any(|chunk| saved.windows(16).any(|window| window == chunk))
    );
    writer.close(&mut session).unwrap();

    let mut reopened = SaveStore::open(dir.0.clone()).unwrap();
    let second_slot = crate::attachment::image_medium("card.2", &base);
    let mounted = reopened
        .attach_sector_overlay(FLASH, &files, "test", &second_slot, geometry)
        .unwrap();
    assert_eq!(mounted.memory.as_deref(), Some(changed.as_slice()));
    session.store = Some(reopened);
    session.set = SaveSet::new();
    session.set.add(FLASH, mounted.memory.as_ref().unwrap());
    let mut writer = media(&mut session);
    session.set.restored(FLASH, &first, Lineage::Foreign);
    writer.commit(Duration::ZERO, &mut session).unwrap();
    assert_eq!(read(&dir.0, "card.topw"), saved);
    assert!(session.set.keep(FLASH, &first));
    writer.commit(Duration::ZERO, &mut session).unwrap();
    writer.close(&mut session).unwrap();
    let backup = fs::read_dir(dir.0.join("backups"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap();
    assert_eq!(fs::read(backup.path()).unwrap(), saved);
    let mut store = SaveStore::open(dir.0.clone()).unwrap();
    let found = store
        .attach_sector_overlay(FLASH, &files, "test", &source, geometry)
        .unwrap();
    assert_eq!(found.memory, Some(first));
    drop(store);
    assert!(reset(&dir.0, &files).unwrap());
    assert_eq!(fs::read(original).unwrap(), base);
}

#[test]
fn a_sector_file_of_another_base_is_named_released_and_left_intact() {
    use top_overlay::{Geometry, SectorPool};

    let dir = Scratch::new();
    let files = SaveFiles {
        memory: Some("card.topw".into()),
        clock: Some("card.rtc".into()),
    };
    let source = crate::attachment::image_medium("card", &[1; 8]);
    let other = crate::attachment::image_medium("card", &[2; 8]);
    let geometry = Geometry::new(source.size, 4, 2).unwrap();
    let mut store = SaveStore::open(dir.0.clone()).unwrap();
    store
        .attach_sector_overlay(FLASH, &files, "test", &source, geometry)
        .unwrap();
    let mut image = vec![0];
    image.extend_from_slice(SectorPool::new(geometry).unwrap().body());
    let overlay = store.media[&SaveKey::Place(FLASH)]
        .overlay
        .as_ref()
        .unwrap();
    let saved = overlay.encode(&image).unwrap();
    let path = dir.0.join("card.topw");
    fs::write(&path, &saved).unwrap();
    fs::write(dir.0.join("card.rtc"), b"clock").unwrap();
    drop(store);

    let mut store = SaveStore::open(dir.0.clone()).unwrap();
    let error = store
        .attach_sector_overlay(FLASH, &files, "test", &other, geometry)
        .unwrap_err();
    assert_eq!(crate::save_error_path(&error), Some(path.as_path()));
    let retry = store
        .attach_sector_overlay(FLASH, &files, "test", &source, geometry)
        .unwrap();
    assert_eq!(retry.detached, None);
    assert_eq!(retry.memory, Some(image));
    assert_eq!(retry.clock.as_deref(), Some(&b"clock"[..]));
    drop(store);
    let mut store = SaveStore::open(SaveFolder {
        path: dir.0.clone(),
        leave_unfit: true,
    })
    .unwrap();
    let found = store
        .attach_sector_overlay(FLASH, &files, "test", &other, geometry)
        .unwrap();
    assert_eq!(found.detached, Some(DetachReason::Unfit));
    assert!(found.memory.is_none());
    assert!(found.clock.is_none());
    assert_eq!(read(&dir.0, "card.rtc"), b"clock");
    assert_eq!(fs::read(path).unwrap(), saved);
}

#[test]
fn sector_attachments_check_the_geometry_and_preserve_an_external_replacement() {
    use top_overlay::{Geometry, SectorPool};

    let dir = Scratch::new();
    let files = SaveFiles {
        memory: Some("card.topw".into()),
        clock: None,
    };
    let clock_only = SaveFiles {
        memory: None,
        clock: Some("card.rtc".into()),
    };
    let base = crate::attachment::image_medium("card", &[0; 8]);
    let geometry = Geometry::new(base.size, 4, 2).unwrap();
    let mut store = SaveStore::open(dir.0.clone()).unwrap();
    let short = Geometry::new(4, 4, 1).unwrap();
    for (names, layout) in [(&clock_only, geometry), (&files, short)] {
        let error = store
            .attach_sector_overlay(FLASH, names, "test", &base, layout)
            .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    }
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 0);
    store
        .attach_sector_overlay(FLASH, &files, "test", &base, geometry)
        .unwrap();
    let mut image = vec![0];
    image.extend_from_slice(SectorPool::new(geometry).unwrap().body());
    let mut set = SaveSet::new();
    set.add(FLASH, &image);
    let mut session = Session {
        core: TestPatternSession::new(),
        set,
        store: Some(store),
        clock: None,
    };
    let mut writer = media(&mut session);
    image[0] = 1;
    session.set.confirm(FLASH, &image);
    writer.commit(Duration::ZERO, &mut session).unwrap();
    fs::write(dir.0.join("card.topw"), b"replacement").unwrap();
    image[0] = 0;
    session.set.confirm(FLASH, &image);
    writer.commit(Duration::ZERO, &mut session).unwrap();
    assert_eq!(session.set.detached(FLASH), Some(DetachReason::Replaced));
    writer.close(&mut session).unwrap();
    assert_eq!(read(&dir.0, "card.topw"), b"replacement");
}

struct ClockedUnitSession {
    core: TestPatternSession,
    set: SaveSet,
    store: Option<SaveStore>,
    clocks: BTreeMap<SaveKey, Vec<u8>>,
    revisions: BTreeMap<(SaveKey, u64), Vec<u8>>,
    forgotten: Vec<UnitTag>,
}

impl ClockedUnitSession {
    fn new(dir: &Path) -> Self {
        Self {
            core: TestPatternSession::new(),
            set: SaveSet::new(),
            store: Some(SaveStore::open(dir.to_owned()).unwrap()),
            clocks: BTreeMap::new(),
            revisions: BTreeMap::new(),
            forgotten: Vec::new(),
        }
    }

    fn confirm(&mut self, id: SaveId, tag: UnitTag, image: &[u8], clock: Vec<u8>) {
        let key = SaveKey::Unit(tag);
        self.set.confirm(id, image);
        let rev = self.set.revision(key).unwrap();
        self.clocks.insert(key, clock.clone());
        self.revisions.insert((key, rev), clock);
    }
}

impl RuntimeSession for ClockedUnitSession {
    fn core(&mut self) -> &mut dyn CoreSession {
        &mut self.core
    }
    fn cut(&self) -> Time {
        Time::md(0)
    }
    fn ticks_per_second(&self) -> NonZeroU64 {
        NonZeroU64::MIN
    }
    fn saves(&mut self) -> Option<&mut SaveSet> {
        Some(&mut self.set)
    }
    fn take_save_store(&mut self) -> Option<SaveStore> {
        self.store.take()
    }
    fn save_clock_key(&mut self, key: SaveKey, _: u64) -> Option<Vec<u8>> {
        self.clocks.get(&key).cloned()
    }
    fn save_clock_key_revision(
        &mut self,
        key: SaveKey,
        revision: u64,
        _: &[u8],
        _: u64,
    ) -> Option<Vec<u8>> {
        self.revisions.get(&(key, revision)).cloned()
    }
    fn save_unit_forgotten(&mut self, unit: UnitTag) {
        self.forgotten.push(unit);
        self.clocks.remove(&SaveKey::Unit(unit));
    }
}

fn clocked_card(number: u8, slot: u8) -> Unit {
    struct ClockedFamily;
    const DECL: &[SaveDecl] = &[SaveDecl {
        key: "vmu",
        label: "Clocked unit",
        owner: SaveOwner::Unit,
        size: SaveSize::Fixed(4),
        form: SaveForm::Raw,
        clock: ClockPart::Beside,
        extension: "sav",
        first: FirstImage::Generated,
    }];
    impl crate::family::FamilyRuntime for ClockedFamily {
        fn ports(&self) -> &'static [crate::family::PortDecl] {
            &[]
        }
        fn saves(&self) -> &'static [SaveDecl] {
            DECL
        }
        fn unit_first_image(&self, _: SaveId) -> Option<Vec<u8>> {
            Some(vec![0xAA; 4])
        }
    }
    let at = SaveId {
        console: 0,
        decl: 0,
        at: DevicePath::port(slot.into()),
    };
    Unit::for_family("vb", &ClockedFamily, at, 1, [number; 16], false).unwrap()
}

#[test]
fn a_clocked_unit_flushes_its_clock_across_eject_swap_retry_and_early_reinsertion() {
    let dir = Scratch::new();
    let mut session = ClockedUnitSession::new(&dir.0);
    let mut fail_first_sav = true;
    let store = session.store.take().unwrap();
    let mut media = store
        .start_with(Box::new(move |path, bytes| {
            if path.extension().and_then(|ext| ext.to_str()) == Some("sav")
                && std::mem::take(&mut fail_first_sav)
            {
                return Err(io::Error::other("transient write failure"));
            }
            atomic_replace(path, bytes)
        }))
        .unwrap();
    let (events, _inbox) = crate::events::channel();

    let one = clocked_card(1, 2);
    let two = clocked_card(2, 2);
    let one_sav = one.files.memory.clone().unwrap();
    let one_rtc = one.files.clock.clone().unwrap();
    let two_rtc = two.files.clock.clone().unwrap();

    // Open and insert unit 1.
    let found = media
        .open_unit(&one, Duration::ZERO, &mut session, &events)
        .unwrap();
    assert_eq!(found.memory, None);
    assert!(media.clocks.contains(&SaveKey::Unit(one.tag)));
    assert!(session.set.put_in(one.at, one.tag, &one.first));

    // Confirm revision 1, start write (fails on .sav), then advance to revision 2.
    session.confirm(one.at, one.tag, &[1; 4], vec![10, 11]);
    media.poll(Duration::ZERO, &mut session, &events).unwrap();
    media.poll(REST, &mut session, &events).unwrap();
    session.confirm(one.at, one.tag, &[2; 4], vec![20, 21]);
    media.settle(REST, &mut session, &events);
    assert_eq!(
        session.set.pending_revision(SaveKey::Unit(one.tag)),
        Some(1)
    );

    // Eject unit 1 and immediately swap unit 2 into the same socket before retry.
    assert_eq!(session.set.take_out(one.at), Some(one.tag));
    let found_two = media.open_unit(&two, REST, &mut session, &events).unwrap();
    assert!(session.set.put_in(
        two.at,
        two.tag,
        &found_two.memory.unwrap_or(two.first.clone())
    ));
    session.clocks.insert(SaveKey::Unit(two.tag), vec![99, 99]);

    // Retry unit 1 (rev 1) then flush unit 1 (rev 2) even though socket 2 holds unit 2!
    let retry_at = media.deadline().unwrap();
    media.poll(retry_at, &mut session, &events).unwrap();
    media.settle(retry_at, &mut session, &events);
    assert_eq!(read(&dir.0, &one_sav), [1; 4]);
    assert_eq!(read(&dir.0, &one_rtc), [10, 11]);

    media.poll(retry_at, &mut session, &events).unwrap();
    media.settle(retry_at, &mut session, &events);
    assert_eq!(read(&dir.0, &one_sav), [2; 4]);
    assert_eq!(read(&dir.0, &one_rtc), [20, 21]);

    // Next poll forgets unit 1 and closes its lock + clock membership.
    media.poll(retry_at, &mut session, &events).unwrap();
    media.settle(retry_at, &mut session, &events);
    assert!(free(&dir.0, &one));
    assert!(!media.clocks.contains(&SaveKey::Unit(one.tag)));
    assert_eq!(session.forgotten, [one.tag]);

    // Eject unit 2 with no flash writes: its clock-only write flushes before close.
    assert_eq!(session.set.take_out(two.at), Some(two.tag));
    media.poll(retry_at, &mut session, &events).unwrap();
    media.settle(retry_at, &mut session, &events);
    assert_eq!(read(&dir.0, &two_rtc), [99, 99]);
    // Early reinsertion before the forget poll keeps unit 2 open and locked.
    let re = media
        .open_unit(&two, retry_at, &mut session, &events)
        .unwrap();
    assert_eq!(re.memory.as_deref(), Some(&[0xAA; 4][..]));
    assert!(session.set.put_in(two.at, two.tag, &two.first));
    media.poll(retry_at, &mut session, &events).unwrap();
    assert!(media.clocks.contains(&SaveKey::Unit(two.tag)));
    assert!(!free(&dir.0, &two));

    media.close(&mut session).unwrap();
}
