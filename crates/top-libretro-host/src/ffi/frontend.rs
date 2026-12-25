// SPDX-License-Identifier: MPL-2.0
use std::{
    ffi::CString,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::LazyLock,
    time::Instant,
};

use top_host_api::{
    DevicePath, DomainId, Effect, EffectKind, EffectSink, ExecutionPhase, Level, MessageLevel,
    MessageTarget, MessageType, RumbleMotor, SourceId, Time,
};
use top_libretro_abi as abi;

use super::{Callbacks, Message, PORT_COUNT, callback, string};

pub(super) fn ffi_boundary<T>(default: T, f: impl FnOnce() -> T) -> T {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(value) => value,
        Err(payload) => {
            // A custom panic payload could itself panic when dropped.
            std::mem::forget(payload);
            default
        }
    }
}

pub(super) fn duration_ms(frames: u32, av: Option<top_host_api::AvInfo>) -> u32 {
    av.map_or_else(
        || frames.saturating_mul(16),
        |av| {
            let fps = av.fps;
            let millis = u128::from(frames) * 1_000 * u128::from(fps.denominator.get())
                / u128::from(fps.numerator);
            u32::try_from(millis).unwrap_or(u32::MAX)
        },
    )
}

pub(super) fn queue_message(ctx: &mut Callbacks, message: Message) {
    // Load and menu notifications remain available through messages().
    // FrameOutputs only carries edges produced while a frame is running.
    let Some(control) = ctx.control else {
        ctx.messages.push(message);
        return;
    };
    if control.phase == ExecutionPhase::Speculative {
        return;
    }
    ctx.pending_messages.push(top_host_api::Message {
        text: message.text.clone(),
        duration_ms: message.duration,
        priority: message.priority,
        level: match message.level {
            0 => MessageLevel::Debug,
            2 => MessageLevel::Warn,
            3 => MessageLevel::Error,
            _ => MessageLevel::Info,
        },
        target: match message.target {
            abi::RETRO_MESSAGE_TARGET_OSD => MessageTarget::Osd,
            abi::RETRO_MESSAGE_TARGET_LOG => MessageTarget::Log,
            _ => MessageTarget::All,
        },
        kind: match message.kind {
            abi::RETRO_MESSAGE_TYPE_NOTIFICATION_ALT => MessageType::NotificationAlt,
            abi::RETRO_MESSAGE_TYPE_STATUS => MessageType::Status,
            abi::RETRO_MESSAGE_TYPE_PROGRESS => MessageType::Progress,
            _ => MessageType::Notification,
        },
        progress: message.progress,
    });
    ctx.messages.push(message);
}

pub(super) fn stage_messages(
    messages: &mut Vec<top_host_api::Message>,
    phase: ExecutionPhase,
    frame: u64,
    out: &mut dyn EffectSink,
) {
    let pending = messages.drain(..);
    if phase != ExecutionPhase::Speculative {
        // Hosted cores expose no emulated clock. Stamp the host's frame cut.
        let time = Time {
            domain: DomainId::default(),
            edge: frame,
        };
        for (message, ordinal) in pending.zip(0..=u16::MAX) {
            out.stage(Effect {
                time,
                source: SourceId(0),
                ordinal,
                kind: EffectKind::Message(message),
            });
        }
    }
}

pub(super) fn frame_time(av: Option<top_host_api::AvInfo>, reference: i64) -> i64 {
    if reference != 0 {
        return reference;
    }
    av.map_or(16_667, |av| {
        let fps = av.fps;
        let numerator = 1_000_000 * u128::from(fps.denominator.get());
        let divisor = u128::from(fps.numerator);
        i64::try_from((numerator + divisor / 2) / divisor).unwrap_or(i64::MAX)
    })
}

pub(super) fn hardware_name(request: abi::HwRenderCallback) -> String {
    let (major, minor) = (request.version_major, request.version_minor);
    match request.context_type.0 {
        abi::RETRO_HW_CONTEXT_NONE => "No hardware context".into(),
        abi::RETRO_HW_CONTEXT_OPENGL if major != 0 => format!("OpenGL {major}.{minor}"),
        abi::RETRO_HW_CONTEXT_OPENGL => "OpenGL".into(),
        abi::RETRO_HW_CONTEXT_OPENGL_CORE => format!("OpenGL Core {major}.{minor}"),
        abi::RETRO_HW_CONTEXT_OPENGLES2 => "OpenGL ES 2.0".into(),
        abi::RETRO_HW_CONTEXT_OPENGLES3 => "OpenGL ES 3.0".into(),
        abi::RETRO_HW_CONTEXT_OPENGLES_VERSION => format!("OpenGL ES {major}.{minor}"),
        abi::RETRO_HW_CONTEXT_VULKAN => "Vulkan".into(),
        abi::RETRO_HW_CONTEXT_D3D9 => "Direct3D 9".into(),
        abi::RETRO_HW_CONTEXT_D3D10 => "Direct3D 10".into(),
        abi::RETRO_HW_CONTEXT_D3D11 => "Direct3D 11".into(),
        abi::RETRO_HW_CONTEXT_D3D12 => "Direct3D 12".into(),
        id => format!("Hardware context {id} ({major}.{minor})"),
    }
}

pub(super) unsafe extern "C" fn set_rumble_state(
    port: u32,
    effect: abi::RumbleEffect,
    strength: u16,
) -> bool {
    callback(false, |ctx| {
        if port >= PORT_COUNT {
            return false;
        }
        let motor = match effect.0 {
            abi::RETRO_RUMBLE_STRONG => RumbleMotor::Strong,
            abi::RETRO_RUMBLE_WEAK => RumbleMotor::Weak,
            _ => return false,
        };
        let at = DevicePath::port(port);
        let level = Level::Rumble {
            at,
            motor,
            strength,
        };
        if let Some(old) = ctx.levels.iter_mut().find(
            |old| matches!(old, Level::Rumble { at: p, motor: m, .. } if *p == at && *m == motor),
        ) {
            *old = level;
        } else {
            ctx.levels.push(level);
        }
        true
    })
}

pub(super) unsafe extern "C" fn set_led_state(led: i32, state: i32) {
    callback((), |ctx| {
        ctx.leds.insert(led, state);
        if let Ok(index) = u32::try_from(led) {
            let level = Level::Led {
                index,
                on: state != 0,
            };
            if let Some(old) = ctx
                .levels
                .iter_mut()
                .find(|old| matches!(old, Level::Led { index: i, .. } if *i == index))
            {
                *old = level;
            } else {
                ctx.levels.push(level);
            }
        }
    });
}

pub(super) const PERF: abi::PerfCallback = abi::PerfCallback {
    get_time_usec: Some(get_time_usec),
    get_cpu_features: Some(get_cpu_features),
    get_perf_counter: Some(get_perf_counter),
    perf_register: Some(perf_register),
    perf_start: Some(perf_start),
    perf_stop: Some(perf_stop),
    perf_log: Some(perf_log),
};

static EPOCH: LazyLock<Instant> = LazyLock::new(Instant::now);

unsafe extern "C" fn get_time_usec() -> i64 {
    ffi_boundary(0, || {
        i64::try_from(EPOCH.elapsed().as_micros()).unwrap_or(i64::MAX)
    })
}

unsafe extern "C" fn get_perf_counter() -> u64 {
    ffi_boundary(0, ticks)
}

fn ticks() -> u64 {
    u64::try_from(EPOCH.elapsed().as_nanos()).unwrap_or(u64::MAX)
}

unsafe extern "C" fn get_cpu_features() -> u64 {
    ffi_boundary(0, || 0)
}

unsafe extern "C" fn perf_register(counter: *mut abi::PerfCounter) {
    ffi_boundary((), || {
        // SAFETY: the core lends the counter for this call, or passes null.
        if let Some(counter) = unsafe { counter.as_mut() } {
            counter.registered = true;
        }
    });
}

unsafe extern "C" fn perf_start(counter: *mut abi::PerfCounter) {
    ffi_boundary((), || {
        // SAFETY: the core lends the counter for this call, or passes null.
        if let Some(counter) = unsafe { counter.as_mut() }.filter(|counter| counter.registered) {
            counter.start = ticks();
            counter.call_cnt = counter.call_cnt.saturating_add(1);
        }
    });
}

unsafe extern "C" fn perf_stop(counter: *mut abi::PerfCounter) {
    ffi_boundary((), || {
        // SAFETY: the core lends the counter for this call, or passes null.
        if let Some(counter) = unsafe { counter.as_mut() }.filter(|counter| counter.registered) {
            counter.total = counter
                .total
                .saturating_add(ticks().saturating_sub(counter.start));
            // Copy the sample for logging so the host need not retain any
            // reference into the foreign image.
            callback((), |ctx| {
                if ctx.config.log.is_some() && !counter.ident.is_null() {
                    ctx.perf_samples
                        .insert(string(counter.ident), (counter.call_cnt, counter.total));
                }
            });
        }
    });
}

unsafe extern "C" fn perf_log() {
    callback((), |ctx| {
        let Some(log) = ctx.config.log else { return };
        for (name, &(calls, total)) in &ctx.perf_samples {
            if let Ok(message) = CString::new(format!("{name}: {calls} calls, {total} ns")) {
                // SAFETY: the static format has one matching C-string argument.
                unsafe { log(abi::LogLevel::Info, c"%s\n".as_ptr(), message.as_ptr()) };
            }
        }
    });
}
