// SPDX-License-Identifier: MPL-2.0
// Rust port of the `stage11r` registry entry of NeonGammon 5.0.0
// `python/neongammon/weights.py` and of RoutedStrategy's evaluation methods
// in `cpp/src/neural_net_routing.cpp`.
// Original work Copyright (C) 2026 Mark Higgins.

//! Shared candidate scoring and routing for Stage 11R and Stage 12.

use std::path::Path;

use sha2::{Digest, Sha256};

use crate::EngineError;
use crate::board::{Board, GameResult, check_game_over};
use crate::encoding::{
    EXTENDED_CONTACT_INPUTS, TESAURO_INPUTS, extended_contact_inputs, tesauro_inputs,
};
use crate::nn::{NeuralNetwork, Probs, compute_equity};
use crate::routing::RoutingManifest;

/// Production model name in NeonGammon's registry.
pub const PRODUCTION_MODEL: &str = "stage11r";

const PAIR_PLANS: [&str; 17] = [
    "purerace",
    "race_race",
    "race_att",
    "race_prim",
    "race_anch",
    "att_race",
    "att_att",
    "att_prim",
    "att_anch",
    "prim_race",
    "prim_att",
    "prim_prim",
    "prim_anch",
    "anch_race",
    "anch_att",
    "anch_prim",
    "anch_anch",
];
/// Shared networks: prim_prim, anch_prim and anch_anch reuse prim_anch.
const CANONICAL_MAP: [usize; 17] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 12, 12, 13, 14, 12, 12];
const EXTRA_BACKGAME: [&str; 7] = [
    "sl_s11r_bg_deep.weights.best",
    "sl_s11r_bg_middle.weights.best",
    "sl_s11r_bg_double.weights.best",
    "sl_s11r_bg_p3.weights.best",
    "sl_s11r_bg_containment.weights.best",
    "sl_s11r_bg_snake.weights.best",
    "sl_s11r_bg_massive.weights.best",
];

/// SHA-256 digests NeonGammon 5.0.0 pins for the files `stage11r` loads.
pub const STAGE11R_SHA256: [(&str, &str); 21] = [
    (
        "sl_s11r_bg_containment.weights.best",
        "4b7acf206e74986c1995424360f2bb937833c5bb5dec62e11f20223c2702a0e5",
    ),
    (
        "sl_s11r_bg_deep.weights.best",
        "6d0d7d62bbaf64fffdc4beb30cc2491285b3f290725426b0fc9e59eb63d0c05e",
    ),
    (
        "sl_s11r_bg_double.weights.best",
        "b854f23bd39f95d0ca1b93240b018d56ee092f2d971ba8678cc8ce9690f3a50b",
    ),
    (
        "sl_s11r_bg_massive.weights.best",
        "1dc49300b8f1ed421b40e2645791fddf6aaff9a957f9dfe49fe61f1fc581c60d",
    ),
    (
        "sl_s11r_bg_middle.weights.best",
        "821397c84bb96c9532304bbddb92948b62a3056d36090d5a11ab8f9023e9d551",
    ),
    (
        "sl_s11r_bg_p3.weights.best",
        "09f9b98096af8f1fa8ae7b69bd54b33856cf651198662cdf73824970c61497d4",
    ),
    (
        "sl_s11r_bg_snake.weights.best",
        "2a2c0c60c3c5230bba5e3d5a21b1c43795b0e6183e261924dcefe3f0b798dd95",
    ),
    (
        "sl_s5_purerace.weights.best",
        "4f3bedb89abe0fc0fa9550eea2a3dafb263ef124c0cb10f7dd6bdef415505d3d",
    ),
    (
        "sl_s9_anch_att.weights.best",
        "94345949736aed37fad339d56f7c3c5a386da3303e4c975bc20fe31de4b3c3b1",
    ),
    (
        "sl_s9_anch_race.weights.best",
        "522e1de2d65d7d8c0b2f571b9cfab8b5f3113c68d194b0ad3414025a86d065bf",
    ),
    (
        "sl_s9_att_anch.weights.best",
        "58bdecf6930f4c1897a47c85a4f9863e533641b0029a5593bc0b6ac498dfd801",
    ),
    (
        "sl_s9_att_att.weights.best",
        "239447eb28eb48ce0800c395a0f066568cf863eb15241552264a751f2150b243",
    ),
    (
        "sl_s9_att_prim.weights.best",
        "fb112487b9ff4f4cc810f8f88f3ffab357c9f7ce8a900dd0aa45374189c2ae05",
    ),
    (
        "sl_s9_att_race.weights.best",
        "cd40466951c3a78b4f7b22d98664aab66258857c6e7ff6f15d51f2222543ecb9",
    ),
    (
        "sl_s9_prim_anch.weights.best",
        "453fa330381d33480b6720e14ed189f08a156394d6e4ad965b283e8fd45b7b04",
    ),
    (
        "sl_s9_prim_att.weights.best",
        "002d3486dc279ca0da611de325400deed58c9162ff147e710b6ddbe4b26d53f6",
    ),
    (
        "sl_s9_prim_race.weights.best",
        "6a466f82c474175a5a3f04e11568426c0b86538a08c99e2990c49af49c6d7ae4",
    ),
    (
        "sl_s9_race_anch.weights.best",
        "137d9da64e17898ba954a677d58bfed62d144d5de99431c5462ea0a55d7e90e0",
    ),
    (
        "sl_s9_race_att.weights.best",
        "aa13ecc8dcfb7c2a46e00bff83947bfbacbc6832b625515dcea6a0582300e1e7",
    ),
    (
        "sl_s9_race_prim.weights.best",
        "ea4252b68134a5eea8fbdc5149a9b2e197a7d9f4025fea0432b7a296dc4e3754",
    ),
    (
        "sl_s9_race_race.weights.best",
        "e1bd7faa62adc6a87012357f3773fae89eec15f387200062e717af07506354f9",
    ),
];

/// Weight file names of the 24 slots, in slot order.
pub fn stage11r_files() -> Vec<String> {
    let mut files: Vec<String> = (0..17)
        .map(|i| {
            if i == 0 {
                "sl_s5_purerace.weights.best".to_string()
            } else {
                format!("sl_s9_{}.weights.best", PAIR_PLANS[CANONICAL_MAP[i]])
            }
        })
        .collect();
    files.extend(EXTRA_BACKGAME.iter().map(|f| f.to_string()));
    files
}

pub(crate) fn expected_sha256(file: &str) -> Option<&'static str> {
    STAGE11R_SHA256
        .iter()
        .find(|(name, _)| *name == file)
        .map(|(_, digest)| *digest)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Terminal probabilities from the player's perspective.
pub fn terminal_probs(result: GameResult) -> Probs {
    match result {
        GameResult::WinSingle => [1.0, 0.0, 0.0, 0.0, 0.0],
        GameResult::WinGammon => [1.0, 1.0, 0.0, 0.0, 0.0],
        GameResult::WinBackgammon => [1.0, 1.0, 1.0, 0.0, 0.0],
        GameResult::LossSingle => [0.0; 5],
        GameResult::LossGammon => [0.0, 0.0, 0.0, 1.0, 0.0],
        GameResult::LossBackgammon => [0.0, 0.0, 0.0, 1.0, 1.0],
        GameResult::NotOver => [0.5, 0.0, 0.0, 0.0, 0.0],
    }
}

/// Existing callers use this name to load the pinned Stage 11R evaluator.
pub type Stage11 = Evaluator;

pub struct Evaluator {
    networks: Vec<NeuralNetwork>,
    routing: RoutingManifest,
    pub(crate) deep: Option<Box<crate::stage12::Deep>>,
    fingerprint: String,
}

/// Scores of a candidate list as the C++ batch scorer reports them.
pub struct CandidateScores {
    pub best: usize,
    pub equities: Vec<f64>,
    pub probs: Vec<Probs>,
}

impl Evaluator {
    /// Load `stage11r` from a NeonGammon `models` directory (for example the
    /// wheel's `_assets/models`), verifying every file against its pinned digest.
    pub fn load(models_dir: &Path) -> Result<Self, EngineError> {
        let files = stage11r_files();
        let mut networks = Vec::with_capacity(files.len());
        let mut fingerprint = Sha256::new();
        for (slot, file) in files.iter().enumerate() {
            let path = models_dir.join(file);
            let bytes =
                std::fs::read(&path).map_err(|e| EngineError::Io(path.display().to_string(), e))?;
            let digest = hex(&Sha256::digest(&bytes));
            if expected_sha256(file) != Some(digest.as_str()) {
                return Err(EngineError::IntegrityMismatch(file.clone()));
            }
            fingerprint.update(digest.as_bytes());
            let (hidden, inputs) = if slot == 0 {
                (200, TESAURO_INPUTS)
            } else {
                (400, EXTENDED_CONTACT_INPUTS)
            };
            networks.push(NeuralNetwork::from_bytes(&bytes, hidden, inputs)?);
        }
        Ok(Self {
            networks,
            deep: None,
            routing: RoutingManifest::stage11_phased(),
            fingerprint: hex(&fingerprint.finalize()),
        })
    }

    pub(crate) fn stage12(mut self, home: &Path) -> Result<Self, EngineError> {
        self.deep = Some(Box::new(crate::stage12::Deep::load(home)?));
        self.routing = crate::stage12::routing();
        self.fingerprint = crate::stage12::fingerprint(&self.fingerprint);
        Ok(self)
    }

    pub(crate) fn with_snake(
        mut self,
        checkpoint: crate::SnakeCheckpoint,
        path: &Path,
    ) -> Result<Self, EngineError> {
        let bytes =
            std::fs::read(path).map_err(|e| EngineError::Io(path.display().to_string(), e))?;
        if hex(&Sha256::digest(&bytes)) != checkpoint.sha256() {
            return Err(EngineError::IntegrityMismatch(path.display().to_string()));
        }
        self.networks[self.routing.snake] =
            NeuralNetwork::from_bytes(&bytes, 400, EXTENDED_CONTACT_INPUTS)?;
        self.fingerprint = checkpoint.fingerprint(&self.fingerprint);
        Ok(self)
    }

    pub fn fingerprint(&self) -> &str {
        &self.fingerprint
    }

    pub fn routing(&self) -> &RoutingManifest {
        &self.routing
    }

    /// Network slot the routing assigns to a board.
    pub fn select(&self, board: &Board) -> usize {
        self.routing.select(board)
    }

    /// Raw network output for `board` with the network in `slot`.
    pub fn probs_with_slot(&self, board: &Board, slot: usize) -> Probs {
        if slot == 0
            && let Some(deep) = &self.deep
        {
            let mut out = [[0.0; 5]];
            deep.afterstates(&[board], &mut out);
            return out[0];
        }
        if slot == 0 {
            self.networks[0].forward(&tesauro_inputs(board))
        } else {
            self.networks[slot].forward(&extended_contact_inputs(board))
        }
    }

    /// Cubeless probabilities of a post-move board, routed by the pre-move board.
    pub fn evaluate_probs(&self, board: &Board, pre_move: &Board) -> Probs {
        match check_game_over(board) {
            GameResult::NotOver => self.probs_with_slot(board, self.select(pre_move)),
            result => terminal_probs(result),
        }
    }

    /// Evaluate a group of boards with one network, as `evaluate_board_group`.
    pub fn evaluate_group(&self, slot: usize, boards: &[&Board], out: &mut [Probs]) {
        if slot == 0
            && let Some(deep) = &self.deep
        {
            return deep.afterstates(boards, out);
        }
        let nn = &self.networks[slot];
        let ni = nn.n_inputs();
        let mut inputs = Vec::with_capacity(boards.len() * ni);
        for board in boards {
            if slot == 0 {
                inputs.extend_from_slice(&tesauro_inputs(board));
            } else {
                inputs.extend_from_slice(&extended_contact_inputs(board));
            }
        }
        nn.forward_group(&inputs, boards.len(), out);
    }

    /// Score candidates like `RoutedStrategy::score_candidate_batch`: terminal
    /// moves are recorded first, then the rest as one network group; the first
    /// strictly greater equity wins.
    pub fn score_candidates(&self, candidates: &[Board], pre_move: &Board) -> CandidateScores {
        self.score_slot(candidates, self.select(pre_move))
    }

    /// Explicit slot for diagnostic comparisons on the same legal candidates.
    pub fn score_slot(&self, candidates: &[Board], slot: usize) -> CandidateScores {
        let n = candidates.len();
        let mut equities = vec![0.0; n];
        let mut probs = vec![[0.0; 5]; n];
        let mut best = 0;
        let mut best_value = -1e30;
        let mut record = |i: usize, p: Probs, value: f64| {
            equities[i] = value;
            probs[i] = p;
            if value > best_value {
                best_value = value;
                best = i;
            }
        };
        let mut pending = Vec::with_capacity(n);
        for (i, board) in candidates.iter().enumerate() {
            match check_game_over(board) {
                GameResult::NotOver => pending.push(i),
                result => record(i, terminal_probs(result), f64::from(result as i32)),
            }
        }
        if !pending.is_empty() {
            let boards: Vec<&Board> = pending.iter().map(|&i| &candidates[i]).collect();
            let mut out = vec![[0.0; 5]; boards.len()];
            if n == 1 {
                out[0] = self.probs_with_slot(boards[0], slot);
            } else {
                self.evaluate_group(slot, &boards, &mut out);
            }
            for (&i, p) in pending.iter().zip(out) {
                record(i, p, compute_equity(&p));
            }
        }
        CandidateScores {
            best,
            equities,
            probs,
        }
    }
}
