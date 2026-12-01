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

const NOTE: &str = "Recheck the final bearoff in game 10.";

fn main() -> Result<()> {
    let launch = Instant::now();
    tracing_subscriber::fmt()
        .with_ansi(false)
        .with_env_filter("neondojo_desktop=info")
        .init();
    println!(
        "Review SQLite runtime {}",
        neondojo::decision_library::sqlite_version()
    );
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    ensure!(
        args.len() == 2,
        "Usage: decision_review_smoke import|reopen SQLITE_PATH|--postgres-review"
    );
    let importing = args[0] == "import";
    ensure!(
        importing || args[0] == "reopen",
        "Expected import or reopen"
    );
    let storage = if args[1] == "--postgres-review" {
        Storage::Postgres
    } else {
        Storage::Sqlite(PathBuf::from(&args[1]))
    };
    let source = importing.then(|| {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../backend/tests/fixtures/WC2014.xg")
    });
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
                let mut stage = if importing { 0 } else { 3 };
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
                            "Verified WC2014 final decision and editor text in PID {} editor_ready_us={}",
                            std::process::id(), launch.elapsed().as_micros()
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

fn advance(stage: &mut u8, w: &mut Window, cx: &mut App) -> bool {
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
    if last.disabled() == Some(true) {
        let analysis = w.find("review-imported-analysis");
        assert_eq!(
            analysis.label(),
            Some(
                "Imported analysis · Source decision 67\neXtreme Gammon · Checker · evaluation · 3-ply\n1. 1/off 1/off · cubeful +1.000 · Win 100.0%"
            )
        );
    }
    match *stage {
        0 if last.disabled() != Some(true) => {
            w.click("last", cx);
            *stage = 1;
        }
        1 if last.disabled() == Some(true) && field.value() == Some("") => {
            w.click(
                field.path().last().expect("identified note editor").clone(),
                cx,
            );
            w.input(NOTE, cx);
            *stage = 2;
        }
        2 if field.value() == Some(NOTE) && w.find("review-save").disabled() != Some(true) => {
            w.click("review-save", cx);
            *stage = 3;
        }
        3 if last.disabled() == Some(true)
            && field.value() == Some(NOTE)
            && w.find("review-save").disabled() == Some(true) =>
        {
            return true;
        }
        _ => {}
    }
    false
}
