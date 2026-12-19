// SPDX-License-Identifier: MPL-2.0
//! ADR-0015 cut 8 through the actual dynamic core's libretro entry points.
//! The raw frontend keeps one initialized library across retries and unloads.

use std::{
    cell::RefCell,
    ffi::{CStr, CString, c_int, c_void},
    ptr, slice,
};

use top_libretro_abi as abi;

const WORK: u32 = abi::RETRO_MEMORY_SYSTEM_RAM;
const SAVE: u32 = abi::RETRO_MEMORY_SAVE_RAM;
const LEGACY_FAMILY_OPTIONS: &CStr =
    c"Cartridge system (applies at next load); auto|32x|md|pbc|sms|gg|sms1-export-ntsc|sms2-export-ntsc|sms-japan-ntsc|mark-iii-ntsc|sms1-export-pal|sms2-export-pal|sg-1000-ntsc|sg-1000-ii-171-5141-ntsc|sc-3000-ntsc|sc-3000-pal";
const START: u16 = 1 << abi::RETRO_DEVICE_ID_JOYPAD_START;
const UP: u16 = 1 << abi::RETRO_DEVICE_ID_JOYPAD_UP;
const B: u16 = 1 << abi::RETRO_DEVICE_ID_JOYPAD_B;
const A: u16 = 1 << abi::RETRO_DEVICE_ID_JOYPAD_A;

#[derive(Default)]
#[allow(clippy::struct_excessive_bools)] // Separate libretro capability and input flags.
struct Frontend {
    legacy: bool,
    family: Option<&'static CStr>,
    family_registrations: usize,
    tv_registered: bool,
    tv: Option<&'static CStr>,
    board: Option<&'static CStr>,
    board_registrations: usize,
    messages: Vec<String>,
    descriptors: Vec<(u32, u32, String)>,
    controller_ports: usize,
    controller_ids: Vec<Vec<u32>>,
    paddle_x: i16,
    mouse: [i16; 4],
    bios: Option<&'static CStr>,
    system_directory: Option<CString>,
    save_directory: Option<CString>,
    enhanced_psg: Option<&'static CStr>,
    enhanced_psg_game: Option<&'static CStr>,
    analog_buttons: u16,
    gun_start: bool,
    glasses: Option<&'static CStr>,
    eye: Option<&'static CStr>,
    anaglyph_colour: Option<&'static CStr>,
    first_pixel: Option<u32>,
    eye_changed: bool,
    duplicated: bool,
    memory_map: Vec<abi::MemoryDescriptor>,
    geometry: Option<abi::GameGeometry>,
    mask_input: bool,
    pads: [u16; 2],
    polls: [usize; 2],
    frame: (u32, u32),
    pcm: Vec<i16>,
    state_context: c_int,
    av_enable: Option<c_int>,
    rewind: bool,
}

thread_local! {
    static FRONTEND: RefCell<Frontend> = RefCell::new(Frontend::default());
}

fn frontend<T>(f: impl FnOnce(&mut Frontend) -> T) -> T {
    FRONTEND.with_borrow_mut(f)
}

#[allow(clippy::too_many_lines)] // Keep the fixture’s ABI command handling in one place.
unsafe extern "C" fn environment(command: u32, data: *mut c_void) -> bool {
    frontend(|host| {
        // SAFETY: the loopback core calls synchronously with the command's
        // ABI payload and keeps it live for the callback.
        unsafe {
            match command {
                abi::RETRO_ENVIRONMENT_GET_CORE_OPTIONS_VERSION if !host.legacy => {
                    data.cast::<u32>().write(2);
                }
                abi::RETRO_ENVIRONMENT_SET_CORE_OPTIONS_V2 => {
                    let mut def = (*data.cast::<abi::CoreOptionsV2>()).definitions;
                    while !(*def).key.is_null() {
                        if CStr::from_ptr((*def).key) == c"top_system" {
                            host.family_registrations += 1;
                        }
                        if CStr::from_ptr((*def).key) == c"md_region" {
                            host.tv_registered = true;
                        }
                        if CStr::from_ptr((*def).key) == c"top_sms_board" {
                            host.board_registrations += 1;
                        }
                        def = def.add(1);
                    }
                }
                abi::RETRO_ENVIRONMENT_SET_VARIABLES => {
                    let mut var = data.cast::<abi::Variable>();
                    while !(*var).key.is_null() {
                        if CStr::from_ptr((*var).key) == c"top_system"
                            && CStr::from_ptr((*var).value) == LEGACY_FAMILY_OPTIONS
                        {
                            host.family_registrations += 1;
                        }
                        if CStr::from_ptr((*var).key) == c"md_region" {
                            host.tv_registered = true;
                        }
                        if CStr::from_ptr((*var).key) == c"top_sms_board" {
                            host.board_registrations += 1;
                        }
                        var = var.add(1);
                    }
                }
                abi::RETRO_ENVIRONMENT_GET_VARIABLE => {
                    let variable = &mut *data.cast::<abi::Variable>();
                    variable.value = if host.family_registrations != 0
                        && CStr::from_ptr(variable.key) == c"top_system"
                    {
                        host.family.map_or(ptr::null(), CStr::as_ptr)
                    } else if host.board_registrations != 0
                        && CStr::from_ptr(variable.key) == c"top_sms_board"
                    {
                        host.board.map_or(ptr::null(), CStr::as_ptr)
                    } else if host.tv_registered && CStr::from_ptr(variable.key) == c"md_region" {
                        host.tv.map_or(ptr::null(), CStr::as_ptr)
                    } else if CStr::from_ptr(variable.key) == c"top_sms_bios" {
                        host.bios.map_or(ptr::null(), CStr::as_ptr)
                    } else if CStr::from_ptr(variable.key) == c"top_sms_3d" {
                        host.eye.map_or(ptr::null(), CStr::as_ptr)
                    } else if CStr::from_ptr(variable.key) == c"top_sms_anaglyph_colour" {
                        host.anaglyph_colour.map_or(ptr::null(), CStr::as_ptr)
                    } else if CStr::from_ptr(variable.key) == c"sms_enhanced_psg" {
                        host.enhanced_psg.map_or(ptr::null(), CStr::as_ptr)
                    } else if CStr::from_ptr(variable.key) == c"sms_enhanced_psg_game" {
                        host.enhanced_psg_game.map_or(ptr::null(), CStr::as_ptr)
                    } else if CStr::from_ptr(variable.key) == c"top_sms_glasses" {
                        host.glasses.map_or(ptr::null(), CStr::as_ptr)
                    } else {
                        ptr::null()
                    };
                }
                abi::RETRO_ENVIRONMENT_GET_SYSTEM_DIRECTORY
                | abi::RETRO_ENVIRONMENT_GET_SAVE_DIRECTORY => {
                    let preference = if command == abi::RETRO_ENVIRONMENT_GET_SYSTEM_DIRECTORY {
                        &host.system_directory
                    } else {
                        &host.save_directory
                    };
                    let Some(directory) = preference else {
                        return false;
                    };
                    data.cast::<*const std::ffi::c_char>()
                        .write(directory.as_ptr());
                }
                abi::RETRO_ENVIRONMENT_GET_CAN_DUPE => data.cast::<bool>().write(true),
                abi::RETRO_ENVIRONMENT_GET_VARIABLE_UPDATE => {
                    data.cast::<bool>()
                        .write(core::mem::take(&mut host.eye_changed));
                }
                abi::RETRO_ENVIRONMENT_GET_MESSAGE_INTERFACE_VERSION if !host.legacy => {
                    data.cast::<u32>().write(1);
                }
                abi::RETRO_ENVIRONMENT_SET_MESSAGE_EXT => {
                    let msg = CStr::from_ptr((*data.cast::<abi::MessageExt>()).msg);
                    host.messages.push(msg.to_string_lossy().into_owned());
                }
                abi::RETRO_ENVIRONMENT_SET_MESSAGE => {
                    let msg = CStr::from_ptr((*data.cast::<abi::LegacyMessage>()).msg);
                    host.messages.push(msg.to_string_lossy().into_owned());
                }
                abi::RETRO_ENVIRONMENT_SET_INPUT_DESCRIPTORS => {
                    let mut row = data.cast::<abi::InputDescriptor>();
                    host.descriptors.clear();
                    while !(*row).description.is_null() {
                        let description = CStr::from_ptr((*row).description);
                        host.descriptors.push((
                            (*row).port,
                            (*row).id,
                            description.to_string_lossy().into_owned(),
                        ));
                        row = row.add(1);
                    }
                }
                abi::RETRO_ENVIRONMENT_SET_CONTROLLER_INFO => {
                    let mut row = data.cast::<abi::ControllerInfo>();
                    host.controller_ports = 0;
                    host.controller_ids.clear();
                    while !(*row).types.is_null() {
                        host.controller_ports += 1;
                        let devices =
                            slice::from_raw_parts((*row).types, (*row).num_types as usize);
                        host.controller_ids
                            .push(devices.iter().map(|device| device.id).collect());
                        row = row.add(1);
                    }
                }
                abi::RETRO_ENVIRONMENT_SET_MEMORY_MAPS => {
                    let map = data.cast::<abi::MemoryMap>().read();
                    host.memory_map.clear();
                    if map.num_descriptors != 0 {
                        let rows =
                            slice::from_raw_parts(map.descriptors, map.num_descriptors as usize);
                        host.memory_map.extend_from_slice(rows);
                    }
                }
                abi::RETRO_ENVIRONMENT_SET_GEOMETRY => {
                    host.geometry = Some(data.cast::<abi::GameGeometry>().read());
                }
                abi::RETRO_ENVIRONMENT_GET_INPUT_BITMASKS => return host.mask_input,
                abi::RETRO_ENVIRONMENT_GET_SAVESTATE_CONTEXT => {
                    data.cast::<c_int>().write(host.state_context);
                }
                abi::RETRO_ENVIRONMENT_GET_THROTTLE_STATE if host.rewind => {
                    data.cast::<abi::ThrottleState>().write(abi::ThrottleState {
                        mode: abi::RETRO_THROTTLE_REWINDING,
                        rate: 0.,
                    });
                }
                abi::RETRO_ENVIRONMENT_GET_AUDIO_VIDEO_ENABLE => {
                    let Some(flags) = host.av_enable else {
                        return false;
                    };
                    data.cast::<c_int>().write(flags);
                }
                abi::RETRO_ENVIRONMENT_SET_PIXEL_FORMAT => return true,
                _ => return false,
            }
            true
        }
    })
}

unsafe extern "C" fn input(port: u32, device: u32, index: u32, id: u32) -> i16 {
    frontend(|host| {
        host.polls[port as usize] += 1;
        match (device, index, id) {
            (abi::RETRO_DEVICE_MOUSE, 0, 0..=3) => host.mouse[id as usize],
            (
                abi::RETRO_DEVICE_ANALOG,
                abi::RETRO_DEVICE_INDEX_ANALOG_LEFT,
                abi::RETRO_DEVICE_ID_ANALOG_X,
            ) => host.paddle_x,
            (abi::RETRO_DEVICE_ANALOG, abi::RETRO_DEVICE_INDEX_ANALOG_BUTTON, id) => {
                if host.analog_buttons & (1 << id) != 0 {
                    i16::MAX
                } else {
                    0
                }
            }
            (abi::RETRO_DEVICE_LIGHTGUN, 0, abi::RETRO_DEVICE_ID_LIGHTGUN_START) => {
                i16::from(host.gun_start)
            }
            (abi::RETRO_DEVICE_JOYPAD, 0, abi::RETRO_DEVICE_ID_JOYPAD_MASK) => {
                i16::from_ne_bytes(host.pads[port as usize].to_ne_bytes())
            }
            (abi::RETRO_DEVICE_JOYPAD, 0, id) => {
                i16::from(host.pads[port as usize] & (1 << id) != 0)
            }
            _ => 0,
        }
    })
}

unsafe extern "C" fn video(pixels: *const c_void, width: u32, height: u32, _: usize) {
    frontend(|host| {
        host.frame = (width, height);
        host.duplicated = pixels.is_null();
        host.first_pixel = if pixels.is_null() || width == 0 || height == 0 {
            None
        } else {
            // SAFETY: this fixture accepts the core's XRGB8888 format, and
            // the callback lends at least one pixel of a nonempty frame.
            Some(unsafe { pixels.cast::<u32>().read_unaligned() })
        };
    });
}

unsafe extern "C" fn audio(data: *const i16, frames: usize) -> usize {
    // SAFETY: libretro lends two i16 samples per frame for this callback.
    let samples = unsafe { slice::from_raw_parts(data, frames * 2) };
    frontend(|host| host.pcm.extend_from_slice(samples));
    frames
}

macro_rules! fixture {
    ($($name:ident: $ty:ident),* $(,)?) => {
        struct Core {
            $($name: abi::$ty,)*
            _image: libloading::Library,
        }

        impl Core {
            fn open(host: Frontend) -> Self {
                frontend(|state| *state = host);
                // SAFETY: this test owns the library image under the loopback
                // lock and gives the core the ABI callbacks above.
                unsafe {
                    let image = libloading::Library::new(super::library_path("TOP_F6A_CORE")).unwrap();
                    let core = Self {
                        $($name: *image.get(concat!("retro_", stringify!($name)).as_bytes()).unwrap(),)*
                        _image: image,
                    };
                    (core.set_environment)(Some(environment));
                    (core.set_input_state)(Some(input));
                    (core.set_video_refresh)(Some(video));
                    (core.set_audio_sample_batch)(Some(audio));
                    (core.init)();
                    core
                }
            }
        }
    };
}

fixture! {
    get_system_info: GetSystemInfo,
    get_system_av_info: GetSystemAvInfo,
    get_region: GetRegion,
    set_environment: SetEnvironment,
    set_input_state: SetInputState,
    set_controller_port_device: SetControllerPortDevice,
    set_video_refresh: SetVideoRefresh,
    set_audio_sample_batch: SetAudioSampleBatch,
    init: Init,
    deinit: Deinit,
    load_game: LoadGame,
    unload_game: UnloadGame,
    run: Run,
    reset: Reset,
    get_memory_data: GetMemoryData,
    get_memory_size: GetMemorySize,
    serialize_size: SerializeSize,
    serialize: Serialize,
    unserialize: Unserialize,
}

impl Core {
    fn load(&mut self, path: Option<&CStr>, bytes: &[u8]) -> bool {
        let game = abi::GameInfo {
            path: path.map_or(ptr::null(), CStr::as_ptr),
            data: bytes.as_ptr().cast(),
            size: bytes.len(),
            meta: ptr::null(),
        };
        // SAFETY: game and both optional payloads live through the call.
        unsafe { (self.load_game)(&raw const game) }
    }

    fn av(&self) -> abi::SystemAvInfo {
        let mut av = abi::SystemAvInfo::default();
        // SAFETY: av is writable for the call.
        unsafe { (self.get_system_av_info)(&raw mut av) };
        av
    }

    fn run(&mut self) {
        // SAFETY: the fixture owns the initialized core and all callbacks.
        unsafe { (self.run)() };
    }

    fn unload(&mut self) {
        // SAFETY: as above. The tested core accepts repeated unloads.
        unsafe { (self.unload_game)() };
    }

    fn memory(&self, id: u32) -> (*mut u8, usize) {
        // SAFETY: the fixture owns the initialized core.
        unsafe {
            (
                (self.get_memory_data)(id).cast(),
                (self.get_memory_size)(id),
            )
        }
    }

    fn read(&self, id: u32, offset: usize) -> u8 {
        let (data, len) = self.memory(id);
        assert!(offset < len && !data.is_null());
        // SAFETY: offset is within the live host mirror.
        unsafe { data.add(offset).read() }
    }

    fn write(&mut self, id: u32, offset: usize, value: u8) {
        let (data, len) = self.memory(id);
        assert!(offset < len && !data.is_null());
        // SAFETY: the core lends the live writable mirror between calls.
        unsafe { data.add(offset).write(value) };
    }

    fn size(&self) -> usize {
        // SAFETY: the fixture owns the initialized core.
        unsafe { (self.serialize_size)() }
    }

    fn save(&mut self) -> Vec<u8> {
        let mut bytes = vec![0; self.size()];
        // SAFETY: bytes is writable for this call.
        assert!(unsafe { (self.serialize)(bytes.as_mut_ptr().cast(), bytes.len()) });
        bytes
    }

    fn restore(&mut self, bytes: &[u8]) -> bool {
        // SAFETY: bytes is readable for this call.
        unsafe { (self.unserialize)(bytes.as_ptr().cast(), bytes.len()) }
    }
}

impl Drop for Core {
    fn drop(&mut self) {
        self.unload();
        // SAFETY: the core is initialized and its library is still live.
        unsafe { (self.deinit)() };
    }
}

fn cartridge(size: usize, region: Option<u8>) -> Vec<u8> {
    let mut image = vec![0; size];
    let code = [
        0x31, 0xf0, 0xdf, // LD SP,$DFF0
        0xaf, // XOR A
        0x32, 0x02, 0xc1, // LD ($C102),A ; count Pause NMIs
        0x3e, 8, // LD A,$08
        0x32, 0xfc, 0xff, // LD ($FFFC),A ; enable Sega mapper SRAM
        0x3e, 0x80, 0xd3, 0x7f, // OUT ($7F),$80 ; set tone 0 divider to $10
        0x3e, 1, 0xd3, 0x7f, // OUT ($7F),$01
        0x3e, 0x90, 0xd3, 0x7f, // OUT ($7F),$90 ; tone 0 at full volume
        0xdb, 0xdc, // loop: IN A,($DC) ; both pads
        0x32, 0x00, 0xc1, // LD ($C100),A
        0xdb, 0x00, // IN A,($00) ; Game Gear Start
        0x32, 0x01, 0xc1, // LD ($C101),A
        0x3a, 0x00, 0x80, // LD A,($8000) ; observe host-written SRAM
        0x32, 0x03, 0xc1, // LD ($C103),A
        0x2f, // CPL
        0x32, 0x01, 0x80, // LD ($8001),A ; guest write back to save mirror
        0x3a, 0x04, 0xc1, // LD A,($C104) ; observe host-written work RAM
        0x32, 0x05, 0xc1, // LD ($C105),A
        0x18, 0xe4, // JR loop
    ];
    image[..code.len()].copy_from_slice(&code);
    image[0x66..0x6f].copy_from_slice(&[
        0x3a, 0x02, 0xc1, // LD A,($C102)
        0x3c, // INC A
        0x32, 0x02, 0xc1, // LD ($C102),A
        0xed, 0x45, // RETN
    ]);
    if let Some(region) = region {
        image[0x7ff0..0x7ff8].copy_from_slice(b"TMR SEGA");
        image[0x7fff] = (region << 4) | 0x0c;
    }
    image
}

#[test]
fn lr1_extensions() {
    let _lock = super::lock();
    let mut core = Core::open(Frontend::default());
    let mut info = abi::SystemInfo {
        library_name: ptr::null(),
        library_version: ptr::null(),
        valid_extensions: ptr::null(),
        need_fullpath: true,
        block_extract: true,
    };
    // SAFETY: the output is writable and its extension string is static.
    let extensions = unsafe {
        (core.get_system_info)(&raw mut info);
        CStr::from_ptr(info.valid_extensions)
    };
    assert_eq!(
        extensions,
        c"md|gen|bin|smd|32x|sms|gg|sg|sg1000|sc|sc3000|cue|chd|iso"
    );
    assert!(!info.need_fullpath);
    let mut md = super::program(0x81);
    md[0x100..0x104].fill(0); // Keep the headerless MD reset vectors.
    let sms_gg = cartridge(0x8000, None);
    let md_width = top_host_api::CoreSession::av_info(&super::native(&md, false, false)).width;
    for (name, bytes, width, ram) in [
        (c"valid.MD", &md, md_width, 65536),
        (c"valid.SmS", &sms_gg, 256, 8192),
        (c"valid.gG", &sms_gg, 160, 8192),
        (c"valid.Sg", &sms_gg, 284, 1024),
        (c"valid.sG1000", &sms_gg, 284, 1024),
        (c"valid.sC", &sms_gg, 284, 2048),
        (c"valid.Sc3000", &sms_gg, 284, 2048),
    ] {
        assert!(core.load(Some(name), bytes), "{name:?}");
        assert_eq!(core.av().geometry.base_width, width);
        assert_eq!(core.memory(WORK).1, ram);
        core.unload();
    }
}

#[test]
fn lr1_header_only_buffer() {
    let _lock = super::lock();
    let mut core = Core::open(Frontend::default());
    let mut md = super::program(0x81);
    md[..8].fill(0); // Keep just the MD signature for identification.
    let md_width = top_host_api::CoreSession::av_info(&super::native(&md, false, false)).width;
    for (bytes, width) in [
        (md, md_width),
        (cartridge(0x8000, Some(4)), 256),
        (cartridge(0x8000, Some(6)), 160),
    ] {
        assert!(core.load(None, &bytes));
        assert_eq!(core.av().geometry.base_width, width);
        core.unload();
    }
}

#[test]
fn lr1_pre_load_override() {
    let _lock = super::lock();
    let mut core = Core::open(Frontend::default());
    let bytes = cartridge(0x8000, None);
    assert_eq!(frontend(|host| host.family_registrations), 1);
    assert!(!core.load(Some(c"unknown.bin"), &bytes));
    let md_width = top_host_api::CoreSession::av_info(&super::native(&bytes, false, false)).width;
    for (system, width) in [(c"sms", 256), (c"gg", 160), (c"md", md_width)] {
        frontend(|host| host.family = Some(system));
        assert!(core.load(None, &bytes));
        assert_eq!(core.av().geometry.base_width, width);
        core.unload();
    }
    frontend(|host| host.family = Some(c"sms"));
    assert!(core.load(Some(c"conflict.gg"), &bytes));
    assert_eq!(core.av().geometry.base_width, 256);
    assert!(frontend(|host| host
        .messages
        .last()
        .unwrap()
        .contains("Choose Auto if it does not start.")));
    assert_eq!(frontend(|host| host.family_registrations), 1);
}

#[test]
fn cart2_board_override_for_both_option_interfaces() {
    let _lock = super::lock();
    let bytes = cartridge(0x8000, None);
    for legacy in [false, true] {
        let mut core = Core::open(Frontend {
            legacy,
            board: Some(c"sms-codemasters-sram"),
            ..Frontend::default()
        });
        assert_eq!(frontend(|host| host.board_registrations), 1);
        for name in [c"test.sms", c"test.gg"] {
            assert!(core.load(Some(name), &bytes));
            assert_eq!(core.memory(SAVE).1, 0x2000);
            core.unload();
        }
        let md = super::program(0x81);
        assert!(core.load(Some(c"test.md"), &md));
        assert_eq!(core.memory(WORK).1, 0x10000);
        core.unload();

        frontend(|host| host.board = Some(c"auto"));
        assert!(core.load(Some(c"test.sms"), &bytes));
        assert_eq!(core.memory(SAVE).1, 0);
    }
}

#[test]
fn explicit_pbc_from_the_same_pathless_buffer_in_both_option_interfaces() {
    let _lock = super::lock();
    let rom = cartridge(0x8000, Some(4));
    for legacy in [false, true] {
        let mut core = Core::open(Frontend {
            legacy,
            tv: Some(c"pal"),
            ..Frontend::default()
        });
        assert!(core.load(None, &rom));
        assert!(frontend(|host| host
            .descriptors
            .iter()
            .any(|(_, _, label)| label == "Pause")));
        core.unload();

        frontend(|host| host.family = Some(c"pbc"));
        assert!(core.load(None, &rom));
        assert_eq!(core.memory(WORK).1, 0x2000);
        // SAFETY: the initialized core has loaded a PAL converter session.
        assert_eq!(unsafe { (core.get_region)() }, abi::RETRO_REGION_PAL);
        assert!(frontend(|host| host.descriptors.iter().any(
            |(port, id, label)| *port == 0
                && *id == abi::RETRO_DEVICE_ID_JOYPAD_SELECT
                && label == "Converter Pause"
        )));
        assert!(frontend(|host| host
            .messages
            .iter()
            .any(|message| message.contains(
                "Picture timing is approximate in this build (U-0002/U-0503)"
            ))));
        core.unload();
        assert_eq!(core.memory(WORK), (ptr::null_mut(), 0));
    }
}

#[test]
fn lr1_refusal_retry() {
    let _lock = super::lock();
    let mut bytes = cartridge(0x8000, Some(6));
    bytes[0x100..0x104].copy_from_slice(b"SEGA");
    for (legacy, path) in [(false, Some(c"dual.bin")), (true, None)] {
        let mut core = Core::open(Frontend {
            legacy,
            ..Frontend::default()
        });
        assert!(!core.load(path, &bytes));
        assert_eq!(core.size(), 0);
        assert_eq!(core.memory(WORK), (ptr::null_mut(), 0));
        frontend(|host| {
            assert!(host.descriptors.is_empty());
            assert!(host.memory_map.is_empty());
            let text = &host.messages[0];
            assert!(text.contains("Ambiguous cartridge (Mega Drive or Game Gear)"));
            assert!(text.contains("Set Cartridge system in Core Options and retry"));
            host.family = Some(c"gg");
        });
        assert!(core.load(path, &bytes));
        assert_eq!(core.av().geometry.base_width, 160);
        assert_eq!(frontend(|host| host.family_registrations), 1);
        core.unload();
        frontend(|host| host.family = None);
        assert!(!core.load(Some(c"conflict.SG"), &bytes));
        assert_eq!(core.memory(WORK), (ptr::null_mut(), 0));
        assert!(frontend(|host| host
            .messages
            .last()
            .unwrap()
            .contains("Ambiguous cartridge (SG-1000 or Game Gear)")));
        frontend(|host| host.family = Some(c"sg-1000-ntsc"));
        assert!(core.load(Some(c"conflict.SG"), &bytes));
        assert_eq!(core.memory(WORK).1, 1024);
        core.unload();
        assert!(!core.load(Some(c"document.bin"), b"a plain text document"));
    }

    let mut core = Core::open(Frontend::default());
    for (name, bytes) in [
        (c"conflict.sms", cartridge(0x8000, Some(6))),
        (c"conflict.gg", cartridge(0x8000, Some(4))),
        (c"conflict.gg", super::program(0x81)),
    ] {
        assert!(!core.load(Some(name), &bytes));
        assert!(frontend(|host| host
            .messages
            .last()
            .unwrap()
            .contains("Ambiguous cartridge")));
    }
}

#[test]
fn sms1_profile_override_polls_reset_for_both_option_interfaces() {
    let _lock = super::lock();
    let mut bytes = cartridge(0x8000, Some(4));
    bytes[..7].copy_from_slice(&[0xdb, 0xdd, 0x32, 0x20, 0xc1, 0x18, 0xf9]);
    let select = 1 << abi::RETRO_DEVICE_ID_JOYPAD_SELECT;
    for legacy in [false, true] {
        let mut core = Core::open(Frontend {
            legacy,
            family: Some(c"sms1-export-ntsc"),
            ..Frontend::default()
        });
        assert!(core.load(Some(c"reset.sms"), &bytes));
        assert!(frontend(|host| host.descriptors.iter().any(
            |(port, id, label)| *port == 0
                && *id == abi::RETRO_DEVICE_ID_JOYPAD_SELECT
                && label == "Reset"
        )));
        frontend(|host| host.pads[0] = select);
        core.run();
        assert_eq!(core.read(WORK, 0x120) & 0x10, 0);
        frontend(|host| host.pads[0] = 0);
        core.run();
        assert_eq!(core.read(WORK, 0x120) & 0x10, 0x10);
        core.unload();
        frontend(|host| host.family = Some(c"sms2-export-ntsc"));
        assert!(core.load(Some(c"reset.sms"), &bytes));
        frontend(|host| host.pads[0] = select);
        core.run();
        assert_eq!(core.read(WORK, 0x120) & 0x10, 0x10);
    }
}

#[test]
fn lr1_av() {
    let _lock = super::lock();
    let mut core = Core::open(Frontend::default());
    for (name, width, height, max_height, aspect) in [
        (c"video.sms", 256, 192, 240, 4.0 / 3.0),
        (c"video.gg", 160, 144, 144, 10.0 / 9.0),
    ] {
        let bytes = cartridge(0x8000, None);
        assert!(core.load(Some(name), &bytes));
        let abi::SystemAvInfo { geometry, timing } = core.av();
        assert_eq!((geometry.base_width, geometry.base_height), (width, height));
        assert_eq!(
            (geometry.max_width, geometry.max_height),
            (width, max_height)
        );
        assert!((geometry.aspect_ratio - aspect).abs() < f32::EPSILON);
        // SAFETY: the fixture owns the loaded core.
        assert_eq!(unsafe { (core.get_region)() }, abi::RETRO_REGION_NTSC);
        assert!((timing.fps - 3_579_545.0 / 59_736.0).abs() < 1e-10);
        assert!((timing.sample_rate - 48_000.0).abs() < f64::EPSILON);
        core.run();
        frontend(|host| {
            assert_eq!(host.frame, (width, height));
            assert_eq!(host.pcm.len(), 802 * 2);
            assert!(host.pcm.iter().any(|&sample| sample != 0));
            host.pcm.clear();
        });
        core.unload();
    }
    let mut overscan = cartridge(0x8000, None);
    overscan[..17].copy_from_slice(&[
        0x3e, 0x10, 0xd3, 0xbf, 0x3e, 0x81, 0xd3, 0xbf, // VDP R1: 224 lines
        0x3e, 0x06, 0xd3, 0xbf, 0x3e, 0x80, 0xd3, 0xbf, // VDP R0: Mode 4
        0x76,
    ]);
    assert!(core.load(Some(c"overscan.sms"), &overscan));
    core.run();
    core.run();
    assert_eq!(frontend(|host| host.frame), (256, 224));
    let geometry = frontend(|host| host.geometry.unwrap());
    assert_eq!(
        (
            geometry.base_width,
            geometry.base_height,
            geometry.max_height
        ),
        (256, 224, 240)
    );
}

#[test]
fn sms_peripheral_devices_register_and_paddle_samples_analog_axis_and_fire() {
    let _lock = super::lock();
    let mut core = Core::open(Frontend {
        paddle_x: -18_432, // $38 after scaling.
        analog_buttons: B,
        ..Frontend::default()
    });
    let mut bytes = cartridge(0x8000, None);
    let read = [
        0x3e, 0xdd, 0xd3, 0x3f, 0xdb, 0xdc, 0x32, 0, 0xc1, 0x3e, 0xfd, 0xd3, 0x3f, 0xdb, 0xdc,
        0x32, 1, 0xc1, 0x76,
    ];
    bytes[..read.len()].copy_from_slice(&read);
    assert!(core.load(Some(c"peripherals.sms"), &bytes));
    frontend(|host| {
        assert_eq!(
            host.controller_ids,
            [vec![0, 1, 4, 5, 2], vec![0, 1, 4, 5, 2]]
        );
    });
    // SAFETY: the loaded test core accepts the advertised analog device on port 1.
    unsafe { (core.set_controller_port_device)(0, abi::RETRO_DEVICE_ANALOG) };
    core.run();
    assert_eq!(core.read(WORK, 0x100), 0xc8);
    assert_eq!(core.read(WORK, 0x101), 0xe3);
    core.unload();
    assert!(core.load(Some(c"handheld.gg"), &bytes));
    frontend(|host| assert_eq!(host.controller_ids, [vec![0, 1]]));
}

#[test]
fn sports_pad_samples_mouse_motion_and_buttons() {
    let _lock = super::lock();
    let mut core = Core::open(Frontend {
        mouse: [0x36, -21, 0, 1],
        ..Frontend::default()
    });
    let mut bytes = cartridge(0x8000, None);
    let mut program = vec![0x3e, 0xfd, 0xd3, 0x3f];
    for (index, strobe) in [0xdd, 0xfd, 0xdd, 0xfd].into_iter().enumerate() {
        program.extend([0x3e, strobe, 0xd3, 0x3f]);
        program.extend([0; 72]); // 288 Z80 clocks of NOPs.
        program.extend([0xdb, 0xdc, 0x32, u8::try_from(index).unwrap(), 0xc1]);
    }
    program.push(0x76);
    bytes[..program.len()].copy_from_slice(&program);
    assert!(core.load(Some(c"trackball.sms"), &bytes));
    // SAFETY: this test owns the loaded core and selects its advertised mouse.
    unsafe { (core.set_controller_port_device)(0, abi::RETRO_DEVICE_MOUSE) };
    core.run();
    for (index, value) in [0xd3, 0xd6, 0xde, 0xdb].into_iter().enumerate() {
        assert_eq!(core.read(WORK, 0x100 + index), value);
    }
}

#[test]
fn sms_bios_option_bypasses_the_system_directory_file() {
    let _lock = super::lock();
    // The loopback script owns this directory and removes it on exit.
    let directory = std::path::PathBuf::from(std::env::var_os("TOP_F6A_CORE").unwrap())
        .parent()
        .unwrap()
        .join("sms-bios-fixture");
    std::fs::create_dir_all(&directory).unwrap();
    // Store $A5, then hand the bus back to the cartridge via port $3E.
    let firmware = [0x3e, 0xa5, 0x32, 0x10, 0xc1, 0x3e, 0xab, 0xd3, 0x3e];
    std::fs::write(directory.join("top-sms2.bin"), firmware).unwrap();
    let mut bytes = cartridge(0x8000, None);
    bytes[..10].fill(0x76);
    let mut core = Core::open(Frontend {
        system_directory: Some(CString::new(directory.as_os_str().as_encoded_bytes()).unwrap()),
        ..Frontend::default()
    });
    for (option, value) in [(None, 0xa5), (Some(c"direct"), 0xf0)] {
        frontend(|host| host.bios = option);
        assert!(core.load(Some(c"bios.sms"), &bytes));
        core.run();
        assert_eq!(core.read(WORK, 0x110), value);
        core.unload();
    }
}

#[test]
fn sms_peripheral_start_still_raises_console_pause() {
    let _lock = super::lock();
    let bytes = cartridge(0x8000, None);
    for device in [abi::RETRO_DEVICE_LIGHTGUN, abi::RETRO_DEVICE_ANALOG] {
        let mut core = Core::open(Frontend::default());
        assert!(core.load(Some(c"pause.sms"), &bytes));
        // SAFETY: this is a loaded test core and both devices are advertised.
        unsafe { (core.set_controller_port_device)(0, device) };
        core.run();
        assert_eq!(core.read(WORK, 0x102), 0);
        frontend(|host| {
            if device == abi::RETRO_DEVICE_LIGHTGUN {
                host.gun_start = true;
            } else {
                host.analog_buttons = START;
            }
        });
        core.run();
        assert_eq!(core.read(WORK, 0x102), 1);
        core.run();
        assert_eq!(core.read(WORK, 0x102), 1);
    }
}

#[test]
fn sms_3d_duplicates_filtered_fields_and_updates_the_eye_option() {
    let _lock = super::lock();
    let mut core = Core::open(Frontend::default());
    let mut bytes = cartridge(0x8000, None);
    bytes[..6].copy_from_slice(&[0x3e, 0, 0x32, 0xf8, 0xff, 0x76]); // Select the right shutter.
    assert!(core.load(Some(c"shutters.sms"), &bytes));
    core.run();
    assert!(!frontend(|host| host.duplicated));
    core.run();
    assert!(!frontend(|host| host.duplicated));
    frontend(|host| {
        host.glasses = Some(c"on");
        host.eye = Some(c"left");
        host.eye_changed = true;
    });
    core.run();
    assert!(frontend(|host| host.duplicated));
    frontend(|host| {
        host.eye = Some(c"right");
        host.eye_changed = true;
    });
    core.run();
    assert!(!frontend(|host| host.duplicated));
}

fn anaglyph_cartridge() -> Vec<u8> {
    let mut bytes = cartridge(0x8000, None);
    let mut program = vec![0xf3];
    for (eye, colour) in [(1, 0x39), (0, 0x16), (0, 0x16), (1, 0x39)] {
        // Wait for VBlank and set the next picture's shutter and backdrop.
        program.extend([
            0xdb, 0x7e, 0xfe, 0xe0, 0x20, 0xfa, 0x3e, eye, 0x32, 0xf8, 0xff, 0x3e, 0x10, 0xd3,
            0xbf, 0x3e, 0xc0, 0xd3, 0xbf, 0x3e, colour, 0xd3, 0xbe,
            // Wait for the next field to reach its active picture.
            0xdb, 0x7e, 0xfe, 0x60, 0x20, 0xfa,
        ]);
    }
    program.push(0x76);
    bytes[..program.len()].copy_from_slice(&program);
    bytes
}

#[test]
fn sms_3d_anaglyph_outputs_pixels_and_updates_colour() {
    let _lock = super::lock();
    let bytes = anaglyph_cartridge();
    for legacy in [false, true] {
        let mut core = Core::open(Frontend {
            legacy,
            glasses: Some(c"on"),
            ..Frontend::default()
        });
        assert!(core.load(Some(c"anaglyph.sms"), &bytes));
        core.run();
        core.run();
        assert_eq!(frontend(|host| host.first_pixel), Some(0x0055_aaff));
        core.run();
        assert_eq!(frontend(|host| host.first_pixel), Some(0x0055_0055));
        frontend(|host| {
            host.anaglyph_colour = Some(c"half-colour");
            host.eye_changed = true;
        });
        core.run();
        assert_eq!(frontend(|host| host.first_pixel), Some(0x009a_0055));
    }
}

#[test]
fn sms_3d_anaglyph_pairs_fields_across_runahead_restores() {
    let _lock = super::lock();
    let bytes = anaglyph_cartridge();
    for (state_context, rewind) in [
        (abi::RETRO_SAVESTATE_CONTEXT_RUNAHEAD_SAME_INSTANCE, true),
        (abi::RETRO_SAVESTATE_CONTEXT_RUNAHEAD_SAME_BINARY, false),
    ] {
        let mut core = Core::open(Frontend {
            glasses: Some(c"on"),
            state_context,
            ..Frontend::default()
        });
        assert!(core.load(Some(c"anaglyph.sms"), &bytes));
        let mut retained = Vec::new();
        // The second right-eye field needs the left eye from before the restore.
        for expected in [0x0055_aaff, 0x0055_0055, 0x0055_0055] {
            // Advance one hidden field, present one field ahead, then roll back.
            frontend(|host| host.av_enable = Some(abi::RETRO_AV_ENABLE_AUDIO));
            core.run();
            retained = core.save();
            frontend(|host| host.av_enable = Some(abi::RETRO_AV_ENABLE_VIDEO));
            core.run();
            assert_eq!(frontend(|host| host.first_pixel), Some(expected));
            assert!(core.restore(&retained));
        }

        // Rewind and normal restores clear the history, even from the same buffer.
        frontend(|host| {
            host.rewind = rewind;
            if !rewind {
                host.state_context = abi::RETRO_SAVESTATE_CONTEXT_NORMAL;
            }
        });
        assert!(core.restore(&retained));
        core.run();
        assert_eq!(frontend(|host| host.first_pixel), Some(0x00aa_5555));
    }
}

#[test]
fn lr1_inputs() {
    let _lock = super::lock();
    for (mask_input, name, console, ports) in [
        (false, c"input.sms", "Pause", 2),
        (true, c"input.gg", "Start", 1),
    ] {
        let mut core = Core::open(Frontend {
            mask_input,
            ..Frontend::default()
        });
        let bytes = cartridge(0x8000, None);
        assert!(core.load(Some(name), &bytes));
        frontend(|host| {
            let descriptors = &host.descriptors;
            assert_eq!(descriptors.len(), if ports == 2 { 37 } else { 7 });
            assert!(descriptors.contains(&(0, abi::RETRO_DEVICE_ID_JOYPAD_START, console.into())));
            for port in 0..u32::try_from(ports).unwrap() {
                assert!(descriptors.contains(&(
                    port,
                    abi::RETRO_DEVICE_ID_JOYPAD_B,
                    "Button 1".into()
                )));
                assert!(descriptors.contains(&(
                    port,
                    abi::RETRO_DEVICE_ID_JOYPAD_A,
                    "Button 2".into()
                )));
            }
            host.pads = [B | A | UP, UP];
        });
        core.run();
        let gg = ports == 1;
        assert_eq!(core.read(WORK, 0x100), if gg { 0xce } else { 0x8e });
        frontend(|host| {
            assert_eq!(host.polls[1] > 0, !gg);
            host.pads[0] |= START;
        });
        core.run();
        if gg {
            assert_eq!(core.read(WORK, 0x101), 0x40);
            frontend(|host| host.pads[0] &= !START);
            core.run();
            assert_eq!(core.read(WORK, 0x101), 0xc0);
            assert_eq!(core.read(WORK, 0x102), 0);
        } else {
            assert_eq!(core.read(WORK, 0x102), 1);
            core.run();
            assert_eq!(core.read(WORK, 0x102), 1);
            frontend(|host| host.pads[0] &= !START);
            core.run();
            frontend(|host| host.pads[0] |= START);
            core.run();
            assert_eq!(core.read(WORK, 0x102), 2);
        }
    }
}

#[test]
fn lr1_reset() {
    let _lock = super::lock();
    let bytes = cartridge(0x10000, None);
    let mut core = Core::open(Frontend::default());
    for name in [c"reset.sms", c"reset.gg"] {
        assert!(core.load(Some(name), &bytes));
        core.write(SAVE, 0, 0x5a);
        core.write(WORK, 0x104, 0x73);
        core.run();
        assert_eq!(core.read(WORK, 0x105), 0x73);
        // SAFETY: this is the one loaded, initialized instance.
        unsafe { (core.reset)() };
        core.run();
        assert_eq!(core.read(WORK, 0x105), 0xf0);
        assert_eq!(core.read(SAVE, 0), 0x5a);
        assert_eq!(core.read(WORK, 0x103), 0x5a);
        core.unload();
    }
}

#[test]
fn lr1_memory() {
    let _lock = super::lock();
    let mut core = Core::open(Frontend::default());
    let bytes = cartridge(0x10000, None);
    for name in [c"ram.sms", c"ram.gg"] {
        assert!(core.load(Some(name), &bytes));
        let work = core.memory(WORK);
        let save = core.memory(SAVE);
        assert_eq!(work.1, 8192);
        assert_eq!(save.1, 32768);
        assert!(!work.0.is_null() && !save.0.is_null());
        frontend(|host| {
            let [wram, sram] = host.memory_map.as_slice() else {
                panic!("expected work and save RAM descriptors");
            };
            assert_eq!((wram.ptr.cast(), wram.len), work);
            assert_eq!((sram.ptr.cast(), sram.len), save);
            assert_eq!(wram.flags, abi::RETRO_MEMDESC_SYSTEM_RAM);
            assert_eq!(sram.flags, abi::RETRO_MEMDESC_SAVE_RAM);
            assert_eq!((wram.start, sram.start), (0xc000, 0x1_0000));

            // Match the mirror address and remove its disconnected address bit.
            let address = 0xe104;
            assert_eq!(address & wram.select, wram.start);
            let translated = ((address - wram.start) & !wram.disconnect) + wram.offset;
            assert!(translated < wram.len);
            // SAFETY: the descriptor points into the live writable work mirror.
            unsafe { wram.ptr.cast::<u8>().add(translated).write(0x73) };
        });
        core.write(SAVE, 0, 0x5a);
        core.run();
        assert_eq!(core.memory(WORK), work);
        assert_eq!(core.memory(SAVE), save);
        assert_eq!(core.read(WORK, 0x105), 0x73);
        assert_eq!(core.read(WORK, 0x103), 0x5a);
        assert_eq!(core.read(SAVE, 1), 0xa5);
        let state = core.save();
        assert!(core.restore(&state));
        assert_eq!(core.memory(WORK), work);
        assert_eq!(core.memory(SAVE), save);
        core.unload();
    }
    let linear = cartridge(0x8000, None);
    assert!(core.load(Some(c"linear.sms"), &linear));
    assert_eq!(core.memory(SAVE), (ptr::null_mut(), 0));
}

#[test]
fn enhanced_psg_uses_content_preference_and_cold_boot_override() {
    let _lock = super::lock();
    // The loopback script removes its temporary tree.
    let directory = std::path::PathBuf::from(std::env::var_os("TOP_F6A_CORE").unwrap())
        .parent()
        .unwrap()
        .join("enhanced-psg-preferences");
    std::fs::create_dir_all(&directory).unwrap();
    let mut core = Core::open(Frontend {
        save_directory: Some(CString::new(directory.as_os_str().as_encoded_bytes()).unwrap()),
        state_context: abi::RETRO_SAVESTATE_CONTEXT_ROLLBACK_NETPLAY,
        ..Frontend::default()
    });
    let bytes = cartridge(0x8000, None);
    assert!(core.load(Some(c"sound.gg"), &bytes));
    let baseline = core.save();
    let size = core.size();
    frontend(|host| {
        host.enhanced_psg_game = Some(c"on");
        host.eye_changed = true;
    });
    core.run();
    assert_eq!(core.size(), size);
    core.unload();
    frontend(|host| host.enhanced_psg_game = None);

    assert!(core.load(Some(c"renamed.gg"), &bytes));
    assert_ne!(core.size(), size);
    let enabled = core.save();
    frontend(|host| host.messages.clear());
    assert!(!core.restore(&baseline));
    assert!(frontend(|host| host.messages.iter().any(
        |message| message.contains("different Enhanced PSG setting")
    )));
    assert_eq!(core.save(), enabled);
    core.unload();

    frontend(|host| host.enhanced_psg = Some(c"off"));
    assert!(core.load(Some(c"renamed.gg"), &bytes));
    assert_eq!(core.size(), size);
    frontend(|host| host.messages.clear());
    assert!(!core.restore(&enabled));
    assert!(frontend(|host| host.messages.iter().any(
        |message| message.contains("different Enhanced PSG setting")
    )));
    core.unload();

    frontend(|host| host.enhanced_psg = None);
    assert!(core.load(Some(c"renamed.gg"), &bytes));
    assert_eq!(core.save(), enabled);
    core.unload();

    let mut other = bytes;
    other[123] ^= 1;
    assert!(core.load(Some(c"renamed.gg"), &other));
    assert_eq!(core.size(), size);
}

#[test]
fn lr1_state() {
    let _lock = super::lock();
    let mut core = Core::open(Frontend::default());
    let bytes = cartridge(0x10000, None);
    let contexts = [
        (abi::RETRO_SAVESTATE_CONTEXT_NORMAL, b"TOPS"),
        (abi::RETRO_SAVESTATE_CONTEXT_RUNAHEAD_SAME_BINARY, b"TOPP"),
        (abi::RETRO_SAVESTATE_CONTEXT_ROLLBACK_NETPLAY, b"TOPP"),
    ];
    let mut families = Vec::new();
    for name in [c"states.sms", c"states.gg"] {
        let mut states = Vec::new();
        assert!(core.load(Some(name), &bytes));
        let size = core.size();
        for (context, magic) in contexts {
            frontend(|host| host.state_context = context);
            core.write(WORK, 0x104, 0x24);
            core.write(SAVE, 0, 0x68);
            core.run();
            let state = core.save();
            assert_eq!(&state[..4], magic);
            core.write(WORK, 0x104, 0x57);
            core.write(SAVE, 0, 0x13);
            core.run();
            assert_eq!(core.size(), size);
            assert!(core.restore(&state));
            assert_eq!(core.read(WORK, 0x104), 0x24);
            assert_eq!(core.read(SAVE, 0), 0x68);
            frontend(|host| host.pcm.clear());
            core.run();
            let expected = core.save();
            let pcm = frontend(|host| std::mem::take(&mut host.pcm));
            assert!(core.restore(&state));
            core.run();
            assert_eq!(core.save(), expected);
            assert_eq!(frontend(|host| std::mem::take(&mut host.pcm)), pcm);
            states.push(state);
        }
        families.push((name, bytes.as_slice(), states));
        core.unload();
    }
    let md = super::program(0x81);
    assert!(core.load(Some(c"states.md"), &md));
    let md_states = contexts
        .into_iter()
        .map(|(context, _)| {
            frontend(|host| host.state_context = context);
            core.save()
        })
        .collect();
    families.push((c"states.md", &md, md_states));
    core.unload();
    for (name, bytes, _) in &families {
        assert!(core.load(Some(name), bytes));
        for (foreign, _, states) in &families {
            if foreign == name {
                continue;
            }
            for ((context, _), state) in contexts.into_iter().zip(states) {
                frontend(|host| host.state_context = context);
                let before = core.save();
                assert!(!core.restore(state), "{foreign:?} into {name:?}");
                assert_eq!(core.save(), before);
            }
        }
        core.unload();
    }
}

#[test]
fn lr1_unload() {
    let _lock = super::lock();
    let mut core = Core::open(Frontend::default());
    for name in [c"unload.sms", c"unload.gg"] {
        let bytes = cartridge(0x10000, None);
        assert!(core.load(Some(name), &bytes));
        core.write(SAVE, 0, 0x48);
        core.run();
        assert_ne!(core.size(), 0);
        assert!(!core.memory(SAVE).0.is_null());
        assert_eq!(
            frontend(|host| host.controller_ports),
            if name == c"unload.sms" { 2 } else { 1 }
        );
        core.unload();
        assert_eq!(core.size(), 0);
        assert_eq!(core.memory(WORK), (ptr::null_mut(), 0));
        assert_eq!(core.memory(SAVE), (ptr::null_mut(), 0));
        assert_eq!(core.av().geometry.base_width, 0);
        frontend(|host| {
            assert_eq!(host.controller_ports, 0);
            assert!(host.descriptors.is_empty());
            assert!(host.memory_map.is_empty());
        });
    }
}

#[test]
fn lr1_md_reload() {
    let _lock = super::lock();
    let mut core = Core::open(Frontend::default());
    let md = super::program(0x81);
    let sms_gg = cartridge(0x8000, None);
    let mut native = super::native(&md, false, false);
    let frame = super::picture(&super::run(
        &mut native,
        super::PLAY,
        &mut super::Audio::default(),
    ));
    let md_size = (frame.width, frame.height);
    let mut md_state = None;
    for name in [None, Some(c"next.sms"), Some(c"next.gg")] {
        if let Some(name) = name {
            assert!(core.load(Some(name), &sms_gg));
            core.run();
            core.unload();
        }
        assert!(core.load(Some(c"return.md"), &md));
        assert_eq!(core.memory(WORK).1, 65536);
        // Each MD reload installs its 24 pad, 16 light-gun and 12 mouse descriptors.
        assert_eq!(frontend(|host| host.descriptors.len()), 52);
        core.run();
        assert_eq!(frontend(|host| host.frame), md_size);
        let state = core.save();
        assert_eq!(md_state.get_or_insert_with(|| state.clone()), &state);
        core.unload();
    }
}

#[test]
fn pal_av_and_region_follow_the_loaded_profile_in_both_option_interfaces() {
    let _lock = super::lock();
    let mut cart = cartridge(0x8000, Some(4));
    let mode = [
        0x3e, 0x08, 0xd3, 0xbf, 0x3e, 0x81, 0xd3, 0xbf, // R1: 240-line request.
        0x3e, 0x06, 0xd3, 0xbf, 0x3e, 0x80, 0xd3, 0xbf, // R0: Mode 4.
    ];
    // Keep the 240-line setup before the fixture's PSG writes and poll loop.
    cart.copy_within(..0x60, mode.len());
    cart[..mode.len()].copy_from_slice(&mode);
    let gg = cartridge(0x8000, Some(6));
    for legacy in [false, true] {
        let mut core = Core::open(Frontend {
            legacy,
            ..Frontend::default()
        });
        for (file, profile, tv, pal, picture, frames) in [
            (c"video.sms", None, None, false, (256, 240), 1603),
            (
                c"video.sms",
                Some(c"sms1-export-pal"),
                None,
                true,
                (256, 192),
                1932,
            ),
            (
                c"video.sms",
                Some(c"sms2-export-pal"),
                None,
                true,
                (256, 240),
                1932,
            ),
            (c"video.sms", None, Some(c"pal"), true, (256, 240), 1932),
            (c"video.gg", None, Some(c"pal"), false, (160, 144), 1603),
            (
                c"video.sms",
                Some(c"sms2-export-ntsc"),
                Some(c"pal"),
                false,
                (256, 240),
                1603,
            ),
        ] {
            frontend(|host| {
                host.family = profile;
                host.tv = tv;
                host.pcm.clear();
            });
            let bytes = if file == c"video.gg" {
                &gg[..]
            } else {
                &cart[..]
            };
            assert!(core.load(Some(file), bytes));
            let (fps, region) = if pal {
                (53_203_424.0 / 1_070_460.0, abi::RETRO_REGION_PAL)
            } else {
                (3_579_545.0 / 59_736.0, abi::RETRO_REGION_NTSC)
            };
            // SAFETY: the fixture owns the loaded core.
            assert_eq!(unsafe { (core.get_region)() }, region);
            let before = core.av();
            assert!((before.timing.fps - fps).abs() < 1e-10);
            assert!((before.timing.sample_rate - 48_000.0).abs() < f64::EPSILON);
            core.run();
            core.run();
            let after = core.av();
            assert_eq!(
                (after.geometry.base_width, after.geometry.base_height),
                picture
            );
            frontend(|host| {
                assert_eq!(host.frame, picture);
                // Interleaved stereo on the absolute 48 kHz grid over two fields.
                assert_eq!(host.pcm.len(), frames * 2);
                assert!(host.pcm.iter().any(|&sample| sample != 0));
            });
            core.unload();
        }
    }
}
