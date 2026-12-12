// SPDX-License-Identifier: MPL-2.0
//! Synthetic ADR-0010 rendezvous benchmark for x86-64 Linux.

use std::{
    arch::asm,
    hint::{black_box, spin_loop},
    io,
    sync::{
        Barrier,
        atomic::{AtomicU32, AtomicU64, Ordering::*},
    },
    thread,
    time::{Duration, Instant},
};

const SPINS: usize = 64;
const SLEEPING: u32 = 1 << 31;
const CAPACITY: u32 = 8;
const SAMPLE_EVERY: u32 = 256;

// Each direction has one writer. Publish the exclusive horizon and an
// encoded access (synthetic address, lane and data) as one logical message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Record {
    horizon: u64,
    access: u64,
}

impl Record {
    fn new(horizon: u64) -> Self {
        Self {
            horizon,
            access: ((horizon & 0x00ff_ffff) << 32) | (3 << 16) | (horizon & 0xffff),
        }
    }
}

#[repr(align(64))]
#[derive(Default)]
struct Slot {
    horizon: AtomicU64,
    access: AtomicU64,
    stamp: AtomicU64,
}

impl Slot {
    fn write<const SAMPLE: bool>(&self, record: Record, seq: u32, epoch: Instant) {
        self.horizon.store(record.horizon, Relaxed);
        self.access.store(record.access, Relaxed);
        if SAMPLE && seq % SAMPLE_EVERY == 0 {
            self.stamp.store(epoch.elapsed().as_nanos() as u64, Relaxed);
        }
    }

    fn read<const SAMPLE: bool>(
        &self,
        seq: u32,
        epoch: Instant,
        stats: &mut ReceiveStats,
    ) -> Record {
        if SAMPLE && seq % SAMPLE_EVERY == 0 {
            let receipt = epoch.elapsed().as_nanos() as u64;
            stats.stamps.push(receipt - self.stamp.load(Relaxed));
        }
        Record {
            horizon: self.horizon.load(Relaxed),
            access: self.access.load(Relaxed),
        }
    }
}

#[repr(align(64))]
#[derive(Default)]
struct Cursor(AtomicU32);

#[derive(Default)]
struct Mailbox<const PARK: bool> {
    seq: Cursor,
    slot: Slot,
}

#[derive(Default)]
struct Ring {
    head: Cursor,
    tail: Cursor,
    slots: [Slot; CAPACITY as usize],
}

#[derive(Default)]
struct ReceiveStats {
    stamps: Vec<u64>,
    waits: u64,
}

trait Lane: Default + Sync {
    fn send<const SAMPLE: bool>(&self, seq: u32, record: Record, epoch: Instant);
    fn recv<const SAMPLE: bool>(
        &self,
        seq: u32,
        epoch: Instant,
        stats: &mut ReceiveStats,
    ) -> Record;
}

impl<const PARK: bool> Lane for Mailbox<PARK> {
    fn send<const SAMPLE: bool>(&self, seq: u32, record: Record, epoch: Instant) {
        self.slot.write::<SAMPLE>(record, seq, epoch);
        // The reply/next grant acknowledges consumption before this slot
        // can be overwritten. For futex parking, the exchange also consumes
        // the reader's sleep bit even when the wake races the wait syscall.
        if PARK {
            if self.seq.0.swap(seq, AcqRel) & SLEEPING != 0 {
                futex(&self.seq.0, libc::FUTEX_WAKE | libc::FUTEX_PRIVATE_FLAG, 1)
                    .expect("futex wake");
            }
        } else {
            self.seq.0.store(seq, Release);
        }
    }

    fn recv<const SAMPLE: bool>(
        &self,
        seq: u32,
        epoch: Instant,
        stats: &mut ReceiveStats,
    ) -> Record {
        if PARK {
            let mut observed = self.seq.0.load(Acquire);
            for _ in 0..SPINS {
                if observed == seq {
                    break;
                }
                spin_loop();
                observed = self.seq.0.load(Acquire);
            }
            if observed != seq {
                let sleeping = (seq - 1) | SLEEPING;
                // The sequence check and arming the sleep bit are atomic.
                // EAGAIN means the sender already advanced the sequence.
                if self
                    .seq
                    .0
                    .compare_exchange(seq - 1, sleeping, AcqRel, Acquire)
                    .is_ok()
                {
                    while self.seq.0.load(Acquire) != seq {
                        stats.waits += 1;
                        match futex(
                            &self.seq.0,
                            libc::FUTEX_WAIT | libc::FUTEX_PRIVATE_FLAG,
                            sleeping,
                        ) {
                            Ok(()) => {}
                            Err(err)
                                if matches!(
                                    err.raw_os_error(),
                                    Some(libc::EAGAIN | libc::EINTR)
                                ) => {}
                            Err(err) => panic!("futex wait: {err}"),
                        }
                    }
                }
            }
        } else {
            while self.seq.0.load(Acquire) != seq {
                spin_loop();
            }
        }
        self.slot.read::<SAMPLE>(seq, epoch, stats)
    }
}

impl Lane for Ring {
    fn send<const SAMPLE: bool>(&self, seq: u32, record: Record, epoch: Instant) {
        while seq - self.tail.0.load(Acquire) > CAPACITY {
            spin_loop();
        }
        self.slots[(seq % CAPACITY) as usize].write::<SAMPLE>(record, seq, epoch);
        self.head.0.store(seq, Release);
    }

    fn recv<const SAMPLE: bool>(
        &self,
        seq: u32,
        epoch: Instant,
        stats: &mut ReceiveStats,
    ) -> Record {
        while self.head.0.load(Acquire) < seq {
            spin_loop();
        }
        let record = self.slots[(seq % CAPACITY) as usize].read::<SAMPLE>(seq, epoch, stats);
        self.tail.0.store(seq, Release);
        record
    }
}

fn futex(word: &AtomicU32, operation: libc::c_int, value: u32) -> io::Result<()> {
    // SAFETY: the aligned atomic lives through the call, and WAIT/WAKE only
    // use its address as the futex word. WAIT has no timeout.
    let result = unsafe {
        libc::syscall(
            libc::SYS_futex,
            word.as_ptr(),
            operation,
            value,
            std::ptr::null::<libc::timespec>(),
        )
    };
    if result == -1 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

fn pin(cpu: usize) -> io::Result<()> {
    // SAFETY: initialize the bounded CPU set and pass its address and size.
    let result = unsafe {
        let mut set = std::mem::zeroed::<libc::cpu_set_t>();
        libc::CPU_SET(cpu, &mut set);
        libc::sched_setaffinity(0, std::mem::size_of_val(&set), &set)
    };
    if result == -1 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

#[inline(always)]
fn private_work(iterations: u32, seed: u64) -> u64 {
    if iterations == 0 {
        return seed;
    }

    let mut first = seed;
    let mut second = seed.rotate_left(13);
    let mut third = seed.rotate_left(29);
    let mut fourth = seed.rotate_left(41);
    // SAFETY: only register arithmetic, with a nonzero loop count.
    // Eight ALU instructions, a decrement and a branch per iteration.
    unsafe {
        asm!(
            "2:",
            "add {first}, 3",
            "add {second}, 5",
            "add {third}, 7",
            "add {fourth}, 11",
            "xor {first}, 17",
            "xor {second}, 19",
            "xor {third}, 23",
            "xor {fourth}, 29",
            "dec {count:e}",
            "jnz 2b",
            first = inout(reg) first,
            second = inout(reg) second,
            third = inout(reg) third,
            fourth = inout(reg) fourth,
            count = inout(reg) iterations => _,
            options(nomem, nostack, pure),
        );
    }
    first ^ second ^ third ^ fourth
}

struct Config {
    cpu: [usize; 2],
    work: [u32; 2],
    warmup: u32,
    joins: u32,
}

fn follow<L: Lane, const SAMPLE: bool>(
    grant: &L,
    reply: &L,
    seq: u32,
    epoch: Instant,
    stats: &mut ReceiveStats,
    work: u32,
    state: u64,
) -> u64 {
    let record = grant.recv::<SAMPLE>(seq, epoch, stats);
    let state = black_box(private_work(work, state ^ record.access));
    reply.send::<SAMPLE>(seq, Record::new(record.horizon + 1), epoch);
    state
}

fn exchange<L: Lane, const SAMPLE: bool>(config: &Config) {
    // Preflight both CPU selections before starting a peer that may spin.
    pin(config.cpu[1]).expect("pin worker CPU");
    pin(config.cpu[0]).expect("pin coordinator");
    let grant = L::default();
    let reply = L::default();
    let start = Barrier::new(2);
    let epoch = Instant::now();

    let (elapsed, mut at_a, mut at_b) = thread::scope(|scope| {
        let worker = scope.spawn(|| {
            let pinned = pin(config.cpu[1]);
            let mut stats = ReceiveStats::default();
            if SAMPLE {
                stats
                    .stamps
                    .reserve((config.joins / SAMPLE_EVERY + 1) as usize);
            }
            start.wait();
            pinned.expect("pin worker");
            let mut state = 0;
            for seq in 1..=config.warmup {
                state = follow::<L, false>(
                    &grant,
                    &reply,
                    seq,
                    epoch,
                    &mut stats,
                    config.work[1],
                    state,
                );
            }
            stats.waits = 0;
            for seq in config.warmup + 1..=config.warmup + config.joins {
                state = follow::<L, SAMPLE>(
                    &grant,
                    &reply,
                    seq,
                    epoch,
                    &mut stats,
                    config.work[1],
                    state,
                );
            }
            black_box(state);
            stats
        });

        let mut stats = ReceiveStats::default();
        if SAMPLE {
            stats
                .stamps
                .reserve((config.joins / SAMPLE_EVERY + 1) as usize);
        }
        start.wait();
        let mut state = 0;
        let mut next = Record::new(1);
        for seq in 1..=config.warmup {
            grant.send::<false>(seq, next, epoch);
            state = black_box(private_work(config.work[0], state ^ next.access));
            next = reply.recv::<false>(seq, epoch, &mut stats);
        }
        stats.waits = 0;
        let begin = Instant::now();
        for seq in config.warmup + 1..=config.warmup + config.joins {
            grant.send::<SAMPLE>(seq, next, epoch);
            state = black_box(private_work(config.work[0], state ^ next.access));
            next = reply.recv::<SAMPLE>(seq, epoch, &mut stats);
        }
        let elapsed = begin.elapsed();
        assert_eq!(
            next,
            Record::new(u64::from(config.warmup + config.joins) + 1)
        );
        black_box(state);
        (elapsed, stats, worker.join().expect("benchmark worker"))
    });

    print!(
        "{:.3},{},{}",
        ns_per_join(elapsed, config),
        at_a.waits,
        at_b.waits
    );
    if SAMPLE {
        for stats in [&mut at_b, &mut at_a] {
            stats.stamps.sort_unstable();
            let count = stats.stamps.len();
            let mean = stats.stamps.iter().sum::<u64>() as f64 / count as f64;
            let p99 = stats.stamps[(99 * count).div_ceil(100) - 1];
            print!(",{mean:.3},{p99}");
        }
    }
    println!();
}

fn ns_per_join(elapsed: Duration, config: &Config) -> f64 {
    elapsed.as_nanos() as f64 / f64::from(config.joins)
}

fn control(config: &Config) {
    let start = Barrier::new(2);
    let run = |side: usize| {
        let pinned = pin(config.cpu[side]);
        start.wait();
        pinned.expect("pin control thread");
        let mut state = 0;
        for seq in 1..=config.warmup {
            state = black_box(private_work(
                config.work[side],
                state ^ Record::new(seq.into()).access,
            ));
        }
        start.wait();
        let begin = Instant::now();
        for seq in config.warmup + 1..=config.warmup + config.joins {
            state = black_box(private_work(
                config.work[side],
                state ^ Record::new(seq.into()).access,
            ));
        }
        let elapsed = begin.elapsed();
        black_box(state);
        ns_per_join(elapsed, config)
    };

    let (a, b) = thread::scope(|scope| {
        let worker = scope.spawn(|| run(1));
        (run(0), worker.join().expect("control worker"))
    });
    println!("{a:.3},{b:.3}");
}

fn serial_control(config: &Config) {
    pin(config.cpu[0]).expect("pin serial control");
    let mut state = [0; 2];
    let mut run = |seq| {
        let access = Record::new(seq).access;
        for (value, work) in state.iter_mut().zip(config.work) {
            *value = black_box(private_work(work, *value ^ access));
        }
    };

    for seq in 1..=config.warmup {
        run(u64::from(seq));
    }
    let begin = Instant::now();
    for seq in config.warmup + 1..=config.warmup + config.joins {
        run(u64::from(seq));
    }
    println!("{:.3}", ns_per_join(begin.elapsed(), config));
    black_box(state);
}

fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    assert_eq!(
        args.len(),
        8,
        "usage: join-bench spin|futex|ring|control|serial CPU_A CPU_B INSNS_A INSNS_B WARMUP JOINS batch|sample"
    );
    let number = |i: usize| args[i].parse::<u32>().expect("nonnegative integer");
    let instructions = [number(3), number(4)];
    assert!(instructions.iter().all(|n| n % 10 == 0));
    let config = Config {
        cpu: [number(1) as usize, number(2) as usize],
        work: instructions.map(|n| n / 10),
        warmup: number(5),
        joins: number(6),
    };
    assert!(
        config
            .cpu
            .iter()
            .all(|&cpu| cpu < libc::CPU_SETSIZE as usize)
    );
    assert_ne!(config.cpu[0], config.cpu[1]);
    assert!(
        config.joins > 0
            && u64::from(config.warmup) + u64::from(config.joins) < u64::from(SLEEPING)
    );
    let sample = match args[7].as_str() {
        "batch" => false,
        "sample" => true,
        _ => panic!("use batch or sample"),
    };
    assert!(!sample || config.joins >= SAMPLE_EVERY);

    match (args[0].as_str(), sample) {
        ("spin", false) => exchange::<Mailbox<false>, false>(&config),
        ("spin", true) => exchange::<Mailbox<false>, true>(&config),
        ("futex", false) => exchange::<Mailbox<true>, false>(&config),
        ("futex", true) => exchange::<Mailbox<true>, true>(&config),
        ("ring", false) => exchange::<Ring, false>(&config),
        ("ring", true) => exchange::<Ring, true>(&config),
        ("control", false) => control(&config),
        ("serial", false) => serial_control(&config),
        _ => panic!("unknown mode or control requested in sample mode"),
    }
}
