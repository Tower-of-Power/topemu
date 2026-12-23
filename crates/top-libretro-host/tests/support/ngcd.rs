// SPDX-License-Identifier: MPL-2.0
use std::{
    cell::RefCell,
    ffi::{CStr, CString, c_char, c_void},
    fs,
    num::NonZeroU64,
    path::Path,
    ptr, slice,
    time::Instant,
};

use top_content::{ImportOptions, StreamOptions, stream_disc};
use top_core::ngcd::Profile;
use top_core::ngcd::prelude::*;
use top_host_api::{
    AudioSink, CoreSession, FrameOutputs, HostEvent, HostEventKind, PcmBatch, RunOutcome, VideoOut,
};
use top_libretro_abi as abi;
use top_libretro_host::{Content, HostConfig, LibretroSession};
use top_session::NgcdSession;

#[path = "../../../top-libretro/tests/support/ngcd.rs"]
mod synthetic;
#[path = "../../../../testroms/ngcd/boot_volume.rs"]
mod volume;

#[derive(Default)]
struct Frontend {
    firmware_dir: CString,
    override_accepted: bool,
    override_seen: bool,
    explicit: bool,
    speed: Option<&'static CStr>,
    protection: Option<&'static CStr>,
    map_len: u32,
    disk: Option<abi::DiskControlCallback>,
    message: String,
    context: i32,
    extended: Option<abi::GameInfoExt>,
    pixels: Vec<u8>,
    pcm: Vec<[i16; 2]>,
    pads: [u16; 2],
}

thread_local! {
    static FRONTEND: RefCell<Frontend> = RefCell::new(Frontend::default());
}
fn frontend<R>(action: impl FnOnce(&mut Frontend) -> R) -> R {
    FRONTEND.with(|state| action(&mut state.borrow_mut()))
}

unsafe extern "C" fn environment(command: u32, data: *mut c_void) -> bool {
    frontend(|host| {
        // SAFETY: this test trusts the core and uses each command's payload type.
        unsafe {
            match command {
                abi::RETRO_ENVIRONMENT_SET_CONTENT_INFO_OVERRIDE => {
                    let table = &*data.cast::<[abi::ContentInfoOverride; 2]>();
                    assert_eq!(CStr::from_ptr(table[0].extensions), c"cue|chd|iso");
                    assert!(table[0].need_fullpath && !table[0].persistent_data);
                    assert!(table[1].extensions.is_null());
                    host.override_seen = true;
                    return host.override_accepted;
                }
                abi::RETRO_ENVIRONMENT_GET_GAME_INFO_EXT => {
                    assert!(host.override_accepted);
                    data.cast::<*const abi::GameInfoExt>()
                        .write(host.extended.as_ref().map_or(ptr::null(), ptr::from_ref));
                }
                abi::RETRO_ENVIRONMENT_GET_SYSTEM_DIRECTORY => data
                    .cast::<*const c_char>()
                    .write(host.firmware_dir.as_ptr()),
                abi::RETRO_ENVIRONMENT_GET_VARIABLE => {
                    let var = &mut *data.cast::<abi::Variable>();
                    if let Some(value) = match CStr::from_ptr(var.key) {
                        key if key == c"top_ngcd_system" && host.explicit => Some(c"ngcd"),
                        key if key.to_bytes() == top_session::NGCD_SPEED_OPTION_KEY.as_bytes() => {
                            host.speed
                        }
                        key if key.to_bytes()
                            == top_session::NGCD_PROTECTION_OPTION_KEY.as_bytes() =>
                        {
                            host.protection
                        }
                        _ => None,
                    } {
                        var.value = value.as_ptr();
                    }
                }
                abi::RETRO_ENVIRONMENT_GET_MESSAGE_INTERFACE_VERSION => data.cast::<u32>().write(1),
                abi::RETRO_ENVIRONMENT_SET_MESSAGE_EXT => {
                    host.message = CStr::from_ptr((*data.cast::<abi::MessageExt>()).msg)
                        .to_string_lossy()
                        .into_owned();
                }
                abi::RETRO_ENVIRONMENT_SET_MEMORY_MAPS => {
                    host.map_len = (*data.cast::<abi::MemoryMap>()).num_descriptors
                }
                abi::RETRO_ENVIRONMENT_SET_DISK_CONTROL_INTERFACE => {
                    host.disk = Some(data.cast::<abi::DiskControlCallback>().read())
                }
                abi::RETRO_ENVIRONMENT_GET_SAVESTATE_CONTEXT => {
                    data.cast::<i32>().write(host.context)
                }
                abi::RETRO_ENVIRONMENT_SET_PIXEL_FORMAT
                | abi::RETRO_ENVIRONMENT_SET_SUPPORT_NO_GAME
                | abi::RETRO_ENVIRONMENT_GET_INPUT_BITMASKS => {}
                _ => return false,
            }
        }
        true
    })
}

unsafe extern "C" fn video(data: *const c_void, _: u32, height: u32, pitch: usize) {
    // SAFETY: the core lends the complete XRGB8888 frame during this callback.
    let pixels = unsafe { slice::from_raw_parts(data.cast::<u8>(), height as usize * pitch) };
    frontend(|host| host.pixels = pixels.to_vec());
}

unsafe extern "C" fn audio(data: *const i16, frames: usize) -> usize {
    // SAFETY: libretro lends frames interleaved stereo pairs.
    let pcm = unsafe { slice::from_raw_parts(data.cast::<[i16; 2]>(), frames) };
    frontend(|host| host.pcm.extend_from_slice(pcm));
    frames
}

unsafe extern "C" fn input(port: u32, _: u32, _: u32, id: u32) -> i16 {
    assert_eq!(id, abi::RETRO_DEVICE_ID_JOYPAD_MASK);
    frontend(|host| i16::from_ne_bytes(host.pads[port as usize].to_ne_bytes()))
}

#[derive(Default)]
struct Pcm(Vec<[i16; 2]>);
impl AudioSink for Pcm {
    fn push(&mut self, batch: PcmBatch<'_>) {
        self.0.extend_from_slice(batch.frames);
    }
}

fn c_path(path: &Path) -> CString {
    CString::new(path.as_os_str().as_encoded_bytes()).unwrap()
}

fn info(path: Option<&CStr>, bytes: &[u8]) -> abi::GameInfo {
    abi::GameInfo {
        path: path.map_or(ptr::null(), CStr::as_ptr),
        data: if bytes.is_empty() {
            ptr::null()
        } else {
            bytes.as_ptr().cast()
        },
        size: bytes.len(),
        meta: ptr::null(),
    }
}

fn cue(dir: &Path, stem: &str, marker: u8) -> CString {
    let mut sectors = volume::boot_volume();
    sectors[0][31] = marker;
    fs::write(dir.join(format!("{stem}.iso")), sectors.as_flattened()).unwrap();
    let path = dir.join(format!("{stem}.cue"));
    fs::write(&path, format!(
        "FILE \"{stem}.iso\" BINARY\n TRACK 01 MODE1/2048\n INDEX 01 00:00:00\nFILE \"audio.bin\" BINARY\n TRACK 02 AUDIO\n INDEX 01 00:00:00\n"
    )).unwrap();
    c_path(&path)
}

macro_rules! exports {
    ($lib:ident, $($name:ident: $ty:ident),+ $(,)?) => {
        $(let $name = *$lib.get::<abi::$ty>(stringify!($name).as_bytes()).unwrap();)+
    };
}

#[test]
#[allow(clippy::too_many_lines)] // Follow the same core through every load and unload.
fn ngcd_lifecycle() {
    let _guard = super::lock();
    let dir = tempfile::tempdir().unwrap();
    let disk_a = cue(dir.path(), "first", 1);
    let disk_b = cue(dir.path(), "second", 2);
    let audio_path = dir.path().join("audio.bin");
    let sega_path = dir.path().join("sega.iso");
    let mut sega = [0; 2048];
    sega[..14].copy_from_slice(b"SEGADISCSYSTEM");
    fs::write(&sega_path, sega).unwrap();
    let sega_path = c_path(&sega_path);
    let cart = super::program(0x81);
    let cart = info(None, &cart);
    let disc = stream_disc(
        Path::new(disk_a.to_str().unwrap()),
        &ImportOptions::new(),
        &StreamOptions::default(),
    );
    assert!(disc.is_err(), "the companion is deliberately absent");
    frontend(|host| {
        *host = Frontend {
            firmware_dir: c_path(dir.path()),
            override_accepted: true,
            ..Frontend::default()
        }
    });

    // SAFETY: all symbols come from this repository's loopback core. ABI
    // pointers borrow test data through the call and callbacks run inline.
    unsafe {
        let lib = libloading::Library::new(super::library_path("TOP_F6A_CORE")).unwrap();
        exports!(lib,
            retro_set_environment: SetEnvironment, retro_set_video_refresh: SetVideoRefresh,
            retro_set_audio_sample_batch: SetAudioSampleBatch, retro_set_input_state: SetInputState,
            retro_init: Init, retro_deinit: Deinit, retro_get_system_av_info: GetSystemAvInfo,
            retro_load_game: LoadGame, retro_load_game_special: LoadGameSpecial, retro_unload_game: UnloadGame,
            retro_run: Run, retro_serialize_size: SerializeSize, retro_serialize: Serialize,
            retro_unserialize: Unserialize, retro_get_memory_data: GetMemoryData, retro_get_memory_size: GetMemorySize,
        );
        retro_set_environment(Some(environment));
        retro_set_video_refresh(Some(video));
        retro_set_audio_sample_batch(Some(audio));
        retro_set_input_state(Some(input));
        retro_init();
        assert!(frontend(|host| host.override_seen));
        assert!(!retro_load_game(ptr::null()));
        assert!(frontend(|host| host
            .message
            .contains("Set Disc system to Neo Geo CD")));
        frontend(|host| host.explicit = true);
        assert!(!retro_load_game(&raw const cart));
        assert!(frontend(|host| host
            .message
            .contains("back to Auto to load cartridges")));
        frontend(|host| host.explicit = false);
        assert!(retro_load_game(&raw const cart));
        let cart_bound = retro_serialize_size();
        let cart_av = {
            let mut av = abi::SystemAvInfo::default();
            retro_get_system_av_info(&raw mut av);
            av
        };
        let mut cart_state = vec![0; cart_bound];
        retro_run();
        assert!(retro_serialize(cart_state.as_mut_ptr().cast(), cart_bound));
        retro_unload_game();

        let sega = info(Some(&sega_path), &[]);
        assert!(!retro_load_game(&raw const sega));
        assert!(frontend(|host| host
            .message
            .contains("Mega CD discs are not supported by this core yet")));
        assert_eq!(retro_serialize_size(), 0);
        assert!(retro_get_memory_data(abi::RETRO_MEMORY_SAVE_RAM).is_null());
        let mut av = abi::SystemAvInfo::default();
        retro_get_system_av_info(&raw mut av);
        assert_eq!(av.geometry.base_width, 0);
        assert!(frontend(|host| host.map_len == 0 && host.disk.is_none()));

        let mut raw = [0xff; 2352];
        raw[0] = 0;
        raw[11] = 0;
        raw[15] = 1;
        let raw_info = info(None, &raw);
        assert!(!retro_load_game(&raw const raw_info));
        assert!(frontend(|host| host.message.contains("Open the CUE sheet")));

        let pathless_cue = info(None, b"FILE \"track.bin\" BINARY\n");
        assert!(!retro_load_game(&raw const pathless_cue));
        assert!(frontend(|host| host.message.contains("readable disc path")));
        let missing_companion = info(Some(&disk_a), &[]);
        assert!(!retro_load_game(&raw const missing_companion));
        assert!(frontend(|host| host.message.contains("audio.bin")));
        fs::write(&audio_path, [0; 2352]).unwrap();
        assert!(!retro_load_game(&raw const missing_companion));
        assert!(frontend(|host| host.message.contains("system BIOS")
            && host.message.contains("system directory")));
        fs::write(dir.path().join("top-ngcd-loopback.fixture"), []).unwrap();

        // A synthetic BIOS has no qualified faster rates. Changing the
        // protection mode at next load changes the machine identity.
        frontend(|host| {
            host.explicit = true;
            host.speed = Some(c"1.5x");
        });
        assert!(retro_load_game(ptr::null()));
        assert!(frontend(|host| host.message.contains("Using Native")));
        let mut off_state = vec![0; retro_serialize_size()];
        retro_run();
        assert!(retro_serialize(
            off_state.as_mut_ptr().cast(),
            off_state.len()
        ));
        retro_unload_game();
        for speed in [c"2x", c"4x", c"8x", c"max"] {
            frontend(|host| host.speed = Some(speed));
            assert!(retro_load_game(ptr::null()));
            assert!(!retro_unserialize(
                off_state.as_ptr().cast(),
                off_state.len()
            ));
            retro_unload_game();
        }
        frontend(|host| {
            host.speed = None;
            host.protection = Some(c"on");
        });
        assert!(retro_load_game(ptr::null()));
        assert!(!retro_unserialize(
            off_state.as_ptr().cast(),
            off_state.len()
        ));
        retro_unload_game();
        frontend(|host| {
            host.explicit = false;
            host.protection = None;
        });

        // Supply the path through command 66 while ordinary game info is empty.
        frontend(|host| {
            host.extended = Some(abi::GameInfoExt {
                full_path: disk_a.as_ptr(),
                ext: c"cue".as_ptr(),
                ..abi::GameInfoExt::default()
            })
        });
        let empty_info = info(None, &[]);
        assert!(retro_load_game(&raw const empty_info));
        frontend(|host| host.extended = None);
        retro_get_system_av_info(&raw mut av);
        assert_eq!(av.timing.fps.to_bits(), (125_875.0_f64 / 2112.0).to_bits());
        assert_eq!(av.timing.sample_rate.to_bits(), 48_000.0_f64.to_bits());
        assert_eq!(
            (av.geometry.base_width, av.geometry.base_height),
            (320, 224)
        );
        let disk = frontend(|host| host.disk.unwrap());
        assert_eq!((disk.get_num_images.unwrap())(), 1);
        assert!(!(disk.add_image_index.unwrap())());
        assert!(!(disk.replace_image_index.unwrap())(0, ptr::null()));
        assert!(!(disk.set_image_index.unwrap())(0));
        assert_eq!(retro_get_memory_size(abi::RETRO_MEMORY_SAVE_RAM), 8192);
        let card = retro_get_memory_data(abi::RETRO_MEMORY_SAVE_RAM).cast::<u8>();
        let bound = retro_serialize_size();
        assert!(bound > cart_bound);
        let mut file = vec![0; bound];
        let mut prediction = vec![0; bound];
        let mut replayed = vec![0; bound];
        frontend(|host| {
            host.pads = [(1 << 8) | (1 << 3), (1 << 9) | (1 << 2)];
            host.pcm.clear();
        });

        let imported = stream_disc(
            Path::new(disk_a.to_str().unwrap()),
            &ImportOptions::new(),
            &StreamOptions::default(),
        )
        .unwrap();
        let native_system = top_core::System::ngcd_boot_with_options(
            Profile {
                board: top_core::ngcd::Board::EarlyTop,
                region: top_core::ngcd::Region::Japan,
            },
            synthetic::firmware(),
            None,
            NonZeroU64::MIN,
            Box::new([imported.ngcd_media().unwrap()]),
            Some(0),
            top_core::ngcd::NgcdOptions::default(),
        )
        .unwrap();
        let mut native = NgcdSession::from_ngcd_system(native_system);
        for (port, buttons) in [(0, (1 << 8) | (1 << 3)), (1, (1 << 9) | (1 << 2))] {
            native
                .push_event(HostEvent {
                    at: None,
                    kind: HostEventKind::Pad { port, buttons },
                })
                .unwrap();
        }
        let mut pcm = Pcm::default();
        let mut output = FrameOutputs {
            video: VideoOut::None,
            audio: &mut pcm,
            effects: &mut super::NoEffects,
        };
        assert_eq!(
            native.run_frame(super::PLAY, &mut output),
            RunOutcome::FrameDone
        );
        let native_pixels = super::picture(&output.video).pixels;
        retro_run();
        frontend(|host| assert_eq!(host.pixels, native_pixels));
        frontend(|host| assert_eq!(host.pcm, pcm.0));
        assert_eq!(slice::from_raw_parts(card, 3), &native.card()[..3]);
        assert_eq!(slice::from_raw_parts(card, 3), &[0xef, 0x7f, 0xf6]);
        assert!(retro_serialize(file.as_mut_ptr().cast(), bound));

        frontend(|host| host.context = abi::RETRO_SAVESTATE_CONTEXT_RUNAHEAD_SAME_INSTANCE);
        let start = Instant::now();
        assert!(retro_serialize(prediction.as_mut_ptr().cast(), bound));
        let save = start.elapsed();
        frontend(|host| {
            host.pads = [0, 0];
            host.pcm.clear();
        });
        retro_run();
        let expected = frontend(|host| (host.pixels.clone(), std::mem::take(&mut host.pcm)));
        let start = Instant::now();
        assert!(retro_unserialize(prediction.as_ptr().cast(), bound));
        let load = start.elapsed();
        retro_run();
        assert_eq!(
            frontend(|host| (host.pixels.clone(), std::mem::take(&mut host.pcm))),
            expected
        );
        assert!(retro_serialize(replayed.as_mut_ptr().cast(), bound));
        assert_ne!(prediction, replayed);
        let mut frame_times = Vec::new();
        for _ in 0..3 {
            let start = Instant::now();
            assert!(retro_serialize(prediction.as_mut_ptr().cast(), bound));
            retro_run();
            assert!(retro_unserialize(prediction.as_ptr().cast(), bound));
            retro_run();
            frame_times.push(start.elapsed());
            frontend(|host| host.pcm.clear());
        }
        frame_times.sort_unstable();
        assert_eq!(retro_serialize_size(), bound);
        assert_eq!(
            retro_get_memory_data(abi::RETRO_MEMORY_SAVE_RAM),
            card.cast()
        );
        eprintln!(
            "NGCD libretro synthetic: {bound} bytes reserved, save+load {:?}, run-ahead p95/p99 {:?} ({} samples)",
            save + load,
            frame_times.last().unwrap(),
            frame_times.len()
        );

        frontend(|host| host.context = abi::RETRO_SAVESTATE_CONTEXT_NORMAL);
        card.add(100).write(0x42);
        assert!(retro_unserialize(file.as_ptr().cast(), bound));
        assert_eq!(card.add(100).read(), 0x42);
        assert!(frontend(|host| host
            .message
            .contains("private to this session")));
        retro_run();
        assert_eq!(card.add(100).read(), 0x42);
        let shared_card = slice::from_raw_parts(card, 8192).to_vec();
        retro_unload_game();
        assert_eq!((disk.get_num_images.unwrap())(), 0);
        assert!(!(disk.set_eject_state.unwrap())(true));

        assert!(retro_load_game(&raw const cart));
        assert_eq!(retro_serialize_size(), cart_bound);
        assert!(retro_unserialize(cart_state.as_ptr().cast(), cart_bound));
        retro_get_system_av_info(&raw mut av);
        assert_eq!(av.timing.fps.to_bits(), cart_av.timing.fps.to_bits());
        assert_eq!(av.geometry.base_width, cart_av.geometry.base_width);
        assert_eq!((disk.get_num_images.unwrap())(), 0);
        retro_unload_game();

        // One descriptor names the card for either disc.
        let descriptor_path = c"ngcd-early-top-jp.toml";
        let descriptor = include_bytes!("../../../top-libretro/profiles/ngcd-early-top-jp.toml");
        for disk_path in [&disk_b, &disk_a] {
            let entries = [
                info(Some(descriptor_path), descriptor),
                info(Some(disk_path), &[]),
            ];
            assert!(retro_load_game_special(
                u32::from_be_bytes(*b"NGCD"),
                entries.as_ptr(),
                2
            ));
            let card = retro_get_memory_data(abi::RETRO_MEMORY_SAVE_RAM).cast::<u8>();
            ptr::copy_nonoverlapping(shared_card.as_ptr(), card, shared_card.len());
            retro_run();
            assert_eq!(card.add(100).read(), 0x42);
            retro_unload_game();
        }

        // Legacy host declines command 65 and can still supply an ordinary path.
        frontend(|host| host.override_accepted = false);
        retro_set_environment(Some(environment));
        assert!(retro_load_game(&raw const missing_companion));
        retro_unload_game();
        let cooked = volume::boot_volume();
        let cooked = info(None, cooked.as_flattened());
        assert!(retro_load_game(&raw const cooked));
        retro_unload_game();
        frontend(|host| host.explicit = true);
        let audio_only = dir.path().join("audio.cue");
        fs::write(
            &audio_only,
            "FILE \"audio.bin\" BINARY\n TRACK 01 AUDIO\n INDEX 01 00:00:00\n",
        )
        .unwrap();
        let audio_only_path = c_path(&audio_only);
        let audio_only = info(Some(&audio_only_path), &[]);
        assert!(retro_load_game(&raw const audio_only));
        retro_unload_game();
        assert!(retro_load_game(ptr::null()));
        retro_unload_game();
        frontend(|host| host.explicit = false);

        retro_deinit();
    }
    frontend(|host| *host = Frontend::default());

    // Exercise the real host's command 65/66 dispatcher and profile key.
    for path in [disk_a, disk_b] {
        let mut host = unsafe {
            LibretroSession::load(
                &super::library_path("TOP_F6A_CORE"),
                Content::Path(path),
                HostConfig {
                    system_directory: Some(c_path(dir.path())),
                    ..HostConfig::default()
                },
            )
        }
        .unwrap();
        assert_eq!(
            host.save_profile_filename().as_deref(),
            Some("ngcd-early-top-jp.srm")
        );
        assert_eq!(
            host.memory_data(abi::RETRO_MEMORY_SAVE_RAM).unwrap().len(),
            8192
        );
        assert_eq!(host.input_descriptions().len(), 20);
        let media = host.media().unwrap();
        media.set_ejected(true).unwrap();
        assert!(media.ejected());
        media.set_image_index(1).unwrap();
        assert_eq!(media.image_index(), 1);
        media.set_image_index(0).unwrap();
        media.set_ejected(false).unwrap();
        assert_eq!(media.image_index(), 0);
    }
}
