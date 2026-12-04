//! Native port of TachiAI, the neural-net evaluator of BGBlitz.
//!
//! The port is authorized by BGBlitz's author. It never ships BGBlitz's
//! weights: [`Weights::load`] reads them from a local BGBlitz install
//! (`system/bot/tachiai/` under [`DEFAULT_BGBLITZ_HOME`]).
//!
//! Status: the 1-ply evaluation ([`Evaluator::evaluate`]: network
//! selection, input encoding, forward pass and output post-processing)
//! matches BGBlitz 3.4.x bit for bit on the reference positions (see
//! `tests/oracle.rs`). The Bebop bearoff database, the search, the cube and
//! match equities are still to be ported.

mod activation;
mod board;
mod encode;
mod fdlibm;
mod java_sin;
mod net;
mod outputs;
mod select;

use std::path::Path;

pub use activation::SigmoidTable;
pub use board::{Board, BoardError, Side};
/// Java's `StrictMath.exp`, which BGBlitz's sigmoid table is built with.
pub use fdlibm::exp as strict_exp;
pub use net::{Net, NetKind, Weights, WeightsError};
pub use outputs::Equity;

/// Where BGBlitz installs itself on macOS.
pub const DEFAULT_BGBLITZ_HOME: &str = "/Applications/BGBlitz";

/// The weight set the current TachiAI ("TachiAI6_nf") loads.
pub const DEFAULT_WEIGHT_SET: &str = "v6_192_nf";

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

/// The result of a 1-ply evaluation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Evaluation {
    /// The network that ran, `None` for a finished game.
    pub net: Option<NetKind>,
    /// The clamped outputs from the side on roll's view: P(win backgammon),
    /// P(win gammon), P(win), P(lose gammon), P(lose backgammon).
    pub outputs: [f64; 5],
    /// Probabilities and cubeless equity from the requested view.
    pub equity: Equity,
}

/// TachiAI's 1-ply evaluator: one weight set and its activation table.
pub struct Evaluator {
    weights: Weights,
    table: SigmoidTable,
}

impl Evaluator {
    pub fn new(weights: Weights) -> Self {
        Self {
            weights,
            table: SigmoidTable::tachiai(),
        }
    }

    /// Loads weight set `set` from the BGBlitz install at `bgblitz_home`.
    pub fn load(bgblitz_home: &Path, set: &str) -> Result<Self, WeightsError> {
        Weights::load(bgblitz_home, set).map(Self::new)
    }

    pub fn weights(&self) -> &Weights {
        &self.weights
    }

    /// Evaluates `board` with `on_roll` to play (before the roll) and reports
    /// the equity seen by `view`. Bebop is not ported: bearoff positions use
    /// the race net, as BGBlitz does with Bebop switched off.
    pub fn evaluate(&self, board: &Board, on_roll: Side, view: Side) -> Evaluation {
        let net = board.network(on_roll);
        let raw = match net {
            None => [0.0; 5],
            Some(kind) => {
                let inputs = board.inputs(on_roll, kind);
                self.weights
                    .net(kind)
                    .evaluate(&self.table, &inputs)
                    .try_into()
                    .expect("TachiAI networks have five outputs")
            }
        };
        let (outputs, equity) = postprocess(board, on_roll, view, net, raw);
        Evaluation {
            net,
            outputs,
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
