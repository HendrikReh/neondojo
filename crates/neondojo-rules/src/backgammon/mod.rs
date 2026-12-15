//! Standard backgammon without any file format, engine or database: boards,
//! legal checker turns and GNUbg position and match IDs. The board is absolute:
//! White moves 24 -> 1, positive checkers; Black moves 1 -> 24, negative
//! checkers. Index 0 is Black's bar, and index 25 is White's bar.

pub mod board;
pub mod cube;
pub mod game;
pub mod ids;
pub mod notation;
mod rules;
pub use board::{initial_board, local_board, valid_board};
pub use cube::{CubeOutcome, proper_cube_outcome, too_good_to_double};
pub use rules::{
    AbsoluteCheckerTurn, CheckerPath, apply_checker_turn, checker_paths, checker_turn_from_path,
    expand_joined_play,
};

#[cfg(test)]
mod tests {
    /// Import, engine, UI and play code depend on the rules, never the reverse.
    #[test]
    fn the_rules_depend_on_no_other_module() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/backgammon");
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            let source = std::fs::read_to_string(&path).unwrap();
            for (index, _) in source.match_indices(concat!("crate", "::")) {
                assert!(
                    source[index..].starts_with(concat!("crate", "::backgammon")),
                    "{}: {}",
                    path.display(),
                    source[index..].lines().next().unwrap()
                );
            }
        }
    }
}
