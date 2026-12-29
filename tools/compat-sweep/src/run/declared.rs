// SPDX-License-Identifier: MPL-2.0
//! One pass over a cartridge of a declared family (ADR-0064 §2.5).
//!
//! It sees what a player would: the picture and the sound. There is no strict
//! pass, and the script is not used, because its buttons are the Mega Drive's.

use std::panic::{self, AssertUnwindSafe};

use top_cart::identify::Family;
use top_runtime::{
    start::{FirmwareFault, StartError},
    tool::{self, Frame},
};

use super::{Report, Settings, Status, observe_picture};

pub fn sweep(family: Family, image: &[u8], settings: &Settings) -> Report {
    let mut report = Report::with_status(Status::Completed);
    let run = AssertUnwindSafe(|| run(family, image, settings, &mut report));
    if panic::catch_unwind(run).is_err() {
        report.normal.status = Status::Panicked;
    }
    report.class = report.classify();
    report
}

fn run(family: Family, image: &[u8], settings: &Settings, report: &mut Report) {
    let start = match tool::prepare(family, image, &settings.firmware) {
        Ok(start) => start,
        Err(StartError::Firmware(error)) => {
            report.normal.status = Status::UnavailableBios;
            report.needs_firmware = match error.fault {
                FirmwareFault::Missing(images) => {
                    images.iter().map(|image| image.slot.key()).collect()
                }
                FirmwareFault::Wrong { image, .. } | FirmwareFault::Unusable { image, .. } => {
                    vec![image.slot.key()]
                }
                FirmwareFault::Catalogue(diagnostic) => vec![diagnostic.key()],
            };
            return;
        }
        Err(_) => {
            report.normal.status = Status::LoadError;
            return;
        }
    };
    let Ok(mut session) = start.session() else {
        report.normal.status = Status::LoadError;
        return;
    };
    let (mut last, mut black) = (Frame::default(), 0);
    for number in 1..=settings.fields {
        let Ok(frame) = tool::run_frame(session.as_mut(), &last) else {
            report.normal.status = Status::Stopped;
            break;
        };
        report.normal.fields = number;
        report.pcm_peak = report.pcm_peak.max(frame.peak);
        observe_picture(&mut black, frame.visible, number, report);
        last = frame;
    }
    if matches!(report.normal.status, Status::Completed) {
        report.silent = report.pcm_peak < settings.silent_below;
        report.black = black >= settings.black_fields;
    }
}
