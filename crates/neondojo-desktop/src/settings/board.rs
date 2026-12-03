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
use crate::ui::banners::{BannerKind, StatusBanner};
use crate::ui::searchable_select::searchable_select;
use gpui_kit::component::searchable_list::SearchableListItem;
use gpui_kit::component::slider::{Slider, SliderState};
use gpui_kit::{
    App, Context, Entity, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, TestSupportExt, Window, base::StyledExt, div,
    prelude::FluentBuilder, px, rgb,
};
use neondojo::configuration::ConfigurationAppearance;
use neondojo_board::{
    BgBlitzThemeEntry, BgBlitzThemeScanWarning, BoardGalleryTile, BoardPosition, BoardThemeConfig,
    BoardView, BuiltInThemeId, MATCH_BOARD_DICE, MovePreviewArrowColor, MovePreviewStep,
};
use neondojo_i18n::{I18n, Param};
use std::rc::Rc;

pub type BoardThemeHandler = Rc<dyn Fn(String, &mut Window, &mut App) + 'static>;
/// Callbacks mutating independent board artwork slots and dropdown state.
#[derive(Clone)]
pub struct BoardSectionCallbacks {
    pub on_import: super::engines::EngineActionHandler,
    pub on_remove: BoardThemeHandler,
    pub gallery_scroll: gpui_kit::ScrollHandle,
    pub theme_file_status: Option<String>,
    pub changing_theme_files: bool,
    pub on_board_theme: BoardThemeHandler,
    pub on_arrow_color: BoardThemeHandler,
}

/// Converts [`ConfigurationAppearance`] into [`neondojo_board::BoardThemeConfig`].
pub fn appearance_to_board_config(appearance: &ConfigurationAppearance) -> BoardThemeConfig {
    BoardThemeConfig {
        board_theme: appearance.board_theme.clone(),
        checker_theme: appearance.checker_theme.clone(),
        cube_theme: appearance.cube_theme.clone(),
        dice_theme: appearance.dice_theme.clone(),
        move_preview_arrow_color: appearance.move_preview_arrow_color.clone(),
        move_preview_arrow_opacity: appearance.move_preview_arrow_opacity,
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

/// Two-step chained move preview (`13 → 10` and `10 → 8` for dice `3, 2`) displayed
/// on the Settings → Board preview board to demonstrate arrow color and opacity live.
pub fn preview_arrow_demo_steps() -> Vec<MovePreviewStep> {
    vec![
        MovePreviewStep {
            from: 13,
            to: 10,
            die: 3,
            hit: false,
        },
        MovePreviewStep {
            from: 10,
            to: 8,
            die: 2,
            hit: false,
        },
    ]
}

#[derive(Clone, Hash)]
struct ArtworkOption {
    id: Option<String>,
    label: SharedString,
}

impl SearchableListItem for ArtworkOption {
    type Value = Option<String>;

    fn title(&self) -> SharedString {
        self.label.clone()
    }
    fn value(&self) -> &Self::Value {
        &self.id
    }
}

/// Renders Settings → Board with an independently scrollable gallery on the left
/// and a pinned live `BoardView` + compact Checkers/Cube/Dice dropdowns on the right.
#[allow(clippy::too_many_arguments)]
pub fn render_board_section(
    appearance: &ConfigurationAppearance,
    preview_board: &Entity<BoardView>,
    arrow_opacity_slider: &Entity<SliderState>,
    bgblitz_themes: &[BgBlitzThemeEntry],
    scan_warnings: &[BgBlitzThemeScanWarning],
    disabled: bool,
    palette: NeonPalette,
    cb: BoardSectionCallbacks,
    window: &mut Window,
    cx: &mut Context<super::SettingsDialogView>,
) -> impl IntoElement + use<> {
    let disabled = disabled || cb.changing_theme_files;
    let locale = current_locale(cx);
    let follow_board = I18n::t(locale, "settings", "followBoard");
    let follow_checkers = I18n::t(locale, "settings", "followCheckers");

    let mut theme_options: Vec<(String, SharedString)> = BuiltInThemeId::ALL
        .into_iter()
        .map(|id| {
            (
                id.as_str().to_string(),
                SharedString::from(id.display_name()),
            )
        })
        .collect();
    for entry in bgblitz_themes {
        theme_options.push((entry.id.clone(), SharedString::from(entry.name.clone())));
    }

    // A profile may refer to artwork installed on another Mac. Match the
    // renderer's fallback while retaining the saved ID for a later import.
    let (selected_id, selected_board_name) = theme_options
        .iter()
        .find(|(id, _)| id == &appearance.board_theme)
        .map(|(id, name)| (id.as_str(), name.as_ref()))
        .unwrap_or((
            BuiltInThemeId::Forest.as_str(),
            BuiltInThemeId::Forest.display_name(),
        ));
    let preview_title = I18n::format(
        locale,
        "settings",
        "preview",
        &[("theme", Param::from(selected_board_name))],
    );

    let selected_badge = Some((
        SharedString::from(I18n::t(locale, "settings", "selected")),
        palette.accent_text,
    ));

    // Left column (1fr): independently scrollable 2-column gallery matching `settings.css`.
    let mut gallery_grid = div()
        .id("settings-board-gallery-scroll")
        .test_support()
        .flex_1()
        .min_h(px(0.0))
        .flex()
        .flex_row()
        .flex_wrap()
        .content_start()
        .gap(px(10.0))
        .pr(px(4.0))
        .overflow_y_scroll()
        .track_scroll(&cb.gallery_scroll);
    for builtin in BuiltInThemeId::ALL {
        let id = builtin.as_str().to_string();
        let selected = selected_id == id;
        let on_board = cb.on_board_theme.clone();
        let target = id.clone();
        let tile = BoardGalleryTile {
            theme_id: id.clone(),
            label: SharedString::from(builtin.display_name()),
            selected,
            bgblitz_entry: None,
            accent: palette.accent,
            border: palette.border,
            surface_selected: palette.selected,
        };
        gallery_grid = gallery_grid.child(
            gpui_kit::base::Button::new(SharedString::from(format!(
                "settings-board-tile-wrap-{id}"
            )))
            .selected(selected)
            .disabled(disabled)
            .accessibility_label(tile.label.clone())
            .w(px(130.0))
            .cursor_pointer()
            .on_click(move |_, window, cx| on_board(target.clone(), window, cx))
            .child(tile.render_element_with_badge(
                SharedString::from(format!("board-gallery-{id}")),
                selected_badge.clone(),
            )),
        );
    }

    for entry in bgblitz_themes {
        let id = entry.id.clone();
        let selected = selected_id == id;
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
                    gpui_kit::base::Button::new(SharedString::from(format!(
                        "settings-board-tile-wrap-{id}"
                    )))
                    .selected(selected)
                    .disabled(disabled)
                    .accessibility_label(tile.label.clone())
                    .cursor_pointer()
                    .on_click(move |_, window, cx| on_board(target.clone(), window, cx))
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
        .child(gallery_grid);

    // Right column: pinned live preview card with 3 compact dropdown pickers above the board.
    let mut picker = |id,
                      label: &'static str,
                      selected: &Option<String>,
                      follow: &'static str,
                      is_dice: bool,
                      set: fn(&mut ConfigurationAppearance, Option<String>)| {
        let mut options = vec![ArtworkOption {
            id: None,
            label: SharedString::from(follow),
        }];
        if is_dice {
            options.insert(
                0,
                ArtworkOption {
                    id: Some(MATCH_BOARD_DICE.to_owned()),
                    label: follow_board.into(),
                },
            );
        }
        options.extend(theme_options.iter().map(|(id, label)| ArtworkOption {
            id: Some(id.clone()),
            label: label.clone(),
        }));
        let value = options
            .iter()
            .find(|opt| &opt.id == selected)
            .map(|opt| opt.id.clone());
        let select = searchable_select(
            id,
            options,
            value,
            move |view, theme, _, cx| {
                let appearance = &mut view.draft.draft_config.appearance;
                set(appearance, theme);
                let config = appearance_to_board_config(appearance);
                view.preview_board
                    .update(cx, |board, cx| board.set_theme_config(config, cx));
            },
            window,
            cx,
        )
        .accessibility_label(label)
        .search_placeholder(label)
        .placeholder(selected.clone().unwrap_or_default())
        .disabled(disabled);
        div()
            .v_flex()
            .flex_1()
            .min_w_0()
            .gap(px(4.))
            .child(div().text_meta().text_color(palette.muted).child(label))
            .child(div().w_full().h_8().child(select))
    };
    let picker_row = div()
        .h_flex()
        .w_full()
        .gap(px(8.))
        .child(picker(
            "settings-picker-checkers",
            I18n::t(locale, "profile", "checker_theme"),
            &appearance.checker_theme,
            follow_board,
            false,
            |a, v| a.checker_theme = v,
        ))
        .child(picker(
            "settings-picker-cube",
            I18n::t(locale, "profile", "cube_theme"),
            &appearance.cube_theme,
            follow_board,
            false,
            |a, v| a.cube_theme = v,
        ))
        .child(picker(
            "settings-picker-dice",
            I18n::t(locale, "profile", "dice_theme"),
            &appearance.dice_theme,
            follow_checkers,
            true,
            |a, v| a.dice_theme = v,
        ));

    let selected_arrow_color =
        MovePreviewArrowColor::parse(&appearance.move_preview_arrow_color).unwrap_or_default();
    let mut color_swatches = div()
        .id("settings-arrow-color-group")
        .role(gpui_kit::Role::Group)
        .aria_label(I18n::t(locale, "profile", "move_preview_arrow_color"))
        .test_support()
        .h_flex()
        .items_center()
        .gap(px(6.));
    for color in MovePreviewArrowColor::ALL {
        let id = color.as_str();
        let selected = color == selected_arrow_color;
        let label = I18n::t(locale, "profile", id);
        let on_color = cb.on_arrow_color.clone();
        color_swatches = color_swatches.child(
            gpui_kit::base::Button::new(SharedString::from(format!("settings-arrow-color-{id}")))
                .selected(selected)
                .disabled(disabled)
                .accessibility_label(label)
                .w(px(26.))
                .h(px(26.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(6.))
                .border_2()
                .border_color(if selected {
                    palette.accent
                } else {
                    palette.border
                })
                .bg(if selected {
                    palette.selected
                } else {
                    palette.surface
                })
                .cursor_pointer()
                .on_click(move |_, window, cx| on_color(id.to_string(), window, cx))
                .child(
                    div()
                        .w(px(16.))
                        .h(px(16.))
                        .rounded_full()
                        .border_1()
                        .border_color(rgb(color.outline_rgb()))
                        .bg(rgb(color.fill_rgb())),
                ),
        );
    }

    let opacity_pct = appearance.move_preview_arrow_opacity;
    let arrow_controls_row = div()
        .h_flex()
        .w_full()
        .items_end()
        .gap(px(16.))
        .child(
            div()
                .v_flex()
                .gap(px(4.))
                .child(div().text_meta().text_color(palette.muted).child(I18n::t(
                    locale,
                    "profile",
                    "move_preview_arrow_color",
                )))
                .child(color_swatches),
        )
        .child(
            div()
                .v_flex()
                .flex_1()
                .min_w(px(120.))
                .max_w(px(220.))
                .gap(px(4.))
                .child(
                    div()
                        .h_flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.))
                        .child(div().text_meta().text_color(palette.muted).child(I18n::t(
                            locale,
                            "settings",
                            "arrowOpacity",
                        )))
                        .child(
                            div()
                                .id("settings-arrow-opacity-value")
                                .aria_label(format!("{opacity_pct}%"))
                                .test_support()
                                .text_meta()
                                .tabular_nums()
                                .text_color(palette.text)
                                .child(format!("{opacity_pct}%")),
                        ),
                )
                .child(
                    div().h(px(26.)).flex().items_center().child(
                        Slider::new(arrow_opacity_slider)
                            .horizontal()
                            .disabled(disabled)
                            .accessibility_label(I18n::t(
                                locale,
                                "profile",
                                "move_preview_arrow_opacity",
                            )),
                    ),
                ),
        );

    let right_preview = div()
        .id("settings-board-preview-pane")
        .role(gpui_kit::Role::Group)
        .aria_label(preview_title.clone())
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
        .child(arrow_controls_row)
        .child(
            div()
                .flex_1()
                .min_h(px(300.0))
                .w_full()
                .child(preview_board.clone()),
        );

    let scan_warning_banner = (!scan_warnings.is_empty()).then(|| {
        let files = scan_warnings
            .iter()
            .map(BgBlitzThemeScanWarning::summary)
            .collect::<Vec<_>>()
            .join(", ");
        let msg = I18n::format(
            locale,
            "settings",
            "themeScanWarnings",
            &[
                ("count", Param::from(scan_warnings.len() as i64)),
                ("files", Param::from(files.as_str())),
            ],
        );
        StatusBanner::new("settings-board-scan-warnings", BannerKind::Warning, msg).palette(palette)
    });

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
        .when_some(scan_warning_banner, |this, banner| this.child(banner))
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
    fn finish_theme_change(
        &mut self,
        status: Option<String>,
        reveal_id: Option<&str>,
        cx: &mut gpui_kit::Context<Self>,
    ) {
        self.changing_theme_files = false;
        self.theme_file_status = status;
        if let Some(app) = cx.try_global::<crate::app_context::DesktopAppContext>()
            && let Ok(atlas) = app.board_atlas.lock()
        {
            self.bgblitz_themes = atlas.bgblitz_entries().into_iter().cloned().collect();
        }
        if let Some(index) =
            reveal_id.and_then(|id| self.bgblitz_themes.iter().position(|entry| entry.id == id))
        {
            self.gallery_scroll
                .scroll_to_top_of_item(BuiltInThemeId::ALL.len() + index);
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
            let mut first_imported = None;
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
                    first_imported = entries.first().map(|entry| entry.id.clone());
                    for entry in entries {
                        atlas.install_bgblitz_entry(entry);
                    }
                }
            } else if !matches!(selection, Ok(Ok(None))) {
                message = Some(I18n::t(locale, "settings", "themePickerFailed").into());
            }
            if first_imported.is_some() {
                cx.update(neondojo_board::BoardAtlasGeneration::bump);
            }
            let _ = this.update(cx, |view, cx| {
                view.finish_theme_change(message, first_imported.as_deref(), cx)
            });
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
            let _ = this.update(cx, |view, cx| view.finish_theme_change(status, None, cx));
        })
        .detach();
    }
}
