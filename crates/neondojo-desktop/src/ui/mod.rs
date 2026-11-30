//! Shared NeonDojo UI primitives and component wrappers.

pub mod action_button;
pub mod banners;
pub(crate) mod checker_color;
pub mod decimal_input;
pub mod drop_zone;
pub(crate) mod engine_choices;
pub mod filter_chips;
pub mod icons;
pub(crate) mod match_length;
pub mod modal;
pub mod pagination;
pub(crate) mod play_mode;
pub mod table;
pub mod text_nav;

use crate::theme::TABLE_CHECKBOX_TARGET_SIZE;
use gpui_kit::{
    ElementId, Styled,
    component::{Sizable, checkbox::Checkbox},
    px,
};

pub(crate) fn table_checkbox(id: impl Into<ElementId>) -> Checkbox {
    Checkbox::new(id)
        .large()
        .size(px(TABLE_CHECKBOX_TARGET_SIZE))
        .items_center()
        .justify_center()
}
