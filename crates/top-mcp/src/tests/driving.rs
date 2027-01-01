// SPDX-License-Identifier: MPL-2.0
//! `input.*` on machines that take samples of a declared device, against a
//! panel that holds the last sample as the real one does.

use std::{cell::RefCell, rc::Rc};

use serde_json::json;
use top_host_api::{
    DeviceControls, DeviceInput, DevicePath, DomainId, HostEvent, HostEventKind, StopReason, Time,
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
        unreachable!()
    }

    fn save_state(&mut self) -> Result<Vec<u8>> {
        unreachable!()
    }

    fn load_state(&mut self, _: Vec<u8>) -> Result<()> {
        unreachable!()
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
