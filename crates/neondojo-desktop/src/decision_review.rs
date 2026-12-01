//! Native first-workflow view shared by the standalone library and its PostgreSQL baseline.
use crate::{
    app_context::DesktopAppContext,
    assets::NeonAssets,
    configure_app,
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
use gpui_kit::{
    App, AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement,
    PathPromptOptions, Render, StatefulInteractiveElement, Styled, TestSupportExt, TitlebarOptions,
    Window, WindowOptions,
    component::input::{InputEvent, Textarea, TextareaState},
    div, px,
};
use neondojo::decision_library::{Decision, DecisionLibrary};
use neondojo_board::{BoardPosition, BoardView, BoardViewMode};
use neondojo_i18n::{I18n, Locale, format_equity, format_percent};
use std::{path::PathBuf, sync::Arc, time::Instant};

gpui_kit::actions!(decision_review, [SaveDecisionNote]);

pub enum Storage {
    Sqlite(PathBuf),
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
            cx.quit();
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
    use crate::keybindings::{CloseWindow, ImportMatchFiles, Quit};
    use gpui_kit::{KeyBinding, Menu, MenuItem};
    let locale = current_locale(cx);
    let menu = |key| I18n::t(locale, "app", key);
    cx.bind_keys([KeyBinding::new("cmd-s", SaveDecisionNote, None)]);
    let editor_menu = crate::keybindings::standard_edit_items(locale);
    cx.set_menus([
        Menu {
            name: "NeonDojo".into(),
            items: vec![MenuItem::action(menu("menu.quit"), Quit)],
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
    let importer = review.clone();
    cx.on_action(move |_: &ImportMatchFiles, cx| {
        let _ = window.update(cx, |_, w, cx| {
            importer.update(cx, |view, cx| view.prompt(w, cx))
        });
    });
    cx.on_action(move |_: &SaveDecisionNote, cx| {
        let _ = window.update(cx, |_, w, cx| {
            review.update(cx, |view, cx| view.save(w, cx))
        });
    });
    Ok(window)
}

#[derive(Clone)]
enum Operation {
    Reopen,
    Import(PathBuf),
    Select(i32),
    Event(uuid::Uuid),
    Save(String),
}

struct Review {
    db: Option<Arc<DecisionLibrary>>,
    name: &'static str,
    decision: Option<Decision>,
    board: Entity<BoardView>,
    editor: Entity<TextareaState>,
    busy: bool,
    error: Option<String>,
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
            busy: true,
            error: None,
            decision: None,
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
        let current = self.decision.clone();
        let name = match op {
            Operation::Reopen => "reopen",
            Operation::Import(_) => "import",
            Operation::Select(_) | Operation::Event(_) => "select",
            Operation::Save(_) => "save",
        };
        let start = Instant::now();
        let work = TokioBridge::write(cx, move || async move {
            let result: Result<Option<Decision>> = match op {
                Operation::Reopen => db.reopen().await,
                Operation::Import(path) => db.import(path).await.map(Some),
                Operation::Select(n) => db
                    .decision(current.context("Select a match")?.played.match_uuid, n)
                    .await
                    .map(Some),
                Operation::Event(id) => db.event(id).await.map(Some),
                Operation::Save(text) => {
                    let mut d = current.context("Select a decision")?;
                    d.version = db.save(&d, text.clone()).await?;
                    d.comment = text;
                    Ok(Some(d))
                }
            };
            result
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = work.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |view, window, cx| {
                view.busy = false;
                match result {
                    Ok(decision) => {
                        if let Some(d) = &decision {
                            show_board(&view.board, d, cx);
                            view.editor.update(cx, |field, cx| {
                                field.set_value(d.comment.clone(), window, cx)
                            });
                            tracing::info!(
                                storage = view.name,
                                operation = name,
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
                        }
                        view.decision = decision;
                        cx.notify();
                    }
                    Err(e) => view.fail(e, cx),
                }
            });
        })
        .detach();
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

    fn prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy || self.db.is_none() || self.dirty(cx) {
            return;
        }
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = picker.await
                && let Some(path) = paths.into_iter().next()
            {
                let _ = this.update_in(cx, |view, window, cx| {
                    view.perform(Operation::Import(path), window, cx)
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
        let mut layout = div()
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
                            .on_click(cx.listener(|view, _, w, cx| view.prompt(w, cx))),
                    )
                    .child(self.name),
            );
        if let Some(d) = &self.decision {
            let p = &d.played;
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
                    p.notation
                ),
                None => format!(
                    "{} {}   ·   {} {}   ·   {} · {}",
                    label("game"),
                    p.game_no,
                    label("cubeAction"),
                    p.move_no,
                    d.players[usize::from(p.player == 1)],
                    p.notation
                ),
            };
            let ids = format!("GNUbg   {}:{}", p.position_id, p.gnubg_match_id);
            layout = layout
                .child(format!(
                    "{}   ·   {} / {}",
                    d.filename, d.players[0], d.players[1]
                ))
                .child(nav)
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
                .child(imported_analysis(d, locale))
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
                                    move |view, _, w, cx| view.perform(Operation::Event(id), w, cx)
                                })),
                        )
                        .child(format!("{} {}", label("revision"), d.version)),
                );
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
