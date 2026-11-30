//! Modal dialogs for Match Library CRUD, metadata editing, batch operations
//! (Copy, Move, Tags, Delete, native Export), and Bulk Match Analysis.

use crate::i18n::{current_locale, format_domain_error};
use crate::theme::{NeonTheme, NeonTypographyExt};
use crate::tokio_bridge::TokioBridge;
use crate::ui::action_button::{ActionButton, ActionButtonVariant};
use crate::ui::banners::{BannerKind, StatusBanner};
use crate::ui::destination_picker::{
    Destination, MAX_ONE_CLICK_DESTINATIONS, destination_radios, destination_select,
};
use crate::ui::engine_choices::{
    EnginePurpose, analysis_engine, depth_radios, engine_radios, supported_depth_or_first,
};
use crate::ui::icons::{ActionIconName, action_icon};
use crate::ui::modal::{
    ModalBusyLock, ModalConfig, ModalSize, open_library_dialog, open_modal_dialog,
};
use crate::workspaces::library::LibraryWorkspace;
use crate::workspaces::library::state::{
    BatchMatch, accepts_library_matches, clone_database_match, database_display_name, parse_tag_csv,
};
use chrono::NaiveDate;
use gpui_kit::{
    App, AppContext, Context, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement,
    Render, SharedString, StatefulInteractiveElement, Styled, TestSupportExt, Window,
    base::StyledExt,
    component::WindowExt,
    component::input::{Input, InputState},
    component::radio::{Radio, RadioGroup},
    div,
    prelude::FluentBuilder,
    px, uniform_list,
};
use neondojo::api::{MatchAnalysisEngine, MatchAnalysisRequest};
use neondojo::databases::{
    Database, DatabaseMatch, DatabaseWrite, ExportFormat, LibraryAction, METADATA_RESULT_STATES,
    MetadataWrite, export_basename,
};
use neondojo::facade::BackendFacade;
use neondojo::settings::EngineInfo;
use neondojo_i18n::{I18n, Param};
use std::path::PathBuf;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum BatchDialogKind {
    Copy,
    Move,
    Tags,
    Export,
    Delete,
}

// ── 1. Create / Edit Database Modal ──────────────────────────────────────────

struct DatabaseFormView {
    workspace: Entity<LibraryWorkspace>,
    facade: BackendFacade,
    editing: Option<Database>,
    name_input: Entity<InputState>,
    desc_input: Entity<InputState>,
    busy: ModalBusyLock,
    error: Option<SharedString>,
}

impl DatabaseFormView {
    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_busy_cx(cx) {
            return;
        }
        let name = if let Some(db) = &self.editing
            && db.is_system
        {
            db.name.clone()
        } else {
            self.name_input.read(cx).value().trim().to_string()
        };
        if name.is_empty() {
            self.error = Some("Database name is required.".into());
            cx.notify();
            return;
        }
        let description = self.desc_input.read(cx).value().trim().to_string();
        let facade = self.facade.clone();
        let editing = self.editing.clone();
        let workspace = self.workspace.clone();
        let busy = self.busy.clone();
        busy.set_busy_cx(true, cx);
        self.error = None;
        cx.notify();

        let locale = current_locale(cx);
        let task = TokioBridge::write(cx, move || async move {
            match editing {
                Some(db) => {
                    facade
                        .rename_database(
                            db.id,
                            DatabaseWrite {
                                name,
                                description,
                                version: Some(db.version),
                            },
                        )
                        .await
                }
                None => {
                    facade
                        .create_database(DatabaseWrite {
                            name,
                            description,
                            version: None,
                        })
                        .await
                }
            }
        });

        let window_handle = window.window_handle();
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |view, cx| {
                view.busy.set_busy_cx(false, cx);
                match result {
                    Ok(Ok(db)) => {
                        let new_id = db.id;
                        workspace.update(cx, |ws, cx| {
                            ws.selected_database_id = Some(new_id);
                            ws.on_library_mutation_completed(cx);
                        });
                        let _ = window_handle.update(cx, |_, window, cx| {
                            window.close_dialog(cx);
                        });
                    }
                    Ok(Err(err)) => {
                        view.error = Some(SharedString::from(format_domain_error(locale, &err)));
                        cx.notify();
                    }
                    Err(join_err) => {
                        view.error = Some(SharedString::from(join_err.to_string()));
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }
}

impl Render for DatabaseFormView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = NeonTheme::current_palette(cx);
        let locale = current_locale(cx);
        let is_system = self.editing.as_ref().is_some_and(|d| d.is_system);
        let busy = self.busy.is_busy_cx(cx);
        let ent = cx.entity();

        div()
            .id("library-database-form-modal")
            .test_support()
            .v_flex()
            .gap(px(12.0))
            .when_some(self.error.clone(), |el, err| {
                el.child(
                    StatusBanner::new("library-db-form-error", BannerKind::Error, err).palette(p),
                )
            })
            .child(
                div()
                    .v_flex()
                    .gap(px(4.0))
                    .child(
                        div()
                            .text_label()
                            .text_color(p.muted)
                            .child(I18n::t(locale, "library", "name")),
                    )
                    .child(if is_system {
                        let display = self
                            .editing
                            .as_ref()
                            .map(|d| database_display_name(d, locale))
                            .unwrap_or_default();
                        div()
                            .px(px(10.0))
                            .py(px(7.0))
                            .rounded(px(6.0))
                            .border_1()
                            .border_color(p.border)
                            .bg(p.surface_alt)
                            .text_body()
                            .text_color(p.muted)
                            .child(display)
                    } else {
                        div().child(Input::new(&self.name_input).id("library-db-name-input"))
                    }),
            )
            .child(
                div()
                    .v_flex()
                    .gap(px(4.0))
                    .child(div().text_label().text_color(p.muted).child(I18n::t(
                        locale,
                        "library",
                        "description",
                    )))
                    .child(Input::new(&self.desc_input).id("library-db-desc-input")),
            )
            .child(
                div()
                    .h_flex()
                    .justify_end()
                    .gap(px(8.0))
                    .pt(px(8.0))
                    .border_t_1()
                    .border_color(p.border)
                    .child(
                        ActionButton::new("library-db-form-cancel")
                            .label(I18n::t(locale, "library", "cancel"))
                            .disabled(busy)
                            .palette(p)
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child({
                        let ent = ent.clone();
                        ActionButton::new("library-db-form-save")
                            .icon(ActionIconName::Save)
                            .label(I18n::t(locale, "library", "save"))
                            .primary()
                            .disabled(busy)
                            .palette(p)
                            .on_click(move |_, window, cx| {
                                ent.update(cx, |v, cx| v.submit(window, cx));
                            })
                    }),
            )
    }
}

// ── 2. Delete / Empty Database Confirmation Modal ────────────────────────────

struct ConfirmDatabaseView {
    workspace: Entity<LibraryWorkspace>,
    facade: BackendFacade,
    database: Database,
    busy: ModalBusyLock,
    error: Option<SharedString>,
}

impl ConfirmDatabaseView {
    fn confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_busy_cx(cx) {
            return;
        }
        let facade = self.facade.clone();
        let db = self.database.clone();
        let workspace = self.workspace.clone();
        let locale = current_locale(cx);
        self.busy.set_busy_cx(true, cx);
        self.error = None;
        cx.notify();

        let task = TokioBridge::write(cx, move || async move {
            if db.is_system {
                facade.empty_database(db.id, db.version).await
            } else {
                facade.delete_database(db.id, db.version, true).await
            }
        });

        let window_handle = window.window_handle();
        let deleted_user_db = !self.database.is_system;
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |view, cx| {
                view.busy.set_busy_cx(false, cx);
                match result {
                    Ok(Ok(())) => {
                        workspace.update(cx, |ws, cx| {
                            if deleted_user_db {
                                ws.selected_database_id = None;
                            }
                            ws.selection.clear();
                            ws.on_library_mutation_completed(cx);
                        });
                        let _ = window_handle.update(cx, |_, window, cx| {
                            window.close_dialog(cx);
                        });
                    }
                    Ok(Err(err)) => {
                        view.error = Some(SharedString::from(format_domain_error(locale, &err)));
                        cx.notify();
                    }
                    Err(join_err) => {
                        view.error = Some(SharedString::from(join_err.to_string()));
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }
}

impl Render for ConfirmDatabaseView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = NeonTheme::current_palette(cx);
        let locale = current_locale(cx);
        let busy = self.busy.is_busy_cx(cx);
        let warning_key = if self.database.is_system {
            "clearDatabaseWarning"
        } else {
            "databaseWarning"
        };
        let warning_text = I18n::format(
            locale,
            "library",
            warning_key,
            &[("count", Param::from(self.database.match_count))],
        );
        let action_label = if self.database.is_system {
            I18n::t(locale, "library", "clearDatabase")
        } else {
            I18n::t(locale, "library", "deleteDatabase")
        };
        let ent = cx.entity();

        div()
            .id("library-confirm-db-modal")
            .test_support()
            .v_flex()
            .gap(px(12.0))
            .when_some(self.error.clone(), |el, err| {
                el.child(
                    StatusBanner::new("library-confirm-db-error", BannerKind::Error, err)
                        .palette(p),
                )
            })
            .child(div().text_body().text_color(p.text).child(format!(
                "{}: {}",
                database_display_name(&self.database, locale),
                warning_text
            )))
            .child(
                div()
                    .h_flex()
                    .justify_end()
                    .gap(px(8.0))
                    .pt(px(8.0))
                    .border_t_1()
                    .border_color(p.border)
                    .child(
                        ActionButton::new("library-confirm-db-cancel")
                            .label(I18n::t(locale, "library", "cancel"))
                            .disabled(busy)
                            .palette(p)
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        ActionButton::new("library-confirm-db-confirm")
                            .icon(ActionIconName::Delete)
                            .label(action_label)
                            .variant(ActionButtonVariant::DangerSolid)
                            .disabled(busy)
                            .palette(p)
                            .on_click(move |_, window, cx| {
                                ent.update(cx, |v, cx| v.confirm(window, cx));
                            }),
                    ),
            )
    }
}

// ── 3. Edit Match Metadata Modal ─────────────────────────────────────────────

struct EditMatchMetadataView {
    workspace: Entity<LibraryWorkspace>,
    facade: BackendFacade,
    target: DatabaseMatch,
    display_name: Entity<InputState>,
    played_on: Entity<InputState>,
    tournament: Entity<InputState>,
    round: Entity<InputState>,
    place: Entity<InputState>,
    white_score: Entity<InputState>,
    black_score: Entity<InputState>,
    result_state: String,
    busy: ModalBusyLock,
    error: Option<SharedString>,
}

impl EditMatchMetadataView {
    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_busy_cx(cx) {
            return;
        }
        let played_raw = self.played_on.read(cx).value().trim().to_string();
        let played_on = if played_raw.is_empty() {
            None
        } else {
            match NaiveDate::parse_from_str(&played_raw, "%Y-%m-%d") {
                Ok(d) => Some(d),
                Err(_) => {
                    self.error = Some("Date must use YYYY-MM-DD format.".into());
                    cx.notify();
                    return;
                }
            }
        };
        let parse_opt_score = |inp: &Entity<InputState>, cx: &App| -> Result<Option<i32>, String> {
            let s = inp.read(cx).value().trim().to_string();
            if s.is_empty() {
                Ok(None)
            } else {
                s.parse::<i32>()
                    .map(Some)
                    .map_err(|_| "Scores must be whole numbers.".to_string())
            }
        };
        let white_score = match parse_opt_score(&self.white_score, cx) {
            Ok(v) => v,
            Err(e) => {
                self.error = Some(SharedString::from(e));
                cx.notify();
                return;
            }
        };
        let black_score = match parse_opt_score(&self.black_score, cx) {
            Ok(v) => v,
            Err(e) => {
                self.error = Some(SharedString::from(e));
                cx.notify();
                return;
            }
        };

        let non_empty = |inp: &Entity<InputState>, cx: &App| {
            let s = inp.read(cx).value().trim().to_string();
            if s.is_empty() { None } else { Some(s) }
        };

        let payload = MetadataWrite {
            version: self.target.version,
            display_name: self.display_name.read(cx).value().trim().to_string(),
            played_on,
            tournament: non_empty(&self.tournament, cx),
            round: non_empty(&self.round, cx),
            place: non_empty(&self.place, cx),
            result_state: self.result_state.clone(),
            white_score,
            black_score,
        };

        let facade = self.facade.clone();
        let match_id = self.target.id;
        let workspace = self.workspace.clone();
        let locale = current_locale(cx);
        self.busy.set_busy_cx(true, cx);
        self.error = None;
        cx.notify();

        let task = TokioBridge::write(cx, move || async move {
            facade.update_match_metadata(match_id, payload).await
        });

        let window_handle = window.window_handle();
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |view, cx| {
                view.busy.set_busy_cx(false, cx);
                match result {
                    Ok(Ok(_updated)) => {
                        workspace.update(cx, |ws, cx| ws.on_library_mutation_completed(cx));
                        let _ = window_handle.update(cx, |_, window, cx| {
                            window.close_dialog(cx);
                        });
                    }
                    Ok(Err(err)) => {
                        view.error = Some(SharedString::from(format_domain_error(locale, &err)));
                        cx.notify();
                    }
                    Err(join_err) => {
                        view.error = Some(SharedString::from(join_err.to_string()));
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }
}

impl Render for EditMatchMetadataView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = NeonTheme::current_palette(cx);
        let locale = current_locale(cx);
        let busy = self.busy.is_busy_cx(cx);
        let ent = cx.entity();

        let field = |label: &str, id: &'static str, input: &Entity<InputState>| {
            div()
                .v_flex()
                .gap(px(4.0))
                .child(
                    div()
                        .text_meta()
                        .text_color(p.muted)
                        .child(label.to_string()),
                )
                .child(Input::new(input).id(id))
        };

        let state_row = RadioGroup::horizontal("library-edit-result-group")
            .flex_none()
            .selected_index(
                METADATA_RESULT_STATES
                    .iter()
                    .position(|&value| value == self.result_state),
            )
            .children(METADATA_RESULT_STATES.map(|key| I18n::t(locale, "library", key)))
            .disabled(busy)
            .on_change(cx.listener(move |view, &index: &usize, _, cx| {
                view.result_state = METADATA_RESULT_STATES[index].to_owned();
                cx.notify();
            }));

        div()
            .id("library-edit-match-modal")
            .test_support()
            .v_flex()
            .gap(px(10.0))
            .when_some(self.error.clone(), |el, err| {
                el.child(
                    StatusBanner::new("library-edit-match-error", BannerKind::Error, err)
                        .palette(p),
                )
            })
            .child(field(
                I18n::t(locale, "library", "matchName"),
                "library-meta-name",
                &self.display_name,
            ))
            .child(
                div()
                    .h_flex()
                    .gap(px(8.0))
                    .child(div().flex_1().child(field(
                        I18n::t(locale, "library", "played"),
                        "library-meta-date",
                        &self.played_on,
                    )))
                    .child(div().flex_1().child(field(
                        I18n::t(locale, "library", "tournament"),
                        "library-meta-tournament",
                        &self.tournament,
                    ))),
            )
            .child(
                div()
                    .h_flex()
                    .gap(px(8.0))
                    .child(div().flex_1().child(field(
                        I18n::t(locale, "library", "round"),
                        "library-meta-round",
                        &self.round,
                    )))
                    .child(div().flex_1().child(field(
                        I18n::t(locale, "library", "place"),
                        "library-meta-place",
                        &self.place,
                    ))),
            )
            .child(
                div()
                    .v_flex()
                    .gap(px(4.0))
                    .child(
                        div()
                            .text_meta()
                            .text_color(p.muted)
                            .child(I18n::t(locale, "library", "result")),
                    )
                    .child(state_row),
            )
            .child(
                div()
                    .h_flex()
                    .gap(px(8.0))
                    .child(div().flex_1().child(field(
                        I18n::t(locale, "library", "white"),
                        "library-meta-white-score",
                        &self.white_score,
                    )))
                    .child(div().flex_1().child(field(
                        I18n::t(locale, "library", "black"),
                        "library-meta-black-score",
                        &self.black_score,
                    ))),
            )
            .child(
                div()
                    .h_flex()
                    .justify_end()
                    .gap(px(8.0))
                    .pt(px(8.0))
                    .border_t_1()
                    .border_color(p.border)
                    .child(
                        ActionButton::new("library-edit-match-cancel")
                            .label(I18n::t(locale, "library", "cancel"))
                            .disabled(busy)
                            .palette(p)
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        ActionButton::new("library-edit-match-save")
                            .icon(ActionIconName::Save)
                            .label(I18n::t(locale, "library", "save"))
                            .primary()
                            .disabled(busy)
                            .palette(p)
                            .on_click(move |_, window, cx| {
                                ent.update(cx, |v, cx| v.submit(window, cx));
                            }),
                    ),
            )
    }
}

// ── 4. Batch Action Modal (Copy / Move / Tags / Export / Delete) ─────────────

struct BatchActionModalView {
    workspace: Entity<LibraryWorkspace>,
    facade: BackendFacade,
    kind: BatchDialogKind,
    matches: Vec<BatchMatch>,
    source_database_id: Option<Uuid>,
    target_databases: Vec<Database>,
    selected_target_db: Option<Uuid>,
    add_tags_input: Entity<InputState>,
    remove_tags_input: Entity<InputState>,
    export_format: ExportFormat,
    busy: ModalBusyLock,
    error: Option<SharedString>,
}

pub(super) fn suggested_export_name(matches: &[BatchMatch], format: ExportFormat) -> String {
    match (matches, format) {
        ([m], ExportFormat::Original) => export_basename(&m.filename),
        ([_], ExportFormat::Sgf) => "match.sgf".into(),
        ([_], ExportFormat::Xg) => "match.xg".into(),
        _ => "neondojo-matches.zip".into(),
    }
}

impl BatchActionModalView {
    fn execute(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_busy_cx(cx) {
            return;
        }
        let locale = current_locale(cx);

        if self.kind == BatchDialogKind::Export {
            self.execute_export(window, cx);
            return;
        }

        let action_name = match self.kind {
            BatchDialogKind::Copy => "copy",
            BatchDialogKind::Move => "move",
            BatchDialogKind::Tags => "tags",
            BatchDialogKind::Delete => "delete",
            BatchDialogKind::Export => return,
        };

        if matches!(self.kind, BatchDialogKind::Copy | BatchDialogKind::Move)
            && self.selected_target_db.is_none()
        {
            self.error = Some("Select a target database.".into());
            cx.notify();
            return;
        }

        let add_tags = if self.kind == BatchDialogKind::Tags {
            parse_tag_csv(&self.add_tags_input.read(cx).value())
        } else {
            Vec::new()
        };
        let remove_tags = if self.kind == BatchDialogKind::Tags {
            parse_tag_csv(&self.remove_tags_input.read(cx).value())
        } else {
            Vec::new()
        };
        if self.kind == BatchDialogKind::Tags && add_tags.is_empty() && remove_tags.is_empty() {
            self.error = Some("Enter at least one tag to add or remove.".into());
            cx.notify();
            return;
        }

        let action = LibraryAction {
            action: action_name.to_string(),
            match_ids: self.matches.iter().map(|m| m.id).collect(),
            database_id: self.source_database_id,
            target_database_id: self.selected_target_db,
            add_tags,
            remove_tags,
        };
        let facade = self.facade.clone();
        let workspace = self.workspace.clone();
        self.busy.set_busy_cx(true, cx);
        self.error = None;
        cx.notify();

        let task = TokioBridge::write(cx, move || async move {
            facade.apply_library_action(action).await
        });

        let window_handle = window.window_handle();
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |view, cx| {
                view.busy.set_busy_cx(false, cx);
                match result {
                    Ok(Ok(response)) => {
                        workspace.update(cx, |ws, cx| {
                            ws.apply_batch_action_response(&response, cx);
                        });
                        let _ = window_handle.update(cx, |_, window, cx| {
                            window.close_dialog(cx);
                        });
                    }
                    Ok(Err(err)) => {
                        view.error = Some(SharedString::from(format_domain_error(locale, &err)));
                        cx.notify();
                    }
                    Err(join_err) => {
                        view.error = Some(SharedString::from(join_err.to_string()));
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    fn execute_export(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let locale = current_locale(cx);
        let default_dir = dirs::download_dir()
            .or_else(dirs::desktop_dir)
            .or_else(dirs::home_dir)
            .unwrap_or_else(|| PathBuf::from("."));
        let suggested = suggested_export_name(&self.matches, self.export_format);
        let rx = cx.prompt_for_new_path(&default_dir, Some(&suggested));
        let facade = self.facade.clone();
        let match_ids = self.matches.iter().map(|m| m.id).collect();
        let format = self.export_format;
        let workspace = self.workspace.clone();
        let window_handle = window.window_handle();

        self.busy.set_busy_cx(true, cx);
        self.error = None;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let picked = rx.await;
            let dest = match picked {
                Ok(Ok(Some(path))) => path,
                Ok(Ok(None)) => {
                    let _ = this.update(cx, |view, cx| {
                        view.busy.set_busy_cx(false, cx);
                        cx.notify();
                    });
                    return;
                }
                Ok(Err(err)) => {
                    let _ = this.update(cx, |view, cx| {
                        view.busy.set_busy_cx(false, cx);
                        view.error = Some(SharedString::from(err.to_string()));
                        cx.notify();
                    });
                    return;
                }
                Err(_) => {
                    let _ = this.update(cx, |view, cx| {
                        view.busy.set_busy_cx(false, cx);
                        cx.notify();
                    });
                    return;
                }
            };

            let write_task = cx.update(|cx| {
                TokioBridge::write(cx, move || async move {
                    facade
                        .export_matches_to_path(match_ids, format, &dest)
                        .await
                })
            });
            let export_result = write_task.await;
            let _ = this.update(cx, |view, cx| {
                view.busy.set_busy_cx(false, cx);
                match export_result {
                    Ok(Ok(written_path)) => {
                        workspace.update(cx, |ws, cx| {
                            ws.last_batch_banner = Some(super::BatchResult::Export(written_path));
                            cx.notify();
                        });
                        let _ = window_handle.update(cx, |_, window, cx| {
                            window.close_dialog(cx);
                        });
                    }
                    Ok(Err(err)) => {
                        view.error = Some(SharedString::from(format_domain_error(locale, &err)));
                        cx.notify();
                    }
                    Err(join_err) => {
                        view.error = Some(SharedString::from(join_err.to_string()));
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }
}

impl Render for BatchActionModalView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = NeonTheme::current_palette(cx);
        let locale = current_locale(cx);
        let busy = self.busy.is_busy_cx(cx);
        let ent = cx.entity();
        let count = self.matches.len();

        let body: gpui_kit::AnyElement = match self.kind {
            BatchDialogKind::Copy | BatchDialogKind::Move => {
                let label = I18n::t(locale, "library", "target");
                let picker = if self.target_databases.len() > MAX_ONE_CLICK_DESTINATIONS {
                    destination_select(
                        "library-batch-destination-select",
                        self.target_databases
                            .iter()
                            .map(|db| Destination {
                                id: db.id,
                                name: database_display_name(db, locale).into(),
                            })
                            .collect(),
                        self.selected_target_db,
                        |view, id, _, _| view.selected_target_db = Some(id),
                        window,
                        cx,
                    )
                    .accessibility_label(label)
                    .disabled(busy)
                    .into_any_element()
                } else {
                    destination_radios(
                        "library-batch-destination-radios",
                        self.target_databases.iter().map(|db| {
                            let name = database_display_name(db, locale);
                            let icon = if db.is_system {
                                ActionIconName::SystemDatabase
                            } else {
                                ActionIconName::Database
                            };
                            let radio = Radio::new(SharedString::from(name.clone()))
                                .accessibility_label(name.clone())
                                .child(
                                    div()
                                        .h_flex()
                                        .items_center()
                                        .gap(px(4.))
                                        .child(action_icon(icon, 14., p.muted))
                                        .child(name),
                                );
                            (db.id, radio)
                        }),
                        self.selected_target_db,
                        |view, id, _, _| view.selected_target_db = Some(id),
                        cx,
                    )
                    .disabled(busy)
                    .into_any_element()
                };
                div()
                    .v_flex()
                    .gap(px(8.0))
                    .child(div().text_label().text_color(p.muted).child(label))
                    .child(picker)
                    .when(self.kind == BatchDialogKind::Copy, |el| {
                        el.child(
                            div()
                                .text_meta()
                                .text_color(p.muted)
                                .child(I18n::t(locale, "library", "copyHelp")),
                        )
                    })
                    .into_any_element()
            }
            BatchDialogKind::Tags => div()
                .v_flex()
                .gap(px(10.0))
                .child(
                    div()
                        .v_flex()
                        .gap(px(4.0))
                        .child(
                            div()
                                .text_label()
                                .text_color(p.muted)
                                .child(I18n::t(locale, "library", "addTags")),
                        )
                        .child(Input::new(&self.add_tags_input).id("library-batch-add-tags")),
                )
                .child(
                    div()
                        .v_flex()
                        .gap(px(4.0))
                        .child(div().text_label().text_color(p.muted).child(I18n::t(
                            locale,
                            "library",
                            "removeTags",
                        )))
                        .child(Input::new(&self.remove_tags_input).id("library-batch-remove-tags")),
                )
                .into_any_element(),
            BatchDialogKind::Export => {
                let formats = [
                    (
                        ExportFormat::Original,
                        I18n::t(locale, "library", "original"),
                    ),
                    (ExportFormat::Sgf, "SGF"),
                    (ExportFormat::Xg, "XG"),
                ];
                let format_group = RadioGroup::horizontal("library-export-format-group")
                    .flex_none()
                    .children(formats.map(|(_, label)| label))
                    .selected_index(
                        formats
                            .iter()
                            .position(|(format, _)| *format == self.export_format),
                    )
                    .disabled(busy)
                    .on_change(cx.listener(move |view, index: &usize, _, cx| {
                        view.export_format = formats[*index].0;
                        cx.notify();
                    }));
                div()
                    .v_flex()
                    .gap(px(8.0))
                    .child(div().text_label().text_color(p.muted).child(I18n::t(
                        locale,
                        "library",
                        "exportFormat",
                    )))
                    .child(format_group)
                    .child(div().text_meta().text_color(p.muted).child(I18n::t(
                        locale,
                        "library",
                        "exportHelp",
                    )))
                    .into_any_element()
            }
            BatchDialogKind::Delete => {
                const VIRTUALIZE_DELETE_THRESHOLD: usize = 25;
                let delete_rows: Vec<(Uuid, SharedString, String)> = self
                    .matches
                    .iter()
                    .map(|m| (m.id, m.filename.clone(), m.details(locale)))
                    .collect();
                let delete_count = delete_rows.len();
                let list_el = if delete_count > VIRTUALIZE_DELETE_THRESHOLD {
                    let delete_rows = std::sync::Arc::new(delete_rows);
                    let list_height = px((delete_count as f32 * 44.0).clamp(44.0, 240.0));
                    uniform_list(
                        "library-delete-match-list",
                        delete_count,
                        move |range, _window, _cx| {
                            let mut out = Vec::with_capacity(range.len());
                            for idx in range {
                                let Some((id, filename, details)) = delete_rows.get(idx) else {
                                    continue;
                                };
                                out.push(
                                    div()
                                        .id(SharedString::from(format!(
                                            "library-delete-match-{id}"
                                        )))
                                        .test_support()
                                        .w_full()
                                        .v_flex()
                                        .flex_none()
                                        .py(px(5.0))
                                        .border_b_1()
                                        .border_color(p.border)
                                        .child(
                                            div()
                                                .text_label()
                                                .text_color(p.text)
                                                .truncate()
                                                .child(filename.clone()),
                                        )
                                        .child(
                                            div()
                                                .text_meta()
                                                .text_color(p.muted)
                                                .truncate()
                                                .child(details.clone()),
                                        ),
                                );
                            }
                            out
                        },
                    )
                    .w_full()
                    .h(list_height)
                    .into_any_element()
                } else {
                    div()
                        .id("library-delete-match-list")
                        .test_support()
                        .v_flex()
                        .max_h(px(240.0))
                        .overflow_y_scroll()
                        .children(delete_rows.into_iter().map(|(id, filename, details)| {
                            div()
                                .id(SharedString::from(format!("library-delete-match-{id}")))
                                .test_support()
                                .v_flex()
                                .flex_none()
                                .py(px(5.0))
                                .border_b_1()
                                .border_color(p.border)
                                .child(
                                    div()
                                        .text_label()
                                        .text_color(p.text)
                                        .truncate()
                                        .child(filename),
                                )
                                .child(
                                    div()
                                        .text_meta()
                                        .text_color(p.muted)
                                        .truncate()
                                        .child(details),
                                )
                        }))
                        .into_any_element()
                };
                div()
                    .v_flex()
                    .gap(px(8.0))
                    .child(div().text_body().text_color(p.text).child(I18n::format(
                        locale,
                        "library",
                        "deleteWarning",
                        &[("count", Param::from(count as i64))],
                    )))
                    .child(list_el)
                    .into_any_element()
            }
        };

        let confirm_label = match self.kind {
            BatchDialogKind::Copy => I18n::t(locale, "library", "copy"),
            BatchDialogKind::Move => I18n::t(locale, "library", "move"),
            BatchDialogKind::Tags => I18n::t(locale, "library", "save"),
            BatchDialogKind::Export => I18n::t(locale, "library", "export"),
            BatchDialogKind::Delete => I18n::t(locale, "library", "delete"),
        };

        let confirm_btn = ActionButton::new("library-batch-modal-confirm")
            .label(confirm_label)
            .variant(if self.kind == BatchDialogKind::Delete {
                ActionButtonVariant::DangerSolid
            } else {
                ActionButtonVariant::Primary
            })
            .disabled(busy)
            .palette(p)
            .on_click(move |_, window, cx| {
                ent.update(cx, |v, cx| v.execute(window, cx));
            });

        div()
            .id("library-batch-action-modal")
            .test_support()
            .v_flex()
            .gap(px(12.0))
            .when_some(self.error.clone(), |el, err| {
                el.child(
                    StatusBanner::new("library-batch-modal-error", BannerKind::Error, err)
                        .palette(p),
                )
            })
            .child(body)
            .child(
                div()
                    .h_flex()
                    .justify_end()
                    .gap(px(8.0))
                    .pt(px(8.0))
                    .border_t_1()
                    .border_color(p.border)
                    .child(
                        ActionButton::new("library-batch-modal-cancel")
                            .label(I18n::t(locale, "library", "cancel"))
                            .disabled(busy)
                            .palette(p)
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(confirm_btn),
            )
    }
}

// ── 5. Bulk Match Analysis Modal ─────────────────────────────────────────────

struct BulkAnalysisModalView {
    workspace: Entity<LibraryWorkspace>,
    facade: BackendFacade,
    matches: Vec<DatabaseMatch>,
    unavailable_count: usize,
    engines: Vec<EngineInfo>,
    selected_engine: MatchAnalysisEngine,
    selected_plies: i32,
    accepted_count: usize,
    failures: Vec<(DatabaseMatch, String)>,
    busy: ModalBusyLock,
    loading_engines: bool,
    error: Option<SharedString>,
}

impl BulkAnalysisModalView {
    fn new(
        workspace: Entity<LibraryWorkspace>,
        facade: BackendFacade,
        matches: Vec<DatabaseMatch>,
        unavailable_count: usize,
        busy: ModalBusyLock,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut view = Self {
            workspace,
            facade,
            matches,
            unavailable_count,
            engines: Vec::new(),
            selected_engine: MatchAnalysisEngine::Gnubg,
            selected_plies: 3,
            accepted_count: 0,
            failures: Vec::new(),
            busy,
            loading_engines: true,
            error: None,
        };
        view.load_engine_defaults(cx);
        view
    }

    fn load_engine_defaults(&mut self, cx: &mut Context<Self>) {
        let facade = self.facade.clone();
        let task = TokioBridge::read(cx, move || async move {
            let engines = facade.list_engines().await?;
            let config = facade.get_configuration().await.ok();
            Ok::<_, neondojo::domain_error::DomainError>((engines, config))
        });

        let locale = current_locale(cx);
        cx.spawn(async move |this, cx| {
            let res = task.await;
            let _ = this.update(cx, |view, cx| {
                view.loading_engines = false;
                match res {
                    Ok(Ok((engines, cfg))) => {
                        if let Some(cfg) = cfg {
                            let defaults = &cfg.active_profile.configuration.analysis;
                            view.selected_engine = analysis_engine(&defaults.engine);
                            view.selected_plies = defaults.plies;
                        }
                        view.engines = engines;
                        view.clamp_depth_for_engine();
                        cx.notify();
                    }
                    Ok(Err(err)) => {
                        view.error = Some(SharedString::from(format_domain_error(locale, &err)));
                        cx.notify();
                    }
                    Err(err) => {
                        view.error = Some(SharedString::from(err.to_string()));
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    fn clamp_depth_for_engine(&mut self) {
        let depths = EnginePurpose::Analysis.supported_depths(&self.engines, self.selected_engine);
        if let Some(depth) = supported_depth_or_first(&depths, self.selected_plies) {
            self.selected_plies = depth;
        }
    }

    fn submit_targets(
        &mut self,
        targets: Vec<DatabaseMatch>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy.is_busy_cx(cx) || targets.is_empty() || self.loading_engines {
            return;
        }
        if !EnginePurpose::Analysis.engine_available(&self.engines, self.selected_engine) {
            self.error = Some("Selected analysis engine is unavailable.".into());
            cx.notify();
            return;
        }
        if !EnginePurpose::Analysis
            .supported_depths(&self.engines, self.selected_engine)
            .contains(&self.selected_plies)
        {
            return;
        }
        let facade = self.facade.clone();
        let engine = self.selected_engine;
        let plies = self.selected_plies;
        let workspace = self.workspace.clone();
        let locale = current_locale(cx);

        self.busy.set_busy_cx(true, cx);
        self.error = None;
        self.failures.clear();
        cx.notify();

        let task = TokioBridge::write(cx, move || async move {
            let mut jobs = Vec::new();
            let mut failed = Vec::new();
            for m in targets {
                let req = MatchAnalysisRequest {
                    game_no: None,
                    engine_id: Some(engine),
                    plies: Some(plies),
                };
                match facade.create_match_analysis(m.id, req).await {
                    Ok(job) => jobs.push((job, m.database_id)),
                    Err(err) => failed.push((m, format_domain_error(locale, &err))),
                }
            }
            (jobs, failed)
        });

        let window_handle = window.window_handle();
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |view, cx| {
                view.busy.set_busy_cx(false, cx);
                match result {
                    Ok((jobs, failed)) => {
                        if !jobs.is_empty() {
                            workspace.update(cx, |ws, cx| {
                                ws.track_bulk_analysis_jobs(&jobs, view.accepted_count > 0, cx);
                            });
                            view.accepted_count += jobs.len();
                        }
                        view.failures = failed;
                        if view.failures.is_empty() {
                            let _ = window_handle.update(cx, |_, window, cx| {
                                window.close_dialog(cx);
                            });
                        } else {
                            cx.notify();
                        }
                    }
                    Err(join_err) => {
                        view.error = Some(SharedString::from(join_err.to_string()));
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }
}

impl Render for BulkAnalysisModalView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = NeonTheme::current_palette(cx);
        let locale = current_locale(cx);
        let busy = self.busy.is_busy_cx(cx);
        let ent = cx.entity();
        let depths = EnginePurpose::Analysis.supported_depths(&self.engines, self.selected_engine);
        let can_submit = !busy
            && !self.loading_engines
            && EnginePurpose::Analysis.engine_available(&self.engines, self.selected_engine)
            && depths.contains(&self.selected_plies);
        let engine_group = engine_radios(
            "library-bulk-engine-group",
            EnginePurpose::Analysis,
            &self.engines,
            self.selected_engine,
            locale,
            cx.listener(|view, &engine, _, cx| {
                view.selected_engine = engine;
                view.clamp_depth_for_engine();
                cx.notify();
            }),
        )
        .disabled(busy);
        let depth_group = depth_radios(
            "library-bulk-depth-group",
            depths,
            self.selected_plies,
            cx.listener(|view, &depth, _, cx| {
                view.selected_plies = depth;
                cx.notify();
            }),
        )
        .disabled(busy);

        let matches_heading = I18n::format(
            locale,
            "library",
            "matchesToAnalyze",
            &[("count", Param::from(self.matches.len() as i64))],
        );

        let bulk_rows: Vec<(i64, String, String)> = self
            .matches
            .iter()
            .map(|m| (m.match_no, m.white.clone(), m.black.clone()))
            .collect();
        let bulk_count = bulk_rows.len();
        let bulk_rows = std::sync::Arc::new(bulk_rows);
        let bulk_list_height = px((bulk_count as f32 * 22.0).clamp(24.0, 140.0));
        let match_preview = div().id("library-bulk-match-list").v_flex().w_full().child(
            uniform_list(
                "library-bulk-match-virtual-list",
                bulk_count,
                move |range, _window, _cx| {
                    let mut out = Vec::with_capacity(range.len());
                    for idx in range {
                        let Some((match_no, white, black)) = bulk_rows.get(idx) else {
                            continue;
                        };
                        out.push(
                            div()
                                .w_full()
                                .pb(px(3.0))
                                .text_meta()
                                .text_color(p.text)
                                .truncate()
                                .child(format!("#{match_no} · {white} — {black}")),
                        );
                    }
                    out
                },
            )
            .w_full()
            .h(bulk_list_height),
        );

        div()
            .id("library-bulk-analysis-modal")
            .test_support()
            .v_flex()
            .gap(px(12.0))
            .when_some(self.error.clone(), |el, err| {
                el.child(StatusBanner::new("library-bulk-error", BannerKind::Error, err).palette(p))
            })
            .child(
                div()
                    .v_flex()
                    .gap(px(4.0))
                    .child(
                        div()
                            .text_label()
                            .text_color(p.muted)
                            .child(I18n::t(locale, "profile", "engine")),
                    )
                    .child(engine_group),
            )
            .child(
                div()
                    .v_flex()
                    .gap(px(4.0))
                    .child(div().text_label().text_color(p.muted).child(I18n::t(
                        locale,
                        "app",
                        "matchAnalysis.depth",
                    )))
                    .child(depth_group),
            )
            .child(
                div()
                    .v_flex()
                    .gap(px(4.0))
                    .child(
                        div()
                            .text_label()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.text)
                            .child(matches_heading),
                    )
                    .child(match_preview)
                    .when(self.unavailable_count > 0, |el| {
                        el.child(div().text_meta().text_color(p.muted).child(I18n::format(
                            locale,
                            "library",
                            "analysisUnavailable",
                            &[("count", Param::from(self.unavailable_count as i64))],
                        )))
                    }),
            )
            .when(self.accepted_count > 0, |el| {
                el.child(
                    StatusBanner::new(
                        "library-bulk-accepted",
                        BannerKind::Success,
                        I18n::format(
                            locale,
                            "library",
                            "analysisAccepted",
                            &[("count", Param::from(self.accepted_count as i64))],
                        ),
                    )
                    .palette(p),
                )
            })
            .when(!self.failures.is_empty(), |el| {
                let fail_rows: Vec<(i64, String, String, String)> = self
                    .failures
                    .iter()
                    .map(|(m, err)| (m.match_no, m.white.clone(), m.black.clone(), err.clone()))
                    .collect();
                let fail_count = fail_rows.len();
                let fail_rows = std::sync::Arc::new(fail_rows);
                let fail_height = px((fail_count as f32 * 22.0).clamp(24.0, 140.0));
                let fail_box = div()
                    .v_flex()
                    .w_full()
                    .p(px(8.0))
                    .rounded(px(6.0))
                    .bg(p.danger_bg)
                    .border_1()
                    .border_color(p.danger_border)
                    .child(
                        uniform_list(
                            "library-bulk-failures-virtual-list",
                            fail_count,
                            move |range, _window, _cx| {
                                let mut out = Vec::with_capacity(range.len());
                                for idx in range {
                                    let Some((match_no, white, black, err)) = fail_rows.get(idx)
                                    else {
                                        continue;
                                    };
                                    out.push(
                                        div()
                                            .w_full()
                                            .pb(px(4.0))
                                            .text_meta()
                                            .text_color(p.danger_text)
                                            .truncate()
                                            .child(format!(
                                                "#{match_no} ({white} — {black}): {err}"
                                            )),
                                    );
                                }
                                out
                            },
                        )
                        .w_full()
                        .h(fail_height),
                    );
                el.child(fail_box)
            })
            .child(
                div()
                    .h_flex()
                    .justify_end()
                    .gap(px(8.0))
                    .pt(px(8.0))
                    .border_t_1()
                    .border_color(p.border)
                    .child(
                        ActionButton::new("library-bulk-cancel")
                            .label(I18n::t(locale, "library", "close"))
                            .disabled(busy)
                            .palette(p)
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .when(!self.failures.is_empty(), |el| {
                        let ent_retry = ent.clone();
                        let failed_matches: Vec<DatabaseMatch> = self
                            .failures
                            .iter()
                            .map(|(m, _)| clone_database_match(m))
                            .collect();
                        el.child(
                            ActionButton::new("library-bulk-retry-failed")
                                .icon(ActionIconName::Refresh)
                                .label(I18n::t(locale, "library", "retryAnalysis"))
                                .primary()
                                .disabled(!can_submit)
                                .palette(p)
                                .on_click(move |_, window, cx| {
                                    let targets: Vec<_> =
                                        failed_matches.iter().map(clone_database_match).collect();
                                    ent_retry.update(cx, |v, cx| {
                                        v.submit_targets(targets, window, cx);
                                    });
                                }),
                        )
                    })
                    .when(self.failures.is_empty(), |el| {
                        let ent_start = ent.clone();
                        let all_matches: Vec<DatabaseMatch> =
                            self.matches.iter().map(clone_database_match).collect();
                        el.child(
                            ActionButton::new("library-bulk-start")
                                .icon(ActionIconName::Analysis)
                                .label(if busy {
                                    I18n::t(locale, "app", "matchAnalysis.submitting")
                                } else {
                                    I18n::t(locale, "library", "analyzeSelection")
                                })
                                .primary()
                                .disabled(!can_submit || all_matches.is_empty())
                                .palette(p)
                                .on_click(move |_, window, cx| {
                                    let targets: Vec<_> =
                                        all_matches.iter().map(clone_database_match).collect();
                                    ent_start.update(cx, |v, cx| {
                                        v.submit_targets(targets, window, cx);
                                    });
                                }),
                        )
                    }),
            )
    }
}

// ── Launchers on LibraryWorkspace ────────────────────────────────────────────

impl LibraryWorkspace {
    pub(super) fn open_database_form_modal(
        &mut self,
        editing: Option<Database>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(facade) = self.facade.clone() else {
            return;
        };
        let locale = current_locale(cx);
        let title = if editing.is_some() {
            I18n::t(locale, "library", "editDatabase")
        } else {
            I18n::t(locale, "library", "newDatabase")
        };
        let busy = ModalBusyLock::new_entity(false, cx);
        let initial_name = editing.as_ref().map(|d| d.name.clone()).unwrap_or_default();
        let initial_desc = editing
            .as_ref()
            .map(|d| d.description.clone())
            .unwrap_or_default();
        let workspace = cx.entity();

        let view = cx.new(|cx| {
            let name_input = cx.new(|cx| InputState::new(window, cx).default_value(initial_name));
            let desc_input = cx.new(|cx| InputState::new(window, cx).default_value(initial_desc));
            DatabaseFormView {
                workspace,
                facade,
                editing,
                name_input,
                desc_input,
                busy: busy.clone(),
                error: None,
            }
        });

        open_library_dialog(
            window,
            cx,
            title,
            busy,
            move |_, _| view.clone().into_any_element(),
            None::<fn(&mut Window, &mut App) -> gpui_kit::AnyElement>,
        );
    }

    pub(super) fn open_confirm_database_modal(
        &mut self,
        database: Database,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(facade) = self.facade.clone() else {
            return;
        };
        let locale = current_locale(cx);
        let title = if database.is_system {
            I18n::t(locale, "library", "clearDatabase")
        } else {
            I18n::t(locale, "library", "deleteDatabase")
        };
        let busy = ModalBusyLock::new_entity(false, cx);
        let workspace = cx.entity();

        let view = cx.new(|_| ConfirmDatabaseView {
            workspace,
            facade,
            database,
            busy: busy.clone(),
            error: None,
        });

        open_library_dialog(
            window,
            cx,
            title,
            busy,
            move |_, _| view.clone().into_any_element(),
            None::<fn(&mut Window, &mut App) -> gpui_kit::AnyElement>,
        );
    }

    pub(super) fn open_edit_match_modal(
        &mut self,
        target: DatabaseMatch,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(facade) = self.facade.clone() else {
            return;
        };
        let locale = current_locale(cx);
        let busy = ModalBusyLock::new_entity(false, cx);
        let workspace = cx.entity();

        let view = cx.new(|cx| {
            let display_name =
                cx.new(|cx| InputState::new(window, cx).default_value(target.display_name.clone()));
            let played_on = cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder("YYYY-MM-DD")
                    .default_value(
                        target
                            .played_on
                            .map(|d| d.format("%Y-%m-%d").to_string())
                            .unwrap_or_default(),
                    )
            });
            let tournament = cx.new(|cx| {
                InputState::new(window, cx)
                    .default_value(target.tournament.clone().unwrap_or_default())
            });
            let round = cx.new(|cx| {
                InputState::new(window, cx).default_value(target.round.clone().unwrap_or_default())
            });
            let place = cx.new(|cx| {
                InputState::new(window, cx).default_value(target.place.clone().unwrap_or_default())
            });
            let white_score = cx.new(|cx| {
                InputState::new(window, cx).default_value(
                    target
                        .white_score
                        .map(|s| s.to_string())
                        .unwrap_or_default(),
                )
            });
            let black_score = cx.new(|cx| {
                InputState::new(window, cx).default_value(
                    target
                        .black_score
                        .map(|s| s.to_string())
                        .unwrap_or_default(),
                )
            });
            let result_state = target.result_state.clone();
            EditMatchMetadataView {
                workspace,
                facade,
                target,
                display_name,
                played_on,
                tournament,
                round,
                place,
                white_score,
                black_score,
                result_state,
                busy: busy.clone(),
                error: None,
            }
        });

        let config = ModalConfig::new(I18n::t(locale, "library", "editMatch"))
            .size(ModalSize::Wide)
            .busy_lock(busy);
        open_modal_dialog(
            window,
            cx,
            config,
            move |_, _| view.clone().into_any_element(),
            None::<fn(&mut Window, &mut App) -> gpui_kit::AnyElement>,
            None,
        );
    }

    pub(super) fn open_batch_modal(
        &mut self,
        kind: BatchDialogKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(facade) = self.facade.clone() else {
            return;
        };
        if self.selection.is_empty() {
            return;
        }
        let locale = current_locale(cx);
        let title = match kind {
            BatchDialogKind::Copy => I18n::t(locale, "library", "copy"),
            BatchDialogKind::Move => I18n::t(locale, "library", "move"),
            BatchDialogKind::Tags => I18n::t(locale, "library", "tags"),
            BatchDialogKind::Export => I18n::t(locale, "library", "export"),
            BatchDialogKind::Delete => I18n::t(locale, "library", "delete"),
        };

        let target_databases: Vec<Database> = self
            .databases
            .iter()
            .filter(|d| accepts_library_matches(d.id))
            .cloned()
            .collect();
        let default_target = target_databases
            .iter()
            .find(|d| Some(d.id) != self.selected_database_id)
            .or_else(|| target_databases.first())
            .map(|d| d.id);

        let busy = ModalBusyLock::new_entity(false, cx);
        let workspace = cx.entity();
        let matches = self.selection.batch_matches(&self.databases, locale);
        let source_database_id = self.selected_database_id;

        let view = cx.new(|cx| {
            let add_tags_input = cx.new(|cx| InputState::new(window, cx));
            let remove_tags_input = cx.new(|cx| InputState::new(window, cx));
            BatchActionModalView {
                workspace,
                facade,
                kind,
                matches,
                source_database_id,
                target_databases,
                selected_target_db: default_target,
                add_tags_input,
                remove_tags_input,
                export_format: ExportFormat::Original,
                busy: busy.clone(),
                error: None,
            }
        });

        open_library_dialog(
            window,
            cx,
            title,
            busy,
            move |_, _| view.clone().into_any_element(),
            None::<fn(&mut Window, &mut App) -> gpui_kit::AnyElement>,
        );
    }

    pub(super) fn open_bulk_analysis_modal(
        &mut self,
        matches: Vec<DatabaseMatch>,
        unavailable_count: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(facade) = self.facade.clone() else {
            return;
        };
        let locale = current_locale(cx);
        let busy = ModalBusyLock::new_entity(false, cx);
        let workspace = cx.entity();

        let view = cx.new(|cx| {
            BulkAnalysisModalView::new(
                workspace,
                facade,
                matches,
                unavailable_count,
                busy.clone(),
                cx,
            )
        });

        let config = ModalConfig::new(I18n::t(locale, "library", "analyzeSelection"))
            .size(ModalSize::Standard)
            .busy_lock(busy);
        open_modal_dialog(
            window,
            cx,
            config,
            move |_, _| view.clone().into_any_element(),
            None::<fn(&mut Window, &mut App) -> gpui_kit::AnyElement>,
            None,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspaces::library::tests::open_library_for_batch_action;
    use gpui_kit::{
        Role,
        test::{TestQueryExt, TestWindowExt},
    };

    #[gpui_kit::test]
    fn bulk_analysis_radios_follow_the_selected_engines_reported_depths(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let (window, workspace) = open_library_for_batch_action(cx, vec![], Uuid::new_v4());
        let engine_info = |id: &str, name: &str, plies: Vec<i32>| EngineInfo {
            id: id.into(),
            name: name.into(),
            available: true,
            plies,
            version: None,
            fork: None,
            difficulty_presets: None,
            max_parallel_threads: None,
        };
        cx.update_window(window, |_, window, cx| {
            let facade = workspace.read(cx).facade.clone().unwrap();
            let matches = workspace
                .read(cx)
                .matches
                .iter()
                .map(clone_database_match)
                .collect();
            let modal = cx.new(|cx| BulkAnalysisModalView {
                workspace,
                facade,
                matches,
                unavailable_count: 0,
                engines: vec![
                    engine_info("gnubg", "GNUbg", vec![1, 2, 3, 4, 5]),
                    engine_info("bgsage", "NeonGammon", vec![2, 4]),
                ],
                selected_engine: MatchAnalysisEngine::Gnubg,
                selected_plies: 3,
                accepted_count: 0,
                failures: vec![],
                busy: ModalBusyLock::new_entity(false, cx),
                loading_engines: false,
                error: None,
            });
            let body = modal.clone();
            window.open_dialog(cx, move |dialog, _, _| dialog.child(body.clone()));
            window.render_frame(cx);

            let engines = "library-bulk-engine-group";
            let depths = "library-bulk-depth-group";
            let assert_radios =
                |window: &mut Window, group: &'static str, labels: &[&str], checked: usize| {
                    let radios = window.within(group).find_all_by_role(Role::RadioButton);
                    assert_eq!(radios.len(), labels.len());
                    for (index, (radio, label)) in radios.iter().zip(labels).enumerate() {
                        assert_eq!(radio.label(), Some(*label));
                        assert_eq!(radio.checked(), Some(index == checked));
                    }
                };
            let gnubg_depths = ["1-ply", "2-ply", "3-ply", "4-ply", "5-ply"];
            assert_radios(window, engines, &["GNUbg", "NeonGammon"], 0);
            assert_radios(window, depths, &gnubg_depths, 2);
            window.within(depths).click(4usize, cx);
            assert_eq!(modal.read(cx).selected_plies, 5);
            window.within(engines).click(1usize, cx);
            window.render_frame(cx);
            assert_radios(window, engines, &["GNUbg", "NeonGammon"], 1);
            assert_radios(window, depths, &["2-ply", "4-ply"], 0);
            assert_eq!(modal.read(cx).selected_plies, 2);
            window.within(depths).click(1usize, cx);
            assert_eq!(modal.read(cx).selected_plies, 4);
            window.within(engines).click(0usize, cx);
            window.render_frame(cx);
            assert_radios(window, depths, &gnubg_depths, 3);

            modal.update(cx, |view, cx| {
                view.engines[1].available = false;
                cx.notify();
            });
            window.render_frame(cx);
            assert_eq!(window.within(engines).find(1usize).disabled(), Some(true));
            window.within(engines).click(1usize, cx);
            assert_eq!(modal.read(cx).selected_engine, MatchAnalysisEngine::Gnubg);
            modal.update(cx, |view, cx| {
                view.busy.set_busy_cx(true, cx);
                cx.notify();
            });
            window.render_frame(cx);
            for radio in window.find_all_by_role(Role::RadioButton) {
                assert_eq!(radio.disabled(), Some(true));
            }
            modal.update(cx, |view, cx| {
                view.busy.set_busy_cx(false, cx);
                view.engines[0].plies.clear();
                cx.notify();
            });
            window.render_frame(cx);
            assert_eq!(window.find_all_by_role(Role::RadioButton).len(), 2);
            window.click("library-bulk-start", cx);
            assert!(!modal.read(cx).busy.is_busy_cx(cx));
        })
        .unwrap();
    }
}
