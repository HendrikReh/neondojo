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
use neondojo::decision_library::{DecisionLibrary, MatchPage};
use neondojo_i18n::{I18n, Param};
use std::path::PathBuf;

pub(super) struct LibraryView {
    pub(super) visible: bool,
    input: Entity<InputState>,
    pub(super) query: String,
    pub(super) cursors: Vec<Option<i64>>,
    pub(super) page: Option<MatchPage>,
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
        let next = self.page.as_ref().and_then(|page| page.next);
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
        if let Some(report) = &self.imported {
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
        if let Some(page) = &self.page {
            if page.items.is_empty() {
                rows = rows.child(label("noMatches"));
            }
            for (index, row) in page.items.iter().enumerate() {
                let id = row.id;
                rows = rows.child(
                    div()
                        .flex()
                        .flex_col()
                        .items_start()
                        .px_2()
                        .py_2()
                        .border_b_1()
                        .border_color(palette.border)
                        .child(
                            ActionButton::new(format!("library-match-{index}"))
                                .label(row.filename.clone())
                                .disabled(busy)
                                .on_click(cx.listener(move |view, _, w, cx| {
                                    view.perform(Operation::OpenMatch(id), w, cx)
                                })),
                        )
                        .child(I18n::format(
                            locale,
                            "decisionReview",
                            "matchDetails",
                            &[
                                ("white", Param::from(row.white.as_str())),
                                ("black", Param::from(row.black.as_str())),
                                ("count", Param::from(i64::from(row.position_count))),
                            ],
                        )),
                );
            }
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
