//! A value shared between native detours and the tick.

use std::sync::{Mutex, MutexGuard, TryLockError};

/// A value a detour and the tick both use, as a `static`.
///
/// A detour runs on the game's script thread inside the game's own call: it
/// must not block on a lock the tick may hold, and must not give up on a
/// lock a panic poisoned (the panic was caught and reported already). So
/// detours use the `try_` methods, which never block and answer `None` only
/// while the other side holds the value; the tick uses the rest, which wait
/// their turn. Poisoning is ignored everywhere.
#[derive(Debug, Default)]
pub struct Shared<T>(Mutex<T>);

impl<T> Shared<T> {
    pub const fn new(value: T) -> Self {
        Self(Mutex::new(value))
    }

    fn lock(&self) -> MutexGuard<'_, T> {
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Runs `f` on the value, waiting for it if it is in use.
    pub fn with<R>(&self, f: impl FnOnce(&mut T) -> R) -> R {
        f(&mut self.lock())
    }

    /// Runs `f` on the value, unless it is in use right now. Never blocks.
    pub fn try_with<R>(&self, f: impl FnOnce(&mut T) -> R) -> Option<R> {
        match self.0.try_lock() {
            Ok(mut value) => Some(f(&mut value)),
            Err(TryLockError::Poisoned(poisoned)) => Some(f(&mut poisoned.into_inner())),
            Err(TryLockError::WouldBlock) => None,
        }
    }

    /// Replaces the value, waiting for it if it is in use.
    pub fn set(&self, value: T) {
        *self.lock() = value;
    }

    /// Replaces the value and returns the old one, waiting if it is in use.
    pub fn replace(&self, value: T) -> T {
        std::mem::replace(&mut self.lock(), value)
    }

    /// Takes the value, leaving the default; waits if it is in use.
    pub fn take(&self) -> T
    where
        T: Default,
    {
        std::mem::take(&mut self.lock())
    }

    /// A copy of the value, waiting for it if it is in use.
    pub fn get(&self) -> T
    where
        T: Clone,
    {
        self.lock().clone()
    }

    /// A copy of the value, unless it is in use right now. Never blocks.
    pub fn try_get(&self) -> Option<T>
    where
        T: Clone,
    {
        self.try_with(|value| value.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn never_blocks_a_detour_and_survives_poisoning() {
        static VALUE: Shared<Vec<u32>> = Shared::new(Vec::new());
        VALUE.set(vec![1]);
        VALUE.with(|v| {
            v.push(2);
            assert_eq!(VALUE.try_get(), None, "in use: the detour gets nothing");
        });
        assert_eq!(VALUE.try_get(), Some(vec![1, 2]));
        let _ = std::thread::spawn(|| VALUE.with(|_| panic!("poisons the lock"))).join();
        assert_eq!(VALUE.try_with(|v| v.len()), Some(2));
        assert_eq!(VALUE.replace(vec![3]), vec![1, 2]);
        assert_eq!(VALUE.take(), vec![3]);
        assert_eq!(VALUE.get(), Vec::<u32>::new());
    }
}
