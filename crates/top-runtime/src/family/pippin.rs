// SPDX-License-Identifier: MPL-2.0
//! Apple Pippin ports and console storage. Only the Atmark has known RAM
//! banks (U-5022). The caller supplies the identified firmware and the
//! imported disc set until the desktop has firmware selection (M-3).
//!
//! ADR-0070 raw files hold the chip bytes. The parameter memory's clock file
//! holds the Cuda seconds since 1904 (u32), then the ADR-0069 stamp (u64),
//! both big-endian. A raw clock without a stamp keeps its date (K6).
//! Fixed starts leave that file alone.

use std::{io, num::NonZeroU64};

use top_core::pippin::{DiscSet, Kept, Launch, Model, PippinExt};
use top_host_api::{
    CoreSession, DevicePath, FrameRef, SaveDecl, SaveId, Time,
    clock::{self, CivilTime, ClockBase, ClockChoice, ClockDecl, ClockKind, ClockOrigin},
    saves::{ClockPart, FirstImage, SaveForm, SaveOwner, SaveSize},
};
use top_session::{
    FrameDigests, PippinSession,
    pippin::{APPLEJACK, CONTROLS, EMPTY, FLASH, PARAMETER_RAM},
    save_set::{DetachReason, SaveSet},
};

use super::{DeviceDecl, FamilyRuntime, PortDecl};
use crate::{
    CdTrayStatus, RuntimeSession,
    config::Config,
    save_media::{Attached, FileSize, SaveFolder, SaveStore},
    save_names::{Holder, save_files},
};

pub static RUNTIME: &dyn FamilyRuntime = &Pippin;

struct Pippin;

const MODEL: &str = "atmark";
const FLASH_BYTES: u32 = 128 * 1024;
const PARAMETER_BYTES: u32 = 256;
const SAVES: &[SaveDecl] = &[
    SaveDecl {
        key: "flash",
        label: "Flash memory",
        owner: SaveOwner::Console,
        size: SaveSize::Fixed(FLASH_BYTES),
        form: SaveForm::Raw,
        clock: ClockPart::None,
        extension: "sav",
        first: FirstImage::Fill(0xff),
    },
    SaveDecl {
        key: "parameter-ram",
        label: "Parameter RAM",
        owner: SaveOwner::Console,
        size: SaveSize::Fixed(PARAMETER_BYTES),
        form: SaveForm::Raw,
        clock: ClockPart::Beside,
        extension: "sav",
        first: FirstImage::Fill(0),
    },
];

const CLOCKS: &[ClockDecl] = &[ClockDecl {
    path: DevicePath::CONSOLE,
    role: SAVES[PARAMETER_RAM.decl as usize].key,
    kind: ClockKind::Date {
        fixed: CivilTime::Y2000,
    },
}];

const DEVICES: &[DeviceDecl] = &[
    DeviceDecl {
        id: APPLEJACK,
        label: "AppleJack",
        controls: Some(&CONTROLS),
        keys: None,
    },
    DeviceDecl {
        id: EMPTY,
        label: "Nothing",
        controls: None,
        keys: None,
    },
];

const PORTS: &[PortDecl] = &[
    PortDecl {
        path: DevicePath::port(0),
        label: "Controller port 1",
        devices: DEVICES,
    },
    PortDecl {
        path: DevicePath::port(1),
        label: "Controller port 2",
        devices: DEVICES,
    },
];

impl FamilyRuntime for Pippin {
    fn ports(&self) -> &'static [PortDecl] {
        PORTS
    }

    fn saves(&self) -> &'static [SaveDecl] {
        SAVES
    }

    fn console(&self, _: &Config, _: &str) -> &'static str {
        MODEL
    }

    fn clocks(&self) -> &'static [ClockDecl] {
        CLOCKS
    }
}

fn attach(store: Option<&mut SaveStore>, id: SaveId, bytes: u32) -> io::Result<Attached> {
    let Some(store) = store else {
        return Ok(Attached::default());
    };
    let files = save_files(
        "pippin",
        SAVES,
        usize::from(id.decl),
        Holder::Console(MODEL),
    )
    .map_err(|error| io::Error::other(format!("Save file name: {error:?}")))?;
    store.attach(id, &files, FileSize::Exactly(u64::from(bytes)))
}

fn invalid_clock() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "Invalid Pippin clock file")
}

fn read_clock(bytes: &[u8]) -> io::Result<(u32, Option<u64>)> {
    let (seconds, stamp) = bytes.split_first_chunk().ok_or_else(invalid_clock)?;
    let stamp = match stamp {
        [] => None,
        bytes => Some(u64::from_be_bytes(
            bytes.try_into().map_err(|_| invalid_clock())?,
        )),
    };
    Ok((u32::from_be_bytes(*seconds), stamp))
}

/// A running Atmark and its console-owned files.
pub struct Console {
    session: PippinSession,
    files: Option<SaveStore>,
    base: Option<ClockBase>,
    origin: ClockOrigin,
}

impl Console {
    /// Start with an already identified ROM. The same console files serve
    /// every disc. No folder starts a new console without a writer.
    ///
    /// # Errors
    /// Refuses unreadable or damaged saves and invalid launch media.
    pub fn open(
        rom: Box<[u8]>,
        discs: DiscSet,
        choice: ClockChoice,
        folder: Option<SaveFolder>,
    ) -> io::Result<Self> {
        let leave_unfit = folder.as_ref().is_some_and(|folder| folder.leave_unfit);
        let mut files = folder.map(SaveStore::open).transpose()?;
        let flash = attach(files.as_mut(), FLASH, FLASH_BYTES)?;
        let mut ram = attach(files.as_mut(), PARAMETER_RAM, PARAMETER_BYTES)?;
        let clock = match ram.clock.as_deref().map(read_clock).transpose() {
            Ok(clock) => clock,
            Err(_) if leave_unfit => {
                // The two files share one battery and one write authority.
                ram.memory = None;
                ram.detached = Some(DetachReason::Unfit);
                None
            }
            Err(error) => return Err(error),
        };
        let role = PARAMETER_RAM.role(SAVES);
        let stamps = clock.map(|(_, stamp)| (role.as_str(), stamp));
        let (start, notices) =
            clock::resolve(choice, stamps.as_slice()).map_err(|error| io::Error::other(error.0))?;
        let origin = ClockOrigin::of(&start, &notices, &role);
        let mut kept = Kept {
            parameters: [0; PARAMETER_BYTES as usize],
            seconds: clock.map_or(0, |(seconds, _)| seconds),
        };
        if let Some(bytes) = ram.memory {
            kept.parameters.copy_from_slice(&bytes);
        }
        let mut launch = Launch::new(Model::Atmark, rom, start.now);
        launch.discs = discs;
        launch.flash = flash.memory.as_deref();
        launch.kept = Some(&kept);
        let utc = match choice {
            ClockChoice::Host(host) => {
                launch.away = start.away(&role);
                Some(host.utc)
            }
            ClockChoice::Fixed(_) => None,
            ClockChoice::Entered(_) => Some(crate::save_media::utc()),
        };
        let mut session = PippinSession::boot(launch, NonZeroU64::MIN, SaveSet::new())
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        for (id, detached) in [(FLASH, flash.detached), (PARAMETER_RAM, ram.detached)] {
            if let Some(why) = detached {
                session.saves().detach(id, why);
            }
        }
        let base = utc.map(|utc| ClockBase::new(utc, session.cut(), 0));
        Ok(Self {
            session,
            files,
            base,
            origin,
        })
    }

    /// Apply ADR-0069 K3 only at confirmed cuts.
    fn follow(&mut self, utc: u64) -> Option<(u32, u64)> {
        let base = self.base.as_mut()?;
        let (cut, seconds, writes, foreign) = self.session.confirmed_clock();
        if foreign {
            *base = ClockBase::new(utc, cut, writes);
        } else {
            base.follow(utc, cut, writes);
        }
        let stamp = base.stamp(utc, cut, PippinSession::ticks_per_second());
        Some((seconds, stamp))
    }
}

impl RuntimeSession for Console {
    fn core(&mut self) -> &mut dyn CoreSession {
        &mut self.session
    }

    fn cut(&self) -> Time {
        self.session.cut()
    }

    fn ticks_per_second(&self) -> NonZeroU64 {
        PippinSession::ticks_per_second()
    }

    fn core_shutdown_requested(&self) -> bool {
        self.session.system().pippin_is_off()
    }

    fn cd_tray(&mut self) -> Option<CdTrayStatus> {
        let media = self.session.media()?;
        CdTrayStatus::new(media.ejected(), media.image_count(), media.image_index())
    }

    fn frame_digests(&mut self) -> Option<FrameDigests> {
        self.session.digests()
    }

    fn restored_picture(&self) -> Option<FrameRef<'_>> {
        self.session.retained_picture()
    }

    fn saves(&mut self) -> Option<&mut SaveSet> {
        Some(self.session.saves())
    }

    fn take_save_store(&mut self) -> Option<SaveStore> {
        self.files.take()
    }

    fn finish_field(&mut self) {
        if self.base.is_some() {
            self.follow(crate::save_media::utc());
        }
    }

    fn save_clock(&mut self, id: SaveId, utc: u64) -> Option<Vec<u8>> {
        if id != PARAMETER_RAM {
            return None;
        }
        let (seconds, stamp) = self.follow(utc)?;
        let mut bytes = seconds.to_be_bytes().to_vec();
        bytes.extend(stamp.to_be_bytes());
        Some(bytes)
    }

    fn clock_readings(&self) -> Vec<clock::ClockReading> {
        let seconds = u64::from(self.session.system().pippin_kept().seconds);
        let date = seconds.checked_sub(2_082_844_800).and_then(CivilTime::new);
        vec![clock::ClockReading {
            path: DevicePath::CONSOLE,
            origin: Some(self.origin),
            value: clock::ClockValue::Date(date),
        }]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        family::{check_ports, check_saves},
        save_media::SaveMedia,
        tests::Scratch,
    };
    use top_core::pippin::ROM_BYTES;
    use top_host_api::clock::HostInstant;

    fn start(dir: &Scratch, choice: ClockChoice) -> io::Result<Console> {
        Console::open(
            vec![0; ROM_BYTES].into(),
            DiscSet::default(),
            choice,
            Some(dir.0.clone().into()),
        )
    }

    fn close(mut console: Console) {
        let mut writer = SaveMedia::take(&mut console).unwrap().unwrap();
        writer
            .commit(std::time::Duration::ZERO, &mut console)
            .unwrap();
        writer.close(&mut console).unwrap();
    }

    #[test]
    fn pippin_console_files_survive_reopen_and_a_fixed_clock_leaves_no_stamp() {
        let dir = Scratch::new();
        let fixed = ClockChoice::Fixed(CivilTime::Y2000);
        let mut console = start(&dir, fixed).unwrap();
        check_saves("pippin", SAVES).unwrap();
        check_ports(PORTS, &console.session).unwrap();
        for port in 0..2 {
            for device in DEVICES {
                console.set_port_device(port, device.id).unwrap();
                check_ports(PORTS, &console.session).unwrap();
            }
        }
        assert!(console.rewind_session().is_none());
        assert!(console.cd_tray().is_none());
        assert_eq!(console.save_clock(PARAMETER_RAM, 123), None);
        let flash = vec![0x31; FLASH_BYTES as usize];
        let parameters = [0x56; 256];
        console.session.saves().confirm(FLASH, &flash);
        console.session.saves().confirm(PARAMETER_RAM, &parameters);
        close(console);
        let rom = dir.0.join("pippin-flash-atmark.sav");
        let ram = dir.0.join("pippin-parameter-ram-atmark.sav");
        assert_eq!(std::fs::read(&rom).unwrap(), flash);
        assert_eq!(std::fs::read(&ram).unwrap(), parameters);
        assert!(!ram.with_extension("rtc").exists());
        let next = start(&dir, fixed).unwrap();
        let system = next.session.system();
        assert_eq!(system.pippin_flash().bytes(), flash);
        assert_eq!(system.pippin_kept().parameters, parameters);
        close(next);
        std::fs::write(&rom, [0; 8]).unwrap();
        assert_eq!(
            start(&dir, fixed).err().unwrap().kind(),
            io::ErrorKind::InvalidData
        );
        assert_eq!(std::fs::read(rom).unwrap(), [0; 8]);
    }

    #[test]
    fn pippin_power_cycle_keeps_the_clock_base_and_a_file_load_replaces_it() {
        use top_host_api::{ResetKind, StateContext};

        let dir = Scratch::new();
        let host = ClockChoice::Host(HostInstant {
            utc: 15,
            offset_seconds: 0,
        });
        let mut console = start(&dir, host).unwrap();
        let state = console.session.save_bytes(StateContext::File).unwrap();
        let seconds = console.session.system().pippin_kept().seconds;
        let saved = |console: &mut Console, now| {
            let bytes = console.save_clock(PARAMETER_RAM, now).unwrap();
            read_clock(&bytes).unwrap()
        };
        assert_eq!(saved(&mut console, 20), (seconds, Some(15)));
        console.core().reset(ResetKind::PowerOn).unwrap();
        assert_eq!(saved(&mut console, 25), (seconds, Some(15)));
        assert_eq!(saved(&mut console, 30), (seconds, Some(15)));
        assert!(console.session.saves().offer(PARAMETER_RAM).is_none());
        console
            .session
            .load_bytes(StateContext::File, &state)
            .unwrap();
        assert_eq!(saved(&mut console, 35), (seconds, Some(35)));
        assert_eq!(saved(&mut console, 40), (seconds, Some(35)));
    }

    #[test]
    fn pippin_parameter_clock_resumes_from_its_stamp_and_rejects_bad_files() {
        let dir = Scratch::new();
        let clock = dir.0.join("pippin-parameter-ram-atmark.rtc");
        let bytes = [123_u32.to_be_bytes().as_slice(), &10_u64.to_be_bytes()].concat();
        std::fs::write(&clock, &bytes).unwrap();
        let host = ClockChoice::Host(HostInstant {
            utc: 15,
            offset_seconds: 0,
        });
        let mut console = start(&dir, host).unwrap();
        assert_eq!(console.session.system().pippin_kept().seconds, 128);
        let encoded = console.save_clock(PARAMETER_RAM, 20).unwrap();
        assert_eq!(read_clock(&encoded).unwrap(), (128, Some(15)));
        drop(console);
        close(start(&dir, ClockChoice::Fixed(CivilTime::Y2000)).unwrap());
        assert_eq!(std::fs::read(&clock).unwrap(), bytes);
        std::fs::write(&clock, &bytes[..4]).unwrap();
        let raw = start(&dir, host).unwrap();
        assert_eq!(raw.session.system().pippin_kept().seconds, 123);
        assert_eq!(raw.origin.notice, Some(clock::ClockNotice::NoStamp));
        drop(raw);
        std::fs::write(&clock, [0; 11]).unwrap();
        assert_eq!(
            start(&dir, host).err().unwrap().kind(),
            io::ErrorKind::InvalidData
        );
        let mut detached = Console::open(
            vec![0; ROM_BYTES].into(),
            DiscSet::default(),
            host,
            Some(SaveFolder {
                path: dir.0.clone(),
                leave_unfit: true,
            }),
        )
        .unwrap();
        let saves = detached.session.saves();
        assert_eq!(saves.detached(PARAMETER_RAM), Some(DetachReason::Unfit));
        assert_eq!(saves.detached(FLASH), None);
        close(detached);
        assert_eq!(std::fs::read(clock).unwrap(), [0; 11]);
    }
}
