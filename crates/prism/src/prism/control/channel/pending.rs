//! A request owns its slot until the caller finishes, times out or is dropped.

use std::collections::{HashMap, hash_map::Entry};
use std::sync::{Mutex, MutexGuard};
use tokio::sync::{oneshot, watch};

use super::{ControlPayload, ControlRpcError};

type Response = Result<ControlPayload, ControlRpcError>;

#[derive(Default)]
struct Requests {
    next_id: u32,
    waiting: HashMap<u32, Option<oneshot::Sender<Response>>>,
}

pub(super) struct PendingCalls {
    shutdown: watch::Sender<bool>,
    requests: Mutex<Requests>,
}

pub(super) struct Call<'a> {
    pub id: u32,
    pub reply: oneshot::Receiver<Response>,
    owner: &'a PendingCalls,
}

impl Drop for Call<'_> {
    fn drop(&mut self) {
        let _sender = self.owner.lock().waiting.remove(&self.id);
    }
}

pub(super) fn closed_error() -> ControlRpcError {
    ControlRpcError::unavailable("control channel closed")
}

impl PendingCalls {
    pub fn new() -> Self {
        Self {
            shutdown: watch::channel(false).0,
            requests: Mutex::default(),
        }
    }

    // Drop must be synchronous. No I/O, wakeup or await under this guard.
    fn lock(&self) -> MutexGuard<'_, Requests> {
        self.requests
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn subscribe(&self) -> watch::Receiver<bool> {
        self.shutdown.subscribe()
    }

    pub fn is_closed(&self) -> bool {
        *self.shutdown.borrow()
    }

    pub fn register(&self) -> Result<Call<'_>, ControlRpcError> {
        let mut requests = self.lock();
        // Close may have drained the table since the caller checked the channel.
        if self.is_closed() {
            return Err(closed_error());
        }
        loop {
            requests.next_id = requests.next_id.wrapping_add(1);
            let id = requests.next_id;
            if id != 0
                && let Entry::Vacant(slot) = requests.waiting.entry(id)
            {
                let (tx, reply) = oneshot::channel();
                slot.insert(Some(tx));
                return Ok(Call {
                    id,
                    reply,
                    owner: self,
                });
            }
        }
    }

    pub fn respond(&self, id: u32, result: Response) {
        // Keep the ID reserved until Drop even after a reply, including on wrap.
        let sender = self.lock().waiting.get_mut(&id).and_then(Option::take);
        if let Some(tx) = sender {
            let _ = tx.send(result);
        }
    }

    pub fn close(&self) {
        if !self.shutdown.send_replace(true) {
            // Dropping the senders outside the lock wakes every reply waiter.
            let waiting = std::mem::take(&mut self.lock().waiting);
            drop(waiting);
        }
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.lock().waiting.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrapping_request_ids_skip_zero_and_in_flight_calls() {
        let calls = PendingCalls::new();
        let mut first = calls.register().unwrap();
        assert_eq!(first.id, 1);
        calls.respond(first.id, Ok(ControlPayload::Health { ok: true }));
        calls.lock().next_id = u32::MAX;
        let mut second = calls.register().unwrap();
        assert_eq!(second.id, 2);
        assert_eq!(
            first.reply.try_recv().unwrap().unwrap(),
            ControlPayload::Health { ok: true }
        );
        drop(first);
        assert_eq!(calls.len(), 1);
        calls.respond(1, Ok(ControlPayload::Health { ok: true }));
        calls.respond(second.id, Ok(ControlPayload::Health { ok: false }));
        assert_eq!(
            second.reply.try_recv().unwrap().unwrap(),
            ControlPayload::Health { ok: false }
        );
        calls.close();
        assert!(calls.register().is_err());
        assert_eq!(calls.len(), 0);
    }
}
