// SPDX-License-Identifier: MPL-2.0
//! CPS-3 save ownership, ADR-0070 §2.2–2.7. The settings belong
//! to a motherboard. Each set has its own one, as a cabinet keeps one game,
//! and so does the diagnostic. The cartridge owns FRAM. Assembled physical
//! lanes identify the base of the SIMM overlay across archive layouts. Two
//! revisions on disc can share one boot flash. The digest of the assembled
//! set has the declared SHA-1 of its disc, so their overlays stay apart.

use super::{Console, SAVES, Start};
use crate::{
    save_media::{Attached, FileSize, SaveFolder, SaveStore},
    save_names::{Holder, SaveFiles, save_files},
};
use std::{io, num::NonZeroU64};
use top_content::{MediumId, MediumScheme};
use top_core::arcade::{GameDef, NvramKind, drivers::cps3::Saves};
use top_host_api::{
    SaveDecl, SaveId,
    saves::{ClockPart, FirstImage, SaveForm, SaveOwner, SaveSize},
};
use top_session::{
    ArcadeSession,
    arcade::{CPS3_EEPROM, CPS3_FRAM, CPS3_SIMMS},
    save_set::DetachReason,
};

const DIAGNOSTIC: &str = "cps3-test";
const ROLE: &str = "cps3-simms";
// At most 80 MiB plus one bitmap bit per 64-byte cell and a mount identity.
const MAX_BODY: u32 = 80 * 1024 * 1024 + 80 * 2048 + 8;
pub(super) const EEPROM: SaveDecl = SaveDecl {
    key: "cps3-eeprom",
    label: "CPS-3 cabinet settings",
    owner: SaveOwner::Console,
    size: SaveSize::Fixed(128),
    form: SaveForm::Raw,
    clock: ClockPart::None,
    extension: "eep",
    first: FirstImage::Fill(0),
};
pub(super) const FRAM: SaveDecl = SaveDecl {
    key: "cps3-fram",
    label: "CPS-3 cartridge memory",
    owner: SaveOwner::Content { role: "cartridge" },
    size: SaveSize::Fixed(512),
    extension: "sav",
    ..EEPROM
};
pub(super) const SIMMS: SaveDecl = SaveDecl {
    key: ROLE,
    label: "CPS-3 flash changes",
    owner: SaveOwner::Content { role: ROLE },
    size: SaveSize::UpTo(MAX_BODY),
    form: SaveForm::Family,
    first: FirstImage::Generated,
    extension: "sav",
    ..EEPROM
};

fn files(id: SaveId, holder: Holder<'_>) -> io::Result<SaveFiles> {
    save_files("arcade", SAVES, usize::from(id.decl), holder)
        .map_err(|why| io::Error::other(format!("CPS-3 save name: {why:?}")))
}

/// The motherboard that a set runs on.
pub(super) fn cabinet(game: &GameDef) -> &'static str {
    match game.set.set_name {
        "cps3_test" => DIAGNOSTIC,
        name => name,
    }
}

pub(super) fn eeprom_files(game: &GameDef) -> io::Result<SaveFiles> {
    files(CPS3_EEPROM, Holder::Console(cabinet(game)))
}

/// What the SIMMs held before the first write. The digest also has the disc
/// that fills them.
fn simm_base(start: &Start) -> MediumId {
    MediumId {
        role: ROLE.into(),
        scheme: MediumScheme::Fingerprint,
        digest: start.regions.digest,
        size: start.regions.byte_len(),
    }
}

pub(super) fn boot(start: &Start, folder: Option<SaveFolder>) -> io::Result<Console> {
    let leave_unfit = folder.as_ref().is_some_and(|f| f.leave_unfit);
    let mut store = folder.map(SaveStore::open).transpose()?;
    let mut images: [Attached; 3] = std::array::from_fn(|_| Attached::default());
    let [settings, cart, flash] = &mut images;
    if let Some(store) = &mut store {
        *settings = store.attach(
            CPS3_EEPROM,
            &eeprom_files(start.game)?,
            FileSize::Exactly(128),
        )?;
        let parts = start.game.driver.nvram;
        if parts.iter().any(|part| part.kind == NvramKind::Fram) {
            *cart = store.attach(
                CPS3_FRAM,
                &files(CPS3_FRAM, Holder::Content(start.digest))?,
                FileSize::Exactly(512),
            )?;
        }
        let base = simm_base(start);
        *flash = store.attach_family_overlay(
            CPS3_SIMMS,
            &files(CPS3_SIMMS, Holder::Content(base.digest))?,
            "arcade",
            &base,
            MAX_BODY,
        )?;
    }
    let mount = |simms| {
        ArcadeSession::boot_cps3(
            start.game,
            &start.regions,
            Saves {
                eeprom: settings.memory.as_deref(),
                fram: cart.memory.as_deref(),
                simms,
            },
            start.disc.as_deref().cloned(),
            NonZeroU64::MIN,
        )
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("CPS-3 boot: {e:?}")))
    };
    let mut session = match mount(flash.memory.as_deref()) {
        Err(_) if leave_unfit && flash.memory.is_some() => {
            flash.detached = Some(DetachReason::Unfit);
            mount(None)?
        }
        result => result?,
    };
    for (id, attached) in [CPS3_EEPROM, CPS3_FRAM, CPS3_SIMMS].into_iter().zip(images) {
        if let Some(why) = attached.detached {
            session.saves().detach(id, why);
        }
    }
    Ok(Console {
        session,
        files: store,
    })
}

#[cfg(test)]
mod tests {
    use super::super::{RUNTIME, game};
    use super::*;
    use crate::{
        config::Config,
        save_media::SaveMedia,
        session::RuntimeSession,
        start::{Medium, StartRequest},
        tests::Scratch,
        tool,
    };
    use std::{fs, time::Duration};
    use top_content::arcade::CPS3_MARKER;
    use top_core::{
        CdMedia, CdSector, CdTrack,
        arcade::{REGISTRY, RomSetDef, assemble_regions},
    };
    use top_host_api::{CoreSession, ExecutionProfile, ResetKind};

    #[test]
    fn cps3_sets_have_their_own_cabinet_settings() {
        for name in ["sfiii3", "jojobar1", "sfiii3n", "jojoba", "redearth"] {
            let game = game(name.as_bytes()).unwrap();
            let key = crate::content_key::image(name.as_bytes());
            assert_eq!(RUNTIME.console(&Config::default(), &key), name);
            assert_eq!(
                eeprom_files(game).unwrap().memory.unwrap(),
                format!("arcade-cps3-eeprom-{name}.eep")
            );
        }
        assert!(game(b"cps3_test").is_err());
    }

    #[test]
    fn cps3_disc_goes_from_the_content_to_the_drive_of_its_cabinet() {
        let game = REGISTRY.game("jojobar1").unwrap();
        // The chips of the set without their contents.
        let blank = Box::leak(Box::new(RomSetDef {
            regions: game.set.regions,
            ..RomSetDef::empty("synthetic")
        }));
        let regions = assemble_regions(&REGISTRY.resolve(blank).unwrap(), &[][..]).unwrap();
        let track = CdTrack {
            start: 0,
            index_one: 150,
            data: true,
        };
        let sector = CdSector {
            raw: [0; 2352],
            subcode: [0; 96],
        };
        let disc = CdMedia::new(Box::new([track]), 160)
            .unwrap()
            .with_sectors(vec![sector; 160].into())
            .unwrap();
        let id = super::super::disc_medium(&disc);
        assert_eq!((id.role.as_str(), id.size), ("disc", 160 * 2448));
        let medium = Medium::Disc(Box::new(disc.clone()));
        assert!(medium.bytes().is_none());
        assert!(RUNTIME.check_medium("cartridge", &medium).is_err());
        let mut start = Start {
            game,
            regions: regions.into(),
            digest: crate::attachment::image_medium("cartridge", b"jojobar1").digest,
            dips: vec![],
            view: None,
            disc: None,
            profile: ExecutionProfile::Exact,
        };
        let refused = start.boot(None).err().unwrap().to_string();
        assert!(refused.contains("CPS-3 disc"), "{refused}");
        start.disc = Some(Box::new(disc));
        assert!(start.boot(None).is_ok());
    }

    /// A new name makes the player install the game again. The two names come
    /// from a separate calculation of the digest, with blank chips.
    #[test]
    fn cps3_flash_file_of_a_disc_set_keeps_its_name_and_follows_the_disc() {
        let flash = |name: &str| {
            let game = REGISTRY.game(name).unwrap();
            let blank = Box::leak(Box::new(RomSetDef {
                regions: game.set.regions,
                disks: game.set.disks,
                ..RomSetDef::empty("synthetic")
            }));
            let regions = assemble_regions(&REGISTRY.resolve(blank).unwrap(), &[][..]).unwrap();
            let base = simm_base(&Start {
                game,
                regions: regions.into(),
                ..diagnostic()
            });
            let names = files(CPS3_SIMMS, Holder::Content(base.digest)).unwrap();
            (game.set.entries[0].sha1, names.memory.unwrap())
        };
        for (newer, older, name) in [
            (
                "sfiii3",
                "sfiii3r1",
                "49e68bc5acaf49583953f9eb125770878b095d10b525145bd7079f2be82d0236",
            ),
            (
                "jojobar1",
                "jojobar2",
                "7f8825702a7645559e1b23dd3df47d9152ef62b3ad31f59383926d5dcfe60df0",
            ),
        ] {
            let ((boot, newer), (same, older)) = (flash(newer), flash(older));
            assert_eq!(boot, same);
            assert_ne!(newer, older);
            assert_eq!(newer, format!("arcade-cps3-simms-{name}.topw"));
        }
    }

    #[test]
    fn cps3_whole_set_to_jamma_video_and_pcm() {
        let scratch = Scratch::new();
        let marker = scratch.0.join("diagnostic.arc");
        fs::write(&marker, CPS3_MARKER).unwrap();
        let config = Config::default();
        let content = RUNTIME
            .whole_set(&marker, &scratch.0, &config, false, None)
            .unwrap()
            .unwrap();
        let key = crate::content_key::image(CPS3_MARKER);
        assert_eq!(RUNTIME.console(&config, &key), DIAGNOSTIC);
        let start = RUNTIME
            .prepare(&StartRequest {
                config: &config,
                content: &content,
                firmware: &scratch.0,
                key: &key,
            })
            .unwrap();
        assert_eq!(start.expected_save().unwrap().unwrap().1, 128);
        let mut session = start.session().unwrap();
        crate::family::check_ports(RUNTIME.ports(), session.ports()).unwrap();
        let frame = tool::run_frame(&mut *session, &tool::Frame::default()).unwrap();
        assert_eq!((frame.width, frame.height, frame.peak), (384, 224, 4096));
        assert!(frame.visible);
        assert_eq!(fs::read(marker).unwrap(), CPS3_MARKER);
    }

    #[test]
    fn cps3_sets_offer_balanced_and_start_in_it() {
        use ExecutionProfile::{Exact, Play};
        use top_content::arcade::MARKER;
        use top_families::System::Arcade;
        let scratch = Scratch::new();
        let marker = scratch.0.join("diagnostic.arc");
        fs::write(&marker, CPS3_MARKER).unwrap();
        let mut config = Config::default();
        assert!(config.set_launch_profile(Arcade, None, Play, Some(Play)));
        for name in [&b"sfiii3n"[..], b"jojoba", CPS3_MARKER] {
            let key = crate::content_key::image(name);
            let limit = config.profile_ceiling(Arcade, Some(&key));
            assert_eq!(
                crate::execution::profiles(Arcade, limit),
                [Exact, Play],
                "{name:?}"
            );
            assert_eq!(Config::default().launch_profile(Arcade, &key), Exact);
            assert_eq!(config.launch_profile(Arcade, &key), Play);
        }
        // The stored choice cannot start a board that has no such profile.
        assert_eq!(config.profile_ceiling(Arcade, None), Exact);
        for name in [&b"frogger"[..], b"mk2", MARKER, b"unknown"] {
            let key = crate::content_key::image(name);
            assert_eq!(config.profile_ceiling(Arcade, Some(&key)), Exact);
            assert_eq!(config.launch_profile(Arcade, &key), Exact);
        }
        let key = crate::content_key::image(CPS3_MARKER);
        for (config, profile) in [(Config::default(), Exact), (config, Play)] {
            let content = RUNTIME
                .whole_set(&marker, &scratch.0, &config, false, None)
                .unwrap()
                .unwrap();
            let start = RUNTIME
                .prepare(&StartRequest {
                    config: &config,
                    content: &content,
                    firmware: &scratch.0,
                    key: &key,
                })
                .unwrap();
            let mut session = start.session().unwrap();
            assert_eq!(session.execution().unwrap().selected, profile);
            let frame = tool::run_frame(&mut *session, &tool::Frame::default()).unwrap();
            assert_eq!((frame.width, frame.height, frame.peak), (384, 224, 4096));
        }
    }

    fn diagnostic() -> Start {
        let game = game(CPS3_MARKER).unwrap();
        let regions = assemble_regions(&REGISTRY.resolve(game.set).unwrap(), &[][..]).unwrap();
        Start {
            game,
            regions: regions.into(),
            digest: crate::attachment::image_medium("cartridge", CPS3_MARKER).digest,
            disc: None,
            dips: vec![],
            view: None,
            profile: ExecutionProfile::Exact,
        }
    }

    #[test]
    fn cps3_commit_and_close_take_the_flash_writes_that_wait() {
        let mut console = diagnostic().boot(None).unwrap();
        let image =
            |console: &mut Console| console.saves().unwrap().image(CPS3_SIMMS).map(Vec::from);
        let blank = image(&mut console).unwrap();
        tool::run_frame(&mut console.session, &tool::Frame::default()).unwrap();
        let written = image(&mut console).unwrap();
        assert_ne!(written, blank);
        for take in [Console::commit_durable, Console::finish_console] {
            // The program writes the same cell again after a reset.
            console.saves().unwrap().confirm(CPS3_SIMMS, &blank);
            console.session.reset(ResetKind::Soft).unwrap();
            tool::run_frame(&mut console.session, &tool::Frame::default()).unwrap();
            assert_eq!(image(&mut console).unwrap(), blank);
            take(&mut console).unwrap();
            assert_eq!(image(&mut console).unwrap(), written);
        }
    }

    #[test]
    fn cps3_confirmed_saves_round_trip_and_reject_a_corrupt_overlay() {
        let scratch = Scratch::new();
        let start = diagnostic();
        let open = || start.boot(Some(scratch.0.clone().into()));
        let mut console = open().unwrap();
        assert!(!console.rewind_session().unwrap().rewind_by_default());
        let mut media = SaveMedia::take(&mut console).unwrap().unwrap();
        tool::run_frame(&mut console.session, &tool::Frame::default()).unwrap();
        media.commit(Duration::ZERO, &mut console).unwrap();
        media.close(&mut console).unwrap();
        let images = [CPS3_EEPROM, CPS3_FRAM, CPS3_SIMMS]
            .map(|id| console.session.saves().image(id).unwrap().to_vec());
        drop(console);
        let mut cold = open().unwrap();
        for (id, expected) in [CPS3_EEPROM, CPS3_FRAM, CPS3_SIMMS]
            .into_iter()
            .zip(&images)
        {
            assert_eq!(cold.session.saves().image(id).unwrap(), expected);
        }
        drop(cold);
        let overlay = files(CPS3_SIMMS, Holder::Content(start.regions.digest)).unwrap();
        let path = scratch.0.join(overlay.memory.unwrap());
        let mut bytes = fs::read(&path).unwrap();
        assert!(bytes.starts_with(b"TOPW"));
        assert!(bytes.len() < 5000);
        bytes[7] ^= 1;
        fs::write(&path, &bytes).unwrap();
        assert_eq!(open().err().unwrap().kind(), io::ErrorKind::InvalidData);
        let mut detached = start
            .boot(Some(SaveFolder {
                path: scratch.0.clone(),
                leave_unfit: true,
            }))
            .unwrap();
        let notice = detached.session.saves().take_notice().unwrap();
        assert_eq!(
            (notice.id, notice.detached),
            (CPS3_SIMMS, DetachReason::Unfit)
        );
        assert_eq!(fs::read(path).unwrap(), bytes);
    }
}
