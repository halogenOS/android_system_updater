// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::sync::{Mutex, PoisonError};

/// A mutex not poisoned by a panic: after a holder panics, the next holder gets the data in
/// the state left by the panic. Use it only for data that is valid after every step of a
/// holder.
#[derive(Debug, Default)]
pub struct PoisonTolerantMutex<T>(Mutex<T>);

impl<T> PoisonTolerantMutex<T> {
    /// A mutex that contains `data`.
    pub const fn new(data: T) -> Self {
        Self(Mutex::new(data))
    }

    /// Passes the data to `use_data` while the lock is active.
    pub fn with<R>(&self, use_data: impl FnOnce(&mut T) -> R) -> R {
        use_data(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

#[cfg(test)]
mod tests {
    use std::thread;

    use super::PoisonTolerantMutex;

    #[test]
    fn a_holder_that_panicked_leaves_the_data_to_the_next() {
        let mutex = PoisonTolerantMutex::new(Vec::new());
        let holder = thread::scope(|scope| {
            scope
                .spawn(|| {
                    mutex.with(|data| {
                        data.push(1);
                        panic!("the holder panics");
                    })
                })
                .join()
        });
        assert!(holder.is_err());
        assert_eq!(mutex.with(|data| data.clone()), [1]);
    }
}
