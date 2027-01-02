// SPDX-License-Identifier: MPL-2.0
//! Japanese TP 2001. Validate the single optional cartridge before looking
//! for the required system image. A selected file always takes precedence
//! over folder discovery. Neither a filename nor the host path is identity.

use std::{io, num::NonZeroU64};

use sha1::{Digest as _, Sha1};
use top_content::{
    Family,
    firmware::{Folder, Slot, images},
    pyuta::{CARTRIDGE, SYSTEM_SHA1, cartridge},
};
use top_core::pyuta::{Cartridge, FIELD_TICKS, Firmware, MediaError};
use top_host_api::{CoreSession, DevicePath, FrameRef, PortSet, StateError, Time};
use top_session::{
    FrameDigests, PyutaSession,
    pyuta::{DISC, DISC_ID, DISC_LABEL, PANEL, PyutaBoot},
};

use super::{DeviceDecl, FamilyRuntime, PortDecl};
use crate::{
    BoxClock, FrameReceiver, Runtime, RuntimeOptions,
    attachment::image_medium,
    save_media::SaveFolder,
    session::{RuntimeRewind, RuntimeSession, no_integrity_gate, runtime_rewind},
    start::{
        Content, FamilyStart, FirmwareError, FirmwareFault, Image, Medium, StartError, StartFacts,
        StartRequest,
    },
};

#[cfg(test)]
#[path = "pyuta/tests.rs"]
mod tests;

pub static RUNTIME: &dyn FamilyRuntime = &PyutaJr;

struct PyutaJr;

const IMAGE: Image = Image {
    slot: Slot::PyutaJr,
    len: Slot::PyutaJr.size(),
    sha1: SYSTEM_SHA1,
};

const HANDSETS: &[DeviceDecl] = &[DeviceDecl {
    id: DISC_ID,
    label: DISC_LABEL,
    controls: Some(&DISC),
    keys: None,
}];

const PORTS: &[PortDecl] = &[
    PortDecl {
        path: DevicePath::port(0),
        label: "Player 1",
        devices: HANDSETS,
    },
    PortDecl {
        path: DevicePath::port(1),
        label: "Player 2",
        devices: HANDSETS,
    },
    PortDecl {
        path: DevicePath::CONSOLE,
        label: "Console",
        devices: &[DeviceDecl {
            id: 0,
            label: "Pyūta Jr. panel",
            controls: None,
            keys: Some(&PANEL),
        }],
    },
];

impl FamilyRuntime for PyutaJr {
    fn ports(&self) -> &'static [PortDecl] {
        PORTS
    }

    fn starts(&self) -> bool {
        true
    }

    fn check_medium(&self, role: &str, medium: &Medium) -> Result<(), StartError> {
        plug_in(role, medium).map(drop)
    }

    fn prepare(&self, start: &StartRequest<'_>) -> Result<Box<dyn FamilyStart>, StartError> {
        let cartridge = slot(start.content)?;
        let firmware = firmware(start)?;
        Ok(Box::new(Start(PyutaBoot {
            firmware,
            cartridge,
        })))
    }
}

fn invalid(reason: &'static str) -> StartError {
    StartError::Content(Box::new(io::Error::new(io::ErrorKind::InvalidData, reason)))
}

fn plug_in(role: &str, medium: &Medium) -> Result<Cartridge, StartError> {
    if role != CARTRIDGE {
        return Err(StartError::NoSlot { role: role.into() });
    }
    cartridge(medium.bytes_for(role)?.clone()).map_err(|error| match error {
        MediaError::AmbiguousBoard => invalid("The Pyūta Jr. system ROM belongs in the BIOS slot"),
        _ => invalid("Expected an 8, 16 or 32 KiB Pyūta Jr. cartridge"),
    })
}

fn slot(content: &Content) -> Result<Option<Cartridge>, StartError> {
    if content.id.profile.key() != Family::Pyuta.system().info().key {
        return Err(invalid("Expected a Pyūta Jr. profile"));
    }
    match (content.id.media.as_slice(), content.media.as_slice()) {
        ([], []) => Ok(None),
        ([id], [medium @ Medium::Bytes(bytes)]) => {
            let cart = plug_in(&id.role, medium)?;
            if *id != image_medium(CARTRIDGE, bytes) {
                return Err(invalid("Cartridge identity does not match the image"));
            }
            Ok(Some(cart))
        }
        _ => Err(invalid("The Pyūta Jr. has one cartridge slot")),
    }
}

fn firmware(start: &StartRequest<'_>) -> Result<Firmware, FirmwareError> {
    let refuse = |fault| FirmwareError {
        family: Family::Pyuta,
        fault,
    };
    let missing = || refuse(FirmwareFault::Missing(vec![IMAGE]));
    let path = start
        .chosen_firmware(IMAGE.slot)
        .or_else(|| {
            let folder = Folder::scan_for(start.firmware, &[IMAGE.slot]).ok()?;
            Some(folder.detected(IMAGE.slot)?.path.clone())
        })
        .ok_or_else(missing)?;
    // Include computer-sized images in diagnostics without reading unbounded files.
    let (bytes, size) = images::read(&path, IMAGE.len * 4).map_err(|error| {
        if error.kind() == io::ErrorKind::NotFound {
            missing()
        } else {
            refuse(FirmwareFault::Unusable {
                image: IMAGE,
                detail: error.kind().to_string(),
            })
        }
    })?;
    if bytes.len() as u64 != size {
        return Err(refuse(FirmwareFault::Unusable {
            image: IMAGE,
            detail: format!("Expected {} bytes, found {size}", IMAGE.len),
        }));
    }
    let digest = Sha1::digest(&bytes);
    Firmware::resolve(Some((bytes.into(), digest.into()))).map_err(|_| {
        refuse(FirmwareFault::Wrong {
            image: IMAGE,
            found: size,
            sha1: format!("{digest:x}"),
        })
    })
}

#[derive(Clone)]
struct Start(PyutaBoot);

impl Start {
    fn boot(&self) -> io::Result<PyutaSession> {
        PyutaSession::boot(self.0.clone(), NonZeroU64::MIN)
            .map_err(|error| io::Error::other(format!("Pyūta Jr. power-on failed ({error:?})")))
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
            model: Some("Tomy Pyūta Jr."),
            firmware: vec![(IMAGE, None)],
            ..StartFacts::default()
        }
    }
}

runtime_rewind!(PyutaSession, no_integrity_gate);

impl RuntimeSession for PyutaSession {
    fn core(&mut self) -> &mut dyn CoreSession {
        self
    }

    fn cut(&self) -> Time {
        PyutaSession::cut(self)
    }

    fn ticks_per_second(&self) -> NonZeroU64 {
        PyutaSession::ticks_per_second()
    }

    fn slot_ready(&self) -> bool {
        self.cut().edge % FIELD_TICKS == 0
    }

    fn state_hash(&mut self) -> Result<u64, StateError> {
        PyutaSession::state_hash(self)
    }

    fn active_lines(&self) -> Option<u32> {
        Some(self.av_info().height)
    }

    fn port_one_device(&self) -> Option<u32> {
        self.device(0)
    }

    fn port_two_device(&self) -> Option<u32> {
        self.device(1)
    }

    fn restored_picture(&self) -> Option<FrameRef<'_>> {
        self.retained_picture()
    }

    fn frame_digests(&mut self) -> Option<FrameDigests> {
        self.digests()
    }

    fn rewind_session(&mut self) -> Option<&mut dyn RuntimeRewind> {
        Some(self)
    }
}
