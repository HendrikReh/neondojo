//! Fingerprints and the process-wide cache of loaded in-process engines
//! (PureTD and TachiAI).
use anyhow::{Context as _, Result, anyhow, ensure};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// SHA-256 over each file's little-endian `u64` length followed by its bytes.
///
/// Files are streamed rather than read whole, so hashing a large bearoff
/// table does not allocate a buffer of its size.
pub(crate) fn fingerprint(
    engine: &str,
    paths: impl IntoIterator<Item = PathBuf>,
) -> Result<String> {
    let mut hash = Sha256::new();
    for path in paths {
        let cannot_read = || format!("{engine} cannot read {}", path.display());
        let mut file = std::fs::File::open(&path).with_context(cannot_read)?;
        let len = file.metadata().with_context(cannot_read)?.len();
        hash.update(len.to_le_bytes());
        let copied = std::io::copy(&mut file, &mut hash).with_context(cannot_read)?;
        ensure!(
            copied == len,
            "{} changed while {engine} was reading it",
            path.display()
        );
    }
    Ok(format!("{:x}", hash.finalize()))
}

type Slot<V> = Arc<Mutex<Option<Arc<V>>>>;

/// Loaded engines by key. Each key has its own slot, so a slow load (hashing
/// and opening the weights) blocks only callers that want the same engine.
/// A failed load leaves the slot empty for the next caller to retry.
pub(crate) struct LoadCache<K, V> {
    engine: &'static str,
    slots: Mutex<BTreeMap<K, Slot<V>>>,
}

impl<K: Ord, V> LoadCache<K, V> {
    pub(crate) const fn new(engine: &'static str) -> Self {
        Self {
            engine,
            slots: Mutex::new(BTreeMap::new()),
        }
    }

    /// The cached value for `key`, or the one `load` returns, which is cached.
    pub(crate) fn get_or_load(&self, key: K, load: impl FnOnce() -> Result<V>) -> Result<Arc<V>> {
        let poisoned = || anyhow!("{} engine cache poisoned", self.engine);
        let slot = Arc::clone(
            self.slots
                .lock()
                .map_err(|_| poisoned())?
                .entry(key)
                .or_default(),
        );
        let mut value = slot.lock().map_err(|_| poisoned())?;
        if let Some(loaded) = value.as_ref() {
            return Ok(Arc::clone(loaded));
        }
        let loaded = Arc::new(load()?);
        *value = Some(Arc::clone(&loaded));
        Ok(loaded)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn fingerprint_matches_whole_file_hash() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("a"), dir.path().join("b"));
        std::fs::write(&a, b"first").unwrap();
        std::fs::write(&b, vec![7u8; 200_000]).unwrap();
        let mut expected = Sha256::new();
        for path in [&a, &b] {
            let bytes = std::fs::read(path).unwrap();
            expected.update((bytes.len() as u64).to_le_bytes());
            expected.update(&bytes);
        }
        assert_eq!(
            fingerprint("Test", [a, b]).unwrap(),
            format!("{:x}", expected.finalize())
        );
        let missing = fingerprint("Test", [dir.path().join("missing")]).unwrap_err();
        assert!(missing.to_string().starts_with("Test cannot read"));
    }

    #[test]
    fn caches_per_key_and_retries_failed_loads() {
        let cache = LoadCache::<u32, u32>::new("Test");
        let loads = AtomicUsize::new(0);
        let load = |value| {
            loads.fetch_add(1, Ordering::SeqCst);
            Ok(value)
        };
        assert!(cache.get_or_load(1, || anyhow::bail!("no")).is_err());
        assert_eq!(*cache.get_or_load(1, || load(10)).unwrap(), 10);
        assert_eq!(*cache.get_or_load(1, || load(11)).unwrap(), 10);
        assert_eq!(*cache.get_or_load(2, || load(20)).unwrap(), 20);
        assert_eq!(loads.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn a_slow_load_does_not_block_other_keys() {
        let cache = Arc::new(LoadCache::<u32, u32>::new("Test"));
        let (started_tx, started_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
        let slow = {
            let cache = Arc::clone(&cache);
            std::thread::spawn(move || {
                cache.get_or_load(1, || {
                    started_tx.send(()).unwrap();
                    release_rx.recv().unwrap();
                    Ok(1)
                })
            })
        };
        started_rx.recv().unwrap();
        assert_eq!(*cache.get_or_load(2, || Ok(2)).unwrap(), 2);
        release_tx.send(()).unwrap();
        assert_eq!(*slow.join().unwrap().unwrap(), 1);
    }
}
