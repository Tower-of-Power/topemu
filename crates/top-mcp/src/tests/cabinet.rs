// SPDX-License-Identifier: MPL-2.0
//! `input.console` on an arcade cabinet, against a machine that samples the
//! switches once a field and releases them afterwards, as the desktop does.

use std::{cell::RefCell, rc::Rc};

use serde_json::json;
use top_host_api::{DomainId, HostEvent, StopReason, Time};

use super::call;
use crate::{
    LoadRequest, Machine, MachineInfo, Opener, Picture, ProbeOperation, Result, Server, ToolError,
};

/// The switches down in every completed field.
type Fields = Rc<RefCell<Vec<Vec<String>>>>;

struct Cabinet {
    down: Vec<String>,
    fields: Fields,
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

    fn input(&mut self, _: HostEvent) -> Result<()> {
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

struct Host(Fields);

impl Opener for Host {
    fn open(&mut self, _: &LoadRequest) -> Result<Box<dyn Machine>> {
        Ok(Box::new(Cabinet {
            down: Vec::new(),
            fields: Rc::clone(&self.0),
        }))
    }
}

/// Arcade programs ignore a coin switch that closes for a single field.
#[test]
fn an_arcade_switch_stays_down_for_the_stepped_fields() {
    let fields = Fields::default();
    let mut server = Server::new(Box::new(Host(Rc::clone(&fields))));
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
