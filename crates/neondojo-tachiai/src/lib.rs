//! Native port of TachiAI, the neural-net evaluator of BGBlitz.
//!
//! The port is authorized by BGBlitz's author. It never ships BGBlitz's
//! weights: [`Weights::load`] reads them from a local BGBlitz install
//! (`system/bot/tachiai/` under [`DEFAULT_BGBLITZ_HOME`]).
//!
//! Status: these match BGBlitz 3.4.x bit for bit on the reference
//! positions, with BGBlitz's cache off and no noise:
//!
//! * the 1-ply evaluation ([`Evaluator::evaluate`]: network selection, input
//!   encoding, forward pass, output post-processing and the Bebop bearoff
//!   database; `tests/oracle.rs`);
//! * the multi-ply search ([`Evaluator::evaluate_ply`],
//!   [`Evaluator::choose_move`]) in money play (`tests/search.rs`) and in
//!   match play with a [`MatchContext`] (`tests/matchplay.rs`);
//! * the match equity tables ([`Met`]: BGBlitz's default, its cubeless
//!   table and the `.met` files it reads);
//! * the cube decisions ([`Evaluator::money_cube_decision`],
//!   [`Evaluator::match_cube_decision`]; `tests/cube.rs`);
//! * the rollouts ([`Evaluator::rollout_position`],
//!   [`Evaluator::rollout_plays`]: dice, candidate plays, trials with and
//!   without the cube, cube decisions, truncation, variance reduction and
//!   statistics, in money and match play; `tests/rollout.rs`).
//!
//! [`Evaluator::rank_plays`] and [`Evaluator::analyze_cube`] combine them
//! for an analysis. The values and the order of the checker plays match
//! BGBlitz's analyser bit for bit too ([`Evaluator::best_plays`];
//! `tests/analysis.rs`).
//!
//! The app calls only part of the public interface. The rest, such as
//! [`cdf_table`], [`bgblitz_plays`] and [`Evaluator::set_search_filter`],
//! lets those tests compare each stage with BGBlitz.

mod activation;
pub mod analysis;
mod bebop;
mod board;
mod cube;
mod encode;
mod enhanced;
mod fdlibm;
mod java_sin;
mod met;
mod movegen;
mod net;
mod outputs;
pub mod rollout;
mod search;
mod select;
mod zobrist;

use std::fmt;
use std::path::{Path, PathBuf};

pub use activation::SigmoidTable;
pub use analysis::{CubeAnalysis, RankedPlay, Scoring, list_order};
pub use bebop::{Bebop, BebopError};
pub use board::{Board, BoardError, Side};
pub use cube::{CubeAction, CubeDecision, CubeParams, CubeResponse, CubeState, MetError};
/// Java's `StrictMath.exp`, which BGBlitz's sigmoid table is built with.
pub use fdlibm::exp as strict_exp;
pub use met::{Emg, GameState, MatchContext, Met, MetSource};
pub use net::{Net, NetKind, Weights, WeightsError};
pub use outputs::Equity;
pub use rollout::{
    CubeLine, CubeRollout, Rollout, RolloutControl, RolloutError, RolloutGame, RolloutPosition,
    RolloutSettings, RolloutStat,
};
pub use search::{FilterLevel, Play, SearchEquity, SearchFilter};

/// This port's version, saved with analyses so that results stay traceable.
/// Raise it when a change alters results: a job saved by another version is
/// refused instead of being continued with different values.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Where BGBlitz installs itself on macOS.
pub const DEFAULT_BGBLITZ_HOME: &str = "/Applications/BGBlitz";

/// The weight set the current TachiAI ("TachiAI6_nf") loads.
pub const DEFAULT_WEIGHT_SET: &str = "v6_192_nf";

/// The files [`Evaluator::load`] reads for weight set `set`, in a fixed
/// order: one per network, then the Bebop database. Hash them to identify
/// an installation.
pub fn data_files(bgblitz_home: &Path, set: &str) -> Vec<PathBuf> {
    let nets = bgblitz_home.join("system/bot/tachiai");
    NetKind::ALL
        .iter()
        .map(|kind| nets.join(format!("{set}.{}", kind.suffix())))
        .chain(std::iter::once(bgblitz_home.join("system/bebop/bebop.dat")))
        .collect()
}

impl Board {
    /// The inputs TachiAI feeds network `kind` when `on_roll` is to play,
    /// without the trailing bias unit.
    pub fn inputs(&self, on_roll: Side, kind: NetKind) -> Vec<f64> {
        encode::encode(self, on_roll.sign(), kind)
    }

    /// The network TachiAI evaluates this position with when `on_roll` is to
    /// play, or `None` once the game is over (no network runs then).
    pub fn network(&self, on_roll: Side) -> Option<NetKind> {
        (!self.is_game_over()).then(|| self.select_net(on_roll.sign()))
    }
}

/// TachiAI's 1-ply post-processing: turns the raw outputs of `net` for the
/// side on roll into the clamped outputs and the [`Equity`] seen by `view`.
/// With `net == None` (game over) the outputs come from the board and `raw`
/// is ignored.
pub fn postprocess(
    board: &Board,
    on_roll: Side,
    view: Side,
    net: Option<NetKind>,
    raw: [f64; 5],
) -> ([f64; 5], Equity) {
    let (x, y) = (on_roll.sign(), view.sign());
    let mut out = match net {
        None => outputs::game_over_outputs(board, x),
        Some(_) => raw,
    };
    if net == Some(NetKind::Race) {
        outputs::race_adjust(board, x, y, &mut out);
    }
    outputs::clamp(&mut out);
    let contact = matches!(net, Some(kind) if kind != NetKind::Race);
    let equity = outputs::equity(board, x, y, &out, contact);
    (out, equity)
}

/// What answered a 1-ply evaluation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// One side has borne off all its checkers; no network runs.
    GameOver,
    Net(NetKind),
    /// The Bebop bearoff database.
    Bebop,
}

/// The result of a 1-ply evaluation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Evaluation {
    pub source: Source,
    /// The clamped outputs from the side on roll's view: P(win backgammon),
    /// P(win gammon), P(win), P(lose gammon), P(lose backgammon). `None`
    /// when Bebop answered.
    pub outputs: Option<[f64; 5]>,
    /// Probabilities and cubeless equity from the requested view.
    pub equity: Equity,
}

#[derive(Debug)]
pub enum LoadError {
    Weights(WeightsError),
    Bebop(BebopError),
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LoadError::Weights(error) => error.fmt(f),
            LoadError::Bebop(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for LoadError {}

/// TachiAI's 1-ply evaluator: one weight set, its activation table and,
/// optionally, the Bebop bearoff database.
pub struct Evaluator {
    weights: Weights,
    table: SigmoidTable,
    bebop: Option<Bebop>,
    bebop_tiebreak: bool,
    search_filter: SearchFilter,
    cube_params: CubeParams,
    threads: usize,
}

impl Evaluator {
    /// An evaluator without Bebop: bearoff positions use the race net, as
    /// BGBlitz does with Bebop switched off.
    pub fn new(weights: Weights) -> Self {
        Self {
            weights,
            table: SigmoidTable::tachiai(),
            bebop: None,
            bebop_tiebreak: true,
            search_filter: SearchFilter::default(),
            cube_params: CubeParams::default(),
            threads: std::thread::available_parallelism().map_or(1, usize::from),
        }
    }

    /// The candidate filter of [`Evaluator::choose_move`] (BGBlitz's
    /// `setMultiSearchFilter`; its default unless set).
    pub fn set_search_filter(&mut self, filter: SearchFilter) {
        self.search_filter = filter;
    }

    /// Threads for the top level of a search (default: all cores). Results
    /// do not depend on it.
    pub fn set_threads(&mut self, threads: usize) {
        self.threads = threads.max(1);
    }

    /// The threads of a search or a rollout.
    pub fn threads(&self) -> usize {
        self.threads
    }

    /// Adds the Bebop bearoff database.
    pub fn with_bebop(mut self, bebop: Bebop) -> Self {
        self.bebop = Some(bebop);
        self
    }

    /// Bebop's tie-break nudges (on by default, as in the BGBlitz app; see
    /// [`Bebop`]). BGBlitz switches them off only when it runs its plain
    /// Java forward pass, as the reference oracle does.
    pub fn set_bebop_tiebreak(&mut self, on: bool) {
        self.bebop_tiebreak = on;
    }

    /// Loads weight set `set` and the Bebop database from the BGBlitz
    /// install at `bgblitz_home`, set up as the BGBlitz app uses them.
    pub fn load(bgblitz_home: &Path, set: &str) -> Result<Self, LoadError> {
        let weights = Weights::load(bgblitz_home, set).map_err(LoadError::Weights)?;
        let bebop = Bebop::load(bgblitz_home).map_err(LoadError::Bebop)?;
        Ok(Self::new(weights).with_bebop(bebop))
    }

    pub fn weights(&self) -> &Weights {
        &self.weights
    }

    /// What will answer for `board` with `on_roll` to play.
    pub fn source(&self, board: &Board, on_roll: Side) -> Source {
        match board.network(on_roll) {
            None => Source::GameOver,
            Some(NetKind::Race) if self.bebop.is_some() && bebop::applies(board) => Source::Bebop,
            Some(kind) => Source::Net(kind),
        }
    }

    /// Evaluates `board` with `on_roll` to play (before the roll) and reports
    /// the equity seen by `view`.
    pub fn evaluate(&self, board: &Board, on_roll: Side, view: Side) -> Evaluation {
        let source = self.source(board, on_roll);
        let raw = match source {
            Source::Bebop => {
                let bebop = self.bebop.as_ref().expect("Bebop is loaded");
                let equity =
                    bebop.evaluate(board, on_roll.sign(), view.sign(), self.bebop_tiebreak);
                return Evaluation {
                    source,
                    outputs: None,
                    equity,
                };
            }
            Source::GameOver => [0.0; 5],
            Source::Net(kind) => {
                let inputs = board.inputs(on_roll, kind);
                self.weights
                    .net(kind)
                    .evaluate(&self.table, &inputs)
                    .try_into()
                    .expect("TachiAI networks have five outputs")
            }
        };
        let net = match source {
            Source::Net(kind) => Some(kind),
            _ => None,
        };
        let (outputs, equity) = postprocess(board, on_roll, view, net, raw);
        Evaluation {
            source,
            outputs: Some(outputs),
            equity,
        }
    }
}

/// The normal-CDF table of `fbut.math.c` (knots, values, slopes and
/// intercepts), for checking it against a dump from BGBlitz.
#[doc(hidden)]
pub fn cdf_table() -> [&'static [f64]; 4] {
    encode::CdfTable::get().arrays()
}

/// BGBlitz's plays for `on_roll` with the dice in this order, in its
/// generation order, with each resulting position's hash (`Board.hashCode`
/// for a centred cube), for checking both against BGBlitz.
#[doc(hidden)]
pub fn bgblitz_plays(board: &Board, on_roll: Side, (d1, d2): (i32, i32)) -> Vec<(Board, i32)> {
    movegen::plays(board, on_roll.sign(), d1, d2)
        .into_iter()
        // A centred cube (value 1, no owner) adds `^ 1 ^ 0`.
        .map(|(_, position)| (position, zobrist::hash(&position) ^ 1))
        .collect()
}
