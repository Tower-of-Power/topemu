// SPDX-License-Identifier: MPL-2.0
/// Two synthetic Game.com cartridges in a library folder, the second one put
/// in the first one's second slot through the game's page. The console's own
/// ROM images are absent, so a start that finds its cartridges ends there.
struct SecondSlot {
    app: Desktop,
    _scratch: Scratch,
    media: PathBuf,
    game: PathBuf,
    key: String,
    second: String,
}

impl SecondSlot {
    fn new(name: &str) -> Self {
        let scratch = Scratch::new(name);
        let media = scratch.0.join("media");
        fs::create_dir_all(media.join("moved")).unwrap();
        let [first, second] = [0xa1_u8, 0xb2].map(|byte| vec![byte; 0x8000]);
        let game = write(&media, "Alpha.tgc", &first);
        let other = write(&media, "Beta.tgc", &second);
        let mut this = Self {
            app: desktop(&scratch.0.join("config")),
            _scratch: scratch,
            media,
            game,
            key: game_key(&first),
            second: game_key(&second),
        };
        this.scan();
        let [game, other] = [this.game.clone(), other].map(|path| this.id(&path));
        let source = this.app.library.source_of(other).unwrap().clone();
        let slot = &crate::attached::slots(Some(top_content::Family::Gamecom))[0];
        let target = super::attached::Target {
            game: Err(this.app.library.source_of(game).unwrap().clone()),
            slot,
            start: None,
        };
        this.app.read_attached(target, source).unwrap();
        this.read();
        this
    }

    fn scan(&mut self) {
        let app = &mut self.app;
        app.library.start(vec![self.media.clone()]).unwrap();
        wait_for("library scan", || {
            app.library.poll();
            !app.library.scanning()
        });
    }

    fn id(&mut self, path: &Path) -> GameId {
        let listed = self.app.library.listed().into_iter();
        let mut found = listed.filter(|(_, game)| game.source.path == path);
        found.next().expect("a listed cartridge").0
    }

    /// Wait for the file that goes in the slot.
    fn read(&mut self) {
        let app = &mut self.app;
        wait_for("attached file", || app.poll_attached());
        assert!(app.notice.is_none(), "{:?}", app.notice);
    }

    fn attached(&self) -> Option<top_runtime::attachment::Attachment> {
        let settings = &self.app.config.settings;
        top_runtime::attachment::Attachment::stored(settings, &self.key, "cartridge.2").unwrap()
    }

    fn wait(&mut self) -> Dialog {
        let app = &mut self.app;
        wait_for("refusal", || {
            app.poll_load();
            app.loading.is_none()
        });
        app.dialog.take().expect("a dialog")
    }

    fn open(&mut self) -> Dialog {
        self.app.request_open(&self.game);
        self.wait()
    }
}

/// The dialog of a start that has its cartridges and lacks the console's ROMs.
fn assert_firmware(dialog: &Dialog) {
    assert!(dialog.attached.is_none(), "{:?}", dialog.lines);
    assert!(
        dialog.lines.iter().any(|line| line.contains("BIOS")),
        "{:?}",
        dialog.lines
    );
}

#[test]
fn a_second_cartridge_that_moved_in_the_library_is_found_again() {
    let mut slot = SecondSlot::new("attached-moved");
    let attached = slot.attached().expect("stored");
    assert_eq!(attached.medium.size, 0x8000);
    let old = slot.media.join("Beta.tgc");
    assert_eq!(attached.hint.unwrap().path, old);
    assert_firmware(&slot.open());

    let new = slot.media.join("moved/Beta.tgc");
    fs::rename(&old, &new).unwrap();
    slot.scan();
    assert_firmware(&slot.open());
    assert_eq!(slot.attached().unwrap().hint.unwrap().path, new);
}

#[test]
fn a_lost_second_cartridge_is_named_and_the_player_goes_on() {
    let mut slot = SecondSlot::new("attached-lost");
    let old = slot.media.join("Beta.tgc");
    let bytes = fs::read(&old).unwrap();
    fs::remove_file(&old).unwrap();
    slot.scan();
    let dialog = slot.open();
    let text = format!("{:?} {:?}", dialog.lines, dialog.detail);
    assert!(text.contains(&slot.second), "{text}");
    let folder = slot.media.display().to_string();
    assert!(!text.contains(&folder), "{text}");

    // Another place, chosen by hand, then the start goes on.
    let action = dialog.attached.expect("actions of the dialog");
    assert!(action.choose);
    slot.app.replace_attached(action);
    let target = slot.app.attach.wanted.take().unwrap();
    let elsewhere = write(slot.media.parent().unwrap(), "any.tgc", &bytes);
    slot.app
        .read_attached(target, top_content::Source::file(&elsewhere))
        .unwrap();
    slot.read();
    assert_firmware(&slot.wait());
    assert_eq!(slot.attached().unwrap().hint.unwrap().path, elsewhere);

    fs::remove_file(&elsewhere).unwrap();
    let action = slot.open().attached.expect("actions of the dialog");
    slot.app.start_without_attached(&action);
    assert_firmware(&slot.wait());
    assert!(slot.attached().is_none(), "the slot is empty");
}
