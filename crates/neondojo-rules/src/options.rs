//! Authoritative option tables embedded from `shared/configuration-options.json`
//! and `shared/neongammon-releases.json`.

use serde_json::Value;
use std::sync::LazyLock;

/// Raw embedded `shared/configuration-options.json` document.
pub static OPTIONS: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../shared/configuration-options.json"))
        .expect("valid embedded configuration options")
});

/// Raw embedded `shared/neongammon-releases.json` string.
pub const NEONGAMMON_RELEASES_JSON: &str = include_str!("../../../shared/neongammon-releases.json");

/// Inclusive range and default for simultaneously running analysis jobs.
pub fn parallel_analysis_jobs() -> (i32, i32, i32) {
    let option = |name: &str| {
        OPTIONS["parallel_analysis_jobs"][name]
            .as_i64()
            .and_then(|number| i32::try_from(number).ok())
            .expect("parallel analysis job option is a valid integer")
    };
    (option("min"), option("max"), option("default"))
}

pub fn engine_min_threads(engine: &str) -> i32 {
    OPTIONS["engine_threads"][engine]["min"]
        .as_i64()
        .and_then(|number| i32::try_from(number).ok())
        .expect("valid embedded minimum thread count")
}

pub fn engine_default_threads(engine: &str, purpose: &str) -> i32 {
    OPTIONS["engine_threads"][engine]["default"][purpose]
        .as_i64()
        .and_then(|number| i32::try_from(number).ok())
        .expect("valid embedded default thread count")
}

/// Verified provider profiles, shared with client normalization and catalogs.
pub fn engine_depths(engine: &str, purpose: &str) -> Vec<i32> {
    OPTIONS["engine_profiles"][engine][purpose]
        .as_array()
        .map(|values| {
            values
                .iter()
                .filter_map(|v| v.as_i64().and_then(|n| i32::try_from(n).ok()))
                .collect()
        })
        .unwrap_or_default()
}

/// Supported board theme identifiers in canonical gallery order.
pub fn board_themes() -> Vec<&'static str> {
    OPTIONS["board_themes"]
        .as_array()
        .map(|values| values.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default()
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
        OPTIONS["board_themes"]
            .as_array()
            .expect("embedded board themes")
            .iter()
            .any(|theme| theme.as_str() == Some(id))
    }
}

/// Default preset color for interactive hover move-preview arrows.
pub fn default_move_preview_arrow_color() -> &'static str {
    OPTIONS["default_move_preview_arrow_color"]
        .as_str()
        .expect("embedded default move preview arrow color")
}

/// Supported preset colors for interactive hover move-preview arrows in display order.
pub fn move_preview_arrow_colors() -> Vec<&'static str> {
    OPTIONS["move_preview_arrow_colors"]
        .as_array()
        .map(|values| values.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default()
}

pub fn valid_move_preview_arrow_color(id: &str) -> bool {
    OPTIONS["move_preview_arrow_colors"]
        .as_array()
        .expect("embedded move preview arrow colors")
        .iter()
        .any(|color| color.as_str() == Some(id))
}

/// Inclusive range and default (percentage `20..=100`) for interactive hover move-preview arrow opacity.
pub fn move_preview_arrow_opacity_bounds() -> (i32, i32, i32) {
    let option = |name: &str| {
        OPTIONS["move_preview_arrow_opacity"][name]
            .as_i64()
            .and_then(|number| i32::try_from(number).ok())
            .expect("valid embedded move preview arrow opacity option")
    };
    (option("min"), option("max"), option("default"))
}

pub fn valid_move_preview_arrow_opacity(opacity: i32) -> bool {
    let (min, max, _) = move_preview_arrow_opacity_bounds();
    (min..=max).contains(&opacity)
}

/// Supported match file extensions (lowercase, with leading dot).
pub fn match_file_extensions() -> Vec<&'static str> {
    OPTIONS["match_file_extensions"]
        .as_array()
        .map(|values| values.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default()
}

/// Inclusive logical pixel width bounds for the Analysis board pane.
pub fn analysis_board_width_bounds() -> (i32, i32) {
    let bound = |name: &str| {
        OPTIONS["analysis_board_width"][name]
            .as_i64()
            .and_then(|number| i32::try_from(number).ok())
            .expect("valid embedded analysis board width bound")
    };
    (bound("min"), bound("max"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_shared_options_are_valid_and_consistent() {
        let (min_jobs, max_jobs, default_jobs) = parallel_analysis_jobs();
        assert!(min_jobs >= 1 && default_jobs >= min_jobs && default_jobs <= max_jobs);
        assert_eq!(engine_depths("gnubg", "analysis"), vec![1, 2, 3, 4, 5]);
        assert_eq!(engine_depths("bgsage", "analysis"), vec![1, 2, 3, 4]);
        assert_eq!(engine_min_threads("gnubg"), 1);
        assert_eq!(engine_min_threads("bgsage"), 2);
        assert_eq!(engine_default_threads("gnubg", "analysis"), 1);
        assert_eq!(engine_default_threads("bgsage", "analysis"), 4);
        assert_eq!(engine_default_threads("bgsage", "play"), 2);
        assert_eq!(engine_depths("tachiai", "analysis"), vec![1, 2, 3, 4]);
        assert_eq!(engine_depths("tachiai", "play"), vec![1, 2, 3, 4]);
        assert_eq!(engine_depths("tachiai", "duel"), vec![1, 2, 3, 4]);
        assert_eq!(engine_min_threads("tachiai"), 1);
        assert_eq!(engine_default_threads("tachiai", "analysis"), 4);
        assert_eq!(engine_default_threads("tachiai", "play"), 2);
        assert_eq!(engine_depths("puretd", "analysis"), vec![1, 2, 3]);
        assert!(engine_depths("puretd", "play").is_empty());
        assert!(engine_depths("puretd", "duel").is_empty());
        assert_eq!(engine_min_threads("puretd"), 1);
        assert_eq!(engine_default_threads("puretd", "analysis"), 4);
        assert_eq!(engine_default_threads("puretd", "play"), 2);
        for purpose in ["analysis", "play", "duel"] {
            assert_eq!(
                engine_depths("neongammon", purpose),
                engine_depths("bgsage", purpose)
            );
        }
        assert_eq!(engine_min_threads("neongammon"), 2);
        assert_eq!(engine_default_threads("neongammon", "analysis"), 4);
        assert_eq!(engine_default_threads("neongammon", "play"), 2);
        assert_eq!(analysis_board_width_bounds(), (320, 1680));
        assert!(board_themes().contains(&"forest"));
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
        let releases: Value =
            serde_json::from_str(NEONGAMMON_RELEASES_JSON).expect("valid releases JSON");
        assert!(releases.get("3.2.2").is_some());
        assert!(releases.get("4.0.0").is_some());
    }
}
