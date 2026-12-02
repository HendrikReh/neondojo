use super::{
    metadata::fixture,
    recovery::{enter_note, note_field, save_note},
};
use anyhow::{Context as _, Result, ensure};
use gpui_kit::{App, Window, test::TestWindowExt};
use neondojo::{
    decision_library::DecisionLibrary,
    domain_error::{DomainError, ErrorKind},
};
use std::path::PathBuf;
use uuid::Uuid;

const CHECKER_NOTE: &str = "Keep the opening checker play.";
const CUBE_NOTE: &str = "Keep the opening-game double.";
const CHECKER_IDS: &str = "GNUbg   4HPwATDgc/ABMA:cAlrAQAAAAAE";
const CUBE_IDS: &str = "GNUbg   4NvBAWBjnikBMA:cAlgAQAAAAAE";

pub(super) fn delete(stage: &mut u8, window: &mut Window, cx: &mut App) -> bool {
    if *stage < 8 && !enabled(window, "review-reload") {
        return false;
    }
    match *stage {
        0 => enter_note(window, cx, CHECKER_NOTE),
        1 if !save_note(window, cx, CHECKER_NOTE) => return false,
        1 => {}
        2 => window.click("review-save-position", cx),
        3 => window.click("nextCube", cx),
        4 => enter_note(window, cx, CUBE_NOTE),
        5 if !save_note(window, cx, CUBE_NOTE) => return false,
        5 => {}
        6 => window.click("review-save-position", cx),
        7 => window.click("review-library", cx),
        8 | 10
            if enabled(window, "library-match-0-delete")
                && window.try_find("review-cancel-delete").is_none() =>
        {
            assert_eq!(window.find("library-match-0").label(), Some("WC2014.xg"));
            window.click("library-match-0-delete", cx);
        }
        9 if enabled(window, "review-cancel-delete") => window.click("review-cancel-delete", cx),
        11 if enabled(window, "review-confirm-delete") => window.click("review-confirm-delete", cx),
        12 if enabled(window, "library-search") => {
            assert!(window.try_find("library-match-0").is_none());
            return true;
        }
        _ => return false,
    }
    *stage += 1;
    false
}

pub(super) fn reopen(stage: &mut u8, window: &mut Window, cx: &mut App) -> bool {
    match *stage {
        0 if enabled(window, "review-reload") => {
            check_decision(window, true);
            window.click("review-library", cx);
        }
        1 if enabled(window, "library-search") => {
            assert!(window.try_find("library-match-0").is_none());
            window.click("review-saved-positions", cx);
        }
        2 if enabled(window, "saved-position-0") => {
            assert_eq!(
                window.find("saved-position-0").label(),
                Some("WC2014.xg · Game 1 · Cube action 9 · Double")
            );
            assert!(
                window
                    .find("saved-position-1")
                    .label()
                    .unwrap()
                    .starts_with("WC2014.xg · Game 1 · Ply 1")
            );
            assert!(window.try_find("saved-position-2").is_none());
            window.click("saved-position-0", cx);
        }
        3 if enabled(window, "review-reload") => {
            check_decision(window, true);
            window.click("review-saved-positions", cx);
        }
        4 if enabled(window, "saved-position-1") => window.click("saved-position-1", cx),
        5 if enabled(window, "review-reload") => {
            check_decision(window, false);
            return true;
        }
        _ => return false,
    }
    *stage += 1;
    false
}

fn enabled(window: &Window, id: &'static str) -> bool {
    window
        .try_find(id)
        .is_some_and(|element| element.disabled() != Some(true))
}

fn check_decision(window: &Window, cube: bool) {
    let (ids, analysis, note) = if cube {
        (
            CUBE_IDS,
            "Imported analysis · Source decision 9\neXtreme Gammon · Cube",
            CUBE_NOTE,
        )
    } else {
        (
            CHECKER_IDS,
            "Imported analysis · Source decision 1\neXtreme Gammon · Checker",
            CHECKER_NOTE,
        )
    };
    assert_eq!(window.find("review-gnubg").label(), Some(ids));
    assert!(
        window
            .find("review-imported-analysis")
            .label()
            .unwrap()
            .starts_with(analysis)
    );
    assert_eq!(note_field(window).1, note);
    assert_eq!(
        window.find("review-save-position").label(),
        Some("Remove saved position")
    );
    assert!(window.try_find("review-edit-match").is_none());
    assert!(window.try_find("nextCube").is_none());
}

#[derive(serde::Serialize, serde::Deserialize)]
struct PostgresPlan {
    source: Uuid,
    checker: Uuid,
    cube: Uuid,
    checker_analysis: serde_json::Value,
}

pub(super) fn postgres(deleting: bool, plan: PathBuf) -> Result<()> {
    tokio::runtime::Builder::new_multi_thread().enable_all().build()?.block_on(async {
        let db = DecisionLibrary::postgres(&std::env::var("DATABASE_URL")?).await?;
        let DecisionLibrary::Postgres(core) = &db else { unreachable!() };
        let facade = core.facade();
        if deleting {
            ensure!(db.matches(String::new(), None).await?.items.is_empty(), "Use a fresh disposable PostgreSQL library");
            let (source, duplicate) = db.import_file(fixture()).await?;
            ensure!(!duplicate, "Expected a fresh XG import");
            let checker = db.decision(source, 0).await?;
            let cube = db.event(checker.neighbors.next_cube.context("WC2014 cube action")?).await?;
            db.save(&checker, CHECKER_NOTE.into()).await?;
            db.save(&cube, CUBE_NOTE.into()).await?;
            ensure!(!checker.analysis.is_empty() && !cube.analysis.is_empty());
            let position = checker.played.position_uuid.context("Checker occurrence")?;
            ensure!(facade.bookmark_position(position).await?.saved);
            ensure!(cube.played.position_uuid.is_none(), "Expected a cube event without a checker bookmark target");
            let error = facade.bookmark_position(cube.played.id).await.expect_err("Cube event must not be a PostgreSQL position bookmark target");
            ensure!(error.kind == ErrorKind::NotFound);
            let plan_data = PostgresPlan {
                source, checker: checker.played.id, cube: cube.played.id,
                checker_analysis: serde_json::to_value(checker.analysis)?,
            };
            db.delete_match(source).await?;
            std::fs::write(plan, serde_json::to_vec(&plan_data)?)?;
            println!("Deleted native PostgreSQL WC2014 with checker bookmarked and cube note saved");
        } else {
            let plan: PostgresPlan = serde_json::from_slice(&std::fs::read(plan)?)?;
            ensure!(db.matches("WC2014".into(), None).await?.items.is_empty());
            let error = facade.get_match(plan.source).await.expect_err("Original match must be deleted");
            ensure!(error.kind == ErrorKind::NotFound);
            let checker = db.event(plan.checker).await?;
            ensure!(!checker.source_available && checker.comment == CHECKER_NOTE);
            ensure!(format!("GNUbg   {}:{}", checker.played.position_id, checker.played.gnubg_match_id) == CHECKER_IDS);
            ensure!(serde_json::to_value(checker.analysis)? == plan.checker_analysis);
            let position = checker.played.position_uuid.context("Retained checker occurrence")?;
            ensure!(facade.get_position_bookmark(position).await?.saved);
            let error = db.event(plan.cube).await.expect_err("Unsaved cube must be deleted with the match");
            ensure!(error.downcast_ref::<DomainError>().is_some_and(|error| error.kind == ErrorKind::NotFound));
            println!("Native PostgreSQL restart kept the bookmarked checker note and analysis and removed the unbookmarked cube");
        }
        Ok(())
    })
}
