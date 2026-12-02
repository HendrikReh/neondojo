use gpui_kit::{App, Window, test::TestWindowExt};

const CHECKER_IDS: &str = "GNUbg   4HPwATDgc/ABMA:cAlrAQAAAAAE";
const CUBE_IDS: &str = "GNUbg   4NvBAWBjnikBMA:cAlgAQAAAAAE";

const CHECKER: &str = "WC2014.xg · Game 1 · Ply 1";
const CUBE: &str = "WC2014.xg · Game 1 · Cube action 9 · Double";

pub(super) fn check(stage: &mut u8, window: &mut Window, cx: &mut App) -> bool {
    let enabled = |id| {
        window
            .try_find(id)
            .is_some_and(|e| e.disabled() != Some(true))
    };
    if matches!(*stage, 4 | 7 | 8 | 10 | 13) {
        if !enabled("library-search") || !enabled("saved-position-0") {
            return false;
        }
    } else if !enabled("review-reload") {
        return false;
    }
    match *stage {
        0 => {
            check_decision(window, false, false);
            window.click("review-save-position", cx);
        }
        1 => {
            check_decision(window, false, true);
            window.click("nextCube", cx);
        }
        2 => {
            check_decision(window, true, false);
            window.click("review-save-position", cx);
        }
        3 | 9 => {
            check_decision(window, true, true);
            window.click("review-saved-positions", cx);
        }
        4 | 8 => {
            check_list(window, true);
            window.click("saved-position-0", cx);
        }
        5 => {
            check_decision(window, true, true);
            return true;
        }
        6 => {
            check_decision(window, false, true);
            window.click("review-saved-positions", cx);
        }
        7 => {
            check_list(window, true);
            super::submit_library_search(window, cx, "mAYFIELD");
        }
        10 => {
            check_list(window, true);
            window.click("saved-position-1", cx);
        }
        11 => {
            check_decision(window, false, true);
            window.click("review-save-position", cx);
        }
        12 => {
            check_decision(window, false, false);
            window.click("review-saved-positions", cx);
        }
        13 => {
            check_list(window, false);
            return true;
        }
        _ => unreachable!("invalid saved position workflow stage"),
    }
    *stage += 1;
    false
}

fn check_list(window: &Window, checker_saved: bool) {
    assert_eq!(window.find("saved-position-0").label(), Some(CUBE));
    if checker_saved {
        let row = window.find("saved-position-1");
        assert!(row.label().is_some_and(|text| text.starts_with(CHECKER)));
    } else {
        assert!(window.try_find("saved-position-1").is_none());
    }
    assert!(window.try_find("saved-position-2").is_none());
}

fn check_decision(window: &Window, cube: bool, saved: bool) {
    let (ids, analysis_fragment) = if cube {
        (CUBE_IDS, "eXtreme Gammon · Cube · xgroller · XGRoller++")
    } else {
        (CHECKER_IDS, "eXtreme Gammon · Checker")
    };
    assert_eq!(window.find("review-gnubg").label(), Some(ids));
    assert!(
        window
            .find("review-imported-analysis")
            .label()
            .is_some_and(|text| text.contains(analysis_fragment))
    );
    assert_eq!(
        window.find("review-save-position").label(),
        Some(if saved {
            "Remove saved position"
        } else {
            "Save position"
        }),
    );
}
