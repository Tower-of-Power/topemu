// SPDX-License-Identifier: MPL-2.0
//! `input.*` on an arcade cabinet, against a machine that samples the
//! switches once a field and releases them afterwards, as the desktop does.

use std::{cell::RefCell, rc::Rc};

use serde_json::json;
use top_host_api::{DevicePath, DomainId, HostEvent, HostEventKind, KeySet, StopReason, Time};

use super::call;
use crate::{
    LoadRequest, Machine, MachineInfo, Opener, Picture, ProbeOperation, Result, Server, ToolError,
};

/// The switches down in every completed field.
type Fields = Rc<RefCell<Vec<Vec<String>>>>;
type Events = Rc<RefCell<Vec<HostEventKind>>>;

struct Cabinet {
    down: Vec<String>,
    fields: Fields,
    events: Events,
}

impl Machine for Cabinet {
    fn info(&self) -> MachineInfo {
        MachineInfo {
            system: "Arcade".into(),
            game: "fixture".into(),
        }
    }

    fn console_action(&mut self, action: &str) -> Result<()> {
        self.down.push(action.to_owned());
        Ok(())
    }

    fn cut(&self) -> Time {
        Time {
            domain: DomainId::Arcade,
            edge: self.fields.borrow().len() as u64,
        }
    }

    fn run_field(&mut self) -> Result<Option<StopReason>> {
        self.fields
            .borrow_mut()
            .push(std::mem::take(&mut self.down));
        Ok(None)
    }

    fn input(&mut self, event: HostEvent) -> Result<()> {
        self.events.borrow_mut().push(event.kind);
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

struct Host(Fields, Events);

impl Opener for Host {
    fn open(&mut self, _: &LoadRequest) -> Result<Box<dyn Machine>> {
        Ok(Box::new(Cabinet {
            down: Vec::new(),
            fields: Rc::clone(&self.0),
            events: Rc::clone(&self.1),
        }))
    }
}

/// Arcade programs ignore a coin switch that closes for a single field.
#[test]
fn an_arcade_switch_stays_down_for_the_stepped_fields() {
    let fields = Fields::default();
    let mut server = Server::new(Box::new(Host(Rc::clone(&fields), Events::default())));
    call(&mut server, "session.load_rom", json!({"path": "set.zip"})).unwrap();

    let coin = json!({"action": "coin1", "step_frames": 3});
    let out = call(&mut server, "input.console", coin).unwrap();
    assert_eq!(out["frames"], 3);
    call(&mut server, "run.step_frames", json!({"frames": 1})).unwrap();
    assert_eq!(
        *fields.borrow(),
        [vec!["coin1"], vec!["coin1"], vec!["coin1"], vec![]]
    );

    // Zero frames press now and leave the stepping to the next call.
    fields.borrow_mut().clear();
    let test = json!({"action": "test", "step_frames": 0});
    assert_eq!(
        call(&mut server, "input.console", test).unwrap()["frames"],
        0
    );
    assert!(fields.borrow().is_empty());
    call(&mut server, "run.step_frames", json!({"frames": 2})).unwrap();
    assert_eq!(*fields.borrow(), [vec!["test"], vec![]]);
}

/// Three tiles share their letter with a button of the pad.
#[test]
fn mahjong_keys_leave_the_pad_alone_and_the_pad_sends_no_keys() {
    let pad = |buttons| HostEventKind::Pad { port: 0, buttons };
    let keys = |bits| HostEventKind::Keys {
        path: DevicePath::port(0),
        down: KeySet([bits, 0, 0, 0]),
    };
    let events = Events::default();
    let host = Host(Fields::default(), Rc::clone(&events));
    let mut server = Server::new(Box::new(host));
    call(&mut server, "session.load_rom", json!({"path": "set.zip"})).unwrap();
    let mut send = |tool: &str, args| {
        events.borrow_mut().clear();
        call(&mut server, tool, args).unwrap();
        events.take()
    };

    let letters = json!({"buttons": ["a", "b", "l", "start"]});
    assert_eq!(send("input.set", letters), [pad(0x509)]);
    let tiles = json!({"buttons": ["key-a", "key-b", "key-l", "n", "ron", "start"]});
    assert_eq!(send("input.set", tiles), [pad(8), keys(0x4_2803)]);
    let more = json!({"key": "chi"});
    assert_eq!(send("input.key", more), [pad(8), keys(0x4_6803)]);
    let less = json!({"key": "l", "pressed": false});
    assert_eq!(send("input.key", less), [pad(8), keys(0x4_6003)]);
    // The release of the last key reaches the panel, and then it is quiet.
    assert_eq!(send("input.set", json!({"buttons": []})), [pad(0), keys(0)]);
    assert_eq!(send("input.set", json!({"buttons": ["up"]})), [pad(16)]);

    let held = json!({"buttons": ["key-l", "l", "c", "reach"]});
    call(&mut server, "input.set", held).unwrap();
    let pads = call(&mut server, "input.get", json!({})).unwrap();
    let names = json!(["l", "C", "key-l", "Reach"]);
    assert_eq!(pads["pads"][0]["buttons"], names);
}
