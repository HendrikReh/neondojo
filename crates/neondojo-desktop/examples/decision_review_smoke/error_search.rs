use gpui_kit::{
    App, Window,
    test::{TestQueryExt, TestWindowExt},
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Filter {
    Both,
    Checker,
    Cube,
}

impl Filter {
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
