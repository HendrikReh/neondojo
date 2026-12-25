//! The Flashcards browser: toolbar, deck list, filters, card table and preview.

use super::*;

/// What the browser shows besides its own state.
pub struct FlashcardsBrowserProps {
    pub recommended_deck: Option<Uuid>,
    pub resumable_round_id: Option<Uuid>,
    pub transfer_section: Option<gpui_kit::AnyElement>,
    pub viewport_width: f32,
    pub dragging_preview_splitter: bool,
}

/// Renders Study → Flashcards & Anki (`LearningCardBrowser` + Deck sidebar + Resizable Preview).
pub fn render_flashcards_browser(
    state: &FlashcardsState,
    props: FlashcardsBrowserProps,
    palette: NeonPalette,
    cb: FlashcardsCallbacks,
    cx: &App,
) -> impl IntoElement + use<> {
    let browser = Browser {
        state,
        cb: &cb,
        palette,
        locale: current_locale(cx),
    };
    // Measure wrapped controls, notices and the deck summary before allocating
    // the remaining height to the three independently scrolling panes.
    div()
        .id("study-flashcards-panel")
        .test_support()
        .v_flex()
        .gap(px(12.0))
        .w_full()
        .flex_1()
        .min_h_0()
        .child(browser.toolbar(props.recommended_deck, props.resumable_round_id))
        .children(browser.notices())
        .children(
            state
                .selected_deck_record()
                .map(|deck| browser.deck_summary(deck)),
        )
        .child(
            div()
                .h_flex()
                .flex_1()
                .min_h(px(280.0))
                .items_stretch()
                .gap(px(12.0))
                .w_full()
                .child(browser.deck_sidebar(cx))
                .child(browser.center_column(props.transfer_section, cx))
                .child(browser.preview_splitter(props.dragging_preview_splitter))
                .child(browser.preview_pane(props.viewport_width)),
        )
}

#[derive(Clone, Copy)]
struct Browser<'a> {
    state: &'a FlashcardsState,
    cb: &'a FlashcardsCallbacks,
    palette: NeonPalette,
    locale: Locale,
}

impl Browser<'_> {
    /// Review, practice and the menus for decks, files and Anki.
    fn toolbar(
        self,
        recommended_deck: Option<Uuid>,
        resumable_round_id: Option<Uuid>,
    ) -> impl IntoElement + use<> {
        div()
            .id("study-flashcards-toolbar")
            .test_support()
            .h_flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .pb(px(10.0))
            .border_b_1()
            .border_color(self.palette.border)
            .flex_shrink_0()
            .child(self.practice_actions(resumable_round_id, self.review_button(recommended_deck)))
            .child(self.toolbar_menus())
    }

    fn review_button(self, recommended_deck: Option<Uuid>) -> ActionButton {
        let Self {
            state,
            cb,
            palette,
            locale,
        } = self;
        // The all-cards collection follows the same FSRS recommendation as Overview.
        let review_deck = if state.selected_deck == ALL_CARDS_DECK {
            recommended_deck.filter(|id| state.decks.iter().any(|deck| deck.id == *id))
        } else {
            state.selected_deck_record().map(|deck| deck.id)
        };
        let on_study = cb.on_study_deck.clone();
        let review_label = review_deck
            .and_then(|id| state.decks.iter().find(|d| d.id == id))
            .map(|deck| {
                I18n::format(
                    locale,
                    "study",
                    if deck.today_due_count == 0 {
                        "reviewNamed"
                    } else {
                        "deckReady"
                    },
                    &[
                        ("name", deck.name.as_str().into()),
                        (
                            "count",
                            format_int(locale, deck.today_due_count as i64).into(),
                        ),
                    ],
                )
            })
            .unwrap_or_else(|| I18n::t(locale, "study-overview", "studyDue").to_owned());
        ActionButton::new("flashcards-study-now")
            .icon(ActionIconName::Cards)
            .label(review_label)
            .primary()
            .tab_stop()
            .disabled(review_deck.is_none())
            .palette(palette)
            .on_click(move |_, window, cx| {
                if let Some(id) = review_deck {
                    on_study(id, window, cx);
                }
            })
    }

    fn practice_actions(
        self,
        resumable_round_id: Option<Uuid>,
        review_button: ActionButton,
    ) -> gpui_kit::Div {
        let Self {
            state,
            cb,
            palette,
            locale,
        } = self;
        let size = state.round_size;
        let practice = cb.on_start_round.clone();
        let set_size = cb.on_round_size.clone();
        div()
            .h_flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.0))
            .child(review_button)
            .child(
                ActionButton::new("flashcards-practice")
                    .icon(ActionIconName::Play)
                    .label(I18n::format(
                        locale,
                        "study",
                        "practiceSize",
                        &[("count", size.into())],
                    ))
                    .tooltip(I18n::t(locale, "study", "practiceHint"))
                    .tab_stop()
                    .palette(palette)
                    .on_click(move |_, window, cx| practice(size, window, cx)),
            )
            .child(
                Button::new("flashcards-round-size")
                    .h(px(CONTROL_HEIGHT))
                    .text_control()
                    .label(I18n::t(locale, "study", "roundSize"))
                    .dropdown_caret(true)
                    .dropdown_menu(move |mut menu, _, _| {
                        for n in [10_i64, 20] {
                            let set = set_size.clone();
                            menu = menu.item(
                                PopupMenuItem::new(I18n::format(
                                    locale,
                                    "study",
                                    "practiceSize",
                                    &[("count", n.into())],
                                ))
                                .checked(size == n)
                                .on_click(move |_, window, cx| set(n, window, cx)),
                            );
                        }
                        menu
                    }),
            )
            .when_some(resumable_round_id, |this, rid| {
                let on_resume = cb.on_resume_round.clone();
                this.child(
                    ActionButton::new("flashcards-resume-round")
                        .icon(ActionIconName::Resume)
                        .label(I18n::t(locale, "card-practice", "resume"))
                        .palette(palette)
                        .on_click(move |_, window, cx| on_resume(rid, window, cx)),
                )
            })
            .child({
                let on_timed = cb.on_open_timed_preview.clone();
                ActionButton::new("flashcards-timed-preview")
                    .icon(ActionIconName::View)
                    .label(I18n::t(locale, "card-practice", "preview"))
                    .palette(palette)
                    .on_click(move |_, window, cx| on_timed(window, cx))
            })
    }

    fn toolbar_menus(self) -> gpui_kit::Div {
        let Self {
            state, cb, locale, ..
        } = self;
        div()
            .h_flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.0))
            .child(self.deck_menu())
            .child(self.file_menu())
            .child(self.sync_menu())
            .child({
                let on_tools = cb.on_toggle_tools.clone();
                crate::ui::panel_toggle(
                    "flashcards-study-tools",
                    I18n::t(locale, "card-practice", "studyTools"),
                    Some(ActionIconName::Filter),
                    state.show_tools_drawer,
                )
                .on_click(move |_, window, cx| on_tools(window, cx))
            })
    }

    /// Export, import and how a second import treats known notes.
    fn file_menu(self) -> impl IntoElement + use<> {
        let Self {
            state, cb, locale, ..
        } = self;
        let deck_uuid = state.selected_deck_uuid();
        let on_export = cb.on_export.clone();
        let on_import_deck = cb.on_import_deck_apkg.clone();
        let on_import_external = cb.on_import_external_apkg.clone();
        let on_set_policy = cb.on_set_reimport_policy.clone();
        let busy = state.transfer_busy;
        let policy = state.reimport_policy;
        Button::new("flashcards-file-actions")
            .h(px(CONTROL_HEIGHT))
            .text_control()
            .label(I18n::t(locale, "study", "files"))
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, window, cx| {
                if let Some(id) = deck_uuid {
                    for (key, format) in [
                        (
                            "exportNdeck",
                            DeckExport::Portable {
                                progress: false,
                                all_source_media: false,
                            },
                        ),
                        (
                            "exportNdeckProgress",
                            DeckExport::Portable {
                                progress: true,
                                all_source_media: false,
                            },
                        ),
                        (
                            "exportNdeckMedia",
                            DeckExport::Portable {
                                progress: false,
                                all_source_media: true,
                            },
                        ),
                        (
                            "exportNdeckProgressMedia",
                            DeckExport::Portable {
                                progress: true,
                                all_source_media: true,
                            },
                        ),
                        ("exportAnkiCopy", DeckExport::AnkiCopy),
                    ] {
                        let export = on_export.clone();
                        menu = menu.item(
                            PopupMenuItem::new(I18n::t(locale, "card-practice", key))
                                .disabled(busy)
                                .on_click(move |_, window, cx| export(id, format, window, cx)),
                        );
                        if matches!(format, DeckExport::AnkiCopy) {
                            menu =
                                menu.label(I18n::t(locale, "card-practice", "ankiCopyExclusions"));
                        }
                    }
                    let import = on_import_deck.clone();
                    menu = menu.item(
                        PopupMenuItem::new(I18n::t(locale, "card-practice", "ankiImport"))
                            .disabled(busy)
                            .on_click(move |_, window, cx| import(id, window, cx)),
                    );
                    menu = menu.separator();
                }
                let set_policy = on_set_policy.clone();
                menu = menu.submenu(
                    I18n::t(locale, "card-practice", "ankiExistingNotes"),
                    window,
                    cx,
                    move |mut choices, _, _| {
                        for (key, choice) in [
                            ("ankiUpdateNotes", AnkiReimportPolicy::Update),
                            ("ankiKeepNotes", AnkiReimportPolicy::KeepMine),
                            ("ankiMergeTypes", AnkiReimportPolicy::MergeNoteTypes),
                        ] {
                            let select = set_policy.clone();
                            choices = choices.item(
                                PopupMenuItem::new(I18n::t(locale, "card-practice", key))
                                    .checked(choice == policy)
                                    .on_click(move |_, window, cx| select(choice, window, cx)),
                            );
                        }
                        choices
                    },
                );
                for (key, with_progress) in [
                    ("externalAnkiImport", false),
                    ("ankiImportWithProgress", true),
                ] {
                    let import = on_import_external.clone();
                    menu = menu.item(
                        PopupMenuItem::new(I18n::t(locale, "card-practice", key))
                            .disabled(busy)
                            .on_click(move |_, window, cx| import(with_progress, window, cx)),
                    );
                }
                menu
            })
    }

    fn deck_menu(self) -> impl IntoElement + use<> {
        let Self { cb, locale, .. } = self;
        let on_manage = cb.on_open_manage_decks.clone();
        let on_duplicates = cb.on_open_duplicates.clone();
        Button::new("flashcards-deck-actions")
            .h(px(CONTROL_HEIGHT))
            .text_control()
            .label(I18n::t(locale, "deck-library", "deckActions"))
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, _| {
                for (key, action) in [
                    ("decks", on_manage.clone()),
                    ("duplicates", on_duplicates.clone()),
                ] {
                    menu = menu.item(
                        PopupMenuItem::new(I18n::t(locale, "deck-library", key))
                            .on_click(move |_, window, cx| action(window, cx)),
                    );
                }
                menu
            })
    }

    fn sync_menu(self) -> impl IntoElement + use<> {
        let Self {
            state, cb, locale, ..
        } = self;
        let deck_uuid = state.selected_deck_uuid();
        let busy = state.transfer_busy;
        let on_overview = cb.on_open_anki_sync_overview.clone();
        let on_send = cb.on_send_to_anki.clone();
        let on_sync = cb.on_sync_with_anki.clone();
        Button::new("flashcards-sync-actions")
            .h(px(CONTROL_HEIGHT))
            .text_control()
            .label(I18n::t(locale, "card-practice", "ankiOverview"))
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, _| {
                let overview = on_overview.clone();
                menu = menu.item(
                    PopupMenuItem::new(I18n::t(locale, "card-practice", "ankiOverview"))
                        .on_click(move |_, window, cx| overview(window, cx)),
                );
                if let Some(id) = deck_uuid {
                    for (key, action) in [
                        ("sendAnki", on_send.clone()),
                        ("syncAnkiReviews", on_sync.clone()),
                    ] {
                        menu = menu.item(
                            PopupMenuItem::new(I18n::t(locale, "card-practice", key))
                                .disabled(busy)
                                .on_click(move |_, window, cx| action(id, window, cx)),
                        );
                    }
                }
                menu
            })
    }

    /// The `::` deck hierarchy, with a filter when there are more than 12 decks.
    fn deck_sidebar(self, cx: &App) -> impl IntoElement + use<> {
        let Self {
            state,
            cb,
            palette,
            locale,
        } = self;
        let deck_uuid = state.selected_deck_uuid();
        let filter_text = state.deck_filter_input.read(cx).value().to_string();
        let deck_groups = group_decks(&state.decks, &filter_text, deck_uuid);

        let mut deck_sidebar = div()
            .id("study-deck-selector")
            .min_h_0()
            .overflow_y_scroll()
            .test_support()
            .v_flex()
            .gap(px(6.0))
            .w(px(230.0))
            .flex_shrink_0()
            .p(px(10.0))
            .rounded(px(10.0))
            .border_1()
            .border_color(palette.border)
            .bg(palette.surface)
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .justify_between()
                    .child(div().text_panel().text_color(palette.text).child(I18n::t(
                        locale,
                        "learning",
                        "chooseDeck",
                    )))
                    .child({
                        let on_toggle = cb.on_toggle_create_deck.clone();
                        gpui_kit::component::button::Toggle::new("deck-create-toggle")
                            .icon(ActionIconName::Add)
                            .checked(state.show_create_deck)
                            .tooltip(I18n::t(locale, "learning", "newDeck"))
                            .on_click(move |_, window, cx| on_toggle(window, cx))
                    }),
            );

        if state.show_create_deck {
            deck_sidebar = deck_sidebar.child(self.create_deck_form());
        }

        // Show deck filter input when > 12 decks (requirement!)
        if state.decks.len() > DECK_FILTER_THRESHOLD {
            deck_sidebar = deck_sidebar.child(
                div()
                    .id("deck-filter-wrapper")
                    .test_support()
                    .child(Input::new(&state.deck_filter_input).id("deck-filter-input")),
            );
        }

        deck_sidebar = deck_sidebar
            .child(self.deck_row(
                "deck-option-all".into(),
                I18n::t(locale, "card-search", "allCards").to_string(),
                None,
                ALL_CARDS_DECK.to_string(),
            ))
            .child(self.deck_row(
                "deck-option-none".into(),
                I18n::t(locale, "card-search", "withoutDeck").to_string(),
                None,
                WITHOUT_DECK_ID.to_string(),
            ));

        for group in deck_groups {
            if !group.path.is_empty() {
                deck_sidebar = deck_sidebar.child(
                    div()
                        .pt(px(6.0))
                        .px(px(6.0))
                        .text_micro()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(palette.muted)
                        .child(group.path),
                );
            }
            for (deck, label) in group.decks {
                let meta = {
                    I18n::format(
                        locale,
                        "study",
                        "deckTodayTotal",
                        &[
                            (
                                "today",
                                Param::from(format_int(locale, deck.today_due_count as i64)),
                            ),
                            ("total", Param::from(format_int(locale, deck.card_count))),
                        ],
                    )
                };
                deck_sidebar = deck_sidebar.child(self.deck_row(
                    SharedString::from(format!("deck-option-{}", deck.id)),
                    label,
                    Some(meta),
                    deck.id.to_string(),
                ));
            }
        }

        // Auto-sync status strip inside sidebar when a specific deck is chosen
        if let (Some(id), Some(auto)) = (deck_uuid, &state.deck_auto_sync) {
            deck_sidebar = deck_sidebar.child(self.auto_sync_status(id, auto));
        }
        deck_sidebar
    }

    fn create_deck_form(self) -> gpui_kit::Div {
        let Self {
            state,
            cb,
            palette,
            locale,
        } = self;
        let on_create = cb.on_create_deck.clone();
        let inp = state.new_deck_input.clone();
        div()
            .v_flex()
            .gap(px(6.0))
            .p(px(8.0))
            .rounded(px(6.0))
            .bg(palette.surface_alt)
            .child(Input::new(&state.new_deck_input).id("new-deck-name-input"))
            .child(
                ActionButton::new("new-deck-submit")
                    .icon(ActionIconName::Confirm)
                    .label(I18n::t(locale, "learning", "create"))
                    .primary()
                    .palette(palette)
                    .on_click(move |_, window, cx| {
                        let name = inp.read(cx).value().trim().to_string();
                        if !name.is_empty() {
                            on_create(name, window, cx);
                        }
                    }),
            )
    }

    fn deck_row(
        self,
        el_id: SharedString,
        label: String,
        meta: Option<String>,
        target: String,
    ) -> impl IntoElement + use<> {
        let Self {
            state, cb, palette, ..
        } = self;
        let active = state.selected_deck == target;
        let on_sel = cb.on_select_deck.clone();
        let hover_bg = palette.surface_alt;
        gpui_kit::base::Button::new(el_id)
            .aria_selected(active)
            .h_flex()
            .items_center()
            .justify_between()
            .gap(px(6.0))
            .px(px(8.0))
            .py(px(5.0))
            .rounded(px(6.0))
            .cursor_pointer()
            .bg(if active {
                palette.selected
            } else {
                palette.surface
            })
            .hover(move |s| s.bg(hover_bg))
            .on_click(move |_, window, cx| on_sel(target.clone(), window, cx))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .truncate()
                    .text_label()
                    .font_weight(if active {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_color(if active { palette.accent } else { palette.text })
                    .child(label),
            )
            .when_some(meta, |this, m| {
                this.child(
                    div()
                        .text_micro()
                        .tabular_nums()
                        .text_color(palette.muted)
                        .child(m),
                )
            })
    }

    /// Whether the selected deck synchronises itself with Anki and how that went.
    fn auto_sync_status(self, id: Uuid, auto: &AutoSyncSettings) -> gpui_kit::Div {
        let Self {
            cb,
            palette,
            locale,
            ..
        } = self;
        let enabled = auto.profile.is_some();
        let on_toggle_auto = cb.on_toggle_auto_sync.clone();
        let sync_switch = Switch::new("deck-auto-sync-toggle")
            .label(I18n::t(locale, "card-practice", "ankiAutoSync"))
            .checked(enabled)
            .on_change(move |&checked, window, cx| on_toggle_auto(id, checked, window, cx));
        div()
            .v_flex()
            .gap(px(4.0))
            .pt(px(8.0))
            .mt(px(4.0))
            .border_t_1()
            .border_color(palette.border)
            .when(enabled, |col| {
                let key = match auto.last_outcome {
                    Some(SyncOutcome::Synced) => "ankiUpToDate",
                    Some(SyncOutcome::Failed) => "ankiAutoFailed",
                    Some(SyncOutcome::NoMatches) => "ankiAutoNoMatches",
                    None => "ankiAutoWaiting",
                };
                col.child(
                    div()
                        .text_label()
                        .text_color(if matches!(auto.last_outcome, Some(SyncOutcome::Failed)) {
                            palette.warning_text
                        } else {
                            palette.text
                        })
                        .child(I18n::t(locale, "card-practice", key)),
                )
                .when_some(auto.last_synced_at, |c, time| {
                    c.child(
                        div()
                            .text_micro()
                            .text_color(palette.muted)
                            .child(format_datetime_short_local(locale, time)),
                    )
                })
                .child(
                    div()
                        .text_micro()
                        .text_color(palette.muted)
                        .child(I18n::t(locale, "study", "syncHint")),
                )
            })
            .child(sync_switch)
            .when_some(auto.profile.as_deref(), |this, profile| {
                this.child(
                    div()
                        .text_micro()
                        .text_color(palette.muted)
                        .child(I18n::format(
                            locale,
                            "card-practice",
                            "ankiAutoProfile",
                            &[("profile", Param::from(profile))],
                        )),
                )
            })
    }

    /// Filters, tools, the selection bar and the paginated card table.
    fn center_column(
        self,
        transfer_section: Option<gpui_kit::AnyElement>,
        cx: &App,
    ) -> impl IntoElement + use<> {
        let Self {
            state,
            cb,
            palette,
            locale,
        } = self;
        let last_page = state.last_page();
        let on_page = cb.on_select_page.clone();
        let on_page_size = cb.on_page_size.clone();
        div()
            .id("study-card-center")
            .v_flex()
            .min_h_0()
            .overflow_y_scroll()
            .flex_1()
            .min_w(px(240.0))
            .gap(px(10.0))
            .child(self.filter_bar())
            .when(state.show_tools_drawer, |this| {
                this.child(self.tools(transfer_section))
            })
            .when(state.selection.cap_hit(), |this| {
                this.child(
                    StatusBanner::new(
                        "card-selection-cap-banner",
                        BannerKind::Warning,
                        I18n::format(
                            locale,
                            "deck-library",
                            "selectionLimitReached",
                            &[("count", (CARD_SELECTION_LIMIT as i64).into())],
                        ),
                    )
                    .palette(palette),
                )
            })
            .child(self.selection_bar())
            .child(self.card_list(cx))
            .child(
                div()
                    .id("study-card-pager")
                    .test_support()
                    .flex_shrink_0()
                    .h_flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(rows_per_page(
                        "cards-page-size",
                        state.page_size,
                        palette,
                        cx,
                        move |&size, window, cx| on_page_size(size, window, cx),
                    ))
                    .when(last_page > 1 && !state.counting, |footer| {
                        footer.child(
                            NumberedSearchPagination::new(
                                "cards-pagination",
                                state.page,
                                last_page,
                            )
                            .disabled(state.cards_loading)
                            .palette(palette)
                            .on_select(move |p, window, cx| on_page(p, window, cx)),
                        )
                    }),
            )
    }

    fn filter_bar(self) -> gpui_kit::Div {
        let Self {
            state,
            cb,
            palette,
            locale,
        } = self;
        let on_apply = cb.on_apply_filters.clone();
        let on_adv = cb.on_toggle_advanced.clone();
        let mut filter_bar = div()
            .flex_shrink_0()
            .v_flex()
            .gap(px(8.0))
            .p(px(10.0))
            .rounded(px(8.0))
            .border_1()
            .border_color(palette.border)
            .bg(palette.surface)
            .child(
                div()
                    .h_flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(180.0))
                            .child(Input::new(&state.q_input).id("card-filter-q")),
                    )
                    .child(
                        div()
                            .w(px(150.0))
                            .child(Input::new(&state.player_input).id("card-filter-player")),
                    )
                    .child(
                        ActionButton::new("card-filter-apply")
                            .icon(ActionIconName::Search)
                            .label(I18n::t(locale, "card-search", "search"))
                            .primary()
                            .palette(palette)
                            .on_click(move |_, window, cx| on_apply(window, cx)),
                    )
                    .child(
                        crate::ui::panel_toggle(
                            "card-filter-advanced-toggle",
                            I18n::t(locale, "study", "filters"),
                            Some(ActionIconName::Filter),
                            state.show_advanced_filters,
                        )
                        .on_click(move |_, window, cx| on_adv(window, cx)),
                    ),
            );

        if state.show_advanced_filters {
            filter_bar = self.advanced_filters(filter_bar);
        }

        let chips = state.filters.applied_chips(locale);
        if !chips.is_empty() {
            let on_rm = cb.on_remove_chip.clone();
            let on_clr = cb.on_clear_filters.clone();
            filter_bar = filter_bar.child(
                AppliedFilterChips::new("card-applied-filters", chips)
                    .palette(palette)
                    .on_remove(move |id, window, cx| on_rm(id.to_string(), window, cx))
                    .on_clear_all(move |window, cx| on_clr(window, cx)),
            );
        }

        if state.filters.status == Some(CardReviewState::Difficult) {
            filter_bar =
                filter_bar.child(div().text_meta().text_color(palette.muted).child(I18n::t(
                    locale,
                    "study",
                    "difficultHint",
                )));
        }
        filter_bar
    }

    fn advanced_filters(self, filter_bar: gpui_kit::Div) -> gpui_kit::Div {
        let Self {
            state, cb, locale, ..
        } = self;
        let on_kind = cb.on_set_kind.clone();
        let on_status = cb.on_set_status.clone();
        let on_plan = cb.on_set_game_plan.clone();
        let kind_row = filter_radios(
            "card-kind-group",
            &[
                CardKind::Checker,
                CardKind::CubeOffer,
                CardKind::CubeResponse,
                CardKind::Anki,
            ],
            state.filters.kind,
            I18n::t(locale, "card-search", "allKinds"),
            |kind| card_kind_label(locale, kind).into(),
            move |&kind, window, cx| on_kind(kind, window, cx),
        );
        let status_row = filter_radios(
            "card-status-group",
            &[
                CardReviewState::New,
                CardReviewState::Due,
                CardReviewState::Reviewed,
                CardReviewState::Difficult,
            ],
            state.filters.status,
            I18n::t(locale, "card-search", "allStatuses"),
            |status| review_status_label(locale, status).into(),
            move |&status, window, cx| on_status(status, window, cx),
        );
        let plan_row = filter_radios(
            "card-plan-group",
            ALL_GAME_PLANS,
            state.filters.game_plan,
            I18n::t(locale, "recurring-mistakes", "any"),
            |plan| game_plan_label(locale, plan).into(),
            move |&plan, window, cx| on_plan(plan, window, cx),
        )
        .label(I18n::t(locale, "game-plan", "title"));

        filter_bar
            .child(kind_row)
            .child(status_row)
            .child(plan_row)
            .child(
                div()
                    .h_flex()
                    .flex_wrap()
                    .gap(px(8.0))
                    .child(
                        div()
                            .w(px(140.0))
                            .child(Input::new(&state.tag_input).id("card-filter-tag")),
                    )
                    .child(
                        div()
                            .w(px(180.0))
                            .child(Input::new(&state.topics_input).id("card-filter-topics")),
                    )
                    .child(
                        div()
                            .w(px(150.0))
                            .child(Input::new(&state.comment_input).id("card-filter-comment")),
                    )
                    .child(
                        div()
                            .w(px(160.0))
                            .child(Input::new(&state.position_id_input).id("card-filter-pos-id")),
                    ),
            )
    }

    /// Saved topics and, where available, transfer practice.
    fn tools(self, transfer_section: Option<gpui_kit::AnyElement>) -> gpui_kit::Div {
        div()
            .v_flex()
            .gap(px(10.0))
            .flex_shrink_0()
            .child(self.saved_topics())
            .children(transfer_section)
    }

    fn saved_topics(self) -> impl IntoElement + use<> {
        let Self {
            state,
            cb,
            palette,
            locale,
        } = self;
        let on_save_topic = cb.on_save_topic.clone();
        let topic_inp = state.topic_name_input.clone();
        let mut topics_card = div()
            .id("study-saved-topics")
            .test_support()
            .v_flex()
            .gap(px(8.0))
            .p(px(12.0))
            .rounded(px(8.0))
            .border_1()
            .border_color(palette.border)
            .bg(palette.surface)
            .child(div().text_panel().text_color(palette.text).child(I18n::t(
                locale,
                "card-practice",
                "topics",
            )))
            .child(
                div()
                    .h_flex()
                    .gap(px(8.0))
                    .child(
                        div()
                            .w(px(220.0))
                            .child(Input::new(&state.topic_name_input).id("card-topic-name-input")),
                    )
                    .child(
                        ActionButton::new("card-topic-save")
                            .icon(ActionIconName::Save)
                            .label(I18n::t(locale, "card-practice", "saveTopic"))
                            .palette(palette)
                            .on_click(move |_, window, cx| {
                                let name = topic_inp.read(cx).value().trim().to_string();
                                if !name.is_empty() {
                                    on_save_topic(name, window, cx);
                                }
                            }),
                    ),
            );

        if !state.saved_topics.is_empty() {
            let mut topic_chips = div().h_flex().flex_wrap().gap(px(6.0));
            for topic in &state.saved_topics {
                topic_chips = topic_chips.child(self.topic_chip(topic));
            }
            topics_card = topics_card.child(topic_chips);
        }
        topics_card
    }

    fn topic_chip(self, topic: &CardTopic) -> gpui_kit::Div {
        let Self {
            cb,
            palette,
            locale,
            ..
        } = self;
        let apply_cb = cb.on_apply_topic.clone();
        let del_cb = cb.on_delete_topic.clone();
        let filter_clone = CardQuery {
            after: topic.filter.after,
            page: topic.filter.page,
            limit: topic.filter.limit,
            deck_id: topic.filter.deck_id,
            without_deck: topic.filter.without_deck,
            q: topic.filter.q.clone(),
            player: topic.filter.player.clone(),
            tag: topic.filter.tag.clone(),
            topics: topic.filter.topics.clone(),
            game_plan: topic.filter.game_plan,
            comment: topic.filter.comment.clone(),
            position_id: topic.filter.position_id.clone(),
            kind: topic.filter.kind,
            status: topic.filter.status,
        };
        let tid = topic.id;
        div()
            .h_flex()
            .items_center()
            .gap(px(4.0))
            .px(px(8.0))
            .py(px(3.0))
            .rounded(px(6.0))
            .border_1()
            .border_color(palette.border)
            .bg(palette.surface_alt)
            .child(
                ActionButton::new(SharedString::from(format!("apply-topic-{tid}")))
                    .label(topic.name.clone())
                    .variant(ActionButtonVariant::Ghost)
                    .palette(palette)
                    .on_click(move |_, window, cx| {
                        let q = CardQuery {
                            after: filter_clone.after,
                            page: filter_clone.page,
                            limit: filter_clone.limit,
                            deck_id: filter_clone.deck_id,
                            without_deck: filter_clone.without_deck,
                            q: filter_clone.q.clone(),
                            player: filter_clone.player.clone(),
                            tag: filter_clone.tag.clone(),
                            topics: filter_clone.topics.clone(),
                            game_plan: filter_clone.game_plan,
                            comment: filter_clone.comment.clone(),
                            position_id: filter_clone.position_id.clone(),
                            kind: filter_clone.kind,
                            status: filter_clone.status,
                        };
                        apply_cb(q, window, cx)
                    }),
            )
            .child(
                ActionButton::new(SharedString::from(format!("delete-topic-{tid}")))
                    .icon(ActionIconName::Close)
                    .tooltip(I18n::t(locale, "card-practice", "deleteTopic"))
                    .variant(ActionButtonVariant::Ghost)
                    .dense_nav()
                    .palette(palette)
                    .on_click(move |_, window, cx| del_cb(tid, window, cx)),
            )
    }

    fn selection_bar(self) -> gpui_kit::Div {
        let Self {
            state,
            cb,
            palette,
            locale,
        } = self;
        let total_cards = state.card_page.as_ref().map_or(0, |p| p.total);
        let selection_bar = div()
            .h_flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .flex_shrink_0()
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_meta()
                            .tabular_nums()
                            .text_color(palette.muted)
                            .child(if state.counting {
                                I18n::t(locale, "study", "counting").to_owned()
                            } else {
                                I18n::format(
                                    locale,
                                    "card-search",
                                    "found",
                                    &[("count", total_cards.into())],
                                )
                            }),
                    )
                    .child({
                        let on_all = cb.on_select_all_page.clone();
                        ActionButton::new("cards-select-page")
                            .icon(ActionIconName::SelectAll)
                            .label(I18n::t(locale, "position-browser", "selectPage"))
                            .variant(ActionButtonVariant::Ghost)
                            .palette(palette)
                            .on_click(move |_, window, cx| on_all(window, cx))
                    }),
            );
        if state.selection.is_empty() {
            return selection_bar;
        }
        let selected = state.selection.ids();
        let practice = cb.on_practice_cards.clone();
        selection_bar
            .child(
                ActionButton::new("cards-practice-selection")
                    .label(I18n::t(locale, "study", "practiceSelection"))
                    .palette(palette)
                    .on_click(move |_, window, cx| practice(selected.clone(), window, cx)),
            )
            .child(self.selection_actions())
    }

    fn selection_actions(self) -> impl IntoElement + use<> {
        let Self {
            state,
            cb,
            palette,
            locale,
        } = self;
        let deck_uuid = state.selected_deck_uuid();
        let selected_count = state.selection.len();
        let on_add = cb.on_open_batch_action.clone();
        let on_move = cb.on_open_batch_action.clone();
        let on_rm = cb.on_open_batch_action.clone();
        let on_del = cb.on_open_batch_action.clone();
        let on_clear = cb.on_clear_selection.clone();
        let on_add_tag = cb.on_apply_tags.clone();
        let on_rm_tag = cb.on_apply_tags.clone();
        let tag_inp_add = state.edit_tag_input.clone();
        let tag_inp_rm = state.edit_tag_input.clone();

        div()
            .id("card-selection-actions")
            .test_support()
            .h_flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.0))
            .child(
                div()
                    .text_label()
                    .tabular_nums()
                    .text_color(palette.accent)
                    .child(format!("{selected_count}/{CARD_SELECTION_LIMIT}")),
            )
            .child(
                ActionButton::new("cards-batch-add")
                    .icon(ActionIconName::Add)
                    .label(I18n::t(locale, "deck-library", "addCards"))
                    .palette(palette)
                    .on_click(move |_, window, cx| on_add(BatchCardAction::AddToDeck, window, cx)),
            )
            .when(deck_uuid.is_some() && state.decks.len() >= 2, |this| {
                this.child(
                    ActionButton::new("cards-batch-move")
                        .icon(ActionIconName::Move)
                        .label(I18n::format(
                            locale,
                            "deck-library",
                            "move",
                            &[("count", Param::from(selected_count as i64))],
                        ))
                        .palette(palette)
                        .on_click(move |_, window, cx| {
                            on_move(BatchCardAction::MoveToDeck, window, cx)
                        }),
                )
            })
            .when(deck_uuid.is_some(), |this| {
                this.child(
                    ActionButton::new("cards-batch-remove")
                        .label(I18n::t(locale, "deck-library", "removeCards"))
                        .palette(palette)
                        .on_click(move |_, window, cx| {
                            on_rm(BatchCardAction::RemoveFromDeck, window, cx)
                        }),
                )
            })
            .child(
                ActionButton::new("cards-batch-delete")
                    .icon(ActionIconName::Delete)
                    .label(I18n::t(locale, "deck-library", "deleteCards"))
                    .danger()
                    .palette(palette)
                    .on_click(move |_, window, cx| {
                        on_del(BatchCardAction::DeletePermanently, window, cx)
                    }),
            )
            .child(
                div()
                    .w(px(120.0))
                    .child(Input::new(&state.edit_tag_input).id("batch-tag-input")),
            )
            .child(
                ActionButton::new("cards-tag-add")
                    .icon(ActionIconName::Tags)
                    .label(I18n::t(locale, "card-practice", "addTag"))
                    .palette(palette)
                    .on_click(move |_, window, cx| {
                        let tag = tag_inp_add.read(cx).value().trim().to_string();
                        if !tag.is_empty() {
                            on_add_tag(true, tag, window, cx);
                        }
                    }),
            )
            .child(
                ActionButton::new("cards-tag-remove")
                    .label(I18n::t(locale, "card-practice", "removeTag"))
                    .palette(palette)
                    .on_click(move |_, window, cx| {
                        let tag = tag_inp_rm.read(cx).value().trim().to_string();
                        if !tag.is_empty() {
                            on_rm_tag(false, tag, window, cx);
                        }
                    }),
            )
            .child(
                ActionButton::new("cards-selection-clear")
                    .icon(ActionIconName::Clear)
                    .variant(ActionButtonVariant::Ghost)
                    .dense_nav()
                    .palette(palette)
                    .on_click(move |_, window, cx| on_clear(window, cx)),
            )
    }

    fn card_list(self, cx: &App) -> gpui_kit::AnyElement {
        let Self {
            state,
            cb,
            palette,
            locale,
        } = self;
        // Card table list (50/page)
        let card_status = || {
            div()
                .id("study-card-browser-table")
                .test_support()
                .v_flex()
                .flex_1()
                .rounded(px(6.))
                .border_1()
                .border_color(palette.border)
                .bg(palette.surface)
        };
        if let Some(err) = &state.cards_error {
            let retry = cb.on_retry_decks.clone();
            card_status()
                .p(px(12.0))
                .child(
                    StatusBanner::new("cards-load-err", BannerKind::Error, err.clone())
                        .palette(palette)
                        .on_retry(I18n::t(locale, "study", "retry"), move |_, window, cx| {
                            retry(window, cx);
                        }),
                )
                .into_any_element()
        } else if (state.cards_loading || state.decks_loading) && state.card_page.is_none() {
            card_status()
                .p(px(20.0))
                .text_body()
                .text_color(palette.muted)
                .child(I18n::t(locale, "learning", "loading"))
                .into_any_element()
        } else if let Some(page_data) = &state.card_page {
            if page_data.items.is_empty() {
                card_status()
                    .p(px(12.0))
                    .child(
                        EmptyState::new(
                            "cards-empty-state",
                            I18n::t(locale, "learning", "title"),
                            I18n::t(locale, "card-search", "noResults"),
                        )
                        .icon(ActionIconName::Cards)
                        .palette(palette),
                    )
                    .into_any_element()
            } else {
                self.card_table(page_data, cx).into_any_element()
            }
        } else {
            card_status()
                .p(px(12.0))
                .child(
                    EmptyState::new(
                        "cards-disconnected-state",
                        I18n::t(locale, "learning", "title"),
                        I18n::t(locale, "learning", "description"),
                    )
                    .icon(ActionIconName::Cards)
                    .palette(palette),
                )
                .into_any_element()
        }
    }

    fn card_table(self, page_data: &CardPage, cx: &App) -> impl IntoElement + use<> {
        let Self {
            state,
            cb,
            palette,
            locale,
        } = self;
        let layout = table::Layout::new("study-card-browser-table", cx);
        let columns = layout.columns([
            (Fixed(22.), ""),
            (Fill(0.), I18n::t(locale, "learning", "question")),
            (Fixed(88.), I18n::t(locale, "card-search", "status")),
            (Fixed(64.), I18n::t(locale, "study", "reviewsColumn")),
            (Fixed(130.), I18n::t(locale, "learning", "tags")),
        ]);
        let table = table::sized(
            "study-card-browser-table",
            palette,
            columns.map(|(width, _)| width),
            6.,
        )
        .accessibility_label(I18n::t(locale, "study", "cards"))
        .row_count(page_data.items.len() + 1)
        .column_count(columns.len())
        .child(
            table::header("heading", palette)
                .child(
                    columns[0]
                        .0
                        .apply(layout.head(0, palette))
                        .aria_label(I18n::t(locale, "library", "selection")),
                )
                .children(
                    columns
                        .iter()
                        .enumerate()
                        .skip(1)
                        .map(|(idx, (width, label))| {
                            let reload = cb.on_select_page.clone();
                            width.apply(layout.heading_with(
                                table::head(idx + 1),
                                idx,
                                label,
                                palette,
                                move |window, cx| reload(1, window, cx),
                            ))
                        }),
                ),
        );
        let rows = CardRows {
            rows: state.rows(page_data, locale),
            columns,
            selection: state.selection.clone(),
            preview: state.preview_card_id,
            on_toggle: cb.on_toggle_card_select.clone(),
            on_show: cb.on_preview_card.clone(),
            now: chrono::Utc::now(),
            palette,
            locale,
        };
        let list =
            gpui_kit::uniform_list("study-card-rows", rows.rows.len(), move |range, _, _| {
                range.map(|idx| rows.row(idx)).collect()
            })
            .track_scroll(&state.row_scroll)
            .flex_1()
            .min_h_0()
            .w_full();
        div()
            .id("study-card-browser-scroll")
            .test_support()
            .w_full()
            .min_w_0()
            .max_w_full()
            .overflow_x_scroll()
            .flex_1()
            .min_h(px(144.0))
            .child(table.h_full().child(list))
    }

    /// Resizes the preview (`CTX_SPLITTER`, persists `LocalUiState::card_preview_width`).
    fn preview_splitter(self, dragging: bool) -> impl IntoElement + use<> {
        let Self {
            state,
            cb,
            palette,
            locale,
        } = self;
        let on_shrink = cb.on_adjust_preview_width.clone();
        let on_grow = cb.on_adjust_preview_width.clone();
        let on_drag = cb.on_start_preview_drag.clone();
        let on_reset = cb.on_reset_preview_width.clone();
        let splitter_focus = state.splitter_focus.clone();
        div()
            .id("card-preview-splitter")
            .test_support()
            .role(gpui_kit::accesskit::Role::Splitter)
            .aria_orientation(gpui_kit::accesskit::Orientation::Vertical)
            .aria_label(I18n::t(locale, "card-search", "resizePreview"))
            .key_context(CTX_SPLITTER)
            .track_focus(&state.splitter_focus.clone().tab_stop(true))
            .tab_index(0)
            .rounded(px(4.0))
            .border_1()
            .border_color(gpui_kit::hsla(0.0, 0.0, 0.0, 0.0))
            .focus_visible(move |s| s.border_2().border_color(palette.accent))
            .v_flex()
            .items_center()
            .justify_center()
            .gap(px(4.0))
            .w(px(28.0))
            .flex_shrink_0()
            .cursor(CursorStyle::ResizeLeftRight)
            .on_mouse_down(gpui_kit::MouseButton::Left, move |ev, window, cx| {
                splitter_focus.focus(window, cx);
                if ev.click_count >= 2 {
                    on_reset(window, cx);
                } else {
                    on_drag(f32::from(ev.position.x), window, cx);
                }
            })
            .child(
                ActionButton::new("card-preview-grow")
                    .icon(ActionIconName::Back)
                    .tooltip(I18n::t(locale, "card-search", "resizePreview"))
                    .variant(ActionButtonVariant::Ghost)
                    .dense_nav()
                    .palette(palette)
                    .on_click(move |_, window, cx| on_grow(40, window, cx)),
            )
            .child(
                div()
                    .id("card-preview-splitter-handle")
                    .flex_1()
                    .min_h(px(64.0))
                    .w(px(if dragging { 3.0 } else { 2.0 }))
                    .rounded(px(1.5))
                    .bg(if dragging {
                        palette.accent
                    } else {
                        palette.control_border
                    }),
            )
            .child(
                ActionButton::new("card-preview-shrink")
                    .icon(ActionIconName::Next)
                    .tooltip(I18n::t(locale, "card-search", "resizePreview"))
                    .variant(ActionButtonVariant::Ghost)
                    .dense_nav()
                    .palette(palette)
                    .on_click(move |_, window, cx| on_shrink(-40, window, cx)),
            )
    }

    fn preview_pane(self, viewport_width: f32) -> impl IntoElement + use<> {
        let Self {
            state,
            palette,
            locale,
            ..
        } = self;
        let preview_width = clamp_preview_width_for_viewport(state.preview_width, viewport_width);
        let preview_board_h = study_board_height_px((preview_width as f32 - 24.0).max(200.0));
        let mut preview_pane = div()
            .id("study-card-preview-pane")
            .min_h_0()
            .overflow_y_scroll()
            .test_support()
            .v_flex()
            .gap(px(10.0))
            .w(px(preview_width as f32))
            .flex_shrink_0()
            .p(px(12.0))
            .rounded(px(10.0))
            .border_1()
            .border_color(palette.border)
            .bg(palette.surface)
            .child(div().h_flex().items_center().justify_between().child(
                div().text_panel().text_color(palette.text).child(I18n::t(
                    locale,
                    "learning",
                    "cardPreview",
                )),
            ));

        let Some(item) = state.preview_item() else {
            return preview_pane.child(div().text_body().text_color(palette.muted).child(I18n::t(
                locale,
                "learning",
                "previewHint",
            )));
        };
        let card = &item.card;
        if card.kind != "anki"
            && let Some(pos) = &card.position
            && let Some(ctx_strip) = render_match_context_strip(
                "study-preview-match-context",
                pos,
                &card.players,
                &card.kind,
                card.source.as_ref().and_then(|s| s.xg2anki.as_ref()),
                card.game_plan,
                locale,
                palette,
            )
        {
            preview_pane = preview_pane.child(ctx_strip);
        }

        preview_pane = preview_pane
            .child(if card.kind == "anki" {
                state.preview_anki_view.clone().into_any_element()
            } else {
                div()
                    .id("study-preview-board-frame")
                    .test_support()
                    .h(px(preview_board_h))
                    .flex_shrink_0()
                    .w_full()
                    .rounded(px(8.0))
                    .overflow_hidden()
                    .border_1()
                    .border_color(palette.border)
                    .bg(palette.surface_alt)
                    .child(state.preview_board_view.clone())
                    .into_any_element()
            })
            .child(self.preview_actions(card))
            .child(self.preview_metadata(item));

        if let Some(ans) = &state.preview_answer {
            let best_str = ans
                .solution
                .as_ref()
                .and_then(|s| {
                    s.decision
                        .as_ref()
                        .map(|d| d.best.as_str())
                        .or_else(|| s.candidates.first().map(|c| c.notation.as_str()))
                })
                .unwrap_or("");
            if !best_str.is_empty() {
                preview_pane = preview_pane.child(
                    div()
                        .p(px(8.0))
                        .rounded(px(6.0))
                        .bg(palette.surface_alt)
                        .text_body()
                        .text_color(palette.text)
                        .child(format!(
                            "{}: {}",
                            I18n::t(locale, "learning", "best"),
                            localize_decision(locale, best_str)
                        )),
                );
            }
            if !ans.notes.trim().is_empty() {
                preview_pane = preview_pane.child(
                    div()
                        .text_meta()
                        .text_color(palette.muted)
                        .child(ans.notes.clone()),
                );
            }
        }
        preview_pane
    }

    fn preview_actions(self, card: &CardQuestion) -> gpui_kit::Div {
        let Self {
            state,
            cb,
            palette,
            locale,
        } = self;
        let card_id = card.id;
        let card_clone = card.clone();
        let on_reveal = cb.on_reveal_preview.clone();
        let on_pips = cb.on_open_pips_modal.clone();
        let on_score = cb.on_open_score_variants.clone();
        let on_open_analysis = cb.on_open_in_analysis.clone();
        let practice = cb.on_practice_cards.clone();
        let family = cb.on_family.clone();
        let analysis_source = AnalysisLink::from_card(card);
        div()
            .h_flex()
            .flex_wrap()
            .gap(px(6.0))
            .child(
                ActionButton::new("preview-show-answer")
                    .icon(ActionIconName::Solution)
                    .label(if state.preview_answer.is_some() {
                        I18n::t(locale, "study", "hideAnswer")
                    } else {
                        I18n::t(locale, "learning", "reveal")
                    })
                    .disabled(state.preview_answer_loading)
                    .palette(palette)
                    .on_click(move |_, window, cx| on_reveal(card_id, window, cx)),
            )
            .child(
                ActionButton::new("preview-review-card")
                    .icon(ActionIconName::Play)
                    .label(I18n::t(locale, "study", "practiceOne"))
                    .tab_stop()
                    .palette(palette)
                    .on_click(move |_, window, cx| practice(vec![card_id], window, cx)),
            )
            .when_some(card.position.as_ref(), |row, pos| {
                let id = pos.position_id.clone();
                row.child(
                    ActionButton::new("preview-family")
                        .label(I18n::t(locale, "study", "family"))
                        .tooltip(I18n::t(locale, "study", "familyHint"))
                        .palette(palette)
                        .on_click(move |_, window, cx| family(id.clone(), window, cx)),
                )
            })
            .when_some(analysis_source, |this, link| {
                this.child(
                    ActionButton::new("preview-open-analysis")
                        .icon(ActionIconName::Open)
                        .label(I18n::t(locale, "study", "openInAnalysis"))
                        .variant(ActionButtonVariant::Ghost)
                        .palette(palette)
                        .on_click(move |_, window, cx| on_open_analysis(link, window, cx)),
                )
            })
            .when(card.kind != "anki" && card.position.is_some(), |this| {
                this.child(
                    ActionButton::new("preview-pips-practice")
                        .label(I18n::t(locale, "card-practice", "pips"))
                        .palette(palette)
                        .on_click(move |_, window, cx| on_pips(card_clone.clone(), window, cx)),
                )
            })
            .when(
                matches!(card.kind.as_str(), "cube_offer" | "cube_response"),
                |this| {
                    this.child(
                        ActionButton::new("preview-score-variants")
                            .icon(ActionIconName::Double)
                            .label(I18n::t(locale, "card-practice", "score"))
                            .palette(palette)
                            .on_click(move |_, window, cx| on_score(card_id, window, cx)),
                    )
                },
            )
    }

    /// Card metadata: decks, tags, FSRS stats, and comment excerpt.
    fn preview_metadata(self, item: &CardBrowseItem) -> impl IntoElement + use<> {
        let Self {
            palette, locale, ..
        } = self;
        let all_tags = merged_card_tags(item);
        let mut meta_box = div()
            .id("study-preview-metadata")
            .test_support()
            .v_flex()
            .gap(px(6.0))
            .pt(px(8.0))
            .border_t_1()
            .border_color(palette.border);

        meta_box = meta_box.child(
            div()
                .text_micro()
                .tabular_nums()
                .text_color(palette.muted)
                .child(self.schedule_text(item)),
        );

        if !item.browse.decks.is_empty() {
            let mut decks_row = div()
                .h_flex()
                .flex_wrap()
                .items_center()
                .gap(px(4.0))
                .child(
                    div()
                        .text_micro()
                        .text_color(palette.muted)
                        .child(format!("{}:", I18n::t(locale, "deck-library", "decks"))),
                );
            for d in &item.browse.decks {
                decks_row = decks_row.child(
                    div()
                        .px(px(6.0))
                        .py(px(1.0))
                        .rounded(px(4.0))
                        .bg(palette.surface_alt)
                        .border_1()
                        .border_color(palette.border)
                        .text_micro()
                        .text_color(palette.text)
                        .child(d.name.clone()),
                );
            }
            meta_box = meta_box.child(decks_row);
        }

        if !all_tags.is_empty() {
            let mut tags_row = div()
                .id("study-preview-tags")
                .test_support()
                .h_flex()
                .flex_wrap()
                .items_center()
                .gap(px(4.0))
                .child(
                    div()
                        .text_micro()
                        .text_color(palette.muted)
                        .child(format!("{}:", I18n::t(locale, "learning", "tags"))),
                );
            for tag in &all_tags {
                tags_row = tags_row.child(
                    div()
                        .px(px(6.0))
                        .py(px(1.0))
                        .rounded(px(4.0))
                        .bg(palette.selected)
                        .text_micro()
                        .text_color(palette.accent)
                        .child(tag.clone()),
                );
            }
            meta_box = meta_box.child(tags_row);
        }

        if !item.browse.comment_excerpt.trim().is_empty() {
            meta_box = meta_box.child(
                div()
                    .id("study-preview-comment-excerpt")
                    .test_support()
                    .p(px(8.0))
                    .rounded(px(6.0))
                    .bg(palette.surface_alt)
                    .text_meta()
                    .text_color(palette.text)
                    .child(item.browse.comment_excerpt.clone()),
            );
        }
        meta_box
    }

    /// The origin of a card, its reviews and when it is due.
    fn schedule_text(self, item: &CardBrowseItem) -> String {
        let Self { locale, .. } = self;
        let card = &item.card;
        let mut fsrs_parts = vec![I18n::format(
            locale,
            "learning",
            "reviewCount",
            &[("count", Param::from(i64::from(card.review_count)))],
        )];
        if let Some(stability) = card.stability
            && stability > 0.0
        {
            fsrs_parts.push(format!(
                "S {}",
                format_interval(locale, (stability * 86_400.0).round() as i64)
            ));
        }
        fsrs_parts.push(match &item.browse.hold {
            Some(neondojo::learning::StudyHold::Suspended) => {
                I18n::t(locale, "study", "suspended").to_owned()
            }
            Some(neondojo::learning::StudyHold::BuriedUntil(date)) => I18n::format(
                locale,
                "study",
                "buriedUntil",
                &[("date", format_datetime_short_local(locale, *date).into())],
            ),
            None => I18n::format(
                locale,
                "learning",
                "nextDue",
                &[(
                    "date",
                    format_datetime_short_local(locale, card.due_at).into(),
                )],
            ),
        });
        fsrs_parts.insert(
            0,
            if card.source.as_ref().is_some_and(|s| s.xg2anki.is_some()) {
                "XG2Anki".to_owned()
            } else if card.kind == "anki" {
                "Anki".to_owned()
            } else {
                I18n::t(locale, "study", "original").to_owned()
            },
        );
        fsrs_parts.join(" · ")
    }

    fn notices(self) -> Vec<StatusBanner> {
        let Self {
            state,
            cb,
            palette,
            locale,
        } = self;
        let mut notices = Vec::new();
        if let Some(status) = &state.transfer_status {
            notices.push(
                StatusBanner::new(
                    "flashcards-transfer-status",
                    BannerKind::Success,
                    status.clone(),
                )
                .palette(palette),
            );
        }
        if let Some(err) = &state.decks_error {
            let on_retry = cb.on_retry_decks.clone();
            notices.push(
                StatusBanner::new("flashcards-decks-err", BannerKind::Error, err.clone())
                    .palette(palette)
                    .on_retry(I18n::t(locale, "study", "retry"), move |_, window, cx| {
                        on_retry(window, cx)
                    }),
            );
        }
        if let Some(err) = &state.transfer_error {
            notices.push(
                StatusBanner::new("flashcards-transfer-err", BannerKind::Error, err.clone())
                    .palette(palette),
            );
        }
        notices
    }

    fn deck_summary(self, deck: &Deck) -> gpui_kit::Div {
        let Self {
            palette, locale, ..
        } = self;
        div()
            .h_flex()
            .items_center()
            .gap(px(10.0))
            .text_meta()
            .text_color(palette.muted)
            .child(deck.name.clone())
            .child("·")
            .child(format_cards_count(locale, deck.card_count))
            .child("·")
            .child(I18n::format(
                locale,
                "study",
                "ready",
                &[(
                    "count",
                    format_int(locale, deck.today_due_count as i64).into(),
                )],
            ))
            .child(I18n::format(
                locale,
                "study",
                "queueDetails",
                &[
                    (
                        "reviews",
                        format_int(locale, deck.review_due_count as i64).into(),
                    ),
                    (
                        "new",
                        format_int(
                            locale,
                            deck.today_due_count.saturating_sub(deck.review_due_count) as i64,
                        )
                        .into(),
                    ),
                    (
                        "held",
                        format_int(
                            locale,
                            deck.due_count.saturating_sub(deck.today_due_count as i64),
                        )
                        .into(),
                    ),
                ],
            ))
    }
}

/// The visible page of cards, as the virtual list draws it.
struct CardRows {
    rows: BrowserRows,
    columns: [(table::ColumnWidth, &'static str); 5],
    selection: CardSelectionSet,
    preview: Option<Uuid>,
    on_toggle: UiCallback<SelectedCardMeta>,
    on_show: UiCallback<Uuid>,
    now: chrono::DateTime<chrono::Utc>,
    palette: NeonPalette,
    locale: Locale,
}

impl CardRows {
    fn row(&self, idx: usize) -> gpui_kit::base::TableRow {
        let palette = self.palette;
        let locale = self.locale;
        let cell = table::cells(&self.columns);
        let row = &self.rows[idx];
        let meta = row.meta.clone();
        let card_id = meta.id;
        let checked = self.selection.contains(card_id);
        let active = self.preview == Some(card_id);
        let on_toggle = self.on_toggle.clone();
        let on_prev = self.on_show.clone();
        let hover_bg = palette.surface_alt;
        let position_summary = row.summary.clone();
        let all_tags = &row.tags;
        let (due_label, due_tone) = match &row.hold {
            Some(neondojo::learning::StudyHold::Suspended) => (
                I18n::t(locale, "study", "suspended").to_owned(),
                DueBadgeTone::Upcoming,
            ),
            Some(neondojo::learning::StudyHold::BuriedUntil(_)) => (
                I18n::t(locale, "study", "buried").to_owned(),
                DueBadgeTone::Upcoming,
            ),
            None => format_card_due_badge(row.reviews, row.due, self.now, locale),
        };
        let (due_fg, due_bg) = match due_tone {
            DueBadgeTone::New => (palette.accent, palette.selected),
            DueBadgeTone::DueNow => (palette.warning_text, palette.warning_bg),
            DueBadgeTone::Upcoming => (palette.muted, palette.surface_alt),
        };
        // Only two lines fit the fixed row. Keep the count outside the wrap.
        const MAX_VISIBLE_TAGS: usize = 2;
        let mut chips = div()
            .h_flex()
            .min_w_0()
            .flex_wrap()
            .gap(px(3.0))
            .overflow_hidden();
        for tag in all_tags.iter().take(MAX_VISIBLE_TAGS) {
            chips = chips.child(
                div()
                    .text_micro()
                    .truncate()
                    .px(px(5.0))
                    .py(px(1.0))
                    .rounded(px(4.0))
                    .bg(palette.surface_alt)
                    .border_1()
                    .border_color(palette.border)
                    .text_color(palette.muted)
                    .child(tag.clone()),
            );
        }
        let mut tags_cell = cell(5).h_flex().gap(px(3.0)).child(chips);
        if all_tags.len() > MAX_VISIBLE_TAGS {
            tags_cell = tags_cell.child(
                div()
                    .flex_shrink_0()
                    .text_micro()
                    .text_color(palette.muted)
                    .child(format!("+{}", all_tags.len() - MAX_VISIBLE_TAGS)),
            );
        }

        table::row(
            SharedString::from(format!("card-row-{card_id}")),
            idx + 2,
            palette,
        )
        .h(px(56.))
        .overflow_hidden()
        .aria_selected(active)
        .bg(if active {
            palette.selected
        } else {
            palette.surface
        })
        .cursor_pointer()
        .hover(move |s| s.bg(hover_bg))
        .on_click(move |_, window, cx| on_prev(card_id, window, cx))
        .child(
            cell(1).child(
                Checkbox::new(SharedString::from(format!("card-select-{card_id}")))
                    .checked(checked)
                    .accessibility_label(I18n::format(
                        locale,
                        "library",
                        "select",
                        &[("name", position_summary.as_str().into())],
                    ))
                    .on_change(move |_, window, cx| {
                        cx.stop_propagation();
                        on_toggle(meta.clone(), window, cx);
                    }),
            ),
        )
        .child(
            cell(2)
                .v_flex()
                .gap(px(2.0))
                .child(
                    div()
                        .text_table()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(palette.text)
                        .truncate()
                        .child(position_summary),
                )
                .child(
                    div()
                        .text_meta()
                        .text_color(palette.muted)
                        .truncate()
                        .child(row.subtitle.clone()),
                ),
        )
        .child(
            cell(3).h_flex().items_center().child(
                div()
                    .px(px(6.0))
                    .py(px(1.0))
                    .rounded(px(4.0))
                    .bg(due_bg)
                    .text_micro()
                    .font_weight(FontWeight::MEDIUM)
                    .tabular_nums()
                    .text_color(due_fg)
                    .child(due_label),
            ),
        )
        .child(
            cell(4)
                .text_right()
                .tabular_nums()
                .text_meta()
                .text_color(palette.muted)
                .child(format_int(locale, i64::from(row.reviews))),
        )
        .child(tags_cell)
    }
}
