//! Settings → Board section (`BoardSettingsSection.tsx`).
//!
//! Two-column desktop layout matching `BoardSettingsSection.tsx`:
//! - Left: independently scrollable 2-column `BoardGalleryTile` grid covering
//!   all 9 built-in miniature board previews and any discovered BGBlitz ZIPs.
//! - Right (always visible, never scrolls out of view): selected theme header,
//!   3 compact dropdown pickers for Checkers, Doubling cube, and Dice in a
//!   single row, and a large live GPU `BoardView` preview directly underneath
//!   showing both dice colors, bar/bear-off checkers, and the doubling cube.

use crate::i18n::current_locale;
use crate::theme::{NeonPalette, NeonTypographyExt};
use crate::ui::icons::{ActionIconName, action_icon};
use gpui_kit::{
    App, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, TestSupportExt, Window, base::StyledExt, div,
    prelude::FluentBuilder, px,
};
use neondojo::configuration::ConfigurationAppearance;
use neondojo_board::{
    BgBlitzThemeEntry, BoardGalleryTile, BoardPosition, BoardThemeConfig, BoardView,
    BuiltInThemeId, MATCH_BOARD_DICE,
};
use neondojo_i18n::{I18n, Param};
use std::rc::Rc;

pub type BoardThemeHandler = Rc<dyn Fn(String, &mut Window, &mut App) + 'static>;
pub type OptionalThemeHandler = Rc<dyn Fn(Option<String>, &mut Window, &mut App) + 'static>;
pub type BoardPickerHandler =
    Rc<dyn Fn(Option<BoardArtworkPicker>, &mut Window, &mut App) + 'static>;

/// Which independent artwork dropdown menu is currently open in Settings → Board.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoardArtworkPicker {
    Checkers,
    Cube,
    Dice,
}

/// Callbacks mutating independent board artwork slots and dropdown state.
#[derive(Clone)]
pub struct BoardSectionCallbacks {
    pub on_import: super::engines::EngineActionHandler,
    pub on_remove: BoardThemeHandler,
    pub theme_file_status: Option<String>,
    pub changing_theme_files: bool,
    pub on_board_theme: BoardThemeHandler,
    pub on_checker_theme: OptionalThemeHandler,
    pub on_cube_theme: OptionalThemeHandler,
    pub on_dice_theme: OptionalThemeHandler,
    pub on_toggle_picker: BoardPickerHandler,
}

/// Converts [`ConfigurationAppearance`] into [`neondojo_board::BoardThemeConfig`].
pub fn appearance_to_board_config(appearance: &ConfigurationAppearance) -> BoardThemeConfig {
    BoardThemeConfig {
        board_theme: appearance.board_theme.clone(),
        checker_theme: appearance.checker_theme.clone(),
        cube_theme: appearance.cube_theme.clone(),
        dice_theme: appearance.dice_theme.clone(),
    }
}

/// Fixed legal GNUbg preview position matching `BoardSettingsSection.tsx` with
/// checkers on points, on both bars, and borne off on both sides.
pub fn preview_board_position() -> BoardPosition {
    BoardPosition {
        board: [
            -1, -1, 0, 0, 0, 0, 5, 0, 3, 0, 0, 0, -4, 4, 0, 0, 0, -3, 0, -5, 0, 0, 0, 0, 1, 1,
        ],
        dice: vec![3, 2],
        gnubg_match_id: "EYHpACAAGAAE".to_string(),
        ..BoardPosition::default()
    }
}

fn builtin_theme_label(id: BuiltInThemeId) -> &'static str {
    match id {
        BuiltInThemeId::Forest => "Forest",
        BuiltInThemeId::Walnut => "Walnut",
        BuiltInThemeId::Slate => "Slate",
        BuiltInThemeId::Moonstone => "Moonstone",
        BuiltInThemeId::Viridian => "Viridian",
        BuiltInThemeId::TerraRossa => "Terra Rossa",
        BuiltInThemeId::Ion => "Ion",
        BuiltInThemeId::Pelagic => "Pelagic",
        BuiltInThemeId::Carbon => "Carbon",
    }
}

fn resolve_theme_label(id: &str, theme_options: &[(String, SharedString)]) -> SharedString {
    theme_options
        .iter()
        .find(|(opt_id, _)| opt_id == id)
        .map(|(_, label)| label.clone())
        .unwrap_or_else(|| SharedString::from(id.to_string()))
}

type PickerSelectHandler = Rc<dyn Fn(&mut Window, &mut App) + 'static>;

struct PickerOption {
    element_id: SharedString,
    label: SharedString,
    active: bool,
    on_select: PickerSelectHandler,
}

struct PickerTriggerProps {
    slot: BoardArtworkPicker,
    element_id: &'static str,
    field_label: &'static str,
    current_value: SharedString,
    is_open: bool,
    disabled: bool,
    palette: NeonPalette,
    on_toggle: BoardPickerHandler,
}

fn render_picker_trigger(props: PickerTriggerProps) -> impl IntoElement {
    let PickerTriggerProps {
        slot,
        element_id,
        field_label,
        current_value,
        is_open,
        disabled,
        palette,
        on_toggle,
    } = props;
    let border_color = if is_open {
        palette.accent
    } else {
        palette.control_border
    };
    let chevron = if is_open {
        ActionIconName::Expand
    } else {
        ActionIconName::Collapse
    };

    div()
        .v_flex()
        .flex_1()
        .min_w(px(0.0))
        .gap(px(4.0))
        .child(
            div()
                .text_meta()
                .text_color(palette.muted)
                .overflow_hidden()
                .whitespace_nowrap()
                .child(field_label),
        )
        .child(
            div()
                .id(element_id)
                .test_support()
                .h_flex()
                .items_center()
                .justify_between()
                .gap(px(6.0))
                .h(px(30.0))
                .px(px(8.0))
                .rounded(px(6.0))
                .border_1()
                .border_color(border_color)
                .bg(if is_open {
                    palette.selected
                } else {
                    palette.surface
                })
                .when(!disabled, |this| {
                    this.cursor_pointer()
                        .hover(|s| s.border_color(palette.accent))
                        .on_click(move |_, window, cx| {
                            on_toggle(if is_open { None } else { Some(slot) }, window, cx);
                        })
                })
                .when(disabled, |this| this.opacity(0.55))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .text_table()
                        .text_color(palette.text)
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .child(current_value),
                )
                .child(action_icon(chevron, 13.0, palette.muted)),
        )
}

fn render_picker_menu(
    slot: BoardArtworkPicker,
    options: Vec<PickerOption>,
    palette: NeonPalette,
    on_close: BoardPickerHandler,
) -> impl IntoElement {
    let mut list = div()
        .id(match slot {
            BoardArtworkPicker::Checkers => "settings-picker-menu-checkers",
            BoardArtworkPicker::Cube => "settings-picker-menu-cube",
            BoardArtworkPicker::Dice => "settings-picker-menu-dice",
        })
        .test_support()
        .v_flex()
        .gap(px(2.0))
        .w(px(224.0))
        .max_h(px(290.0))
        .overflow_y_scroll()
        .p(px(4.0))
        .rounded(px(8.0))
        .border_1()
        .border_color(palette.control_border)
        .bg(palette.surface)
        .shadow_lg();

    for opt in options {
        let on_select = opt.on_select;
        let close = on_close.clone();
        list = list.child(
            div()
                .id(opt.element_id)
                .test_support()
                .h_flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .px(px(8.0))
                .py(px(5.0))
                .rounded(px(5.0))
                .cursor_pointer()
                .bg(if opt.active {
                    palette.selected
                } else {
                    gpui_kit::Hsla::transparent_black()
                })
                .hover(|s| s.bg(palette.surface_alt))
                .on_click(move |_, window, cx| {
                    on_select(window, cx);
                    close(None, window, cx);
                })
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .text_table()
                        .when(opt.active, |d| d.font_weight(FontWeight::SEMIBOLD))
                        .text_color(if opt.active {
                            palette.accent
                        } else {
                            palette.text
                        })
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .child(opt.label),
                )
                .when(opt.active, |this| {
                    this.child(action_icon(ActionIconName::Confirm, 13.0, palette.accent))
                }),
        );
    }

    let menu_anchor = match slot {
        BoardArtworkPicker::Checkers => div().absolute().top(px(94.0)).left(px(12.0)).child(list),
        BoardArtworkPicker::Cube => div().absolute().top(px(94.0)).left(px(110.0)).child(list),
        BoardArtworkPicker::Dice => div().absolute().top(px(94.0)).right(px(12.0)).child(list),
    };

    div()
        .id("settings-board-picker-backdrop")
        .absolute()
        .inset_0()
        .on_click(move |_, window, cx| on_close(None, window, cx))
        .child(menu_anchor)
}

/// Renders Settings → Board with an independently scrollable gallery on the left
/// and a pinned live `BoardView` + compact Checkers/Cube/Dice dropdowns on the right.
#[allow(clippy::too_many_arguments)]
pub fn render_board_section(
    appearance: &ConfigurationAppearance,
    preview_board: &Entity<BoardView>,
    bgblitz_themes: &[BgBlitzThemeEntry],
    open_picker: Option<BoardArtworkPicker>,
    disabled: bool,
    palette: NeonPalette,
    cb: BoardSectionCallbacks,
    cx: &App,
) -> impl IntoElement {
    let disabled = disabled || cb.changing_theme_files;
    let locale = current_locale(cx);
    let follow_board = I18n::t(locale, "settings", "followBoard");
    let follow_checkers = I18n::t(locale, "settings", "followCheckers");

    let mut theme_options: Vec<(String, SharedString)> = BuiltInThemeId::ALL
        .into_iter()
        .map(|id| {
            (
                id.as_str().to_string(),
                SharedString::from(builtin_theme_label(id)),
            )
        })
        .collect();
    for entry in bgblitz_themes {
        theme_options.push((entry.id.clone(), SharedString::from(entry.name.clone())));
    }

    let selected_board_name = resolve_theme_label(&appearance.board_theme, &theme_options);
    let preview_title = I18n::format(
        locale,
        "settings",
        "preview",
        &[("theme", Param::from(selected_board_name.as_ref()))],
    );

    let checker_label = match appearance.checker_theme.as_deref() {
        None => SharedString::from(follow_board),
        Some(id) => resolve_theme_label(id, &theme_options),
    };
    let cube_label = match appearance.cube_theme.as_deref() {
        None => SharedString::from(follow_board),
        Some(id) => resolve_theme_label(id, &theme_options),
    };
    let dice_label = match appearance.dice_theme.as_deref() {
        None => SharedString::from(follow_checkers),
        Some(id) if id == MATCH_BOARD_DICE => SharedString::from(follow_board),
        Some(id) => resolve_theme_label(id, &theme_options),
    };

    let selected_badge = Some((
        SharedString::from(I18n::t(locale, "settings", "selected")),
        palette.accent_text,
    ));

    // Left column (1fr): independently scrollable 2-column gallery matching `settings.css`.
    let mut gallery_grid = div().flex().flex_row().flex_wrap().gap(px(10.0));
    for builtin in BuiltInThemeId::ALL {
        let id = builtin.as_str().to_string();
        let selected = appearance.board_theme == id;
        let on_board = cb.on_board_theme.clone();
        let target = id.clone();
        let tile = BoardGalleryTile {
            theme_id: id.clone(),
            label: SharedString::from(builtin_theme_label(builtin)),
            selected,
            bgblitz_entry: None,
            accent: palette.accent,
            border: palette.border,
            surface_selected: palette.selected,
        };
        gallery_grid = gallery_grid.child(
            div()
                .id(SharedString::from(format!("settings-board-tile-wrap-{id}")))
                .w(px(130.0))
                .cursor_pointer()
                .on_click(move |_, window, cx| {
                    if !disabled {
                        on_board(target.clone(), window, cx);
                    }
                })
                .child(tile.render_element_with_badge(
                    SharedString::from(format!("board-gallery-{id}")),
                    selected_badge.clone(),
                )),
        );
    }

    for entry in bgblitz_themes {
        let id = entry.id.clone();
        let selected = appearance.board_theme == id;
        let on_board = cb.on_board_theme.clone();
        let target = id.clone();
        let tile = BoardGalleryTile {
            theme_id: id.clone(),
            label: SharedString::from(entry.name.clone()),
            selected,
            bgblitz_entry: Some(entry.clone()),
            accent: palette.accent,
            border: palette.border,
            surface_selected: palette.selected,
        };
        let remove = cb.on_remove.clone();
        let remove_id = id.clone();
        gallery_grid = gallery_grid.child(
            div()
                .v_flex()
                .w(px(130.0))
                .gap(px(2.0))
                .child(
                    div()
                        .id(SharedString::from(format!("settings-board-tile-wrap-{id}")))
                        .cursor_pointer()
                        .on_click(move |_, window, cx| {
                            if !disabled {
                                on_board(target.clone(), window, cx);
                            }
                        })
                        .child(tile.render_element_with_badge(
                            SharedString::from(format!("board-gallery-{id}")),
                            selected_badge.clone(),
                        )),
                )
                .child(
                    crate::ui::action_button::ActionButton::new(SharedString::from(format!(
                        "settings-remove-{id}"
                    )))
                    .label(I18n::t(locale, "settings", "removeTheme"))
                    .palette(palette)
                    .disabled(disabled)
                    .on_click(move |_, window, cx| remove(remove_id.clone(), window, cx)),
                ),
        );
    }

    let import = crate::ui::action_button::ActionButton::new("settings-import-themes")
        .label(I18n::t(locale, "settings", "importThemes"))
        .palette(palette)
        .disabled(disabled)
        .on_click(move |_, window, cx| (cb.on_import)(window, cx));
    let left_gallery = div()
        .v_flex()
        .w(px(282.0))
        .flex_shrink_0()
        .h_full()
        .min_h(px(0.0))
        .gap(px(6.0))
        .child(
            div()
                .text_label()
                .text_color(palette.muted)
                .child(I18n::t(locale, "settings", "gallery")),
        )
        .child(import)
        .when_some(cb.theme_file_status, |view, message| {
            view.child(div().text_meta().child(message))
        })
        .child(
            div()
                .id("settings-board-gallery-scroll")
                .test_support()
                .flex_1()
                .min_h(px(0.0))
                .overflow_y_scroll()
                .pr(px(4.0))
                .child(gallery_grid),
        );

    // Right column: pinned live preview card with 3 compact dropdown pickers above the board.
    let picker_row = div()
        .h_flex()
        .w_full()
        .gap(px(8.0))
        .child(render_picker_trigger(PickerTriggerProps {
            slot: BoardArtworkPicker::Checkers,
            element_id: "settings-picker-checkers",
            field_label: I18n::t(locale, "profile", "checker_theme"),
            current_value: checker_label,
            is_open: open_picker == Some(BoardArtworkPicker::Checkers),
            disabled,
            palette,
            on_toggle: cb.on_toggle_picker.clone(),
        }))
        .child(render_picker_trigger(PickerTriggerProps {
            slot: BoardArtworkPicker::Cube,
            element_id: "settings-picker-cube",
            field_label: I18n::t(locale, "profile", "cube_theme"),
            current_value: cube_label,
            is_open: open_picker == Some(BoardArtworkPicker::Cube),
            disabled,
            palette,
            on_toggle: cb.on_toggle_picker.clone(),
        }))
        .child(render_picker_trigger(PickerTriggerProps {
            slot: BoardArtworkPicker::Dice,
            element_id: "settings-picker-dice",
            field_label: I18n::t(locale, "profile", "dice_theme"),
            current_value: dice_label,
            is_open: open_picker == Some(BoardArtworkPicker::Dice),
            disabled,
            palette,
            on_toggle: cb.on_toggle_picker.clone(),
        }));

    let open_menu = open_picker.filter(|_| !disabled).map(|slot| {
        let mut options = Vec::new();
        match slot {
            BoardArtworkPicker::Checkers => {
                let on_pick = cb.on_checker_theme.clone();
                options.push(PickerOption {
                    element_id: "settings-checker-match-board".into(),
                    label: SharedString::from(follow_board),
                    active: appearance.checker_theme.is_none(),
                    on_select: Rc::new(move |window, cx| on_pick(None, window, cx)),
                });
                for (id, label) in &theme_options {
                    let on_pick = cb.on_checker_theme.clone();
                    let target = id.clone();
                    options.push(PickerOption {
                        element_id: SharedString::from(format!("settings-checker-{id}")),
                        label: label.clone(),
                        active: appearance.checker_theme.as_deref() == Some(id.as_str()),
                        on_select: Rc::new(move |window, cx| {
                            on_pick(Some(target.clone()), window, cx);
                        }),
                    });
                }
            }
            BoardArtworkPicker::Cube => {
                let on_pick = cb.on_cube_theme.clone();
                options.push(PickerOption {
                    element_id: "settings-cube-match-board".into(),
                    label: SharedString::from(follow_board),
                    active: appearance.cube_theme.is_none(),
                    on_select: Rc::new(move |window, cx| on_pick(None, window, cx)),
                });
                for (id, label) in &theme_options {
                    let on_pick = cb.on_cube_theme.clone();
                    let target = id.clone();
                    options.push(PickerOption {
                        element_id: SharedString::from(format!("settings-cube-{id}")),
                        label: label.clone(),
                        active: appearance.cube_theme.as_deref() == Some(id.as_str()),
                        on_select: Rc::new(move |window, cx| {
                            on_pick(Some(target.clone()), window, cx);
                        }),
                    });
                }
            }
            BoardArtworkPicker::Dice => {
                let on_match_board = cb.on_dice_theme.clone();
                options.push(PickerOption {
                    element_id: "settings-dice-match-board".into(),
                    label: SharedString::from(follow_board),
                    active: appearance.dice_theme.as_deref() == Some(MATCH_BOARD_DICE),
                    on_select: Rc::new(move |window, cx| {
                        on_match_board(Some(MATCH_BOARD_DICE.to_string()), window, cx);
                    }),
                });
                let on_match_checkers = cb.on_dice_theme.clone();
                options.push(PickerOption {
                    element_id: "settings-dice-match-checkers".into(),
                    label: SharedString::from(follow_checkers),
                    active: appearance.dice_theme.is_none(),
                    on_select: Rc::new(move |window, cx| on_match_checkers(None, window, cx)),
                });
                for (id, label) in &theme_options {
                    let on_pick = cb.on_dice_theme.clone();
                    let target = id.clone();
                    options.push(PickerOption {
                        element_id: SharedString::from(format!("settings-dice-{id}")),
                        label: label.clone(),
                        active: appearance.dice_theme.as_deref() == Some(id.as_str()),
                        on_select: Rc::new(move |window, cx| {
                            on_pick(Some(target.clone()), window, cx);
                        }),
                    });
                }
            }
        }
        render_picker_menu(slot, options, palette, cb.on_toggle_picker.clone())
    });

    let right_preview = div()
        .id("settings-board-preview-pane")
        .test_support()
        .relative()
        .v_flex()
        .flex_1()
        .min_w(px(0.0))
        .h_full()
        .min_h(px(0.0))
        .gap(px(10.0))
        .p(px(14.0))
        .rounded(px(12.0))
        .border_1()
        .border_color(palette.border)
        .bg(palette.surface_alt)
        .child(
            div()
                .text_panel()
                .text_color(palette.text)
                .child(preview_title),
        )
        .child(picker_row)
        .child(
            div()
                .flex_1()
                .min_h(px(300.0))
                .w_full()
                .child(preview_board.clone()),
        )
        .when_some(open_menu, |this, menu| this.child(menu));

    div()
        .id("settings-section-board")
        .test_support()
        .v_flex()
        .h_full()
        .min_h(px(0.0))
        .gap(px(10.0))
        .child(div().text_meta().text_color(palette.muted).child(I18n::t(
            locale,
            "settings",
            "boardHelp",
        )))
        .child(
            div()
                .h_flex()
                .flex_1()
                .min_h(px(0.0))
                .w_full()
                .gap(px(20.0))
                .items_stretch()
                .child(left_gallery)
                .child(right_preview),
        )
}

impl super::SettingsDialogView {
    fn finish_theme_change(&mut self, status: Option<String>, cx: &mut gpui_kit::Context<Self>) {
        self.changing_theme_files = false;
        self.theme_file_status = status;
        if let Some(app) = cx.try_global::<crate::app_context::DesktopAppContext>()
            && let Ok(atlas) = app.board_atlas.lock()
        {
            self.bgblitz_themes = atlas.bgblitz_entries().into_iter().cloned().collect();
        }
        cx.notify();
    }

    pub(super) fn import_themes(&mut self, cx: &mut gpui_kit::Context<Self>) {
        let Some(app) = cx.try_global::<crate::app_context::DesktopAppContext>() else {
            return;
        };
        let Some(directory) = app.bootstrap.custom_themes_dir.clone() else {
            return;
        };
        let atlas = app.board_atlas.clone();
        let locale = current_locale(cx);
        let prompt = cx.prompt_for_paths(gpui_kit::PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(I18n::t(locale, "settings", "importThemes").into()),
        });
        self.changing_theme_files = true;
        self.theme_file_status = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let selection = prompt.await;
            let mut message = None;
            let mut imported = false;
            if let Ok(Ok(Some(paths))) = selection {
                let (entries, failures) = cx
                    .background_executor()
                    .spawn(async move {
                        let mut entries = Vec::new();
                        let mut failures = Vec::new();
                        for path in paths {
                            match neondojo_board::import_bgblitz_theme(&path, &directory) {
                                Ok(entry) => entries.push(entry),
                                Err(err) => failures.push(format!(
                                    "{} ({err})",
                                    path.file_name().unwrap_or_default().to_string_lossy()
                                )),
                            }
                        }
                        (entries, failures)
                    })
                    .await;
                message = Some(format!(
                    "{} {}. {}",
                    I18n::t(locale, "settings", "themesImported"),
                    entries.len(),
                    failures.join(", ")
                ));
                if let Ok(mut atlas) = atlas.lock() {
                    imported = !entries.is_empty();
                    for entry in entries {
                        atlas.install_bgblitz_entry(entry);
                    }
                }
            } else if !matches!(selection, Ok(Ok(None))) {
                message = Some(I18n::t(locale, "settings", "themePickerFailed").into());
            }
            if imported {
                cx.update(neondojo_board::BoardAtlasGeneration::bump);
            }
            let _ = this.update(cx, |view, cx| view.finish_theme_change(message, cx));
        })
        .detach();
    }
}

#[cfg(target_os = "macos")]
pub(super) fn trash_theme_zip(path: &std::path::Path) -> anyhow::Result<()> {
    use objc2_foundation::{NSFileManager, NSURL};
    let url = NSURL::from_file_path(path).ok_or_else(|| anyhow::anyhow!("Invalid ZIP path"))?;
    NSFileManager::defaultManager()
        .trashItemAtURL_resultingItemURL_error(&url, None)
        .map_err(|error| anyhow::anyhow!("{error}"))
}

#[cfg(not(target_os = "macos"))]
pub(super) fn trash_theme_zip(_: &std::path::Path) -> anyhow::Result<()> {
    anyhow::bail!("Moving theme files to the Trash requires macOS")
}

impl super::SettingsDialogView {
    pub(super) fn remove_theme(
        &mut self,
        id: String,
        window: &mut Window,
        cx: &mut gpui_kit::Context<Self>,
        trash: impl FnOnce(&std::path::Path) -> anyhow::Result<()> + Send + 'static,
    ) {
        if self.changing_theme_files {
            return;
        }
        let Some(entry) = self.bgblitz_themes.iter().find(|entry| entry.id == id) else {
            return;
        };
        let locale = current_locale(cx);
        if [
            &self.draft.saved_config.appearance,
            &self.draft.draft_config.appearance,
        ]
        .iter()
        .any(|a| {
            a.board_theme == id
                || [&a.checker_theme, &a.cube_theme, &a.dice_theme]
                    .iter()
                    .any(|slot| slot.as_deref() == Some(id.as_str()))
        }) {
            self.theme_file_status = Some(I18n::t(locale, "settings", "themeInUse").to_owned());
            cx.notify();
            return;
        }
        let Some(app) = cx.try_global::<crate::app_context::DesktopAppContext>() else {
            return;
        };
        let Some(directory) = app.bootstrap.custom_themes_dir.clone() else {
            return;
        };
        let atlas = app.board_atlas.clone();
        let zip = entry.zip_path.clone();
        let detail = I18n::format(
            locale,
            "settings",
            "removeThemeDetail",
            &[("path", Param::from(zip.to_string_lossy().as_ref()))],
        );
        let choice = window.prompt(
            gpui_kit::PromptLevel::Warning,
            I18n::t(locale, "settings", "removeTheme"),
            Some(&detail),
            &[
                gpui_kit::PromptButton::cancel(I18n::t(locale, "profile", "cancel")),
                gpui_kit::PromptButton::new(I18n::t(locale, "settings", "trashTheme")),
            ],
            cx,
        );
        self.changing_theme_files = true;
        self.theme_file_status = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let mut status = None;
            if choice.await == Ok(1) {
                let result = cx
                    .background_executor()
                    .spawn(async move {
                        anyhow::ensure!(
                            zip.parent() == Some(directory.as_path())
                                && zip
                                    .extension()
                                    .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
                                && zip.symlink_metadata()?.is_file(),
                            "Expected an installed ZIP file"
                        );
                        trash(&zip)
                    })
                    .await;
                status = Some(match result {
                    Ok(()) => {
                        if let Ok(mut atlas) = atlas.lock() {
                            atlas.remove_bgblitz_entry(&id);
                        }
                        cx.update(neondojo_board::BoardAtlasGeneration::bump);
                        I18n::t(locale, "settings", "themeRemoved").to_owned()
                    }
                    Err(error) => I18n::format(
                        locale,
                        "settings",
                        "removeThemeFailed",
                        &[("error", Param::from(error.to_string().as_str()))],
                    )
                    .to_string(),
                });
            }
            let _ = this.update(cx, |view, cx| view.finish_theme_change(status, cx));
        })
        .detach();
    }
}
