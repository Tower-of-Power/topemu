// SPDX-License-Identifier: MPL-2.0
//! Mega LD launch preparation, shared by Open Game, the library and the PAC player.
use std::{
    fs, io,
    num::NonZeroU64,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

use top_content::{
    Family, Source,
    mmi::{MediaInfo, MmiSet},
};
use top_runtime::{
    Clock, FrameReceiver, Runtime, RuntimeOptions, config::Config, content_key, movie::BenchMovie,
};
use top_session::{CdRegion, mld::MldSession};
use top_ui::{settings::DataFolder, shell::BoardSource};

use super::{
    BoardStatus, Launch, Refusal, Staged,
    replay::{Replays, refused},
};
use crate::{
    GameRuntime,
    bios::PacSlot,
    diagnostic_log::{self, Firmware},
    folders::{Folders, GameFiles},
    load_error::Problem,
    load_trace::Trace,
};

pub(crate) const NAME: &str = "Mega LD";
pub(crate) const PLAYER: &str = "Mega LD (no disc)";

pub(crate) fn is_mmi(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("mmi"))
}

pub(crate) fn is_game_key(key: &str) -> bool {
    content_key::is_mega_ld(key)
}

fn manifest_key(digest: &[u8; 32]) -> String {
    content_key::mega_ld(*digest)
}

pub(crate) fn game_key(path: &Path) -> io::Result<String> {
    let info = MediaInfo::probe(path).map_err(io::Error::other)?;
    Ok(manifest_key(&info.manifest_sha256))
}

struct FirmwareChoice {
    name: String,
    sha256: [u8; 32],
    boot: Boot,
}

type Boot = Arc<dyn Fn(Option<Arc<MmiSet>>, Start<'_>) -> io::Result<MldSession> + Send + Sync>;

/// What the machine starts from.
enum Start<'a> {
    /// The player's backup RAM, with an ID for this session.
    Player(NonZeroU64, Option<&'a [u8]>),
    Movie(&'a BenchMovie),
}

pub(crate) struct Media {
    pub title: String,
    pub titles: Vec<String>,
    diagnostic: diagnostic_log::MldMedia,
    name: String,
    firmware: [u8; 32],
    region: CdRegion,
    set: Option<Arc<MmiSet>>,
    boot: Boot,
}

impl Media {
    pub(super) fn diagnostic_media(&self) -> diagnostic_log::Media {
        diagnostic_log::Media {
            system: NAME,
            region: Some(top_runtime::mdcd::cd_region_key(self.region).into()),
            firmware: vec![Firmware::sha256(&self.name, &self.firmware)],
            mld: Some(self.diagnostic.clone()),
            is_disc_boot: true,
            ..Default::default()
        }
    }

    pub(super) fn spawn(
        &self,
        clock: impl Clock + Send + 'static,
        bram_path: &Path,
        options: RuntimeOptions,
    ) -> io::Result<GameRuntime> {
        static INSTANCE: AtomicU64 = AtomicU64::new(1);
        let id = NonZeroU64::new(INSTANCE.fetch_add(1, Ordering::Relaxed))
            .ok_or_else(|| io::Error::other("Mega LD session IDs exhausted"))?;
        fs::create_dir_all(bram_path.parent().expect("backup RAM folder"))?;
        let boot = Arc::clone(&self.boot);
        let media = self.set.clone();
        Runtime::spawn_with_bram(
            clock,
            None,
            Some(bram_path.to_owned()),
            options,
            move |_, bram| boot(media, Start::Player(id, bram)),
        )
        .map(GameRuntime::new)
    }
}

impl<C: Clock + Send + 'static> Replays<C> for Media {
    fn replay(
        &self,
        movie: Arc<BenchMovie>,
        clock: C,
        options: RuntimeOptions,
        _bytes: Vec<u8>,
    ) -> io::Result<(Runtime, FrameReceiver)> {
        let boot = Arc::clone(&self.boot);
        let media = self.set.clone();
        Runtime::spawn_with(clock, None, options, move |_| {
            boot(media, Start::Movie(&movie))
        })
    }
}

pub(crate) fn stage(
    config: &Config,
    folders: &Folders,
    source: &Source,
    player: Option<CdRegion>,
    trace: &Trace,
) -> Result<Staged, Refusal> {
    stage_with(
        config,
        folders,
        source,
        player,
        trace,
        |settings, region| {
            let path = PacSlot(region).resolve(config, &folders.path(DataFolder::Bios, config))?;
            let (bios, dump) = top_runtime::firmware::sega_pac_bios(&path, region)?;
            let sha256 = bios.identity().sha256;
            let name = dump.revision().unwrap_or("Sega PAC BIOS").to_owned();
            Ok(FirmwareChoice {
                name,
                sha256,
                boot: Arc::new(move |media, from| {
                    let prepared =
                        top_runtime::mld::Prepared::new(settings.clone(), bios.clone(), media);
                    match from {
                        Start::Player(id, bram) => prepared.session(id, bram),
                        Start::Movie(movie) => prepared.replay(movie).map_err(refused),
                    }
                }),
            })
        },
    )
}

fn stage_with(
    config: &Config,
    folders: &Folders,
    source: &Source,
    player: Option<CdRegion>,
    trace: &Trace,
    bind: impl FnOnce(top_session::MdSettings, CdRegion) -> io::Result<FirmwareChoice>,
) -> Result<Staged, Refusal> {
    let info = player
        .is_none()
        .then(|| MediaInfo::probe(&source.path))
        .transpose()
        .map_err(|error| {
            Refusal::new(
                source,
                None,
                Problem::new("This Mega LD image could not be opened.", error.to_string()),
            )
        })?;
    let key = info.as_ref().map_or_else(
        || content_key::mega_ld_empty(player.unwrap_or(CdRegion::Usa)),
        |info| manifest_key(&info.manifest_sha256),
    );
    let mut settings = crate::settings(config, &key);
    let (region, board_source) = pac_region(info.as_ref(), player, &settings)
        .map_err(|problem| Refusal::new(source, Some(key.clone()), problem))?;
    settings.set_cd_region(region);
    let FirmwareChoice { name, sha256, boot } = bind(settings, region).map_err(|error| {
        let mut problem = Problem::new(
            "A verified Sega PAC BIOS is needed to start Mega LD.",
            error.to_string(),
        );
        problem.firmware = true;
        problem.firmware_system = Some(top_ui::game_list::System::MegaLd);
        Refusal::new(source, Some(key.clone()), problem)
    })?;
    let preload = config.game_preload();
    let media = info
        .as_ref()
        .map(|info| open_media(config, folders, source, trace, info, preload.as_ref()))
        .transpose()?;
    let title = media
        .as_ref()
        .map_or_else(|| PLAYER.into(), |media| media.name.clone());
    let titles = media
        .iter()
        .flat_map(|media| media.sides())
        .map(|side| side.name.clone())
        .collect();
    let diagnostic = diagnostic_log::MldMedia::from_set(media.as_deref());
    let mut files =
        game_files(config, folders, region, &sha256, media.as_deref()).map_err(|error| {
            Refusal::new(
                source,
                Some(key.clone()),
                Problem::new(
                    "The Sega PAC backup RAM file could not be opened.",
                    error.to_string(),
                ),
            )
        })?;
    super::preload_notice(&mut files, preload.as_ref());
    Ok(Staged {
        trace: trace.clone(),
        discovery: None,
        mdplus_off: None,
        mdplus: None,
        patch_title: None,
        content: Vec::new(),
        locator: source.clone().into(),
        key,
        files,
        board: BoardStatus {
            short: NAME.into(),
            full: format!("Mega LD · LaserActive · {name}"),
            source: board_source,
            sms_profile: None,
        },
        svp_cartridge_boot: false,
        movie: None,
        family: Family::MegaDrive,
        disc_targets: Vec::new(),
        machine_key: None,
        launch: Launch::Mld(Box::new(Media {
            title,
            titles,
            diagnostic,
            name,
            firmware: sha256,
            region,
            set: media,
            boot,
        })),
        save_enabled: false,
        bytes: Vec::new(),
    })
}

#[allow(clippy::result_large_err)] // Cold launch-error path.
fn pac_region(
    info: Option<&MediaInfo>,
    player: Option<CdRegion>,
    settings: &top_session::MdSettings,
) -> Result<(CdRegion, BoardSource), Problem> {
    let resolved = player
        .map(|region| (region, BoardSource::Explicit))
        .or_else(|| {
            info.and_then(|info| match info.region_code.as_deref() {
                Some("J") => Some((CdRegion::Japan, BoardSource::Header)),
                Some("U") => Some((CdRegion::Usa, BoardSource::Header)),
                _ => None,
            })
        })
        .or_else(|| {
            settings
                .cd_region()
                .map(|region| (region, BoardSource::Detected))
        });
    resolved
        .filter(|(region, _)| *region != CdRegion::Europe)
        .ok_or_else(|| {
            Problem::new(
                "Mega LD runs only as a USA or Japan machine. Change the region in Game settings.",
                "The selected machine profile has no NTSC Sega PAC region.",
            )
        })
}

fn open_media(
    config: &Config,
    folders: &Folders,
    source: &Source,
    trace: &Trace,
    info: &MediaInfo,
    preload: Option<&top_content::GamePreload>,
) -> Result<Arc<MmiSet>, Refusal> {
    let _step = trace.step("mmi_validation");
    let staging = folders
        .path(DataFolder::Root, config)
        .join("Cache")
        .join("mega-ld");
    fs::create_dir_all(&staging).map_err(|error| {
        Refusal::new(
            source,
            None,
            Problem::new(
                "Could not prepare the Mega LD cache folder.",
                error.to_string(),
            ),
        )
    })?;
    let media = MmiSet::open_with_preload(&source.path, &staging, preload).map_err(|error| {
        Refusal::new(
            source,
            None,
            Problem::new("This Mega LD image could not be opened.", error.to_string()),
        )
    })?;
    if media.manifest.sha256 != info.manifest_sha256 {
        return Err(Refusal::new(
            source,
            None,
            Problem::new(
                "This Mega LD image changed while it was opening. Open it again.",
                "MediaInfo.json differs from the manifest used to select the firmware.",
            ),
        ));
    }
    Ok(Arc::new(media))
}

fn game_files(
    config: &Config,
    folders: &Folders,
    region: CdRegion,
    firmware: &[u8; 32],
    media: Option<&MmiSet>,
) -> io::Result<GameFiles> {
    let region = top_runtime::mdcd::cd_region_key(region);
    let firmware = diagnostic_log::hex(&firmware[..8]);
    let set = media.map_or_else(
        || "player".into(),
        |media| diagnostic_log::hex(&media.identity()),
    );
    let files = GameFiles {
        save: folders
            .path(DataFolder::Saves, config)
            .join(format!("sega-pac-{region}.bram")),
        slots: std::array::from_fn(|i| {
            folders.path(DataFolder::States, config).join(format!(
                "mega-ld-{region}-{firmware}-{set}.slot{}.state",
                i + 1
            ))
        }),
        notice: None,
    };
    top_runtime::mdcd::NoDiscMedia::check_bram(&files.save)?;
    Ok(files)
}

#[cfg(test)]
#[path = "../../../../testroms/mld/pac_video.rs"]
mod pac_video;

#[cfg(test)]
pub(crate) fn stage_authored(
    config: &Config,
    folders: &Folders,
    source: &Source,
    player: Option<CdRegion>,
) -> Result<Staged, Refusal> {
    stage_with(
        config,
        folders,
        source,
        player,
        &Trace::default(),
        |_, region| {
            assert_eq!(region, CdRegion::Usa, "authored NTSC-U test only");
            let fixture = pac_video::firmware(false);
            Ok(FirmwareChoice {
                name: "Synthetic Sega PAC firmware".into(),
                sha256: fixture.bios.identity().sha256,
                boot: Arc::new(move |media, from| {
                    // A movie starts only on the BIOS of a retail PAC.
                    let Start::Player(id, bram) = from else {
                        return Err(io::Error::other("authored firmware"));
                    };
                    let (sides, worker, inserted) = if let Some(media) = &media {
                        (
                            media.sides().iter().map(top_core::LdSide::from).collect(),
                            top_runtime::mld::DecodeWorker::new(Arc::clone(media))?,
                            Some(0),
                        )
                    } else {
                        (Vec::new(), top_runtime::mld::DecodeWorker::empty()?, None)
                    };
                    let mut session = MldSession::from_authored_pac(
                        pac_video::firmware(false),
                        id,
                        sides,
                        inserted,
                        Some(Box::new(worker)),
                    )
                    .map_err(|error| io::Error::other(format!("{error:?}")))?;
                    if let Some(bram) = bram {
                        session
                            .load_initial_cd_bram(bram)
                            .map_err(|error| io::Error::other(format!("{error:?}")))?;
                    }
                    Ok(session)
                }),
            })
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_and_state_files_keep_their_names() {
        assert_eq!(
            manifest_key(&[0xab; 32]),
            format!("mega-ld-{}", "ab".repeat(32))
        );
        let dir = tempfile::tempdir().unwrap();
        let files = game_files(
            &Config::default(),
            &Folders::legacy(dir.path().to_owned()),
            CdRegion::Japan,
            &[0xcd; 32],
            None,
        )
        .unwrap();
        assert_eq!(
            files.slots[0].file_name().unwrap(),
            "mega-ld-japan-cdcdcdcdcdcdcdcd-player.slot1.state"
        );
        // The backup RAM belongs to the PAC of a region (ADR-0070 §3.2).
        assert_eq!(files.save.file_name().unwrap(), "sega-pac-japan.bram");
    }

    #[test]
    fn board_source_follows_how_the_pac_region_was_resolved() {
        let info = |region_code: Option<&str>| MediaInfo {
            system: top_content::mmi::LdSystem::MegaLd,
            name: "test".into(),
            catalog_id: None,
            region_code: region_code.map(str::to_owned),
            manifest_sha256: [0; 32],
        };
        let mut settings = top_session::MdSettings::default();
        settings.set_cd_region(CdRegion::Usa);

        assert_eq!(
            pac_region(None, Some(CdRegion::Japan), &settings).unwrap(),
            (CdRegion::Japan, BoardSource::Explicit)
        );
        assert_eq!(
            pac_region(Some(&info(Some("J"))), None, &settings).unwrap(),
            (CdRegion::Japan, BoardSource::Header)
        );
        assert_eq!(
            pac_region(Some(&info(None)), None, &settings).unwrap(),
            (CdRegion::Usa, BoardSource::Detected)
        );
        assert!(pac_region(None, Some(CdRegion::Europe), &settings).is_err());
    }
}
