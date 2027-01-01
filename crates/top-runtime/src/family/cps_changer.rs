// SPDX-License-Identifier: MPL-2.0
//! Standalone CPS Changer. Whole sets pass through the same verified
//! member resolver as cabinets, with a home-only registry and namespace.
use super::{DeviceDecl, FamilyRuntime, PortDecl, SetInfo};
use crate::{
    BoxClock, FrameReceiver, Runtime, RuntimeOptions,
    config::Config,
    save_media::SaveFolder,
    session::{RuntimeRewind, RuntimeSession, no_integrity_gate, runtime_rewind},
    start::{Content, FamilyStart, Medium, StartError, StartFacts, StartRequest},
};
use std::{io, num::NonZeroU64, path::Path, sync::Arc};
use top_content::arcade::{self, Error};
use top_core::{
    arcade::{GameDef, LoadedRegions},
    cps_changer::{MASTER_HZ, REGISTRY},
};
use top_host_api::{CoreSession, DevicePath, FrameRef, PortSet, StateError, Time};
use top_session::{
    CpsChangerSession, PauseHandle,
    cps_changer::{PAD_ID, devices::PAD},
};

pub static RUNTIME: &dyn FamilyRuntime = &Home;
struct Home;
const DEVICES: &[DeviceDecl] = &[DeviceDecl {
    id: PAD_ID,
    label: "CPS Fighter",
    controls: Some(&PAD),
    keys: None,
}];
const PORTS: &[PortDecl] = &[
    PortDecl {
        path: DevicePath::port(0),
        label: "Player 1",
        devices: DEVICES,
    },
    PortDecl {
        path: DevicePath::port(1),
        label: "Player 2",
        devices: DEVICES,
    },
];
fn game(bytes: &[u8]) -> Result<&'static GameDef, StartError> {
    let name = std::str::from_utf8(bytes).unwrap_or_default();
    REGISTRY
        .game(name)
        .ok_or_else(|| StartError::Content(Box::new(Error::UnknownSet(name.into()))))
}
impl FamilyRuntime for Home {
    fn ports(&self) -> &'static [PortDecl] {
        PORTS
    }
    fn starts(&self) -> bool {
        true
    }
    fn scan_set(&self, path: &Path) -> Option<SetInfo> {
        let game = arcade::scan(&REGISTRY, path)?;
        Some(SetInfo {
            set_name: game.set.set_name,
            board: game.driver.board_id.key(),
            parent_set: game.set.parent.or(game.set.archive_parent),
            title: game.title,
            descriptor: game.set.set_name.as_bytes(),
        })
    }
    fn whole_set(
        &self,
        path: &Path,
        firmware: &Path,
        _: &Config,
        explicit: bool,
        _: Option<&Path>,
    ) -> Option<Result<Content, StartError>> {
        if !explicit && self.scan_set(path).is_none() {
            return None;
        }
        Some(
            arcade::resolve(&REGISTRY, path, firmware, None)
                .map(|set| super::arcade::set_content("cps_changer", set))
                .map_err(|error| StartError::Content(Box::new(error))),
        )
    }
    fn check_medium(&self, role: &str, medium: &Medium) -> Result<(), StartError> {
        if role != "cartridge" {
            return Err(StartError::NoSlot { role: role.into() });
        }
        game(medium.bytes_for(role)?).map(drop)
    }
    fn prepare(&self, start: &StartRequest<'_>) -> Result<Box<dyn FamilyStart>, StartError> {
        let Some(Medium::Bytes(bytes)) = start.content.medium("cartridge") else {
            return Err(StartError::NoSlot {
                role: "cartridge".into(),
            });
        };
        let game = game(bytes)?;
        let regions = super::arcade::regions(&REGISTRY, game, start.content)?;
        Ok(Box::new(Start {
            game,
            regions: Arc::new(regions),
        }))
    }
}
#[derive(Clone)]
struct Start {
    game: &'static GameDef,
    regions: Arc<LoadedRegions>,
}
impl Start {
    fn boot(&self) -> io::Result<CpsChangerSession> {
        CpsChangerSession::boot(self.game, &self.regions, NonZeroU64::MIN)
            .map_err(|e| io::Error::other(format!("CPS Changer boot: {e:?}")))
    }
}
impl FamilyStart for Start {
    fn session(&self) -> io::Result<Box<dyn CoreSession>> {
        Ok(Box::new(self.boot()?))
    }
    fn spawn(
        &self,
        clock: BoxClock,
        _: Option<SaveFolder>,
        options: RuntimeOptions,
    ) -> io::Result<(Runtime, FrameReceiver)> {
        let start = self.clone();
        Runtime::spawn_with(clock, None, options, move |_| start.boot())
    }
    fn facts(&self) -> StartFacts {
        StartFacts {
            model: Some(self.game.title),
            ..StartFacts::default()
        }
    }
}
runtime_rewind!(CpsChangerSession, no_integrity_gate);

impl RuntimeSession for CpsChangerSession {
    fn core(&mut self) -> &mut dyn CoreSession {
        self
    }
    fn cut(&self) -> Time {
        self.cut()
    }
    fn ticks_per_second(&self) -> NonZeroU64 {
        NonZeroU64::new(u64::from(MASTER_HZ)).unwrap()
    }
    fn slot_ready(&self) -> bool {
        self.slot_ready()
    }
    fn pause_handle(&mut self) -> Option<PauseHandle> {
        Some(CpsChangerSession::pause_handle(self))
    }
    fn active_lines(&self) -> Option<u32> {
        Some(self.av_info().height)
    }
    fn port_one_device(&self) -> Option<u32> {
        PortSet::device(self, 0)
    }
    fn port_two_device(&self) -> Option<u32> {
        PortSet::device(self, 1)
    }
    fn restored_picture(&self) -> Option<FrameRef<'_>> {
        Some(self.retained_picture())
    }
    fn rewind_session(&mut self) -> Option<&mut dyn RuntimeRewind> {
        Some(self)
    }
}

#[cfg(test)]
#[path = "cps_changer/tests.rs"]
mod tests;
