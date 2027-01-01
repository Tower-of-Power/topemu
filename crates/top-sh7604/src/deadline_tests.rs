// SPDX-License-Identifier: MPL-2.0
use super::{Config, Inputs, ProcessorRequest, ProcessorTime, Sh7604, Stage, drain_latches};
use crate::peripheral_tests::fixture_size;
use top_bus::{
    Access, AsyncIn, Bus, Cycle, CycleStatus, Finish, Limit, Master, Received, SampleAt, Stop,
    Timing,
};
use top_state::{Pod, Stateful, Xxh64};

// Fixture pin wiring only. See U-0040 and U-0057 for the board questions.
fn fixture() -> Sh7604 {
    let mut cpu = Sh7604::new(
        Config {
            watchdog_pin: true,
            serial_link: true,
            ..drain_latches::CONFIG
        },
        [0; 4],
        drain_latches::REGS,
    );
    cpu.s.stage = Stage::Idle;
    cpu
}

fn io(cpu: &mut Sh7604, offset: u32, write: bool, value: u32) -> u32 {
    cpu.s
        .peripherals
        .access(
            0xffff_fe00 + offset,
            fixture_size(offset, write),
            write,
            value,
            false,
            [0; 2],
        )
        .unwrap()
}

fn write(cpu: &mut Sh7604, offset: u32, value: u32) {
    io(cpu, offset, true, value);
}

fn read(cpu: &mut Sh7604, offset: u32) -> u32 {
    io(cpu, offset, false, 0)
}

fn advance(cpu: &mut Sh7604, edge: u64) {
    cpu.s.peripherals.advance(edge, false);
}

fn hash(cpu: &Sh7604) -> u64 {
    let mut scalars = *cpu.state();
    cpu.save_scalars(&mut scalars);
    let mut digest = Xxh64::new(0);
    scalars.put(&mut digest);
    digest.finish()
}

#[test]
fn watchdog_assertion_and_release_on_all_prescalers() {
    for (selector, divisor) in [2_u64, 64, 128, 256, 512, 1024, 4096, 8192]
        .into_iter()
        .enumerate()
    {
        let mut cpu = fixture();
        advance(&mut cpu, 7 * 11 + 3);
        assert_eq!(cpu.next_watchdog_output_change(), None);
        write(&mut cpu, 0x80, 0x5afe);
        write(&mut cpu, 0x80, 0xa560 | u32::try_from(selector).unwrap());
        advance(&mut cpu, (11 + divisor - 1) * 7);
        let rise = (11 + 2 * divisor) * 7;
        assert_eq!(cpu.next_watchdog_output_change(), Some(rise));
        advance(&mut cpu, rise - 1);
        assert!(!cpu.watchdog_pin());
        assert_eq!(cpu.next_watchdog_output_change(), Some(rise));
        advance(&mut cpu, rise);
        assert!(cpu.watchdog_pin());
        let fall = rise + 128 * 7;
        assert_eq!(cpu.next_watchdog_output_change(), Some(fall));
        advance(&mut cpu, fall);
        assert!(!cpu.watchdog_pin());
        assert_eq!(cpu.next_watchdog_output_change(), None);
        assert_eq!((read(&mut cpu, 0x80), read(&mut cpu, 0x81)), (0x18, 0));
        advance(&mut cpu, fall + 256 * divisor * 7);
        assert!(!cpu.watchdog_pin());
        assert_eq!(cpu.next_watchdog_output_change(), None);
    }
}

#[test]
fn watchdog_modes_and_retimed_pulse() {
    let mut cpu = fixture();
    write(&mut cpu, 0x80, 0xa540);
    assert_eq!(cpu.next_watchdog_output_change(), None); // watchdog mode, disabled
    write(&mut cpu, 0x80, 0x5aff);
    write(&mut cpu, 0x80, 0xa520);
    assert_eq!(cpu.next_watchdog_output_change(), None); // interval IRQ only
    advance(&mut cpu, 14);
    write(&mut cpu, 0x80, 0x5aff);
    write(&mut cpu, 0x80, 0xa560);
    advance(&mut cpu, 28);
    assert!(cpu.watchdog_pin());

    // U-0330/1: a re-armed wrap at release keeps WDTOVF asserted.
    write(&mut cpu, 0x80, 0x5ac0);
    write(&mut cpu, 0x80, 0xa560);
    let renewed = 28 + 128 * 7;
    assert_eq!(cpu.next_watchdog_output_change(), Some(renewed + 128 * 7));
    advance(&mut cpu, renewed - 1);
    assert!(cpu.watchdog_pin());
    advance(&mut cpu, renewed);
    assert!(cpu.watchdog_pin());
    assert_eq!(read(&mut cpu, 0x80), 0x18);
    write(&mut cpu, 0x80, 0xa500);
    assert_eq!(cpu.next_watchdog_output_change(), Some(renewed + 128 * 7));
    advance(&mut cpu, renewed + 128 * 7);
    assert!(!cpu.watchdog_pin());
    assert_eq!(cpu.next_watchdog_output_change(), None);
}

#[test]
fn watchdog_divisor_change_with_prescaler_carry() {
    for (phase, rise) in [(1, 1), (2, 1), (4, 1), (700, 1)] {
        let mut cpu = fixture();
        write(&mut cpu, 0x80, 0x5aff);
        write(&mut cpu, 0x80, 0xa567); // /8192, retain partial phase on write
        advance(&mut cpu, phase * 7);
        write(&mut cpu, 0x80, 0xa560); // /2
        let expected = (phase + rise) * 7;
        assert_eq!(cpu.next_watchdog_output_change(), Some(expected));
        for edge in (phase + 1)..(phase + rise) {
            advance(&mut cpu, edge * 7);
            assert!(!cpu.watchdog_pin());
        }
        advance(&mut cpu, expected);
        assert!(cpu.watchdog_pin());
    }
}

fn serial_start(cpu: &mut Sh7604, control: u32, byte: u32) {
    write(cpu, 0, 0x80); // synchronous, 8 bits, LSB first
    write(cpu, 1, 0); // 16 internal clocks per bit
    write(cpu, 2, control);
    write(cpu, 3, byte);
    let status = read(cpu, 4);
    write(cpu, 4, status & !0x80);
}

#[test]
fn synchronous_sci_bidirectional_deadline_and_input_invalidation() {
    for internal in 0..2 {
        let mut cpus = [fixture(), fixture()];
        let [source, peer] = if internal == 0 { [0, 1] } else { [1, 0] };
        let payloads = [0x93, 0x6a];
        advance(&mut cpus[source], 35);
        serial_start(&mut cpus[source], 0x30, payloads[source]);
        serial_start(&mut cpus[peer], 0x32, payloads[peer]);
        assert_eq!(cpus[peer].next_sci_edge(), None);
        for bit in 1..=8 {
            let at = 35 + bit * 16 * 7;
            assert_eq!(cpus[source].next_sci_edge(), Some(at));
            advance(&mut cpus[source], at - 1);
            let tx = cpus.each_ref().map(|cpu| cpu.s.peripherals.serial.txd());
            assert_eq!(tx, payloads.map(|data| data & (1 << (bit - 1)) != 0));
            cpus[peer].irq_horizon = u64::MAX;
            cpus[peer].serial_clock(tx[source]);
            assert_eq!(cpus[peer].irq_horizon, 0);
            cpus[source].serial_receive_bit(tx[peer]);
            advance(&mut cpus[source], at);
        }
        assert_eq!(cpus[source].next_sci_edge(), None);
        for (cpu, expected) in cpus.iter_mut().zip(payloads.into_iter().rev()) {
            assert_eq!(read(cpu, 4) & 0x64, 0x44);
            assert_eq!(read(cpu, 5), expected);
        }
    }
}

#[test]
fn asynchronous_sci_prescaler_and_stop() {
    let mut cpu = fixture();
    write(&mut cpu, 0, 2); // async, prescaler 4^2
    write(&mut cpu, 1, 1);
    write(&mut cpu, 2, 0x20);
    write(&mut cpu, 3, 0x55);
    let status = read(&mut cpu, 4);
    write(&mut cpu, 4, status & !0x80);
    assert_eq!(cpu.next_sci_edge(), Some(4096 * 7));
    advance(&mut cpu, 85);
    assert_eq!(cpu.next_sci_edge(), Some(4096 * 7));
    write(&mut cpu, 0x91, 1);
    assert_eq!(cpu.next_sci_edge(), None);
}

#[test]
fn sci_shortened_period_shifts_on_the_next_clock() {
    let mut cpu = fixture();
    serial_start(&mut cpu, 0x20, 0x01);
    write(&mut cpu, 1, 3); // 64 clocks per bit
    advance(&mut cpu, 40 * 7);
    write(&mut cpu, 1, 0); // 16 clocks per bit, phase already past it
    assert_eq!(cpu.next_sci_edge(), Some(41 * 7));
    let txd = cpu.s.peripherals.serial.txd();
    advance(&mut cpu, 41 * 7);
    assert_ne!(cpu.s.peripherals.serial.txd(), txd);
}

#[test]
fn sci_started_during_module_stop_has_no_edge() {
    // Module stop clears the shifter, but the registers still accept writes,
    // so software can load a frame while the module clock is stopped.
    let mut cpu = fixture();
    write(&mut cpu, 0x91, 1);
    serial_start(&mut cpu, 0x20, 0x5a);
    assert!(cpu.s.peripherals.serial.clocking());
    assert_eq!(cpu.next_sci_edge(), None);
    let txd = cpu.s.peripherals.serial.txd();
    advance(&mut cpu, 7 * 200);
    assert_eq!(cpu.s.peripherals.serial.txd(), txd);
    assert_eq!(read(&mut cpu, 4) & 4, 0); // no shift, so no TEND
    write(&mut cpu, 0x91, 0);
    assert_eq!(cpu.next_sci_edge(), Some((200 + 16) * 7));
}

#[test]
fn injected_capture_and_external_frt_clock_are_distinct() {
    let mut cpu = fixture();
    write(&mut cpu, 0x16, 0x83); // rising FTI, external FRC clock
    cpu.irq_horizon = u64::MAX;
    cpu.frt_clock(56);
    assert_eq!(cpu.irq_horizon, 0);
    cpu.frt_capture(false, 63);
    assert_eq!(read(&mut cpu, 0x11) & 0x80, 0);
    cpu.irq_horizon = u64::MAX;
    cpu.frt_capture(true, 70);
    assert_eq!(cpu.irq_horizon, 0);
    assert_eq!(read(&mut cpu, 0x11) & 0x80, 0x80);
    cpu.frt_clock(77);
    assert_eq!((read(&mut cpu, 0x18), read(&mut cpu, 0x19)), (0, 1));
    assert_eq!((read(&mut cpu, 0x12), read(&mut cpu, 0x13)), (0, 2));
}

struct DmaBus {
    request: Option<ProcessorRequest>,
    answer: Access,
}

impl Bus<ProcessorTime> for DmaBus {
    fn until(&self) -> u64 {
        u64::MAX
    }
    fn charge(&mut self, nominal: u16) -> u32 {
        u32::from(nominal)
    }
    fn cycle(&mut self, request: &ProcessorRequest) -> Access {
        assert!(self.request.replace(*request).is_none());
        self.answer
    }
    fn finish(&mut self, _: u8, _: u32) -> Finish {
        Finish::Pending
    }
    fn granted(&self, _: u8, _: u32) -> bool {
        false
    }
    fn abandon(&mut self, _: u8, at: u64) -> u64 {
        at
    }
    fn dismiss(&mut self, _: u8, _: u64) {}
}

#[test]
fn dma_start_predicts_external_start_at_exclusive_cut() {
    let mut cpu = fixture();
    write(&mut cpu, 0x180, 0x0600_8000);
    write(&mut cpu, 0x18c, 0x861); // long, external rising-edge DREQ
    assert_eq!(cpu.next_dma_start(0), None);
    write(&mut cpu, 0x1b0, 1);
    assert_eq!(cpu.next_dma_start(0), None);
    cpu.irq_horizon = u64::MAX;
    cpu.sample_dreq(0, true, 70);
    assert_eq!(cpu.irq_horizon, 0);
    let deadline = 91;
    assert_eq!(cpu.next_dma_start(0), Some(deadline));
    assert_eq!(cpu.next_dma_start(98), Some(98));
    let mut bus = DmaBus {
        request: None,
        answer: Access::Posted,
    };
    cpu.irq_horizon = u64::MAX;
    assert_eq!(
        cpu.run_dma(
            &mut bus,
            5,
            Limit {
                until: deadline,
                steps: 1
            }
        ),
        Stop::Dormant
    );
    assert_eq!(cpu.irq_horizon, 0);
    assert!(bus.request.is_none());
    assert_eq!(
        cpu.run_dma(
            &mut bus,
            5,
            Limit {
                until: deadline + 1,
                steps: 1
            }
        ),
        Stop::Blocked
    );
    let req = bus.request.take().unwrap();
    assert_eq!(
        (req.master, req.request.edge, req.addr),
        (5, deadline, 0x0600_8000)
    );
    assert_eq!(cpu.next_dma_start(0), None); // posted beat belongs to the bus
    bus.answer = Access::Granted(Timing {
        grant: deadline,
        sample: SampleAt::None,
        effect: Some(deadline + 7),
        end: Some(deadline + 14),
    });
    cpu.run_dma(
        &mut bus,
        5,
        Limit {
            until: deadline + 1,
            steps: 1,
        },
    );
    assert_eq!(bus.request, Some(req));
    assert_eq!(cpu.next_dma_start(0), None); // granted beat also belongs to the bus
}

#[test]
fn dma_active_unit_issues_its_write_when_the_level_drops() {
    let mut cpu = fixture();
    write(&mut cpu, 0x180, 0x0600_8000);
    write(&mut cpu, 0x184, 0x0600_8004);
    write(&mut cpu, 0x188, 1);
    write(&mut cpu, 0x18c, 0x821); // long, external high-level DREQ
    write(&mut cpu, 0x1b0, 1);
    cpu.sample_dreq(0, true, 7);
    assert_eq!(cpu.next_dma_start(0), Some(28));

    let mut bus = DmaBus {
        request: None,
        answer: Access::Done(Cycle {
            grant: 28,
            effect: 35,
            end: 42,
            sample: SampleAt::None,
            data: 0x1357_9bdf,
            status: CycleStatus::Ok,
        }),
    };
    cpu.run_dma(
        &mut bus,
        5,
        Limit {
            until: 29,
            steps: 1,
        },
    );
    cpu.sample_dreq(0, false, 35);
    assert_eq!(cpu.next_dma_start(0), Some(42));
    assert!(cpu.dma_retains_bus());
    assert_eq!(cpu.next_dma_start(49), Some(49));
    let read = bus.request.take().unwrap();
    assert_eq!(read.addr, 0x0600_8000);
    bus.answer = Access::Posted;
    cpu.run_dma(
        &mut bus,
        5,
        Limit {
            until: 43,
            steps: 1,
        },
    );
    let write = bus.request.take().unwrap();
    assert_eq!(
        (write.request.edge, write.addr, write.data),
        (42, 0x0600_8004, 0x1357_9bdf)
    );
    assert_eq!(cpu.next_dma_start(0), None);
}

#[test]
fn each_nmi_stops_dma_once_and_preserves_the_first_pending_deadline() {
    let mut cpu = fixture();
    let mut pins = WDT_INPUTS;
    pins.nmi.edge_id = 1;
    cpu.observe_pins_at(&pins, 70);
    assert_eq!(cpu.s.nmi_ready, 84);
    assert_eq!(read(&mut cpu, 0x1b0) & 2, 2);
    write(&mut cpu, 0x1b0, 0);
    cpu.observe_pins_at(&pins, 77);
    assert_eq!(read(&mut cpu, 0x1b0) & 2, 0);
    pins.nmi.edge_id = 2;
    cpu.observe_pins_at(&pins, 91);
    assert_eq!(read(&mut cpu, 0x1b0) & 2, 2);
    assert_eq!(cpu.s.nmi_ready, 84);
    assert_eq!(cpu.s.nmi_seen, 2);
    assert_eq!(cpu.s.nmi_accepted, 0);
}

#[test]
fn dma_active_unit_stops_on_nmi_or_cleared_enable() {
    for stop in 0..2 {
        let mut cpu = fixture();
        write(&mut cpu, 0x180, 0x0600_8000);
        write(&mut cpu, 0x184, 0x0600_8004);
        write(&mut cpu, 0x188, 1);
        write(&mut cpu, 0x18c, 0xa01); // long, auto-request
        write(&mut cpu, 0x1b0, 1);
        let mut bus = DmaBus {
            request: None,
            answer: Access::Done(Cycle {
                grant: 0,
                effect: 7,
                end: 14,
                sample: SampleAt::None,
                data: 0x2468_ace0,
                status: CycleStatus::Ok,
            }),
        };
        cpu.run_dma(&mut bus, 5, Limit { until: 1, steps: 1 });
        assert_eq!(bus.request.take().unwrap().addr, 0x0600_8000);
        assert_eq!(cpu.next_dma_start(0), Some(14)); // the unit's write
        if stop == 0 {
            cpu.s.peripherals.dma.nmi();
        } else {
            write(&mut cpu, 0x18c, 0xa00);
        }
        assert_eq!(cpu.next_dma_start(0), None);
        bus.answer = Access::Posted;
        let limit = Limit {
            until: 1000,
            steps: 4,
        };
        assert_eq!(cpu.run_dma(&mut bus, 5, limit), Stop::Dormant);
        assert!(bus.request.is_none());
    }
}

#[test]
fn dma_scheduler_checks_both_channels_and_current_levels() {
    let mut cpu = fixture();
    write(&mut cpu, 0x18c, 0x021); // high level, no edge latch
    write(&mut cpu, 0x19c, 0x061); // rising edge, latched
    write(&mut cpu, 0x1b0, 9); // rotate on completion
    cpu.sample_dreq(0, true, 21);
    cpu.sample_dreq(1, true, 49);
    cpu.sample_dreq(1, false, 56);
    assert_eq!(cpu.next_dma_start(0), Some(42));
    cpu.sample_dreq(0, false, 28);
    assert_eq!(cpu.next_dma_start(0), Some(70));
    write(&mut cpu, 0x19c, 0);
    assert_eq!(cpu.next_dma_start(0), None);

    advance(&mut cpu, 105);
    write(&mut cpu, 0x18c, 0x201); // auto
    assert_eq!(cpu.next_dma_start(0), Some(105));
    assert_eq!(cpu.next_dma_start(140), Some(140));
    cpu.s.peripherals.dma.nmi();
    assert_eq!(cpu.next_dma_start(140), None);
}

#[test]
fn dma_sci_requests_cannot_start_before_the_input_edge() {
    let mut cpu = fixture();
    write(&mut cpu, 0x18c, 1);
    write(&mut cpu, 0x71, 1); // RXI
    write(&mut cpu, 0x1b0, 1);
    serial_start(&mut cpu, 0x12, 0); // external clock, receiver only
    assert_eq!(cpu.next_dma_start(0), None);
    for _ in 0..7 {
        cpu.serial_clock(true);
        assert_eq!(cpu.next_dma_start(0), None);
    }
    cpu.serial_clock(false);
    assert_eq!(cpu.next_dma_start(140), Some(140));
    write(&mut cpu, 0x71, 2); // TXI (TDR empty)
    write(&mut cpu, 2, 0x12); // disabling transmit restores TDRE
    assert_eq!(cpu.next_dma_start(147), Some(147));
    let status = read(&mut cpu, 4);
    write(&mut cpu, 4, status & !0x80); // TE off, TDR now full
    assert_eq!(cpu.next_dma_start(154), None);
    write(&mut cpu, 0x71, 3); // reserved
    assert_eq!(cpu.next_dma_start(154), None);
}

#[test]
fn deadlines_are_read_only_reloadable_and_follow_clock_gating() {
    let mut cpu = fixture();
    advance(&mut cpu, 14);
    write(&mut cpu, 0x80, 0xa560);
    write(&mut cpu, 0x80, 0x5aff);
    write(&mut cpu, 0x18c, 0x201);
    write(&mut cpu, 0x1b0, 1);
    serial_start(&mut cpu, 0x30, 0);
    let before = hash(&cpu);
    cpu.irq_horizon = 156;
    let query = |cpu: &Sh7604| {
        [
            cpu.next_watchdog_output_change(),
            cpu.next_dma_start(21),
            cpu.next_sci_edge(),
        ]
    };
    let expected = [Some(28), Some(21), Some(126)];
    assert_eq!(query(&cpu), expected);
    assert_eq!(query(&cpu), expected);
    assert_eq!(hash(&cpu), before);
    assert_eq!(cpu.irq_horizon, 156);

    let mut image = *cpu.state();
    cpu.save_scalars(&mut image);
    let mut restored = fixture();
    Sh7604::validate(&image, restored.config()).unwrap();
    restored.load_scalars(&image);
    assert_eq!(query(&restored), expected);
    restored.s.stage = Stage::Held;
    assert_eq!(query(&restored), [None; 3]);
    restored.s.stage = Stage::Sleep;
    assert_eq!(query(&restored), expected);
    write(&mut restored, 0x91, 0x10); // DMAC module stop in ordinary sleep
    assert_eq!(query(&restored), [Some(28), None, Some(126)]);
    write(&mut restored, 0x91, 0x80);
    assert_eq!(query(&restored), [None; 3]); // full standby
    restored.s.stage = Stage::Idle;
    restored.config.watchdog_pin = false;
    assert_eq!(query(&restored), [None, Some(21), Some(126)]);

    restored.config.watchdog_pin = true;
    restored.s.peripherals.clock = u64::MAX / 7;
    assert_eq!(restored.next_watchdog_output_change(), None);
    assert_eq!(restored.next_sci_edge(), None);
}

const WDT_INPUTS: Inputs = Inputs {
    reset: AsyncIn {
        level: 0,
        edge_id: 0,
        since: 0,
        released: None,
    },
    nmi: Inputs::NMI_HIGH,
    irl: Received {
        level: 15,
        edge_id: 0,
        since: 0,
    },
    external_break: Inputs::BREAK_LOW,
};

fn arm_watchdog(cpu: &mut Sh7604, reset: u32) {
    write(cpu, 0x82, 0x5a00 | reset);
    write(cpu, 0x80, 0x5aff);
    write(cpu, 0x80, 0xa560);
}

#[test]
fn watchdog_output_and_cause_survive_both_internal_reset_types() {
    const RISE: u64 = 14;
    const RELEASE: u64 = RISE + 512 * 7;
    const FALL: u64 = RISE + 128 * 7;
    for (mode, vector, status) in [(0x40, 0, 0xdf), (0x60, 8, 0xff)] {
        let mut cpu = fixture();
        arm_watchdog(&mut cpu, mode);
        let mut bus = DmaBus {
            request: None,
            answer: Access::Posted,
        };
        assert_eq!(cpu.next_watchdog_event(), Some(RISE));
        assert!(!cpu.service_watchdog(&mut bus, &WDT_INPUTS, RISE - 1));
        assert!(!cpu.watchdog_pin());
        assert!(cpu.service_watchdog(&mut bus, &WDT_INPUTS, RISE));
        assert_eq!(cpu.now(), RELEASE);
        assert_eq!(
            cpu.state().peripherals.watchdog_reset_is_manual(),
            mode == 0x60
        );
        assert!(cpu.watchdog_pin());
        assert_eq!(cpu.next_watchdog_output_change(), Some(FALL));

        let mut saved = *cpu.state();
        cpu.save_scalars(&mut saved);
        cpu.load_scalars(&saved);
        cpu.service_watchdog(&mut bus, &WDT_INPUTS, FALL - 1);
        assert!(cpu.watchdog_pin());
        cpu.service_watchdog(&mut bus, &WDT_INPUTS, FALL);
        assert!(!cpu.watchdog_pin());
        assert_eq!(cpu.next_watchdog_output_change(), None);
        let limit = |until| Limit {
            until,
            steps: u32::MAX,
        };
        assert_eq!(cpu.run(&mut bus, &WDT_INPUTS, limit(RELEASE)), Stop::Bound);
        assert!(bus.request.is_none());
        assert_eq!(
            cpu.run(&mut bus, &WDT_INPUTS, limit(RELEASE + 1)),
            Stop::Blocked
        );
        assert_eq!(bus.request.unwrap().addr, vector);
        assert_eq!(
            (
                read(&mut cpu, 0x80),
                read(&mut cpu, 0x81),
                read(&mut cpu, 0x83)
            ),
            (0x18, 0, status)
        );
        write(&mut cpu, 0x82, 0xa500);
        assert_eq!(read(&mut cpu, 0x83), status & 0x7f);
    }
}

#[test]
fn external_res_wins_at_overflow_and_during_the_pulse() {
    for at in [14, 14 + 35] {
        let mut cpu = fixture();
        arm_watchdog(&mut cpu, 0x60);
        let mut bus = DmaBus {
            request: None,
            answer: Access::Posted,
        };
        if at > 14 {
            assert!(cpu.service_watchdog(&mut bus, &WDT_INPUTS, 14));
            assert!(cpu.watchdog_pin());
        }
        let inputs = Inputs {
            reset: AsyncIn {
                level: 1,
                edge_id: 1,
                since: at,
                released: None,
            },
            ..WDT_INPUTS
        };
        cpu.run(
            &mut bus,
            &inputs,
            Limit {
                until: at + 1,
                steps: u32::MAX,
            },
        );
        assert!(cpu.s.stage.properties().held);
        assert!(!cpu.watchdog_pin()); // U-0330/1
        assert_eq!(read(&mut cpu, 0x83), 0x1f);
        assert_eq!(cpu.next_watchdog_output_change(), None);
    }
}

#[test]
fn standby_initializes_wdt_flags_and_keeps_count_and_divisor() {
    let mut cpu = fixture();
    arm_watchdog(&mut cpu, 0x60);
    write(&mut cpu, 0x80, 0xa543); // TME off before standby
    write(&mut cpu, 0x80, 0x5a61);
    write(&mut cpu, 0x91, 0x80);
    cpu.s.peripherals.enter_sleep();
    assert_eq!(
        (
            read(&mut cpu, 0x80),
            read(&mut cpu, 0x81),
            read(&mut cpu, 0x83)
        ),
        (0x1b, 0x61, 0x1f)
    );
}

#[test]
fn a_dormant_skip_cannot_advance_a_device_through_the_requested_edge() {
    let mut cpu = fixture();
    arm_watchdog(&mut cpu, 0);
    cpu.s.stage = Stage::Sleep;
    cpu.s.now = 14; // SLEEP's charged CPU edge; the peripheral is still at 0.
    cpu.skip_to(13);
    assert!(!cpu.watchdog_pin());
    assert_eq!(cpu.next_watchdog_output_change(), Some(14));
}

#[test]
fn watchdog_overflow_with_rste_clear_only_resets_the_timer() {
    let mut cpu = fixture();
    cpu.s.regs.r[0] = 0x1234;
    arm_watchdog(&mut cpu, 0);
    let mut bus = DmaBus {
        request: None,
        answer: Access::Posted,
    };

    assert!(!cpu.service_watchdog(&mut bus, &WDT_INPUTS, 14));
    assert!(cpu.watchdog_pin());
    assert_eq!(cpu.s.regs.r[0], 0x1234);
    assert!(!cpu.s.peripherals.watchdog_holding());
    // U-0330/1: WTCNT and WTCSR reset on the overflow clock.
    assert_eq!((read(&mut cpu, 0x80), read(&mut cpu, 0x81)), (0x18, 0));
    assert_eq!(read(&mut cpu, 0x83), 0x9f);
}

#[test]
fn late_watchdog_service_keeps_the_original_pulse_and_hold_deadlines() {
    const WRAP: u64 = 14;
    const FALL: u64 = WRAP + 128 * 7;
    const RELEASE: u64 = WRAP + 512 * 7;
    for (at, pin) in [(WRAP + 35, true), (FALL + 7, false)] {
        let mut cpu = fixture();
        arm_watchdog(&mut cpu, 0x40);
        let mut bus = DmaBus {
            request: None,
            answer: Access::Posted,
        };
        assert!(cpu.service_watchdog(&mut bus, &WDT_INPUTS, at));
        assert_eq!(cpu.watchdog_pin(), pin);
        assert_eq!(cpu.next_watchdog_output_change(), pin.then_some(FALL));
        assert_eq!(cpu.now(), RELEASE);
    }
}

#[test]
fn watchdog_service_gives_res_precedence_on_the_overflow_edge() {
    const WRAP: u64 = 14;
    let mut cpu = fixture();
    arm_watchdog(&mut cpu, 0x60);
    let mut bus = DmaBus {
        request: None,
        answer: Access::Posted,
    };
    let inputs = Inputs {
        reset: AsyncIn {
            level: 1,
            since: WRAP,
            edge_id: 1,
            released: None,
        },
        ..WDT_INPUTS
    };
    assert_eq!(cpu.next_watchdog_event(), Some(WRAP));
    assert!(!cpu.service_watchdog(&mut bus, &inputs, WRAP));
    assert!(!cpu.watchdog_pin());
    assert!(!cpu.s.peripherals.watchdog_holding());
    assert_eq!(read(&mut cpu, 0x83), 0x1f);
}

#[test]
fn internal_watchdog_reset_has_a_deadline_without_the_output_pin() {
    let mut cpu = fixture();
    cpu.config.watchdog_pin = false;
    arm_watchdog(&mut cpu, 0x40);
    assert_eq!(cpu.next_watchdog_output_change(), None);
    assert_eq!(cpu.next_watchdog_event(), Some(14));
}

#[test]
fn watchdog_hold_stops_other_peripheral_clocks() {
    const RELEASE: u64 = 14 + 512 * 7;
    let mut cpu = fixture();
    arm_watchdog(&mut cpu, 0x40);
    let mut bus = DmaBus {
        request: None,
        answer: Access::Posted,
    };
    assert!(cpu.service_watchdog(&mut bus, &WDT_INPUTS, 14));
    assert!(!cpu.service_watchdog(&mut bus, &WDT_INPUTS, RELEASE));
    assert_eq!((read(&mut cpu, 0x12), read(&mut cpu, 0x13)), (0, 0));
    advance(&mut cpu, RELEASE + 8 * 7);
    assert_eq!((read(&mut cpu, 0x12), read(&mut cpu, 0x13)), (0, 1));
}

#[test]
fn watchdog_service_invalidates_the_interrupt_horizon() {
    let mut cpu = fixture();
    arm_watchdog(&mut cpu, 0);
    let mut bus = DmaBus {
        request: None,
        answer: Access::Posted,
    };
    cpu.irq_horizon = 128 * 7;
    assert!(!cpu.service_watchdog(&mut bus, &WDT_INPUTS, 14));
    assert_eq!(cpu.irq_horizon, 0);
}

#[test]
fn changing_fast_paths_invalidates_the_interrupt_horizon() {
    let mut cpu = fixture();
    cpu.set_fast_paths(true);
    cpu.irq_horizon = 128 * 7;
    cpu.set_fast_paths(true);
    assert_eq!(cpu.irq_horizon, 128 * 7);
    cpu.set_fast_paths(false);
    assert_eq!(cpu.irq_horizon, 0);
}

// Exercise the real externally granted register effect, including invalidation.
fn calendar_io(cpu: &mut Sh7604, offset: u32, write: bool, value: u32, at: u64) -> u32 {
    cpu.io_effect(
        ProcessorRequest {
            master: cpu.config.master,
            addr: 0xffff_fe00 + offset,
            size: fixture_size(offset, write),
            kind: if write {
                top_bus::CycleKind::IoWrite
            } else {
                top_bus::CycleKind::IoRead
            },
            data: value,
            ..ProcessorRequest::default()
        },
        0,
        at,
        at,
    )
}

fn calendar_check(cpu: &Sh7604, floor: u64) {
    let before = hash(cpu);
    for _ in 0..2 {
        // dirty entry, then a clean hit; whole-selection check is internal.
        assert_eq!(cpu.calendar_dma_start(floor, ()), cpu.next_dma_start(floor));
        assert_eq!(cpu.calendar_sci_edge(()), cpu.next_sci_edge());
        assert_eq!(cpu.calendar_watchdog_event(()), cpu.next_watchdog_event());
    }
    assert_eq!(before, hash(cpu), "derived leaves entered canonical state");
}

#[test]
fn calendar_rearms_sleeping_dma_at_each_floor_and_on_sci_input() {
    let mut cpu = fixture();
    cpu.s.stage = Stage::Sleep;
    for (offset, value) in [(0x18c, 0x21), (0x19c, 0x61), (0x1b0, 9)] {
        calendar_io(&mut cpu, offset, true, value, 0);
    }
    calendar_check(&cpu, 0); // disabled -> first input after a clean hit
    cpu.sample_dreq(0, true, 21);
    cpu.sample_dreq(1, true, 49);
    for floor in 0..100 {
        calendar_check(&cpu, floor);
    }
    assert_eq!(cpu.calendar_dma_start(101, ()), Some(101)); // ready-since, not stale 42
    cpu.sample_dreq(0, false, 28); // removes the current minimum
    assert_eq!(cpu.calendar_dma_start(0, ()), Some(70));
    cpu.sample_dreq(1, false, 56); // latched edge survives level drop
    calendar_io(&mut cpu, 0x19c, true, 0, 0); // remove latched minimum
    calendar_check(&cpu, 0);
    assert_eq!(cpu.calendar_dma_start(0, ()), None);

    for (offset, value) in [
        (0x18c, 1),
        (0x71, 1),
        (0x1b0, 1),
        (0, 0x80),
        (1, 0),
        (2, 0x12),
    ] {
        calendar_io(&mut cpu, offset, true, value, 0);
    }
    for _ in 0..7 {
        calendar_check(&cpu, 0);
        assert_eq!(cpu.calendar_dma_start(0, ()), None);
        cpu.serial_clock(true);
    }
    cpu.serial_clock(false);
    calendar_check(&cpu, 140);
    assert_eq!(cpu.calendar_dma_start(140, ()), Some(140));
}

#[test]
fn calendar_retimes_sci_watchdog_and_rebuilds_after_reload_and_policy_change() {
    let mut cpu = fixture();
    calendar_check(&cpu, 0);
    for (offset, value) in [(0, 0x80), (1, 3), (2, 0x20), (3, 1)] {
        calendar_io(&mut cpu, offset, true, value, 0);
    }
    let status = calendar_io(&mut cpu, 4, false, 0, 0);
    calendar_io(&mut cpu, 4, true, status & !0x80, 0);
    let late = cpu.calendar_sci_edge(()).unwrap();
    cpu.service_peripherals(40 * 7);
    calendar_check(&cpu, 280);
    calendar_io(&mut cpu, 1, true, 0, 40 * 7); // earlier expiry after a cached later edge
    assert_eq!(cpu.calendar_sci_edge(()), Some(41 * 7));
    assert!(41 * 7 < late);
    for at in [41 * 7 - 1, 41 * 7, 41 * 7 + 1] {
        cpu.service_peripherals(at);
        calendar_check(&cpu, at);
    }
    calendar_io(&mut cpu, 0x80, true, 0x5aff, 42 * 7);
    calendar_io(&mut cpu, 0x80, true, 0xa560, 42 * 7);
    assert_eq!(cpu.calendar_watchdog_event(()), Some(44 * 7));
    let saved = *cpu.state();
    for at in [44 * 7 - 1, 44 * 7, 44 * 7 + 1, (44 + 128) * 7] {
        cpu.service_peripherals(at);
        calendar_check(&cpu, at);
    }
    cpu.load_scalars(&saved);
    calendar_check(&cpu, 0);
    cpu.set_fast_paths(false);
    calendar_check(&cpu, 0);
    cpu.set_fast_paths(true);
    calendar_check(&cpu, 0);
    calendar_io(&mut cpu, 0x91, true, 0x11, 42 * 7); // stop SCI and DMA
    calendar_check(&cpu, 0);
    assert_eq!(cpu.calendar_sci_edge(()), None);
}

#[cfg(all(
    not(feature = "calendar-reference"),
    any(debug_assertions, feature = "calendar-verify")
))]
#[test]
#[should_panic(expected = "DMAC calendar selection")]
fn calendar_mutant_omits_dreq_invalidation() {
    let mut cpu = fixture();
    calendar_io(&mut cpu, 0x18c, true, 0x21, 0);
    calendar_io(&mut cpu, 0x1b0, true, 1, 0);
    assert_eq!(cpu.calendar_dma_start(0, ()), None);
    let stale = cpu.calendar.dma.get();
    cpu.sample_dreq(0, true, 0);
    cpu.calendar.dma.set(stale); // deliberately omit invalidation
    let _ = cpu.calendar_dma_start(0, ());
}

#[cfg(all(
    not(feature = "calendar-reference"),
    any(debug_assertions, feature = "calendar-verify")
))]
#[test]
#[should_panic(expected = "SCI calendar")]
fn calendar_mutant_omits_sci_rewrite_invalidation() {
    let mut cpu = fixture();
    assert_eq!(cpu.calendar_sci_edge(()), None);
    let stale = cpu.calendar.sci.get();
    for (offset, value) in [(0, 0x80), (1, 0), (2, 0x20), (3, 1)] {
        calendar_io(&mut cpu, offset, true, value, 0);
    }
    let status = calendar_io(&mut cpu, 4, false, 0, 0);
    calendar_io(&mut cpu, 4, true, status & !0x80, 0);
    cpu.calendar.sci.set(stale);
    let _ = cpu.calendar_sci_edge(());
}

#[cfg(all(
    not(feature = "calendar-reference"),
    any(debug_assertions, feature = "calendar-verify")
))]
#[test]
#[should_panic(expected = "watchdog calendar")]
fn calendar_mutant_omits_watchdog_rewrite_invalidation() {
    let mut cpu = fixture();
    assert_eq!(cpu.calendar_watchdog_event(()), None);
    let stale = cpu.calendar.watchdog.get();
    calendar_io(&mut cpu, 0x80, true, 0x5aff, 0);
    calendar_io(&mut cpu, 0x80, true, 0xa560, 0);
    cpu.calendar.watchdog.set(stale);
    let _ = cpu.calendar_watchdog_event(());
}
