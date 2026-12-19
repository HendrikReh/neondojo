// SPDX-License-Identifier: MPL-2.0
//! Verified Stage 13 (`DCFN v6.3`) assets from the NeonGammon 6.0.0 wheel:
//! `models/sl_s13_cubeful.dcfn`.

use std::path::Path;
use std::sync::Arc;

use crate::EngineError;
use crate::analysis::Engine;
use crate::stage13::{STAGE13_MODEL_FILENAME, STAGE13_MODEL_SHA256, Stage13Model};

/// Verified Stage 13 assets, loaded once and shared by every engine built from them.
pub struct Assets {
    model: Arc<Stage13Model>,
    fingerprint: String,
}

impl Assets {
    /// Verify CPU support (`ARMv8.6-A i8mm`), check the pinned SHA-256 digest
    /// of `models/sl_s13_cubeful.dcfn`, and load the Stage 13 model.
    pub fn load(dir: &Path) -> Result<Self, EngineError> {
        let model_path = dir.join("models").join(STAGE13_MODEL_FILENAME);
        let model = Stage13Model::load(&model_path)?;
        Ok(Self {
            fingerprint: model.fingerprint().to_owned(),
            model: Arc::new(model),
        })
    }

    /// The SHA-256 fingerprint NeonGammon 6.0.0 pins for `sl_s13_cubeful.dcfn`.
    pub fn pinned_fingerprint() -> String {
        STAGE13_MODEL_SHA256.to_owned()
    }

    /// SHA-256 identifying the loaded Stage 13 model asset.
    pub fn fingerprint(&self) -> &str {
        &self.fingerprint
    }

    /// Build a Stage 13 engine sharing the loaded weights.
    pub fn engine(&self) -> Engine {
        Engine::shared(self.model.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pinned_fingerprint_is_64_hex_chars() {
        let fp = Assets::pinned_fingerprint();
        assert_eq!(fp.len(), 64);
        assert!(fp.bytes().all(|b| b.is_ascii_hexdigit()));
    }
}
