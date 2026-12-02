use super::{metadata::fixture, recovery::note_field};
use anyhow::{Context as _, Result, ensure};
use gpui_kit::{App, Window, test::TestWindowExt};
use neondojo::{
    decision_library::{DecisionLibrary, ReviewFilter, ReviewKind, ReviewRow},
    facade::BackendFacade,
    model::MoveSeverity,
    move_catalog::StoredMove,
    review_decisions::{ReviewDecision, ReviewQuery},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap},
    path::PathBuf,
};
use uuid::Uuid;

const CHECKER_NOTE: &str = "Revisit the opening play from the decision list.";
const CUBE_NOTE: &str = "Revisit the first double from the decision list.";

type Key = (i32, i32, ReviewKind);

struct Expected {
    event: StoredMove,
    ply: Option<i32>,
    preview: bool,
    loss: Option<f64>,
    grade: Option<String>,
}

fn native_kind(kind: &str) -> ReviewKind {
    if kind == "checker" {
        ReviewKind::Checker
    } else {
        ReviewKind::Cube
    }
}

fn key(row: &ReviewRow) -> Key {
    (row.game_no, row.move_no, row.kind)
}

async fn native_review(
    facade: &BackendFacade,
    id: Uuid,
    filter: ReviewFilter,
) -> Result<Vec<ReviewDecision>> {
    let mut query = ReviewQuery {
        analysis_id: Some(format!("imported:{id}")),
        kind: filter.kind.map(|kind| {
            if kind == ReviewKind::Checker {
                "checker"
            } else {
                "cube"
            }
            .to_owned()
        }),
        player: filter.player,
        errors_only: filter.errors_only,
        limit: Some(50),
        ..Default::default()
    };
    let mut rows = Vec::new();
    loop {
        let page = facade.list_review_decisions(id, query.clone()).await?;
        rows.extend(page.items);
        query.after = page.next_cursor;
        if query.after.is_none() {
            return Ok(rows);
        }
    }
}

async fn sqlite_rows(
    db: &DecisionLibrary,
    id: Uuid,
    filter: ReviewFilter,
) -> Result<Vec<ReviewRow>> {
    let mut rows = Vec::new();
    let mut after = None;
    loop {
        let page = db.review_page(id, filter, after).await?;
        rows.extend(page.items);
        after = page.next;
        if after.is_none() {
            return Ok(rows);
        }
    }
}

async fn expected_rows(
    facade: &BackendFacade,
    id: Uuid,
) -> Result<(BTreeMap<Key, Expected>, HashMap<Uuid, Key>)> {
    let mut expected = BTreeMap::new();
    let mut events = HashMap::new();
    for game in 1..=10 {
        let mut ply = 0;
        for event in facade.get_move_catalog(id, game).await?.items {
            if !matches!(event.kind.as_str(), "checker" | "cube") {
                continue;
            }
            let kind = native_kind(&event.kind);
            let target = (game, event.move_no, kind);
            let ply_no = (kind == ReviewKind::Checker).then(|| {
                ply += 1;
                ply
            });
            events.insert(event.id, target);
            expected.insert(
                target,
                Expected {
                    event,
                    ply: ply_no,
                    preview: false,
                    loss: None,
                    grade: None,
                },
            );
        }
    }
    for review in native_review(facade, id, ReviewFilter::default()).await? {
        let source_key = events[&review.move_id.context("Imported source event")?];
        let kind = native_kind(&review.decision.kind);
        let target = (source_key.0, source_key.1, kind);
        if kind != source_key.2 {
            let source = &expected[&source_key];
            let board = review.review_position.context("Native pre-roll board")?;
            let mut event = source.event.clone();
            event.kind = review.decision.kind;
            event.notation = review.decision.played;
            event.dice = board.dice;
            event.board = board.board;
            event.position_id = board.position_id;
            event.gnubg_match_id = board.gnubg_match_id;
            expected.insert(
                target,
                Expected {
                    event,
                    ply: source.ply,
                    preview: true,
                    loss: None,
                    grade: None,
                },
            );
        }
        let result = expected.get_mut(&target).context("Native review event")?;
        result.loss = Some(review.decision.equity_loss);
        result.grade = Some(review.decision.severity);
    }
    Ok((expected, events))
}

pub(super) fn compare(sqlite_path: PathBuf, plan: PathBuf) -> Result<()> {
    tokio::runtime::Builder::new_multi_thread().enable_all().build()?.block_on(async {
        let sqlite = DecisionLibrary::sqlite(sqlite_path).await?;
        let pg = DecisionLibrary::postgres(&std::env::var("DATABASE_URL")?).await?;
        let DecisionLibrary::Postgres(core) = &pg else { unreachable!() };
        let facade = core.facade();
        let (sqlite_id, _) = sqlite.import_file(fixture()).await?;
        let (pg_id, _) = pg.import_file(fixture()).await?;
        let (expected, events) = expected_rows(&facade, pg_id).await?;
        let all = sqlite_rows(&sqlite, sqlite_id, ReviewFilter::default()).await?;
        ensure!(
            all.len() == 738 && expected.len() == 738,
            "Expected 738 WC2014 decisions, found {} in SQLite and {} in PostgreSQL",
            all.len(),
            expected.len()
        );
        ensure!(all.iter().map(key).eq(expected.keys().copied()), "All decision rows must match native PostgreSQL source order");
        for row in &all {
            let native = &expected[&key(row)];
            let event = &native.event;
            ensure!(row.player == event.player && row.notation == event.notation && row.checker_ply == native.ply,
                    "Source details differ at {:?}", key(row));
            ensure!(row.severity.map(MoveSeverity::as_str) == native.grade.as_deref()
                && match (row.equity_loss, native.loss) { (None,None) => true, (Some(actual),Some(wanted)) => (actual-wanted).abs()<1e-9, _=>false },
                "Loss or grade differs at {:?}: SQLite {:?} {:?}, PostgreSQL {:?} {:?}", key(row), row.equity_loss, row.severity, native.loss, native.grade);
            let opened = sqlite.open_review_target(row.target).await?;
            ensure!(opened.target == row.target && row.target.is_before_roll() == native.preview
                && opened.played.position_id == event.position_id && opened.played.gnubg_match_id == event.gnubg_match_id
                && opened.played.board == event.board && opened.played.dice == event.dice
                && opened.played.game_no == row.game_no && opened.played.move_no == row.move_no
                && opened.played.notation == row.notation && opened.played.player == row.player
                && native_kind(&opened.played.kind) == row.kind, "Opened the wrong decision at {:?}", key(row));
            if row.equity_loss.is_some() {
                ensure!(opened.analysis.iter().any(|analysis| native_kind(&analysis.kind) == row.kind), "Missing analysis at {:?}", key(row));
            }
        }

        let mut counts = BTreeMap::new();
        for row in &all {
            let kind = if row.kind == ReviewKind::Checker { "checker" } else { "cube" };
            let grade = row.severity.map_or("unevaluated", MoveSeverity::as_str);
            *counts.entry(kind).or_insert_with(BTreeMap::new).entry(grade).or_insert(0) += 1;
        }
        let mut errors = Vec::new();
        let mut cube = Vec::new();
        for filter in [
            ReviewFilter { kind: Some(ReviewKind::Checker), ..ReviewFilter::default() },
            ReviewFilter { kind: Some(ReviewKind::Cube), ..ReviewFilter::default() },
            ReviewFilter { errors_only: true, ..ReviewFilter::default() },
            ReviewFilter { kind: Some(ReviewKind::Cube), player: Some(1), errors_only: true },
        ] {
            let rows = sqlite_rows(&sqlite, sqlite_id, filter).await?;
            let graded = native_review(&facade, pg_id, filter).await?;
            let native_order = graded.iter().map(|review| {
                let source = events[&review.move_id.expect("Imported event")];
                (source.0, source.1, native_kind(&review.decision.kind))
            });
            ensure!(rows.iter().filter(|row| row.equity_loss.is_some()).map(key).eq(native_order),
                "Filtered graded decisions differ for {filter:?}");
            let expected_order = all.iter().filter(|row| filter.kind.is_none_or(|kind| row.kind == kind)
                && filter.player.is_none_or(|player| row.player == player)
                && (!filter.errors_only || row.severity.is_some_and(|grade| grade != MoveSeverity::None))).map(key);
            ensure!(rows.iter().map(key).eq(expected_order), "Filtered recorded decisions differ for {filter:?}");
            if filter.player.is_some() { errors = rows; }
            else if filter.kind == Some(ReviewKind::Cube) { cube = rows; }
        }

        let checker = all.iter().take(15).find(|row| row.kind == ReviewKind::Checker).context("Opening checker")?;
        let preview = cube.iter().take(15).find(|row| row.target.is_before_roll()).context("Opening pre-roll assessment")?;
        let double = cube.iter().take(15).find(|row| !row.target.is_before_roll()).context("Opening double")?;
        let error = errors.first().context("Black cube errors")?;
        sqlite.save(&sqlite.open_review_target(checker.target).await?, CHECKER_NOTE.into()).await?;
        sqlite.save(&sqlite.open_review_target(double.target).await?, CUBE_NOTE.into()).await?;
        let note_for = |row: &ReviewRow| {
            if row.target == checker.target { CHECKER_NOTE }
            else if row.target == double.target { CUBE_NOTE }
            else { "" }
        };
        let plan_data = Plan {
            checker: Sample::new(&all, checker, &expected, CHECKER_NOTE),
            preview: Sample::new(&cube, preview, &expected, ""),
            double: Sample::new(&cube, double, &expected, CUBE_NOTE),
            error: Sample::new(&errors, error, &expected, note_for(error)),
            next: Sample::new(&all[15..], &all[15], &expected, note_for(&all[15])),
        };
        std::fs::write(plan, serde_json::to_vec(&plan_data)?)?;
        println!("{}", serde_json::json!({"verified_open_targets": all.len(), "pre_roll": all.iter().filter(|row| row.target.is_before_roll()).count(), "counts": counts}));
        Ok(())
    })
}

#[derive(Serialize, Deserialize)]
pub(super) struct Plan {
    checker: Sample,
    preview: Sample,
    double: Sample,
    error: Sample,
    next: Sample,
}

#[derive(Serialize, Deserialize)]
struct Sample {
    row: usize,
    prefix: String,
    ids: String,
    note: String,
    preview: bool,
    grade_label: String,
    analysis_line: Option<String>,
}

impl Sample {
    fn new(
        rows: &[ReviewRow],
        row: &ReviewRow,
        expected: &BTreeMap<Key, Expected>,
        note: &str,
    ) -> Self {
        let native = &expected[&key(row)];
        let event = &native.event;
        let (kind, number) = if row.kind == ReviewKind::Checker {
            ("Ply", native.ply.unwrap())
        } else {
            ("Cube action", event.move_no)
        };
        let grade_label = match native.grade.as_deref() {
            Some("none") => "Good",
            Some("doubtful") => "Questionable",
            Some("bad") => "Error",
            Some("blunder") => "Blunder",
            Some("very_bad") => "Large Blunder",
            _ => "Not evaluated",
        };
        Self {
            row: rows
                .iter()
                .position(|candidate| key(candidate) == key(row))
                .unwrap(),
            prefix: format!("Game {} · {kind} {number}", event.game_no),
            ids: format!("GNUbg   {}:{}", event.position_id, event.gnubg_match_id),
            note: note.into(),
            preview: native.preview,
            grade_label: native.loss.map_or_else(
                || grade_label.into(),
                |loss| format!("Equity loss {loss:.3} · {grade_label}"),
            ),
            analysis_line: native.loss.map(|_| {
                format!(
                    "eXtreme Gammon · {} ·",
                    if row.kind == ReviewKind::Checker {
                        "Checker"
                    } else {
                        "Cube"
                    }
                )
            }),
        }
    }

    fn click(&self, window: &mut Window, cx: &mut App) -> bool {
        let id = format!("decision-row-{}", self.row);
        if !window
            .try_find(id.clone())
            .is_some_and(|row| row.disabled() != Some(true))
        {
            return false;
        }
        let label = window.find(id.clone()).label().unwrap().to_owned();
        assert!(
            label.starts_with(&self.prefix) && label.ends_with(&self.grade_label),
            "Unexpected decision row {label:?}"
        );
        window.click(id, cx);
        true
    }

    fn verify(&self, window: &Window) {
        assert_eq!(window.find("review-gnubg").label(), Some(self.ids.as_str()));
        if let Some(line) = &self.analysis_line {
            assert!(
                window
                    .find("review-imported-analysis")
                    .label()
                    .unwrap()
                    .contains(line)
            );
        }
        if self.preview {
            assert!(
                window
                    .find("review-decision")
                    .label()
                    .unwrap()
                    .ends_with("No double")
            );
            assert!(window.try_find("review-save").is_none());
        } else {
            assert_eq!(note_field(window).1, self.note);
        }
    }
}

impl Plan {
    pub(super) fn advance(&self, stage: &mut u8, window: &mut Window, cx: &mut App) -> bool {
        let enabled = |window: &Window, id| {
            window
                .try_find(id)
                .is_some_and(|element| element.disabled() != Some(true))
        };
        match *stage {
            0 if enabled(window, "review-decisions") => window.click("review-decisions", cx),
            1 if self.checker.click(window, cx) => {}
            2 if enabled(window, "review-decisions") => {
                self.checker.verify(window);
                window.click("review-decisions", cx);
            }
            3 if enabled(window, "decision-kind-cube") => window.click("decision-kind-cube", cx),
            4 if self.preview.click(window, cx) => {}
            5 if enabled(window, "review-decisions") => {
                self.preview.verify(window);
                window.click("review-decisions", cx);
            }
            6 if self.double.click(window, cx) => {}
            7 if enabled(window, "review-decisions") => {
                self.double.verify(window);
                window.click("review-decisions", cx);
            }
            8 if enabled(window, "decision-player-black") => {
                window.click("decision-player-black", cx)
            }
            9 if enabled(window, "decision-errors") => window.click("decision-errors", cx),
            10 if self.error.click(window, cx) => {}
            11 if enabled(window, "review-decisions") => {
                self.error.verify(window);
                window.click("review-decisions", cx);
            }
            12 if enabled(window, "decision-kind-all") => window.click("decision-kind-all", cx),
            13 if enabled(window, "decision-player-all") => window.click("decision-player-all", cx),
            14 if enabled(window, "decision-errors") => window.click("decision-errors", cx),
            15 if enabled(window, "decision-page-next") => window.click("decision-page-next", cx),
            16 if self.next.click(window, cx) => {}
            17 if enabled(window, "review-decisions") => {
                self.next.verify(window);
                return true;
            }
            _ => return false,
        }
        *stage += 1;
        false
    }
}
