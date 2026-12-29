// SPDX-License-Identifier: MPL-2.0
//! Memory cards in the library and in the running game (ADR-0070 step 8).

use top_content::Family;
use top_ui::memory_cards::{Contents, File, FileAction, FileId, Pick};

use super::*;
use crate::desktop::memory_cards::{CardForState, Place};

const CARD_LEN: usize = 0x2_0000;

/// A formatted card with one file of one block.
fn card() -> Vec<u8> {
    let mut card = vec![0; CARD_LEN];
    card[..2].copy_from_slice(b"MC");
    for block in 1..16 {
        let frame = &mut card[block * 128..][..128];
        frame[0] = if block == 1 { 0x51 } else { 0xa0 };
        frame[8..10].fill(0xff);
        if block == 1 {
            frame[10..14].copy_from_slice(b"TEST");
        }
        frame[127] = frame.iter().fold(0, |sum, byte| sum ^ byte);
    }
    card
}

fn place(app: &Desktop) -> Place {
    let key = crate::launch::psx::tests::synthetic(&app.folders, &app.config.settings).key;
    let title = "Sample".to_owned();
    Place::new(Family::Psx, &key, title, &app.folders, &app.config.settings).unwrap()
}

/// The file of [`card`]: its first block and its name.
fn file_id() -> FileId {
    let mut id = [0; 32];
    id[..5].copy_from_slice(b"\x01TEST");
    id
}

fn listed() -> Contents {
    Contents::Files {
        files: vec![File {
            id: file_id(),
            title: "TEST".into(),
            blocks: 1,
        }],
        used: 1,
        free: 14,
    }
}

fn events(app: &mut Desktop) {
    let mut events = Vec::new();
    game(app).core.drain(&mut events);
    for event in events {
        app.event(event);
    }
    app.poll_memory_cards();
}

#[test]
fn the_cards_of_a_library_game_are_chosen_imported_and_copied() {
    let scratch = Scratch::new("memory-cards-library");
    let mut app = desktop(&scratch.0.join("config"));
    let place = place(&app);
    let rows = place.rows(&app.config.settings);
    assert_eq!(rows.len(), 2);
    for (row, label) in rows
        .iter()
        .zip(["Memory card slot 1", "Memory card slot 2"])
    {
        assert_eq!(row.label, label);
        assert_eq!((row.chosen, &row.contents), (Pick::Shared, &Contents::New));
        assert_eq!(row.cards.len(), 1, "the shared card of the other slot");
    }
    let other = Pick::Card(rows[0].cards[0].0);
    let error = app.choose_card(&place, 0, other).unwrap_err();
    assert!(error.to_string().contains("Memory card slot 2"), "{error}");
    app.choose_card(&place, 1, Pick::Empty).unwrap();
    app.choose_card(&place, 0, other).unwrap();
    app.choose_card(&place, 0, Pick::Shared).unwrap();

    // Neither a file of another size nor other contents are a card.
    let file = write(&scratch.0, "short.mcr", &[0; 100]);
    let error = app.import_card(&place, 0, &file).unwrap_err();
    assert!(error.to_string().contains("100"), "{error}");
    let file = write(&scratch.0, "other.mcr", &vec![7; CARD_LEN]);
    let error = app.import_card(&place, 0, &file).unwrap_err();
    assert!(error.to_string().contains("not a memory card"), "{error}");
    assert_eq!(place.rows(&app.config.settings)[0].chosen, Pick::Shared);

    let file = write(&scratch.0, "Racing.mcr", &card());
    app.import_card(&place, 0, &file).unwrap();
    app.import_card(&place, 0, &file).unwrap();
    let rows = place.rows(&app.config.settings);
    assert_eq!(rows[0].contents, listed());
    let titles: Vec<_> = rows[0]
        .cards
        .iter()
        .map(|(_, title)| title.as_str())
        .collect();
    assert_eq!(
        titles,
        ["Racing", "Racing (2)", "Shared card · Memory card slot 2"]
    );
    assert!(matches!(rows[0].chosen, Pick::Card(id) if rows[0].cards[1].0 == id));
    assert_eq!(
        (rows[1].chosen, &rows[1].contents),
        (Pick::Empty, &Contents::Empty)
    );

    let copy = scratch.0.join("copy.mcr");
    app.export_card(&place, 0, &copy).unwrap();
    assert_eq!(fs::read(&copy).unwrap(), card());
    let saves = app.folders.path(DataFolder::Saves, &app.config.settings);
    let below = saves.join("backup");
    fs::create_dir_all(&below).unwrap();
    for folder in [saves, below] {
        let error = app.export_card(&place, 0, &folder.join("copy.mcr"));
        assert!(error.unwrap_err().to_string().contains("other than Saves"));
    }
    let error = app.export_card(&place, 1, &copy).unwrap_err();
    assert!(error.to_string().contains("no card to export"), "{error}");
}

/// A save goes from card to card, and leaves one after a copy of the card.
#[test]
fn a_save_is_copied_moved_and_deleted() {
    let scratch = Scratch::new("memory-cards-files");
    let mut app = desktop(&scratch.0.join("config"));
    let place = place(&app);
    let file = write(&scratch.0, "One.mcr", &card());
    app.import_card(&place, 0, &file).unwrap();
    let mut empty = card();
    empty[128] = 0xa1;
    empty[255] = empty[128..255].iter().fold(0, |sum, byte| sum ^ byte);
    let file = write(&scratch.0, "Two.mcr", &empty);
    app.import_card(&place, 1, &file).unwrap();
    let contents = |app: &Desktop| {
        let rows = place.rows(&app.config.settings);
        [rows[0].contents.clone(), rows[1].contents.clone()]
    };
    let nothing = Contents::Files {
        files: Vec::new(),
        used: 0,
        free: 15,
    };
    assert_eq!(contents(&app), [listed(), nothing.clone()]);
    let rows = place.rows(&app.config.settings);
    let [one, two] = [rows[0].chosen, rows[1].chosen];
    let change = |app: &mut Desktop, index, action| {
        app.change_card_file(&place, index, &file_id(), action)
            .map_err(|error| error.to_string())
    };

    change(&mut app, 0, FileAction::Copy(two)).unwrap();
    assert_eq!(contents(&app), [listed(), listed()]);
    let there = change(&mut app, 0, FileAction::Move(two)).unwrap_err();
    assert!(there.contains("already has this save"), "{there}");
    assert_eq!(contents(&app), [listed(), listed()]);
    change(&mut app, 0, FileAction::Delete).unwrap();
    assert_eq!(contents(&app), [nothing.clone(), listed()]);
    let gone = change(&mut app, 0, FileAction::Delete).unwrap_err();
    assert!(gone.contains("no longer on the card"), "{gone}");
    let new = change(&mut app, 1, FileAction::Copy(Pick::Shared)).unwrap_err();
    assert!(new.contains("is new"), "{new}");
    change(&mut app, 1, FileAction::Move(one)).unwrap();
    assert_eq!(contents(&app), [listed(), nothing]);
    // One backup for each card that was written over.
    let saves = app.folders.path(DataFolder::Saves, &app.config.settings);
    assert_eq!(fs::read_dir(saves.join("backups")).unwrap().count(), 4);

    // The console has the cards while the game runs.
    let staged = crate::launch::psx::tests::synthetic(&app.folders, &app.config.settings);
    app.switch(staged, None, None).unwrap();
    let busy = change(&mut app, 0, FileAction::Delete).unwrap_err();
    assert!(busy.contains("Close the game"), "{busy}");
    app.close().unwrap();
    assert_eq!(contents(&app)[0], listed());
}

/// Nothing of an offer outlives its game.
fn close_with_offer(app: &mut Desktop, offer: CardForState) {
    app.memory_cards.state = Some(offer);
    app.dialog = Some(Dialog {
        card_for_state: Some(offer),
        ..Dialog::plain("", Vec::new())
    });
    app.close().unwrap();
    assert!(app.memory_cards.state.is_none() && app.dialog.is_none());
}

#[test]
fn a_card_changes_in_the_running_game_without_a_pause() {
    let scratch = Scratch::new("memory-cards-live");
    let mut app = desktop(&scratch.0.join("config"));
    let place = place(&app);
    let staged = crate::launch::psx::tests::synthetic(&app.folders, &app.config.settings);
    let key = staged.key.clone();
    app.switch(staged, None, None).unwrap();
    let chosen = |app: &Desktop, name: &str| {
        let options = app.config.settings.game_options.get(&key);
        options.and_then(|options| options.get(name).cloned())
    };
    let first = game(&mut app).core.runtime.status().cut;
    wait_for("a field", || {
        game(&mut app).core.runtime.status().cut != first
    });
    let slot = SlotNumber::new(1).unwrap();
    app.game_command(ShellCommand::SaveSlot(slot)).unwrap();
    wait_for("the state", || {
        events(&mut app);
        game(&mut app).slots[slot.index()].is_some()
    });

    app.toggle_memory_cards();
    assert_eq!(app.memory_cards.rows.len(), 2);
    let file = write(&scratch.0, "Racing.mcr", &card());
    app.import_card(&place, 0, &file).unwrap();
    assert_eq!(
        chosen(&app, "unit.card@2"),
        None,
        "not before the console has it"
    );
    app.choose_card(&place, 1, Pick::Empty).unwrap();
    wait_for("the cards", || {
        events(&mut app);
        let rows = &app.memory_cards.rows;
        rows[0].contents == listed()
            && rows[1].contents == Contents::Empty
            && chosen(&app, "unit.card@3").as_deref() == Some("none")
    });
    assert!(chosen(&app, "unit.card@2").is_some_and(|id| id.len() == 32));
    assert!(!game(&mut app).core.runtime.status().paused);

    let copy = scratch.0.join("copy.mcr");
    app.export_card(&place, 0, &copy).unwrap();
    wait_for("the copy", || {
        events(&mut app);
        copy.is_file()
    });
    assert_eq!(fs::read(&copy).unwrap(), card());

    app.notice = None;
    let none = scratch.0.join("none.mcr");
    app.export_card(&place, 1, &none).unwrap();
    wait_for("the refusal of an empty slot", || {
        events(&mut app);
        app.notice.is_some()
    });
    let message = app.notice.as_ref().unwrap().0.clone();
    assert!(message.contains("no card to export"), "{message}");
    assert!(!none.exists());

    // The state needs the cards that were in the console.
    let refusal = |app: &mut Desktop| {
        wait_for("the refusal", || {
            events(app);
            app.dialog.is_some()
        });
        let dialog = app.dialog.take().unwrap();
        (dialog.lines.concat(), dialog.card_for_state.unwrap())
    };
    app.game_command(ShellCommand::LoadSlot(slot)).unwrap();
    let (message, offer) = refusal(&mut app);
    assert!(message.contains("“Shared card”"), "{message}");
    assert!(message.contains("Memory card slot 1"), "{message}");
    app.toggle_memory_cards();
    close_with_offer(&mut app, offer);

    // The next start has the same cards.
    let staged = crate::launch::psx::tests::synthetic(&app.folders, &app.config.settings);
    app.switch(staged, None, None).unwrap();
    app.toggle_memory_cards();
    wait_for("the same cards", || {
        events(&mut app);
        let rows = &app.memory_cards.rows;
        rows[0].contents == listed() && rows[1].contents == Contents::Empty
    });

    // The offer puts the cards of the state back, one slot after the other.
    app.game_command(ShellCommand::LoadSlot(slot)).unwrap();
    for name in ["Memory card slot 1", "Memory card slot 2"] {
        let (message, offer) = refusal(&mut app);
        assert!(message.contains(name), "{message}");
        app.notice = None;
        app.change_card_for_state(offer).unwrap();
    }
    wait_for("the state", || {
        events(&mut app);
        app.notice.is_some()
    });
    let message = app.notice.as_ref().unwrap().0.clone();
    assert!(message.contains("Loaded"), "{message}");
    assert!(app.dialog.is_none());
    for name in ["unit.card@2", "unit.card@3"] {
        assert_eq!(chosen(&app, name), None, "the shared card again");
    }
    app.close().unwrap();
}

#[test]
fn a_dreamcast_vmu_changes_live_without_a_pause() {
    let scratch = Scratch::new("dc-memory-cards-live");
    let mut app = desktop(&scratch.0.join("config"));
    let staged = crate::launch::dc::tests::synthetic(&app.folders, &app.config.settings);
    let key = staged.key.clone();
    let dc_place = Place::new(
        Family::Dc,
        &key,
        "Dreamcast Sample".to_owned(),
        &app.folders,
        &app.config.settings,
    )
    .unwrap();
    app.switch(staged, None, None).unwrap();
    let chosen = |app: &Desktop, name: &str| {
        let options = app.config.settings.game_options.get(&key);
        options.and_then(|options| options.get(name).cloned())
    };
    let first = game(&mut app).core.runtime.status().cut;
    wait_for("a dc field", || {
        game(&mut app).core.runtime.status().cut != first
    });
    let slot = SlotNumber::new(1).unwrap();
    app.game_command(ShellCommand::SaveSlot(slot)).unwrap();
    wait_for("the dc state", || {
        events(&mut app);
        game(&mut app).slots[slot.index()].is_some()
    });

    app.toggle_memory_cards();
    assert_eq!(app.memory_cards.rows.len(), 8);
    wait_for("initial dc vmu rows", || {
        events(&mut app);
        app.memory_cards.rows[0].contents == Contents::Unlisted
            && app.memory_cards.rows[1].contents == Contents::Empty
    });

    // Live swap in A1 via import, live insert into A2 with shared card,
    // and refusal on unplugged controller port B1.
    let vmu_file = write(&scratch.0, "Custom.sav", &vec![0x55; CARD_LEN]);
    app.import_card(&dc_place, 0, &vmu_file).unwrap();
    app.choose_card(&dc_place, 1, Pick::Shared).unwrap();
    wait_for("live dc vmu swap and insert", || {
        events(&mut app);
        app.memory_cards.rows[0].contents == Contents::Unlisted
            && app.memory_cards.rows[1].contents == Contents::Unlisted
            && chosen(&app, "unit.memory-unit@0.1").is_some_and(|id| id.len() == 32)
            && chosen(&app, "unit.memory-unit@0.2").is_some_and(|id| id.len() == 32)
    });
    assert!(!game(&mut app).core.runtime.status().paused);

    // Eject A2 live.
    app.choose_card(&dc_place, 1, Pick::Empty).unwrap();
    wait_for("live dc vmu eject", || {
        events(&mut app);
        app.memory_cards.rows[1].contents == Contents::Empty
            && chosen(&app, "unit.memory-unit@0.2").as_deref() == Some("none")
    });

    // Unplugged controller B refuses a live insert and leaves settings untouched.
    app.notice = None;
    app.choose_card(&dc_place, 2, Pick::Shared).unwrap();
    wait_for("refusal on unplugged dc port", || {
        events(&mut app);
        app.notice.is_some()
    });
    assert_eq!(chosen(&app, "unit.memory-unit@1.1"), None);

    // Loading the state saved with the shared A1 VMU offers a one-click swap.
    app.game_command(ShellCommand::LoadSlot(slot)).unwrap();
    wait_for("dc state mismatch dialog", || {
        events(&mut app);
        app.dialog.is_some()
    });
    let dialog = app.dialog.take().unwrap();
    let offer = dialog.card_for_state.unwrap();
    app.notice = None;
    app.change_card_for_state(offer).unwrap();
    wait_for("dc state loaded after live swap", || {
        events(&mut app);
        app.notice.is_some()
    });
    let message = app.notice.as_ref().unwrap().0.clone();
    assert!(message.contains("Loaded"), "{message}");
    assert_eq!(chosen(&app, "unit.memory-unit@0.1"), None);
    app.close().unwrap();
}
