// SPDX-License-Identifier: MPL-2.0
//! Exercise the JSON tools against real sessions with synthetic blank images.
//! Sample each completed field before the tool has a chance to release a key.

use std::{cell::RefCell, fs, num::NonZeroU64, path::Path, rc::Rc};

use serde_json::json;
use top_core::{
    a8,
    a2600::{self, Controller},
    a5200, a7800, cartridge, coleco, intv, odyssey2, psx,
};
use top_host_api::{
    AudioSink, CoreSession, DeviceInput, DevicePath, DomainId, Effect, EffectSink, ExecutionPhase,
    FrameOutputs, GunInput, HostEvent, HostEventKind, KeySet, PcmBatch, RunControl, RunOutcome,
    StateContext, StateSource, StopReason, TapeStatus, Time, VideoOut,
};
use top_session::{
    A8Session, A2600Session, A2600Settings, A5200Seed, A5200Session, A7800Session, ColecoSession,
    IntvSession, Odyssey2Session, PsxSession,
    a8::{A8Boot, A8FirmwareOrigin},
    coleco::ColecoBoot,
    intv::IntvBoot,
    odyssey2::{MODELS, ODYSSEY2_MODEL_KEY, Odyssey2Boot},
};

use super::{call, machine::BytesSink};
use crate::{
    AvSummary, LoadRequest, Machine, MachineInfo, Opener, OptionSummary, Picture, ProbeOperation,
    Result, Server, ToolError,
};

const INSTANCE: NonZeroU64 = NonZeroU64::MIN;
const LEFT: DevicePath = DevicePath::port(0);

#[derive(Default, Clone, Copy)]
struct Sample {
    stick: DeviceInput,
    keys: KeySet,
    switches: u8,
    reset: bool,
}

#[derive(Default)]
struct Readings {
    now: Sample,
    fields: Vec<Sample>,
    /// The `Device` events that the session took.
    sent: Vec<DeviceInput>,
    /// Every event that it took.
    events: Vec<HostEventKind>,
}

type Record = Rc<RefCell<Readings>>;

struct Host(Record);

struct Board<C> {
    system: &'static str,
    core: RefCell<C>,
    clock: fn(&C) -> Time,
    record: Record,
    /// The port of a light gun, and its picture.
    gun: Option<(u32, [u16; 2])>,
    difficulty: fn(&C) -> Option<[bool; 2]>,
}

struct Sink;

impl AudioSink for Sink {
    fn push(&mut self, _: PcmBatch<'_>) {}
}

impl EffectSink for Sink {
    fn stage(&mut self, _: Effect) {}
}

fn read(core: &mut dyn CoreSession, address: u64) -> u8 {
    let probe = core.probe().unwrap();
    let mut byte = [0];
    probe
        .peek(probe.cpus()[0].space, address, &mut byte)
        .unwrap();
    byte[0]
}

fn sample(core: &mut dyn CoreSession, system: &str) -> Sample {
    let switches = match system {
        "Atari 2600" | "Atari 7800" => read(core, 0x0282),
        "Atari XEGS" => read(core, 0xd01f),
        _ => 0,
    };
    let path = if system == "Odyssey² / Videopac" {
        DevicePath::CONSOLE
    } else {
        LEFT
    };
    Sample {
        switches,
        reset: system == "Atari XEGS"
            && core
                .ports()
                .device_state(DevicePath::CONSOLE)
                .is_some_and(|panel| panel.actions & (1 << 16) != 0),
        keys: core.ports().key_state(path).unwrap_or_default(),
        stick: core.ports().device_state(LEFT).unwrap_or_default(),
    }
}

impl<C: CoreSession> Machine for Board<C> {
    fn info(&self) -> MachineInfo {
        MachineInfo {
            system: self.system.into(),
            game: "fixture".into(),
        }
    }

    fn cut(&self) -> Time {
        (self.clock)(&self.core.borrow())
    }

    fn xg1_window(&self, port: u32) -> Option<[u16; 2]> {
        self.gun
            .and_then(|(at, picture)| (at == port).then_some(picture))
    }

    fn a7800_difficulty(&self) -> Option<[bool; 2]> {
        (self.difficulty)(&self.core.borrow())
    }

    fn av_info(&self) -> Option<AvSummary> {
        let av = self.core.borrow().av_info();
        Some(AvSummary {
            width: av.width,
            height: av.height,
            fps_num: av.fps.numerator,
            fps_den: av.fps.denominator.get(),
            ..AvSummary::default()
        })
    }

    fn tape(&self) -> Option<TapeStatus> {
        self.core.borrow_mut().media()?.tape()
    }

    fn available_options(&self) -> Vec<OptionSummary> {
        let mut core = self.core.borrow_mut();
        let options = core.options();
        options
            .schema()
            .iter()
            .map(|def| OptionSummary {
                key: def.key.clone(),
                label: def.label.clone(),
                current: options.value(&def.key).map(str::to_owned),
                default: def.default.clone(),
                values: def.values.iter().map(|value| value.key.clone()).collect(),
                takes_effect_on_load: def.takes_effect_on_load,
            })
            .collect()
    }

    fn input(&mut self, event: HostEvent) -> Result<()> {
        let core = self.core.get_mut();
        let sent = match &event.kind {
            HostEventKind::Device { input, .. } => Some(*input),
            _ => None,
        };
        let kind = event.kind.clone();
        core.push_event(event)
            .map_err(|error| ToolError(format!("Input({error:?})")))?;
        let mut record = self.record.borrow_mut();
        record.now = sample(core, self.system);
        record.sent.extend(sent);
        record.events.push(kind);
        Ok(())
    }

    fn probe(&mut self, operation: ProbeOperation) -> Result<()> {
        operation(self.core.get_mut().probe().unwrap());
        Ok(())
    }

    fn run_field(&mut self) -> Result<Option<StopReason>> {
        let core = self.core.get_mut();
        let control = RunControl {
            video: true,
            audio: true,
            audio_never_needed: false,
            phase: ExecutionPhase::Retained,
        };
        let outcome = core.run_frame(
            control,
            &mut FrameOutputs {
                video: VideoOut::None,
                audio: &mut Sink,
                effects: &mut Sink,
            },
        );
        let reading = sample(core, self.system);
        self.record.borrow_mut().fields.push(reading);
        match outcome {
            RunOutcome::FrameDone => Ok(None),
            RunOutcome::Stopped(reason) => Ok(Some(reason)),
        }
    }

    fn picture(&mut self) -> Result<Picture> {
        Err(ToolError::new("This board has no picture."))
    }
    fn save_state(&mut self) -> Result<Vec<u8>> {
        let mut sink = BytesSink(Vec::new());
        self.core
            .get_mut()
            .save_state(StateContext::File, &mut sink)
            .map_err(|error| ToolError(format!("SaveState({error:?})")))?;
        Ok(sink.0)
    }
    fn load_state(&mut self, state: Vec<u8>) -> Result<()> {
        self.core
            .get_mut()
            .load_state(StateContext::File, StateSource::Bytes(&state))
            .map_err(|error| ToolError(format!("LoadState({error:?})")))
    }
}

fn xegs(request: &LoadRequest) -> Result<A8Session> {
    let image = if request.path.as_os_str() == "-" {
        None
    } else {
        Some(
            top_content::Source::file(&request.path)
                .read_xegs_cartridge()?
                .0,
        )
    };
    let cart_type = request
        .a8
        .as_ref()
        .and_then(|v| v["cart_type"].as_u64())
        .and_then(|id| u32::try_from(id).ok());
    let cart = image
        .as_deref()
        .map(|bytes| cartridge::a8::resolve(bytes, cart_type, &[]).unwrap());
    let mut os = vec![2; 0x4000];
    os[0x3ffc..0x3ffe].copy_from_slice(&0xd800_u16.to_le_bytes());
    let mut session = A8Session::boot(
        A8Boot {
            ports: [a8::ControllerKind::Joystick, a8::ControllerKind::Empty],
            ..A8Boot::default()
        },
        a8::RomImages {
            os: Some(os.into()),
            ..a8::RomImages::default()
        },
        A8FirmwareOrigin::Test,
        cart.as_ref(),
        INSTANCE,
    )
    .unwrap();
    if cart.is_some() {
        assert_eq!(read(&mut session, 0xa000), 0x5a);
    }
    Ok(session)
}

/// A two-load tape and a BIOS of our own. Like the real loader it waits at
/// $FA9F for the comparator to rise, then marks RIOT RAM $81 and spins.
fn supercharger() -> A2600Session {
    let mut bios = vec![0xea; 2048];
    let wait = [
        0xad, 0xf9, 0xff, // $FA9F: LDA $FFF9
        0x29, 0x01, // AND #1
        0xf0, 0xf9, // BEQ $FA9F
        0xa9, 0xa5, // LDA #$A5
        0x85, 0x81, // STA $81
        0x4c, 0xaa, 0xfa, // $FAAA: JMP $FAAA
    ];
    bios[0x29f..0x29f + wait.len()].copy_from_slice(&wait);
    bios[0x7fc..0x7fe].copy_from_slice(&0xfa9f_u16.to_le_bytes());
    let load = |id| a2600::cart::tape::test_program(id, 0xf100, 0x09, 0x06, &[0xea]);
    let image: Vec<u8> = load(0).into_iter().chain(load(1)).collect();
    let config = a2600::Config {
        scheme: a2600::Scheme::Ar,
        ..a2600::Config::default()
    };
    A2600Session::new_supercharger(
        A2600Settings::new(config),
        &a2600::TapeMedia::A26(image.into()),
        bios.into(),
        INSTANCE,
    )
    .unwrap()
}

fn playstation() -> PsxSession {
    PsxSession::boot(
        psx::ConsoleProfile::new(psx::MainBoard::Pu18, psx::ConsoleRegion::NorthAmerica),
        vec![0; 0x8_0000].into(),
        psx::DiscSet::default(),
        [None; 2],
        INSTANCE,
    )
    .unwrap()
}

impl Host {
    fn cd_board(&self, program: &[u16]) -> Box<dyn Machine> {
        self.board("Mega CD", mega_cd(program), top_session::NativeSession::cut)
    }

    fn atari_2600(&self, controllers: [Controller; 2]) -> Box<dyn Machine> {
        self.board("Atari 2600", atari_2600(controllers), A2600Session::cut)
    }

    fn board<C: CoreSession + 'static>(
        &self,
        system: &'static str,
        core: C,
        clock: fn(&C) -> Time,
    ) -> Box<dyn Machine> {
        Box::new(Board {
            system,
            core: RefCell::new(core),
            clock,
            record: self.0.clone(),
            gun: None,
            difficulty: |_| None,
        })
    }

    /// With `blocks` in Balanced, on a host that has no host code.
    fn dreamcast(&self, blocks: bool) -> Box<dyn Machine> {
        let mut boot = vec![0; 0x20_0000];
        // BRA to the reset vector, NOP in its delay slot.
        boot[..4].copy_from_slice(&[0xfe, 0xaf, 0x09, 0x00]);
        let mut core = top_session::DcSession::boot_console(
            top_core::dc::ConsoleProfile::default(),
            boot.into(),
            top_core::dc::DiscSet::default(),
            top_host_api::clock::CivilTime::Y2000,
            INSTANCE,
            &top_core::work::Serial,
        )
        .unwrap();
        if blocks {
            core.set_play(true);
            core.set_native_blocks(Err("no executable memory".into()));
        }
        self.board("Dreamcast", core, top_session::DcSession::cut)
    }
}

/// An Atari 2600 with a light gun in the right jack.
fn light_gun(record: Record) -> Box<dyn Machine> {
    let config = a2600::Config {
        controllers: [Controller::Joystick, Controller::LightGun],
        ..a2600::Config::default()
    };
    let rom = vec![0xea; 4096];
    let core = A2600Session::new(A2600Settings::new(config), rom.into(), None, INSTANCE).unwrap();
    Box::new(Board {
        system: "Atari 2600",
        core: RefCell::new(core),
        clock: A2600Session::cut,
        record,
        gun: Some((1, [34, 210])),
        difficulty: |_| None,
    })
}

/// An Atari 7800 with a light gun in the left jack.
fn light_gun_7800(
    record: Record,
    difficulty: fn(&A7800Session) -> Option<[bool; 2]>,
) -> Box<dyn Machine> {
    let mut config = a7800::Config::default();
    config.cartridge.controllers[0] = cartridge::a7800::Controller::LightGun;
    Box::new(Board {
        system: "Atari 7800",
        core: RefCell::new(A7800Session::dma_fixture(config, INSTANCE).unwrap()),
        clock: A7800Session::cut,
        record,
        gun: Some((0, [16, 243])),
        difficulty,
    })
}

fn atari_2600(controllers: [Controller; 2]) -> A2600Session {
    let config = a2600::Config {
        controllers,
        ..a2600::Config::default()
    };
    let rom = vec![0xea; 4096];
    A2600Session::new(A2600Settings::new(config), rom.into(), None, INSTANCE).unwrap()
}

impl Opener for Host {
    fn open_libretro(&mut self, _: &Path, _: &LoadRequest) -> Result<Box<dyn Machine>> {
        Ok(Box::new(Hosted(self.0.clone())))
    }

    fn open(&mut self, request: &LoadRequest) -> Result<Box<dyn Machine>> {
        Ok(match request.system.as_deref().unwrap() {
            "mcd" => self.cd_board(MCD_PROGRAM),
            "mcd-edges" => self.cd_board(&super::mars::cd_edge_program(false)),
            "mcd-split" => self.cd_board(&split_program()),
            "a26" => {
                let mut blank = vec![2; 4096];
                blank[0xffc..0xffe].copy_from_slice(&0xf000_u16.to_le_bytes());
                let config = a2600::Config {
                    colour: false,
                    left_difficulty_a: false,
                    ..a2600::Config::default()
                };
                let core =
                    A2600Session::new(A2600Settings::new(config), blank.into(), None, INSTANCE)
                        .unwrap();
                self.board("Atari 2600", core, A2600Session::cut)
            }
            "a26-gun" => light_gun(self.0.clone()),
            "a78-gun" => light_gun_7800(self.0.clone(), |core| {
                Some(core.console_switches().difficulty_a)
            }),
            // Both switches at A, which is not what SWCHB of the fixture says.
            "a78-driven-pins" => light_gun_7800(self.0.clone(), |_| Some([true; 2])),
            "a78-no-switches" => light_gun_7800(self.0.clone(), |_| None),
            "a26-paddles" => self.atari_2600([Controller::Paddles, Controller::Joystick]),
            "a26-driving" => self.atari_2600([Controller::Driving; 2]),
            "a26-keypads" => self.atari_2600([Controller::Keypad; 2]),
            "supercharger" => self.board("Atari 2600", supercharger(), A2600Session::cut),
            "a52" => {
                let core = A5200Session::boot(
                    &cartridge::a5200::resolve(&[0; 4096], None).unwrap(),
                    a5200::Config::default(),
                    a5200::FirmwareRole::Testboot,
                    Some(&[0; 2048]),
                    A5200Seed::Default,
                    INSTANCE,
                )
                .unwrap();
                self.board("Atari 5200", core, A5200Session::cut)
            }
            "a8" => self.board("Atari XEGS", xegs(request)?, A8Session::cut),
            "dc" => self.dreamcast(false),
            "dc-blocks" => self.dreamcast(true),
            "psx" => self.board("PlayStation", playstation(), PsxSession::cut),
            "coleco" => {
                let mut core = ColecoSession::boot(
                    ColecoBoot {
                        config: coleco::Config::default(),
                        firmware: Some(vec![0; 8192].into()),
                        cartridge: coleco::Cartridge::Empty,
                    },
                    INSTANCE,
                )
                .unwrap();
                core.ports()
                    .set_device(1, top_session::coleco::COLECO_DRIVING)
                    .unwrap();
                self.board("ColecoVision", core, ColecoSession::cut)
            }
            "intv" => {
                let core = IntvSession::boot(
                    IntvBoot {
                        profile: intv::BoardProfile::default(),
                        firmware: intv::Firmware {
                            executive: vec![0; 4096].into(),
                            grom: vec![0; 2048].into(),
                            extension: None,
                            ecs_rom: None,
                        },
                        units: intv::Units::default(),
                    },
                    INSTANCE,
                )
                .unwrap();
                self.board("Intellivision", core, IntvSession::cut)
            }
            "odyssey2" => {
                let model = request
                    .options
                    .get(ODYSSEY2_MODEL_KEY)
                    .map_or(odyssey2::Model::Odyssey2, |value| {
                        MODELS.iter().find(|(_, key, _)| *key == value).unwrap().0
                    });
                let core = Odyssey2Session::boot(
                    Odyssey2Boot {
                        model,
                        firmware: Box::new([0; odyssey2::FIRMWARE_LEN]),
                        characters: odyssey2::CharacterRom([0; odyssey2::CHARACTER_ROM_LEN]),
                        voice: None,
                        cartridge: None,
                    },
                    INSTANCE,
                )
                .unwrap();
                self.board("Odyssey² / Videopac", core, Odyssey2Session::cut)
            }
            _ => unreachable!(),
        })
    }
}

pub(super) fn edge_server() -> Server {
    open("mcd-edges").0
}

fn open(system: &str) -> (Server, Record) {
    let record = Record::default();
    let mut server = Server::new(Box::new(Host(record.clone())));
    call(
        &mut server,
        "session.load_rom",
        json!({"system":system,"path":"-"}),
    )
    .unwrap();
    (server, record)
}

/// Issue #4941: without `fast_load` the loader waits for a tape signal, which
/// only a playing deck gives.
#[test]
fn a_supercharger_loader_leaves_its_wait_once_the_tape_plays() {
    let (mut server, _) = open("supercharger");
    let pc = |server: &mut Server| {
        call(server, "run.step", json!({})).unwrap()["pc"]
            .as_u64()
            .unwrap()
    };
    let mark = |server: &mut Server| {
        call(
            server,
            "cpu.read_memory",
            json!({"address":"0x81","length":1}),
        )
        .unwrap()["bytes"]
            .clone()
    };
    let run = |server: &mut Server, frames: u32| {
        call(server, "run.step_frames", json!({"frames": frames})).unwrap()["status"]["tape"]
            .clone()
    };

    let stopped = run(&mut server, 5);
    assert_eq!(stopped["playing"], false);
    assert_eq!(stopped["position"], 0);
    assert_eq!(stopped["loads"], 2);
    assert!((0xfa9f..0xfaa6).contains(&pc(&mut server)));
    assert_ne!(mark(&mut server), json!([0xa5]));

    call(&mut server, "media.tape", json!({"action":"play"})).unwrap();
    // The first second of the tape is silence.
    let playing = run(&mut server, 1);
    let position = playing["position"].as_u64().unwrap();
    assert!((1..playing["sample_rate"].as_u64().unwrap()).contains(&position));
    assert_eq!(playing["playing"], true);
    assert!((0xfa9f..0xfaa6).contains(&pc(&mut server)));
    run(&mut server, 65);
    assert_eq!(pc(&mut server), 0xfaaa);
    assert_eq!(mark(&mut server), json!([0xa5]));

    call(&mut server, "media.tape", json!({"action":"stop"})).unwrap();
    let held = run(&mut server, 1);
    assert_eq!(held["playing"], false);
    assert_eq!(run(&mut server, 5)["position"], held["position"]);
    call(&mut server, "media.tape", json!({"action":"cue","load":1})).unwrap();
    let cued = run(&mut server, 1);
    assert_eq!(cued["selected"], 1);
    assert!(cued["position"].as_u64() > held["position"].as_u64());
    call(&mut server, "media.tape", json!({"action":"rewind"})).unwrap();
    let rewound = run(&mut server, 1);
    assert_eq!(
        (&rewound["selected"], &rewound["position"]),
        (&json!(0), &json!(0))
    );
}

#[test]
fn deck_keys_are_checked_before_they_reach_the_machine() {
    let (mut server, _) = open("supercharger");
    for (arguments, want) in [
        (json!({"action":"eject"}), "play, stop, rewind or cue"),
        (json!({"action":"cue"}), "needs `load`"),
        (json!({"action":"cue","load":2}), "2 loads"),
        (json!({"action":"play","load":0}), "`cue` only"),
        (json!({}), "required"),
    ] {
        let error = call(&mut server, "media.tape", arguments).unwrap_err();
        assert!(error.contains(want), "{error}");
    }
    let (mut cartridge, _) = open("a26");
    let error = call(&mut cartridge, "media.tape", json!({"action":"play"})).unwrap_err();
    assert!(error.contains("no cassette deck"), "{error}");
    let status = call(&mut cartridge, "run.status", json!({})).unwrap();
    assert!(status.get("tape").is_none());
}

#[test]
fn dreamcast_pad_uses_the_declared_buttons_and_centres_the_stick() {
    let (mut server, record) = open("dc");
    call(
        &mut server,
        "input.set",
        json!({"buttons":["start", "right", "b", "l"]}),
    )
    .unwrap();
    let held = record.borrow().now.stick;
    assert_eq!(held.actions, 0x89);
    assert_eq!(held.axes[..4], [128, 128, 255, 0]);

    call(
        &mut server,
        "input.set",
        json!({"buttons":["a", "x", "y", "r"]}),
    )
    .unwrap();
    let changed = record.borrow().now.stick;
    assert_eq!(changed.actions, 0x302);
    assert_eq!(changed.axes[..4], [128, 128, 0, 255]);

    call(&mut server, "input.set", json!({"buttons":[]})).unwrap();
    let released = record.borrow().now.stick;
    assert_eq!(released.actions, 0);
    assert_eq!(released.axes[..4], [128, 128, 0, 0]);
    assert!(call(&mut server, "input.set", json!({"buttons":["select"]})).is_err());
    assert!(
        call(
            &mut server,
            "input.set",
            json!({"port":1,"buttons":["start"]})
        )
        .is_err()
    );
}

#[test]
fn playstation_pad_takes_the_retropad_names() {
    let (mut server, record) = open("psx");
    let names = [
        "b", "y", "select", "start", "up", "down", "left", "right", "a", "x", "l", "r", "l2", "r2",
    ];
    for (bit, name) in names.into_iter().enumerate() {
        call(&mut server, "input.set", json!({"buttons":[name]})).unwrap();
        assert_eq!(record.borrow().now.stick.actions, 1 << bit, "{name}");
    }
    call(
        &mut server,
        "input.tap",
        json!({"buttons":["start", "b"],"hold_frames":2,"wait_frames":1}),
    )
    .unwrap();
    let held: Vec<_> = record
        .borrow()
        .fields
        .iter()
        .map(|field| field.stick.actions)
        .collect();
    assert_eq!(held, [9, 9, 0]);

    call(
        &mut server,
        "input.set",
        json!({"port":1,"buttons":["start"]}),
    )
    .unwrap();
    for refused in [
        json!({"buttons":["l3"]}),
        json!({"port":2,"buttons":["start"]}),
    ] {
        assert!(call(&mut server, "input.set", refused).is_err());
    }
}

#[test]
fn atari_2600_paddles_take_knobs_and_directions() {
    let (mut server, record) = open("a26-paddles");
    let now = || {
        let stick = *record.borrow().sent.last().unwrap();
        (stick.axes[0], stick.axes[1], stick.actions)
    };
    let mut set = |input: serde_json::Value| call(&mut server, "input.set", input);

    // Until a call places them, the knobs are in the middle.
    set(json!({"buttons":["b"]})).unwrap();
    assert_eq!(now(), (32_768, 32_768, 1));
    set(json!({"buttons":["left", "down", "a"]})).unwrap();
    assert_eq!(now(), (65_535, 0, 0x100));

    let held = set(json!({"buttons":["b"],"knobs":[1000, 65_535]})).unwrap();
    assert_eq!(held["knobs"], json!([1000, 65_535]));
    assert_eq!(held["mask"], 1);
    assert_eq!(now(), (1000, 65_535, 1));
    // They stay there through a call without them, and after a direction.
    set(json!({"buttons":["right"]})).unwrap();
    assert_eq!(now(), (0, 65_535, 0));
    set(json!({"buttons":[]})).unwrap();
    assert_eq!(now(), (1000, 65_535, 0));

    for refused in [
        json!({"buttons":[],"knobs":[0]}),
        json!({"buttons":[],"knobs":[0, 65_536]}),
        json!({"port":1,"buttons":[],"knobs":[0, 0]}),
    ] {
        assert!(set(refused).is_err());
    }
    // The other jack has a joystick.
    set(json!({"port":1,"buttons":["left"]})).unwrap();
    record.borrow_mut().sent.clear();

    call(
        &mut server,
        "input.tap",
        json!({"buttons":["b"],"hold_frames":1,"wait_frames":1}),
    )
    .unwrap();
    let tapped: Vec<_> = record
        .borrow()
        .sent
        .iter()
        .map(|stick| (stick.axes[0], stick.actions))
        .collect();
    assert_eq!(tapped, [(1000, 1), (1000, 0)]);

    let (mut xegs, _) = open("a8");
    assert!(call(&mut xegs, "input.set", json!({"buttons":[],"knobs":[0, 0]})).is_err());
}

/// Issue #5364. `y` counts from the top of the picture, not of the field.
#[test]
fn atari_2600_light_gun_aims_at_a_pixel_of_the_picture() {
    let (mut server, record) = open("a26-gun");
    let mut set = |input: serde_json::Value| call(&mut server, "input.set", input);
    let last = || record.borrow().events.last().cloned();
    let sample = |x, y, offscreen, buttons| {
        let input = GunInput {
            x,
            y,
            offscreen,
            buttons,
        };
        Some(HostEventKind::Gun {
            port: 1,
            secondary: false,
            input,
        })
    };

    let held = set(json!({"port":1,"buttons":["b"],"axes":{"x":80,"y":96}})).unwrap();
    assert_eq!(held["axes"], json!({"x":80,"y":96}));
    assert_eq!(held["buttons"], json!(["b"]));
    assert_eq!(last(), sample(80, 130, false, 1));
    for refused in [
        json!({"x":160,"y":0}),
        json!({"x":0,"y":210}),
        json!({"x":0}),
        json!({"x":0,"y":0,"z":0}),
    ] {
        assert!(set(json!({"port":1,"axes":refused})).is_err());
    }
    assert!(set(json!({"port":1,"buttons":["left"]})).is_err());
    assert_eq!(last(), sample(80, 130, false, 1));
    set(json!({"port":1,"axes":{"x":0,"y":0}})).unwrap();
    assert_eq!(last(), sample(0, 34, false, 0));
    // Without a place the gun points away from the screen.
    set(json!({"port":1,"buttons":["b"]})).unwrap();
    assert_eq!(last(), sample(0, 0, true, 1));
    // The stick in the other jack has no place.
    assert!(set(json!({"port":0,"axes":{"x":0,"y":0}})).is_err());
}

/// The 7800 takes the places of the 2600: 160 columns, also for a MARIA picture.
#[test]
fn atari_7800_light_gun_aims_at_a_pixel_of_the_picture() {
    let (mut server, record) = open("a78-gun");
    let mut set = |input: serde_json::Value| call(&mut server, "input.set", input);
    let last = || record.borrow().events.last().cloned();
    let sample = |x, y, offscreen, buttons| {
        let input = GunInput {
            x,
            y,
            offscreen,
            buttons,
        };
        Some(HostEventKind::Gun {
            port: 0,
            secondary: false,
            input,
        })
    };

    set(json!({"buttons":["b"],"axes":{"x":159,"y":242}})).unwrap();
    assert_eq!(last(), sample(159, 258, false, 1));
    for refused in [json!({"x":160,"y":0}), json!({"x":0,"y":243})] {
        assert!(set(json!({"axes":refused})).is_err());
    }
    assert!(set(json!({"buttons":["left"]})).is_err());
    assert_eq!(last(), sample(159, 258, false, 1));
    set(json!({"buttons":["b"]})).unwrap();
    assert_eq!(last(), sample(0, 0, true, 1));
}

/// A libretro core that declares 160 x 200 pixels and shows 320 x 200.
struct Hosted(Record);

impl Machine for Hosted {
    fn info(&self) -> MachineInfo {
        MachineInfo {
            system: "libretro".into(),
            game: "fixture".into(),
        }
    }
    fn cut(&self) -> Time {
        Time {
            domain: DomainId::Md,
            edge: self.0.borrow().fields.len() as u64,
        }
    }
    fn av_info(&self) -> Option<AvSummary> {
        Some(AvSummary {
            width: 160,
            height: 200,
            ..AvSummary::default()
        })
    }
    fn input(&mut self, event: HostEvent) -> Result<()> {
        self.0.borrow_mut().events.push(event.kind);
        Ok(())
    }
    fn probe(&mut self, _: ProbeOperation) -> Result<()> {
        Err(ToolError::new("A hosted core has no debugger."))
    }
    fn run_field(&mut self) -> Result<Option<StopReason>> {
        self.0.borrow_mut().fields.push(Sample::default());
        Ok(None)
    }
    fn picture(&mut self) -> Result<Picture> {
        if self.0.borrow().fields.is_empty() {
            return Err(ToolError::new("No picture yet."));
        }
        Ok(Picture {
            width: 320,
            height: 200,
            rgb: vec![0; 320 * 200 * 3],
        })
    }
    fn save_state(&mut self) -> Result<Vec<u8>> {
        Ok(Vec::new())
    }
    fn load_state(&mut self, _: Vec<u8>) -> Result<()> {
        Ok(())
    }
}

/// Issue #5400. The host scales the gun by the size that the core declares.
#[test]
fn libretro_light_gun_aims_at_a_pixel_of_the_picture() {
    let record = Record::default();
    let mut server = Server::new(Box::new(Host(record.clone())));
    let mut tool = |name: &str, input: serde_json::Value| call(&mut server, name, input);
    let taken = || std::mem::take(&mut record.borrow_mut().events);
    let pad = |port, buttons| HostEventKind::Pad { port, buttons };
    let gun = |aim: Option<[u16; 2]>, buttons| {
        let [x, y] = aim.unwrap_or_default();
        HostEventKind::Gun {
            port: 1,
            secondary: false,
            input: GunInput {
                x,
                y,
                offscreen: aim.is_none(),
                buttons,
            },
        }
    };
    let open = json!({"system":"libretro","core":"demo","rom":"-"});
    tool("session.open", open).unwrap();

    // A port without `axes` is a pad.
    tool("input.set", json!({"port":1,"buttons":["b"]})).unwrap();
    assert_eq!(taken(), [pad(1, 1)]);
    tool("state.save", json!({"slot":"pad"})).unwrap();
    // Before the first picture, the limits are what the core declares.
    let refused = tool("input.set", json!({"port":1,"axes":{"x":160,"y":0}})).unwrap_err();
    assert!(refused.contains("x (0 through 159)"), "{refused}");
    tool("run.step_frames", json!({"frames":1})).unwrap();
    for refused in [
        json!({"x":320,"y":0}),
        json!({"x":0,"y":200}),
        json!({"x":0}),
    ] {
        let error = tool("input.set", json!({"port":1,"axes":refused})).unwrap_err();
        assert!(
            error.contains("x (0 through 319) and y (0 through 199)"),
            "{error}"
        );
    }
    assert!(taken().is_empty());

    let aimed = json!({"port":1,"buttons":["b"],"axes":{"x":319,"y":96}});
    let held = tool("input.set", aimed).unwrap();
    assert_eq!(held["axes"], json!({"x":319,"y":96}));
    assert_eq!(taken(), [pad(1, 0), gun(Some([159, 96]), 1)]);
    tool("input.set", json!({"port":1,"axes":{"x":80,"y":0}})).unwrap();
    assert_eq!(taken(), [pad(1, 0), gun(Some([40, 0]), 0)]);
    // Without a place the gun points away from the screen, also from a slot.
    tool("input.set", json!({"port":1,"buttons":["b","start"]})).unwrap();
    assert_eq!(taken(), [pad(1, 8), gun(None, 1)]);
    tool("state.load", json!({"slot":"pad"})).unwrap();
    assert_eq!(taken(), [pad(1, 0), gun(None, 1)]);
    tool("input.set", json!({"port":0,"buttons":["b"]})).unwrap();
    assert_eq!(taken(), [pad(0, 1)]);
}

/// Issues #5363 and #5388. The first step is there at once, and then one comes
/// every four fields.
#[test]
fn atari_2600_driving_controllers_turn_while_a_direction_is_held() {
    for port in [0, 1] {
        let (mut server, record) = open("a26-driving");
        let mut tool = |name: &str, input: serde_json::Value| call(&mut server, name, input);
        let taken = || std::mem::take(&mut record.borrow_mut().events);
        let wheel = |steps, fire| HostEventKind::AtariDriving { port, steps, fire };

        // Two calls at one cut do not turn it.
        for _ in 0..2 {
            let held = json!({"port":port,"buttons":["right","b"]});
            tool("input.set", held).unwrap();
        }
        assert_eq!(taken(), [wheel(1, true), wheel(0, true)]);
        tool("run.step_frames", json!({"frames":3})).unwrap();
        assert!(taken().is_empty());
        tool("run.step_frames", json!({"frames":1})).unwrap();
        assert_eq!(taken(), [wheel(1, true)]);
        // A slot has the rhythm of what is held: to load it makes no step.
        tool("run.step_frames", json!({"frames":2})).unwrap();
        tool("state.save", json!({"slot":"held"})).unwrap();
        for _ in 0..2 {
            tool("state.load", json!({"slot":"held"})).unwrap();
            assert_eq!(taken(), [wheel(0, true)]);
            tool("run.step_frames", json!({"frames":1})).unwrap();
            assert!(taken().is_empty());
            tool("run.step_frames", json!({"frames":1})).unwrap();
            assert_eq!(taken(), [wheel(1, true)]);
        }
        // A release and a new press step at once.
        tool("input.set", json!({"port":port,"buttons":[]})).unwrap();
        tool("run.step_frames", json!({"frames":1})).unwrap();
        tool("input.set", json!({"port":port,"buttons":["right"]})).unwrap();
        assert_eq!(taken(), [wheel(0, false), wheel(1, false)]);
        let left = json!({"port":port,"buttons":["left"],"hold_frames":2,"wait_frames":2});
        tool("input.tap", left).unwrap();
        assert_eq!(taken(), [wheel(-1, false), wheel(0, false)]);
        // The keys of a keypad are not on this device.
        assert!(tool("input.set", json!({"port":port,"buttons":["5"]})).is_err());
    }
}

/// Issue #5363.
#[test]
fn atari_2600_keypads_take_their_twelve_keys() {
    let keys = ["1", "2", "3", "4", "5", "6", "7", "8", "9", "*", "0", "#"];
    for port in [0, 1] {
        let (mut server, record) = open("a26-keypads");
        let mut tool = |name: &str, input: serde_json::Value| call(&mut server, name, input);
        let last = || record.borrow().events.last().cloned();
        let rows = |rows| Some(HostEventKind::AtariKeypad { port, rows });

        for (place, key) in keys.into_iter().enumerate() {
            let held = tool("input.set", json!({"port":port,"buttons":[key]})).unwrap();
            assert_eq!(held["buttons"], json!([key]));
            assert_eq!(held["mask"], 0);
            let mut down = [0; 4];
            down[place / 3] = 1 << (place % 3);
            assert_eq!(last(), rows(down), "{key}");
        }
        tool("input.key", json!({"port":port,"key":"1"})).unwrap();
        assert_eq!(last(), rows([1, 0, 0, 4]));
        tool(
            "input.key",
            json!({"port":port,"key":"hash","pressed":false}),
        )
        .unwrap();
        assert_eq!(last(), rows([1, 0, 0, 0]));
        for refused in [json!(["b"]), json!(["5", "b"]), json!(["12"])] {
            let refused = json!({"port":port,"buttons":refused});
            assert!(tool("input.set", refused).is_err());
        }
        tool("input.set", json!({"port":port,"buttons":[]})).unwrap();
        assert_eq!(last(), rows([0; 4]));
    }
    // A joystick has no keys.
    let (mut server, _) = open("a26");
    assert!(call(&mut server, "input.key", json!({"key":"1"})).is_err());
}

#[test]
fn status_says_how_a_dreamcast_runs_host_code() {
    let (mut exact, _) = open("dc");
    let status = call(&mut exact, "run.status", json!({})).unwrap();
    assert!(status.get("host_code").is_none());

    let (mut blocks, _) = open("dc-blocks");
    call(&mut blocks, "run.step_frames", json!({"frames": 1})).unwrap();
    let status = call(&mut blocks, "run.status", json!({})).unwrap();
    let view = &status["host_code"];
    assert_eq!(view["state"], "refused");
    assert_eq!(view["reason"], "no executable memory");
    assert_eq!(view["runs"], 0);
    assert!(view["block_instructions"].is_u64());
}

// Write work RAM and upper 2M Word RAM, then read the latter through a mirror.
const MCD_PROGRAM: &[u16] = &[
    0x33fc, 0x1234, 0x00ff, 0x0100, 0x33fc, 0x5678, 0x0022, 4, 0x3039, 0x0026, 4, 0x4e72, 0x2700,
];

fn split_program() -> Vec<u16> {
    // Execute RTS in 2M to supply a flat window for the same CPU and store.
    let mut code = vec![
        0x33fc, 0x4e75, 0x0020, 0x0080, 0x4eb9, 0x0020, 0x0080, // 2M RTS
        0x33fc, 0x303c, 0x0020, 0x0200, // bank 0: MOVE.W #$1234,D0
        0x33fc, 0xbeef, 0x0020, 0x0202, // bank 1: wrong extension
        0x33fc, 0x1234, 0x0020, 0x0204, // bank 0: real extension
        0x33fc, 0x4e75, 0x0020, 0x0208, // bank 0: RTS
    ];
    // Upload Sub reset vectors and switch to split mode with Main on bank 0.
    let sub = [0x13fc, 4, 0x00ff, 0x8003, 0x11fc, 1, 0x800f, 0x4e72, 0x2700];
    let upload = (0u16..)
        .step_by(2)
        .zip([7, 0xfff0, 0, 0x0100])
        .chain((0x100u16..).step_by(2).zip(sub));
    for (offset, word) in upload {
        code.extend([0x33fc, word, 2, offset]);
    }
    code.extend([
        0x13fc, 1, 0x00a1, 0x2001, // release Sub
        0x4a39, 0x00a1, 0x200f, 0x67f8, // wait for Sub
        0x4eb9, 0x0020, 0x0100, // JSR into packed Word RAM
        0x4e72, 0x2700,
    ]);
    code
}

fn mega_cd(program: &[u16]) -> top_session::NativeSession<top_core::MdCd> {
    use top_core::{
        Board as MdBoard, CdBios, CdBiosStatus, CdModel, CdRegion, MdOptions, Mode2Config, System,
        WordRamProfile,
    };
    let mut bios = vec![0; top_core::CD_BIOS_LEN];
    bios[..8].copy_from_slice(&[0, 0xff, 0xff, 0xf0, 0, 0, 2, 0]);
    bios[0x70..0x72].fill(0xff);
    for (bytes, word) in bios[0x200..].chunks_exact_mut(2).zip(program) {
        bytes.copy_from_slice(&word.to_be_bytes());
    }
    let system = System::power_on_mode2(
        Mode2Config {
            board: MdBoard::EARLY_NTSC,
            options: MdOptions::default(),
            bios: CdBios::new(
                bios.into_boxed_slice(),
                CdRegion::Usa,
                CdModel::Model1,
                CdBiosStatus::Candidate,
            )
            .unwrap(),
            phase: 0,
            drive_phase: 0,
            strict: false,
            word: WordRamProfile::default(),
        },
        Box::default(),
        INSTANCE,
    )
    .unwrap();
    top_session::NativeSession::new_no_disc(system).unwrap()
}

#[test]
fn mega_cd_exports_the_same_physical_cut_after_stop_and_resume() {
    let (mut server, _) = open("mcd");
    call(&mut server, "cdl.start", json!({})).unwrap();
    call(&mut server, "run.step_frames", json!({"frames": 1})).unwrap();
    let live = call(&mut server, "cdl.get", json!({"version": 2})).unwrap();
    assert_eq!(live["snapshot"]["producers"].as_array().unwrap().len(), 5);
    let writer = call(
        &mut server,
        "memory.last_writer",
        json!({
            "memory": "Word RAM (physical)", "address": "0x20005"
        }),
    )
    .unwrap();
    assert_eq!(writer["source"], "Main 68000");
    assert_eq!(writer["pc"], 0x208);
    assert_eq!(writer["value"], 0x78);
    let high = &writer["nibbles"][0];
    assert_eq!(high, &writer["nibbles"][1]);
    assert_eq!(high["mode"], "2M");
    assert_eq!(high["view"], "linear");
    assert_eq!(high["logical"], 0x22_0005);
    assert_eq!(high["physical"], 0x2_0005);
    let ranges = live["ranges"].as_array().unwrap();
    for (store, kind, start) in [
        (9, "opcode", "512"),
        (3, "write", "256"),
        (14, "write", "131076"),
        (14, "read", "131076"),
    ] {
        assert!(ranges.iter().any(|row| row["location"]["store"] == store
            && row["location"]["start"] == start
            && row["kind"] == kind));
    }
    call(&mut server, "cdl.stop", json!({})).unwrap();
    call(&mut server, "run.step_frames", json!({"frames": 1})).unwrap();
    assert_eq!(
        call(&mut server, "cdl.export", json!({"version": 2})).unwrap(),
        live
    );
    let graph = call(&mut server, "disasm.export", json!({"version": 2})).unwrap();
    assert_eq!(graph["snapshot"], live["snapshot"]);
    assert!(!graph["regions"].as_array().unwrap().is_empty());
}

#[test]
fn mega_cd_split_opcodes_cannot_borrow_a_linear_word_ram_window() {
    let (mut server, _) = open("mcd-split");
    call(&mut server, "cdl.start", json!({})).unwrap();
    call(&mut server, "run.step_frames", json!({"frames": 1})).unwrap();
    call(&mut server, "cdl.stop", json!({})).unwrap();
    let args = json!({"version": 2, "filter": {"producer": 1, "store": 14}});
    let cdl = call(&mut server, "cdl.get", args.clone()).unwrap();
    let ranges = cdl["ranges"].as_array().unwrap();
    for (kind, start) in [
        ("opcode", "512"),
        ("operand", "513"),
        ("operand", "516"),
        ("operand", "517"),
    ] {
        assert!(ranges.iter().any(|row| row["kind"] == kind
            && row["location"]["start"] == start
            && row["location"].get("logical").is_none()));
    }
    let summary = call(&mut server, "disasm.analyze", args.clone()).unwrap();
    assert_eq!(summary["stats"]["instructions_decoded"], 1);
    assert!(
        summary["losses"]
            .as_array()
            .unwrap()
            .iter()
            .any(|loss| loss["reason"] == "unsupported"
                && loss["unit"] == "region"
                && loss["count"] == "2")
    );
    let graph = call(&mut server, "disasm.export", args).unwrap();
    let regions = graph["regions"].as_array().unwrap();
    for (start, text) in [("128", "RTS"), ("512", "303c"), ("516", "1234")] {
        assert!(regions.iter().any(|row| row["kind"] == "code"
            && row["location"]["start"] == start
            && row["text"] == text));
    }
}

#[test]
fn atari_2600_dasm_export_keeps_source_dialect_live_and_after_cdl_stop() {
    let (mut server, _) = open("a26");
    call(&mut server, "cdl.start", json!({})).unwrap();
    call(&mut server, "run.step_frames", json!({"frames": 1})).unwrap();
    let live = call(&mut server, "disasm.export", json!({"format": "asm"})).unwrap();
    assert_eq!(live["dialect"], "source");
    assert!(live["listing"].as_str().unwrap().contains("processor 6502"));
    call(&mut server, "cdl.stop", json!({})).unwrap();
    let stopped = call(&mut server, "disasm.export", json!({"format": "asm"})).unwrap();
    assert_eq!(live, stopped);
}

#[test]
fn directional_samples_reach_real_controllers_and_report_the_board_clock() {
    for (system, clock) in [
        ("a52", "Atari5200"),
        ("a8", "Atari8Bit"),
        ("coleco", "Coleco"),
        ("intv", "Intv"),
    ] {
        let (mut server, record) = open(system);
        let status = call(&mut server, "run.status", json!({})).unwrap();
        assert_eq!(status["clock_domain"], clock);
        for buttons in [json!({"up":true}), json!(["up"])] {
            call(
                &mut server,
                "input.set",
                json!({"port":0,"buttons":buttons}),
            )
            .unwrap();
            let stick = record.borrow().now.stick;
            match system {
                "a52" => assert_eq!(&stick.axes[..2], &[128, 0]),
                "intv" => assert_eq!(&stick.axes[..2], &[0, -127]),
                _ => assert_eq!(stick.actions, 1 << 4),
            }
        }
        call(&mut server, "input.set", json!({"buttons":[]})).unwrap();
        let stick = record.borrow().now.stick;
        assert_eq!(stick.actions, 0);
        assert_eq!(stick.axes[1], if system == "a52" { 128 } else { 0 });
        assert!(
            call(
                &mut server,
                "input.set",
                json!({"buttons":["up"],"port":99})
            )
            .is_err()
        );
    }
}

#[test]
fn keypad_contacts_and_fire_buttons_are_independent() {
    for system in ["a52", "coleco", "intv"] {
        let (mut server, record) = open(system);
        let (buttons, expected) = match system {
            "a52" => (
                json!([
                    "fire",
                    "upper-fire",
                    "*",
                    "#",
                    "0",
                    "start",
                    "pause",
                    "reset"
                ]),
                0x7888,
            ),
            "coleco" => (json!(["fire", "right-fire", "*", "#", "0"]), 0xc01),
            _ => (
                json!(["top", "bottom-left", "bottom-right", "clear", "enter", "0"]),
                0xe00,
            ),
        };
        call(&mut server, "input.set", json!({"buttons":buttons})).unwrap();
        let now = record.borrow().now;
        assert_eq!(
            now.stick.actions,
            if system == "intv" { 0x103 } else { 0x101 }
        );
        assert_eq!(now.keys.0[0], expected, "{system}");
        for digit in 0..=9 {
            call(
                &mut server,
                "input.set",
                json!({"buttons":[digit.to_string()]}),
            )
            .unwrap();
            assert_eq!(record.borrow().now.keys.0[0].count_ones(), 1);
        }
        call(&mut server, "input.set", json!({"buttons":[]})).unwrap();
        assert_eq!(record.borrow().now.keys, KeySet::EMPTY);
    }
}

#[test]
fn coleco_driving_pedal_does_not_require_a_keypad() {
    let (mut server, _) = open("coleco");
    let pedal = json!({"port":1,"buttons":["fire"]});
    call(&mut server, "input.set", pedal).unwrap();
    assert!(call(&mut server, "input.key", json!({"port":1,"key":"1"})).is_err());
    let held = call(&mut server, "input.get", json!({})).unwrap();
    assert_eq!(held["pads"][0]["mask"], 1);
    call(&mut server, "input.set", json!({"port":1,"buttons":[]})).unwrap();
}

#[test]
fn disc_reaches_every_sector_and_accepts_diagonals() {
    let (mut server, record) = open("intv");
    for (direction, axes) in [
        "n", "nne", "ne", "ene", "e", "ese", "se", "sse", "s", "ssw", "sw", "wsw", "w", "wnw",
        "nw", "nnw",
    ]
    .into_iter()
    .zip(top_session::intv::DISC_POSITIONS)
    {
        call(&mut server, "input.set", json!({"buttons":[direction]})).unwrap();
        assert_eq!(record.borrow().now.stick.axes[..2], axes);
    }
    call(&mut server, "input.set", json!({"buttons":["up","right"]})).unwrap();
    assert_eq!(record.borrow().now.stick.axes[..2], [90, -90]);
    assert!(call(&mut server, "input.set", json!({"buttons":["nne","sw"]})).is_err());
}

#[test]
fn swchb_goes_low_during_each_pulse_then_releases_without_changing_latches() {
    let (mut server, record) = open("a26");
    assert_eq!(
        call(&mut server, "run.status", json!({})).unwrap()["clock_domain"],
        "Atari2600"
    );
    for (action, count) in [("reset", 1), ("select", 2)] {
        let out = call(
            &mut server,
            "input.console",
            json!({"action":action,"step_frames":count}),
        )
        .unwrap();
        assert_eq!(out["frames"], count);
        call(&mut server, "run.step_frames", json!({"frames":1})).unwrap();
    }
    let pins: Vec<_> = record
        .borrow()
        .fields
        .iter()
        .map(|s| s.switches & 0xcb)
        .collect();
    assert_eq!(pins, [0x82, 0x83, 0x81, 0x81, 0x83]);
}

#[test]
fn atari_2600_difficulty_switches_stay_where_they_are_put() {
    let (mut server, record) = open("a26");
    for action in [
        "left_difficulty_a",
        "right_difficulty_b",
        "reset",
        "left_difficulty_b",
        "right_difficulty_a",
    ] {
        call(&mut server, "input.console", json!({"action":action})).unwrap();
    }
    call(&mut server, "run.step_frames", json!({"frames":1})).unwrap();
    let pins: Vec<_> = record
        .borrow()
        .fields
        .iter()
        .map(|s| s.switches & 0xcb)
        .collect();
    assert_eq!(pins, [0xc3, 0x43, 0x42, 0x03, 0x83, 0x83]);
}

#[test]
fn atari_7800_switches_pulse_or_stay_and_pause_stays_apart() {
    let (mut server, record) = open("a78-gun");
    for action in [
        "left_difficulty_a",
        "right_difficulty_b",
        "reset",
        "pause",
        "select",
        "left_difficulty_b",
        "right_difficulty_a",
        "game_reset",
    ] {
        call(&mut server, "input.console", json!({"action":action})).unwrap();
    }
    call(&mut server, "run.step_frames", json!({"frames":1})).unwrap();
    let pins: Vec<_> = record
        .borrow()
        .fields
        .iter()
        .map(|s| s.switches & 0xcb)
        .collect();
    assert_eq!(pins, [0x4b, 0x4b, 0x4a, 0x43, 0x49, 0x0b, 0x8b, 0x8a, 0x8b]);
    assert!(call(&mut server, "input.console", json!({"action":"option"})).is_err());
}

#[test]
fn atari_7800_switches_come_from_the_console_and_pause_needs_none() {
    let (mut server, record) = open("a78-driven-pins");
    call(&mut server, "input.console", json!({"action":"reset"})).unwrap();
    let level = |reset| HostEventKind::AtariSwitches {
        reset,
        select: false,
        color: true,
        difficulty_a: [true; 2],
    };
    assert_eq!(record.borrow().events, [level(true), level(false)]);

    let (mut server, record) = open("a78-no-switches");
    assert!(call(&mut server, "input.console", json!({"action":"reset"})).is_err());
    call(&mut server, "input.console", json!({"action":"pause"})).unwrap();
    let pause = |pressed| HostEventKind::AtariPause { pressed };
    assert_eq!(record.borrow().events, [pause(true), pause(false)]);
}

#[test]
fn cx52_pulses_restore_the_held_controller() {
    let (mut server, record) = open("a52");
    call(
        &mut server,
        "input.set",
        json!({"buttons":["up","fire","1"]}),
    )
    .unwrap();
    for (action, bit) in [("start", 3), ("pause", 7), ("reset", 11)] {
        call(
            &mut server,
            "input.console",
            json!({"action":action,"step_frames":1}),
        )
        .unwrap();
        let sample = *record.borrow().fields.last().unwrap();
        assert_eq!(sample.keys.0[0], 1 | (1 << bit));
        assert_eq!(sample.stick.axes[..2], [128, 0]);
        assert_eq!(sample.stick.actions, 1);
        assert_eq!(record.borrow().now.keys.0[0], 1);
    }
}

#[test]
fn xegs_joystick_and_active_low_console_keys_work_together() {
    let (mut server, record) = open("a8");
    // Let the power-on Option contact release before driving the panel.
    call(&mut server, "run.step_frames", json!({"frames":10})).unwrap();
    call(
        &mut server,
        "input.set",
        json!({"buttons":["left","fire","option"]}),
    )
    .unwrap();
    assert_eq!(record.borrow().now.stick.actions, 0x41);
    for (action, bits) in [("start", 2), ("select", 1)] {
        call(
            &mut server,
            "input.console",
            json!({"action":action,"step_frames":1}),
        )
        .unwrap();
        assert_eq!(record.borrow().fields.last().unwrap().switches & 7, bits);
        assert_eq!(record.borrow().now.switches & 7, 3);
    }
    call(&mut server, "input.set", json!({"buttons":[]})).unwrap();
    assert_eq!(record.borrow().now.switches & 7, 7);
    call(&mut server, "input.console", json!({"action":"option"})).unwrap();
    assert_eq!(record.borrow().fields.last().unwrap().switches & 7, 3);
    assert_eq!(record.borrow().now.switches & 7, 7);
    call(&mut server, "input.console", json!({"action":"reset"})).unwrap();
    assert!(record.borrow().fields.last().unwrap().reset);
    assert!(!record.borrow().now.reset);
    assert!(call(&mut server, "input.set", json!({"port":1,"buttons":["up"]})).is_err());
}

#[test]
fn zero_frames_is_only_valid_for_cabinet_commands() {
    let mut cabinet = Server::new(Box::new(super::CompareOpener));
    call(&mut cabinet, "session.load_rom", json!({"path":"ng"})).unwrap();
    let coin = call(
        &mut cabinet,
        "input.console",
        json!({"action":"coin1","step_frames":0}),
    )
    .unwrap();
    assert_eq!(coin["frames"], 0);
    let (mut server, record) = open("a26");
    assert!(
        call(
            &mut server,
            "input.console",
            json!({"action":"reset","step_frames":0})
        )
        .is_err()
    );
    assert!(record.borrow().fields.is_empty());
}

#[test]
fn unhandled_console_actions_never_step_or_report_acceptance() {
    for system in ["a26", "a52", "a8", "coleco", "intv", "odyssey2"] {
        let (mut server, record) = open(system);
        let action = if system == "a8" { "pause" } else { "option" };
        assert!(call(&mut server, "input.console", json!({"action":action})).is_err());
        assert!(record.borrow().fields.is_empty());
    }
    let mut server = super::open();
    assert!(call(&mut server, "input.console", json!({"action":"reset"})).is_err());
    assert_eq!(
        call(&mut server, "run.status", json!({})).unwrap()["clock_domain"],
        "Md"
    );
}

#[test]
fn videopac_model_rate_and_real_keyboard_matrix() {
    let (mut server, record) = open("odyssey2");
    let ntsc = call(&mut server, "session.info", json!({})).unwrap();
    assert!(ntsc["av"]["fps"].as_f64().unwrap() > 59.0);
    for model in ["g7000", "pal"] {
        let loaded = call(
            &mut server,
            "session.load_rom",
            json!({
                "system":"odyssey2","path":"-","options":{"odyssey2.model":model}
            }),
        )
        .unwrap();
        assert_eq!(loaded["av"]["fps"], json!(49.7015));
        let options = call(&mut server, "session.options", json!({})).unwrap();
        let row = options["options"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["key"] == "odyssey2.model")
            .unwrap();
        assert_eq!(row["current"], "g7000");
        assert_eq!(row["default"], "odyssey2");
        assert_eq!(row["takes_effect_on_load"], true);
        assert!(row["values"].as_array().unwrap().contains(&json!("g7000")));
    }
    for digit in 0..=9 {
        call(
            &mut server,
            "input.set",
            json!({"buttons":[digit.to_string()]}),
        )
        .unwrap();
        assert_eq!(record.borrow().now.keys, KeySet::EMPTY.with(digit));
    }
    call(&mut server, "input.key", json!({"key":"ENTER"})).unwrap();
    assert_eq!(record.borrow().now.keys, KeySet::EMPTY.with(9).with(47));
    call(&mut server, "input.key", json!({"key":"9","pressed":false})).unwrap();
    assert_eq!(record.borrow().now.keys, KeySet::EMPTY.with(47));
    call(&mut server, "input.set", json!({"buttons":[]})).unwrap();
    assert_eq!(record.borrow().now.keys, KeySet::EMPTY);
    assert!(
        call(
            &mut server,
            "session.load_rom",
            json!({
                "system":"odyssey2","path":"-","options":{"odyssey2.model":"unknown"}
            })
        )
        .is_err()
    );
}

#[test]
fn xegs_loads_a_nested_zip_cartridge_and_refuses_a_broken_archive() {
    let mut server = Server::new(Box::new(Host(Record::default())));
    let path = std::env::temp_dir().join(format!("top-mcp-xegs-{}.zip", std::process::id()));
    let archive = top_content::jag_host::encode(&[
        ("note.txt".into(), vec![0; 7]),
        ("folder/game.rom".into(), vec![0x5a; 8192]),
    ])
    .unwrap();
    let args = json!({"system":"a8","path":path,"a8":{"cart_type":1}});
    fs::write(&path, &archive).unwrap();
    let loaded = call(&mut server, "session.load_rom", args.clone());
    fs::write(&path, &archive[..10]).unwrap();
    let broken = call(&mut server, "session.load_rom", args);
    fs::remove_file(path).unwrap();
    assert_eq!(loaded.unwrap()["system"], "Atari XEGS");
    assert!(broken.is_err());
}

#[test]
fn observed_split_word_ram_call_keeps_its_physical_destination() {
    let (mut server, _) = open("mcd-split");
    call(&mut server, "disasm.start", json!({"edges":true})).unwrap();
    call(&mut server, "run.step_frames", json!({"frames":1})).unwrap();
    let graph = call(
        &mut server,
        "disasm.export",
        json!({"version":2,"limit":1024,"filter":{"evidence":"observed"}}),
    )
    .unwrap();
    let target = graph["regions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|region| {
            let location = &region["location"];
            location["producer"] == 1
                && location["store"] == 14
                && location["start"] == "512"
                && location.get("logical").is_none()
                && region["kind"] == "code"
        })
        .unwrap();
    assert!(
        graph["xrefs"]
            .as_array()
            .unwrap()
            .iter()
            .any(|link| link["kind"] == "call" && link["to"]["region"] == target["id"])
    );
}

#[test]
fn cd_vector_tables_and_gate_array_are_cpu_specific() {
    let (mut server, _) = open("mcd");
    let cpus = [
        ("m68k", "MAIN_VECTOR_RESET_PC", "Bios"),
        ("mcd-m68k", "SUB_VECTOR_RESET_PC", "Program"),
    ];
    for (cpu, vector, name) in cpus {
        let args = json!({"cpu":cpu,"address":4,"md_annotations":true});
        let slot = call(&mut server, "symbols.scope", args).unwrap();
        assert_eq!(slot["annotations"][0]["name"], vector);
        let load =
            json!({"cpu":cpu,"scope":slot["scope"],"format":"map","input":format!("4 {name}")});
        call(&mut server, "symbols.load", load).unwrap();
    }
    for (cpu, _, name) in cpus {
        let args = json!({"cpu":cpu,"address":4,"md_annotations":true});
        let slot = call(&mut server, "symbols.scope", args).unwrap();
        assert_eq!(slot["annotations"][0]["name"], name);
        let args = json!({"cpu":cpu,"address":0xff_8006,"md_annotations":true});
        let port = call(&mut server, "symbols.scope", args).unwrap();
        if cpu == "m68k" {
            assert_eq!(port["annotations"], json!([]));
        } else {
            assert_eq!(port["annotations"][0]["name"], "MCD_CDC_DATA");
        }
    }
}

#[test]
fn program_symbols_stay_with_the_chosen_cd_processor() {
    let (mut server, _) = open("mcd");
    let listing =
        "Symbol Table (* = unused):\n\nMainStart : 4 C | WordRam : 200000 C |\n\n2 symbols\n";
    let imports = [
        ("m68k", "as_lst", listing, "MainStart"),
        ("mcd-m68k", "convsym_log", "4: SubStart", "SubStart"),
    ];
    for (cpu, format, input, _) in imports {
        let args = json!({"cpu":cpu,"address":4});
        let found = call(&mut server, "symbols.scope", args).unwrap();
        let load = json!({"cpu":cpu,"scope":found["scope"],"format":format,"input":input});
        let result = call(&mut server, "symbols.load", load.clone()).unwrap();
        assert_eq!(result["loaded"], 1);
        let mut other = load;
        other["cpu"] = if cpu == "m68k" { "mcd-m68k" } else { "m68k" }.into();
        assert!(call(&mut server, "symbols.load", other).is_err());
    }
    for (cpu, _, _, name) in imports {
        let args = json!({"cpu":cpu,"address":4,"md_annotations":true});
        let found = call(&mut server, "symbols.scope", args).unwrap();
        assert_eq!(found["annotations"][0]["name"], name);
    }
}
