// SPDX-License-Identifier: MPL-2.0
use super::*;
use crate::{
    disc_target::tests::cue,
    launch::{
        no_disc_tests::x32cd_bios,
        tests::{command, state},
    },
    load_error::ProblemKind,
};
use std::fs;
use top_runtime::{Command, MonotonicClock, RuntimeOptions, config::ConfigFile};
use top_ui::settings::DataFolder;

fn cart_with_sram() -> Vec<u8> {
    let mut cart = vec![0; 0x400];
    cart[..8].copy_from_slice(&[0, 0xff, 0xff, 0, 0, 0, 2, 0]);
    cart[0x100..0x110].copy_from_slice(b"SEGA 32X        ");
    cart[0x1b0..0x1bc].copy_from_slice(b"RA\xf8\x20\x00\x20\x00\x01\x00\x20\x00\x03");
    // Enable SRAM, write one byte and leave the other byte from the battery alone.
    let words: [u16; 9] = [0x13fc, 1, 0x00a1, 0x30f1, 0x13fc, 0xa5, 0x0020, 1, 0x60fe];
    for (out, word) in cart[0x200..].as_chunks_mut::<2>().0.iter_mut().zip(words) {
        *out = word.to_be_bytes();
    }
    cart
}

#[test]
fn mode1_pairing_relaunches_after_relocation_and_keeps_three_batteries_independent() {
    let root = tempfile::tempdir().unwrap();
    let folders = Folders::legacy(root.path().to_owned());
    let config_path = root.path().join("config.toml");
    let mut config = ConfigFile::open(config_path.clone()).unwrap();
    x32cd_bios(&mut config.settings, root.path());
    let media = root.path().join("original");
    let discs = media.join("discs");
    fs::create_dir_all(&discs).unwrap();
    let rom = media.join("cart.32x");
    fs::write(&rom, cart_with_sram()).unwrap();
    cue(&discs, "A", false);
    cue(&discs, "B", true);
    let playlist = discs.join("tray.m3u");
    fs::write(&playlist, "B.cue\nA.cue\n").unwrap();

    let plain = super::super::stage(&config.settings, root.path(), &rom).unwrap();
    fs::create_dir_all(plain.files.save.parent().unwrap()).unwrap();
    fs::write(&plain.files.save, [0x27, 0x53]).unwrap();
    let battery = top_runtime::x32cd::pcb_slot_path(
        &folders.path(DataFolder::Saves, &config.settings),
        top_session::PcbCapacity::Mib16,
        top_session::PcbSlot::new(1).unwrap(),
    );
    fs::create_dir_all(battery.parent().unwrap()).unwrap();
    fs::write(&battery, [0x90]).unwrap();
    let edit = prepare_edit(
        &config.settings,
        &folders,
        &Source::file(&rom),
        Some(&playlist),
    )
    .unwrap();
    let pair = edit.pair.unwrap();
    assert_eq!(pair.members()[0].path, Path::new("discs/B.cue"));
    Mode1::write(&mut config.settings, &edit.key, Some(&pair)).unwrap();
    config.save().unwrap();
    drop(config);

    let config = ConfigFile::open(config_path).unwrap();
    let config = &config.settings;
    // Once paired, changes to the chooser's playlist do not change the tray.
    fs::write(&playlist, "A.cue\nB.cue\n").unwrap();
    let staged = super::super::stage(config, root.path(), &rom).unwrap();
    assert_eq!(staged.sega_cd().unwrap().disc_titles(), ["B", "A"]);
    assert_eq!(staged.files.save, plain.files.save);
    assert!(staged.pcb_path().is_none());
    let Launch::X32Cd(launch) = &staged.launch else {
        panic!("expected Mode 1")
    };
    let bram = &launch.bram;
    let mut running = staged
        .spawn(MonotonicClock::default(), RuntimeOptions::default())
        .unwrap();
    command(
        &mut running,
        Command::ImportCdBram(vec![0x42; top_core::CD_BRAM_LEN]),
    );
    for _ in 0..2 {
        command(&mut running, Command::RunField);
    }
    assert!(running.runtime.status().slot_ready);
    let captured = state(&mut running);
    running.runtime.shutdown().unwrap();
    assert_eq!(fs::read(&plain.files.save).unwrap(), [0xa5, 0x53]);
    assert_eq!(fs::read(bram).unwrap(), [0x42; top_core::CD_BRAM_LEN]);
    assert_eq!(fs::read(battery).unwrap(), [0x90]);

    let moved = root.path().join("relocated");
    fs::rename(&media, &moved).unwrap();
    let reopened = super::super::stage(config, root.path(), &moved.join("cart.32x")).unwrap();
    assert_eq!(reopened.mode1_slot_dir(), staged.mode1_slot_dir());
    assert_eq!(reopened.sega_cd().unwrap().disc_titles(), ["B", "A"]);
    let mut running = reopened
        .spawn(MonotonicClock::default(), RuntimeOptions::default())
        .unwrap();
    assert!(matches!(
        command(&mut running, Command::Load(captured)),
        top_runtime::Reply::Done
    ));
    running.runtime.shutdown().unwrap();

    // Re-pair an individually renamed disc. The new paths keep the old state identity.
    let moved_discs = moved.join("discs");
    fs::rename(moved_discs.join("B.cue"), moved_discs.join("Renamed.cue")).unwrap();
    fs::write(moved_discs.join("tray.m3u"), "Renamed.cue\nA.cue\n").unwrap();
    let mut config = config.clone();
    let moved_cart = Source::file(moved.join("cart.32x"));
    let edit = prepare_edit(
        &config,
        &folders,
        &moved_cart,
        Some(&moved_discs.join("tray.m3u")),
    )
    .unwrap();
    Mode1::write(&mut config, &edit.key, edit.pair.as_ref()).unwrap();
    let repaired = super::super::stage_game(&config, &folders, &moved_cart, None).unwrap();
    assert_eq!(repaired.mode1_slot_dir(), staged.mode1_slot_dir());
    config
        .game_options
        .get_mut(&edit.key)
        .unwrap()
        .insert(top_session::X32CD_PROFILE_KEY.into(), "play".into());
    let exact = super::super::stage_game(&config, &folders, &moved_cart, None).unwrap();
    assert!(!exact.x32cd_play());
    assert_eq!(exact.mode1_slot_dir(), repaired.mode1_slot_dir());
}

#[test]
fn mode1_pairing_reports_the_member_that_is_missing_or_changed() {
    let root = tempfile::tempdir().unwrap();
    let folders = Folders::legacy(root.path().to_owned());
    let mut config = Config::default();
    let rom = root.path().join("cart.32x");
    let cart = cart_with_sram();
    fs::write(&rom, &cart).unwrap();
    let (a, _) = cue(root.path(), "A", false);
    let (_, b_bin) = cue(root.path(), "B", true);
    let playlist = root.path().join("tray.m3u");
    fs::write(&playlist, "A.cue\nB.cue\n").unwrap();
    let edit = prepare_edit(&config, &folders, &Source::file(&rom), Some(&playlist)).unwrap();
    Mode1::write(&mut config, &edit.key, edit.pair.as_ref()).unwrap();
    let refusal = || {
        super::super::stage(&config, root.path(), &rom)
            .err()
            .unwrap()
            .problem
            .kind
    };
    fs::remove_file(&b_bin).unwrap();
    assert_eq!(
        refusal(),
        ProblemKind::X32CdPairing(PairingProblem::Disc {
            number: 2,
            kind: ErrorKind::MissingMember,
        })
    );
    let (_, replacement) = cue(root.path(), "B", false);
    assert_eq!(replacement, b_bin);
    assert_eq!(
        refusal(),
        ProblemKind::X32CdPairing(PairingProblem::Disc {
            number: 2,
            kind: ErrorKind::IdentityMismatch,
        })
    );
    fs::remove_file(a).unwrap();
    assert_eq!(
        refusal(),
        ProblemKind::X32CdPairing(PairingProblem::Disc {
            number: 1,
            kind: ErrorKind::MissingMember,
        })
    );
    fs::remove_file(&rom).unwrap();
    assert_eq!(
        refusal(),
        ProblemKind::X32CdPairing(PairingProblem::CartridgeMissing)
    );
    let mut changed = cart;
    changed[0x3ff] = 1;
    fs::write(&rom, changed).unwrap();
    assert_eq!(
        refusal(),
        ProblemKind::X32CdPairing(PairingProblem::CartridgeMismatch)
    );
    let problem = super::super::stage(&config, root.path(), &rom)
        .err()
        .unwrap()
        .problem;
    assert!(
        problem
            .summary
            .contains(top_ui::game_list::REMOVE_MEGA_CD_PAIRING)
    );
}

/// A cartridge paired with `A.cue` and `B.cue` beside it.
struct Paired {
    root: tempfile::TempDir,
    folders: Folders,
    config: Config,
    source: Source,
    key: String,
}

impl Paired {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let folders = Folders::legacy(root.path().to_owned());
        let mut config = Config::default();
        x32cd_bios(&mut config, root.path());
        let source = Source::file(root.path().join("cart.32x"));
        fs::write(&source.path, cart_with_sram()).unwrap();
        cue(root.path(), "A", false);
        cue(root.path(), "B", true);
        let playlist = root.path().join("tray.m3u");
        fs::write(&playlist, "A.cue\nB.cue\n").unwrap();
        let edit = prepare_edit(&config, &folders, &source, Some(&playlist)).unwrap();
        Mode1::write(&mut config, &edit.key, edit.pair.as_ref()).unwrap();
        Self {
            root,
            folders,
            config,
            source,
            key: edit.key,
        }
    }

    /// Move a disc's CUE and BIN to `folder`, and return the CUE's new path.
    fn move_disc(&self, title: &str, folder: &str) -> PathBuf {
        let folder = self.root.path().join(folder);
        fs::create_dir_all(&folder).unwrap();
        for extension in ["cue", "bin"] {
            let name = format!("{title}.{extension}");
            fs::rename(self.root.path().join(&name), folder.join(&name)).unwrap();
        }
        folder.join(format!("{title}.cue"))
    }

    fn stage(&self) -> Result<Staged, Refusal> {
        super::super::stage_game(&self.config, &self.folders, &self.source, None)
    }

    fn find(&self, images: &[PathBuf]) -> Result<Edit, Refusal> {
        moved::find(
            &self.config,
            &self.folders,
            &self.source,
            images,
            &|| false,
            &moved::Progress::default(),
        )
    }
}

#[test]
fn paired_tower_counts_only_discs_when_selecting_a_tray_member() {
    use top_host_api::{CoreSession, HostEvent, HostEventKind, MediaControl};
    use top_runtime::{RuntimeSession, attachment::image_medium};

    let paired = Paired::new();
    let pair = Mode1::saved(&paired.config, &paired.key).unwrap().unwrap();
    let staged = paired.stage().unwrap();
    assert_eq!(staged.key, paired.key);
    let Launch::X32Cd(launch) = &staged.launch else {
        panic!("expected 32X CD")
    };
    let boot = launch.mode1.as_ref().unwrap();
    let mut session = launch
        .media
        .mode1_session(&staged.bytes, boot.tmss.clone(), None, None)
        .unwrap();
    let id = session.content_id().unwrap();
    assert_eq!(id.profile.key(), "sega.32xcd");
    assert_eq!(id.media.len(), 3);
    assert_eq!(id.media[0], image_medium("cartridge", &cart_with_sram()));
    assert_eq!(session.image_count(), 2);
    assert_ne!(pair.members()[0].fingerprint, pair.members()[1].fingerprint);
    for (row, saved) in id.media[1..].iter().zip(pair.members()) {
        assert_eq!(row.role, "disc");
        assert_eq!(row.scheme, top_content::MediumScheme::Fingerprint);
        assert_eq!(row.digest, saved.fingerprint);
        assert_eq!(row.size, 151 * 2448);
    }
    let before = session.x32cd_identity();
    for kind in [
        HostEventKind::DiscEjected(true),
        HostEventKind::DiscIndex(1),
        HostEventKind::DiscEjected(false),
    ] {
        session.push_event(HostEvent { at: None, kind }).unwrap();
    }
    assert_eq!(session.image_index(), 1);
    assert_eq!(id.disc(session.image_index()), Some(&id.media[2]));
    assert_eq!(id.disc(session.image_count()), None);
    assert_eq!(session.content_id().unwrap(), id);
    assert_eq!(session.x32cd_identity(), before);
}

fn missing_disc(number: usize) -> ProblemKind {
    ProblemKind::X32CdPairing(PairingProblem::Disc {
        number,
        kind: ErrorKind::MissingMember,
    })
}

#[test]
fn mode1_search_finds_a_moved_disc_and_keeps_the_slots() {
    let mut paired = Paired::new();
    let slots = paired.stage().unwrap().mode1_slot_dir().map(str::to_owned);
    let before = Mode1::saved(&paired.config, &paired.key).unwrap().unwrap();
    let moved = paired.move_disc("B", "elsewhere");
    let refusal = paired.stage().err().unwrap();
    assert_eq!(refusal.problem.kind, missing_disc(2));
    assert!(refusal.problem.find_disc);

    // A renamed image of another disc is not taken for it.
    let (other, _) = cue(&paired.root.path().join("elsewhere"), "Other", false);
    let edit = paired.find(&[other, moved]).unwrap();
    let pair = edit.pair.unwrap();
    assert_eq!(pair.members()[0], before.members()[0]);
    assert_eq!(pair.members()[1].path, Path::new("elsewhere/B.cue"));
    assert_eq!(
        pair.members()[1].fingerprint,
        before.members()[1].fingerprint
    );
    Mode1::write(&mut paired.config, &edit.key, Some(&pair)).unwrap();
    let staged = paired.stage().unwrap();
    assert_eq!(staged.mode1_slot_dir().map(str::to_owned), slots);
}

#[test]
fn mode1_search_picks_the_same_copy_every_time() {
    let paired = Paired::new();
    let far = paired.move_disc("B", "deep/deeper");
    let near = paired.root.path().join("Near.cue");
    fs::copy(&far, &near).unwrap();
    fs::copy(far.with_extension("bin"), paired.root.path().join("B.bin")).unwrap();
    let found = |images: &[PathBuf]| {
        let pair = paired.find(images).unwrap().pair.unwrap();
        pair.members()[1].path.clone()
    };
    // The name the pairing knows comes before the distance.
    assert_eq!(
        found(&[near.clone(), far.clone()]),
        Path::new("deep/deeper/B.cue")
    );
    assert_eq!(
        found(&[far.clone(), near.clone()]),
        Path::new("deep/deeper/B.cue")
    );
    let renamed = far.with_file_name("Renamed.cue");
    fs::rename(&far, &renamed).unwrap();
    assert_eq!(found(&[renamed, near]), Path::new("Near.cue"));
}

#[test]
fn mode1_search_leaves_a_changed_disc_to_the_player() {
    let paired = Paired::new();
    let moved = paired.move_disc("B", "elsewhere");
    // Another disc now sits at the old path.
    cue(paired.root.path(), "B", false);
    let changed = ProblemKind::X32CdPairing(PairingProblem::Disc {
        number: 2,
        kind: ErrorKind::IdentityMismatch,
    });
    let refusal = paired.stage().err().unwrap();
    assert_eq!(refusal.problem.kind, changed);
    assert!(!refusal.problem.find_disc);
    let refusal = paired.find(&[moved]).err().unwrap();
    assert_eq!(refusal.problem.kind, changed);
}

#[test]
fn mode1_search_without_a_match_or_cancelled_changes_nothing() {
    let paired = Paired::new();
    let moved = paired.move_disc("B", "elsewhere");
    let refusal = paired
        .find(&[paired.root.path().join("Gone.cue")])
        .err()
        .unwrap();
    assert_eq!(refusal.problem.kind, missing_disc(2));
    assert!(!refusal.problem.find_disc);

    let cancelled = moved::find(
        &paired.config,
        &paired.folders,
        &paired.source,
        &[moved],
        &|| true,
        &moved::Progress::default(),
    );
    assert!(cancelled.is_err());
}

#[test]
fn mode1_edcd_disc_discovery_requires_a_matching_boot_module_and_disc() {
    let root = tempfile::tempdir().unwrap();
    let mut config = Config::default();
    x32cd_bios(&mut config, root.path());
    let rom = root.path().join("project_EDCD.32X");
    let mut cart = cart_with_sram();
    cart[0x100..0x108].copy_from_slice(b"SEGA SSF");
    cart[0x3c0..0x3d0].copy_from_slice(b"CD32X EDCD LOAD ");
    fs::write(&rom, &cart).unwrap();
    cue(root.path(), "other", false);
    let load = || super::super::stage(&config, root.path(), &rom);
    assert!(load().err().unwrap().problem.summary.contains("EDCD"));
    cue(root.path(), "project_MegaEverDrivePro", false);
    let staged = load().unwrap();
    assert!(staged.mode1_slot_dir().is_some());
    assert!(staged.board.short.contains("Mega EverDrive PRO"));
    assert_eq!(staged.board.source, BoardSource::CartridgeFiles);
    let source = Source::file(&rom);
    cue(root.path(), "project_EDCD", true);
    let key = super::super::game_key(&cart);
    let Some(Tray::Edcd(path, ProFpgaModel::Ssf)) = tray(&config, &source, &key, &cart).unwrap()
    else {
        panic!("expected an EDCD disc");
    };
    assert_eq!(path, root.path().join("project_EDCD.cue"));
    let folders = Folders::legacy(root.path().to_owned());
    let edit = prepare_edit(
        &config,
        &folders,
        &source,
        Some(&root.path().join("other.cue")),
    )
    .unwrap();
    Mode1::write(&mut config, &edit.key, edit.pair.as_ref()).unwrap();
    assert!(matches!(
        tray(&config, &source, &key, &cart).unwrap(),
        Some(Tray::Saved(_))
    ));
    fs::write(root.path().join("mega-pro.rbf"), [0]).unwrap();
    assert!(edcd(&config, &source, &key, &cart).is_err());
    fs::remove_file(root.path().join("mega-pro.rbf")).unwrap();
    cart[0x3c0] = 0;
    assert_eq!(edcd(&config, &source, &key, &cart).unwrap(), None);
}

/// The refusal for an unrecognized RBF tells the player to select Mega
/// `EverDrive` PRO. That choice, or a declaration beside the cartridge, pairs.
#[test]
fn mode1_edcd_honours_the_selected_and_the_declared_standard_board() {
    let root = tempfile::tempdir().unwrap();
    let mut config = Config::default();
    x32cd_bios(&mut config, root.path());
    let rom = root.path().join("project.32x");
    let mut cart = cart_with_sram();
    cart[0x100..0x108].copy_from_slice(b"SEGA SSF");
    cart[0x3c0..0x3d0].copy_from_slice(b"CD32X EDCD LOAD ");
    fs::write(&rom, &cart).unwrap();
    cue(root.path(), "project", false);
    fs::write(root.path().join("mega-pro.rbf"), [0]).unwrap();
    let key = super::super::game_key(&cart);
    let load = |config: &Config| super::super::stage(config, root.path(), &rom);
    assert!(load(&config).is_err());

    let mut selected = config.clone();
    selected
        .game_boards
        .insert(key, top_runtime::pro::KEY.into());
    let staged = load(&selected).unwrap();
    assert!(staged.mode1_slot_dir().is_some());
    assert!(staged.board.short.contains("Mega EverDrive PRO"));

    let declaration = top_runtime::pro::model_path(&rom);
    fs::write(&declaration, "ssf").unwrap();
    let staged = load(&config).unwrap();
    assert!(staged.mode1_slot_dir().is_some());
    assert!(staged.board.short.contains("Mega EverDrive PRO"));

    // Kits for other engines keep the stub without a CD drive.
    fs::write(&declaration, "orfx").unwrap();
    assert!(
        tray(&config, &Source::file(&rom), "other", &cart)
            .unwrap()
            .is_none()
    );
}

#[test]
fn paired_cartridge_uses_the_cd_profile_and_separates_machine_slots() {
    use top_host_api::ExecutionProfile::{Exact, Fast};
    use top_ui::game_list::System::{S32x, X32Cd};

    let root = tempfile::tempdir().unwrap();
    let folders = Folders::legacy(root.path().to_owned());
    let mut config = Config::default();
    x32cd_bios(&mut config, root.path());
    let rom = root.path().join("cart.32x");
    fs::write(&rom, cart_with_sram()).unwrap();
    let (disc, _) = cue(root.path(), "paired", false);
    let edit = prepare_edit(&config, &folders, &Source::file(&rom), Some(&disc)).unwrap();
    Mode1::write(&mut config, &edit.key, edit.pair.as_ref()).unwrap();
    assert!(config.set_launch_profile(S32x, None, Fast, Some(Fast)));
    let exact = super::super::stage(&config, root.path(), &rom).unwrap();
    assert_eq!(exact.staged_profile(), Some(Exact));
    assert!(config.set_launch_profile(X32Cd, Some(&edit.key), Fast, Some(Fast)));
    let fast = super::super::stage(&config, root.path(), &rom).unwrap();
    assert_eq!(fast.staged_profile(), Some(Fast));
    assert_eq!(fast.files.save, exact.files.save);
    assert_ne!(fast.mode1_slot_dir(), exact.mode1_slot_dir());
    config.options.insert("md_strict_video".into(), "on".into());
    assert!(super::super::stage(&config, root.path(), &rom).is_err());
}

#[test]
fn mode1_saved_pairing_keeps_the_board_the_cartridge_declares() {
    let root = tempfile::tempdir().unwrap();
    let folders = Folders::legacy(root.path().to_owned());
    let mut config = Config::default();
    x32cd_bios(&mut config, root.path());
    let rom = root.path().join("cart.32x");
    fs::write(&rom, cart_with_sram()).unwrap();
    let (disc, _) = cue(root.path(), "disc", false);
    let edit = prepare_edit(&config, &folders, &Source::file(&rom), Some(&disc)).unwrap();
    Mode1::write(&mut config, &edit.key, edit.pair.as_ref()).unwrap();
    let label = || {
        let staged = super::super::stage(&config, root.path(), &rom).unwrap();
        staged.board.short
    };
    assert_eq!(label(), "32X CD Mode 1");
    fs::write(top_runtime::pro::model_path(&rom), "cartfx-hur").unwrap();
    let refusal = super::super::stage(&config, root.path(), &rom)
        .err()
        .unwrap();
    assert!(refusal.problem.summary.contains("Fastest"));
    let german = top_i18n::LocaleSnapshot::for_tag("de");
    assert!(
        refusal
            .problem
            .message_in(&german)
            .contains("Am schnellsten")
    );
    assert!(refusal.problem.detail.contains("Accurate"));
}

#[test]
fn mode1_cartfx_hur_finds_its_data_disc_in_cd() {
    let root = tempfile::tempdir().unwrap();
    let mut config = Config::default();
    x32cd_bios(&mut config, root.path());
    let path = root.path().join("demo.32x");
    let mut bytes = cart_with_sram();
    bytes[0x100..0x108].copy_from_slice(b"SEGA SSF");
    bytes[0x3c0..0x3d0].copy_from_slice(b"CD32X EDCD LOAD ");
    fs::write(&path, bytes).unwrap();
    fs::write(top_runtime::pro::model_path(&path), "cartfx-hur").unwrap();
    let dir = root.path().join("CD");
    fs::create_dir(&dir).unwrap();
    cue(&dir, "demo", false);
    let refusal = super::super::stage(&config, root.path(), &path)
        .err()
        .unwrap();
    assert!(refusal.problem.summary.contains("Fastest"));
}

// Optional end-to-end smoke test with owner media. Samples native frames
// without writing to the library or requiring a desktop or sound device.
#[test]
#[ignore = "requires TOP_TEST_CART and TOP_TEST_BIOS"]
fn local_renderer_execution() {
    use std::{
        env,
        io::Write,
        time::{Duration, Instant},
    };
    let root = tempfile::tempdir().unwrap();
    let mut config = Config::default();
    config.bios.insert(
        "folder".into(),
        toml::Value::String(env::var("TOP_TEST_BIOS").unwrap()),
    );
    let file = PathBuf::from(env::var_os("TOP_TEST_CART").unwrap());
    let game = super::super::stage(&config, root.path(), &file).unwrap();
    eprintln!("Loaded {}", game.board.short);
    let mut running = game
        .spawn(MonotonicClock::default(), RuntimeOptions::default())
        .unwrap();
    command(&mut running, Command::Resume);
    let mut start_button = env::var("TOP_TEST_START_FIELD")
        .ok()
        .map(|field| field.parse::<u64>().unwrap());
    let mut release = None;
    let mut goal = 10;
    let start = Instant::now();
    let mut pictures = HashSet::new();
    loop {
        std::thread::sleep(Duration::from_millis(500));
        assert!(start.elapsed().as_secs() < 900);
        if let top_runtime::Reply::NativeCapture(Some(frame)) =
            command(&mut running, Command::NativeCapture)
        {
            let view = frame.as_frame();
            let index = view.field.unwrap().index;
            let press = start_button.is_some_and(|field| index >= field);
            if press || release.is_some_and(|field| index >= field) {
                start_button = None;
                release = press.then_some(index + 8);
                let buttons = if press {
                    1 << top_runtime::input::Button::Start as u8
                } else {
                    0
                };
                eprintln!("Field {index}: P1 Start {press}");
                command(
                    &mut running,
                    Command::Input(top_host_api::HostEvent {
                        at: None,
                        kind: top_host_api::HostEventKind::Pad { port: 0, buttons },
                    }),
                );
            }
            if index >= goal {
                let digest = Sha256::digest(view.pixels);
                pictures.insert(digest);
                eprintln!(
                    "Field {index}: {} × {} pitch {} {:?} {digest:x}",
                    view.width, view.height, view.pitch, view.format
                );
                if let Some(dir) = env::var_os("TOP_TEST_FRAMES") {
                    let path = PathBuf::from(dir).join(format!("{index}.pixels"));
                    fs::File::create_new(path)
                        .unwrap()
                        .write_all(view.pixels)
                        .unwrap();
                }
                goal = index + 100;
                if index >= 1200 {
                    break;
                }
            }
        }
        assert!(!running.runtime.status().paused);
    }
    running.runtime.shutdown().unwrap();
    assert!(pictures.len() > 1, "native picture did not change");
}

#[test]
fn pro_tower_identifies_the_whole_cartridge_across_banks() {
    let root = tempfile::tempdir().unwrap();
    let mut config = Config::default();
    x32cd_bios(&mut config, root.path());
    let rom = root.path().join("project.32x");
    let mut cart = cart_with_sram();
    cart.resize(0x10_0000, 0);
    cart[0x100..0x108].copy_from_slice(b"SEGA SSF");
    cart[0x3c0..0x3d0].copy_from_slice(b"CD32X EDCD LOAD ");
    cart[0x8_0000] = 1;
    fs::write(&rom, &cart).unwrap();
    cue(root.path(), "project", false);
    let staged = super::super::stage(&config, root.path(), &rom).unwrap();
    assert!(staged.board.short.contains("Mega EverDrive PRO"));
    let running = staged
        .spawn(MonotonicClock::default(), RuntimeOptions::default())
        .unwrap();
    let id = running.runtime.content_id().unwrap();
    assert_eq!(
        id.media[0],
        top_runtime::attachment::image_medium("cartridge", &cart)
    );
    assert_eq!(id.media.len(), 2);
    running.runtime.shutdown().unwrap();
}
