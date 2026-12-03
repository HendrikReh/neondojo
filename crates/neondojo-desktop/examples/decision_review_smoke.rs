//! Exercise the real macOS review window with GPUI pointer and keyboard events.
//! Run each phase as a separate process with its own disposable SQLite file or PG database.
use anyhow::{Result, ensure};
use gpui_kit::{
    App, Window,
    test::{TestQueryExt, TestWindowExt},
};
use neondojo_desktop::{
    assets::NeonAssets,
    decision_review::{self, Storage},
    local_state::LocalUiState,
};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

const CUBE_NOTE: &str = "Revisit the opening-game double before the drop.";
const NOTE: &str = "Recheck the final bearoff in game 10.";

#[path = "decision_review_smoke/practice.rs"]
mod practice;
#[path = "decision_review_smoke/recovery.rs"]
mod recovery;
#[path = "decision_review_smoke/restore_pause.rs"]
mod restore_pause;

#[path = "decision_review_smoke/decision_list.rs"]
mod decision_list;
#[path = "decision_review_smoke/deletion.rs"]
mod deletion;
#[path = "decision_review_smoke/error_search.rs"]
mod error_search;
#[path = "decision_review_smoke/metadata.rs"]
mod metadata;
#[path = "decision_review_smoke/saved_positions.rs"]
mod saved_positions;

fn main() -> Result<()> {
    use tracing_subscriber::{EnvFilter, layer::SubscriberExt, util::SubscriberInitExt};
    let launch = Instant::now();
    let mut args: Vec<_> = std::env::args_os().skip(1).collect();
    ensure!(args.len() >= 2, "Expected a workflow and storage argument");
    let pause = if args[0] == "recovery-restore" && args.len() == 4 {
        let phase = args
            .pop()
            .unwrap()
            .into_string()
            .map_err(|_| anyhow::anyhow!("Invalid restore phase"))?;
        Some(restore_pause::RestorePause(phase))
    } else {
        None
    };
    let filter = if pause.is_some() {
        "neondojo_desktop=info,neondojo::decision_library::restore=debug"
    } else {
        "neondojo_desktop=info,neondojo::decision_library=info"
    };
    tracing_subscriber::registry()
        .with(EnvFilter::new(filter))
        .with(tracing_subscriber::fmt::layer().with_ansi(false))
        .with(pause)
        .init();
    println!(
        "Review SQLite runtime {}",
        neondojo::decision_library::sqlite_version()
    );
    let storage = if args[1] == "--postgres-review" {
        Storage::Postgres
    } else {
        Storage::Sqlite(PathBuf::from(&args[1]))
    };
    match args[0].to_str() {
        Some("practice-history-compare") => {
            ensure!(
                args.len() == 2,
                "Usage: decision_review_smoke practice-history-compare SQLITE_PATH"
            );
            let Storage::Sqlite(sqlite) = storage else {
                anyhow::bail!("History comparison needs a disposable SQLite library");
            };
            return practice::compare_history(sqlite);
        }
        Some("practice-compare" | "practice-native") => {
            ensure!(
                args.len() == 3,
                "Usage: decision_review_smoke practice-compare|practice-native STORAGE PLAN"
            );
            let path = PathBuf::from(&args[2]);
            if args[0] == "practice-compare" {
                let Storage::Sqlite(sqlite) = storage else {
                    anyhow::bail!("Comparison needs a disposable SQLite library");
                };
                return practice::compare(sqlite, path);
            }
            let cases: Vec<practice::Case> = serde_json::from_slice(&std::fs::read(path)?)?;
            ensure!(!cases.is_empty(), "No practice cases");
            let mut round = practice::NativeRound::default();
            let expect_history = matches!(storage, Storage::Sqlite(_));
            return run_smoke(
                storage,
                None,
                0,
                move |stage, window, cx| round.advance(&cases, expect_history, stage, window, cx),
                launch,
                "WC2014 imported practice results",
            );
        }
        Some("error-search-compare" | "error-search-native") => {
            ensure!(
                args.len() == 3,
                "Usage: decision_review_smoke error-search-compare|error-search-native STORAGE PLAN"
            );
            let path = PathBuf::from(&args[2]);
            if args[0] == "error-search-compare" {
                let Storage::Sqlite(sqlite) = storage else {
                    anyhow::bail!("Comparison needs a disposable SQLite library");
                };
                return error_search::compare(sqlite, path);
            }
            let cases: Vec<error_search::Case> = serde_json::from_slice(&std::fs::read(path)?)?;
            ensure!(!cases.is_empty(), "No search cases");
            let mut index = 0;
            return run_smoke(
                storage,
                None,
                0,
                move |stage, window, cx| {
                    error_search::advance(&cases, &mut index, stage, window, cx)
                },
                launch,
                "library-wide error search and decision navigation",
            );
        }
        Some("decision-list-compare" | "decision-list-native") => {
            let Storage::Sqlite(path) = storage else {
                anyhow::bail!("Decision-list checks need a disposable SQLite path");
            };
            ensure!(
                args.len() == 3,
                "Usage: decision_review_smoke decision-list-compare|decision-list-native SQLITE_PATH PLAN"
            );
            let plan = PathBuf::from(&args[2]);
            if args[0] == "decision-list-compare" {
                return decision_list::compare(path, plan);
            }
            let plan: decision_list::Plan = serde_json::from_slice(&std::fs::read(plan)?)?;
            return run_smoke(
                Storage::Sqlite(path),
                Some(metadata::fixture()),
                0,
                move |stage, window, cx| plan.advance(stage, window, cx),
                launch,
                "WC2014 decision list and row navigation",
            );
        }
        Some("delete-match" | "delete-reopen") => {
            ensure!(
                args.len() == 2 && matches!(storage, Storage::Sqlite(_)),
                "Usage: decision_review_smoke delete-match|delete-reopen SQLITE_PATH"
            );
            let deleting = args[0] == "delete-match";
            let check = if deleting {
                deletion::delete
            } else {
                deletion::reopen
            };
            return run_smoke(
                storage,
                deleting.then(metadata::fixture),
                0,
                check,
                launch,
                "WC2014 match deletion and retained decisions",
            );
        }
        Some("delete-postgres" | "delete-postgres-reopen") => {
            ensure!(
                args.len() == 3 && matches!(storage, Storage::Postgres),
                "Usage: decision_review_smoke delete-postgres|delete-postgres-reopen --postgres-review PLAN"
            );
            return deletion::postgres(args[0] == "delete-postgres", PathBuf::from(&args[2]));
        }
        Some("metadata-edit" | "metadata-reopen" | "metadata-restore") => {
            let plan = metadata::Plan::new(&args, matches!(storage, Storage::Sqlite(_)))?;
            let source = plan.importing().then(metadata::fixture);
            return run_smoke(
                storage,
                source,
                0,
                move |stage, w, cx| plan.advance(stage, w, cx),
                launch,
                "WC2014 match details and decisions",
            );
        }
        Some("metadata-bench") => {
            ensure!(
                args.len() == 3,
                "Usage: decision_review_smoke metadata-bench STORAGE FOLDER"
            );
            return metadata::bench(storage, PathBuf::from(&args[2]));
        }
        _ => {}
    }
    if args[0] == "saved-import" || args[0] == "saved-reopen" {
        ensure!(
            args.len() == 2,
            "Usage: decision_review_smoke saved-import|saved-reopen SQLITE_PATH"
        );
        let importing = args[0] == "saved-import";
        let source = importing.then(|| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../backend/tests/fixtures/WC2014.xg")
        });
        return run_smoke(
            storage,
            source,
            if importing { 0 } else { 6 },
            saved_positions::check,
            launch,
            "saved positions",
        );
    }
    if args[0]
        .to_str()
        .is_some_and(|arg| arg.starts_with("recovery-"))
    {
        ensure!(
            args.len() == 3,
            "Usage: decision_review_smoke recovery-backup|recovery-restore|recovery-reopen|recovery-switch STORAGE PLAN [RESTORE_PHASE]"
        );
        let plan: recovery::RecoveryPlan = serde_json::from_slice(&std::fs::read(&args[2])?)?;
        let advance = match args[0].to_str() {
            Some("recovery-backup") => recovery::RecoveryPlan::backup,
            Some("recovery-restore") => recovery::RecoveryPlan::restore,
            Some("recovery-reopen") => recovery::RecoveryPlan::reopen,
            Some("recovery-switch") => recovery::RecoveryPlan::switch_previous,
            _ => anyhow::bail!("Unknown recovery workflow"),
        };
        return run_smoke(
            storage,
            None,
            0,
            move |stage, window, cx| advance(&plan, stage, window, cx),
            launch,
            "backup and restore",
        );
    }
    if args[0] == "library-bench" {
        ensure!(
            args.len() == 3,
            "Usage: decision_review_smoke library-bench STORAGE WORKLOAD"
        );
        let plan: LibraryBenchmark = serde_json::from_slice(&std::fs::read(&args[2])?)?;
        let mut round = 0;
        return run_smoke(
            storage,
            None,
            0,
            move |stage, window, cx| plan.advance(&mut round, stage, window, cx),
            launch,
            "large match library",
        );
    }
    if args[0] == "library" {
        ensure!(
            args.len() == 3,
            "Usage: decision_review_smoke library STORAGE DIRECTORY"
        );
        return run_smoke(
            storage,
            Some(PathBuf::from(&args[2])),
            0,
            advance_library,
            launch,
            "match library",
        );
    }
    ensure!(
        args.len() == 2 || (args.len() == 3 && args[2] == "--cube"),
        "Usage: decision_review_smoke import|reopen SQLITE_PATH|--postgres-review [--cube]"
    );
    let cube = args.len() == 3;
    let importing = args[0] == "import";
    ensure!(
        importing || args[0] == "reopen",
        "Expected import or reopen"
    );
    let source = importing.then(|| {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../backend/tests/fixtures/WC2014.xg")
    });
    run_smoke(
        storage,
        source,
        if importing { 0 } else { 3 },
        move |stage, w, cx| advance(stage, cube, w, cx),
        launch,
        "WC2014 selected decision and editor text",
    )
}

fn run_smoke(
    storage: Storage,
    source: Option<PathBuf>,
    mut stage: u8,
    mut advance: impl FnMut(&mut u8, &mut Window, &mut App) -> bool + 'static,
    launch: Instant,
    description: &'static str,
) -> Result<()> {
    let passed = std::rc::Rc::new(std::cell::Cell::new(false));
    let outcome = passed.clone();
    gpui_kit::application()
        .with_assets(NeonAssets)
        .run(move |cx| {
            decision_review::initialize(cx, LocalUiState::default());
            let handle =
                decision_review::open_window(storage, source, cx).expect("open native window");
            cx.spawn(async move |cx| {
                let start = Instant::now();
                let mut controls = String::new();
                while start.elapsed() < Duration::from_secs(30) {
                    cx.background_executor()
                        .timer(Duration::from_millis(25))
                        .await;
                    let done = handle
                        .update(cx, |_, w, cx| {
                            w.render_frame(cx);
                            controls = format!(
                                "{:?}",
                                w.elements()
                                    .iter()
                                    .map(|e| (e.path().last(), e.label(), e.value(), e.disabled()))
                                    .collect::<Vec<_>>()
                            );
                            advance(&mut stage, w, cx)
                        })
                        .expect("review window closed");
                    if done {
                        println!(
                            "Verified {description} in PID {} editor_ready_us={}",
                            std::process::id(),
                            launch.elapsed().as_micros()
                        );
                        outcome.set(true);
                        break;
                    }
                }
                if !outcome.get() {
                    eprintln!("Timed out in stage {stage}. Controls {controls}");
                }
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
    ensure!(
        passed.get(),
        "Native review did not reach the expected state"
    );
    Ok(())
}

fn advance(stage: &mut u8, cube: bool, w: &mut Window, cx: &mut App) -> bool {
    let Some(last) = w.try_find("last") else {
        return false;
    };
    let Some(field) = w
        .elements()
        .into_iter()
        .find(|e| e.label() == Some("Decision note") && e.value().is_some())
    else {
        return false;
    };
    let ready = w
        .try_find("review-reload")
        .is_some_and(|e| e.disabled() != Some(true));
    if !ready {
        return false;
    }
    let note = if cube { CUBE_NOTE } else { NOTE };
    let title = w.find("review-decision");
    let selected = if cube {
        title.label() == Some("Game 1   ·   Cube action 9   ·   Douglas Mayfield · Double")
    } else {
        last.disabled() == Some(true) && title.label().is_some_and(|s| s.contains("Ply 65"))
    };
    if selected {
        let ids = if cube {
            "GNUbg   4NvBAWBjnikBMA:cAlgAQAAAAAE"
        } else {
            "GNUbg   FAAAGAAAAAAAAA:EQFuAZAASAAE"
        };
        assert_eq!(w.find("review-gnubg").label(), Some(ids));
        let expected = if cube {
            "Imported analysis · Source decision 9\neXtreme Gammon · Cube · xgroller · XGRoller++\ncubeful · No double +1.044 · Double / take +1.704 · Double / pass +1.000\nValues from the doubler’s perspective"
        } else {
            "Imported analysis · Source decision 67\neXtreme Gammon · Checker · evaluation · 3-ply\n1. 1/off 1/off · cubeful +1.000 · Win 100.0%"
        };
        assert_eq!(w.find("review-imported-analysis").label(), Some(expected));
    }
    match *stage {
        0 => {
            w.click(if cube { "nextCube" } else { "last" }, cx);
            *stage = 1;
        }
        1 if selected && field.value() == Some("") => {
            w.click(
                field.path().last().expect("identified note editor").clone(),
                cx,
            );
            w.input(note, cx);
            *stage = 2;
        }
        2 if field.value() == Some(note) && w.find("review-save").disabled() != Some(true) => {
            w.click("review-save", cx);
            *stage = 3;
        }
        3 if selected
            && field.value() == Some(note)
            && w.find("review-save").disabled() == Some(true) =>
        {
            return true;
        }
        _ => {}
    }
    false
}

fn advance_library(stage: &mut u8, window: &mut Window, cx: &mut App) -> bool {
    let Some(search) = window.try_find("library-search") else {
        if *stage == 3
            && let Some(ids) = window.try_find("review-gnubg")
        {
            assert_eq!(ids.label(), Some("GNUbg   4HPwATDgc/ABMA:cAlrAQAAAAAE"));
            let analysis = window.find("review-imported-analysis");
            assert!(
                analysis
                    .label()
                    .unwrap()
                    .starts_with("Imported analysis · Source decision 1\neXtreme Gammon · Checker")
            );
            return true;
        }
        return false;
    };
    if search.disabled() == Some(true) {
        return false;
    }
    match *stage {
        0 => {
            assert_eq!(
                window.find("library-import-summary").label(),
                Some("2 imported · 1 duplicates · 1 failed · 1 skipped")
            );
            assert!(window.try_find("library-match-1").is_some());
            submit_library_search(window, cx, "wc2014.xg");
            *stage = 1;
        }
        1 | 2 if window.try_find("library-match-1").is_none() => {
            assert_eq!(window.find("library-match-0").label(), Some("WC2014.xg"));
            if *stage == 1 {
                submit_library_search(window, cx, "mAYFIELD");
                *stage = 2;
            } else {
                window.click("library-match-0", cx);
                *stage = 3;
            }
        }
        _ => {}
    }
    false
}

fn submit_library_search(window: &mut Window, cx: &mut App, query: &str) {
    let input = window
        .elements()
        .into_iter()
        .find(|e| e.label() == Some("Filename or player (3+ characters)") && e.value().is_some())
        .expect("search field");
    window.click(input.path().last().expect("search field ID").clone(), cx);
    window.press("cmd-a", cx);
    window.press("backspace", cx);
    if !query.is_empty() {
        window.input(query, cx);
    }
    window.press("enter", cx);
}

#[derive(serde::Deserialize)]
struct LibraryBenchmark {
    browse: Vec<String>,
    rounds: Vec<LibraryRound>,
}

#[derive(serde::Deserialize)]
struct LibraryRound {
    filename_query: String,
    filename_hits: Vec<String>,
    player_query: String,
    player_hits: Vec<String>,
    player_total: usize,
    open_ids: String,
}

impl LibraryBenchmark {
    fn advance(
        &self,
        round: &mut usize,
        stage: &mut u8,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        let Some(case) = self.rounds.get(*round) else {
            return true;
        };
        let enabled = |id| {
            window
                .try_find(id)
                .is_some_and(|e| e.disabled() != Some(true))
        };
        if *stage == 0 || *stage == 6 {
            if !enabled("review-reload") {
                return false;
            }
            if *stage == 6 {
                assert_eq!(
                    window.find("review-gnubg").label(),
                    Some(case.open_ids.as_str())
                );
                assert!(
                    window
                        .find("review-decision")
                        .label()
                        .unwrap()
                        .starts_with("Game 1   ·   Ply 1")
                );
                *round += 1;
                *stage = 0;
                return *round == self.rounds.len();
            }
            assert!(enabled("review-library"));
            window.click("review-library", cx);
            *stage = 1;
            return false;
        }
        if !enabled("library-search") {
            return false;
        }
        match *stage {
            1 => submit_library_search(window, cx, ""),
            2 => {
                check_rows(window, &self.browse[..25]);
                assert!(enabled("library-next-page"));
                window.click("library-next-page", cx);
            }
            3 => {
                check_rows(window, &self.browse[25..50]);
                submit_library_search(window, cx, &case.filename_query);
            }
            4 => {
                check_rows(window, &case.filename_hits);
                assert!(!enabled("library-next-page"));
                submit_library_search(window, cx, &case.player_query);
            }
            5 => {
                check_rows(window, &case.player_hits);
                assert_eq!(enabled("library-next-page"), case.player_total > 25);
                window.click("library-match-0", cx);
            }
            _ => unreachable!("invalid benchmark stage"),
        }
        *stage += 1;
        false
    }
}

fn check_rows(window: &Window, expected: &[String]) {
    for (index, filename) in expected.iter().enumerate() {
        assert_eq!(
            window.find(format!("library-match-{index}")).label(),
            Some(filename.as_str())
        );
    }
    assert!(
        window
            .try_find(format!("library-match-{}", expected.len()))
            .is_none()
    );
}
