// SPDX-License-Identifier: MPL-2.0
//! Helpers shared by the oracle tests: fixture decoding, cube contexts, the
//! engine under test and a mismatch collector.
#![allow(dead_code)]

use std::fmt::Debug;
use std::path::{Path, PathBuf};

use neongammon_engine::bearoff::BearoffDb;
use neongammon_engine::board::Board;
use neongammon_engine::cube::CubeOwner;
use neongammon_engine::match_equity::MatchInfo;
use neongammon_engine::{CubeContext, Engine, Stage11};
use serde::Deserialize;

#[derive(Deserialize)]
pub struct Context {
    pub cube_value: i32,
    pub owner: String,
    pub away1: i32,
    pub away2: i32,
    pub is_crawford: bool,
    pub jacoby: bool,
    pub beaver: bool,
    pub max_cube_value: i32,
}

impl Context {
    pub fn owner(&self) -> CubeOwner {
        match self.owner.as_str() {
            "centered" => CubeOwner::Centered,
            "player" => CubeOwner::Player,
            "opponent" => CubeOwner::Opponent,
            other => panic!("unknown owner {other}"),
        }
    }

    pub fn match_info(&self) -> MatchInfo {
        MatchInfo::new(self.away1, self.away2, self.is_crawford).unwrap()
    }

    pub fn cube_context(&self) -> CubeContext {
        CubeContext {
            cube_value: self.cube_value,
            owner: self.owner(),
            match_info: self.match_info(),
            jacoby: self.jacoby,
            beaver: self.beaver,
            max_cube_value: self.max_cube_value,
        }
    }
}

pub fn board(v: &[i32]) -> Board {
    v.try_into().expect("26 entries")
}

pub fn bytes(hex: &str) -> Vec<u8> {
    (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect()
}

pub fn f32s(hex: &str) -> Vec<f32> {
    bytes(hex)
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| f32::from_le_bytes(*c))
        .collect()
}

pub fn f64s(hex: &str) -> Vec<f64> {
    bytes(hex)
        .as_chunks::<8>()
        .0
        .iter()
        .map(|c| f64::from_le_bytes(*c))
        .collect()
}

pub fn probs(hex: &str) -> [f32; 5] {
    f32s(hex).try_into().unwrap()
}

pub fn read_fixture<T: serde::de::DeserializeOwned>(name: &str) -> T {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

/// Collects mismatches so one run reports how many cases differ.
#[derive(Default)]
pub struct Mismatches(Vec<String>, usize);

impl Mismatches {
    pub fn check<T: PartialEq + Debug>(&mut self, what: impl FnOnce() -> String, got: T, want: T) {
        self.1 += 1;
        if got != want {
            self.0
                .push(format!("{}: got {got:?}, want {want:?}", what()));
        }
    }

    pub fn bits32(&mut self, what: impl FnOnce() -> String, got: &[f32], want: &[f32]) {
        let g: Vec<u32> = got.iter().map(|x| x.to_bits()).collect();
        let w: Vec<u32> = want.iter().map(|x| x.to_bits()).collect();
        self.1 += 1;
        if g != w {
            self.0
                .push(format!("{}: got {got:?}, want {want:?}", what()));
        }
    }

    pub fn bits64(&mut self, what: impl FnOnce() -> String, got: &[f64], want: &[f64]) {
        let g: Vec<u64> = got.iter().map(|x| x.to_bits()).collect();
        let w: Vec<u64> = want.iter().map(|x| x.to_bits()).collect();
        self.1 += 1;
        if g != w {
            self.0
                .push(format!("{}: got {got:?}, want {want:?}", what()));
        }
    }

    pub fn assert_none(self, name: &str) {
        let Self(found, total) = self;
        for m in found.iter().take(12) {
            eprintln!("{name}: {m}");
        }
        assert!(
            found.is_empty(),
            "{name}: {} of {total} checks differ",
            found.len()
        );
    }
}

/// The engine under test, its searches on `NEONGAMMON_SEARCH_THREADS`
/// threads (default 4; 1 searches serially).
pub fn engine() -> Option<Engine> {
    let Some(dir) = std::env::var_os("NEONGAMMON_MODELS_DIR") else {
        eprintln!("NEONGAMMON_MODELS_DIR not set: analysis comparison skipped");
        return None;
    };
    let dir = PathBuf::from(dir);
    let model = Stage11::load(&dir).unwrap();
    let db = BearoffDb::load(&dir.join(Path::new("../data/bearoff_1sided.db"))).unwrap();
    let threads = std::env::var("NEONGAMMON_SEARCH_THREADS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(4);
    Some(
        Engine::new(model, Some(db))
            .with_search_threads(threads)
            .unwrap(),
    )
}
