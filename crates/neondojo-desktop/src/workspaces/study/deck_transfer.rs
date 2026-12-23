//! Native deck file pickers, import and export.

use super::*;
use gpui_kit::{PromptButton, PromptLevel};
use neondojo::learning::{AnkiPackagePreview, AnkiReimportPolicy};

fn preview_details(
    locale: Locale,
    package: &AnkiPackagePreview,
    policy: AnkiReimportPolicy,
    with_progress: bool,
) -> String {
    let choice = match policy {
        AnkiReimportPolicy::Update => "ankiUpdateNotes",
        AnkiReimportPolicy::KeepMine => "ankiKeepNotes",
        AnkiReimportPolicy::MergeNoteTypes => "ankiMergeTypes",
    };
    let counts = I18n::format(
        locale,
        "study",
        "packageCounts",
        &[
            ("decks", Param::from(package.deck_names.len() as i64)),
            ("cards", Param::from(package.cards as i64)),
            ("matches", Param::from(package.matches as i64)),
            ("files", Param::from(package.media_files as i64)),
            (
                "size",
                Param::from(package.media_bytes.div_ceil(1024) as i64),
            ),
        ],
    );
    let decks = package
        .deck_names
        .iter()
        .take(3)
        .map(|name| name.chars().take(55).collect::<String>())
        .collect::<Vec<_>>()
        .join(" · ");
    let progress = I18n::t(
        locale,
        "study",
        if with_progress {
            "packageProgress"
        } else {
            "packageOnly"
        },
    );
    format!(
        "{counts}\n{decks}\n\n{}\n{progress}",
        I18n::t(locale, "card-practice", choice)
    )
}

impl StudyWorkspace {
    pub(super) fn begin_deck_transfer(&mut self, cx: &mut Context<Self>) -> bool {
        if self.flashcards.read(cx).transfer_busy {
            return false;
        }
        {
            let mut flashcards = self.flashcards.as_mut(cx);
            flashcards.transfer_busy = true;
            flashcards.transfer_error = None;
        }
        cx.notify();
        true
    }

    pub(super) fn finish_deck_transfer(&mut self, cx: &mut Context<Self>) {
        self.flashcards.as_mut(cx).transfer_busy = false;
        self.import_pending_documents(cx);
        cx.notify();
    }

    pub(super) fn prompt_and_export_deck(
        &mut self,
        deck_id: Uuid,
        format: flashcards::DeckExport,
        cx: &mut Context<Self>,
    ) {
        let Some(facade) = Self::facade(cx) else {
            return;
        };
        if !self.begin_deck_transfer(cx) {
            return;
        }
        let deck_name = self
            .flashcards
            .read(cx)
            .decks
            .iter()
            .find(|d| d.id == deck_id)
            .map(|d| d.name.replace("::", "-"))
            .unwrap_or_else(|| "neondojo-deck".into());
        let extension = match format {
            flashcards::DeckExport::AnkiCopy => "apkg",
            flashcards::DeckExport::Portable { .. } => "ndeck",
        };
        let suggested = format!("{deck_name}.{extension}");
        let dir = dirs::download_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_else(|| PathBuf::from("."));
        let rx = cx.prompt_for_new_path(&dir, Some(&suggested));
        let locale = current_locale(cx);
        let cfg_locale = Some(locale_to_config_locale(locale));

        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(path))) = rx.await else {
                let _ = this.update(cx, Self::finish_deck_transfer);
                return;
            };
            let _ = this.update(cx, |ws, cx| {
                ws.flashcards.as_mut(cx).transfer_status =
                    Some(I18n::t(locale, "learning", "exporting").to_string());
                cx.notify();
            });

            let write_task = cx.update(|cx| {
                TokioBridge::write(cx, move || async move {
                    match format {
                        flashcards::DeckExport::AnkiCopy => {
                            facade
                                .export_anki_compatible_copy_to_path(deck_id, cfg_locale, &path)
                                .await
                        }
                        flashcards::DeckExport::Portable {
                            progress,
                            all_source_media: true,
                        } => {
                            facade
                                .export_deck_ndeck_with_source_media_to_path(
                                    deck_id, progress, &path,
                                )
                                .await
                        }
                        flashcards::DeckExport::Portable {
                            progress,
                            all_source_media: false,
                        } => {
                            facade
                                .export_deck_ndeck_to_path(deck_id, progress, &path)
                                .await
                        }
                    }
                })
            });
            let result = format_facade_task_result(locale, write_task.await);
            let _ = this.update(cx, |ws, cx| {
                {
                    let mut flashcards = ws.flashcards.as_mut(cx);
                    match result {
                        Ok(saved) => {
                            flashcards.transfer_status = Some(I18n::format(
                                locale,
                                "card-practice",
                                "deckExportSaved",
                                &[("path", Param::from(saved.to_string_lossy().as_ref()))],
                            ));
                        }
                        Err(err) => {
                            flashcards.transfer_status = None;
                            flashcards.transfer_error = Some(err);
                        }
                    }
                }
                ws.finish_deck_transfer(cx);
            });
        })
        .detach();
    }

    pub(super) fn prompt_and_import_apkg(
        &mut self,
        deck_id: Option<Uuid>,
        with_progress: bool,
        cx: &mut Context<Self>,
    ) {
        let locale = current_locale(cx);
        if !self.begin_deck_transfer(cx) {
            return;
        }
        let prompt_label = if deck_id.is_some() {
            I18n::t(locale, "card-practice", "ankiImport")
        } else if with_progress {
            I18n::t(locale, "card-practice", "ankiImportWithProgress")
        } else {
            I18n::t(locale, "card-practice", "externalAnkiImport")
        };
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(SharedString::from(prompt_label)),
        });

        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else {
                let _ = this.update(cx, Self::finish_deck_transfer);
                return;
            };
            let _ = this.update(cx, |ws, cx| {
                ws.import_deck_files(paths, deck_id, with_progress, cx)
            });
        })
        .detach();
    }

    pub(crate) fn import_pending_documents(&mut self, cx: &mut Context<Self>) {
        if self.flashcards.read(cx).transfer_busy
            || Self::facade(cx).is_none()
            || !cx
                .try_global::<crate::deck_documents::DeckDocuments>()
                .is_some_and(|documents| !documents.paths.is_empty())
        {
            return;
        }
        self.begin_deck_transfer(cx);
        let paths = cx.update_global::<crate::deck_documents::DeckDocuments, _>(|d, _| {
            std::mem::take(&mut d.paths)
        });
        self.import_deck_files(paths, None, false, cx);
    }

    fn import_deck_files(
        &mut self,
        paths: Vec<PathBuf>,
        deck_id: Option<Uuid>,
        with_progress: bool,
        cx: &mut Context<Self>,
    ) {
        if paths.is_empty() {
            self.finish_deck_transfer(cx);
            return;
        }
        let Some(facade) = Self::facade(cx) else {
            self.finish_deck_transfer(cx);
            return;
        };
        let window = cx
            .active_window()
            .or_else(|| cx.windows().into_iter().next());
        let policy = self.flashcards.read(cx).reimport_policy;
        let locale = current_locale(cx);
        cx.spawn(async move |this, cx| {
            let total = paths.len();
            let mut succeeded = 0usize;
            let mut errors = Vec::new();
            let mut reports = Vec::new();

            for (idx, path) in paths.into_iter().enumerate() {
                let file_name = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("package.apkg")
                    .to_string();
                let _ = this.update(cx, |ws, cx| {
                    ws.flashcards.as_mut(cx).transfer_status = Some(I18n::format(
                        locale,
                        "card-practice",
                        "ankiImporting",
                        &[
                            ("current", Param::from((idx + 1) as i64)),
                            ("total", Param::from(total as i64)),
                            ("file", Param::from(file_name.as_str())),
                        ],
                    ));
                    cx.notify();
                });

                let f = facade.clone();
                let p = path.clone();
                let native = p
                    .extension()
                    .and_then(|s| s.to_str())
                    .is_some_and(|s| s.eq_ignore_ascii_case("ndeck"));
                let preview = if deck_id.is_none() && !native {
                    let source = f.clone();
                    let file = p.clone();
                    let read = cx.update(|cx| {
                        TokioBridge::read(cx, move || async move {
                            source.preview_anki_package(&file, with_progress).await
                        })
                    });
                    let package = match read.await {
                        Ok(Ok(package)) => package,
                        Ok(Err(err)) => {
                            errors.push(format!(
                                "{file_name}: {}",
                                format_domain_error(locale, &err)
                            ));
                            continue;
                        }
                        Err(err) => {
                            errors.push(format!(
                                "{file_name}: {}",
                                format_task_interruption(locale, &err)
                            ));
                            continue;
                        }
                    };
                    let details = preview_details(locale, &package, policy, with_progress);
                    let Some(prompt) = window.and_then(|handle| {
                        handle
                            .update(cx, |_, window, cx| {
                                window.prompt(
                                    PromptLevel::Info,
                                    &file_name,
                                    Some(&details),
                                    &[
                                        PromptButton::new(I18n::t(
                                            locale,
                                            "study",
                                            "confirmPackage",
                                        )),
                                        PromptButton::cancel(I18n::t(
                                            locale,
                                            "study",
                                            "skipPackage",
                                        )),
                                    ],
                                    cx,
                                )
                            })
                            .ok()
                    }) else {
                        break;
                    };
                    if prompt.await != Ok(0) {
                        continue;
                    }
                    Some(package)
                } else {
                    None
                };
                let step = cx.update(|cx| {
                    TokioBridge::write(cx, move || async move {
                        if let Some(did) = deck_id {
                            f.import_deck_apkg_from_path(did, &p).await.map(|_| None)
                        } else if let Some(package) = preview {
                            f.import_anki_preview(package, policy)
                                .await
                                .map(|r| Some(r.counts))
                        } else {
                            f.import_ndeck_from_path(&p, with_progress)
                                .await
                                .map(|_| None)
                        }
                    })
                });
                match step.await {
                    Ok(Ok(counts)) => {
                        succeeded += 1;
                        if let Some(c) = counts {
                            reports.push(I18n::format(
                                locale,
                                "card-practice",
                                "ankiImportCounts",
                                &[
                                    ("file", Param::from(file_name.as_str())),
                                    ("notes", Param::from(c.notes as i64)),
                                    ("fields", Param::from(c.fields as i64)),
                                    ("field_values", Param::from(c.field_values as i64)),
                                    ("note_types", Param::from(c.note_types as i64)),
                                    ("templates", Param::from(c.templates as i64)),
                                    ("cards", Param::from(c.cards as i64)),
                                    ("decks", Param::from(c.decks as i64)),
                                    ("tags", Param::from(c.tags as i64)),
                                    ("media", Param::from(c.media as i64)),
                                ],
                            ));
                        }
                    }
                    Ok(Err(err)) => {
                        errors.push(I18n::format(
                            locale,
                            "card-practice",
                            "ankiImportFailed",
                            &[
                                ("file", Param::from(file_name.as_str())),
                                (
                                    "error",
                                    Param::from(format_domain_error(locale, &err).as_str()),
                                ),
                            ],
                        ));
                    }
                    Err(err) => errors.push(format!(
                        "{file_name}: {}",
                        format_task_interruption(locale, &err)
                    )),
                }
            }

            let _ = this.update(cx, |ws, cx| {
                ws.flashcards.as_mut(cx).transfer_status = Some(I18n::format(
                    locale,
                    "card-practice",
                    "ankiPackagesImported",
                    &[
                        ("count", Param::from(succeeded as i64)),
                        ("total", Param::from(total as i64)),
                    ],
                ));
                if !reports.is_empty()
                    && let Some(status) = &mut ws.flashcards.as_mut(cx).transfer_status
                {
                    status.push('\n');
                    status.push_str(&reports.join("\n"));
                }
                ws.flashcards.as_mut(cx).transfer_error =
                    (!errors.is_empty()).then(|| errors.join("\n"));
                ws.load_decks_and_cards(cx);
                ws.load_overview(cx);
                ws.finish_deck_transfer(cx);
            });
        })
        .detach();
    }
}
