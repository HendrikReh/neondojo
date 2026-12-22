//! Modal dialogs for Match Library CRUD and batch operations
//! (Copy, Move, Tags, Delete), and Bulk Match Analysis.

use crate::events::{ChangedMatches, WorkspaceEvent};
use crate::i18n::{current_locale, format_domain_error, format_facade_task_result};
use crate::theme::{NeonTheme, NeonTypographyExt};
use crate::tokio_bridge::TokioBridge;
use crate::ui::action_button::{ActionButton, ActionButtonVariant};
use crate::ui::banners::{BannerKind, StatusBanner};
use crate::ui::choice::Choice;
use crate::ui::destination_picker::{
    Destination, MAX_ONE_CLICK_DESTINATIONS, destination_radios, destination_select,
};
use crate::ui::engine_choices::{
    EnginePurpose, analysis_engine, depth_radios, engine_radios, supported_depth_or_first,
};
use crate::ui::icons::ActionIconName;
use crate::ui::modal::{
    ModalBusyLock, ModalConfig, ModalSize, dialog_card, dialog_footer_row, dialog_section_card,
    open_modal_dialog,
};
use crate::ui::tags::{TagEditor, new_tag_input, open_record_tags, render_tag_editor, tag_lines};
use crate::workspaces::library::LibraryWorkspace;
use crate::workspaces::library::state::{
    BatchMatch, accepts_library_matches, clone_database_match, database_display_name,
};
use gpui_kit::{
    App, AppContext, Context, Entity, FontWeight, InteractiveElement, IntoElement, KeyDownEvent,
    ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, TestSupportExt,
    Window,
    base::StyledExt,
    component::WindowExt,
    component::checkbox::Checkbox,
    component::input::{Input, InputState, TextareaState},
    component::progress::Progress,
    div,
    prelude::FluentBuilder,
    px, uniform_list,
};
use neondojo::annotations::{AnnotationKind, AnnotationTagStyle};
use neondojo::api::{MatchAnalysisEngine, MatchAnalysisRequest};
use neondojo::databases::{
    CreateLibraryFilter, Database, DatabaseMatch, DatabaseWrite, LibraryAction,
    LibraryFilterDefinition,
};
use neondojo::domain_error::DomainError;
use neondojo::facade::BackendFacade;
use neondojo::settings::EngineInfo;
use neondojo_i18n::{I18n, Param};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum BatchDialogKind {
    Copy,
    Move,
    Tags,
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
            self.error =
                Some(I18n::t(current_locale(cx), "library", "databaseNameRequired").into());
            cx.notify();
            return;
        }
        let description = self.desc_input.read(cx).value().trim().to_string();
        let facade = self.facade.clone();
        let editing = self.editing.clone();
        let workspace = self.workspace.clone();
        self.error = None;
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

        let is_create = self.editing.is_none();
        self.busy
            .run_task(
                task,
                window,
                cx,
                move |view: &mut Self, result, window, cx| match result {
                    Ok(db) => {
                        workspace.update(cx, |ws, cx| {
                            ws.selected_database_id = Some(db.id);
                            if is_create {
                                ws.page = 1;
                                ws.selection.clear();
                                ws.focused_row = None;
                                ws.selection_anchor = None;
                            }
                            ws.persist_library_prefs(cx);
                            ws.on_library_mutation_completed(ChangedMatches::None, cx);
                        });
                        window.close_dialog(cx);
                    }
                    Err(failure) => view.error = Some(failure.message),
                },
            )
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
                dialog_card(p)
                    .gap(px(10.0))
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
                                    .bg(p.surface)
                                    .text_body()
                                    .text_color(p.muted)
                                    .child(display)
                            } else {
                                div().child(
                                    Input::new(&self.name_input)
                                        .id("library-db-name-input")
                                        .disabled(busy),
                                )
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
                            .child(
                                Input::new(&self.desc_input)
                                    .id("library-db-desc-input")
                                    .disabled(busy),
                            ),
                    ),
            )
            .child(
                dialog_footer_row(p)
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
        self.error = None;

        let task = TokioBridge::write(cx, move || async move {
            if db.is_system {
                facade.empty_database(db.id, db.version).await
            } else {
                facade.delete_database(db.id, db.version, true).await
            }
        });

        let deleted_user_db = !self.database.is_system;
        self.busy
            .run_task(
                task,
                window,
                cx,
                move |view: &mut Self, result, window, cx| match result {
                    Ok(()) => {
                        workspace.update(cx, |ws, cx| {
                            if deleted_user_db {
                                ws.selected_database_id = None;
                            }
                            ws.page = 1;
                            ws.selection.clear();
                            ws.focused_row = None;
                            ws.selection_anchor = None;
                            ws.persist_library_prefs(cx);
                            ws.on_library_mutation_completed(ChangedMatches::Any, cx);
                        });
                        window.close_dialog(cx);
                    }
                    Err(failure) => view.error = Some(failure.message),
                },
            )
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
            .child(
                dialog_card(p)
                    .gap(px(4.0))
                    .child(
                        div()
                            .text_label()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.text)
                            .child(database_display_name(&self.database, locale)),
                    )
                    .child(div().text_body().text_color(p.muted).child(warning_text)),
            )
            .child(
                dialog_footer_row(p)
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

// ── 4. Batch Action Modal (Copy / Move / Tags / Delete) ─────────────

struct BatchActionModalView {
    workspace: Entity<LibraryWorkspace>,
    facade: BackendFacade,
    kind: BatchDialogKind,
    matches: Vec<BatchMatch>,
    source_database_id: Option<Uuid>,
    target_databases: Vec<Database>,
    selected_target_db: Option<Uuid>,
    tag_inputs: Option<[Entity<TextareaState>; 2]>,
    tag_styles: Option<Vec<AnnotationTagStyle>>,
    busy: ModalBusyLock,
    error: Option<SharedString>,
}

impl BatchActionModalView {
    fn execute(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_busy_cx(cx) {
            return;
        }

        let action_name = match self.kind {
            BatchDialogKind::Copy => "copy",
            BatchDialogKind::Move => "move",
            BatchDialogKind::Tags => "tags",
            BatchDialogKind::Delete => "delete",
        };

        if matches!(self.kind, BatchDialogKind::Copy | BatchDialogKind::Move)
            && self.selected_target_db.is_none()
        {
            self.error =
                Some(I18n::t(current_locale(cx), "library", "selectTargetDatabase").into());
            cx.notify();
            return;
        }

        let (add_tags, remove_tags) = self
            .tag_inputs
            .as_ref()
            .map(|[add, remove]| {
                (
                    tag_lines(&add.read(cx).value()),
                    tag_lines(&remove.read(cx).value()),
                )
            })
            .unwrap_or_default();
        if self.kind == BatchDialogKind::Tags && add_tags.is_empty() && remove_tags.is_empty() {
            self.error = Some(I18n::t(current_locale(cx), "library", "tagsRequired").into());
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
        self.error = None;

        let task = TokioBridge::write(cx, move || async move {
            facade.apply_library_action(action).await
        });

        self.busy
            .run_task(
                task,
                window,
                cx,
                move |view: &mut Self, result, window, cx| match result {
                    Ok(response) => {
                        workspace.update(cx, |ws, cx| {
                            ws.apply_batch_action_response(&response, cx);
                        });
                        window.close_dialog(cx);
                    }
                    Err(failure) => view.error = Some(failure.message),
                },
            )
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
                    .search_placeholder(I18n::t(locale, "recurring-mistakes", "searchDatabases"))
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
                            (db.id, Choice::new(name).icon(icon))
                        }),
                        self.selected_target_db,
                        |view, id, _, _| view.selected_target_db = Some(id),
                        cx,
                    )
                    .disabled(busy)
                    .into_any_element()
                };
                dialog_card(p)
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
            BatchDialogKind::Tags => {
                let form = self.tag_styles.as_ref().zip(self.tag_inputs.as_ref());
                if let Some((styles, [add, remove])) = form {
                    let mut row = div().h_flex().items_start().gap(px(12.0));
                    for (input, title_key, input_id, cloud_id) in [
                        (
                            add,
                            "addTags",
                            "library-batch-add-tags",
                            "library-batch-add-tags-cloud",
                        ),
                        (
                            remove,
                            "removeTags",
                            "library-batch-remove-tags",
                            "library-batch-remove-tags-cloud",
                        ),
                    ] {
                        row = row.child(
                            render_tag_editor(
                                TagEditor {
                                    title: I18n::t(locale, "library", title_key),
                                    input,
                                    input_id,
                                    cloud_id,
                                    styles,
                                    disabled: busy,
                                },
                                window,
                                cx,
                            )
                            .min_w_0()
                            .flex_1(),
                        );
                    }
                    row.into_any_element()
                } else {
                    div()
                        .text_body()
                        .text_color(p.muted)
                        .child(I18n::t(locale, "library", "loading"))
                        .into_any_element()
                }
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
                    .gap(px(10.0))
                    .child(div().text_body().text_color(p.text).child(I18n::format(
                        locale,
                        "library",
                        "deleteWarning",
                        &[("count", Param::from(count as i64))],
                    )))
                    .child(dialog_card(p).p(px(8.0)).child(list_el))
                    .into_any_element()
            }
        };

        let (confirm_label, confirm_icon) = match self.kind {
            BatchDialogKind::Copy => (I18n::t(locale, "library", "copy"), ActionIconName::Copy),
            BatchDialogKind::Move => (I18n::t(locale, "library", "move"), ActionIconName::Move),
            BatchDialogKind::Tags => (I18n::t(locale, "library", "save"), ActionIconName::Save),
            BatchDialogKind::Delete => {
                (I18n::t(locale, "library", "delete"), ActionIconName::Delete)
            }
        };

        let confirm_btn = ActionButton::new("library-batch-modal-confirm")
            .icon(confirm_icon)
            .label(confirm_label)
            .variant(if self.kind == BatchDialogKind::Delete {
                ActionButtonVariant::DangerSolid
            } else {
                ActionButtonVariant::Primary
            })
            .disabled(busy)
            .palette(p)
            .when(self.kind == BatchDialogKind::Tags, |button| {
                button.shortcut("Cmd+Enter")
            })
            .on_click(move |_, window, cx| {
                ent.update(cx, |v, cx| v.execute(window, cx));
            });

        div()
            .id("library-batch-action-modal")
            .test_support()
            .when(self.kind == BatchDialogKind::Tags, |el| {
                el.on_key_down(cx.listener(|view, event: &KeyDownEvent, window, cx| {
                    if event.keystroke.modifiers.platform && event.keystroke.key == "enter" {
                        cx.stop_propagation();
                        view.execute(window, cx);
                    }
                }))
            })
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
                dialog_footer_row(p)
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
    submitting: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    submitted: (usize, usize),
    accepted_count: usize,
    failures: Vec<(DatabaseMatch, String)>,
    open_on_complete: bool,
    watching_single_job: Option<(Uuid, Uuid)>,
    single_job_progress: i32,
    _watch_task: Option<gpui_kit::Task<()>>,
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
        let single_match = matches.len() == 1;
        let mut view = Self {
            workspace,
            facade,
            matches,
            unavailable_count,
            engines: Vec::new(),
            selected_engine: MatchAnalysisEngine::Gnubg,
            selected_plies: 3,
            submitting: None,
            submitted: (0, 0),
            accepted_count: 0,
            failures: Vec::new(),
            open_on_complete: single_match,
            watching_single_job: None,
            single_job_progress: 0,
            _watch_task: None,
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
            Ok::<_, DomainError>((engines, config))
        });

        let locale = current_locale(cx);
        cx.spawn(async move |this, cx| {
            let res = format_facade_task_result(locale, task.await);
            let _ = this.update(cx, |view, cx| {
                view.loading_engines = false;
                match res {
                    Ok((engines, cfg)) => {
                        if let Some(cfg) = cfg {
                            let defaults = &cfg.active_profile.configuration.analysis;
                            view.selected_engine = analysis_engine(&defaults.engine);
                            view.selected_plies = defaults.plies;
                        }
                        view.engines = engines;
                        view.clamp_depth_for_engine();
                    }
                    Err(message) => view.error = Some(message.into()),
                }
                cx.notify();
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
            self.error =
                Some(I18n::t(current_locale(cx), "library", "analysisEngineUnavailable").into());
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

        self.error = None;
        self.failures.clear();

        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        self.submitting = Some(stop.clone());
        self.submitted = (0, targets.len());
        let (progress, mut updates) = tokio::sync::watch::channel(0usize);
        cx.spawn(async move |this, cx| {
            while updates.changed().await.is_ok() {
                let n = *updates.borrow_and_update();
                if this
                    .update(cx, |view, cx| {
                        view.submitted.0 = n;
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        let labels: Vec<(Uuid, String)> = targets
            .iter()
            .map(|m| (m.id, format!("#{} · {} — {}", m.match_no, m.white, m.black)))
            .collect();
        let task = TokioBridge::write(cx, move || async move {
            let mut jobs = Vec::new();
            let mut failed = Vec::new();
            for (ix, m) in targets.into_iter().enumerate() {
                if stop.load(std::sync::atomic::Ordering::Relaxed) {
                    failed.push((m, I18n::t(locale, "library", "notSubmitted").to_owned()));
                    continue;
                }
                let req = MatchAnalysisRequest {
                    game_no: None,
                    engine_id: Some(engine),
                    plies: Some(plies),
                };
                match facade.create_match_analysis(m.id, req).await {
                    Ok(job) => jobs.push((job, m.database_id)),
                    Err(err) => failed.push((m, format_domain_error(locale, &err))),
                }
                let _ = progress.send(ix + 1);
            }
            Ok::<_, DomainError>((jobs, failed))
        });

        self.busy
            .run_task(
                task,
                window,
                cx,
                move |view: &mut Self, result, window, cx| {
                    view.submitting = None;
                    match result {
                        Ok((jobs, failed)) => {
                            if !jobs.is_empty() {
                                workspace.update(cx, |ws, cx| {
                                    for (mid, label) in &labels {
                                        ws.bulk_tracker.remember_match_label(*mid, label.clone());
                                    }
                                    ws.track_bulk_analysis_jobs(&jobs, view.accepted_count > 0, cx);
                                });
                                view.accepted_count += jobs.len();
                            }
                            view.failures = failed;
                            if view.failures.is_empty() {
                                if view.matches.len() == 1
                                    && view.open_on_complete
                                    && let Some((job, _)) = jobs.first()
                                    && let Some(match_id) = job.match_uuid
                                {
                                    view.watching_single_job = Some((job.id, match_id));
                                    view.single_job_progress = job.progress;
                                    let window = window.window_handle();
                                    view.start_watching_single_job(job.id, match_id, window, cx);
                                } else {
                                    window.close_dialog(cx);
                                }
                            }
                        }
                        Err(failure) => view.error = Some(failure.message),
                    }
                },
            )
            .detach();
    }

    fn start_watching_single_job(
        &mut self,
        job_id: Uuid,
        match_id: Uuid,
        window_handle: gpui_kit::AnyWindowHandle,
        cx: &mut Context<Self>,
    ) {
        let facade = self.facade.clone();
        let workspace = self.workspace.clone();
        self._watch_task = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(350))
                    .await;
                let facade_poll = facade.clone();
                let read_task = cx.update(|cx| {
                    TokioBridge::read(cx, move || async move {
                        facade_poll.library_bulk_job_statuses(&[job_id]).await
                    })
                });
                let res = read_task.await;
                let Ok(Ok(statuses)) = res else {
                    continue;
                };
                let Some(status) = statuses.into_iter().next() else {
                    break;
                };
                let done = match status.status.as_str() {
                    "completed" => {
                        workspace.update(cx, |_, cx| {
                            cx.emit(WorkspaceEvent::OpenMatchInAnalysis {
                                match_id,
                                game_no: None,
                                position_id: None,
                                decision_no: None,
                            });
                        });
                        let _ = window_handle.update(cx, |_, window, cx| {
                            window.close_dialog(cx);
                        });
                        true
                    }
                    "failed" | "missing" => {
                        let _ = this.update(cx, |view, cx| {
                            view.watching_single_job = None;
                            view.error =
                                Some(SharedString::from(status.error.unwrap_or_else(|| {
                                    I18n::t(current_locale(cx), "library", "failed").to_string()
                                })));
                            cx.notify();
                        });
                        true
                    }
                    _ => {
                        let alive = this
                            .update(cx, |view, cx| {
                                view.single_job_progress = status.progress;
                                cx.notify();
                            })
                            .is_ok();
                        !alive
                    }
                };
                if done {
                    break;
                }
            }
        }));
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
        .disabled(busy || self.loading_engines);
        let depth_group = depth_radios(
            "library-bulk-depth-group",
            locale,
            depths,
            self.selected_plies,
            cx.listener(|view, &depth, _, cx| {
                view.selected_plies = depth;
                cx.notify();
            }),
        )
        .disabled(busy || self.loading_engines);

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
                dialog_card(p)
                    .gap(px(10.0))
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
                    .when(
                        self.matches.len() == 1 && self.watching_single_job.is_none(),
                        |el| {
                            el.child(
                                Checkbox::new("library-bulk-open-on-complete")
                                    .label(I18n::t(locale, "library", "openMatchWhenFinished"))
                                    .checked(self.open_on_complete)
                                    .on_change(cx.listener(|view, &checked, _, cx| {
                                        view.open_on_complete = checked;
                                        cx.notify();
                                    })),
                            )
                        },
                    ),
            )
            .when(self.watching_single_job.is_some(), |el| {
                let pct = (self.single_job_progress as f32).clamp(0.0, 100.0);
                el.child(
                    dialog_card(p)
                        .gap(px(6.0))
                        .child(
                            div()
                                .text_label()
                                .text_color(p.accent)
                                .tabular_nums()
                                .child(format!(
                                    "{} · {}%",
                                    I18n::t(locale, "library", "running"),
                                    self.single_job_progress
                                )),
                        )
                        .child(
                            Progress::new("library-bulk-single-progress")
                                .value(pct)
                                .color(p.accent)
                                .w_full()
                                .h(px(6.0)),
                        ),
                )
            })
            .child(
                dialog_section_card(matches_heading, None, p)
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
            .when_some(self.submitting.clone(), |el, stop| {
                el.child(
                    ActionButton::new("library-stop-submission")
                        .palette(p)
                        .label(format!(
                            "{}/{} · {}",
                            self.submitted.0,
                            self.submitted.1,
                            I18n::t(locale, "library", "stopSubmitting")
                        ))
                        .on_click(move |_, _, _| {
                            stop.store(true, std::sync::atomic::Ordering::Relaxed)
                        }),
                )
            })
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
                dialog_footer_row(p)
                    .child(
                        ActionButton::new("library-bulk-cancel")
                            .label(if self.watching_single_job.is_some() {
                                I18n::t(locale, "library", "runInBackground")
                            } else {
                                I18n::t(locale, "library", "close")
                            })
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
                    .when(
                        self.failures.is_empty() && self.watching_single_job.is_none(),
                        |el| {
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
                        },
                    ),
            )
    }
}

// ── 6. Save Smart Collection (Library Filter) Modal ─────────────────────────

struct SaveLibraryFilterView {
    workspace: Entity<LibraryWorkspace>,
    facade: BackendFacade,
    definition: LibraryFilterDefinition,
    name_input: Entity<InputState>,
    busy: ModalBusyLock,
    error: Option<SharedString>,
}

impl SaveLibraryFilterView {
    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_busy_cx(cx) {
            return;
        }
        let name = self.name_input.read(cx).value().trim().to_string();
        if name.is_empty() {
            self.error =
                Some(I18n::t(current_locale(cx), "library", "smartCollectionNameRequired").into());
            cx.notify();
            return;
        }
        let facade = self.facade.clone();
        let definition = self.definition.clone();
        let workspace = self.workspace.clone();
        self.error = None;

        let task = TokioBridge::write(cx, move || async move {
            facade
                .save_library_filter(CreateLibraryFilter { name, definition })
                .await
        });

        self.busy
            .run_task(
                task,
                window,
                cx,
                move |view: &mut Self, result, window, cx| match result {
                    Ok(saved) => {
                        workspace.update(cx, |ws, cx| {
                            ws.active_saved_filter_id = Some(saved.id);
                            ws.load_saved_filters(cx);
                        });
                        window.close_dialog(cx);
                    }
                    Err(failure) => view.error = Some(failure.message),
                },
            )
            .detach();
    }
}

impl Render for SaveLibraryFilterView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = NeonTheme::current_palette(cx);
        let locale = current_locale(cx);
        let busy = self.busy.is_busy_cx(cx);
        let ent = cx.entity();

        div()
            .id("library-save-filter-modal")
            .test_support()
            .v_flex()
            .gap(px(12.0))
            .when_some(self.error.clone(), |el, err| {
                el.child(
                    StatusBanner::new("library-save-filter-error", BannerKind::Error, err)
                        .palette(p),
                )
            })
            .child(
                dialog_card(p).gap(px(6.0)).child(
                    div()
                        .v_flex()
                        .gap(px(4.0))
                        .child(
                            div()
                                .text_label()
                                .text_color(p.muted)
                                .child(I18n::t(locale, "library", "name")),
                        )
                        .child(
                            Input::new(&self.name_input)
                                .id("library-save-filter-name-input")
                                .disabled(busy),
                        ),
                ),
            )
            .child(
                dialog_footer_row(p)
                    .child(
                        ActionButton::new("library-save-filter-cancel")
                            .label(I18n::t(locale, "library", "cancel"))
                            .disabled(busy)
                            .palette(p)
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        ActionButton::new("library-save-filter-submit")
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

        let view_for_confirm = view.clone();
        let config = ModalConfig::new(title)
            .busy_lock(busy)
            .on_confirm(std::rc::Rc::new(move |_, window, cx| {
                view_for_confirm.update(cx, |v, cx| v.submit(window, cx));
                false
            }));
        open_modal_dialog(
            window,
            cx,
            config,
            move |_, _| view.clone().into_any_element(),
            None::<fn(&mut Window, &mut App) -> gpui_kit::AnyElement>,
            None,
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

        open_modal_dialog(
            window,
            cx,
            ModalConfig::new(title)
                .size(ModalSize::Compact)
                .busy_lock(busy),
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
        if kind == BatchDialogKind::Tags
            && let Some(row) = self.selection.single()
        {
            let id = row.id;
            let workspace = cx.entity();
            open_record_tags(
                AnnotationKind::Match,
                id,
                I18n::t(locale, "annotation", "editMatchTags"),
                facade,
                move |cx| {
                    workspace.update(cx, |ws, cx| {
                        ws.on_library_mutation_completed(ChangedMatches::Some(vec![id]), cx);
                    });
                },
                window,
                cx,
            );
            return;
        }
        let title = match kind {
            BatchDialogKind::Copy => I18n::t(locale, "library", "copy"),
            BatchDialogKind::Move => I18n::t(locale, "library", "move"),
            BatchDialogKind::Tags => I18n::t(locale, "library", "tags"),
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

        let editing_tags = kind == BatchDialogKind::Tags;
        let busy = ModalBusyLock::new_entity(editing_tags, cx);
        let workspace = cx.entity();
        let matches = self.selection.batch_matches(&self.databases, locale);
        let source_database_id = self.selected_database_id;

        let view = cx.new(|cx| {
            let tag_inputs = editing_tags.then(|| {
                std::array::from_fn(|_| {
                    let input = new_tag_input(String::new(), window, cx);
                    cx.observe(&input, |_, _, cx| cx.notify()).detach();
                    input
                })
            });
            BatchActionModalView {
                workspace,
                facade: facade.clone(),
                kind,
                matches,
                source_database_id,
                target_databases,
                selected_target_db: default_target,
                tag_inputs,
                tag_styles: None,
                busy: busy.clone(),
                error: None,
            }
        });

        let subtitle = I18n::format(
            locale,
            "library",
            "selectedMatches",
            &[("count", Param::from(self.selection.len() as i64))],
        );
        let mut config = ModalConfig::new(title).subtitle(subtitle).busy_lock(busy);
        if editing_tags {
            config = config.size(ModalSize::Wide);
            let task =
                TokioBridge::read(
                    cx,
                    move || async move { facade.annotation_tag_styles().await },
                );
            let dialog = view.downgrade();
            cx.spawn(async move |_, cx| {
                let styles = task.await.ok().and_then(Result::ok).unwrap_or_default();
                let _ = dialog.update(cx, |view, cx| {
                    view.tag_styles = Some(styles);
                    view.busy.set_busy_cx(false, cx);
                    cx.notify();
                });
            })
            .detach();
        } else if kind != BatchDialogKind::Delete {
            let view_for_confirm = view.clone();
            config = config.on_confirm(std::rc::Rc::new(move |_, window, cx| {
                view_for_confirm.update(cx, |v, cx| v.execute(window, cx));
                false
            }));
        }
        open_modal_dialog(
            window,
            cx,
            config,
            move |_, _| view.clone().into_any_element(),
            None::<fn(&mut Window, &mut App) -> gpui_kit::AnyElement>,
            None,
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

    pub(super) fn open_save_filter_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(facade) = self.facade.clone() else {
            return;
        };
        let locale = current_locale(cx);
        let query = self.applied_filters.to_library_query(
            self.selected_database_id,
            &self.sort,
            self.direction,
            1,
            self.page_size,
        );
        let definition = LibraryFilterDefinition::from_query(query);
        let busy = ModalBusyLock::new_entity(false, cx);
        let workspace = cx.entity();

        let view = cx.new(|cx| {
            let name_input = cx.new(|cx| InputState::new(window, cx));
            SaveLibraryFilterView {
                workspace,
                facade,
                definition,
                name_input,
                busy: busy.clone(),
                error: None,
            }
        });

        let view_for_confirm = view.clone();
        let config = ModalConfig::new(I18n::t(locale, "library", "saveSmartCollection"))
            .size(ModalSize::Compact)
            .busy_lock(busy)
            .on_confirm(std::rc::Rc::new(move |_, window, cx| {
                view_for_confirm.update(cx, |v, cx| v.submit(window, cx));
                false
            }));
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
                    engine_info("neongammon", "NeonGammon", vec![2, 4]),
                ],
                selected_engine: MatchAnalysisEngine::Gnubg,
                selected_plies: 3,
                submitting: None,
                submitted: (0, 0),
                accepted_count: 0,
                failures: vec![],
                open_on_complete: false,
                watching_single_job: None,
                single_job_progress: 0,
                _watch_task: None,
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
            let engine_names = [
                "GNUbg",
                "NeonGammon",
                "TachiAI",
                "TachiAI Enhanced",
                "PureTD",
            ];
            assert_radios(window, engines, &engine_names, 0);
            assert_radios(window, depths, &gnubg_depths, 2);
            window.within(depths).click(4usize, cx);
            assert_eq!(modal.read(cx).selected_plies, 5);
            window.within(engines).click(1usize, cx);
            window.render_frame(cx);
            assert_radios(window, engines, &engine_names, 1);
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
            for group in [engines, depths] {
                for radio in window.within(group).find_all_by_role(Role::RadioButton) {
                    assert_eq!(radio.disabled(), Some(true));
                }
            }
            modal.update(cx, |view, cx| {
                view.busy.set_busy_cx(false, cx);
                view.engines[0].plies.clear();
                cx.notify();
            });
            window.render_frame(cx);
            // Keep every engine visible even when GNUbg reports no depths.
            assert_eq!(
                window
                    .within(engines)
                    .find_all_by_role(Role::RadioButton)
                    .len(),
                engine_names.len(),
            );
            for depth in gnubg_depths {
                assert!(window.try_find_by_label(depth).is_none());
            }
            window.click("library-bulk-start", cx);
            assert!(!modal.read(cx).busy.is_busy_cx(cx));
        })
        .unwrap();
    }

    /// Lets the backend work until `done`, because its tasks run outside the test scheduler.
    fn wait_until(cx: &mut gpui_kit::TestAppContext, done: impl Fn(&App) -> bool) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(8);
        loop {
            cx.run_until_parked();
            if cx.read(&done) {
                return;
            }
            assert!(std::time::Instant::now() < deadline, "the backend is late");
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    #[gpui_kit::test]
    fn dialogs_close_after_a_save_and_explain_an_interruption(cx: &mut gpui_kit::TestAppContext) {
        use neondojo::runtime::{CoreConfig, CoreRuntime};

        let (window, workspace) = open_library_for_batch_action(cx, vec![], Uuid::new_v4());
        let dir = tempfile::tempdir().unwrap();
        let runtime = cx.update(|cx| {
            cx.background_executor().allow_parking();
            TokioBridge::init(cx).unwrap();
            let config = CoreConfig::on_library(dir.path().join("library.sqlite3"));
            TokioBridge::handle(cx)
                .block_on(CoreRuntime::start(config))
                .unwrap()
        });
        let facade = runtime.facade();
        let sample = workspace.update(cx, |ws, _| {
            ws.facade = Some(facade.clone());
            clone_database_match(&ws.matches[0])
        });
        let busy = cx.update(|cx| ModalBusyLock::new_entity(false, cx));
        let database_form = |editing: Option<Database>, cx: &mut gpui_kit::TestAppContext| {
            cx.update_window(window, |_, window, cx| {
                let form = cx.new(|cx| DatabaseFormView {
                    workspace: workspace.clone(),
                    facade: facade.clone(),
                    editing,
                    name_input: cx.new(|cx| InputState::new(window, cx).default_value("League")),
                    desc_input: cx.new(|cx| InputState::new(window, cx)),
                    busy: busy.clone(),
                    error: None,
                });
                let body = form.clone();
                window.open_dialog(cx, move |dialog, _, _| dialog.child(body.clone()));
                form.update(cx, |form, cx| form.submit(window, cx));
                assert!(busy.is_busy_cx(cx));
                form
            })
            .unwrap()
        };

        let form = database_form(None, cx);
        wait_until(cx, |cx| !busy.is_busy_cx(cx));
        cx.update_window(window, |_, window, cx| {
            assert_eq!(form.read(cx).error, None);
            assert!(!window.has_active_dialog(cx));
            assert!(workspace.read(cx).selected_database_id.is_some());
        })
        .unwrap();
        wait_until(cx, |cx| !workspace.read(cx).databases.is_empty());

        // An outdated revision is rejected: the dialog stays open and says so.
        let outdated = workspace.read_with(cx, |ws, _| {
            let id = ws.selected_database_id;
            let mut database = ws.databases.iter().find(|db| Some(db.id) == id).cloned();
            database.as_mut().unwrap().version += 1;
            database
        });
        let form = database_form(outdated, cx);
        wait_until(cx, |cx| !busy.is_busy_cx(cx));
        cx.update_window(window, |_, window, cx| {
            assert!(form.read(cx).error.is_some());
            assert!(window.has_active_dialog(cx));
            window.close_all_dialogs(cx);
        })
        .unwrap();

        cx.update(TokioBridge::use_shutdown_runtime_for_test);
        let form = database_form(None, cx);
        let (confirm, batch, filter, bulk) = cx
            .update_window(window, |_, window, cx| {
                let database = workspace.read(cx).databases[0].clone();
                let mut lock = || ModalBusyLock::new_entity(false, cx);
                let locks = [lock(), lock(), lock(), lock()];
                let [confirm_lock, batch_lock, filter_lock, bulk_lock] = locks;
                let confirm = cx.new(|_| ConfirmDatabaseView {
                    workspace: workspace.clone(),
                    facade: facade.clone(),
                    database,
                    busy: confirm_lock,
                    error: None,
                });
                let batch = cx.new(|_| BatchActionModalView {
                    workspace: workspace.clone(),
                    facade: facade.clone(),
                    kind: BatchDialogKind::Delete,
                    matches: Vec::new(),
                    source_database_id: None,
                    target_databases: Vec::new(),
                    selected_target_db: None,
                    tag_inputs: None,
                    tag_styles: None,
                    busy: batch_lock,
                    error: None,
                });
                let filter = cx.new(|cx| SaveLibraryFilterView {
                    workspace: workspace.clone(),
                    facade: facade.clone(),
                    definition: LibraryFilterDefinition::from_query(Default::default()),
                    name_input: cx.new(|cx| InputState::new(window, cx).default_value("Mine")),
                    busy: filter_lock,
                    error: None,
                });
                let bulk = cx.new(|cx| {
                    BulkAnalysisModalView::new(
                        workspace.clone(),
                        facade.clone(),
                        vec![clone_database_match(&sample)],
                        0,
                        bulk_lock,
                        cx,
                    )
                });
                confirm.update(cx, |view, cx| view.confirm(window, cx));
                batch.update(cx, |view, cx| view.execute(window, cx));
                filter.update(cx, |view, cx| view.submit(window, cx));
                bulk.update(cx, |view, cx| {
                    view.engines = vec![EngineInfo {
                        id: "gnubg".into(),
                        name: "GNUbg".into(),
                        available: true,
                        plies: vec![3],
                        version: None,
                        fork: None,
                        max_parallel_threads: None,
                    }];
                    view.loading_engines = false;
                    view.submit_targets(vec![sample], window, cx);
                    assert!(view.submitting.is_some());
                });
                (confirm, batch, filter, bulk)
            })
            .unwrap();
        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| {
            let message = I18n::t(current_locale(cx), "app", "error.taskInterrupted");
            for (busy, error) in [
                (&form.read(cx).busy, &form.read(cx).error),
                (&confirm.read(cx).busy, &confirm.read(cx).error),
                (&batch.read(cx).busy, &batch.read(cx).error),
                (&filter.read(cx).busy, &filter.read(cx).error),
                (&bulk.read(cx).busy, &bulk.read(cx).error),
            ] {
                assert!(!busy.is_busy_cx(cx));
                assert_eq!(error.as_deref(), Some(message));
            }
            assert!(window.has_active_dialog(cx));
            // "Stop submitting" is gone with the submission.
            assert!(bulk.read(cx).submitting.is_none());
        })
        .unwrap();
    }
}
