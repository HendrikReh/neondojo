//! Jellyfish MAT and two-column TXT transcripts. Validate each cell as it
//! arrives so that one damaged game cannot discard later games.

#[cfg(test)]
mod gnubg;
mod native;
use native::Game;
pub(crate) use native::event_date;
#[cfg(test)]
pub(crate) use native::normalize_native_sgf;

use super::{ConvertedMatch, match_context::MatchContext, parse_sgf};
use crate::model::{ImportWarning, ImportWarningKind, MatchGame};
use anyhow::{Context, Result, ensure};
use regex::Regex;
use std::{
    sync::LazyLock,
    time::{Duration, Instant},
};

const MAX_FILE: usize = 32 * 1024 * 1024;
const MAX_TRUNCATED_GAMES: usize = 20;
const MAX_RECOVERY_TIME: Duration = Duration::from_secs(60);
const SOURCE_TEXT_LIMIT: usize = 120;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Column {
    Left,
    Right,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Cell {
    line: usize,
    column: Column,
    row: Option<i32>,
    text: String,
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

/// `%d %*1[Pp]oint %*1[Mm]atch%c`, the line GNUbg treats as the match length.
fn match_length_line(line: &[u8]) -> bool {
    let rest = line.trim_ascii_start();
    let rest = rest.strip_prefix(b"-").unwrap_or(rest);
    let digits = rest.iter().take_while(|b| b.is_ascii_digit()).count();
    if digits == 0 {
        return false;
    }
    let rest = rest[digits..].trim_ascii_start();
    let Some((first, rest)) = rest.split_first() else {
        return false;
    };
    if !matches!(first, b'P' | b'p') {
        return false;
    }
    let Some(rest) = rest.strip_prefix(b"oint") else {
        return false;
    };
    let rest = rest.trim_ascii_start();
    let Some((first, rest)) = rest.split_first() else {
        return false;
    };
    matches!(first, b'M' | b'm') && rest.starts_with(b"atch") && rest.len() > 4
}

/// GNUbg's two-column split of a move row: the left cell starts after the row
/// number, the right cell two bytes before the second colon or, without one,
/// at the second space of a double space after column 15.
fn cells(line: usize, text: &[u8]) -> Vec<Cell> {
    let mut left_end = text.len();
    let mut right = None;
    let colons = text.iter().position(|b| *b == b':').and_then(|first| {
        text[first + 1..]
            .iter()
            .position(|b| *b == b':')
            .map(|second| first + 1 + second)
    });
    match colons {
        Some(second) if second > 3 => {
            left_end = second - 3;
            right = Some(second - 2);
        }
        _ => {
            if text.len() > 15
                && let Some(gap) = find(&text[15..], b"  ")
            {
                left_end = 15 + gap;
                right = Some(15 + gap + 1);
            }
        }
    }
    let number = text[..left_end].iter().position(|b| *b == b')');
    let left_start = number.map_or(0, |end| end + 1);
    let row = number.and_then(|end| {
        std::str::from_utf8(text[..end].trim_ascii())
            .ok()
            .and_then(|value| value.parse().ok())
    });
    let cell = |column, start: usize, end: usize| {
        let value = text[start..end].trim_ascii();
        (!value.is_empty()).then(|| Cell {
            line,
            column,
            row,
            text: String::from_utf8_lossy(value).into_owned(),
        })
    };
    [
        cell(Column::Left, left_start, left_end),
        right.and_then(|start| cell(Column::Right, start, text.len())),
    ]
    .into_iter()
    .flatten()
    .collect()
}

fn shorten(text: &str) -> String {
    match text.char_indices().nth(SOURCE_TEXT_LIMIT) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_owned(),
    }
}

/// Unfinished games and header scores that contradict the previous result.
fn continuity_warnings(
    games: &[MatchGame],
    score_lines: &[usize],
    truncated: &[usize],
) -> Vec<ImportWarning> {
    let line = |index: usize| {
        score_lines
            .get(index)
            .and_then(|line| i32::try_from(line + 1).ok())
    };
    let mut warnings = Vec::new();
    for (index, pair) in games.windows(2).enumerate() {
        let [game, next] = pair else { continue };
        match &game.result {
            None if !truncated.contains(&index) => {
                let mut warning =
                    ImportWarning::at(ImportWarningKind::UnfinishedGame, game.game_no, None);
                warning.source_line = line(index);
                warnings.push(warning);
            }
            Some(result) if result.scores_after != [next.white_score, next.black_score] => {
                let mut warning =
                    ImportWarning::at(ImportWarningKind::ScoreMismatch, next.game_no, None);
                warning.source_line = line(index + 1);
                warning.expected_score = Some(result.scores_after);
                warning.recorded_score = Some([next.white_score, next.black_score]);
                warnings.push(warning);
            }
            _ => {}
        }
    }
    warnings
}

fn tag<'a>(header: &'a str, key: &str) -> Option<&'a str> {
    header.lines().find_map(|line| {
        let comment = line
            .trim_start_matches('\u{feff}')
            .strip_prefix([';', '#'])?;
        let (field, value) = comment.trim_start().strip_prefix('[')?.split_once(" \"")?;
        (field == key).then(|| value.split_once('"').map(|(value, _)| value))?
    })
}

fn scores(line: &str) -> Result<([&str; 2], [i32; 2])> {
    static HEADER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^\s*(.+?)\s*:\s*([0-9]+)\s+(.+?)\s*:\s*([0-9]+)\s*$").expect("valid pattern")
    });
    let groups = HEADER
        .captures(line)
        .context("Expected two players and scores")?;
    let (_, [white, ws, black, bs]) = groups.extract();
    ensure!(
        !white.trim().is_empty() && !black.trim().is_empty(),
        "Missing player name"
    );
    Ok(([white, black], [ws.parse()?, bs.parse()?]))
}

/// Convert a complete transcript, rejecting any unplayable cell. The public
/// library importer additionally recovers valid prefixes and returns warnings.
/// Only tests call this; the corpus test in `tests/native` needs it public.
pub fn normalize_mat(bytes: &[u8]) -> Result<String> {
    Ok(convert(bytes, false)?.sgf)
}

pub(crate) fn import_mat(bytes: &[u8]) -> Result<ConvertedMatch> {
    convert(bytes, true)
}

fn convert(bytes: &[u8], recover: bool) -> Result<ConvertedMatch> {
    ensure!(bytes.len() <= MAX_FILE, "MAT file exceeds 32 MiB limit");
    let deadline = Instant::now() + MAX_RECOVERY_TIME;
    let text = String::from_utf8_lossy(bytes);
    let text = text.trim_start_matches('\u{feff}');
    let mut lines = text.split_inclusive('\n').enumerate();
    let (_, marker) = lines
        .find(|(_, line)| match_length_line(line.as_bytes()))
        .context("MAT: missing match length")?;
    let length: i32 = marker
        .trim_start()
        .split(|c: char| !c.is_ascii_digit())
        .next()
        .context("Missing match length")?
        .parse()
        .context("MAT: invalid match length")?;
    ensure!((0..=32767).contains(&length), "MAT: invalid match length");
    let header = text.split_once(marker).map_or("", |(h, _)| h);
    let metadata = MatchContext::new(
        event_date(header.as_bytes()),
        tag(header, "Event"),
        tag(header, "Round"),
        tag(header, "Site"),
    );
    let use_crawford =
        length > 1 && !tag(header, "Crawford").is_some_and(|s| s.eq_ignore_ascii_case("Off"));
    let jacoby =
        length == 0 && !tag(header, "Jacoby").is_some_and(|s| s.eq_ignore_ascii_case("Off"));
    let mut sgf = String::new();
    let mut warnings = Vec::new();
    let mut truncated = Vec::new();
    let mut score_lines = Vec::new();
    let mut crawford_played = false;
    let mut lines = lines
        .filter(|(_, line)| !line.trim().is_empty() && !line.trim_start().starts_with([';', '#']))
        .peekable();
    while let Some((header_no, line)) = lines.next() {
        ensure!(
            line.trim_start().starts_with("Game "),
            "MAT: expected game header on line {}",
            header_no + 1
        );
        let index = score_lines.len();
        let (score_line, score) = lines.next().context("MAT: missing score line")?;
        let (players, scores) = scores(score).with_context(|| {
            format!(
                "MAT game {} cannot be read (line {})",
                index + 1,
                header_no + 1
            )
        })?;
        score_lines.push(score_line);
        let crawford = use_crawford
            && !crawford_played
            && scores.iter().filter(|&&s| s == length - 1).count() == 1;
        crawford_played |= crawford;

        let mut game = Game::new(index, length, scores, crawford, jacoby);
        let mut fault = None;
        while let Some((line_no, line)) =
            lines.next_if(|(_, line)| !line.trim_start().starts_with("Game "))
        {
            ensure!(
                Instant::now() < deadline,
                "Locating the errors in the MAT file took too long"
            );
            if fault.is_some() {
                continue;
            }
            let line = line.trim_end();
            for cell in cells(line_no, line.as_bytes()) {
                if let Err(error) = game.accept(&cell) {
                    fault = Some((cell, error));
                    break;
                }
            }
        }
        // A resignation can straddle rows. If the award is missing or on
        // the same side, stop at the marker rather than the following cell.
        if let Some(marker) = game.unresolved_resignation() {
            fault = Some((
                marker,
                anyhow::anyhow!("MAT: resignation marker requires an opposite-player result"),
            ));
        }
        let truncated_game = fault.is_some();
        if let Some((cell, error)) = fault {
            if !recover {
                return Err(error)
                    .with_context(|| format!("MAT game {}, line {}", index + 1, cell.line + 1));
            }
            let kind = if error.is::<native::Unreadable>() {
                ImportWarningKind::UnreadablePlayTruncated
            } else {
                ImportWarningKind::IllegalPlayTruncated
            };
            let mut warning = ImportWarning::at(kind, index as i32 + 1, cell.row);
            warning.source_line = i32::try_from(cell.line + 1).ok();
            warning.source_text = Some(shorten(&cell.text));
            warnings.push(warning);
            truncated.push(index);
            ensure!(
                truncated.len() <= MAX_TRUNCATED_GAMES,
                "The MAT file has errors in more than {MAX_TRUNCATED_GAMES} games"
            );
        }
        game.write(&mut sgf, players, &metadata, use_crawford, truncated_game)?;
        ensure!(
            sgf.len() <= super::sgf::MAX_SGF_BYTES,
            "MAT: SGF output exceeds size limit"
        );
    }
    let imported = parse_sgf(&sgf)?;
    warnings.extend(continuity_warnings(
        &imported.games,
        &score_lines,
        &truncated,
    ));
    warnings.sort_by_key(|warning| (warning.game_no, warning.source_line));
    Ok(ConvertedMatch { sgf, warnings })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{GameResult, GameResultReason};

    const SOURCE: &str = concat!(
        "; [EventDate \"1988.01.01\"]\r\n",
        "\r\n",
        " 5 point match\r\n",
        "\r\n",
        " Game 1\r\n",
        " Alice : 0                      Bob : 0\r\n",
        "  1) 31: 8/5 6/5                 42: 8/4 6/4\r\n",
        "  2) 65: 24/13                    Doubles => 2\r\n",
        "  3)  Takes                      BAD: 13/7\r\n",
        "  4) 21: 13/11 6/5               33: 8/2(2)\r\n",
        "      Wins 1 point\r\n",
        "\r\n",
        " Game 2\r\n",
        " Alice : 0                      Bob : 1\r\n",
        "  1)                             61: 13/7 8/7\r\n",
        "  2) 64: 24/14                   55: 8/3(2) 6/1(2)\r\n",
    );

    #[test]
    fn native_import_stops_at_the_first_invalid_cell_and_resumes_with_the_next_game() {
        let converted = import_mat(SOURCE.as_bytes()).unwrap();
        let parsed = parse_sgf(&converted.sgf).unwrap();
        assert_eq!(parsed.games.len(), 2);
        assert_eq!(parsed.games[0].position_count, 3);
        assert_eq!(parsed.games[0].result, None);
        assert_eq!(parsed.games[1].position_count, 3);
        assert_eq!(parsed.games[1].black_score, 1);
        assert_eq!(converted.warnings.len(), 1);
        let warning = &converted.warnings[0];
        assert_eq!(warning.kind, ImportWarningKind::UnreadablePlayTruncated);
        assert_eq!(warning.source_line, Some(9));
        assert_eq!(warning.source_text.as_deref(), Some("BAD: 13/7"));
    }

    #[test]
    fn resignations_and_alternate_notation_survive_replay() {
        let input = b"7 point match\n Game 1\n Alice : 0                   Bob : 0\n 1) 31: 8/5 6/5               42: 8/4 6/4\n 2) wants to resign            Wins 2 points\n";
        let imported = parse_sgf(&normalize_mat(input).unwrap()).unwrap();
        let result = imported.games[0].result.as_ref().unwrap();
        assert_eq!(result.winner, 1);
        assert_eq!(result.points, 2);
        assert_eq!(result.reason, GameResultReason::Resignation);
        let input = b"0 point match\n Game 1\n A : 0                   B : 0\n 1) 31: 8/5 6/5                 wants to resign\n      Wins 1 point\n";
        let sgf = normalize_mat(input).unwrap();
        assert!(sgf.contains("RU[Jacoby]"));
        let imported = parse_sgf(&sgf).unwrap();
        let result = imported.games[0].result.as_ref().unwrap();
        assert_eq!(result.scores_after, [1, 0]);
        assert_eq!(result.reason, GameResultReason::Resignation);
    }

    #[test]
    fn a_bad_resignation_does_not_discard_later_games() {
        let input = b"5 point match\n Game 1\n A : 0                   B : 0\n 1) 31: 8/5 6/5                 wants to resign\n Game 2\n A : 0                  B : 0\n 1) 61: 13/7 8/7\n";
        assert!(normalize_mat(input).is_err());
        let recovered = import_mat(input).unwrap();
        assert_eq!(parse_sgf(&recovered.sgf).unwrap().positions.len(), 2);
        assert_eq!(recovered.warnings.len(), 1);
        assert_eq!(recovered.warnings[0].source_line, Some(4));
    }

    #[test]
    fn only_the_first_one_away_game_is_crawford() {
        let input = b"3 point match\n Game 1\n A : 2                  B : 0\n 1) 31: 8/5 6/5                 Doubles => 2\n Game 2\n A : 2                  B : 1\n 1) 61: 13/7 8/7              Doubles => 2\n 2) Takes                     42: 8/4 6/4\n";
        let recovered = import_mat(input).unwrap();
        assert_eq!(recovered.warnings.len(), 1);
        assert_eq!(recovered.warnings[0].source_line, Some(4));
        assert_eq!(
            recovered.warnings[0].kind,
            ImportWarningKind::IllegalPlayTruncated
        );
        let games = parse_sgf(&recovered.sgf).unwrap().games;
        assert!(games[0].crawford);
        assert!(!games[1].crawford);
        assert_eq!(games[1].position_count, 2);
    }

    #[test]
    fn native_mat_matches_all_recorded_gnubg_positions() {
        let converted = normalize_mat(include_bytes!("../../tests/fixtures/WC2014.mat")).unwrap();
        let actual = parse_sgf(&converted).unwrap();
        let expected = parse_sgf(include_str!("../../tests/fixtures/WC2014.gnubg.sgf")).unwrap();
        assert_eq!(actual.players, expected.players);
        assert_eq!(actual.games, expected.games);
        assert_eq!(actual.positions.len(), 460);
        for (a, e) in actual.positions.iter().zip(&expected.positions) {
            assert_eq!(
                a.position_id, e.position_id,
                "game {}, ply {}",
                e.game_no, e.ply
            );
            assert_eq!(a.match_id, e.match_id, "game {}, ply {}", e.game_no, e.ply);
        }
        let metadata = crate::databases::source_metadata(&converted);
        assert_eq!(metadata.played_on.unwrap().to_string(), "2014-08-10");
        assert_eq!(
            metadata.tournament.as_deref(),
            Some("World Championship 2014")
        );
    }

    #[test]
    fn strict_and_recovering_readers_apply_the_same_limits() {
        let oversized = vec![b' '; MAX_FILE + 1];
        assert!(
            import_mat(&oversized)
                .unwrap_err()
                .to_string()
                .contains("32 MiB")
        );
        assert!(
            normalize_mat(&oversized)
                .unwrap_err()
                .to_string()
                .contains("32 MiB")
        );
        let damaged = " Game 1\n Alice : 0                    Bob : 0\n 1) 31: 8/5 6/5               42: 8/4\n";
        let input = format!("5 point match\n{}", damaged.repeat(MAX_TRUNCATED_GAMES + 1));
        assert!(
            import_mat(input.as_bytes())
                .unwrap_err()
                .to_string()
                .contains("more than 20 games")
        );
        assert!(normalize_mat(input.as_bytes()).is_err());
    }

    fn game(game_no: i32, scores: [i32; 2], after: Option<[i32; 2]>) -> MatchGame {
        MatchGame {
            cube_enabled: Some(true),
            result: after.map(|scores_after| GameResult {
                winner: 0,
                points: 1,
                cube: 1,
                multiplier: None,
                reason: GameResultReason::Single,
                scores_after,
            }),
            game_no,
            position_count: 1,
            white_score: scores[0],
            black_score: scores[1],
            crawford: false,
        }
    }

    #[test]
    fn header_scores_are_checked_against_the_previous_result() {
        let games = [
            game(1, [0, 0], Some([1, 0])),
            game(2, [2, 0], None),
            game(3, [2, 0], None),
            game(4, [2, 1], Some([3, 1])),
            game(5, [3, 1], None),
        ];
        let lines = [5, 13, 20, 30, 40];
        let warnings = continuity_warnings(&games, &lines, &[2]);
        assert_eq!(warnings.len(), 2, "{warnings:?}");
        assert_eq!(warnings[0].kind, ImportWarningKind::ScoreMismatch);
        assert_eq!(warnings[0].game_no, 2);
        assert_eq!(warnings[0].source_line, Some(14));
        assert_eq!(warnings[0].expected_score, Some([1, 0]));
        assert_eq!(warnings[0].recorded_score, Some([2, 0]));
        // Game 2 has no result in the file; game 3 was ended by the import.
        assert_eq!(warnings[1].kind, ImportWarningKind::UnfinishedGame);
        assert_eq!(warnings[1].game_no, 2);
    }

    #[test]
    fn the_match_length_line_follows_gnubgs_pattern() {
        for line in [" 41 point match\r\n", "5 Point Match \n", "0 point match\n"] {
            assert!(match_length_line(line.as_bytes()), "{line:?}");
        }
        for line in ["point match\n", "7 points match\n", "7 point match"] {
            assert!(!match_length_line(line.as_bytes()), "{line:?}");
        }
    }
}
