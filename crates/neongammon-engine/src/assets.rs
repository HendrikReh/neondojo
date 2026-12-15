// SPDX-License-Identifier: MPL-2.0
//! The networks and the bearoff database from one assets directory, laid out
//! like the NeonGammon wheel's `_assets`: `models/` with the `stage11r`
//! weight files and `data/bearoff_1sided.db`.

use std::path::Path;
use std::sync::Arc;

use sha2::{Digest, Sha256};

use crate::EngineError;
use crate::analysis::Engine;
use crate::bearoff::{BEAROFF_SHA256, BearoffDb};
use crate::model::{Stage11, expected_sha256, stage11r_files};

/// Verified assets, loaded once and shared by every engine built from them.
pub struct Assets {
    model: Arc<Stage11>,
    bearoff: Arc<BearoffDb>,
    fingerprint: String,
}

impl Assets {
    /// Load and verify every file against the digests NeonGammon 5.0.0 pins.
    pub fn load(dir: &Path) -> Result<Self, EngineError> {
        let model = Stage11::load(&dir.join("models"))?;
        let bearoff = BearoffDb::load(&dir.join("data").join("bearoff_1sided.db"))?;
        Ok(Self {
            fingerprint: combined_fingerprint(model.fingerprint()),
            model: Arc::new(model),
            bearoff: Arc::new(bearoff),
        })
    }

    /// Opt-in Stage 12. Both asset sets must match their pinned digests.
    pub fn load_stage12(dir: &Path, home: &Path) -> Result<Self, EngineError> {
        let model = Stage11::load(&dir.join("models"))?.stage12(home)?;
        Self::with_stage12_tables(dir, home, model)
    }

    /// The experimental checkpoint is external to the verified wheel.
    pub fn load_stage12_snake(
        dir: &Path,
        home: &Path,
        checkpoint: crate::SnakeCheckpoint,
        weights: &Path,
    ) -> Result<Self, EngineError> {
        let model = Stage11::load(&dir.join("models"))?
            .stage12(home)?
            .with_snake(checkpoint, weights)?;
        Self::with_stage12_tables(dir, home, model)
    }

    pub fn stage12_snake_fingerprint(checkpoint: crate::SnakeCheckpoint) -> String {
        let base = crate::stage12::fingerprint(&Self::model_fingerprint());
        combined_fingerprint(&checkpoint.fingerprint(&base))
    }

    fn with_stage12_tables(dir: &Path, home: &Path, model: Stage11) -> Result<Self, EngineError> {
        let mut bearoff = BearoffDb::load(&dir.join("data/bearoff_1sided.db"))?;
        bearoff.two_sided = Some(crate::stage12::load_bearoff(home)?);
        Ok(Self {
            fingerprint: combined_fingerprint(model.fingerprint()),
            model: Arc::new(model),
            bearoff: Arc::new(bearoff),
        })
    }

    pub fn stage12_fingerprint() -> String {
        combined_fingerprint(&crate::stage12::fingerprint(&Self::model_fingerprint()))
    }

    /// The fingerprint of the assets NeonGammon 5.0.0 pins.
    pub fn pinned_fingerprint() -> String {
        combined_fingerprint(&Self::model_fingerprint())
    }

    fn model_fingerprint() -> String {
        let mut model = Sha256::new();
        for file in stage11r_files() {
            model.update(
                expected_sha256(&file)
                    .expect("pinned slot digest")
                    .as_bytes(),
            );
        }
        hex(&model.finalize())
    }

    /// SHA-256 over the model fingerprint and the bearoff database digest:
    /// identifies the assets an evaluation used.
    pub fn fingerprint(&self) -> &str {
        &self.fingerprint
    }

    /// The engine with or without the bearoff database.
    pub fn engine(&self, bearoff: bool) -> Engine {
        Engine::shared(self.model.clone(), bearoff.then(|| self.bearoff.clone()))
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn combined_fingerprint(model: &str) -> String {
    hex(&Sha256::digest(format!("{model}\n{BEAROFF_SHA256}\n")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loaded_assets_carry_the_pinned_fingerprint() {
        assert_eq!(Assets::pinned_fingerprint().len(), 64);
        let Some(dir) = std::env::var_os("NEONGAMMON_MODELS_DIR") else {
            return;
        };
        let assets = Assets::load(Path::new(&dir).parent().unwrap()).unwrap();
        assert_eq!(assets.fingerprint(), Assets::pinned_fingerprint());
    }
}
