use gpui_kit::{
    App, Window,
    test::{TestQueryExt, TestWindowExt},
};
use neondojo_desktop::decision_review::{BackupReviewTo, ImportReviewPath, RestoreReviewFrom};
use std::path::PathBuf;

const CHECKER_NOTE: &str = "Recovery test: revisit the opening checker play.";
const CUBE_NOTE: &str = "Recovery test: review the first cube offer.";

#[derive(serde::Deserialize)]
pub(super) struct RecoveryPlan {
    path: PathBuf,
    folder: Option<PathBuf>,
    checker_ids: String,
    cube_ids: String,
    checker_note: Option<String>,
    cube_note: Option<String>,
}

impl RecoveryPlan {
    pub(super) fn backup(&self, stage: &mut u8, window: &mut Window, cx: &mut App) -> bool {
        if *stage == 7 {
            let saved = window
                .try_find("review-recovery-status")
                .is_some_and(|e| e.label() == Some("Backup saved"));
            return saved && window.try_find("library-import-summary").is_some();
        }
        if *stage == 6 {
            if window.find("review-import-folder").disabled() != Some(true) {
                return false;
            }
            assert_ne!(window.find("review-backup").disabled(), Some(true));
            window.dispatch_action(Box::new(BackupReviewTo(self.path.clone())), cx);
            *stage = 7;
            return false;
        }
        if !review_ready(window) {
            return false;
        }
        match *stage {
            0 => {
                self.check_ids(window, false);
                enter_note(window, cx, CHECKER_NOTE);
            }
            1 if !save_note(window, cx, CHECKER_NOTE) => return false,
            1 => {}
            2 => {
                self.check(window, false);
                window.click("nextCube", cx);
            }
            3 => {
                self.check_ids(window, true);
                enter_note(window, cx, CUBE_NOTE);
            }
            4 if !save_note(window, cx, CUBE_NOTE) => return false,
            4 => {}
            5 => {
                self.check(window, true);
                window.dispatch_action(
                    Box::new(ImportReviewPath(
                        self.folder.clone().expect("import folder"),
                    )),
                    cx,
                );
            }
            _ => unreachable!("invalid backup stage"),
        }
        *stage += 1;
        false
    }

    pub(super) fn restore(&self, stage: &mut u8, window: &mut Window, cx: &mut App) -> bool {
        if *stage == 0 {
            if window
                .try_find("review-restore")
                .is_some_and(|e| e.disabled() != Some(true))
            {
                window.dispatch_action(Box::new(RestoreReviewFrom(self.path.clone())), cx);
                *stage = 1;
            }
            return false;
        }
        if review_ready(window)
            && window
                .try_find("review-recovery-status")
                .is_some_and(|e| e.label() == Some("Library restored"))
        {
            self.check(window, true);
            return true;
        }
        false
    }

    pub(super) fn reopen(&self, stage: &mut u8, window: &mut Window, cx: &mut App) -> bool {
        if !review_ready(window) {
            return false;
        }
        if *stage == 0 {
            self.check(window, true);
            window.click("first", cx);
            *stage = 1;
            return false;
        }
        self.check(window, false);
        true
    }

    pub(super) fn switch_previous(
        &self,
        stage: &mut u8,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        if !review_ready(window) {
            return false;
        }
        match *stage {
            0 => {
                let button = window.find("review-switch-previous");
                assert_ne!(button.disabled(), Some(true));
                window.click("review-switch-previous", cx);
                *stage = 1;
            }
            1 if window.find("review-recovery-status").label() == Some("Library switched") => {
                self.check(window, true);
                window.click("first", cx);
                *stage = 2;
            }
            2 => {
                self.check(window, false);
                return true;
            }
            _ => {}
        }
        false
    }

    fn check_ids(&self, window: &Window, cube: bool) {
        let ids = if cube {
            &self.cube_ids
        } else {
            &self.checker_ids
        };
        assert_eq!(window.find("review-gnubg").label(), Some(ids.as_str()));
        let analysis = window.find("review-imported-analysis");
        let kind = if cube {
            " · Cube · "
        } else {
            " · Checker · "
        };
        assert!(analysis.label().is_some_and(|label| label.contains(kind)));
    }

    fn check(&self, window: &Window, cube: bool) {
        self.check_ids(window, cube);
        let note = if cube {
            self.cube_note.as_deref().unwrap_or(CUBE_NOTE)
        } else {
            self.checker_note.as_deref().unwrap_or(CHECKER_NOTE)
        };
        assert_eq!(note_field(window).1, note);
        assert_eq!(window.find("review-save").disabled(), Some(true));
    }
}

fn review_ready(window: &Window) -> bool {
    window
        .try_find("review-reload")
        .is_some_and(|e| e.disabled() != Some(true))
}

pub(super) fn note_field(window: &Window) -> (gpui_kit::ElementId, String) {
    let field = window
        .elements()
        .into_iter()
        .find(|e| e.label() == Some("Decision note") && e.value().is_some())
        .expect("note editor");
    (
        field.path().last().expect("note field ID").clone(),
        field.value().unwrap().to_owned(),
    )
}

pub(super) fn enter_note(window: &mut Window, cx: &mut App, note: &str) {
    window.click(note_field(window).0, cx);
    window.input(note, cx);
}

pub(super) fn save_note(window: &mut Window, cx: &mut App, note: &str) -> bool {
    if note_field(window).1 != note || window.find("review-save").disabled() == Some(true) {
        return false;
    }
    window.click("review-save", cx);
    true
}
