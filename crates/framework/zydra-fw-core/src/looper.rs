//! Clean-room `android.os.Looper` and `android.os.Handler` message queue.

use crate::bundle::Bundle;
use parking_lot::Mutex;
use std::cmp::Ordering;
use std::collections::{BTreeMap, BinaryHeap};
use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};
use std::sync::Arc;
use std::time::Instant;

/// Message dispatched through a [`Looper`] / [`Handler`] queue.
#[derive(Debug, Clone)]
pub struct LooperMessage {
    pub id: u64,
    pub what: i32,
    pub arg1: i32,
    pub arg2: i32,
    pub target_handler: u64,
    pub data: Bundle,
    pub deliver_at_ms: u64,
}

/// Callback invoked when a [`Handler`] receives a [`LooperMessage`].
pub type MessageCallback = Arc<dyn Fn(&LooperMessage) + Send + Sync>;

/// Runnable closure posted directly onto a [`Handler`].
pub type Runnable = Arc<dyn Fn() + Send + Sync>;

struct QueuedItem {
    message: LooperMessage,
    runnable: Option<Runnable>,
}

impl PartialEq for QueuedItem {
    fn eq(&self, other: &Self) -> bool {
        self.message.deliver_at_ms == other.message.deliver_at_ms
            && self.message.id == other.message.id
    }
}

impl Eq for QueuedItem {}

impl PartialOrd for QueuedItem {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

// Min-heap ordering: earliest `deliver_at_ms` first, breaking ties by FIFO `id`.
impl Ord for QueuedItem {
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .message
            .deliver_at_ms
            .cmp(&self.message.deliver_at_ms)
            .then_with(|| other.message.id.cmp(&self.message.id))
    }
}

/// Per-thread/main-thread message queue with deterministic clock support for tests
/// and wall-clock synchronization for live worker execution.
pub struct Looper {
    now_ms: AtomicU64,
    next_msg_id: AtomicU64,
    next_handler_id: AtomicU64,
    wall_origin: Instant,
    queue: Mutex<BinaryHeap<QueuedItem>>,
    callbacks: Mutex<BTreeMap<u64, MessageCallback>>,
}

impl Default for Looper {
    fn default() -> Self {
        Self::new()
    }
}

impl Looper {
    pub fn new() -> Self {
        Self {
            now_ms: AtomicU64::new(0),
            next_msg_id: AtomicU64::new(1),
            next_handler_id: AtomicU64::new(1),
            wall_origin: Instant::now(),
            queue: Mutex::new(BinaryHeap::new()),
            callbacks: Mutex::new(BTreeMap::new()),
        }
    }

    pub fn new_shared() -> Arc<Self> {
        Arc::new(Self::new())
    }

    /// Current logical clock in milliseconds.
    pub fn current_time_ms(&self) -> u64 {
        self.now_ms.load(AtomicOrdering::SeqCst)
    }

    /// Advance the logical clock by `delta_ms` (ideal for deterministic tests).
    pub fn advance_time_ms(&self, delta_ms: u64) -> u64 {
        self.now_ms.fetch_add(delta_ms, AtomicOrdering::SeqCst) + delta_ms
    }

    /// Synchronize the logical clock forward to wall-clock elapsed time since creation.
    pub fn sync_wall_clock(&self) -> u64 {
        let elapsed = self.wall_origin.elapsed().as_millis() as u64;
        self.now_ms.fetch_max(elapsed, AtomicOrdering::SeqCst).max(elapsed)
    }

    /// Create a [`Handler`] bound to this [`Looper`] with a message callback.
    pub fn create_handler(self: &Arc<Self>, callback: MessageCallback) -> Handler {
        let id = self.next_handler_id.fetch_add(1, AtomicOrdering::SeqCst);
        self.callbacks.lock().insert(id, callback);
        Handler {
            id,
            looper: Arc::clone(self),
        }
    }

    /// Create a [`Handler`] that only runs posted closures (no message callback).
    pub fn create_runnable_handler(self: &Arc<Self>) -> Handler {
        self.create_handler(Arc::new(|_| {}))
    }

    fn enqueue(&self, mut message: LooperMessage, runnable: Option<Runnable>) -> u64 {
        let id = self.next_msg_id.fetch_add(1, AtomicOrdering::SeqCst);
        message.id = id;
        self.queue.lock().push(QueuedItem { message, runnable });
        id
    }

    pub fn pending_count(&self) -> usize {
        self.queue.lock().len()
    }

    pub fn next_due_ms(&self) -> Option<u64> {
        self.queue.lock().peek().map(|item| item.message.deliver_at_ms)
    }

    /// Remove all queued messages matching `(handler_id, what)`.
    pub fn remove_messages(&self, handler_id: u64, what: i32) -> usize {
        let mut guard = self.queue.lock();
        let before = guard.len();
        let kept: Vec<QueuedItem> = guard
            .drain()
            .filter(|item| !(item.message.target_handler == handler_id && item.message.what == what))
            .collect();
        *guard = BinaryHeap::from(kept);
        before - guard.len()
    }

    /// Remove all queued items for a handler.
    pub fn remove_all_for_handler(&self, handler_id: u64) -> usize {
        let mut guard = self.queue.lock();
        let before = guard.len();
        let kept: Vec<QueuedItem> = guard
            .drain()
            .filter(|item| item.message.target_handler != handler_id)
            .collect();
        *guard = BinaryHeap::from(kept);
        before - guard.len()
    }

    /// Dispatch every message whose `deliver_at_ms <= current_time_ms()`.
    /// Returns the number of dispatched items.
    pub fn dispatch_due(&self) -> usize {
        let mut dispatched = 0;
        loop {
            let now = self.current_time_ms();
            let next_item = {
                let mut guard = self.queue.lock();
                match guard.peek() {
                    Some(top) if top.message.deliver_at_ms <= now => guard.pop(),
                    _ => None,
                }
            };
            let Some(item) = next_item else {
                break;
            };
            if let Some(runnable) = item.runnable {
                runnable();
            } else {
                let callback = self.callbacks.lock().get(&item.message.target_handler).cloned();
                if let Some(cb) = callback {
                    cb(&item.message);
                }
            }
            dispatched += 1;
        }
        dispatched
    }

    /// Advance the logical clock to the final queued timestamp and drain all messages.
    pub fn dispatch_all(&self) -> usize {
        let mut total = 0;
        while let Some(next_ms) = self.next_due_ms() {
            let now = self.current_time_ms();
            if next_ms > now {
                self.advance_time_ms(next_ms - now);
            }
            total += self.dispatch_due();
        }
        total
    }
}

/// Handle bound to a [`Looper`] for posting immediate or delayed messages & runnables.
#[derive(Clone)]
pub struct Handler {
    id: u64,
    looper: Arc<Looper>,
}

impl Handler {
    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn send_empty_message(&self, what: i32) -> u64 {
        self.send_message_delayed(what, 0, 0, Bundle::new(), 0)
    }

    pub fn send_empty_message_delayed(&self, what: i32, delay_ms: u64) -> u64 {
        self.send_message_delayed(what, 0, 0, Bundle::new(), delay_ms)
    }

    pub fn send_message(&self, what: i32, arg1: i32, arg2: i32, data: Bundle) -> u64 {
        self.send_message_delayed(what, arg1, arg2, data, 0)
    }

    pub fn send_message_delayed(
        &self,
        what: i32,
        arg1: i32,
        arg2: i32,
        data: Bundle,
        delay_ms: u64,
    ) -> u64 {
        let deliver_at_ms = self.looper.current_time_ms().saturating_add(delay_ms);
        let msg = LooperMessage {
            id: 0,
            what,
            arg1,
            arg2,
            target_handler: self.id,
            data,
            deliver_at_ms,
        };
        self.looper.enqueue(msg, None)
    }

    pub fn post(&self, runnable: impl Fn() + Send + Sync + 'static) -> u64 {
        self.post_delayed(runnable, 0)
    }

    pub fn post_delayed(&self, runnable: impl Fn() + Send + Sync + 'static, delay_ms: u64) -> u64 {
        let deliver_at_ms = self.looper.current_time_ms().saturating_add(delay_ms);
        let msg = LooperMessage {
            id: 0,
            what: 0,
            arg1: 0,
            arg2: 0,
            target_handler: self.id,
            data: Bundle::new(),
            deliver_at_ms,
        };
        self.looper.enqueue(msg, Some(Arc::new(runnable)))
    }

    pub fn remove_messages(&self, what: i32) -> usize {
        self.looper.remove_messages(self.id, what)
    }

    pub fn remove_all(&self) -> usize {
        self.looper.remove_all_for_handler(self.id)
    }
}
