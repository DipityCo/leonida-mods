//! Handing data from a detour (or any other thread) to `tick`.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, MutexGuard, TryLockError};

/// A bounded queue that never blocks its producers: [`push`](Self::push)
/// from a detour, [`drain`](Self::drain) in [`Plugin::tick`](crate::Plugin::tick).
///
/// A detour must not wait on a lock the plugin may hold (the plugin's own
/// native call can re-enter it on the same thread), so detours record what
/// happened here and `tick` acts on it. Items are dropped, and counted, when
/// the queue is full or another thread is using it. As in
/// [`Shared`](crate::Shared), a panic elsewhere does not spoil it.
#[derive(Debug)]
pub struct Inbox<T> {
    items: Mutex<Vec<T>>,
    capacity: usize,
    dropped: AtomicU32,
}

impl<T> Inbox<T> {
    /// An empty queue holding at most `capacity` items; usable in a `static`.
    #[must_use]
    pub const fn new(capacity: usize) -> Self {
        Self {
            items: Mutex::new(Vec::new()),
            capacity,
            dropped: AtomicU32::new(0),
        }
    }

    /// Adds `item` without blocking; false if it was dropped.
    pub fn push(&self, item: T) -> bool {
        let items = match self.items.try_lock() {
            Ok(items) => Some(items),
            Err(TryLockError::Poisoned(poisoned)) => Some(poisoned.into_inner()),
            Err(TryLockError::WouldBlock) => None,
        };
        let pushed = match items {
            Some(mut items) if items.len() < self.capacity => {
                items.push(item);
                true
            }
            _ => false,
        };
        if !pushed {
            self.dropped.fetch_add(1, Ordering::Relaxed);
        }
        pushed
    }

    /// Takes every queued item, oldest first. Blocks briefly if a producer
    /// is pushing.
    pub fn drain(&self) -> Vec<T> {
        std::mem::take(&mut *self.lock())
    }

    /// Forgets every queued item.
    pub fn clear(&self) {
        self.lock().clear();
    }

    /// Items dropped since the queue was made.
    #[must_use]
    pub fn dropped(&self) -> u32 {
        self.dropped.load(Ordering::Relaxed)
    }

    fn lock(&self) -> MutexGuard<'_, Vec<T>> {
        self.items.lock().unwrap_or_else(|p| p.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drops_when_full_or_busy() {
        static INBOX: Inbox<u32> = Inbox::new(2);
        assert!(INBOX.push(1));
        assert!(INBOX.push(2));
        assert!(!INBOX.push(3));
        {
            let _busy = INBOX.lock();
            assert!(!INBOX.push(4));
        }
        assert_eq!(INBOX.drain(), [1, 2]);
        assert_eq!(INBOX.dropped(), 2);
        assert!(INBOX.push(5));
        assert_eq!(INBOX.drain(), [5]);
    }

    #[test]
    fn survives_poisoning() {
        static INBOX: Inbox<u32> = Inbox::new(2);
        let _ = std::thread::spawn(|| {
            let _held = INBOX.lock();
            panic!("poisons the lock");
        })
        .join();
        assert!(INBOX.push(1));
        assert_eq!(INBOX.drain(), [1]);
        assert!(INBOX.push(2));
        assert_eq!(INBOX.dropped(), 0);
    }
}
