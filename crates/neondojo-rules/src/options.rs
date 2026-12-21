//! Authoritative option tables embedded from `shared/configuration-options.json`.

use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::LazyLock;

/// Raw embedded `shared/configuration-options.json` document, for the
/// sections the backend deserializes into its own types.
pub static OPTIONS: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../shared/configuration-options.json"))
        .expect("valid embedded configuration options")
});

/// The sections of [`OPTIONS`] this crate serves, parsed once.
#[derive(Deserialize)]
struct SharedOptions {
    default_position_columns: Vec<String>,
    default_move_preview_arrow_color: String,
    move_preview_arrow_colors: Vec<String>,
    move_preview_arrow_opacity: DefaultedRange,
    board_themes: Vec<String>,
    analysis_board_width: Range,
    engine_threads: BTreeMap<String, EngineThreads>,
    match_file_extensions: Vec<String>,
    parallel_analysis_jobs: DefaultedRange,
    /// Engine -> purpose (`analysis`, `play`, `duel`) -> verified depths.
    engine_profiles: BTreeMap<String, BTreeMap<String, Vec<i32>>>,
}

#[derive(Deserialize)]
struct Range {
    min: i32,
    max: i32,
}

#[derive(Deserialize)]
struct DefaultedRange {
    min: i32,
    max: i32,
    default: i32,
}

#[derive(Deserialize)]
struct EngineThreads {
    min: i32,
    /// Purpose (`analysis`, `play`) -> default thread count.
    default: BTreeMap<String, i32>,
}

static SHARED: LazyLock<SharedOptions> = LazyLock::new(|| {
    SharedOptions::deserialize(&*OPTIONS).expect("valid embedded configuration option tables")
});

fn strs(values: &'static [String]) -> Vec<&'static str> {
    values.iter().map(String::as_str).collect()
}

/// Inclusive range and default for simultaneously running analysis jobs.
pub fn parallel_analysis_jobs() -> (i32, i32, i32) {
    let jobs = &SHARED.parallel_analysis_jobs;
    (jobs.min, jobs.max, jobs.default)
}

pub fn engine_min_threads(engine: &str) -> i32 {
    SHARED
        .engine_threads
        .get(engine)
        .expect("valid embedded minimum thread count")
        .min
}

pub fn engine_default_threads(engine: &str, purpose: &str) -> i32 {
    SHARED
        .engine_threads
        .get(engine)
        .and_then(|threads| threads.default.get(purpose))
        .copied()
        .expect("valid embedded default thread count")
}

/// Verified provider profiles, shared with client normalization and catalogs.
pub fn engine_depths(engine: &str, purpose: &str) -> Vec<i32> {
    SHARED
        .engine_profiles
        .get(engine)
        .and_then(|purposes| purposes.get(purpose))
        .cloned()
        .unwrap_or_default()
}

/// Supported board theme identifiers in canonical gallery order.
pub fn board_themes() -> Vec<&'static str> {
    strs(&SHARED.board_themes)
}

/// Canonical archive stems are shared by profile validation and the ZIP importer.
pub fn valid_bgblitz_slug(slug: &str) -> bool {
    !slug.is_empty()
        && slug.len() <= 251
        && slug
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_'))
}

pub fn valid_board_theme(id: &str) -> bool {
    if let Some(slug) = id.strip_prefix("bgblitz:") {
        valid_bgblitz_slug(slug)
    } else {
        SHARED.board_themes.iter().any(|theme| theme == id)
    }
}

/// Default preset color for interactive hover move-preview arrows.
pub fn default_move_preview_arrow_color() -> &'static str {
    &SHARED.default_move_preview_arrow_color
}

/// Supported preset colors for interactive hover move-preview arrows in display order.
pub fn move_preview_arrow_colors() -> Vec<&'static str> {
    strs(&SHARED.move_preview_arrow_colors)
}

pub fn valid_move_preview_arrow_color(id: &str) -> bool {
    SHARED
        .move_preview_arrow_colors
        .iter()
        .any(|color| color == id)
}

/// Inclusive range and default (percentage `20..=100`) for interactive hover move-preview arrow opacity.
pub fn move_preview_arrow_opacity_bounds() -> (i32, i32, i32) {
    let opacity = &SHARED.move_preview_arrow_opacity;
    (opacity.min, opacity.max, opacity.default)
}

pub fn valid_move_preview_arrow_opacity(opacity: i32) -> bool {
    let (min, max, _) = move_preview_arrow_opacity_bounds();
    (min..=max).contains(&opacity)
}

/// Supported match file extensions (lowercase, with leading dot).
pub fn match_file_extensions() -> Vec<&'static str> {
    strs(&SHARED.match_file_extensions)
}

/// Default visible data columns of Saved Positions, in display order.
pub fn default_position_columns() -> Vec<&'static str> {
    strs(&SHARED.default_position_columns)
}

/// Inclusive logical pixel width bounds for the Analysis board pane.
pub fn analysis_board_width_bounds() -> (i32, i32) {
    let width = &SHARED.analysis_board_width;
    (width.min, width.max)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_shared_options_are_valid_and_consistent() {
        let (min_jobs, max_jobs, default_jobs) = parallel_analysis_jobs();
        assert!(min_jobs >= 1 && default_jobs >= min_jobs && default_jobs <= max_jobs);
        assert_eq!(engine_depths("gnubg", "analysis"), vec![1, 2, 3, 4, 5]);
        assert_eq!(engine_depths("neongammon", "analysis"), vec![1, 2, 3, 4]);
        assert_eq!(engine_depths("neongammon", "play"), vec![1, 2]);
        assert_eq!(engine_depths("neongammon", "duel"), vec![1, 2, 3, 4]);
        assert_eq!(engine_min_threads("gnubg"), 1);
        assert_eq!(engine_default_threads("gnubg", "analysis"), 1);
        // The retired Python NeonGammon has no options.
        assert!(OPTIONS["engine_profiles"].get("bgsage").is_none());
        assert!(OPTIONS["engine_threads"].get("bgsage").is_none());
        assert_eq!(engine_depths("tachiai", "analysis"), vec![1, 2, 3, 4]);
        assert_eq!(engine_depths("tachiai", "play"), vec![1, 2, 3, 4]);
        assert_eq!(engine_depths("tachiai", "duel"), vec![1, 2, 3, 4]);
        assert_eq!(engine_min_threads("tachiai"), 1);
        assert_eq!(engine_default_threads("tachiai", "analysis"), 4);
        assert_eq!(engine_default_threads("tachiai", "play"), 2);
        assert_eq!(engine_depths("puretd", "analysis"), vec![1, 2, 3, 4]);
        assert_eq!(engine_depths("puretd", "play"), vec![1, 2, 3]);
        assert_eq!(engine_depths("puretd", "duel"), vec![1, 2, 3]);
        assert_eq!(engine_min_threads("puretd"), 1);
        assert_eq!(engine_default_threads("puretd", "analysis"), 4);
        assert_eq!(engine_default_threads("puretd", "play"), 2);
        assert_eq!(engine_min_threads("neongammon"), 2);
        assert_eq!(engine_default_threads("neongammon", "analysis"), 4);
        assert_eq!(engine_default_threads("neongammon", "play"), 2);
        assert_eq!(analysis_board_width_bounds(), (320, 1680));
        assert!(valid_board_theme("leonie"));
        assert!(valid_board_theme("miami"));
        assert_eq!(board_themes().len(), 11);
        assert!(board_themes().contains(&"forest"));
        assert!(board_themes().iter().all(|t| !t.starts_with("bgblitz:")));
        assert!(valid_board_theme("forest"));
        assert!(valid_board_theme("bgblitz:bg-earth"));
        assert!(!valid_board_theme("bgblitz:"));
        assert!(!valid_board_theme("unknown-theme"));
        assert_eq!(default_move_preview_arrow_color(), "orange");
        assert!(valid_move_preview_arrow_color("orange"));
        assert!(!valid_move_preview_arrow_color("magenta"));
        assert_eq!(
            move_preview_arrow_colors(),
            vec![
                "orange", "yellow", "green", "cyan", "blue", "purple", "red", "white"
            ]
        );
        assert_eq!(move_preview_arrow_opacity_bounds(), (20, 100, 100));
        assert!(valid_move_preview_arrow_opacity(20));
        assert!(valid_move_preview_arrow_opacity(100));
        assert!(!valid_move_preview_arrow_opacity(19));
        assert!(!valid_move_preview_arrow_opacity(101));
        assert!(match_file_extensions().contains(&".xg"));
        assert_eq!(
            default_position_columns(),
            vec!["origin", "game", "ply", "player", "dice", "score", "loss"]
        );
        assert!(engine_depths("unknown", "analysis").is_empty());
        assert!(engine_depths("gnubg", "unknown").is_empty());
    }
}
