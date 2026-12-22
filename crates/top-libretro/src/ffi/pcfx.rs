// SPDX-License-Identifier: MPL-2.0
//! PC-FX / PC-FXGA libretro adapter (`tower_pcfx`, #779).
//!
//! # Overview
//!
//! `tower_pcfx` is its own core, not a joint NEC core with the PC Engine:
//! #275 ships one core per system. The `tower-pcfx` feature selects it.
//! Launch follows the desktop runtime (`PcfxLaunch`), which front ends on the
//! session layer may not link: CUE, CHD or an M3U of them boot discs, and the
//! first disc selects the console or the PC-FXGA card; `HuEXE` files, alone or
//! listed in upload order, boot the card directly.
//!
//! # Behaviour and quirks
//!
//! 1. Firmware comes from the system directory: `pcfx.rom`, `pcfxbios.bin`
//!    or `pcfxv101.bin` for the console and `pcfxga.rom` for the card. The
//!    first one whose SHA-1 is admitted wins.
//! 2. There are two save memories and libretro has one `SAVE_RAM` id, and
//!    both belong to the console, not to a game. So the core does not lend
//!    them to the frontend. It writes `pcfx-internal.bkp` and, when the card
//!    is fitted, `pcfx-fxbmp.bkp` in the save directory, the names and raw
//!    layout of the desktop application. Only confirmed contents are written.
//!    An unreadable or wrong-sized file is left alone and that store stays
//!    private to the session, as it does after loading a File state whose
//!    store differs.
//! 3. Savestates use the session's envelope. Netplay gets the File form.
//! 4. No memory is exposed to the frontend: no `RetroAchievements` map for
//!    PC-FX has been verified.
//! 5. The frame rate follows progressive fields. Interlaced fields keep the
//!    last reported rate, so that alternating field lengths do not restart
//!    the frontend's audio and video drivers on every frame.
//!
//! # Known unknowns
//!
//! None of its own; the board's are listed in `top_core::pcfx`.
//!
//! # References
//!
//! 1. `crates/top-runtime/src/pcfx.rs` (launch resolution and save stores).
//! 2. `crates/top-session/src/pcfx/mod.rs` (session, discs, ports, options).

use std::{
    error::Error,
    ffi::CStr,
    fs,
    io::{self, Read, Write},
    num::NonZeroU64,
    path::{Path, PathBuf},
};

use top_content::{
    ImportOptions, PcfxBoard, StreamOptions, firmware::pcfx as firmware, pcfx as content,
    read_disc_playlist, stream_disc,
};
use top_core::pcfx::{
    PcfxSaveStore,
    board::{PCFX_BACKUP_SIZE, PCFX_BIOS_SHA1, PCFX_FXBMP_SIZE, PCFX_FXGA_BIOS_SHA1},
};
use top_host_api::{CoreSession, MediaControl};
use top_session::{
    PCFX_FXBMP_KEY, PcfxBios, PcfxBoot, PcfxSession, WriteAck, pcfx_backup_filename,
    pcfx_fxbmp_option,
};

use super::{Core, Environment, Session, abi, core, frontend_directory, message, ngcd, options};

pub(super) const FILTERED: bool = cfg!(feature = "tower-pcfx");
pub(super) const NAME: &CStr = c"TopEmu (PC-FX)";
pub(super) const EXTENSIONS: &CStr = c"cue|chd|m3u|ex|huexe";

pub(super) fn register(environment: Environment) {
    options::register_schema(environment, &[], &[pcfx_fxbmp_option()]);
}

pub(super) const fn supports_device(device: u32) -> bool {
    matches!(
        device,
        abi::RETRO_DEVICE_NONE | abi::RETRO_DEVICE_JOYPAD | abi::RETRO_DEVICE_MOUSE
    )
}

/// The rate to report with a frame of `height` lines (quirk 5).
pub(super) fn steady_fps(height: u32, current: f64, reported: f64) -> f64 {
    if height > 240 { reported } else { current }
}

pub(super) struct LoadedPcfx {
    pub(super) session: PcfxSession,
    saves: Option<PathBuf>,
    write_failed: bool,
}

impl LoadedPcfx {
    pub(super) fn pump_saves(&mut self, environment: Environment) {
        let Some(directory) = &self.saves else { return };
        for store in PcfxSaveStore::ALL {
            let Some((id, bytes)) = self.session.take_backup_write(store) else {
                continue;
            };
            let path = directory.join(pcfx_backup_filename(store));
            let ack = match write_backup(&path, &bytes) {
                Ok(()) => {
                    self.write_failed = false;
                    WriteAck::Complete
                }
                Err(error) => {
                    // The session offers it again; say so once.
                    if !self.write_failed {
                        message::notify(
                            environment,
                            &format!("Could not save PC-FX backup memory: {error}"),
                        );
                    }
                    self.write_failed = true;
                    WriteAck::Incomplete
                }
            };
            self.session.acknowledge_backup_write(store, id, ack);
        }
    }

    pub(super) fn report_private_save(&mut self, environment: Environment) {
        if let Some(effect) = self.session.take_backup_notice()
            && let top_host_api::EffectKind::Message(notice) = effect.kind
        {
            message::notify(environment, &notice.text);
        }
    }
}

fn write_backup(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let temporary = path.with_extension(format!("bkp.{}.tmp", std::process::id()));
    let written = fs::File::create(&temporary)
        .and_then(|mut file| {
            file.write_all(bytes)?;
            file.sync_all()
        })
        .and_then(|()| fs::rename(&temporary, path));
    if written.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    written
}

/// A store image from the save directory. A missing file is a new store.
fn read_backup(directory: &Path, store: PcfxSaveStore) -> Result<Option<Vec<u8>>, String> {
    let size = match store {
        PcfxSaveStore::Internal => PCFX_BACKUP_SIZE,
        PcfxSaveStore::FxBmp => PCFX_FXBMP_SIZE,
    };
    let name = pcfx_backup_filename(store);
    let file = match fs::File::open(directory.join(name)) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("{name}: {error}")),
    };
    let mut bytes = Vec::new();
    file.take(size as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| format!("{name}: {error}"))?;
    if bytes.len() == size {
        Ok(Some(bytes))
    } else {
        Err(format!("{name}: expected {size} bytes"))
    }
}

/// The admitted firmware for `board` from the system directory (quirk 1).
fn bios(environment: Environment, board: PcfxBoard) -> Result<PcfxBios, Box<dyn Error>> {
    let (label, names, hashes): (_, &[&str], _) = match board {
        PcfxBoard::Console => (
            "PC-FX",
            &["pcfx.rom", "pcfxbios.bin", "pcfxv101.bin"],
            PCFX_BIOS_SHA1.join(" or "),
        ),
        PcfxBoard::Fxga => ("PC-FXGA", &["pcfxga.rom"], PCFX_FXGA_BIOS_SHA1.to_owned()),
    };
    let wanted = format!(
        "Place the 1 MiB {label} BIOS (SHA-1 {hashes}) in the libretro system directory as {}.",
        names.join(" or ")
    );
    let Some(directory) =
        frontend_directory(environment, abi::RETRO_ENVIRONMENT_GET_SYSTEM_DIRECTORY)?
    else {
        return Err(format!("No libretro system directory. {wanted}").into());
    };
    let mut refused = None;
    for name in names {
        let path = directory.join(name);
        if !path.try_exists()? {
            continue;
        }
        match firmware::load_for_board(board, Some(&path)) {
            Ok(bios) => return Ok(bios),
            Err(error) => {
                refused.get_or_insert_with(|| format!("{name}: {error}."));
            }
        }
    }
    let reason = refused.unwrap_or_else(|| format!("The {label} BIOS is missing."));
    Err(format!("{reason} {wanted}").into())
}

fn has_extension(path: &Path, extensions: &[&str]) -> bool {
    path.extension().is_some_and(|found| {
        extensions
            .iter()
            .any(|extension| found.eq_ignore_ascii_case(extension))
    })
}

/// Resolve the content and its firmware before anything is replaced.
fn resolve(environment: Environment, path: &Path) -> Result<PcfxBoot, Box<dyn Error>> {
    let fxbmp = options::variable(environment, PCFX_FXBMP_KEY).as_deref() == Some("on");
    let members = if has_extension(path, &["m3u"]) {
        read_disc_playlist(path)?
    } else {
        vec![path.to_path_buf()]
    };
    if members
        .iter()
        .all(|path| has_extension(path, content::HUEXE_EXTENSIONS))
    {
        let program = content::load_huexe(&members)?;
        let bios = bios(environment, PcfxBoard::Fxga)?;
        return Ok(PcfxBoot::huexe(bios, fxbmp, program));
    }
    if !members
        .iter()
        .all(|path| has_extension(path, &["cue", "chd"]))
    {
        return Err(
            "PC-FX content is CUE or CHD discs, or HuEXE files. A playlist cannot mix them.".into(),
        );
    }
    let discs = members
        .iter()
        .map(|path| {
            stream_disc(path, &ImportOptions::new(), &StreamOptions::default())
                .map_err(|error| format!("{}: {error}", path.display()))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let bios = bios(environment, content::disc_board(discs.first())?)?;
    let discs = discs.into_iter().map(|disc| disc.into_parts().0).collect();
    Ok(PcfxBoot::disc(bios, fxbmp, discs))
}

impl Core {
    pub(super) fn load_pcfx(&mut self, source: &ngcd::Content<'_>) -> bool {
        let loaded = source
            .path
            .as_deref()
            .ok_or_else(|| "PC-FX content needs a full file path.".into())
            .and_then(|path| resolve(self.environment, path))
            .and_then(|boot| self.install_pcfx(boot));
        match loaded {
            Ok(installed) => installed,
            Err(error) => {
                // Error text can include a frontend-provided path.
                self.diagnostic(
                    abi::LogLevel::Error,
                    &error.to_string().replace('\0', "\\0"),
                );
                false
            }
        }
    }

    fn install_pcfx(&mut self, boot: PcfxBoot) -> Result<bool, Box<dyn Error>> {
        let saves =
            frontend_directory(self.environment, abi::RETRO_ENVIRONMENT_GET_SAVE_DIRECTORY)?;
        let fitted = [true, boot.fxbmp];
        let mut images = [None, None];
        let mut unusable = Vec::new();
        if let Some(directory) = &saves {
            for ((store, fitted), image) in
                PcfxSaveStore::ALL.into_iter().zip(fitted).zip(&mut images)
            {
                if !fitted {
                    continue;
                }
                match read_backup(directory, store) {
                    Ok(found) => *image = found,
                    Err(reason) => unusable.push((store, reason)),
                }
            }
        }
        let [internal, card] = &images;
        let mut session = PcfxSession::boot_with_backups(
            boot,
            NonZeroU64::MIN,
            internal.as_deref(),
            card.as_deref(),
        )?;
        for (store, reason) in unusable {
            session.detach_backup(store);
            self.diagnostic(
                abi::LogLevel::Warn,
                &format!("{reason}. The file is left unchanged."),
            );
        }
        if saves.is_none() {
            self.diagnostic(
                abi::LogLevel::Warn,
                "No save directory. PC-FX backup memory is kept only in savestates.",
            );
        }
        let discs = session.media().is_some();
        let mut loaded = LoadedPcfx {
            session,
            saves,
            write_failed: false,
        };
        loaded.report_private_save(self.environment);
        if !self.install_session(Session::Pcfx(Box::new(loaded)), true) {
            return Ok(false);
        }
        if discs {
            self.environment
                .publish(abi::RETRO_ENVIRONMENT_SET_DISK_CONTROL_INTERFACE, &DISK);
        }
        Ok(true)
    }
}

static DISK: abi::DiskControlCallback = abi::DiskControlCallback {
    set_eject_state: Some(set_ejected),
    get_eject_state: Some(ejected),
    get_image_index: Some(image_index),
    set_image_index: Some(set_image_index),
    get_num_images: Some(image_count),
    replace_image_index: Some(refuse_replace),
    add_image_index: Some(refuse_add),
};

fn disk<R: Default>(f: impl FnOnce(&mut dyn MediaControl) -> R) -> R {
    core(|core| {
        let Some(Session::Pcfx(loaded)) = core.loaded.as_mut().map(|loaded| &mut loaded.session)
        else {
            return R::default();
        };
        loaded.session.media().map_or_else(R::default, f)
    })
}

unsafe extern "C" fn set_ejected(open: bool) -> bool {
    disk(|media| media.set_ejected(open).is_ok())
}

unsafe extern "C" fn ejected() -> bool {
    disk(|media| media.ejected())
}

unsafe extern "C" fn image_index() -> u32 {
    disk(|media| media.image_index())
}

unsafe extern "C" fn image_count() -> u32 {
    disk(|media| media.image_count())
}

unsafe extern "C" fn set_image_index(index: u32) -> bool {
    disk(|media| media.set_image_index(index).is_ok())
}

unsafe extern "C" fn refuse_replace(_: u32, _: *const abi::GameInfo) -> bool {
    false
}

unsafe extern "C" fn refuse_add() -> bool {
    false
}

#[cfg(test)]
#[path = "../../../../testroms/pcfx/v810.rs"]
mod fixture;

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        cell::RefCell,
        ffi::{CString, c_void},
    };
    use top_core::{CdMedia, CdTrack};

    thread_local! {
        static DIRECTORY: RefCell<CString> = RefCell::new(CString::default());
        static MESSAGES: RefCell<String> = const { RefCell::new(String::new()) };
        static FXBMP: RefCell<&'static CStr> = const { RefCell::new(c"off") };
    }

    /// One directory serves as both the system and the save directory.
    unsafe extern "C" fn environment(command: u32, data: *mut c_void) -> bool {
        match command {
            abi::RETRO_ENVIRONMENT_GET_SYSTEM_DIRECTORY
            | abi::RETRO_ENVIRONMENT_GET_SAVE_DIRECTORY => {
                DIRECTORY.with(|directory| {
                    // SAFETY: the query lends a writable string pointer, and the
                    // string lives until the test replaces it.
                    unsafe {
                        data.cast::<*const std::ffi::c_char>()
                            .write(directory.borrow().as_ptr());
                    }
                });
                true
            }
            abi::RETRO_ENVIRONMENT_GET_VARIABLE => {
                // SAFETY: GET_VARIABLE lends a writable Variable.
                let variable = unsafe { &mut *data.cast::<abi::Variable>() };
                variable.value = FXBMP.with(|value| value.borrow().as_ptr());
                true
            }
            abi::RETRO_ENVIRONMENT_GET_MESSAGE_INTERFACE_VERSION => {
                // SAFETY: a writable u32 for this query.
                unsafe { data.cast::<u32>().write(1) };
                true
            }
            abi::RETRO_ENVIRONMENT_SET_MESSAGE_EXT => {
                // SAFETY: the core lends the payload and its text for this call.
                let text = unsafe { CStr::from_ptr((*data.cast::<abi::MessageExt>()).msg) };
                MESSAGES.with(|messages| messages.borrow_mut().push_str(&text.to_string_lossy()));
                true
            }
            _ => false,
        }
    }

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("top-pcfx-{}-{name}", std::process::id()));
            fs::create_dir_all(&path).unwrap();
            DIRECTORY.with(|directory| {
                *directory.borrow_mut() = CString::new(path.to_str().unwrap()).unwrap();
            });
            MESSAGES.with(|messages| messages.borrow_mut().clear());
            FXBMP.with(|value| *value.borrow_mut() = c"off");
            Self(path)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn new_core() -> Core {
        Core {
            initialized: true,
            environment: Environment(Some(environment)),
            ..Core::new()
        }
    }

    fn said(phrase: &str) -> bool {
        MESSAGES.with(|messages| messages.borrow().contains(phrase))
    }

    fn synthetic(fxbmp: bool, discs: Vec<CdMedia>) -> PcfxBoot {
        let image = fixture::mailbox_image().into_boxed_slice();
        PcfxBoot::disc(PcfxBios::synthetic(image).unwrap(), fxbmp, discs)
    }

    /// Two discs that differ only in length.
    fn discs() -> Vec<CdMedia> {
        [152, 153]
            .into_iter()
            .map(|lead_out| {
                let track = CdTrack {
                    start: 0,
                    index_one: 150,
                    data: false,
                };
                CdMedia::try_new(vec![track].into_boxed_slice(), lead_out).unwrap()
            })
            .collect()
    }

    fn session(core: &mut Core) -> &mut PcfxSession {
        match &mut core.loaded.as_mut().unwrap().session {
            Session::Pcfx(loaded) => &mut loaded.session,
            _ => panic!("expected a PC-FX session"),
        }
    }

    fn refusal(env: Environment, board: PcfxBoard) -> String {
        // `PcfxBios` has no `Debug`, so `unwrap_err` cannot be used.
        bios(env, board).err().expect("a refusal").to_string()
    }

    #[test]
    fn firmware_refusals_name_the_file_to_supply() {
        let scratch = Scratch::new("firmware");
        let env = Environment(Some(environment));
        let missing = refusal(env, PcfxBoard::Console);
        assert!(missing.contains("is missing") && missing.contains("pcfx.rom"));
        fs::write(scratch.0.join("pcfxga.rom"), vec![0; 0x10_0000]).unwrap();
        let unknown = refusal(env, PcfxBoard::Fxga);
        assert!(unknown.contains("pcfxga.rom: unrecognized PC-FX BIOS SHA-1"));
        assert!(unknown.contains(PCFX_FXGA_BIOS_SHA1));
    }

    #[test]
    fn unusable_content_is_refused_without_a_session() {
        let scratch = Scratch::new("content");
        let mut core = new_core();
        assert!(!core.load_pcfx(&ngcd::Content::default()));
        assert!(said("needs a full file path"));
        let playlist = scratch.0.join("mixed.m3u");
        fs::write(&playlist, "a.cue\nb.huexe\n").unwrap();
        assert!(!core.load_pcfx(&ngcd::Content {
            path: Some(playlist),
            ..ngcd::Content::default()
        }));
        assert!(said("cannot mix them"));
        assert!(core.loaded.is_none());
    }

    #[test]
    fn states_have_a_constant_size_in_both_forms() {
        let _scratch = Scratch::new("states");
        let mut core = new_core();
        assert!(core.install_pcfx(synthetic(false, Vec::new())).unwrap());
        let av = core.loaded.as_ref().unwrap().av;
        assert_eq!(
            (av.geometry.base_width, av.geometry.base_height),
            (1024, 240)
        );
        assert_eq!((av.geometry.max_width, av.geometry.max_height), (1024, 480));
        assert!((av.timing.sample_rate - 48_000.0).abs() < f64::EPSILON);
        core.run();
        let size = core.loaded.as_ref().unwrap().state_size;
        for context in [
            top_host_api::StateContext::File,
            top_host_api::StateContext::SameBinary,
            top_host_api::StateContext::Netplay,
        ] {
            let mut bytes = vec![0xaa; size];
            let loaded = core.loaded.as_mut().unwrap();
            // SAFETY: the buffer is writable for its whole length.
            assert!(unsafe {
                super::super::state::serialize(
                    &mut loaded.session,
                    context,
                    bytes.as_mut_ptr().cast(),
                    bytes.len(),
                )
            });
            let before = session(&mut core).state_hash().unwrap();
            core.run();
            assert!(core.unserialize(&bytes));
            assert_eq!(session(&mut core).state_hash().unwrap(), before);
            assert_eq!(session(&mut core).host_state_size().unwrap(), size);
        }
        assert!(!core.unserialize(&vec![0; size]));
        core.unload();
    }

    #[test]
    fn disk_control_and_ports_reach_the_board() {
        let _scratch = Scratch::new("discs");
        let mut core = new_core();
        assert!(core.install_pcfx(synthetic(false, discs())).unwrap());
        let media = session(&mut core).media().unwrap();
        assert_eq!((media.image_count(), media.image_index()), (2, 0));
        media.set_ejected(true).unwrap();
        media.set_image_index(1).unwrap();
        media.set_ejected(false).unwrap();
        core.run();
        assert_eq!(session(&mut core).media().unwrap().image_index(), 1);
        core.devices[1] = abi::RETRO_DEVICE_MOUSE;
        core.run();
        assert_eq!(
            session(&mut core).ports().device(1),
            Some(abi::RETRO_DEVICE_MOUSE)
        );
        core.unload();
    }

    #[test]
    fn backup_files_load_and_a_bad_one_is_left_alone() {
        let scratch = Scratch::new("backups");
        FXBMP.with(|value| *value.borrow_mut() = c"on");
        let internal = scratch
            .0
            .join(pcfx_backup_filename(PcfxSaveStore::Internal));
        let card = scratch.0.join(pcfx_backup_filename(PcfxSaveStore::FxBmp));
        fs::write(&internal, vec![0x5a; PCFX_BACKUP_SIZE]).unwrap();
        fs::write(&card, [1, 2, 3]).unwrap();
        let mut core = new_core();
        assert!(core.install_pcfx(synthetic(true, Vec::new())).unwrap());
        let (cells, _) = session(&mut core).backup(PcfxSaveStore::Internal).unwrap();
        assert_eq!(cells, vec![0x5a; PCFX_BACKUP_SIZE]);
        assert!(said("pcfx-fxbmp.bkp: expected 131072 bytes"));
        core.run();
        core.unload();
        assert_eq!(fs::read(card).unwrap(), [1, 2, 3]);
    }

    #[test]
    fn interlaced_frames_keep_the_reported_rate() {
        assert!((steady_fps(240, 59.9, 60.0) - 59.9).abs() < f64::EPSILON);
        assert!((steady_fps(480, 59.9, 60.0) - 60.0).abs() < f64::EPSILON);
    }
}
