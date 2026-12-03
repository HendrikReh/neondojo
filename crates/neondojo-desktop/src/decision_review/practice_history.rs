use crate::{
    i18n::current_locale,
    theme::NeonTheme,
    ui::{
        action_button::ActionButton,
        modal::{ModalConfig, ModalSize, open_modal_dialog},
    },
};
use gpui_kit::{
    AnyElement, App, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement,
    Styled, TestSupportExt, Window, component::WindowExt, div, px,
};
use neondojo::decision_library::PracticeHistoryDay;
use neondojo_i18n::{I18n, format_decimal, format_int, format_naive_date_medium};

pub(super) fn open(days: Vec<PracticeHistoryDay>, window: &mut Window, cx: &mut App) {
    let title = I18n::t(current_locale(cx), "position-browser", "practiceHistory");
    open_modal_dialog(
        window,
        cx,
        ModalConfig::new(title).size(ModalSize::Wide),
        move |_, cx| {
            let locale = current_locale(cx);
            let palette = NeonTheme::current_palette(cx);
            let heading = |key| I18n::t(locale, "decision-search", key);
            let mut body = div().flex().flex_col().gap_3();
            if days.is_empty() {
                body = body.child(I18n::t(locale, "decisionReview", "noPracticeHistory"));
            } else {
                body = body
                    .child(
                        columns([
                            heading("historyDay").to_string(),
                            I18n::t(locale, "decisionReview", "historyPlayer").to_string(),
                            heading("historyAnswers").to_string(),
                            heading("historyBest").to_string(),
                            heading("historyLoss").to_string(),
                        ])
                        .text_color(palette.muted),
                    )
                    .child(
                        div()
                            .id("practice-history-rows")
                            .max_h(px(420.0))
                            .overflow_y_scroll()
                            .children(days.iter().enumerate().map(|(index, day)| {
                                let cells = [
                                    format_naive_date_medium(locale, day.day),
                                    day.player.clone(),
                                    format_int(locale, day.attempts),
                                    format_int(locale, day.best),
                                    format_decimal(locale, day.average_equity_loss, 3, 3),
                                ];
                                let label = cells.join(" · ");
                                columns(cells)
                                    .id(format!("practice-history-row-{index}"))
                                    .role(gpui_kit::accesskit::Role::Group)
                                    .aria_label(label)
                                    .border_b_1()
                                    .border_color(palette.border)
                                    .test_support()
                            })),
                    );
            }
            body.child(
                div().flex().justify_end().child(
                    ActionButton::new("practice-history-close")
                        .label(I18n::t(locale, "recurring-mistakes", "close"))
                        .on_click(|_, window, cx| window.close_dialog(cx)),
                ),
            )
            .into_any_element()
        },
        None::<fn(&mut Window, &mut App) -> AnyElement>,
        None,
    );
}

fn columns([day, player, attempts, best, loss]: [String; 5]) -> gpui_kit::Div {
    div()
        .flex()
        .items_center()
        .gap_3()
        .px_1()
        .py_2()
        .child(div().w(px(108.0)).flex_shrink_0().child(day))
        .child(div().min_w_0().flex_1().child(player))
        .child(
            div()
                .w(px(74.0))
                .flex_shrink_0()
                .text_right()
                .child(attempts),
        )
        .child(div().w(px(90.0)).flex_shrink_0().text_right().child(best))
        .child(div().w(px(112.0)).flex_shrink_0().text_right().child(loss))
}
