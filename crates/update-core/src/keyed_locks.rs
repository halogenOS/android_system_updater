// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::collections::BTreeMap;
use std::sync::Arc;

use tokio::sync::{Mutex, OwnedMutexGuard};

use crate::PoisonTolerantMutex;

/// A lock for each key, so that only one holder at a time has the lock for a key. `lock`
/// creates the lock for a key on the first call for that key and never removes it.
#[derive(Debug)]
pub struct KeyedLocks<K>(PoisonTolerantMutex<BTreeMap<K, Arc<Mutex<()>>>>);

impl<K> Default for KeyedLocks<K> {
    fn default() -> Self {
        Self(PoisonTolerantMutex::new(BTreeMap::new()))
    }
}

impl<K: Ord> KeyedLocks<K> {
    /// Waits until no other holder has the lock for `key`. Dropping the guard releases the lock.
    pub async fn lock(&self, key: K) -> OwnedMutexGuard<()> {
        let lock = self
            .0
            .with(|locks| Arc::clone(locks.entry(key).or_default()));
        lock.lock_owned().await
    }
}

#[cfg(test)]
mod tests {
    use futures::FutureExt;
    use futures::executor::block_on;

    use super::KeyedLocks;

    #[test]
    fn a_key_has_one_holder_at_a_time() {
        let locks = KeyedLocks::default();
        let first = block_on(locks.lock(1));
        assert!(locks.lock(2).now_or_never().is_some());
        let mut second = Box::pin(locks.lock(1));
        assert!((&mut second).now_or_never().is_none());
        drop(first);
        assert!(second.now_or_never().is_some());
    }
}
