// SPDX-License-Identifier: MPL-2.0
//! Gakken TV Boy (ADR-0081). A single cartridge supplies both program
//! and processor. The MC6847 mask is separate, required firmware. Neither
//! attachment is writable. Resolve both before starting the core thread.
//!
//! The optional top-level settings `user_content_facts` and
//! `reviewed_content_facts` name ADR-0077 files. For Auto, a `[[tvboy]]`
//! row in the user file precedes the compiled inventory, followed by the
//! reviewed file. Use `facts = { mcu = "u4" }` or `facts = { mcu = "v0p" }`.
//! An explicit `tvboy.mcu` setting wins over every row. The launch keeps
//! the winning source in [`StartFacts::hardware`] for diagnostics.

use std::{io, num::NonZeroU64, path::PathBuf, sync::Arc};

use sha1::{Digest, Sha1};
use top_content::{
    Family,
    facts::{Catalogue, Origin},
    firmware::{Folder, Slot, images, tvboy as mask},
};
use top_core::tvboy::{Cartridge, FIELD_TICKS, Firmware, MASK_LEN, Variant};
use top_host_api::{CoreSession, DevicePath, FrameRef, OptionDef, PortSet, StateError, Time};
use top_session::{
    FrameDigests, TvBoySession,
    tvboy::{self, MCU_KEY, PANEL, STICK, STICK_ID, STICK_LABEL},
};

use super::{DeviceDecl, FamilyRuntime, PortDecl};
use crate::{
    BoxClock, FrameReceiver, Runtime, RuntimeOptions,
    attachment::image_medium,
    save_media::SaveFolder,
    session::{RuntimeRewind, RuntimeSession, no_integrity_gate, runtime_rewind},
    start::{
        FamilyStart, FirmwareError, FirmwareFault, HardwareSource, Image, Medium, StartError,
        StartFacts, StartRequest,
    },
};

#[cfg(test)]
#[path = "tvboy/tests.rs"]
mod tests;

pub static RUNTIME: &dyn FamilyRuntime = &TvBoy;

struct TvBoy;

const IMAGE: Image = Image {
    slot: Slot::TvboyCharacters,
    len: MASK_LEN as u64,
    sha1: mask::SHA1,
};

const PORTS: &[PortDecl] = &[
    PortDecl {
        path: DevicePath::port(0),
        label: "Player 1",
        devices: &[DeviceDecl {
            id: STICK_ID,
            label: STICK_LABEL,
            controls: Some(&STICK),
            keys: None,
        }],
    },
    PortDecl {
        path: DevicePath::CONSOLE,
        label: "Console",
        devices: &[DeviceDecl {
            id: 0,
            label: "TV Boy panel",
            controls: Some(&PANEL),
            keys: None,
        }],
    },
];

impl FamilyRuntime for TvBoy {
    fn ports(&self) -> &'static [PortDecl] {
        PORTS
    }

    fn options(&self) -> Vec<OptionDef> {
        tvboy::options()
    }

    fn starts(&self) -> bool {
        true
    }

    fn check_medium(&self, role: &str, medium: &Medium) -> Result<(), StartError> {
        if role != "cartridge" {
            return Err(StartError::NoSlot { role: role.into() });
        }
        if medium.bytes_for(role)?.len() != size_of::<top_core::tvboy::cpu::Rom>() {
            return Err(invalid("TV Boy requires a 4096-byte cartridge program"));
        }
        Ok(())
    }

    fn prepare(&self, start: &StartRequest<'_>) -> Result<Box<dyn FamilyStart>, StartError> {
        Ok(Box::new(prepare(start, None, IMAGE)?))
    }
}

fn invalid(reason: &'static str) -> StartError {
    StartError::Content(Box::new(io::Error::new(io::ErrorKind::InvalidData, reason)))
}

/// The fitted processor and the evidence that selected it. An explicit
/// setting has no catalogue origin.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Processor<'a> {
    pub part: Variant,
    pub origin: Option<Origin<'a>>,
}

/// Resolve one checked cartridge. Hosts with ADR-0077 files pass their
/// indexed tables here. A missing row never implies a default processor.
///
/// # Errors
/// Refuses an unknown part or a program without evidence or a selection.
pub fn processor<'a>(
    choice: Option<&str>,
    hash: &[u8; 20],
    facts: &'a Catalogue,
) -> Result<Processor<'a>, StartError> {
    let part = match choice {
        Some("u4") => Variant::Mc6801U4,
        Some("v0p") => Variant::Hd6801V0P,
        None | Some("auto") => {
            let fact = facts.tvboy(hash).ok_or_else(|| {
                invalid("Unlisted TV Boy program. Select MC6801U4 or HD6801V0P for this cartridge.")
            })?;
            return Ok(Processor {
                part: fact.value,
                origin: Some(fact.origin),
            });
        }
        Some(_) => return Err(invalid("Unsupported TV Boy cartridge processor")),
    };
    Ok(Processor { part, origin: None })
}

/// Prepare with reviewed and player-supplied hardware facts.
///
/// # Errors
/// Reports the same content and firmware faults as the shared launcher.
pub fn prepare_with_catalogue(
    start: &StartRequest<'_>,
    facts: &Catalogue,
) -> Result<Box<dyn FamilyStart>, StartError> {
    Ok(Box::new(prepare(start, Some(facts), IMAGE)?))
}

fn prepare(
    start: &StartRequest<'_>,
    facts: Option<&Catalogue>,
    image: Image,
) -> Result<Start, StartError> {
    let content = start.content;
    if content.id.profile.key() != Family::Tvboy.system().info().key {
        return Err(invalid("Expected a TV Boy profile"));
    }
    let ([id], [medium @ Medium::Bytes(bytes)]) =
        (content.id.media.as_slice(), content.media.as_slice())
    else {
        return Err(invalid("TV Boy requires exactly one cartridge"));
    };
    RUNTIME.check_medium(&id.role, medium)?;
    if *id != image_medium(&id.role, bytes) {
        return Err(invalid("Cartridge identity does not match the program"));
    }
    let hash = Sha1::digest(bytes).into();
    let configured;
    let facts = if let Some(facts) = facts {
        facts
    } else {
        configured = start.catalogue()?;
        &configured
    };
    let selected = processor(start.option(MCU_KEY), &hash, facts)?;
    let cartridge = Cartridge::new(bytes.clone(), selected.part)
        .map_err(|_| invalid("Invalid TV Boy cartridge program"))?;
    let (firmware, path) = read_mask(start, image)?;
    Ok(Start {
        cartridge,
        source: selected
            .origin
            .map_or(HardwareSource::Explicit, HardwareSource::from),
        firmware: Arc::new(firmware),
        path,
        image,
    })
}

fn read_mask(start: &StartRequest<'_>, image: Image) -> Result<(Firmware, PathBuf), FirmwareError> {
    let refuse = |fault| FirmwareError {
        family: Family::Tvboy,
        fault,
    };
    let missing = || refuse(FirmwareFault::Missing(vec![image]));
    let path = start
        .chosen_firmware(image.slot)
        .or_else(|| {
            let folder = Folder::scan_for(start.firmware, &[image.slot]).ok()?;
            Some(folder.detected(image.slot)?.path.clone())
        })
        .ok_or_else(missing)?;
    // Bound a mistaken choice. Never report a prefix hash as a file digest.
    let (bytes, size) = images::read(&path, 4096).map_err(|error| {
        if error.kind() == io::ErrorKind::NotFound {
            missing()
        } else {
            refuse(FirmwareFault::Unusable {
                image,
                detail: error.kind().to_string(),
            })
        }
    })?;
    if bytes.len() as u64 != size {
        return Err(refuse(FirmwareFault::Unusable {
            image,
            detail: format!("Expected {} bytes, found {size}", image.len),
        }));
    }
    let sha1 = format!("{:x}", Sha1::digest(&bytes));
    let wrong = || {
        refuse(FirmwareFault::Wrong {
            image,
            found: size,
            sha1: sha1.clone(),
        })
    };
    let raw: &[u8; MASK_LEN] = bytes.as_slice().try_into().map_err(|_| wrong())?;
    if sha1 != image.sha1 {
        return Err(wrong());
    }
    Ok((Firmware::new(raw, mask::decode(raw)), path))
}

#[derive(Clone)]
struct Start {
    cartridge: Cartridge,
    source: HardwareSource,
    firmware: Arc<Firmware>,
    path: PathBuf,
    image: Image,
}

impl Start {
    fn boot(&self) -> io::Result<TvBoySession> {
        TvBoySession::boot(self.cartridge.clone(), &self.firmware, NonZeroU64::MIN)
            .map_err(|error| io::Error::other(format!("TV Boy power-on failed ({error:?})")))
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
            model: Some(match self.cartridge.variant() {
                Variant::Mc6801U4 => "TV Boy (MC6801U4)",
                Variant::Hd6801V0P => "TV Boy (HD6801V0P)",
                Variant::Mc6803 => "MC6803",
            }),
            firmware: vec![(self.image, Some(self.path.clone()))],
            hardware: vec![(MCU_KEY, self.source.clone())],
            ..StartFacts::default()
        }
    }
}

runtime_rewind!(TvBoySession, no_integrity_gate);

impl RuntimeSession for TvBoySession {
    fn core(&mut self) -> &mut dyn CoreSession {
        self
    }

    fn cut(&self) -> Time {
        TvBoySession::cut(self)
    }

    fn ticks_per_second(&self) -> NonZeroU64 {
        TvBoySession::ticks_per_second()
    }

    fn state_hash(&mut self) -> Result<u64, StateError> {
        TvBoySession::state_hash(self)
    }

    fn slot_ready(&self) -> bool {
        self.cut().edge % FIELD_TICKS == 0
    }

    fn active_lines(&self) -> Option<u32> {
        Some(self.av_info().height)
    }

    fn port_one_device(&self) -> Option<u32> {
        self.device(0)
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
