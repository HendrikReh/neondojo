//! Native first-workflow view shared by the standalone library and its PostgreSQL baseline.
mod error_search;
mod library;
mod list;
mod metadata;
mod practice_history;
mod recovery;

pub use recovery::{BackupReviewTo, ImportReviewPath, RestoreReviewFrom};

use crate::{
    app_context::DesktopAppContext,
    assets::NeonAssets,
    configure_app,
    exit_guard::{self, ExitIntent},
    i18n::current_locale,
    local_state::LocalUiState,
    theme::NeonTheme,
    tokio_bridge::TokioBridge,
    ui::action_button::ActionButton,
    workspaces::analysis::{
        board_pane::{BoardPreviewState, sync_board_view},
        notes_cards::note_comment_input,
    },
};
use anyhow::{Context as _, Result};
use error_search::ErrorSearchView;
use gpui_kit::{
    App, AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement,
    PathPromptOptions, PromptButton, PromptLevel, Render, StatefulInteractiveElement, Styled,
    TestSupportExt, TitlebarOptions, Window, WindowOptions,
    component::input::{InputEvent, Textarea, TextareaState},
    div, px,
};
use library::{FolderImport, LibraryMode, LibraryPage, LibraryView, import_folder};
use list::DecisionList;
use neondojo::decision_library::{
    Decision, DecisionLibrary, ErrorSearchCursor, ErrorSearchPage, ImportedPracticeQuestion,
    PracticeHistoryDay, ReviewCursor, ReviewFilter, ReviewKind, ReviewPage, ReviewTarget,
};
use neondojo_board::{BoardPosition, BoardView, BoardViewMode};
use neondojo_i18n::{I18n, Locale, format_equity, format_percent};
use recovery::RecoveryStatus;
use std::{path::PathBuf, sync::Arc, time::Instant};

gpui_kit::actions!(decision_review, [SaveDecisionNote]);

pub enum Storage {
    Sqlite(PathBuf),
    #[cfg(test)]
    SqliteUnchecked(PathBuf),
    Postgres,
}

pub fn run(storage: Storage, source: Option<PathBuf>) {
    gpui_kit::application()
        .with_assets(NeonAssets)
        .run(move |cx| {
            initialize(
                cx,
                LocalUiState::load_or_default(&LocalUiState::default_path()),
            );
            open_window(storage, source, cx).expect("open decision review");
        });
}

pub fn initialize(cx: &mut App, state: LocalUiState) {
    gpui_kit::init(cx);
    TokioBridge::init(cx).expect("initialize desktop runtime");
    configure_app(state, false, cx);
    cx.on_window_closed(|cx, _| {
        if cx.windows().is_empty() {
            exit_guard::quit(cx);
        }
    })
    .detach();
}

pub fn open_window(
    storage: Storage,
    source: Option<PathBuf>,
    cx: &mut App,
) -> Result<gpui_kit::AnyWindowHandle> {
    let name = match storage {
        Storage::Sqlite(_) => "SQLite",
        #[cfg(test)]
        Storage::SqliteUnchecked(_) => "SQLite",
        Storage::Postgres => "PostgreSQL",
    };
    let options = WindowOptions {
        titlebar: Some(TitlebarOptions {
            title: Some(format!("NeonDojo · {name}").into()),
            ..Default::default()
        }),
        ..Default::default()
    };
    let (window, review) = gpui_kit::open_window(options, cx, move |window, cx| {
        cx.activate(true);
        cx.new(|cx| Review::new(storage, source, name, window, cx))
    })?;
    use crate::keybindings::{CloseWindow, ImportMatchFiles, OpenAbout, Quit};
    use gpui_kit::{KeyBinding, Menu, MenuItem, component::WindowExt};
    let locale = current_locale(cx);
    let menu = |key| I18n::t(locale, "app", key);
    cx.bind_keys([KeyBinding::new("cmd-s", SaveDecisionNote, None)]);
    let editor_menu = crate::keybindings::standard_edit_items(locale);
    cx.set_menus([
        Menu {
            name: "NeonDojo".into(),
            items: vec![
                MenuItem::action(menu("menu.about"), OpenAbout),
                MenuItem::separator(),
                MenuItem::action(menu("menu.quit"), Quit),
            ],
            disabled: false,
        },
        Menu {
            name: menu("menu.file").into(),
            items: vec![
                MenuItem::action(
                    I18n::t(locale, "decisionReview", "import"),
                    ImportMatchFiles,
                ),
                MenuItem::action(I18n::t(locale, "decisionReview", "save"), SaveDecisionNote),
                MenuItem::action(menu("menu.closeWindow"), CloseWindow),
            ],
            disabled: false,
        },
        Menu {
            name: menu("menu.edit").into(),
            items: editor_menu,
            disabled: false,
        },
    ]);
    recovery::register_actions(window, &review, cx);
    install_exit_guard(window, &review, cx)?;
    cx.on_action(move |_: &OpenAbout, cx| {
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, w, cx| {
                if !w.has_active_dialog(cx) {
                    crate::shell::open_about_modal_dialog(
                        &neondojo::api::version_info(),
                        false,
                        w,
                        cx,
                    );
                }
            });
        });
    });
    let importer = review.clone();
    cx.on_action(move |_: &ImportMatchFiles, cx| {
        let _ = window.update(cx, |_, w, cx| {
            importer.update(cx, |view, cx| view.prompt(false, w, cx))
        });
    });
    cx.on_action(move |_: &SaveDecisionNote, cx| {
        let _ = window.update(cx, |_, w, cx| {
            review.update(cx, |view, cx| view.save(w, cx))
        });
    });
    Ok(window)
}

/// Confirms quitting or closing the window, offering Save / Don't Save / Cancel
/// when a note edit is unsaved.
fn install_exit_guard(
    window: gpui_kit::AnyWindowHandle,
    review: &Entity<Review>,
    cx: &mut App,
) -> Result<()> {
    let review = review.downgrade();
    window.update(cx, |_, window, cx| {
        exit_guard::install(
            window,
            move |intent, window, cx| {
                review
                    .update(cx, |view, cx| view.can_exit(intent, window, cx))
                    .unwrap_or(true)
            },
            cx,
        );
    })
}

#[derive(Clone)]
enum Operation {
    Reopen,
    Import(PathBuf),
    OpenMatch(uuid::Uuid),
    DeleteMatch(uuid::Uuid),
    Browse(LibraryMode, String, Vec<Option<i64>>),
    ReviewList(ReviewFilter, Vec<Option<ReviewCursor>>),
    ErrorSearch(String, Option<ReviewKind>, Vec<Option<ErrorSearchCursor>>),
    OpenError(ReviewTarget),
    PracticeResults(Vec<ReviewTarget>),
    PracticeHistory,
    Select(i32),
    Event(uuid::Uuid),
    ReviewTarget(ReviewTarget),
    Save(String),
    SavePosition(bool),
}

enum Outcome {
    Decision(Option<Box<Decision>>),
    Matches {
        page: LibraryPage,
        query: String,
        cursors: Vec<Option<i64>>,
    },
    ReviewList(ReviewPage, ReviewFilter, Vec<Option<ReviewCursor>>),
    ErrorSearch(
        ErrorSearchPage,
        String,
        Option<ReviewKind>,
        Vec<Option<ErrorSearchCursor>>,
    ),
    Imported(FolderImport),
    PracticeResults(Vec<ImportedPracticeQuestion>, Arc<DecisionLibrary>),
    PracticeHistory(Vec<PracticeHistoryDay>),
    Deleted(uuid::Uuid),
}

struct Review {
    db: Option<Arc<DecisionLibrary>>,
    name: &'static str,
    decision: Option<Decision>,
    board: Entity<BoardView>,
    editor: Entity<TextareaState>,
    library: LibraryView,
    decisions: DecisionList,
    errors: ErrorSearchView,
    busy: bool,
    recovery: Option<RecoveryStatus>,
    error: Option<String>,
    /// An exit confirmation or Save / Don't Save prompt is open for this intent.
    exit_prompt_intent: Option<ExitIntent>,
    /// The user confirmed the pending exit; it may proceed without re-prompting.
    exit_confirmed: bool,
    /// Quit or close once the note has been saved.
    pending_exit: Option<ExitIntent>,
}

impl Review {
    fn new(
        storage: Storage,
        source: Option<PathBuf>,
        name: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let atlas = cx.global::<DesktopAppContext>().board_atlas.clone();
        let board = cx.new(|cx| {
            let mut board = BoardView::new("decision-review-board", atlas);
            crate::app_context::bind_localized_board_labels(&mut board, cx);
            board
        });
        let editor = note_comment_input(window, cx);
        cx.subscribe(&editor, |_, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        let start = Instant::now();
        let open = TokioBridge::write(cx, move || async move {
            match storage {
                Storage::Sqlite(path) => DecisionLibrary::sqlite(path).await,
                #[cfg(test)]
                Storage::SqliteUnchecked(path) => DecisionLibrary::sqlite_unchecked(path).await,
                Storage::Postgres => {
                    DecisionLibrary::postgres(
                        &std::env::var("DATABASE_URL")
                            .context("Set DATABASE_URL for PostgreSQL review")?,
                    )
                    .await
                }
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let opened = open.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |view, window, cx| {
                view.busy = false;
                match opened {
                    Ok(db) => {
                        tracing::info!(
                            storage = name,
                            operation = "open",
                            elapsed_us = start.elapsed().as_micros() as u64,
                            "decision review"
                        );
                        view.db = Some(Arc::new(db));
                        view.perform(
                            source.map_or(Operation::Reopen, Operation::Import),
                            window,
                            cx,
                        );
                    }
                    Err(e) => view.fail(e, cx),
                }
            });
        })
        .detach();
        Self {
            db: None,
            name,
            board,
            editor,
            library: LibraryView::new(window, cx),
            decisions: DecisionList::default(),
            errors: ErrorSearchView::new(window, cx),
            busy: true,
            recovery: None,
            error: None,
            decision: None,
            exit_prompt_intent: None,
            exit_confirmed: false,
            pending_exit: None,
        }
    }

    fn fail(&mut self, e: anyhow::Error, cx: &mut Context<Self>) {
        tracing::error!(error=%e, "decision review failed");
        self.error = Some(format!("{e:#}"));
        cx.notify();
    }

    fn perform(&mut self, op: Operation, window: &mut Window, cx: &mut Context<Self>) {
        let Some(db) = self.db.clone() else { return };
        if self.busy {
            return;
        }
        self.busy = true;
        self.error = None;
        let current_match = self.decision.as_ref().map(|d| d.played.match_uuid);
        let current = match op {
            Operation::Save(_) | Operation::SavePosition(_) => self.decision.clone(),
            _ => None,
        };
        let name = match op {
            Operation::Reopen => "reopen",
            Operation::Import(_) => "import",
            Operation::OpenMatch(_) => "match_open",
            Operation::DeleteMatch(_) => "match_delete",
            Operation::Browse(LibraryMode::Matches, ..) => "search",
            Operation::Browse(LibraryMode::Saved, ..) => "saved_search",
            Operation::ReviewList(..) => "decision_list",
            Operation::ErrorSearch(..) => "error_search",
            Operation::OpenError(_) => "error_open",
            Operation::PracticeResults(_) => "error_practice",
            Operation::PracticeHistory => "error_practice_history",
            Operation::Select(_) | Operation::Event(_) | Operation::ReviewTarget(_) => "select",
            Operation::Save(_) => "save",
            Operation::SavePosition(_) => "save_position",
        };
        let start = Instant::now();
        let work = TokioBridge::write(cx, move || async move {
            let decision = match op {
                Operation::Reopen => db.reopen().await?,
                Operation::Import(path) if tokio::fs::metadata(&path).await?.is_dir() => {
                    return Ok(Outcome::Imported(import_folder(&db, path).await?));
                }
                Operation::Import(path) => Some(db.import(path).await?),
                Operation::OpenMatch(id) => Some(db.decision(id, 0).await?),
                Operation::DeleteMatch(id) => {
                    db.delete_match(id).await?;
                    return Ok(Outcome::Deleted(id));
                }
                Operation::Browse(mode, query, cursors) => {
                    let cursor = cursors.last().copied().flatten();
                    let page = match mode {
                        LibraryMode::Matches => {
                            LibraryPage::Matches(db.matches(query.clone(), cursor).await?)
                        }
                        LibraryMode::Saved => {
                            LibraryPage::Saved(db.saved_positions(query.clone(), cursor).await?)
                        }
                    };
                    return Ok(Outcome::Matches {
                        page,
                        query,
                        cursors,
                    });
                }
                Operation::ReviewList(filter, cursors) => {
                    let id = current_match.context("Select a match")?;
                    let after = cursors.last().copied().flatten();
                    let page = db.review_page(id, filter, after).await?;
                    return Ok(Outcome::ReviewList(page, filter, cursors));
                }
                Operation::Select(n) => Some(
                    db.decision(current_match.context("Select a match")?, n)
                        .await?,
                ),
                Operation::Event(id) => Some(db.event(id).await?),
                Operation::ReviewTarget(target) | Operation::OpenError(target) => {
                    Some(db.open_review_target(target).await?)
                }
                Operation::PracticeResults(targets) => {
                    return Ok(Outcome::PracticeResults(
                        db.practice_page(targets).await?,
                        db,
                    ));
                }
                Operation::PracticeHistory => {
                    return Ok(Outcome::PracticeHistory(db.practice_history().await?));
                }
                Operation::ErrorSearch(player, kind, cursors) => {
                    let after = cursors.last().copied().flatten();
                    let page = db.search_errors(player.clone(), kind, after).await?;
                    return Ok(Outcome::ErrorSearch(page, player, kind, cursors));
                }
                Operation::Save(text) => {
                    let mut d = current.context("Select a decision")?;
                    d.version = db.save(&d, text.clone()).await?;
                    d.comment = text;
                    Some(d)
                }
                Operation::SavePosition(wanted) => {
                    let mut d = current.context("Select a decision")?;
                    db.set_saved(&d, wanted).await?;
                    d.saved = wanted;
                    Some(d)
                }
            };
            Ok::<_, anyhow::Error>(Outcome::Decision(decision.map(Box::new)))
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = work.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |view, window, cx| {
                view.busy = false;
                let failed = result.is_err();
                match result {
                    Ok(Outcome::Matches {
                        page,
                        query,
                        cursors,
                    }) => {
                        tracing::info!(
                            storage = view.name,
                            operation = name,
                            results = page.len(),
                            elapsed_us = start.elapsed().as_micros() as u64,
                            "decision review"
                        );
                        view.library.page = Some(page);
                        view.library.query = query;
                        view.library.cursors = cursors;
                        view.library.visible = true;
                        view.decisions.visible = false;
                        view.errors.visible = false;
                        cx.notify();
                    }
                    Ok(Outcome::ReviewList(page, filter, cursors)) => {
                        view.library.visible = false;
                        view.errors.visible = false;
                        view.decisions.show(page, filter, cursors);
                        cx.notify();
                    }
                    Ok(Outcome::ErrorSearch(page, player, kind, cursors)) => {
                        tracing::info!(
                            storage = view.name,
                            operation = name,
                            results = page.items.len(),
                            elapsed_us = start.elapsed().as_micros() as u64,
                            "decision review"
                        );
                        view.library.visible = false;
                        view.decisions.visible = false;
                        view.errors.show(player, kind, cursors, page);
                        cx.notify();
                    }
                    Ok(Outcome::PracticeResults(questions, db)) => {
                        if questions.is_empty() {
                            view.error = Some(
                                I18n::t(current_locale(cx), "recurring-mistakes", "noQuestions")
                                    .into(),
                            );
                        } else {
                            crate::workspaces::positions::open_imported_practice(
                                window, cx, questions, db,
                            );
                        }
                        cx.notify();
                    }
                    Ok(Outcome::PracticeHistory(days)) => {
                        practice_history::open(days, window, cx);
                        cx.notify();
                    }
                    Ok(Outcome::Imported(report)) => {
                        tracing::info!(
                            storage = view.name,
                            operation = "folder_import",
                            imported = report.imported,
                            duplicates = report.duplicates,
                            failed = report.failures.len(),
                            elapsed_us = start.elapsed().as_micros() as u64,
                            "decision review"
                        );
                        view.library.imported = Some(report);
                        view.library.mode = LibraryMode::Matches;
                        view.library.reset_input(window, cx);
                        view.library.page = None;
                        view.library.visible = true;
                        view.library_search(window, cx);
                    }
                    Ok(Outcome::Deleted(id)) => {
                        tracing::info!(
                            storage = view.name,
                            operation = name,
                            elapsed_us = start.elapsed().as_micros() as u64,
                            "decision review"
                        );
                        if view
                            .decision
                            .as_ref()
                            .is_some_and(|d| d.played.match_uuid == id)
                        {
                            view.decision = None;
                        }
                        view.decisions = DecisionList::default();
                        view.library.page = None;
                        view.library_page(vec![None], window, cx);
                    }
                    Ok(Outcome::Decision(decision)) => {
                        view.apply_decision(
                            decision.map(|decision| *decision),
                            name,
                            start,
                            window,
                            cx,
                        );
                    }
                    Err(e) => view.fail(e, cx),
                }
                view.continue_pending_exit(failed, window, cx);
            });
        })
        .detach();
        cx.notify();
    }

    /// Confirms quitting or closing the window, offering Save / Don't Save / Cancel
    /// when a note edit is unsaved.
    fn can_exit(
        &mut self,
        intent: ExitIntent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if let Some(open_intent) = self.exit_prompt_intent {
            if intent == ExitIntent::Quit && open_intent != ExitIntent::Quit {
                exit_guard::cancel_quit();
            }
            return false;
        }
        if self.exit_confirmed {
            return true;
        }
        if !self.dirty(cx) {
            self.confirm_exit(intent, window, cx);
            return false;
        }
        self.exit_prompt_intent = Some(intent);
        let locale = current_locale(cx);
        let text = |key| I18n::t(locale, "annotation", key);
        let title = text(match intent {
            ExitIntent::Quit => "exitQuitTitle",
            ExitIntent::CloseWindow => "exitCloseTitle",
        });
        let detail = I18n::format(
            locale,
            "annotation",
            "exitDetail",
            &[("count", 1i64.into())],
        );
        let choice = window.prompt(
            PromptLevel::Warning,
            title,
            Some(&detail),
            &[
                PromptButton::new(text("exitSave")),
                PromptButton::new(text("exitDiscard")),
                PromptButton::cancel(text("exitCancel")),
            ],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let choice = choice.await;
            let updated = this.update_in(cx, |view, window, cx| match choice {
                Ok(0) => {
                    view.pending_exit = Some(intent);
                    view.continue_pending_exit(false, window, cx);
                }
                Ok(1) => view.finish_exit(intent, window, cx),
                _ => view.cancel_exit(intent),
            });
            if updated.is_err() && intent == ExitIntent::Quit {
                exit_guard::cancel_quit();
            }
        })
        .detach();
        false
    }

    /// Saves the note for a confirmed exit, then quits or closes. A failed save
    /// keeps the window open with the error shown.
    fn continue_pending_exit(&mut self, failed: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(intent) = self.pending_exit else {
            return;
        };
        if !self.dirty(cx) {
            self.pending_exit = None;
            self.finish_exit(intent, window, cx);
        } else if failed || self.db.is_none() {
            self.pending_exit = None;
            self.cancel_exit(intent);
        } else if !self.busy {
            // Runs now, or after the operation in flight completes.
            self.save(window, cx);
        }
    }

    fn confirm_exit(&mut self, intent: ExitIntent, window: &mut Window, cx: &mut Context<Self>) {
        self.exit_prompt_intent = Some(intent);
        let confirmed = exit_guard::prompt_confirm(intent, 0, window, cx);
        cx.spawn_in(window, async move |this, cx| {
            let confirmed = confirmed.await;
            let updated = this.update_in(cx, |view, window, cx| {
                if confirmed {
                    view.finish_exit(intent, window, cx);
                } else {
                    view.cancel_exit(intent);
                }
            });
            if updated.is_err() && intent == ExitIntent::Quit {
                exit_guard::cancel_quit();
            }
        })
        .detach();
    }

    fn cancel_exit(&mut self, intent: ExitIntent) {
        self.exit_prompt_intent = None;
        if intent == ExitIntent::Quit {
            exit_guard::cancel_quit();
        }
    }

    fn finish_exit(&mut self, intent: ExitIntent, window: &mut Window, cx: &mut Context<Self>) {
        self.exit_prompt_intent = None;
        self.exit_confirmed = true;
        exit_guard::finish(intent, window, cx);
    }

    fn apply_decision(
        &mut self,
        decision: Option<Decision>,
        operation: &str,
        start: Instant,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(d) = &decision {
            if operation == "error_open" {
                self.errors.selected = Some(d.target);
            }
            show_board(&self.board, d, cx);
            self.editor.update(cx, |field, cx| {
                field.set_value(d.comment.clone(), window, cx)
            });
            tracing::info!(
                storage = self.name,
                operation,
                occurrence = %d.played.position_uuid.unwrap_or(d.played.id),
                ordinal = d.checker.as_ref().map(|p|p.ordinal),
                game = d.played.game_no,
                ply = d.checker.as_ref().map(|p|p.ply),
                kind = %d.played.kind,
                source_event = d.played.move_no,
                analysis_records = d.analysis.len(),
                version = d.version,
                note_chars = d.comment.chars().count(),
                elapsed_us = start.elapsed().as_micros() as u64,
                "decision review"
            );
        } else if matches!(operation, "restore" | "switch_previous") {
            tracing::info!(
                storage = self.name,
                operation,
                elapsed_us = start.elapsed().as_micros() as u64,
                "decision review"
            );
        }
        self.library.visible = false;
        self.decisions.visible = false;
        self.errors.visible = false;
        self.decision = decision;
        if self.decision.is_none() {
            self.show_library(LibraryMode::Matches, window, cx);
        }
        cx.notify();
    }

    fn dirty(&self, cx: &App) -> bool {
        self.decision
            .as_ref()
            .is_some_and(|d| d.comment != self.editor.read(cx).value().as_ref())
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.dirty(cx) {
            let text = self.editor.read(cx).value().to_string();
            self.perform(Operation::Save(text), window, cx);
        }
    }

    fn show_library(&mut self, mode: LibraryMode, window: &mut Window, cx: &mut Context<Self>) {
        if self.library.mode != mode {
            self.library.mode = mode;
            self.library.reset_input(window, cx);
            self.library.query.clear();
            self.library.cursors = vec![None];
            self.library.page = None;
        }
        self.library.visible = true;
        self.library_page(self.library.cursors.clone(), window, cx);
    }

    fn library_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.perform(
            Operation::Browse(self.library.mode, self.library.query_input(cx), vec![None]),
            window,
            cx,
        );
    }

    fn library_page(
        &mut self,
        cursors: Vec<Option<i64>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.perform(
            Operation::Browse(self.library.mode, self.library.query.clone(), cursors),
            window,
            cx,
        );
    }

    fn prompt(&mut self, folder: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy || self.db.is_none() || self.dirty(cx) {
            return;
        }
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: !folder,
            directories: folder,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = picker.await
                && let Some(path) = paths.into_iter().next()
            {
                let _ = this.update_in(cx, |view, window, cx| {
                    if !view.dirty(cx) {
                        view.perform(Operation::Import(path), window, cx);
                    }
                });
            }
        })
        .detach();
    }
}

fn show_board(board_view: &Entity<BoardView>, d: &Decision, cx: &mut App) {
    if let Some(position) = &d.checker {
        sync_board_view(
            board_view,
            Some(position),
            None,
            &BoardPreviewState::default(),
            [&d.players[0], &d.players[1]],
            cx,
        );
    } else {
        let m = &d.played;
        let mut board = [0; 26];
        for (point, count) in board.iter_mut().zip(&m.board) {
            *point = *count;
        }
        board_view.update(cx, |view, cx| {
            view.set_position(
                BoardPosition {
                    board,
                    player: u8::from(m.player == 1),
                    dice: vec![],
                    notation: String::new(),
                    gnubg_match_id: m.gnubg_match_id.clone(),
                },
                cx,
            );
            view.set_cube_offer_pending(
                m.notation.eq_ignore_ascii_case("take") || m.notation.eq_ignore_ascii_case("drop"),
                cx,
            );
            view.set_players(d.players[0].as_str(), d.players[1].as_str(), cx);
            view.set_preview(None, BoardViewMode::Before, cx);
        });
    }
}

fn imported_analysis(d: &Decision, locale: Locale) -> impl IntoElement {
    let source = |key| I18n::t(locale, "analysis-source", key);
    let mut lines = vec![format!(
        "{} · {} {}",
        source("imported"),
        source("decision"),
        d.played.move_no
    )];
    for record in &d.analysis {
        let kind = if record.kind == "cube" {
            source("cube")
        } else {
            source("checker")
        };
        let depth = record.depth.as_deref().unwrap_or(source("unknownDepth"));
        lines.push(format!(
            "{} · {} · {} · {}",
            record.engine, kind, record.method, depth
        ));
        for candidate in &record.candidates {
            let equity = candidate
                .equity
                .map(|v| format_equity(locale, v))
                .unwrap_or_else(|| "—".into());
            let mut line = format!(
                "{}. {} · {} {}",
                candidate.rank, candidate.notation, candidate.equity_kind, equity
            );
            if let Some(win) = candidate.probabilities["win"].as_f64() {
                line.push_str(&format!(
                    " · {} {}",
                    I18n::t(locale, "candidate", "gameWin"),
                    format_percent(locale, win, 1)
                ));
            }
            lines.push(line);
        }
        if let Some(cube) = &record.cube {
            let values: Vec<_> = [
                ("no_double", "noDouble"),
                ("double_take", "doubleTake"),
                ("double_pass", "doublePass"),
            ]
            .into_iter()
            .filter_map(|(key, label)| {
                cube[key]
                    .as_f64()
                    .map(|v| format!("{} {}", source(label), format_equity(locale, v)))
            })
            .collect();
            if !values.is_empty() {
                lines.push(format!(
                    "{} · {}",
                    cube["equity_kind"].as_str().unwrap_or("—"),
                    values.join(" · ")
                ));
                if cube["perspective"] == "doubler" {
                    lines.push(source("doublerPerspective").into());
                }
            }
        }
    }
    if d.analysis.is_empty() {
        lines.push(source("noSource").into());
    }
    div()
        .id("review-imported-analysis")
        .test_support()
        .role(gpui_kit::accesskit::Role::Group)
        .aria_label(lines.join("\n"))
        .max_h(px(125.))
        .overflow_y_scroll()
        .child(div().flex().flex_col().children(lines))
}

impl Render for Review {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = current_locale(cx);
        let label = |key| I18n::t(locale, "decisionReview", key);
        let palette = NeonTheme::current_palette(cx);
        let dirty = self.dirty(cx);
        let locked = self.busy || dirty;
        let standalone = matches!(self.db.as_deref(), Some(DecisionLibrary::Sqlite(_)));
        let mut layout = div()
            .on_action(|_: &crate::keybindings::CloseWindow, window, cx| {
                exit_guard::request_close(window.window_handle(), cx);
            })
            .size_full()
            .flex()
            .flex_col()
            .p_4()
            .gap_2()
            .bg(palette.bg)
            .text_color(palette.text)
            .child(
                div()
                    .flex()
                    .gap_2()
                    .items_center()
                    .child(
                        ActionButton::new("review-import")
                            .label(label("import"))
                            .disabled(locked || self.db.is_none())
                            .on_click(cx.listener(|view, _, w, cx| view.prompt(false, w, cx))),
                    )
                    .child(
                        ActionButton::new("review-import-folder")
                            .label(label("importFolder"))
                            .disabled(locked || self.db.is_none())
                            .on_click(cx.listener(|view, _, w, cx| view.prompt(true, w, cx))),
                    )
                    .child(
                        ActionButton::new("review-library")
                            .label(label("library"))
                            .disabled(
                                locked
                                    || self.db.is_none()
                                    || (self.library.visible
                                        && self.library.mode == LibraryMode::Matches),
                            )
                            .on_click(cx.listener(|view, _, w, cx| {
                                view.show_library(LibraryMode::Matches, w, cx)
                            })),
                    )
                    .children(standalone.then(|| {
                        ActionButton::new("review-saved-positions")
                            .label(label("savedPositions"))
                            .disabled(
                                locked
                                    || (self.library.visible
                                        && self.library.mode == LibraryMode::Saved),
                            )
                            .on_click(cx.listener(|view, _, w, cx| {
                                view.show_library(LibraryMode::Saved, w, cx)
                            }))
                    }))
                    .child(
                        ActionButton::new("review-error-search")
                            .label(label("errorSearch"))
                            .disabled(locked || self.db.is_none() || self.errors.visible)
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.open_error_search(window, cx)
                            })),
                    )
                    .child(
                        ActionButton::new("library-back")
                            .label(label("backToMatch"))
                            .disabled(self.busy || !self.library.visible || self.decision.is_none())
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.library.visible = false;
                                view.error = None;
                                cx.notify();
                            })),
                    )
                    .child(self.name),
            );
        layout = layout.child(self.recovery_controls(cx));
        if self.errors.visible {
            layout = layout.child(self.errors.render(
                self.busy,
                self.decision.is_some(),
                matches!(self.db.as_deref(), Some(DecisionLibrary::Sqlite(_))),
                cx,
            ));
        } else if self.library.visible {
            layout = layout.child(self.library.render(self.busy, standalone, cx));
        } else if self.decisions.visible
            && let Some(d) = &self.decision
        {
            layout = layout.child(self.decisions.render(&d.players, self.busy, cx));
        } else if let Some(d) = &self.decision {
            let p = &d.played;
            let before_roll = d.target.is_before_roll();
            let notation = if before_roll {
                I18n::t(locale, "analysis-source", "noDouble")
            } else {
                p.notation.as_str()
            };
            let ordinal = d.checker.as_ref().map(|position| position.ordinal);
            let mut nav = div().flex().gap_2();
            for (key, operation) in [
                (
                    "first",
                    (ordinal != Some(0)).then_some(Operation::Select(0)),
                ),
                (
                    "previous",
                    d.neighbors.previous_checker.map(Operation::Event),
                ),
                ("next", d.neighbors.next_checker.map(Operation::Event)),
                (
                    "last",
                    (ordinal != Some(d.count - 1)).then_some(Operation::Select(d.count - 1)),
                ),
                (
                    "previousCube",
                    d.neighbors.previous_cube.map(Operation::Event),
                ),
                ("nextCube", d.neighbors.next_cube.map(Operation::Event)),
            ] {
                nav = nav.child(
                    ActionButton::new(key)
                        .label(label(key))
                        .disabled(locked || operation.is_none())
                        .on_click(cx.listener(move |view, _, w, cx| {
                            if let Some(op) = operation.clone() {
                                view.perform(op, w, cx);
                            }
                        })),
                );
            }
            let title = match &d.checker {
                Some(checker) => format!(
                    "{} {}   ·   {} {}   ·   {} {}/{}   ·   {}",
                    label("game"),
                    p.game_no,
                    label("ply"),
                    checker.ply,
                    label("decision"),
                    checker.ordinal + 1,
                    d.count,
                    notation
                ),
                None => format!(
                    "{} {}   ·   {} {}   ·   {} · {}",
                    label("game"),
                    p.game_no,
                    label("cubeAction"),
                    p.move_no,
                    d.players[usize::from(p.player == 1)],
                    notation
                ),
            };
            let ids = format!("GNUbg   {}:{}", p.position_id, p.gnubg_match_id);
            layout = layout
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(format!(
                            "{}   ·   {} / {}",
                            d.filename, d.players[0], d.players[1]
                        ))
                        .children(d.source_available.then(|| {
                            ActionButton::new("review-edit-match")
                                .label(I18n::t(locale, "library", "editMatch"))
                                .disabled(self.busy)
                                .on_click(cx.listener(|view, _, window, cx| {
                                    view.edit_match_details(window, cx);
                                }))
                        }))
                        .children((standalone && d.source_available).then(|| {
                            ActionButton::new("review-decisions")
                                .label(I18n::t(locale, "review-statistics", "decisions"))
                                .disabled(locked)
                                .on_click(cx.listener(|view, _, window, cx| {
                                    view.open_decision_list(window, cx);
                                }))
                        }))
                        .children((!d.source_available).then(|| {
                            div()
                                .text_color(palette.muted)
                                .child(label("sourceDeleted"))
                        })),
                )
                .children(d.source_available.then_some(nav))
                .child(
                    div()
                        .id("review-decision")
                        .test_support()
                        .role(gpui_kit::accesskit::Role::Group)
                        .aria_label(title.clone())
                        .child(title),
                )
                .child(div().flex_1().min_h(px(100.)).child(self.board.clone()))
                .child(
                    div()
                        .id("review-gnubg")
                        .test_support()
                        .role(gpui_kit::accesskit::Role::Group)
                        .aria_label(ids.clone())
                        .child(ids),
                )
                .child(imported_analysis(d, locale));
            if !before_roll {
                layout = layout
                    .child(
                        Textarea::new(&self.editor)
                            .aria_label(label("note"))
                            .disabled(self.busy),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .items_center()
                            .child(
                                ActionButton::new("review-save")
                                    .label(label("save"))
                                    .disabled(self.busy || !dirty)
                                    .on_click(cx.listener(|view, _, w, cx| {
                                        view.save(w, cx);
                                    })),
                            )
                            .child(
                                ActionButton::new("review-reload")
                                    .label(label("reload"))
                                    .disabled(self.busy)
                                    .on_click(cx.listener({
                                        let id = p.id;
                                        move |view, _, w, cx| {
                                            view.perform(Operation::Event(id), w, cx)
                                        }
                                    })),
                            )
                            .children(standalone.then(|| {
                                let wanted = !d.saved;
                                ActionButton::new("review-save-position")
                                    .label(label(if wanted {
                                        "savePosition"
                                    } else {
                                        "removeSavedPosition"
                                    }))
                                    .disabled(locked)
                                    .on_click(cx.listener(move |view, _, w, cx| {
                                        view.perform(Operation::SavePosition(wanted), w, cx)
                                    }))
                            }))
                            .child(format!("{} {}", label("revision"), d.version)),
                    );
            }
        }
        if self.busy {
            layout = layout.child(label("working"));
        }
        if let Some(error) = &self.error {
            layout = layout.child(error.clone());
        }
        layout
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{TestAppContext, test::TestWindowExt};
    use std::time::Duration;

    fn fixture_xg_path() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../backend/tests/fixtures/xg-rollout.xg")
    }

    fn wait_idle(cx: &mut TestAppContext, view: &Entity<Review>) {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            cx.run_until_parked();
            let (busy, has_db, error) =
                view.read_with(cx, |v, _| (v.busy, v.db.is_some(), v.error.clone()));
            if !busy {
                assert!(error.is_none(), "decision review failed: {error:?}");
                assert!(has_db, "decision review became idle without opening SQLite");
                return;
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for live SQLite decision review operation (has_db={has_db}, error={error:?})"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[gpui_kit::test]
    async fn quit_saves_or_keeps_an_unsaved_decision_note(cx: &mut TestAppContext) {
        use crate::keybindings::{CloseWindow, Quit};

        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("review-exit.sqlite");
        cx.update(|cx| {
            cx.background_executor().allow_parking();
            initialize(cx, LocalUiState::default());
        });
        let (window, view) = cx.update(|cx| {
            let (window, view) =
                gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                    cx.new(|cx| {
                        Review::new(
                            Storage::SqliteUnchecked(db_path.clone()),
                            Some(fixture_xg_path()),
                            "SQLite",
                            window,
                            cx,
                        )
                    })
                })
                .unwrap();
            install_exit_guard(window, &view, cx).unwrap();
            (window, view)
        });
        wait_idle(cx, &view);

        let edit = |cx: &mut TestAppContext, text: &'static str| {
            cx.update_window(window, |_, window, cx| {
                let editor = view.read(cx).editor.clone();
                // Typing focuses the editor, so ⌘W reaches the review view.
                let focus = gpui_kit::Focusable::focus_handle(editor.read(cx), cx);
                window.focus(&focus, cx);
                editor.update(cx, |field, cx| field.set_value(text, window, cx));
                assert!(view.read(cx).dirty(cx));
            })
            .unwrap();
        };

        // Close Window asks; Cancel keeps the window and the edit.
        edit(cx, "Hold the anchor.");
        cx.dispatch_action(window, CloseWindow);
        cx.run_until_parked();
        let (title, _) = cx.pending_prompt().expect("close asks about the note");
        assert_eq!(title, "Save your notes before closing the window?");
        cx.simulate_prompt_answer("Cancel");
        cx.run_until_parked();
        assert_eq!(cx.update(|cx| cx.windows().len()), 1);
        assert!(view.read_with(cx, |v, cx| v.dirty(cx)));

        // Quit with Save stores the note before quitting.
        cx.dispatch_action(window, Quit);
        cx.run_until_parked();
        let (title, _) = cx.pending_prompt().expect("quit asks about the note");
        assert_eq!(title, "Save your notes before quitting?");
        cx.simulate_prompt_answer("Save");
        wait_idle(cx, &view);
        view.read_with(cx, |v, cx| {
            assert!(!v.dirty(cx));
            assert_eq!(v.decision.as_ref().unwrap().comment, "Hold the anchor.");
            assert!(v.exit_confirmed, "quit proceeds after saving");
        });
    }

    #[gpui_kit::test]
    async fn quit_and_close_confirm_without_unsaved_notes(cx: &mut TestAppContext) {
        use crate::keybindings::{CloseWindow, Quit};

        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("review-exit-confirm.sqlite");
        cx.update(|cx| {
            cx.background_executor().allow_parking();
            initialize(cx, LocalUiState::default());
        });
        let (window, view) = cx.update(|cx| {
            let (window, view) =
                gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                    cx.new(|cx| {
                        Review::new(
                            Storage::SqliteUnchecked(db_path.clone()),
                            Some(fixture_xg_path()),
                            "SQLite",
                            window,
                            cx,
                        )
                    })
                })
                .unwrap();
            install_exit_guard(window, &view, cx).unwrap();
            (window, view)
        });
        wait_idle(cx, &view);

        // Activate the window so ⌘W reaches the app-level CloseWindow handler even
        // when no editor is focused.
        cx.update_window(window, |_, window, _| window.activate_window())
            .unwrap();

        // Close Window asks to confirm; Cancel keeps the window open.
        cx.dispatch_action(window, CloseWindow);
        cx.run_until_parked();
        let (title, detail) = cx.pending_prompt().expect("close asks for confirmation");
        assert_eq!(title, "Close NeonDojo window?");
        assert_eq!(detail, "Are you sure you want to close this window?");
        cx.simulate_prompt_answer("Cancel");
        cx.run_until_parked();
        assert_eq!(cx.update(|cx| cx.windows().len()), 1);
        assert!(!view.read_with(cx, |v, _| v.exit_confirmed));

        // Quit asks to confirm; Quit NeonDojo confirms and proceeds.
        cx.dispatch_action(window, Quit);
        cx.run_until_parked();
        let (title, detail) = cx.pending_prompt().expect("quit asks for confirmation");
        assert_eq!(title, "Quit NeonDojo?");
        assert_eq!(detail, "Are you sure you want to quit NeonDojo?");
        cx.simulate_prompt_answer("Quit NeonDojo");
        cx.run_until_parked();
        assert!(view.read_with(cx, |v, _| v.exit_confirmed));
    }

    #[gpui_kit::test]
    async fn live_sqlite_decision_review_imports_navigates_saves_and_reopens(
        cx: &mut TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("review-smoke.sqlite");
        let xg_path = fixture_xg_path();
        assert!(
            xg_path.is_file(),
            "missing XG fixture at {}",
            xg_path.display()
        );

        cx.update(|cx| {
            cx.background_executor().allow_parking();
            initialize(cx, LocalUiState::default());
        });

        let (window, view) = cx.update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| {
                    Review::new(
                        Storage::SqliteUnchecked(db_path.clone()),
                        Some(xg_path.clone()),
                        "SQLite",
                        window,
                        cx,
                    )
                })
            })
            .unwrap()
        });

        wait_idle(cx, &view);

        let (first_pos_id, total_decisions) = cx
            .update_window(window, |_, window, cx| {
                window.render_frame(cx);
                let v = view.read(cx);
                assert!(v.error.is_none(), "unexpected error: {:?}", v.error);
                let d = v.decision.as_ref().expect("imported decision loaded");
                assert!(
                    d.count >= 2,
                    "expected multi-decision XG match, got {}",
                    d.count
                );
                assert_eq!(d.checker.as_ref().unwrap().ordinal, 0);
                assert!(
                    window
                        .find("review-decision")
                        .label()
                        .unwrap_or_default()
                        .contains(&format!("1/{}", d.count))
                );
                assert!(
                    window
                        .find("review-gnubg")
                        .label()
                        .unwrap_or_default()
                        .contains(&d.played.position_id)
                );
                let first_id = d.played.position_id.clone();
                let count = d.count;
                window.click("next", cx);
                (first_id, count)
            })
            .unwrap();

        wait_idle(cx, &view);

        let note = "Revisit second checker decision.";
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let v = view.read(cx);
            assert!(v.error.is_none(), "unexpected error: {:?}", v.error);
            let d = v.decision.as_ref().expect("second decision loaded");
            assert_eq!(d.checker.as_ref().unwrap().ordinal, 1);
            assert_ne!(d.played.position_id, first_pos_id);
            view.update(cx, |v, cx| {
                v.perform(Operation::Save(note.into()), window, cx);
            });
        })
        .unwrap();

        wait_idle(cx, &view);

        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let v = view.read(cx);
            assert!(v.error.is_none(), "unexpected error: {:?}", v.error);
            let d = v.decision.as_ref().unwrap();
            assert_eq!(d.comment, note);
            assert_eq!(d.version, 1);
            assert!(!d.saved);
            window.click("review-save-position", cx);
        })
        .unwrap();

        wait_idle(cx, &view);

        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let v = view.read(cx);
            assert!(v.error.is_none(), "unexpected error: {:?}", v.error);
            assert!(v.decision.as_ref().unwrap().saved);
            window.click("review-decisions", cx);
        })
        .unwrap();

        wait_idle(cx, &view);

        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let v = view.read(cx);
            assert!(v.error.is_none(), "unexpected error: {:?}", v.error);
            assert!(v.decisions.visible);
        })
        .unwrap();

        // Release the exclusive SQLite library lock before reopening in a fresh view.
        cx.update(|cx| {
            view.update(cx, |v, _| {
                v.db = None;
            });
        });

        // Reopen the same on-disk SQLite library in a fresh Review view without re-importing.
        let (reopen_window, reopened) = cx.update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| {
                    Review::new(
                        Storage::SqliteUnchecked(db_path.clone()),
                        None,
                        "SQLite",
                        window,
                        cx,
                    )
                })
            })
            .unwrap()
        });

        wait_idle(cx, &reopened);

        cx.update_window(reopen_window, |_, window, cx| {
            window.render_frame(cx);
            let v = reopened.read(cx);
            assert!(v.error.is_none(), "unexpected reopen error: {:?}", v.error);
            let d = v.decision.as_ref().expect("reopened decision from disk");
            assert_eq!(d.count, total_decisions);
            assert_eq!(d.checker.as_ref().unwrap().ordinal, 1);
            assert_eq!(d.comment, note);
            assert_eq!(d.version, 1);
            assert!(d.saved);
        })
        .unwrap();
    }

    #[gpui_kit::test]
    async fn standalone_about_menu_action_shows_copyright_modal(cx: &mut TestAppContext) {
        use crate::keybindings::OpenAbout;
        use crate::shell::{APP_COPYRIGHT, APP_LICENSE};
        use gpui_kit::{component::WindowExt, test::TestWindowExt};

        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("about.sqlite");
        let window = cx.update(|cx| {
            cx.background_executor().allow_parking();
            initialize(cx, LocalUiState::default());
            open_window(Storage::SqliteUnchecked(db_path), None, cx).unwrap()
        });
        cx.run_until_parked();

        cx.dispatch_action(window, OpenAbout);
        cx.run_until_parked();

        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.has_active_dialog(cx));
            assert!(window.find("about-modal-body").visible());
            assert!(window.find("about-modal-version").visible());
            assert_eq!(
                window.find("about-modal-tagline").label(),
                Some(I18n::t(Locale::En, "app", "about.tagline"))
            );
            assert!(window.find("about-modal-copyright").visible());
            assert_eq!(
                window.find("about-modal-copyright").label(),
                Some(APP_COPYRIGHT)
            );
            assert!(window.find("about-modal-license").visible());
            assert_eq!(
                window.find("about-modal-license").label(),
                Some(APP_LICENSE)
            );
            assert!(window.find("version-info-view").visible());
            assert!(window.find("version-open-github").visible());
            assert!(window.find("version-details-toggle").visible());
            assert!(window.try_find("version-check-gnubg").is_none());
            assert!(window.try_find("version-check-sage").is_none());
            assert!(window.try_find("version-copy-btn").is_none());
        })
        .unwrap();
    }
}
