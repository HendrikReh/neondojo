// SPDX-License-Identifier: MPL-2.0
//! Stage 12 uses PureTD's native batched evaluator inside NeonGammon's search.
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;

use puretd_nn::{CubeContext, CubePerspective};
use puretd_nn::{EngineKind, EvalScratch, Model, flip_prob5, prob5_clamp};
use puretd_search::{BearoffLookup, BearoffScratch, BearoffStore};
use puretd_sys::BoardState;
use sha2::{Digest, Sha256};

use crate::bearoff::BearoffDb;
use crate::board::{GameResult, check_game_over};
use crate::board::{flip, opponent_borne_off, player_borne_off};
use crate::cube::{CubeDecision, CubeInfo, CubeOwner, can_double, decision_from_raw_equities};
use crate::encoding::{TESAURO_INPUTS, tesauro_inputs};
use crate::model::Evaluator;
use crate::routing::RoutingManifest;
use crate::{Board, CubeActionRollout, Engine, EngineError, Probs, RolloutConfig, RolloutControl};

const PROB5: &str = "cubeless_prob5_768_768_512_256_256.bin";
const MONEY: &str = "cubeful_money_768_768_512_256_256.bin";
const TABLE: &str = "bg_bearoff_c.bin";
const SNAKE: usize = 22;
const MANIFEST: &str = include_str!("../../../tools/puretd/assets.sha256");

/// External specialists accepted by Stage 12. The original lives in the wheel.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SnakeCheckpoint {
    V2,
    V3,
    V4,
    V5,
}

impl SnakeCheckpoint {
    pub(super) fn sha256(self) -> &'static str {
        match self {
            Self::V2 => "f3ba0aa9dbcce99023953cdd8f7beacd5dc56024a33f7d8569ec486eeda7d8e8",
            Self::V3 => "de125928f341517c1224d1f326cc54d259dfd1425d0ef7a7295bea11e8808b19",
            Self::V4 => "d69beb819d6c82f4cd8772b701d2a6d859ff7f75243f3c3d04cbc1752b207dad",
            Self::V5 => "e572908bc2f3efd1f8451695c51c12c817b9de3b80c97957a617cd83bf663f9d",
        }
    }

    pub(super) fn fingerprint(self, base: &str) -> String {
        let version = match self {
            Self::V2 => "v2",
            Self::V3 => "v3",
            Self::V4 => "v4",
            Self::V5 => "v5",
        };
        let hash = self.sha256();
        format!(
            "{:x}",
            Sha256::digest(format!("stage12-snake-{version}\n{base}\n{hash}"))
        )
    }
}

impl Engine {
    /// Optional second opinion for a proposed Stage 12 money-game double.
    /// The caller retains the original take/pass decision. Rollouts use the
    /// usual evaluator internally, never this top-level offer policy.
    pub fn review_snake_double(
        &self,
        board: &Board,
        cube: &crate::CubeContext,
        proposed: bool,
    ) -> Result<Option<CubeActionRollout>, EngineError> {
        crate::board::validate_board(board)?;
        cube.validate()?;
        if !proposed
            || self.model.deep.is_none()
            || !cube.match_info.is_money()
            || !cube.jacoby
            || cube.max_cube_value != 0
            || !can_double(&cube.cube_info(2))
            || !crate::routing::p1_holds_snake(board)
        {
            return Ok(None);
        }
        let config = RolloutConfig {
            trials: 72,
            truncation_depth: 5,
            ultra_late_threshold: 2,
            threads: self
                .pool
                .as_ref()
                .map_or(1, |pool| pool.current_num_threads()),
            ..Default::default()
        };
        self.rollout_cube_action(board, cube, &config, &RolloutControl::default())
            .map(Some)
    }
}

fn digest(file: &str) -> &'static str {
    MANIFEST
        .lines()
        .filter_map(|line| line.split_once("  "))
        .find_map(|(hash, name)| (name == file).then_some(hash))
        .expect("Stage 12 file missing from the bundled PureTD manifest")
}

pub(super) fn fingerprint(base: &str) -> String {
    let mut sha = Sha256::new();
    sha.update(b"neongammon-stage12-v1");
    sha.update([SNAKE as u8]);
    sha.update(base);
    for file in [PROB5, MONEY, TABLE] {
        sha.update(digest(file));
    }
    format!("{:x}", sha.finalize())
}

pub(super) fn routing() -> RoutingManifest {
    // Slot zero is the generalist in Stage 12.
    RoutingManifest {
        contact_pairs: [0; 16],
        backgame_categories: [0; 3],
        early_containment: 0,
        containment: 0,
        snake: SNAKE,
        massive: 0,
        root_pins: vec![SNAKE],
    }
}

fn read_model(home: &Path, name: &str) -> Result<Model, EngineError> {
    let path = home.join(name);
    let bytes = std::fs::read(&path).map_err(|e| EngineError::Io(path.display().to_string(), e))?;
    if format!("{:x}", Sha256::digest(&bytes)) != digest(name) {
        return Err(EngineError::IntegrityMismatch(name.to_owned()));
    }
    Model::from_bytes(&bytes).map_err(|e| EngineError::InvalidWeights(e.to_string()))
}

pub(super) fn load_bearoff(home: &Path) -> Result<BearoffStore, EngineError> {
    let path = home.join(TABLE);
    let io = |e| EngineError::Io(path.display().to_string(), e);
    let mut file = std::fs::File::open(&path).map_err(io)?;
    let mut sha = Sha256::new();
    std::io::copy(&mut file, &mut sha).map_err(io)?;
    if format!("{:x}", sha.finalize()) != digest(TABLE) {
        return Err(EngineError::IntegrityMismatch(TABLE.to_owned()));
    }
    BearoffStore::open(&path).map_err(|e| EngineError::InvalidWeights(e.to_string()))
}

/// The board is already oriented for White. In a post-move lookup Black rolls.
pub(super) fn bearoff_state(board: &Board, post_move: bool) -> BoardState {
    BoardState {
        points: board[1..25].try_into().unwrap(),
        bar: [board[25], board[0]],
        off: [player_borne_off(board), opponent_borne_off(board)],
        turn: i32::from(post_move),
    }
}

pub(super) struct Deep {
    prob5: Model,
    money: Model,
}

thread_local! {
    static PROB_SCRATCH: RefCell<Option<EvalScratch>> = const { RefCell::new(None) };
    static MONEY_SCRATCH: RefCell<Option<EvalScratch>> = const { RefCell::new(None) };
    static BEAROFF_SCRATCH: RefCell<BearoffScratch> = RefCell::new(BearoffScratch::new());
    // Raw inferences only. All instances use the same pinned weights. Exact
    // database rows, terminal values and rule conversions never enter this cache.
    static MONEY_CACHE: RefCell<HashMap<([i8; 26], CubeContext), f32>> = RefCell::new(HashMap::new());
}

impl Deep {
    pub(super) fn load(home: &Path) -> Result<Self, EngineError> {
        let prob5 = read_model(home, PROB5)?;
        let money = read_model(home, MONEY)?;
        if !prob5.is_wide_match_model()
            || money.kind() != EngineKind::Cubeful
            || money.hidden_sizes() != prob5.hidden_sizes()
        {
            return Err(EngineError::InvalidWeights(
                "Expected the two 5L-Wide exports".into(),
            ));
        }
        Ok(Self { prob5, money })
    }

    pub(super) fn afterstates(&self, boards: &[&Board], out: &mut [Probs]) {
        if boards.is_empty() {
            return;
        }
        let mut inputs = Vec::with_capacity(boards.len() * TESAURO_INPUTS);
        for b in boards {
            inputs.extend_from_slice(&tesauro_inputs(&flip(b)));
        }
        let rows = &mut out[..boards.len()];
        PROB_SCRATCH.with_borrow_mut(|s| {
            self.prob5.forward_match_batch(
                &inputs,
                rows.as_flattened_mut(),
                s.get_or_insert_with(|| EvalScratch::new(&self.prob5)),
            );
        });
        // The network sees the next roller. Callers need nested events for the mover.
        for p in rows {
            *p = flip_prob5(prob5_clamp(*p));
        }
    }

    fn money_batch(&self, inputs: &[f32], contexts: &[CubeContext], values: &mut [f32]) {
        MONEY_SCRATCH.with_borrow_mut(|s| {
            self.money.forward_cubeful_contexts_batch(
                inputs,
                TESAURO_INPUTS,
                inputs.len() / TESAURO_INPUTS,
                contexts,
                values,
                s.get_or_insert_with(|| EvalScratch::new(&self.money)),
            );
        });
    }
}

fn perspective(owner: CubeOwner) -> CubePerspective {
    match owner {
        CubeOwner::Centered => CubePerspective::Centered,
        CubeOwner::Player => CubePerspective::Mine,
        CubeOwner::Opponent => CubePerspective::Theirs,
    }
}

// The scalar network has no score, cap, beaver or rule inputs.
fn standard_money(ci: &CubeInfo) -> bool {
    ci.is_money()
        && ci.jacoby
        && !ci.beaver
        && ci.max_cube_value == 0
        && ci.cube_x_override < 0.0
        && ci.cube_value <= 1 << 27
}

#[derive(Default)]
pub(super) struct MoneyScores(Vec<Option<f32>>);

impl MoneyScores {
    pub(super) fn is_active(&self) -> bool {
        !self.0.is_empty()
    }

    pub(super) fn get(&self, i: usize) -> Option<f32> {
        self.0.get(i).copied().flatten()
    }
}

impl Evaluator {
    pub(super) fn uses_money(&self, board: &Board, ci: &CubeInfo) -> bool {
        self.deep.is_some() && standard_money(ci) && self.select(board) == 0
    }

    /// Values after the cube action, in units of the current cube. The tree
    /// makes the take/pass decision and scales the doubled branch exactly once.
    pub(super) fn money_leaf(
        &self,
        board: &Board,
        db: Option<&BearoffDb>,
        ci: &CubeInfo,
    ) -> Option<[f32; 3]> {
        let deep = self.deep.as_ref()?;
        if !self.uses_money(board, ci) || check_game_over(board) != GameResult::NotOver {
            return None;
        }
        if let Some(db) = db.filter(|d| d.is_bearoff(board)) {
            return BEAROFF_SCRATCH.with_borrow_mut(|s| {
                db.two_sided
                    .as_ref()?
                    .race_equities_all(&bearoff_state(board, false), false, false, s)
                    .map(|v| v.map(|x| x as f32))
            });
        }
        let contexts = [
            CubePerspective::Centered,
            CubePerspective::Mine,
            CubePerspective::Theirs,
        ]
        .map(|p| CubeContext::new(p, false));
        let mut values = [0.0; 3];
        deep.money_batch(&tesauro_inputs(board), &contexts, &mut values);
        Some(values)
    }

    pub(super) fn money_decision(
        &self,
        board: &Board,
        db: Option<&BearoffDb>,
        ci: &CubeInfo,
    ) -> Option<CubeDecision> {
        let values = self.money_leaf(board, db, ci)?;
        Some(decision_from_raw_equities(
            ci,
            values[ci.owner as usize],
            values[CubePerspective::Theirs as usize],
            false,
            None,
        ))
    }

    /// Before the opponent's cube action, flip both board and ownership.
    /// Terminal, special-rule and one-sided-only rows keep NeonGammon's conversion.
    pub(super) fn money_scores(
        &self,
        pre: &Board,
        candidates: &[Board],
        db: Option<&BearoffDb>,
        ci: &CubeInfo,
    ) -> MoneyScores {
        if !self.uses_money(pre, ci) {
            return MoneyScores::default();
        }
        let ctx = CubeContext::new(perspective(ci.owner.flip()), can_double(&ci.flip()));
        let mut scores = vec![None; candidates.len()];
        let mut inputs = Vec::with_capacity(candidates.len() * TESAURO_INPUTS);
        let mut pending = Vec::with_capacity(candidates.len());
        for (i, c) in candidates.iter().enumerate() {
            if check_game_over(c) != GameResult::NotOver {
                continue;
            }
            if let Some(db) = db.filter(|d| d.is_bearoff(c)) {
                scores[i] = BEAROFF_SCRATCH.with_borrow_mut(|s| {
                    db.two_sided
                        .as_ref()?
                        .race_equity(
                            &bearoff_state(c, true),
                            ctx.perspective,
                            ctx.is_cube_action,
                            false,
                            s,
                        )
                        .map(|v| -v as f32)
                });
            } else if let Some(value) =
                MONEY_CACHE.with_borrow(|cache| cache.get(&(c.map(|x| x as i8), ctx)).copied())
            {
                scores[i] = Some(value);
            } else {
                pending.push(i);
                inputs.extend_from_slice(&tesauro_inputs(&flip(c)));
            }
        }
        if !pending.is_empty() {
            let mut values = vec![0.0; pending.len()];
            self.deep
                .as_ref()
                .unwrap()
                .money_batch(&inputs, &[ctx], &mut values);
            MONEY_CACHE.with_borrow_mut(|cache| {
                if cache.len() >= 32768 {
                    cache.clear();
                }
                for (i, v) in pending.into_iter().zip(values) {
                    cache.insert((candidates[i].map(|x| x as i8), ctx), -v);
                    scores[i] = Some(-v);
                }
            });
        }
        MoneyScores(scores)
    }
}
