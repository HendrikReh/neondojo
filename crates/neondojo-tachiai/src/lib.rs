//! Native port of TachiAI, the neural-net evaluator of BGBlitz.
//!
//! The port is authorized by BGBlitz's author. It never ships BGBlitz's
//! weights: [`Weights::load`] reads them from a local BGBlitz install
//! (`system/bot/tachiai/` under [`DEFAULT_BGBLITZ_HOME`]).
//!
//! Status: weight loading, the forward pass, network selection and the
//! output post-processing match BGBlitz 3.4.x bit for bit on the reference
//! positions (see `tests/oracle.rs`). The input encoding, the Bebop bearoff
//! database and the search are still to be ported.

mod activation;
mod board;
mod fdlibm;
mod net;
mod outputs;
mod select;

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
