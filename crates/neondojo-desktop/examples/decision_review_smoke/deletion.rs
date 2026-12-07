use super::recovery::{enter_note, note_field, save_note};
use gpui_kit::{App, Window, test::TestWindowExt};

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
