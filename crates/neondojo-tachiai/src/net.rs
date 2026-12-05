//! TachiAI's weight files and the network forward pass.
//!
//! A weight file starts with one ASCII line,
//! `<training games> <inputs> <hidden> <outputs> <bool> <f64> <f64> <f64>`,
//! followed by big-endian `f64` weights: `(inputs + 1) x hidden` input weights
//! stored input-major with the bias row last, then `(hidden + 1) x outputs`
//! hidden weights, again with the bias row last.

use std::fmt;
use std::path::{Path, PathBuf};

use crate::activation::SigmoidTable;

/// The networks of a TachiAI weight set, in BGBlitz's own order
/// (`getNet(0..6)`), with the file suffix each one is stored under.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NetKind {
    /// "Running Net": contact is broken.
    Race,
    Contact,
    Crashed,
    Backgame,
    PrimeVsPrime,
    Containment,
}

impl NetKind {
    pub const ALL: [NetKind; 6] = [
        NetKind::Race,
        NetKind::Contact,
        NetKind::Crashed,
        NetKind::Backgame,
        NetKind::PrimeVsPrime,
        NetKind::Containment,
    ];

    pub const fn suffix(self) -> &'static str {
        match self {
            NetKind::Race => "rnn",
            NetKind::Contact => "cnn",
            NetKind::Crashed => "knn",
            NetKind::Backgame => "bnn",
            NetKind::PrimeVsPrime => "pnn",
            NetKind::Containment => "tnn",
        }
    }

    /// BGBlitz's name for the network.
    pub const fn name(self) -> &'static str {
        match self {
            NetKind::Race => "Running Net",
            NetKind::Contact => "Contact Net",
            NetKind::Crashed => "Crashed Net",
            NetKind::Backgame => "Backgame Net",
            NetKind::PrimeVsPrime => "Prime vs. Prime Net",
            NetKind::Containment => "Containment Net",
        }
    }

    pub const fn index(self) -> usize {
        match self {
            NetKind::Race => 0,
            NetKind::Contact => 1,
            NetKind::Crashed => 2,
            NetKind::Backgame => 3,
            NetKind::PrimeVsPrime => 4,
            NetKind::Containment => 5,
        }
    }
}

#[derive(Debug)]
pub enum WeightsError {
    Io(PathBuf, std::io::Error),
    Format(PathBuf, String),
}

impl fmt::Display for WeightsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WeightsError::Io(path, error) => write!(f, "{}: {error}", path.display()),
            WeightsError::Format(path, message) => {
                write!(
                    f,
                    "{}: not a TachiAI weight file: {message}",
                    path.display()
                )
            }
        }
    }
}

impl std::error::Error for WeightsError {}

/// One fully connected network with a single hidden layer.
#[derive(Debug, Clone)]
pub struct Net {
    inputs: usize,
    hidden: usize,
    outputs: usize,
    training_games: u64,
    /// `(inputs + 1) * hidden`, input-major, bias row last.
    input_weights: Vec<f64>,
    /// `(hidden + 1) * outputs`, hidden-major, bias row last.
    hidden_weights: Vec<f64>,
}

impl Net {
    pub fn read(path: &Path) -> Result<Self, WeightsError> {
        let bytes = std::fs::read(path).map_err(|error| WeightsError::Io(path.into(), error))?;
        Self::parse(&bytes).map_err(|message| WeightsError::Format(path.into(), message))
    }

    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        let newline = bytes
            .iter()
            .position(|&b| b == b'\n')
            .ok_or("missing header line")?;
        let header = std::str::from_utf8(&bytes[..newline]).map_err(|_| "header is not ASCII")?;
        let fields: Vec<&str> = header.split_ascii_whitespace().collect();
        if fields.len() < 4 {
            return Err(format!("header has {} fields", fields.len()));
        }
        let number = |index: usize| -> Result<u64, String> {
            fields[index]
                .parse()
                .map_err(|_| format!("header field {index} is not a number: {}", fields[index]))
        };
        let training_games = number(0)?;
        let inputs = number(1)? as usize;
        let hidden = number(2)? as usize;
        let outputs = number(3)? as usize;
        if inputs == 0 || hidden == 0 || outputs == 0 {
            return Err("network has an empty layer".into());
        }
        let input_count = (inputs + 1) * hidden;
        let hidden_count = (hidden + 1) * outputs;
        let body = &bytes[newline + 1..];
        let expected = (input_count + hidden_count) * 8;
        if body.len() != expected {
            return Err(format!(
                "{inputs}-{hidden}-{outputs} network needs {expected} weight bytes, found {}",
                body.len()
            ));
        }
        let mut values = body
            .as_chunks::<8>()
            .0
            .iter()
            .map(|&chunk| f64::from_be_bytes(chunk));
        let input_weights: Vec<f64> = values.by_ref().take(input_count).collect();
        let hidden_weights: Vec<f64> = values.collect();
        if input_weights
            .iter()
            .chain(&hidden_weights)
            .any(|w| !w.is_finite())
        {
            return Err("weights contain a non-finite value".into());
        }
        Ok(Self {
            inputs,
            hidden,
            outputs,
            training_games,
            input_weights,
            hidden_weights,
        })
    }

    pub fn inputs(&self) -> usize {
        self.inputs
    }

    pub fn hidden(&self) -> usize {
        self.hidden
    }

    pub fn outputs(&self) -> usize {
        self.outputs
    }

    pub fn training_games(&self) -> u64 {
        self.training_games
    }

    /// Runs the network on `input` (without the bias unit) in the same order
    /// of operations as BGBlitz's plain Java evaluator, so the result is
    /// identical to the last bit.
    pub fn evaluate(&self, table: &SigmoidTable, input: &[f64]) -> Vec<f64> {
        assert_eq!(input.len(), self.inputs, "input vector length");
        let mut hidden = vec![0.0; self.hidden + 1];
        let bias = std::iter::once(&1.0);
        for (row, &value) in input.iter().chain(bias).enumerate() {
            if value == 0.0 {
                continue;
            }
            let weights = &self.input_weights[row * self.hidden..(row + 1) * self.hidden];
            for (sum, &weight) in hidden.iter_mut().zip(weights) {
                *sum += value * weight;
            }
        }
        for unit in &mut hidden[..self.hidden] {
            *unit = table.eval(*unit);
        }
        hidden[self.hidden] = 1.0;
        let mut output = vec![0.0; self.outputs];
        for (row, &value) in hidden.iter().enumerate() {
            let weights = &self.hidden_weights[row * self.outputs..(row + 1) * self.outputs];
            for (sum, &weight) in output.iter_mut().zip(weights) {
                *sum += value * weight;
            }
        }
        for unit in &mut output {
            *unit = table.eval(*unit);
        }
        output
    }
}

/// The six networks of one weight set.
#[derive(Debug, Clone)]
pub struct Weights {
    nets: Vec<Net>,
}

impl Weights {
    /// Loads `<home>/system/bot/tachiai/<set>.<suffix>` for every network.
    pub fn load(bgblitz_home: &Path, set: &str) -> Result<Self, WeightsError> {
        let dir = bgblitz_home.join("system/bot/tachiai");
        let nets = NetKind::ALL
            .iter()
            .map(|kind| Net::read(&dir.join(format!("{set}.{}", kind.suffix()))))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self { nets })
    }

    pub fn net(&self, kind: NetKind) -> &Net {
        &self.nets[kind.index()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(inputs: usize, hidden: usize, outputs: usize, weights: &[f64]) -> Vec<u8> {
        let mut bytes = format!("7 {inputs} {hidden} {outputs} false 0.0 0.1 0.1\n").into_bytes();
        for w in weights {
            bytes.extend_from_slice(&w.to_be_bytes());
        }
        bytes
    }

    #[test]
    fn parses_header_and_weight_layout() {
        // 2 inputs, 1 hidden, 1 output: 3 input weights (bias last), 2 hidden weights.
        let net = Net::parse(&file(2, 1, 1, &[1.0, 2.0, 3.0, 4.0, 5.0])).unwrap();
        assert_eq!((net.inputs(), net.hidden(), net.outputs()), (2, 1, 1));
        assert_eq!(net.training_games(), 7);
        let table = SigmoidTable::tachiai();
        // hidden = s(1*0.5 + 2*0.25 + 3) = s(4); output = s(4*s(4) + 5)
        let out = net.evaluate(&table, &[0.5, 0.25]);
        let expected = table.eval(4.0 * table.eval(4.0) + 5.0);
        assert_eq!(out, vec![expected]);
    }

    #[test]
    fn rejects_truncated_files() {
        let error = Net::parse(&file(2, 1, 1, &[1.0, 2.0, 3.0, 4.0])).unwrap_err();
        assert!(error.contains("needs 40 weight bytes"), "{error}");
        assert!(Net::parse(b"no newline").is_err());
    }
}
