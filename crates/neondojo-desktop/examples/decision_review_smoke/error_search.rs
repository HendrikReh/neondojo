use anyhow::{Context as _, Result, ensure};
use gpui_kit::{
    App, Window,
    test::{TestQueryExt, TestWindowExt},
};
use neondojo::decision_library::{DecisionLibrary, ErrorSearchHit, ReviewKind};
use neondojo_i18n::{I18n, Locale, format_decimal};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, path::PathBuf};

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Filter {
    Both,
    Checker,
    Cube,
}

impl Filter {
    fn kind(self) -> Option<ReviewKind> {
        match self {
            Self::Both => None,
            Self::Checker => Some(ReviewKind::Checker),
            Self::Cube => Some(ReviewKind::Cube),
        }
    }

    fn control(self) -> &'static str {
        match self {
            Self::Both => "errors-kind-all",
            Self::Checker => "errors-kind-checker",
            Self::Cube => "errors-kind-cube",
        }
    }
}

#[derive(Serialize, Deserialize)]
pub(super) struct Case {
    player: String,
    filter: Filter,
    labels: Vec<String>,
    row: usize,
    ids: String,
    kind: String,
    preview: bool,
    analysis: String,
    note: String,
}

async fn all_rows(
    db: &DecisionLibrary,
    player: &str,
    filter: Filter,
) -> Result<Vec<ErrorSearchHit>> {
    let mut after = None;
    let mut rows = Vec::new();
    loop {
        let page = db
            .search_errors(player.into(), filter.kind(), after)
            .await?;
        rows.extend(page.items);
        if page.next.is_none() {
            return Ok(rows);
        }
        ensure!(after != page.next, "Search cursor did not advance");
        after = page.next;
    }
}

fn label_parts(hit: &ErrorSearchHit) -> Result<String> {
    let row = &hit.row;
    let grade = row.severity.context("Missing error grade")?;
    let en = Locale::En;
    let (kind, number) = match row.kind {
        ReviewKind::Checker => ("Ply", row.checker_ply.context("Missing checker ply")?),
        ReviewKind::Cube => ("Cube action", row.move_no),
    };
    let notation = if row.target.is_before_roll() {
        I18n::t(en, "analysis-source", "noDouble")
    } else {
        &row.notation
    };
    let loss = format_decimal(en, row.equity_loss.context("Missing error loss")?, 3, 3);
    let grade_key = format!("severity.{}", grade.as_str());
    let grade = I18n::t(en, "app", &grade_key);
    let loss_label = I18n::t(en, "app", "matchAnalysis.equityLoss");
    Ok(format!(
        "{} · Game {} · {kind} {number} · {} · {notation} · {loss_label} {loss} · {grade}",
        hit.match_name, row.game_no, hit.player
    ))
}

pub(super) fn compare(sqlite_path: PathBuf, output: PathBuf) -> Result<()> {
    tokio::runtime::Builder::new_multi_thread().enable_all().build()?.block_on(async {
        let sqlite = DecisionLibrary::sqlite(sqlite_path).await?;
        let pg = DecisionLibrary::postgres(&std::env::var("DATABASE_URL")?).await?;
        let DecisionLibrary::Postgres(core) = &pg else { unreachable!() };
        let pool = &core.state().pool;
        let matches: Vec<uuid::Uuid> = sqlx::query_scalar(
            "SELECT id FROM matches WHERE format='xg' AND NOT collection_only ORDER BY sha256",
        ).fetch_all(pool).await?;
        for id in &matches {
            neondojo::recurring_mistakes::refresh_match(pool, *id).await
                .map_err(|error| anyhow::anyhow!("PostgreSQL index refresh: {error:?}"))?;
        }
        let players: Vec<(String, i64)> = sqlx::query_as(
            "SELECT player,count(DISTINCT id) FROM (
                 SELECT id,lower(btrim(white)) AS player FROM matches WHERE format='xg' AND NOT collection_only
                 UNION ALL SELECT id,lower(btrim(black)) FROM matches WHERE format='xg' AND NOT collection_only
             ) names WHERE player<>'' GROUP BY player ORDER BY player",
        ).fetch_all(pool).await?;
        let mut cases = Vec::new();
        let mut compared = 0;
        let mut checked_opens = 0;
        let mut rows_by_kind = [0; 2];
        let mut preview_count = 0;
        for (player, match_count) in &players {
            for filter in [Filter::Both, Filter::Checker, Filter::Cube] {
                let left = all_rows(&sqlite, player, filter).await?;
                let right = all_rows(&pg, player, filter).await?;
                ensure!(left.len() == right.len(), "Result count for {player} {:?}: SQLite {}, PostgreSQL {}", filter.kind(), left.len(), right.len());
                compared += left.len();
                for (a, b) in left.iter().zip(&right) {
                    ensure!(a.source_hash == b.source_hash && a.match_name == b.match_name && a.player == b.player
                        && (a.row.game_no, a.row.move_no, a.row.kind) == (b.row.game_no, b.row.move_no, b.row.kind)
                        && a.row.target.is_before_roll() == b.row.target.is_before_roll()
                        && a.row.severity == b.row.severity
                        && (a.row.equity_loss.unwrap() - b.row.equity_loss.unwrap()).abs() < 1e-9,
                        "Search order or grade differs for {player}: SQLite {a:?}, PostgreSQL {b:?}");
                    if matches!(filter, Filter::Both) {
                        let (x, y) = tokio::try_join!(sqlite.open_review_target(a.row.target), pg.open_review_target(b.row.target))?;
                        ensure!(x.played.position_id == y.played.position_id
                            && x.played.gnubg_match_id == y.played.gnubg_match_id && x.played.board == y.played.board
                            && x.played.dice == y.played.dice && x.played.kind == y.played.kind
                            && x.played.move_no == y.played.move_no && x.played.game_no == y.played.game_no
                            && x.played.player == y.played.player && x.comment == y.comment
                            && !x.analysis.is_empty()
                            && serde_json::to_value(&x.analysis)? == serde_json::to_value(&y.analysis)?,
                            "Opened different imported decisions for {a:?}");
                        checked_opens += 1;
                        rows_by_kind[usize::from(a.row.kind == ReviewKind::Checker)] += 1;
                        preview_count += usize::from(a.row.target.is_before_roll());
                    }
                }
                if *match_count < 2 || left.is_empty() {
                    continue;
                }
                let labels = left.iter().take(15).map(label_parts).collect::<Result<Vec<_>>>()?;
                let mut shapes = BTreeSet::new();
                for (index, hit) in left.iter().take(labels.len()).enumerate() {
                    if !shapes.insert((hit.row.kind, hit.row.target.is_before_roll())) {
                        continue;
                    }
                    let decision = sqlite.open_review_target(hit.row.target).await?;
                    cases.push(Case {
                        player: player.clone(), filter, labels: labels.clone(), row: index,
                        ids: format!("GNUbg   {}:{}", decision.played.position_id, decision.played.gnubg_match_id),
                        kind: decision.played.kind.clone(), preview: hit.row.target.is_before_roll(), analysis: decision.analysis[0].engine.clone(),
                        note: decision.comment,
                    });
                }
            }
        }
        ensure!(cases.len() > 5 && rows_by_kind.iter().all(|count| *count > 0) && preview_count > 0,
            "The comparison needs recurring players and both cube and checker errors");
        std::fs::write(output, serde_json::to_vec(&cases)?)?;
        println!("{}", serde_json::json!({"matches":matches.len(), "players":players.len(), "ordered_filtered_rows":compared,
            "opened":checked_opens, "cube":rows_by_kind[0], "checker":rows_by_kind[1], "pre_roll":preview_count,"ui_cases":cases.len()}));
        Ok(())
    })
}

pub(super) fn advance(
    cases: &[Case],
    index: &mut usize,
    stage: &mut u8,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let enabled = |id| {
        window
            .try_find(id)
            .is_some_and(|node| node.disabled() != Some(true))
    };
    let case = &cases[*index];
    match *stage {
        0 if enabled("review-error-search") => window.click("review-error-search", cx),
        1 if enabled("errors-search") => {
            let input = window
                .elements()
                .into_iter()
                .find(|e| e.label() == Some("Player name") && e.value().is_some())
                .expect("Player input");
            window.click(input.path().last().expect("Player field ID").clone(), cx);
            window.press("cmd-a", cx);
            window.press("backspace", cx);
            window.input(&case.player, cx);
            window.click(case.filter.control(), cx);
        }
        2 if enabled("errors-search") && enabled("error-row-0") => {
            for (index, label) in case.labels.iter().enumerate() {
                assert_eq!(
                    window.find(format!("error-row-{index}")).label(),
                    Some(label.as_str())
                );
            }
            assert!(
                window
                    .try_find(format!("error-row-{}", case.labels.len()))
                    .is_none()
            );
            window.click(format!("error-row-{}", case.row), cx);
        }
        3 if enabled("review-error-search") && window.try_find("review-gnubg").is_some() => {
            assert_eq!(window.find("review-gnubg").label(), Some(case.ids.as_str()));
            let analysis = window.find("review-imported-analysis");
            let analysis = analysis
                .label()
                .expect("Opened decision has imported analysis");
            assert!(analysis.contains(&case.analysis));
            assert!(analysis.to_lowercase().contains(&case.kind));
            let note = window
                .elements()
                .into_iter()
                .find(|e| e.label() == Some("Decision note") && e.value().is_some());
            assert_eq!(
                note.as_ref().and_then(|e| e.value()),
                (!case.preview).then_some(case.note.as_str())
            );
            window.click("review-error-search", cx);
        }
        4 if enabled("errors-search") && enabled("error-row-0") => {
            assert_eq!(
                window.find(format!("error-row-{}", case.row)).label(),
                Some(case.labels[case.row].as_str())
            );
            assert!(window.elements().iter().any(
                |e| e.label() == Some("Player name") && e.value() == Some(case.player.as_str())
            ));
            *index += 1;
            *stage = 1;
            return *index == cases.len();
        }
        _ => return false,
    }
    *stage += 1;
    false
}
