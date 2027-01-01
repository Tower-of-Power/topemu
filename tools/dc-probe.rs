use sha2::{Digest, Sha256};
use std::{env, fs, num::NonZeroU64};
use top_bus::{DevicePath, av::*};
use top_core::{Play, RunOutcome};
use top_machine_dc::*;
use top_state::file::{FillProfile, PowerOn};
use top_time::civil::CivilTime;
fn init() -> i32 {
    unsafe {
        // Linux perf_event_attr v0, hardware instructions, user space only.
        let mut attr = [0u64; 8];
        attr[0] = 64 << 32;
        attr[1] = 1;
        attr[5] = 0x60;
        let fd = libc::syscall(libc::SYS_perf_event_open, attr.as_ptr(), 0, -1, -1, 0) as i32;
        assert!(fd >= 0);
        fd
    }
}
fn ins(fd: i32) -> u64 {
    let mut val = 0u64;
    assert_eq!(
        unsafe { libc::read(fd, (&mut val as *mut u64).cast(), 8) },
        8
    );
    val
}
#[derive(Default)]
struct Output {
    pixels: Vec<PixelCode>,
    pcm: Vec<[i16; 2]>,
}
impl FrameSink for Output {
    fn span(&mut self, _: Span, c: &[PixelCode]) {
        self.pixels.extend_from_slice(c)
    }
    fn pcm(&mut self, b: PcmBatch) {
        self.pcm.extend_from_slice(b.frames)
    }
}
fn main() {
    let disc = true;
    let last: u64 = env::args().nth(2).unwrap().parse().unwrap();
    let mut sums = (Sha256::new(), Sha256::new());
    let discs = if disc {
        DiscSet::new(Box::new([top_disc::open_chd(
            &fs::read(env::args().nth(1).unwrap()).unwrap(),
        )
        .unwrap()]))
        .unwrap()
    } else {
        DiscSet::default()
    };
    let setup = Setup {
        profile: ConsoleProfile::retail(ConsoleRegion::NorthAmerica),
        boot: fs::read(env::var("DC_BOOT").unwrap()).unwrap().into(),
        flash: None,
        discs,
        date: CivilTime::new(1_000_000_000).unwrap(),
        power: PowerOn {
            seed: 0,
            profile: FillProfile::Zeros,
        },
    };
    let mut s = Dc::power_on(setup, NonZeroU64::MIN).unwrap();
    let (mut scratch, mut cache) = s.hash_tools();
    let mut slot = s.slot();
    let mut out = Output::default();
    let fd = init();
    for k in 1u64..=last {
        let f = k - 1;
        let mut pad = ControllerCondition::idle();
        if disc && (960..3400).contains(&f) && f % 48 < 6 {
            pad.buttons &= !(if f < 2220 {
                ControllerCondition::START
            } else {
                ControllerCondition::A
            });
        }
        s.dc_set_controller(DevicePath::port(0), Some(pad)).unwrap();
        out.pixels.clear();
        out.pcm.clear();
        let field = s.dc_fields_completed();
        let start = s.cut().edge;
        let before = ins(fd);
        while s.dc_fields_completed() == field {
            let target = s.dc_field_candidate().unwrap();
            assert_eq!(
                s.run_dc_with_output(&mut Play, target, &mut slot, &mut out),
                RunOutcome::Reached(target)
            );
        }
        let count = ins(fd) - before;
        let whole = (
            Sha256::digest(
                out.pixels
                    .iter()
                    .flat_map(|p| p.0.to_le_bytes())
                    .collect::<Vec<_>>(),
            ),
            Sha256::digest(
                out.pcm
                    .iter()
                    .flatten()
                    .flat_map(|p| p.to_le_bytes())
                    .collect::<Vec<_>>(),
            ),
        );
        println!(
            "D {k} {:.16} {:.16}",
            format!("{:x}", whole.0),
            format!("{:x}", whole.1)
        );
        if matches!(k, 241 | 1351 | 2251 | 3361 | 3601) {
            sums = (Sha256::new(), Sha256::new());
        }
        sums.0.update(whole.0);
        sums.1.update(whole.1);
        if matches!(k, 300 | 1380 | 2280 | 3420 | 3660) {
            println!(
                "W {k} {:x} {:x}",
                sums.0.clone().finalize(),
                sums.1.clone().finalize()
            );
        }
        if (disc && matches!(k,241..=300|1351..=1380|2251..=2280|3361..=3420|3601..=3660))
            || (!disc && matches!(k,1..=60|421..=450))
        {
            let pix = out
                .pixels
                .iter()
                .flat_map(|p| p.0.to_le_bytes())
                .collect::<Vec<_>>();
            let pcm = out
                .pcm
                .iter()
                .flatten()
                .flat_map(|p| p.to_le_bytes())
                .collect::<Vec<_>>();
            println!(
                "F {k} {count} {} {} {:x} {:x}",
                s.cut().edge - start,
                pix.len(),
                Sha256::digest(&pix),
                Sha256::digest(&pcm)
            );
        }
        if k % 60 == 0 || k == 450 {
            println!(
                "H {k} {:?}",
                s.state_hash(&mut scratch, &mut cache).unwrap()
            );
        }
    }
    println!("H {:?}", s.state_hash(&mut scratch, &mut cache).unwrap());
}
