//! A short-lived cache for the setup probes. Reading the Claude Code plugin
//! state and each MCP client's registration runs an agent CLI, so a report
//! reuses what it just learned until a setup action changes the machine.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How long a probe's answer stands before it is read again.
pub(crate) const TTL: Duration = Duration::from_secs(30);

/// Entries keyed by what was probed, each dropped once it is older than [`TTL`].
pub(crate) struct Expiring<T> {
    entries: Mutex<HashMap<String, (Instant, T)>>,
}

impl<T> Expiring<T> {
    pub(crate) fn new() -> Self {
        Self {
            entries: Mutex::new(HashMap::new()),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, (Instant, T)>> {
        self.entries
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl<T: Clone> Expiring<T> {
    /// The answer for `key` when it is younger than [`TTL`].
    pub(crate) fn get(&self, key: &str) -> Option<T> {
        let entries = self.lock();
        let (at, value) = entries.get(key)?;
        (at.elapsed() < TTL).then(|| value.clone())
    }

    pub(crate) fn put(&self, key: String, value: T) {
        let mut entries = self.lock();
        entries.retain(|_, (at, _)| at.elapsed() < TTL);
        entries.insert(key, (Instant::now(), value));
    }

    pub(crate) fn clear(&self) {
        self.lock().clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_entry_stands_until_it_is_forgotten() {
        let cache: Expiring<u32> = Expiring::new();
        assert_eq!(cache.get("a"), None);
        cache.put("a".to_string(), 1);
        assert_eq!(cache.get("a"), Some(1));
        cache.clear();
        assert_eq!(cache.get("a"), None, "a setup action forgets the probes");
    }
}
