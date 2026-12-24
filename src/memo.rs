//! What was made and may be asked for again, up to a number of bytes.

use std::collections::{HashMap, HashSet};
use std::hash::Hash;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

pub struct Memo<K, V> {
    inner: Mutex<Inner<K, V>>,
    /// Something is made, or could not be.
    done: Condvar,
    /// How many bytes one takes.
    weigh: fn(&V) -> usize,
    most: usize,
}

struct Inner<K, V> {
    made: HashMap<K, Made<V>>,
    /// Those that a thread makes: the others wait for it.
    making: HashSet<K>,
    weight: usize,
    clock: u64,
}

struct Made<V> {
    value: Arc<V>,
    /// When it was asked for last.
    used: u64,
}

impl<K: Clone + Eq + Hash, V> Memo<K, V> {
    pub fn new(most: usize, weigh: fn(&V) -> usize) -> Self {
        Self {
            inner: Mutex::new(Inner {
                made: HashMap::new(),
                making: HashSet::new(),
                weight: 0,
                clock: 0,
            }),
            done: Condvar::new(),
            weigh,
            most,
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inner<K, V>> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// What `make` makes, or made before. A failure is not kept.
    pub fn get<E>(&self, key: &K, make: impl FnOnce() -> Result<V, E>) -> Result<Arc<V>, E> {
        let mut inner = self.lock();
        loop {
            inner.clock += 1;
            let now = inner.clock;
            if let Some(made) = inner.made.get_mut(key) {
                made.used = now;
                return Ok(Arc::clone(&made.value));
            }
            if inner.making.insert(key.clone()) {
                break;
            }
            inner = self
                .done
                .wait(inner)
                .unwrap_or_else(PoisonError::into_inner);
        }
        drop(inner);

        let made = make().map(Arc::new);
        let mut inner = self.lock();
        inner.making.remove(key);
        if let Ok(value) = &made {
            inner.weight += (self.weigh)(value);
            let used = inner.clock;
            let value = Arc::clone(value);
            inner.made.insert(key.clone(), Made { value, used });
            self.trim(&mut inner, key);
        }
        self.done.notify_all();
        made
    }

    /// Forgets those whose key is like this.
    pub fn forget(&self, is_like: impl Fn(&K) -> bool) {
        let mut inner = self.lock();
        let gone = inner.made.extract_if(|key, _| is_like(key));
        let weight: usize = gone.map(|(_, made)| (self.weigh)(&made.value)).sum();
        inner.weight -= weight;
    }

    /// Forgets what was not asked for since the longest, but never the last.
    fn trim(&self, inner: &mut Inner<K, V>, last: &K) {
        while inner.weight > self.most {
            let others = inner.made.iter().filter(|(key, _)| *key != last);
            let oldest = others.min_by_key(|(_, made)| made.used);
            let Some(oldest) = oldest.map(|(key, _)| key.clone()) else {
                return;
            };
            if let Some(made) = inner.made.remove(&oldest) {
                inner.weight -= (self.weigh)(&made.value);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::convert::Infallible;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::thread;
    use std::time::Duration;

    use super::*;

    #[test]
    fn it_is_made_once_whoever_asks() {
        let memo = Memo::new(10, |_: &u8| 1);
        let count = AtomicUsize::new(0);
        let make = || {
            count.fetch_add(1, Ordering::Relaxed);
            thread::sleep(Duration::from_millis(20));
            Ok::<_, Infallible>(7)
        };
        thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| assert_eq!(memo.get(&"page", make).map(|it| *it), Ok(7)));
            }
        });
        assert_eq!(count.into_inner(), 1);
    }

    #[test]
    fn what_was_not_asked_for_is_forgotten_first() {
        let memo = Memo::new(3, |_: &u8| 1);
        let ask = |key: u8| memo.get(&key, || Err(key)).is_ok();
        for key in 0..3 {
            assert!(memo.get(&key, || Ok::<_, u8>(key)).is_ok());
        }
        assert!(ask(0));
        assert!(memo.get(&3, || Ok::<_, u8>(3)).is_ok());
        assert_eq!([ask(0), ask(1), ask(2), ask(3)], [true, false, true, true]);
        memo.forget(|key| *key > 1);
        assert_eq!([ask(0), ask(2), ask(3)], [true, false, false]);
    }
}
