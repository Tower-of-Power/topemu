// SPDX-License-Identifier: MPL-2.0
//! Optional stock boot. Provide raw firmware files in TOP_A8_FIRMWARE_DIR.
//! Files are selected by SHA-1, independently of their names.

use core::num::NonZeroU64;
use std::{
    env, fs,
    io::{self, Write},
    path::Path,
};

use sha1::{Digest, Sha1};
use top_bus::{Apply, Event, Flow, Observer, ProbeEvent};
use top_core::{Inspect, Play, Rewind, RunOutcome, System, TableKind};
use top_machine_a8::{A8, Boot, BusMaster, Config, Region, RomImages};
use top_time::Time;

const FIRMWARE: &str = "TOP_A8_FIRMWARE_DIR";
const OS_SHA1: &str = "ae4f523ba08b6fd59f3cae515a2b2410bbd98f55";
const BASIC_SHA1: &str = "3693c9cb9bf3b41bae1150f7a8264992468fc8c0";
const LINE_TICKS: u64 = 10_260;

fn image(directory: &Path, sha1: &str, len: u64) -> Vec<u8> {
    for entry in fs::read_dir(directory).expect("read firmware directory") {
        let path = entry.expect("firmware directory entry").path();
        if path.is_file() && fs::metadata(&path).expect("firmware metadata").len() == len {
            let bytes = fs::read(path).expect("read candidate firmware");
            if format!("{:x}", Sha1::digest(&bytes)) == sha1 {
                return bytes;
            }
        }
    }
    panic!("{FIRMWARE} does not contain a {len}-byte file with SHA-1 {sha1}");
}

fn power_on(images: RomImages, boot: Boot, instance: NonZeroU64) -> System<A8> {
    A8::power_on(
        Config {
            boot,
            ..Config::default()
        },
        images,
        instance,
    )
    .unwrap()
}

#[derive(Default)]
struct SelfTest {
    fetched: bool,
}

impl Observer for SelfTest {
    type Reason = ();
    const ENABLED: bool = true;
    fn event(&mut self, _: u8, _: &Event) {}
    fn apply(&mut self, _: u16, _: &Apply) {}

    fn probe(&mut self, event: &ProbeEvent, _: bool) -> Flow<()> {
        self.fetched |= matches!(
            event,
            ProbeEvent::Insn {
                pc: 0x5000..=0x57ff,
                ..
            }
        );
        Flow::Continue
    }
}

impl Rewind for SelfTest {
    type Mark = bool;
    fn mark(&mut self) -> bool {
        self.fetched
    }
    fn rewind(&mut self, fetched: &bool) {
        self.fetched = *fetched;
    }
}

#[test]
fn stock_xl_xe_os_reaches_basic_ready_and_self_test() {
    let Some(directory) = env::var_os(FIRMWARE) else {
        writeln!(io::stderr(), "SKIP A8 stock OS boot: set {FIRMWARE} to the directory holding XL/XE OS v2 ({OS_SHA1}) and BASIC C ({BASIC_SHA1})").unwrap();
        return;
    };
    let directory = Path::new(&directory);
    let images = RomImages {
        os: Some(image(directory, OS_SHA1, 0x4000).into()),
        basic: Some(image(directory, BASIC_SHA1, 0x2000).into()),
        game: None,
    };
    let mut basic = power_on(images.clone(), Boot::Basic, NonZeroU64::MIN);
    let mut slot = basic.slot();
    let second = basic.machine().profile().video().ticks_per_second();
    let field = basic.machine().profile().video().field_ticks();
    // In the stock character set, the printable ASCII range starts at
    // display code zero for space. The witness reads ANTIC's fetched names.
    let ready = b"READY".map(|ascii| ascii - b' ');
    let mut ready_seen = false;
    for elapsed in 1..=12 {
        let target = elapsed * second;
        assert!(matches!(
            basic.run_until(&mut Play, Time::md(target), &mut slot),
            RunOutcome::Reached(_)
        ));
        for delta in (LINE_TICKS..=field).step_by(LINE_TICKS as usize) {
            assert!(matches!(
                basic.run_until(&mut Play, Time::md(target + delta), &mut slot),
                RunOutcome::Reached(_)
            ));
            ready_seen = basic
                .machine()
                .line_buffer()
                .windows(ready.len())
                .any(|row| row == ready);
            if ready_seen {
                break;
            }
        }
        if ready_seen {
            break;
        }
    }
    assert!(
        ready_seen,
        "the native ANTIC name fetches never contained BASIC READY"
    );

    let mut test = power_on(images, Boot::BasicOff, NonZeroU64::new(2).unwrap());
    let mut slot = test.slot();
    let mut inspect = Inspect::trace(SelfTest::default(), TableKind::Exact);
    for elapsed in 1..=12 {
        assert!(matches!(
            test.run_until(&mut inspect, Time::md(elapsed * second), &mut slot),
            RunOutcome::Reached(_)
        ));
        if inspect.obs.fetched {
            break;
        }
    }
    assert!(
        inspect.obs.fetched,
        "SALLY never fetched an opcode from self-test"
    );
    assert!(matches!(
        test.machine()
            .peek(BusMaster::Cpu, test.cut().edge, 0x5000)
            .region,
        Region::SelfTest(_)
    ));
}
