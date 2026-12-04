//! Native port of TachiAI, the neural-net evaluator of BGBlitz.
//!
//! The port is authorized by BGBlitz's author. It never ships BGBlitz's
//! weights: [`Weights::load`] reads them from a local BGBlitz install
//! (`system/bot/tachiai/` under [`DEFAULT_BGBLITZ_HOME`]).
//!
//! Status: weight loading and the network forward pass match BGBlitz 3.4.x
//! bit for bit on the reference inputs (see `tests/oracle.rs`). The input
//! encoding, network selection and search are still to be ported.

mod activation;
mod fdlibm;
mod net;

pub use activation::SigmoidTable;
/// Java's `StrictMath.exp`, which BGBlitz's sigmoid table is built with.
pub use fdlibm::exp as strict_exp;
pub use net::{Net, NetKind, Weights, WeightsError};

/// Where BGBlitz installs itself on macOS.
pub const DEFAULT_BGBLITZ_HOME: &str = "/Applications/BGBlitz";

/// The weight set the current TachiAI ("TachiAI6_nf") loads.
pub const DEFAULT_WEIGHT_SET: &str = "v6_192_nf";
