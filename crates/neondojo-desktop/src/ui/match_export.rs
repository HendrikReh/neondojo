//! Match archive export shared by the Analysis File command and Library selections.

use crate::i18n::current_locale;
use crate::theme::{NeonTheme, NeonTypographyExt};
use crate::tokio_bridge::TokioBridge;
use crate::ui::action_button::{ActionButton, ActionButtonVariant};
use crate::ui::banners::{BannerKind, StatusBanner};
use crate::ui::choice::ChoiceGroup;
use crate::ui::icons::ActionIconName;
use crate::ui::modal::{
    ModalBusyLock, ModalConfig, dialog_card, dialog_footer_row, open_modal_dialog,
};
use gpui_kit::{
    App, AppContext, Context, InteractiveElement, IntoElement, ParentElement, Render, SharedString,
    Styled, TestSupportExt, Window, base::StyledExt, component::WindowExt, div,
    prelude::FluentBuilder, px,
};
use neondojo::databases::{ExportFormat, export_basename};
use neondojo::facade::BackendFacade;
use neondojo_i18n::I18n;
use std::path::PathBuf;
use uuid::Uuid;

type OnSaved = Box<dyn Fn(PathBuf, &mut App)>;

struct MatchExportDialog {
    facade: BackendFacade,
    matches: Vec<(Uuid, String)>,
    format: ExportFormat,
    busy: ModalBusyLock,
    error: Option<SharedString>,
    on_saved: OnSaved,
}

pub(crate) fn open_match_export(
    matches: Vec<(Uuid, String)>,
    facade: BackendFacade,
    window: &mut Window,
    cx: &mut App,
    on_saved: impl Fn(PathBuf, &mut App) + 'static,
) {
    if matches.is_empty() {
        return;
    }
    let busy = ModalBusyLock::new_entity(false, cx);
    let dialog = cx.new(|_| MatchExportDialog {
        facade,
        matches,
        format: ExportFormat::Original,
        busy: busy.clone(),
        error: None,
        on_saved: Box::new(on_saved),
    });
    let dialog_for_confirm = dialog.clone();
    let config = ModalConfig::new(I18n::t(current_locale(cx), "library", "export"))
        .busy_lock(busy)
        .on_confirm(std::rc::Rc::new(move |_, window, cx| {
            dialog_for_confirm.update(cx, |view, cx| view.execute_export(window, cx));
            false
        }));
    open_modal_dialog(
        window,
        cx,
        config,
        move |_, _| dialog.clone().into_any_element(),
        None::<fn(&mut Window, &mut App) -> gpui_kit::AnyElement>,
        None,
    );
}

fn suggested_export_name(matches: &[(Uuid, String)], format: ExportFormat) -> String {
    match (matches, format) {
        ([(_, filename)], ExportFormat::Original) => export_basename(filename),
        ([_], ExportFormat::Sgf) => "match.sgf".into(),
        ([_], ExportFormat::Xg) => "match.xg".into(),
        _ => "neondojo-matches.zip".into(),
    }
}

impl MatchExportDialog {
    fn execute_export(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_busy_cx(cx) {
            return;
        }
        let default_dir = dirs::download_dir()
            .or_else(dirs::desktop_dir)
            .or_else(dirs::home_dir)
            .unwrap_or_else(|| PathBuf::from("."));
        let suggested = suggested_export_name(&self.matches, self.format);
        let rx = cx.prompt_for_new_path(&default_dir, Some(&suggested));
        let facade = self.facade.clone();
        let match_ids = self.matches.iter().map(|m| m.0).collect();
        let format = self.format;

        self.busy.set_busy_cx(true, cx);
        self.error = None;
        cx.notify();

        cx.spawn_in(window, async move |this, cx| {
            let picked = rx.await;
            let _ =
                this.update_in(cx, |view, window, cx| {
                    let dest = match picked {
                        Ok(Ok(Some(dest))) => dest,
                        cancelled_or_failed => {
                            view.busy.set_busy_cx(false, cx);
                            if let Ok(Err(err)) = cancelled_or_failed {
                                view.error = Some(err.to_string().into());
                            }
                            cx.notify();
                            return;
                        }
                    };
                    let task = TokioBridge::write(cx, move || async move {
                        facade
                            .export_matches_to_path(match_ids, format, &dest)
                            .await
                    });
                    view.busy
                        .run_task(task, window, cx, |view: &mut Self, result, window, cx| {
                            match result {
                                Ok(written_path) => {
                                    (view.on_saved)(written_path, cx);
                                    window.close_dialog(cx);
                                }
                                Err(failure) => view.error = Some(failure.message),
                            }
                        })
                        .detach();
                });
        })
        .detach();
    }
}
impl Render for MatchExportDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = current_locale(cx);
        let busy = self.busy.is_busy_cx(cx);
        let p = NeonTheme::current_palette(cx);
        let formats = [
            (
                ExportFormat::Original,
                I18n::t(locale, "library", "original"),
            ),
            (ExportFormat::Sgf, "SGF"),
            (ExportFormat::Xg, "XG"),
        ];
        let format_group = ChoiceGroup::new("library-export-format-group")
            .flex_none()
            .children(formats.map(|(_, label)| label))
            .selected_index(
                formats
                    .iter()
                    .position(|(format, _)| *format == self.format),
            )
            .disabled(busy)
            .on_change(cx.listener(move |view, index: &usize, _, cx| {
                view.format = formats[*index].0;
                cx.notify();
            }));
        let suggested = suggested_export_name(&self.matches, self.format);
        let summary_card = dialog_card(p).child(
            div()
                .h_flex()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .child(
                    div()
                        .text_meta()
                        .tabular_nums()
                        .text_color(p.muted)
                        .flex_shrink_0()
                        .child(I18n::format(
                            locale,
                            "library",
                            "selectedMatches",
                            &[("count", neondojo_i18n::Param::from(self.matches.len()))],
                        )),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .mono_font()
                        .text_meta()
                        .text_color(p.text)
                        .child(suggested),
                ),
        );
        let body = dialog_card(p)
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
            )));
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
            .child(summary_card)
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
                    .child(
                        ActionButton::new("library-batch-modal-confirm")
                            .icon(ActionIconName::Export)
                            .label(I18n::t(locale, "library", "export"))
                            .variant(ActionButtonVariant::Primary)
                            .disabled(busy)
                            .palette(p)
                            .on_click(
                                cx.listener(|view, _, window, cx| view.execute_export(window, cx)),
                            ),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn export_names_preserve_the_original_basename_and_use_zip_for_multiple_matches() {
        let name = format!("Club finals – {}.xg", "A".repeat(190));
        let mut matches = vec![(Uuid::new_v4(), format!("archive/{name}"))];
        assert_eq!(
            suggested_export_name(&matches, ExportFormat::Original),
            name
        );
        assert_eq!(
            suggested_export_name(&matches, ExportFormat::Sgf),
            "match.sgf"
        );
        assert_eq!(
            suggested_export_name(&matches, ExportFormat::Xg),
            "match.xg"
        );
        matches.push((Uuid::new_v4(), "second.xg".into()));
        assert_eq!(
            suggested_export_name(&matches, ExportFormat::Original),
            "neondojo-matches.zip"
        );
    }

    #[gpui_kit::test]
    async fn a_cancelled_or_interrupted_export_unlocks_the_dialog(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let (window, dialog) = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::configure_app(Default::default(), false, cx);
            let facade = crate::app_context::connect_interrupted_test_backend(cx);
            let busy = ModalBusyLock::new_entity(false, cx);
            gpui_kit::open_window(Default::default(), cx, |_, cx| {
                cx.new(|_| MatchExportDialog {
                    facade,
                    matches: vec![(Uuid::new_v4(), "final.xg".into())],
                    format: ExportFormat::Original,
                    busy,
                    error: None,
                    on_saved: Box::new(|_, _| panic!("nothing was saved")),
                })
            })
            .unwrap()
        });
        let interrupted = I18n::t(cx.read(current_locale), "app", "error.taskInterrupted");
        for (picked, error) in [
            (None, None),
            (Some(PathBuf::from("final.xg")), Some(interrupted)),
        ] {
            cx.update_window(window, |_, window, cx| {
                dialog.update(cx, |view, cx| view.execute_export(window, cx));
                assert!(dialog.read(cx).busy.is_busy_cx(cx));
            })
            .unwrap();
            cx.simulate_new_path_selection(|_| picked);
            cx.run_until_parked();
            cx.read(|cx| {
                assert!(!dialog.read(cx).busy.is_busy_cx(cx));
                assert_eq!(dialog.read(cx).error.as_deref(), error);
            });
        }
    }
}
