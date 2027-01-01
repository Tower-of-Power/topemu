// SPDX-License-Identifier: MPL-2.0
//! Start and end of a render, from the `STARTRENDER` entry of §8.4.2 and table
//! 8-29 of the system architecture document.

use top_holly::core_regs::{CoreRegs, SOFTRESET, STARTRENDER};
use top_holly::render::{Duration, RenderControl};
use top_holly::sb::{Interrupts, SB_ISTNRM};

const VIDEO: u32 = 1 << 0;
const ISP: u32 = 1 << 1;
const TSP: u32 = 1 << 2;
const TIME: Duration = Duration {
    isp: 100,
    tsp: 150,
    video: 170,
};

struct Bench {
    control: RenderControl,
    regs: CoreRegs,
    irq: Interrupts,
}

impl Bench {
    /// The state after the boot program has released the resets.
    fn new() -> Self {
        let mut regs = CoreRegs::power_on();
        regs.write(SOFTRESET, 0);
        Self {
            control: RenderControl::default(),
            regs,
            irq: Interrupts::default(),
        }
    }

    fn start(&mut self) -> bool {
        self.control.start(&self.regs, TIME, &mut self.irq)
    }

    /// The interrupts after `clocks` more clocks, which are then cleared.
    fn after(&mut self, clocks: u32) -> u32 {
        self.control.advance(clocks, &mut self.irq);
        let raised = self.irq.read(SB_ISTNRM).expect("a status register");
        self.irq.write(SB_ISTNRM, raised);
        raised
    }
}

#[test]
fn the_register_is_a_trigger() {
    let mut regs = CoreRegs::power_on();
    let hit = regs.write(STARTRENDER, 0).expect("a trigger");
    assert_eq!(hit.offset, STARTRENDER);
}

#[test]
fn three_interrupts() {
    let mut bench = Bench::new();
    assert_eq!(bench.control.next_event(), None);
    assert!(bench.start());
    assert_eq!(bench.control.next_event(), Some(100));
    assert_eq!(bench.after(99), 0);
    assert_eq!(bench.after(1), ISP);
    assert_eq!(bench.control.next_event(), Some(50));
    assert_eq!(bench.after(50), TSP);
    assert_eq!(bench.after(19), 0);
    assert_eq!(bench.after(1), VIDEO);
    assert_eq!(bench.control.next_event(), None);
    assert_eq!(bench.after(1000), 0);
}

#[test]
fn a_long_step_raises_all() {
    let mut bench = Bench::new();
    assert!(bench.start());
    assert_eq!(bench.after(170), ISP | TSP | VIDEO);
}

#[test]
fn the_size_of_the_steps_leaves_no_trace() {
    let mut at_once = Bench::new();
    let mut in_steps = Bench::new();
    assert!(at_once.start());
    assert!(in_steps.start());
    at_once.after(180);
    for _ in 0..6 {
        in_steps.after(30);
    }
    assert_eq!(in_steps.control.next_event(), None);
    assert_eq!(at_once.control, in_steps.control);
}

#[test]
fn a_start_before_the_end_of_the_tsp_needs_a_reset() {
    let mut bench = Bench::new();
    assert!(bench.start());
    bench.after(120);
    assert!(bench.control.busy());
    assert!(!bench.start());
    assert_eq!(bench.control.next_event(), Some(30));

    bench.regs.write(SOFTRESET, 2);
    bench.control.reset(&bench.regs);
    assert_eq!(bench.after(1000), 0);
    assert!(!bench.start());
    bench.regs.write(SOFTRESET, 0);
    bench.control.reset(&bench.regs);
    assert!(bench.start());
    assert_eq!(bench.after(100), ISP);
}

#[test]
fn a_reset_of_the_tile_accelerator_does_not_end_the_render() {
    let mut bench = Bench::new();
    assert!(bench.start());
    bench.regs.write(SOFTRESET, 1);
    bench.control.reset(&bench.regs);
    assert_eq!(bench.after(100), ISP);
}

#[test]
fn a_start_after_the_end_of_the_tsp() {
    let mut bench = Bench::new();
    assert!(bench.start());
    assert_eq!(bench.after(150), ISP | TSP);
    assert!(bench.start());
    assert_eq!(bench.after(0), VIDEO);
    assert_eq!(bench.after(170), ISP | TSP | VIDEO);
}
