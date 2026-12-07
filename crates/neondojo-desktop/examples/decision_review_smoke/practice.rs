use gpui_kit::{
    App, Window,
    test::{TestQueryExt, TestWindowExt},
};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
pub(super) struct Case {
    player: String,
    filter: String,
    skip: usize,
    kind: String,
    moves: Vec<String>,
    feedback: Option<String>,
}

#[derive(Default)]
pub(super) struct NativeRound {
    case: usize,
    skipped: usize,
    movement: usize,
    first_row: Option<String>,
}

impl NativeRound {
    pub(super) fn advance(
        &mut self,
        cases: &[Case],
        stage: &mut u8,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        let enabled = |id| {
            window
                .try_find(id)
                .is_some_and(|e| e.disabled() != Some(true))
        };
        if self.case == cases.len() {
            if *stage == 11 && enabled("errors-practice-history") {
                window.click("errors-practice-history", cx);
                *stage = 12;
            } else if *stage == 12 && window.try_find("practice-history-row-0").is_some() {
                let row = window.find("practice-history-row-0");
                assert!(row.visible());
                assert!(
                    row.label()
                        .is_some_and(|label| { label.contains(" · Douglas Mayfield · ") }),
                    "Unexpected daily history: {:?}",
                    row.label()
                );
                window.click("practice-history-close", cx);
                *stage = 13;
            } else if *stage == 13 && window.try_find("practice-history-row-0").is_none() {
                assert_eq!(
                    window.find("error-row-0").label(),
                    self.first_row.as_deref()
                );
                return true;
            }
            return false;
        }
        let case = &cases[self.case];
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
                window.click(case.filter.clone(), cx);
            }
            2 if enabled("errors-practice-results") => {
                self.first_row = window.find("error-row-0").label().map(str::to_owned);
                window.click("errors-practice-results", cx);
            }
            3 if enabled("ds-prac-reveal") => {
                if self.skipped < case.skip {
                    window.click("ds-prac-reveal", cx);
                    *stage = 4;
                    return false;
                }
                assert!(window.try_find("ds-prac-attempt-feedback").is_none());
                assert!(window.find("decision-practice-board").visible());
                for (id, shown) in [
                    ("ds-prac-check", case.kind == "checker"),
                    ("ds-prac-no-double", case.kind == "cube_offer"),
                    ("ds-prac-double", case.kind == "cube_offer"),
                    ("ds-prac-take", case.kind == "cube_response"),
                    ("ds-prac-drop", case.kind == "cube_response"),
                ] {
                    assert_eq!(
                        window.try_find(id).is_some(),
                        shown,
                        "Unexpected {id} for {}",
                        case.kind
                    );
                }
                *stage = 5;
                return false;
            }
            4 if enabled("ds-prac-next") => {
                window.click("ds-prac-next", cx);
                self.skipped += 1;
                *stage = 3;
                return false;
            }
            5 if case.kind == "checker"
                && self.movement < case.moves.len()
                && enabled("board-move-chooser") =>
            {
                window.click("board-move-chooser", cx);
                *stage = 6;
                return false;
            }
            5 if case.kind == "checker"
                && self.movement == case.moves.len()
                && enabled("ds-prac-check") =>
            {
                window.click("ds-prac-check", cx);
                *stage = 7;
                return false;
            }
            5 if case.kind != "checker"
                && window
                    .try_find(case.moves[0].clone())
                    .is_some_and(|e| e.disabled() != Some(true)) =>
            {
                window.click(case.moves[0].clone(), cx);
                *stage = 7;
                return false;
            }
            6 if window.try_find("popup-menu").is_some() => {
                let item = window
                    .within("popup-menu")
                    .find_by_label(&case.moves[self.movement]);
                let id = item.path().last().expect("Move menu item ID").clone();
                window.within("popup-menu").click(id, cx);
                self.movement += 1;
                *stage = 5;
                return false;
            }
            7 if enabled("ds-prac-next") => {
                if let Some(feedback) = &case.feedback {
                    assert_eq!(
                        window.find("ds-prac-attempt-feedback").label(),
                        Some(feedback.as_str())
                    );
                } else {
                    assert_eq!(
                        window.find("ds-prac-not-evaluated").label(),
                        Some("Not evaluated")
                    );
                    assert!(window.try_find("ds-prac-attempt-feedback").is_none());
                }
                window.click("ds-prac-next", cx);
            }
            8 if enabled("ds-practice-close-done") => {
                window.click("ds-practice-close-done", cx);
                *stage = 10;
                return false;
            }
            8 if enabled("ds-prac-reveal") => window.click("ds-prac-reveal", cx),
            9 if enabled("ds-prac-next") => {
                window.click("ds-prac-next", cx);
                *stage = 8;
                return false;
            }
            10 if window.try_find("decision-practice-board").is_none()
                && enabled("errors-practice-results") =>
            {
                assert_eq!(
                    window.find("error-row-0").label(),
                    self.first_row.as_deref()
                );
                assert!(
                    window
                        .elements()
                        .iter()
                        .any(|e| e.label() == Some("Player name")
                            && e.value() == Some(case.player.as_str()))
                );
                self.case += 1;
                self.skipped = 0;
                self.movement = 0;
                *stage = 1;
                if self.case == cases.len() {
                    *stage = 11;
                    return false;
                }
                return false;
            }
            _ => return false,
        }
        *stage += 1;
        false
    }
}
