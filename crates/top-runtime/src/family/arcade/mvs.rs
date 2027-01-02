// SPDX-License-Identifier: MPL-2.0
//! A single-slot cabinet. Firmware, emulation, DIP polarity, and the save
//! store follow the regular Neo Geo path. Arcade owns a separate cabinet.
use crate::{
    BoxClock, FrameReceiver, NEOGEO_FIXED_CLOCK, NeoGeoBoard, NeoGeoBoardVariant,
    NeoGeoControllerKind, NeoGeoDesktop, NeoGeoFirmware, NeoGeoFirmwareClass, NeoGeoOpenRequest,
    NeoGeoSession, NeoGeoStore, ResolvedNeoGeoSettings, Runtime, RuntimeOptions,
    launch::neogeo::{NeoGeoMedia, from_movie},
    movie::BenchMovie,
    neogeo_open_saves,
    save_media::SaveFolder,
    start::{Content, FamilyStart, StartError, StartFacts, StartRequest},
};
use sha2::{Digest, Sha256};
use std::{io, path::Path, sync::Arc};
use top_content::{
    arcade::mvs::Set,
    firmware::neogeo::{self as fw, Row},
    neogeo::{Cartridge, recipe},
};
use top_host_api::CoreSession;
use top_session::neogeo_persist::{BiosChangePolicy, CabinetId, CardId};

const CABINET: NeoGeoBoardVariant = NeoGeoBoardVariant::Mv1F;

pub(super) fn content(set: Set) -> Content {
    let fw = set.firmware;
    let images = [
        ("mvs", Some(set.cartridge.image().encode())),
        ("bios", fw.bios),
        ("sm1", fw.sm1),
        ("sfix", fw.sfix),
        ("l0", fw.l0),
    ];
    super::content(
        images
            .into_iter()
            .filter_map(|(role, b)| Some((role.into(), b?.into()))),
    )
}

pub(super) fn prepare(
    start: &StartRequest<'_>,
    image: &[u8],
) -> Result<Box<dyn FamilyStart>, StartError> {
    let bytes = |role| Some(start.content.medium(role)?.bytes()?.to_vec());
    let resolved = fw::resolve(
        Row::Mvs,
        fw::Inputs {
            bios: bytes("bios"),
            sm1: bytes("sm1"),
            sfix: bytes("sfix"),
            l0: bytes("l0"),
        },
    )
    .map_err(|why| StartError::Start(io::Error::other(format!("MVS firmware: {why:?}"))))?;
    let firmware = resolved
        .firmware
        .to_core(NeoGeoBoard::Mvs)
        .map_err(|e| StartError::Start(io::Error::other(e.to_string())))?;
    let cartridge = Cartridge::from_bytes(image)
        .map_err(|e| StartError::Start(io::Error::other(e.to_string())))?;
    let class = if resolved.bios.class == fw::Class::Stock {
        NeoGeoFirmwareClass::Stock
    } else {
        NeoGeoFirmwareClass::Universe
    };
    Ok(Box::new(Start {
        firmware,
        cartridge,
        bios: Sha256::digest(resolved.firmware.bios()).into(),
        class,
        dips: crate::neogeo_desktop::dip_byte(NeoGeoControllerKind::Standard, |key| {
            start.option(key)
        }),
    }))
}
#[derive(Clone)]
struct Start {
    firmware: NeoGeoFirmware,
    cartridge: Cartridge,
    bios: [u8; 32],
    class: NeoGeoFirmwareClass,
    dips: u8,
}
impl Start {
    fn boot(&self, store: Option<&mut NeoGeoStore>) -> io::Result<NeoGeoSession> {
        let cabinet_id = Some(CabinetId(1_u128.to_be_bytes()));
        let card_id = CABINET
            .has_card_slot()
            .then_some(CardId(1_u128.to_be_bytes()));
        let loaded = store
            .map(|s| s.load(cabinet_id, card_id))
            .transpose()
            .map_err(|e| io::Error::other(format!("MVS store: {e:?}")))?
            .unwrap_or_default();
        let start = neogeo_open_saves(&NeoGeoOpenRequest {
            board: CABINET.board(),
            bios_sha256: self.bios,
            cabinet_id,
            card_id,
            loaded: &loaded,
            clock: NEOGEO_FIXED_CLOCK,
            bios_policy: BiosChangePolicy::Keep,
            fit: CABINET.fit(),
            dips: self.dips,
        })
        .map_err(|e| io::Error::other(format!("MVS saves: {e:?}")))?;
        let cat = recipe::builtin().ok();
        let recipe_supported = cat
            .and_then(|cat| cat.recipe(self.cartridge.recipe()))
            .is_some_and(|r| r.support == recipe::Support::Runnable);
        let mut session = NeoGeoSession::boot_variant_with_saves(
            CABINET,
            self.firmware.clone(),
            Some(self.cartridge.to_core_cartridge(cat)),
            start,
            ResolvedNeoGeoSettings {
                board: CABINET.board(),
                firmware_class: self.class,
                recipe_supported,
                enhanced_options: false,
            },
        )
        .map_err(|e| io::Error::other(e.to_string()))?;
        session.enable_jamma();
        Ok(session)
    }
}
impl FamilyStart for Start {
    fn session(&self) -> io::Result<Box<dyn CoreSession>> {
        Ok(Box::new(self.boot(None)?))
    }
    fn spawn(
        &self,
        clock: BoxClock,
        saves: Option<SaveFolder>,
        options: RuntimeOptions,
    ) -> io::Result<(Runtime, FrameReceiver)> {
        let start = self.clone();
        Runtime::spawn_neogeo(clock, options, move || {
            let mut store = saves
                .map(|dir| NeoGeoStore::open(dir.path.join("arcade/mvs")))
                .transpose()?;
            NeoGeoDesktop::new(start.boot(store.as_mut())?, store)
        })
    }
    fn replay(
        &self,
        clock: BoxClock,
        options: RuntimeOptions,
        movie: Arc<BenchMovie>,
        _saves: Option<&Path>,
    ) -> io::Result<(Runtime, FrameReceiver)> {
        let start = self.clone();
        Runtime::spawn_neogeo(clock, options, move || {
            let cartridge = start.cartridge.to_core_cartridge(recipe::builtin().ok());
            let media = NeoGeoMedia {
                firmware: start.firmware,
                cartridges: vec![Some(cartridge)],
            };
            from_movie(&movie, media).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
        })
    }
    fn replays(&self) -> bool {
        true
    }
    fn facts(&self) -> StartFacts {
        StartFacts {
            model: Some("Neo Geo MVS"),
            ..StartFacts::default()
        }
    }
}

#[test]
fn arcade_delegates_to_mvs_and_leaves_regular_aes_controls_alone() {
    use top_content::neogeo::prepared::{PreparedImage, Region};
    use top_host_api::{DevicePath, PortSet};
    let mut image = PreparedImage::new("synthetic-v1", 0).unwrap();
    for (region, size) in [
        (Region::P, 0x10_0000),
        (Region::M1, 0x1_0000),
        (Region::S, 0x2_0000),
        (Region::C, 256),
        (Region::VA, 256),
    ] {
        image.set_region(region, vec![0; size]).unwrap();
    }
    let firmware = |board| {
        let aux = || (board == NeoGeoBoard::Mvs).then(|| vec![0; 0x2_0000].into());
        NeoGeoFirmware::new(
            board,
            vec![0; 0x2_0000].into(),
            aux(),
            aux(),
            vec![0; 0x1_0000].into(),
        )
        .unwrap()
    };
    let start = Start {
        firmware: firmware(NeoGeoBoard::Mvs),
        cartridge: Cartridge::from_image(image).unwrap(),
        bios: [0; 32],
        class: NeoGeoFirmwareClass::Stock,
        dips: 0xff,
    };
    let session = start.boot(None).unwrap();
    assert_eq!(session.board(), NeoGeoBoard::Mvs);
    crate::family::check_ports(super::PORTS, &session).unwrap();
    let aes = NeoGeoSession::boot(NeoGeoBoard::Aes, firmware(NeoGeoBoard::Aes), None).unwrap();
    assert_eq!(aes.board(), NeoGeoBoard::Aes);
    assert!(aes.controls(DevicePath::CONSOLE).is_none());
}
