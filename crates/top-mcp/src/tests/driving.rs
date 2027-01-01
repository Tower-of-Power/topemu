// SPDX-License-Identifier: MPL-2.0
//! `input.*` on machines that take samples of a declared device, against a
//! panel that holds the last sample as the real one does.

use std::{cell::RefCell, rc::Rc};

use serde_json::json;
use top_host_api::{
    DeviceControls, DeviceInput, DevicePath, DomainId, HostEvent, HostEventKind, StopReason, Time,
    controls::{Axis, ControlKind, ControlSpec, Hint, Rest},
};
use top_session::arcade::devices::{ARCADE_P1, DRIVING};

use super::call;
use crate::{
    LoadRequest, Machine, MachineInfo, Opener, Picture, ProbeOperation, Result, Server, ToolError,
};

#[derive(Default)]
struct Panel {
    held: DeviceInput,
    /// The `RetroPad` buttons of every pad event.
    pads: Vec<u16>,
    /// The sample in every completed field.
    fields: Vec<DeviceInput>,
}

type Record = Rc<RefCell<Panel>>;

struct Board {
    controls: &'static DeviceControls,
    domain: DomainId,
    panel: Record,
}

impl Machine for Board {
    fn info(&self) -> MachineInfo {
        MachineInfo::default()
    }

    fn cut(&self) -> Time {
        Time {
            domain: self.domain,
            edge: self.panel.borrow().fields.len() as u64,
        }
    }

    fn device(&self, path: DevicePath) -> Option<(&'static DeviceControls, DeviceInput)> {
        (path == DevicePath::port(0)).then(|| (self.controls, self.panel.borrow().held))
    }

    fn run_field(&mut self) -> Result<Option<StopReason>> {
        let mut panel = self.panel.borrow_mut();
        let held = panel.held;
        panel.fields.push(held);
        Ok(None)
    }

    fn input(&mut self, event: HostEvent) -> Result<()> {
        let mut panel = self.panel.borrow_mut();
        match event.kind {
            HostEventKind::Device { input, .. } => panel.held = input,
            HostEventKind::Pad { buttons, .. } => panel.pads.push(buttons),
            _ => return Err(ToolError::new("unsupported")),
        }
        Ok(())
    }

    fn probe(&mut self, _: ProbeOperation) -> Result<()> {
        Err(ToolError::new("no debugger"))
    }

    fn picture(&mut self) -> Result<Picture> {
        Err(ToolError::new("no picture"))
    }

    fn save_state(&mut self) -> Result<Vec<u8>> {
        Ok(Vec::new())
    }

    fn load_state(&mut self, _: Vec<u8>) -> Result<()> {
        Ok(())
    }
}

struct Host(&'static DeviceControls, DomainId, Record);

impl Opener for Host {
    fn open(&mut self, _: &LoadRequest) -> Result<Box<dyn Machine>> {
        Ok(Box::new(Board {
            controls: self.0,
            domain: self.1,
            panel: Rc::clone(&self.2),
        }))
    }
}

fn open(controls: &'static DeviceControls, domain: DomainId) -> (Server, Record) {
    let record = Record::default();
    record.borrow_mut().held.axes[0] = 128;
    let mut server = Server::new(Box::new(Host(controls, domain, Rc::clone(&record))));
    call(&mut server, "session.load_rom", json!({"path": "set.zip"})).unwrap();
    (server, record)
}

fn wheel(server: &mut Server, record: &Record, frames: u64) -> Vec<i32> {
    record.borrow_mut().fields.clear();
    call(server, "run.step_frames", json!({"frames": frames})).unwrap();
    let panel = record.borrow();
    panel.fields.iter().map(|field| field.axes[0]).collect()
}

#[test]
fn a_held_direction_turns_the_wheel_in_steps_and_back() {
    let (mut server, record) = open(&DRIVING, DomainId::Arcade);
    for (name, places, stop) in [
        ("left", [128, 112, 96, 80, 64, 48, 32, 16, 0, 0], 0),
        (
            "right",
            [128, 144, 160, 176, 192, 208, 224, 240, 255, 255],
            255,
        ),
    ] {
        // A second call at the same cut makes no second step.
        for _ in 0..2 {
            call(&mut server, "input.set", json!({"buttons": [name]})).unwrap();
        }
        assert_eq!(wheel(&mut server, &record, 10), places);
        call(&mut server, "input.set", json!({"buttons": []})).unwrap();
        let back = wheel(&mut server, &record, 10);
        assert_eq!((back[0], back[8], back[9]), (stop, 128, 128));
    }
    let tap = json!({"buttons": ["left"], "hold_frames": 3, "wait_frames": 4});
    record.borrow_mut().fields.clear();
    call(&mut server, "input.tap", tap).unwrap();
    let places: Vec<i32> = record.borrow().fields.iter().map(|f| f.axes[0]).collect();
    assert_eq!(places, [128, 112, 96, 80, 96, 112, 128]);
}

#[test]
fn the_pedals_answer_at_once_and_start_is_a_switch_of_the_cabinet() {
    let (mut server, record) = open(&DRIVING, DomainId::Arcade);
    let held = json!({"buttons": ["r", "b", "start"]});
    call(&mut server, "input.set", held).unwrap();
    {
        let panel = record.borrow();
        assert_eq!(panel.held.axes[..3], [128, 255, 0]);
        assert_eq!(panel.held.actions, 1 << 4);
        assert_eq!(panel.pads, [1 << 3]);
    }
    call(&mut server, "input.set", json!({"buttons": ["l"]})).unwrap();
    assert_eq!(record.borrow().held.axes[..3], [128, 0, 255]);
    assert_eq!(record.borrow().held.actions, 0);
    let before = record.borrow().held;
    assert!(call(&mut server, "input.set", json!({"buttons": ["up"]})).is_err());
    assert_eq!(record.borrow().held, before);
}

#[test]
fn a_panel_of_switches_still_takes_the_pad() {
    let (mut server, record) = open(&ARCADE_P1, DomainId::Arcade);
    call(&mut server, "input.set", json!({"buttons": ["left", "b"]})).unwrap();
    assert_eq!(record.borrow().pads, [0x41]);
}

#[test]
fn a_pad_that_takes_only_samples_gets_them() {
    let (mut server, record) = open(&ARCADE_P1, DomainId::Saturn);
    call(&mut server, "input.set", json!({"buttons": ["left", "b"]})).unwrap();
    assert!(record.borrow().pads.is_empty());
    assert_eq!(record.borrow().held.actions, 1 << 2 | 1 << 4);
}

const fn bar(key: &'static str, slot: u8, axis: Axis) -> ControlSpec {
    ControlSpec {
        key,
        label: key,
        kind: ControlKind::Absolute {
            slot,
            low: 16,
            high: 240,
            rest: Rest::Springs(128),
            travel: None,
        },
        hint: Hint::Stick { index: 0, axis },
    }
}

static HANDLEBAR: DeviceControls = DeviceControls {
    key: "handlebar",
    controls: &[bar("x", 0, Axis::X), bar("y", 1, Axis::Y)],
    motors: &[],
};

fn held(record: &Record) -> [i32; 2] {
    let axes = record.borrow().held.axes;
    [axes[0], axes[1]]
}

#[test]
fn two_axes_take_exact_places_and_directions() {
    let (mut server, record) = open(&HANDLEBAR, DomainId::Arcade);
    let mut set = |arguments| call(&mut server, "input.set", arguments);
    let answer = set(json!({"axes": {"x": 17, "Y": 200}})).unwrap();
    assert_eq!(held(&record), [17, 200]);
    assert_eq!(answer["axes"], json!({"x": 17, "y": 200}));

    // A direction wins over the place of its own axis only.
    set(json!({"buttons": ["up"], "axes": {"x": 17, "y": 200}})).unwrap();
    assert_eq!(held(&record), [17, 16]);
    set(json!({"buttons": ["right", "down"]})).unwrap();
    assert_eq!(held(&record), [240, 240]);
    set(json!({"buttons": ["up", "down"]})).unwrap();
    assert_eq!(held(&record), [128, 128]);

    set(json!({"axes": {"y": 100}})).unwrap();
    assert_eq!(held(&record), [128, 100]);
    let answer = set(json!({"buttons": []})).unwrap();
    assert_eq!(held(&record), [128, 128]);
    assert!(answer.get("axes").is_none());
}

#[test]
fn a_refused_place_changes_nothing_and_names_the_axes() {
    let (mut server, record) = open(&HANDLEBAR, DomainId::Arcade);
    let held_place = json!({"axes": {"x": 50}});
    call(&mut server, "input.set", held_place).unwrap();
    for wrong in [
        json!({"axes": {"x": 15}}),
        json!({"axes": {"x": 241}}),
        json!({"axes": {"x": 60.5}}),
        json!({"axes": {"z": 60}}),
        json!({"axes": [60, 60]}),
    ] {
        let error = call(&mut server, "input.set", wrong).unwrap_err();
        assert!(error.contains("x (16 through 240), y (16 through 240)"));
    }
    let unknown = json!({"buttons": ["l"], "axes": {"x": 60}});
    assert!(call(&mut server, "input.set", unknown).is_err());
    assert_eq!(held(&record), [50, 128]);
    let pads = call(&mut server, "input.get", json!({})).unwrap();
    assert_eq!(pads["pads"][0]["axes"], json!({"x": 50}));

    let (mut server, _) = open(&ARCADE_P1, DomainId::Arcade);
    assert!(call(&mut server, "input.set", json!({"axes": {"x": 60}})).is_err());
}

#[test]
fn a_place_stays_during_a_tap_and_in_a_saved_slot() {
    let (mut server, record) = open(&HANDLEBAR, DomainId::Arcade);
    call(&mut server, "input.set", json!({"axes": {"x": 50}})).unwrap();
    call(&mut server, "input.tap", json!({"buttons": ["start"]})).unwrap();
    assert!(
        record
            .borrow()
            .fields
            .iter()
            .all(|field| field.axes[0] == 50)
    );
    assert_eq!(held(&record), [50, 128]);

    call(&mut server, "state.save", json!({})).unwrap();
    call(&mut server, "input.set", json!({"buttons": []})).unwrap();
    assert_eq!(held(&record), [128, 128]);
    call(&mut server, "state.load", json!({})).unwrap();
    assert_eq!(held(&record), [50, 128]);
}

#[test]
fn a_wheel_travels_to_its_place() {
    let (mut server, record) = open(&DRIVING, DomainId::Arcade);
    let place = json!({"axes": {"steering": 90, "accelerator": 100}});
    call(&mut server, "input.set", place).unwrap();
    assert_eq!(record.borrow().held.axes[..3], [128, 100, 0]);
    assert_eq!(wheel(&mut server, &record, 5), [128, 112, 96, 90, 90]);
}
