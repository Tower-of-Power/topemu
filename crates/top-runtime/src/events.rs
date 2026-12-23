// SPDX-License-Identifier: MPL-2.0
use crate::{Discontinuity, Event};
use std::{
    collections::VecDeque,
    sync::{Arc, Condvar, Mutex, Weak, mpsc},
};

const CAPACITY: usize = 64;

#[derive(Default)]
struct State {
    pending: VecDeque<Event>,
    closed: bool,
    stalls: u64,
}

#[derive(Default)]
struct Queue {
    state: Mutex<State>,
    changed: Condvar,
}

pub(crate) struct EventSender(Arc<Queue>);
/// Ends the queue from outside, so a sender never waits for a host that has
/// stopped reading.
pub(crate) struct EventCloser(Weak<Queue>);

impl EventCloser {
    pub(crate) fn close(&self) {
        if let Some(queue) = self.0.upgrade() {
            queue.close();
        }
    }
}

/// Single consumer of the runtime's ordered events.
pub struct EventReceiver(Arc<Queue>);

pub(crate) fn channel() -> (EventSender, EventReceiver) {
    let queue = Arc::new(Queue::default());
    (EventSender(Arc::clone(&queue)), EventReceiver(queue))
}

impl Queue {
    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn close(&self) {
        self.lock().closed = true;
        self.changed.notify_all();
    }
}

impl EventSender {
    pub(crate) fn closer(&self) -> EventCloser {
        EventCloser(Arc::downgrade(&self.0))
    }

    pub(crate) fn send(&self, event: Event) {
        let mut state = self.0.lock();
        // A slow observer may miss a field. Never park the emulation thread
        // on a performance sample or take the last slot for a command reply.
        if matches!(event, Event::Performance(_)) && state.pending.len() >= CAPACITY - 1 {
            return;
        }
        // Keep the new snapshot at its actual position relative to replies.
        let prior = match event {
            Event::Audio(_) => state
                .pending
                .iter()
                .position(|old| matches!(old, Event::Audio(_))),
            Event::SaveFailed(ref error) => state.pending.iter().position(|old| {
                matches!(old, Event::SaveFailed(prior)
                    if crate::save_error_path(prior) == crate::save_error_path(error))
            }),
            Event::Discontinuity(Discontinuity::Slip { .. }) => state
                .pending
                .iter()
                .position(|old| matches!(old, Event::Discontinuity(Discontinuity::Slip { .. }))),
            _ => None,
        };
        if let Some(index) = prior {
            state.pending.remove(index);
        }
        if state.pending.len() == CAPACITY && !state.closed {
            state.stalls += 1;
        }
        let mut state = self
            .0
            .changed
            .wait_while(state, |s| s.pending.len() == CAPACITY && !s.closed)
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !state.closed {
            state.pending.push_back(event);
            self.0.changed.notify_all();
        }
    }
}

impl Drop for EventSender {
    fn drop(&mut self) {
        self.0.close();
    }
}

impl EventReceiver {
    /// Wait for the next event.
    /// # Errors
    /// Returns an error after the producer exits and the queue is empty.
    pub fn recv(&self) -> Result<Event, mpsc::RecvError> {
        let state = self.0.lock();
        let mut state = self
            .0
            .changed
            .wait_while(state, |s| s.pending.is_empty() && !s.closed)
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let result = state.pending.pop_front().ok_or(mpsc::RecvError);
        self.0.changed.notify_all();
        result
    }

    /// Take the next pending event.
    /// # Errors
    /// Distinguishes an empty queue from a disconnected producer.
    pub fn try_recv(&self) -> Result<Event, mpsc::TryRecvError> {
        let mut state = self.0.lock();
        if let Some(event) = state.pending.pop_front() {
            self.0.changed.notify_all();
            Ok(event)
        } else if state.closed {
            Err(mpsc::TryRecvError::Disconnected)
        } else {
            Err(mpsc::TryRecvError::Empty)
        }
    }

    /// Take every pending event for a shell frame under one lock.
    pub fn drain_frame(&self, out: &mut Vec<Event>) {
        let mut state = self.0.lock();
        out.extend(state.pending.drain(..));
        self.0.changed.notify_all();
    }

    /// How many times the core found the queue full and had to wait for the
    /// shell. A shell that drains every frame keeps this at zero.
    #[must_use]
    pub fn stalls(&self) -> u64 {
        self.0.lock().stalls
    }

    /// The core thread has exited and every event it sent has been taken.
    /// `Runtime::shutdown` then reports why it exited.
    #[must_use]
    pub fn disconnected(&self) -> bool {
        let state = self.0.lock();
        state.closed && state.pending.is_empty()
    }

    /// Iterate over pending events until the queue is empty.
    pub fn try_iter(&self) -> impl Iterator<Item = Event> + '_ {
        std::iter::from_fn(|| self.try_recv().ok())
    }

    /// Wait for events until the producer exits.
    pub fn iter(&self) -> impl Iterator<Item = Event> + '_ {
        std::iter::from_fn(|| self.recv().ok())
    }

    pub(crate) fn close(&self) {
        self.0.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AudioBand, AudioStatus, Reply};
    use std::{io, thread, time::Duration};

    #[test]
    fn latest_reports_keep_their_order_across_command_replies() {
        let (tx, rx) = channel();
        for n in 0..1000 {
            tx.send(Event::Audio(AudioStatus {
                band: if n % 2 == 0 {
                    AudioBand::Dynamic
                } else {
                    AudioBand::Muted
                },
                underruns: n,
                ..AudioStatus::default()
            }));
            tx.send(Event::Discontinuity(Discontinuity::Slip {
                late: Duration::from_secs(n),
            }));
            tx.send(Event::SaveFailed(io::Error::other(n.to_string())));
            if n == 500 {
                tx.send(Event::Command {
                    tag: n,
                    result: Ok(Reply::Done),
                });
            }
        }
        let mut events = rx.try_iter();
        assert!(matches!(
            events.next(),
            Some(Event::Command { tag: 500, .. })
        ));
        assert!(matches!(
            events.next(),
            Some(Event::Audio(AudioStatus {
                band: AudioBand::Muted,
                underruns: 999,
                ..
            }))
        ));
        assert!(
            matches!(events.next(), Some(Event::Discontinuity(Discontinuity::Slip { late })) if late == Duration::from_secs(999))
        );
        assert!(matches!(events.next(), Some(Event::SaveFailed(e)) if e.to_string() == "999"));
        assert!(events.next().is_none());
    }

    #[test]
    fn full_queue_releases_all_command_replies_in_order() {
        let (tx, rx) = channel();
        let reply = |tag| Event::Command {
            tag,
            result: Ok(Reply::Done),
        };
        let capacity = u64::try_from(CAPACITY).unwrap();
        for tag in 0..capacity {
            tx.send(reply(tag));
        }
        let writer = thread::spawn(move || {
            for tag in capacity..capacity * 3 {
                tx.send(reply(tag));
            }
        });
        for tag in 0..capacity * 3 {
            assert!(rx.0.state.lock().unwrap().pending.len() <= CAPACITY);
            assert!(matches!(rx.recv(), Ok(Event::Command {tag: received, ..}) if tag == received));
        }
        writer.join().unwrap();
        assert!(rx.recv().is_err());
    }

    #[test]
    fn a_skipped_frame_drain_is_counted_and_an_exit_is_seen_after_the_last_event() {
        let (tx, rx) = channel();
        let reply = |tag| Event::Command {
            tag,
            result: Ok(Reply::Done),
        };
        let capacity = u64::try_from(CAPACITY).unwrap();
        let mut out = Vec::new();
        for frame in 0..3 {
            for tag in 0..capacity {
                tx.send(reply(frame * capacity + tag));
            }
            rx.drain_frame(&mut out);
        }
        assert_eq!((out.len(), rx.stalls()), (CAPACITY * 3, 0));
        // One more event than a frame holds, with no drain in between.
        let writer = thread::spawn(move || {
            for tag in 0..=capacity {
                tx.send(reply(tag));
            }
            tx
        });
        // Bounded, so a core that never counts its wait fails instead of hanging.
        for _ in 0..10_000_000 {
            if rx.stalls() != 0 {
                break;
            }
            thread::yield_now();
        }
        assert_eq!(rx.stalls(), 1, "the writer waits for the missed drain");
        out.clear();
        rx.drain_frame(&mut out);
        drop(writer.join().unwrap());
        assert!(!rx.disconnected(), "the last event is still pending");
        rx.drain_frame(&mut out);
        assert_eq!(out.len(), CAPACITY + 1);
        assert!(rx.disconnected());
    }
}
