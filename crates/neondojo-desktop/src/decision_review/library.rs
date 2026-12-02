use super::{Operation, Review};
use crate::{
    i18n::{current_locale, localized_input},
    theme::NeonTheme,
    ui::{action_button::ActionButton, drop_zone::collect_dropped_match_files},
};
use anyhow::{Result, ensure};
use gpui_kit::{
    App, Context, Entity, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, TestSupportExt, Window,
    component::input::{Input, InputEvent, InputState},
    div,
};
use neondojo::decision_library::{DecisionLibrary, MatchPage, SavedPositionPage};
use neondojo_i18n::{I18n, Param};
use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum LibraryMode {
    Matches,
    Saved,
}

pub(super) enum LibraryPage {
    Matches(MatchPage),
    Saved(SavedPositionPage),
}

impl LibraryPage {
    pub(super) fn len(&self) -> usize {
        match self {
            Self::Matches(page) => page.items.len(),
            Self::Saved(page) => page.items.len(),
        }
    }

    fn next(&self) -> Option<i64> {
        match self {
            Self::Matches(page) => page.next,
            Self::Saved(page) => page.next,
        }
    }
}

pub(super) struct LibraryView {
    pub(super) visible: bool,
    pub(super) mode: LibraryMode,
    input: Entity<InputState>,
    pub(super) query: String,
    pub(super) cursors: Vec<Option<i64>>,
    pub(super) page: Option<LibraryPage>,
    pub(super) imported: Option<FolderImport>,
}

impl LibraryView {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Review>) -> Self {
        let input = localized_input("decisionReview", "searchPlaceholder", window, cx);
        cx.subscribe_in(&input, window, |view, _, event, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                view.library_search(window, cx);
            }
        })
        .detach();
        Self {
            visible: false,
            mode: LibraryMode::Matches,
            input,
            query: String::new(),
            cursors: vec![None],
            page: None,
            imported: None,
        }
    }

    pub(super) fn query_input(&self, cx: &App) -> String {
        self.input.read(cx).value().to_string()
    }

    pub(super) fn reset_input(&self, window: &mut Window, cx: &mut App) {
        self.input
            .update(cx, |input, cx| input.set_value("", window, cx));
    }

    pub(super) fn render(&self, busy: bool, cx: &mut Context<Review>) -> impl IntoElement {
        let locale = current_locale(cx);
        let label = |key| I18n::t(locale, "decisionReview", key);
        let palette = NeonTheme::current_palette(cx);
        let next = self.page.as_ref().and_then(LibraryPage::next);
        let page_index = self.cursors.len();
        let mut content = div().flex().flex_col().flex_1().min_h_0().gap_2().child(
            div()
                .flex()
                .gap_2()
                .items_center()
                .child(
                    div().flex_1().min_w_0().child(
                        Input::new(&self.input)
                            .id("library-query")
                            .aria_label(label("searchPlaceholder"))
                            .disabled(busy),
                    ),
                )
                .child(
                    ActionButton::new("library-search")
                        .label(label("search"))
                        .disabled(busy)
                        .on_click(cx.listener(|view, _, w, cx| view.library_search(w, cx))),
                ),
        );
        if self.mode == LibraryMode::Matches
            && let Some(report) = &self.imported
        {
            let summary = I18n::format(
                locale,
                "decisionReview",
                "folderSummary",
                &[
                    ("imported", Param::from(report.imported as i64)),
                    ("duplicates", Param::from(report.duplicates as i64)),
                    ("failed", Param::from(report.failures.len() as i64)),
                    ("skipped", Param::from(report.skipped as i64)),
                ],
            );
            content = content.child(
                div()
                    .id("library-import-summary")
                    .test_support()
                    .role(gpui_kit::accesskit::Role::Group)
                    .aria_label(summary.clone())
                    .child(summary),
            );
            if !report.failures.is_empty() {
                content = content.child(
                    div()
                        .id("library-import-errors")
                        .max_h(gpui_kit::px(100.))
                        .overflow_y_scroll()
                        .children(
                            report
                                .failures
                                .iter()
                                .cloned()
                                .map(|message| div().child(message)),
                        ),
                );
            }
        }

        let mut rows = div()
            .id("library-rows")
            .overflow_y_scroll()
            .min_h_0()
            .flex_1();
        let row = |button_id: String,
                   title: String,
                   detail: String,
                   action: Operation,
                   cx: &mut Context<Review>| {
            div()
                .flex()
                .flex_col()
                .items_start()
                .px_2()
                .py_2()
                .border_b_1()
                .border_color(palette.border)
                .child(
                    ActionButton::new(button_id)
                        .label(title)
                        .disabled(busy)
                        .on_click(cx.listener(move |view, _, window, cx| {
                            view.perform(action.clone(), window, cx)
                        })),
                )
                .child(detail)
        };
        match &self.page {
            Some(page) if page.len() == 0 => {
                let key = if self.mode == LibraryMode::Saved {
                    "noSavedPositions"
                } else {
                    "noMatches"
                };
                rows = rows.child(label(key));
            }
            Some(LibraryPage::Matches(page)) => {
                for (index, item) in page.items.iter().enumerate() {
                    let detail = I18n::format(
                        locale,
                        "decisionReview",
                        "matchDetails",
                        &[
                            ("white", Param::from(item.white.as_str())),
                            ("black", Param::from(item.black.as_str())),
                            ("count", Param::from(i64::from(item.position_count))),
                        ],
                    );
                    rows = rows.child(row(
                        format!("library-match-{index}"),
                        item.filename.clone(),
                        detail,
                        Operation::OpenMatch(item.id),
                        cx,
                    ));
                }
            }
            Some(LibraryPage::Saved(page)) => {
                for (index, item) in page.items.iter().enumerate() {
                    let (kind, number) = match item.checker_ply {
                        Some(ply) => (label("ply"), ply),
                        None => (label("cubeAction"), item.source_event),
                    };
                    let title = format!(
                        "{} · {} {} · {kind} {number} · {}",
                        item.filename,
                        label("game"),
                        item.game_no,
                        item.notation
                    );
                    rows = rows.child(row(
                        format!("saved-position-{index}"),
                        title,
                        format!("{} / {}", item.players[0], item.players[1]),
                        Operation::Event(item.event_id),
                        cx,
                    ));
                }
            }
            None => {}
        }
        content.child(rows).child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    ActionButton::new("library-previous-page")
                        .label(label("previousPage"))
                        .disabled(busy || page_index == 1)
                        .on_click(cx.listener(|view, _, w, cx| {
                            let mut cursors = view.library.cursors.clone();
                            cursors.pop();
                            view.library_page(cursors, w, cx);
                        })),
                )
                .child(I18n::format(
                    locale,
                    "decisionReview",
                    "page",
                    &[("page", Param::from(page_index as i64))],
                ))
                .child(
                    ActionButton::new("library-next-page")
                        .label(label("nextPage"))
                        .disabled(busy || next.is_none())
                        .on_click(cx.listener(move |view, _, w, cx| {
                            if let Some(next) = next {
                                let mut cursors = view.library.cursors.clone();
                                cursors.push(Some(next));
                                view.library_page(cursors, w, cx);
                            }
                        })),
                ),
        )
    }
}

#[derive(Default)]
pub(super) struct FolderImport {
    pub(super) imported: usize,
    pub(super) duplicates: usize,
    pub(super) skipped: usize,
    pub(super) failures: Vec<String>,
}

pub(super) async fn import_folder(db: &DecisionLibrary, path: PathBuf) -> Result<FolderImport> {
    let batch = tokio::task::spawn_blocking(move || {
        ensure!(path.is_dir(), "Choose a folder");
        Ok::<_, anyhow::Error>(collect_dropped_match_files(&[path]))
    })
    .await??;
    let mut report = FolderImport {
        skipped: batch.skipped_unsupported,
        ..Default::default()
    };
    for file in batch.accepted {
        if !file
            .path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("xg"))
        {
            report.skipped += 1;
            continue;
        }
        match db.import_file(file.path).await {
            Ok((_, true)) => report.duplicates += 1,
            Ok((_, false)) => {
                report.imported += 1;
                tracing::info!(imported = report.imported, "Folder match committed");
            }
            Err(error) => report
                .failures
                .push(format!("{} — {error:#}", file.display_name)),
        }
    }
    Ok(report)
}
