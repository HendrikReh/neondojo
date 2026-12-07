use super::recovery::note_field;
use gpui_kit::{App, Window, test::TestWindowExt};
use serde::{Deserialize, Serialize};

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
