use crate::{
    app_context::{DesktopAppContext, themed_board},
    i18n::{current_locale, format_domain_error, format_task_interruption},
    theme::{NeonPalette, NeonTheme, NeonTypographyExt},
    tokio_bridge::TokioBridge,
    ui::{
        action_button::ActionButton,
        banners::{BannerKind, StatusBanner},
        icons::{ActionIconName, action_icon},
        modal::{ModalBusyLock, ModalConfig, ModalSize, open_modal_dialog},
    },
};
use gpui_kit::{
    AnyElement, App, AppContext, ClickEvent, ClipboardItem, Context, CursorStyle, Entity,
    FocusHandle, Focusable, FontWeight, InteractiveElement, IntoElement, KeyDownEvent, MouseButton,
    MouseDownEvent, ParentElement, Pixels, Point, Render, SharedString, StatefulInteractiveElement,
    Styled, Subscription, TestSupportExt, WeakEntity, Window,
    base::StyledExt,
    component::WindowExt,
    component::{
        Disableable,
        checkbox::Checkbox,
        input::{Input, InputEvent, InputState},
        radio::RadioGroup,
    },
    div,
    prelude::FluentBuilder,
    px, rgb,
};
use neondojo::{
    facade::BackendFacade,
    model::Position,
    position_editor::{PositionSetup, PositionSetupError},
};
use neondojo_board::{BoardPosition, BoardView, borne_off_counts, pip_counts};
use neondojo_i18n::{I18n, Locale};
use neondojo_rules::backgammon::{
    board::{initial_board, validate, validate_active},
    ids::{Field as MatchIdField, MatchId, decode_board, position_id},
};
use std::{rc::Rc, time::Duration};
use uuid::Uuid;

type SavedCallback = Rc<dyn Fn(&Position, &mut App)>;

const WHITE_TRAY: i32 = -1;
const BLACK_TRAY: i32 = 26;
const MATCH_LENGTH_PRESETS: [i32; 6] = [0, 3, 5, 7, 9, 11];
const CUBE_VALUE_PRESETS: [i32; 7] = [1, 2, 4, 8, 16, 32, 64];

#[derive(Clone, Copy)]
enum Field {
    Name,
    Dice,
    Length,
    WhiteScore,
    BlackScore,
    CubeValue,
    PositionId,
}

impl Field {
    const ALL: [Self; 7] = [
        Self::Name,
        Self::Dice,
        Self::Length,
        Self::WhiteScore,
        Self::BlackScore,
        Self::CubeValue,
        Self::PositionId,
    ];

    fn key(self) -> &'static str {
        match self {
            Self::Name => "name",
            Self::Dice => "dice",
            Self::Length => "length",
            Self::WhiteScore => "whiteScore",
            Self::BlackScore => "blackScore",
            Self::CubeValue => "cubeValue",
            Self::PositionId => "positionId",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tool {
    White,
    Black,
    Remove,
}

impl Tool {
    const ALL: [Self; 3] = [Self::White, Self::Black, Self::Remove];

    fn checker_at(board: &[i32; 26], point: i32) -> Option<Self> {
        match point {
            WHITE_TRAY => (borne_off_counts(board)[0] > 0).then_some(Self::White),
            BLACK_TRAY => (borne_off_counts(board)[1] > 0).then_some(Self::Black),
            0..=25 => match board[point as usize].signum() {
                1 => Some(Self::White),
                -1 => Some(Self::Black),
                _ => None,
            },
            _ => None,
        }
    }

    fn apply(self, board: &[i32; 26], point: i32) -> Option<[i32; 26]> {
        let index = usize::try_from(point).ok()?;
        let count = *board.get(index)?;
        let change = match self {
            Self::White if point != 0 && count >= 0 => 1,
            Self::Black if point != 25 && count <= 0 => -1,
            Self::Remove => -count.signum(),
            _ => return None,
        };
        let mut next = *board;
        next[index] += change;
        validate(&next).ok()?;
        (change != 0).then_some(next)
    }
}

fn move_checker(board: &[i32; 26], from: i32, to: i32) -> Option<[i32; 26]> {
    if from == to {
        return None;
    }
    let checker = Tool::checker_at(board, from)?;
    let next = if matches!(from, WHITE_TRAY | BLACK_TRAY) {
        *board
    } else {
        Tool::Remove.apply(board, from)?
    };
    match (checker, to) {
        (Tool::White, WHITE_TRAY) | (Tool::Black, BLACK_TRAY) => Some(next),
        _ => checker.apply(&next, to),
    }
}

struct CheckerDragPreview {
    checker: Option<Tool>,
    cursor_offset: Point<Pixels>,
}

impl Render for CheckerDragPreview {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let color = match self.checker {
            Some(Tool::White) => Some(rgb(0xf6f0dc)),
            Some(Tool::Black) => Some(rgb(0x282c33)),
            _ => None,
        };
        let radius = px(15.0);
        div()
            .relative()
            .size(px(0.0))
            .when_some(color, |ghost, color| {
                ghost.child(
                    div()
                        .absolute()
                        .left(self.cursor_offset.x - radius)
                        .top(self.cursor_offset.y - radius)
                        .size(radius * 2.0)
                        .rounded_full()
                        .bg(color)
                        .border_1()
                        .border_color(rgb(0x99978f))
                        .shadow_sm(),
                )
            })
    }
}

struct PositionEditor {
    setup: PositionSetup,
    inputs: [Entity<InputState>; Field::ALL.len()],
    focus_handle: FocusHandle,
    tool: Tool,
    drag_source: Option<i32>,
    undo: Vec<[i32; 26]>,
    redo: Vec<[i32; 26]>,
    board: Entity<BoardView>,
    editing: bool,
    ready: bool,
    busy: ModalBusyLock,
    error: Option<SharedString>,
    copied_pid: bool,
    copy_generation: u64,
    facade: BackendFacade,
    on_saved: SavedCallback,
    on_saved_stay: Option<SavedCallback>,
    _subscriptions: Vec<Subscription>,
}

impl PositionEditor {
    fn any_input_focused(&self, window: &Window, cx: &App) -> bool {
        self.inputs
            .iter()
            .any(|input| input.read(cx).focus_handle(cx).is_focused(window))
    }

    fn parsed_number(&self, field: Field, cx: &App) -> Option<i32> {
        self.inputs[field as usize]
            .read(cx)
            .value()
            .trim()
            .parse::<i32>()
            .ok()
    }

    fn parsed_scores(&self, cx: &App) -> Option<[i32; 2]> {
        Some([
            self.parsed_number(Field::WhiteScore, cx)?,
            self.parsed_number(Field::BlackScore, cx)?,
        ])
    }

    fn set_field_value(
        &self,
        field: Field,
        value: impl Into<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let value = value.into();
        self.inputs[field as usize].update(cx, |input, cx| input.set_value(value, window, cx));
    }

    fn reset_cube_to_centered(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.setup.cube_value = 1;
        self.setup.cube_owner = 3;
        self.set_field_value(Field::CubeValue, "1", window, cx);
    }

    fn sync_crawford_eligibility(&mut self, cx: &App) {
        if !self.setup.crawford {
            return;
        }
        let eligible = self
            .parsed_number(Field::Length, cx)
            .zip(self.parsed_scores(cx))
            .is_some_and(|(length, scores)| crawford_eligible(length, scores));
        if !eligible {
            self.setup.crawford = false;
        }
    }

    fn apply_match_length_preset(
        &mut self,
        length: i32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.ready || self.busy.is_busy_cx(cx) {
            return;
        }
        self.set_field_value(Field::Length, length.to_string(), window, cx);
        if length == 0 {
            self.set_field_value(Field::WhiteScore, "0", window, cx);
            self.set_field_value(Field::BlackScore, "0", window, cx);
            self.setup.crawford = false;
        } else {
            let max_score = (length - 1).max(0);
            let clamp_score = |field: Field, cx: &App| {
                self.parsed_number(field, cx)
                    .map_or(0, |s| s.clamp(0, max_score))
            };
            let white = clamp_score(Field::WhiteScore, cx);
            let black = clamp_score(Field::BlackScore, cx);
            self.set_field_value(Field::WhiteScore, white.to_string(), window, cx);
            self.set_field_value(Field::BlackScore, black.to_string(), window, cx);
            if !crawford_eligible(length, [white, black]) {
                self.setup.crawford = false;
            }
        }
        self.changed(cx);
    }

    fn apply_cube_value_preset(&mut self, value: i32, window: &mut Window, cx: &mut Context<Self>) {
        if !self.ready
            || self.busy.is_busy_cx(cx)
            || !self.setup.cube_enabled
            || self.setup.crawford
        {
            return;
        }
        self.setup.cube_value = value;
        if value == 1 {
            self.setup.cube_owner = 3;
        }
        self.set_field_value(Field::CubeValue, value.to_string(), window, cx);
        self.changed(cx);
    }

    fn clear_dice(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.ready || self.busy.is_busy_cx(cx) {
            return;
        }
        self.set_field_value(Field::Dice, "", window, cx);
        self.changed(cx);
    }

    fn copy_text_with_feedback(&mut self, text: String, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.copy_generation = self.copy_generation.wrapping_add(1);
        let generation = self.copy_generation;
        self.copied_pid = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(1800))
                .await;
            let _ = this.update(cx, |editor, cx| {
                if editor.copy_generation == generation && editor.copied_pid {
                    editor.copied_pid = false;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn copy_position_id(&mut self, cx: &mut Context<Self>) {
        if !self.ready || validate_active(&self.setup.board).is_err() {
            return;
        }
        let pid = position_id(&self.setup.board, self.setup.player);
        self.copy_text_with_feedback(pid, cx);
    }

    fn copy_full_gnubg_id(&mut self, cx: &mut Context<Self>) {
        if !self.ready || validate_active(&self.setup.board).is_err() {
            return;
        }
        let setup = self
            .setup_from_inputs(cx)
            .unwrap_or_else(|_| self.setup.clone());
        let full = format!(
            "{}:{}",
            position_id(&setup.board, setup.player),
            setup.match_id()
        );
        self.copy_text_with_feedback(full, cx);
    }

    fn copy_xgid(&mut self, cx: &mut Context<Self>) {
        if !self.ready || validate_active(&self.setup.board).is_err() {
            return;
        }
        let setup = self
            .setup_from_inputs(cx)
            .unwrap_or_else(|_| self.setup.clone());
        self.copy_text_with_feedback(format_xgid(&setup), cx);
    }

    fn undo_board(&mut self, cx: &mut Context<Self>) {
        if !self.ready || self.busy.is_busy_cx(cx) {
            return;
        }
        if let Some(board) = self.undo.pop() {
            self.redo
                .push(std::mem::replace(&mut self.setup.board, board));
            self.changed(cx);
        }
    }

    fn redo_board(&mut self, cx: &mut Context<Self>) {
        if !self.ready || self.busy.is_busy_cx(cx) {
            return;
        }
        if let Some(board) = self.redo.pop() {
            self.undo
                .push(std::mem::replace(&mut self.setup.board, board));
            self.changed(cx);
        }
    }

    fn swap_colors(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.ready || self.busy.is_busy_cx(cx) {
            return;
        }
        let mut setup = self
            .setup_from_inputs(cx)
            .unwrap_or_else(|_| self.setup.clone());
        self.undo.push(self.setup.board);
        self.redo.clear();
        setup.board = flip_board_colors(&setup.board);
        setup.player = 1 - setup.player;
        setup.scores.swap(0, 1);
        setup.cube_owner = match setup.cube_owner {
            0 => 1,
            1 => 0,
            other => other,
        };
        self.setup = setup;
        self.sync_inputs_preserving_name(window, cx);
        self.changed(cx);
    }

    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.ready || self.busy.is_busy_cx(cx) {
            return;
        }
        let stroke = &event.keystroke;
        if stroke.modifiers.platform && !stroke.modifiers.alt && !stroke.modifiers.control {
            if !stroke.modifiers.shift && stroke.key == "enter" {
                cx.stop_propagation();
                self.submit_now(true, window, cx);
                return;
            }
            if stroke.key.eq_ignore_ascii_case("z") && !self.any_input_focused(window, cx) {
                cx.stop_propagation();
                if stroke.modifiers.shift {
                    self.redo_board(cx);
                } else {
                    self.undo_board(cx);
                }
                return;
            }
        }
        if !stroke.modifiers.platform
            && !stroke.modifiers.control
            && !stroke.modifiers.alt
            && !self.any_input_focused(window, cx)
        {
            let next_tool = match stroke.key.to_ascii_lowercase().as_str() {
                "1" | "w" => Some(Tool::White),
                "2" | "b" => Some(Tool::Black),
                "3" | "x" => Some(Tool::Remove),
                _ => None,
            };
            if let Some(tool) = next_tool {
                self.tool = tool;
                cx.stop_propagation();
                cx.notify();
            }
        }
    }

    fn sync_inputs_preserving_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let setup = &self.setup;
        let dice = if setup.dice == [0, 0] {
            String::new()
        } else {
            format!("{} {}", setup.dice[0], setup.dice[1])
        };
        self.set_field_value(Field::Dice, dice, window, cx);
        self.set_field_value(Field::Length, setup.length.to_string(), window, cx);
        self.set_field_value(Field::WhiteScore, setup.scores[0].to_string(), window, cx);
        self.set_field_value(Field::BlackScore, setup.scores[1].to_string(), window, cx);
        self.set_field_value(Field::CubeValue, setup.cube_value.to_string(), window, cx);
    }
    fn initialize_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let setup = &self.setup;
        let values = [
            String::new(),
            if setup.dice == [0, 0] {
                String::new()
            } else {
                format!("{} {}", setup.dice[0], setup.dice[1])
            },
            setup.length.to_string(),
            setup.scores[0].to_string(),
            setup.scores[1].to_string(),
            setup.cube_value.to_string(),
            String::new(),
        ];
        for (input, value) in self.inputs.iter().zip(values) {
            input.update(cx, |input, cx| input.set_value(value, window, cx));
        }
        self.sync_board(cx);
    }

    fn setup_from_inputs(&self, cx: &App) -> Result<PositionSetup, PositionSetupError> {
        let number = |field: Field, error| {
            self.inputs[field as usize]
                .read(cx)
                .value()
                .trim()
                .parse::<i32>()
                .map_err(|_| error)
        };
        let roll = self.inputs[Field::Dice as usize].read(cx).value();
        let dice = parse_dice(&roll).ok_or(PositionSetupError::Dice)?;
        let length = number(Field::Length, PositionSetupError::Score)?;
        let scores = [
            number(Field::WhiteScore, PositionSetupError::Score)?,
            number(Field::BlackScore, PositionSetupError::Score)?,
        ];
        let cube_value = number(Field::CubeValue, PositionSetupError::Cube)?;
        let cube_owner = if cube_value == 1 {
            3
        } else {
            self.setup.cube_owner
        };
        Ok(PositionSetup {
            dice,
            length,
            scores,
            cube_value,
            cube_owner,
            ..self.setup.clone()
        })
    }

    fn sync_board(&mut self, cx: &mut Context<Self>) {
        let setup = self
            .setup_from_inputs(cx)
            .unwrap_or_else(|_| self.setup.clone());
        // Keep the board usable while a field temporarily contains an invalid number.
        let preview = PositionSetup {
            length: setup.length.clamp(0, 32767),
            scores: setup.scores.map(|score| score.clamp(0, 32767)),
            cube_value: if neondojo_rules::backgammon::board::is_valid_cube_value(setup.cube_value)
            {
                setup.cube_value
            } else {
                1
            },
            ..setup
        };
        let locale = current_locale(cx);
        self.board.update(cx, |board, cx| {
            board.set_players(
                I18n::t(locale, "position-editor", "white"),
                I18n::t(locale, "position-editor", "black"),
                cx,
            );
            board.set_position(
                BoardPosition {
                    board: preview.board,
                    player: preview.player as u8,
                    dice: preview
                        .dice
                        .into_iter()
                        .filter(|&d| d != 0)
                        .map(|d| d as u8)
                        .collect(),
                    gnubg_match_id: preview.match_id(),
                    notation: String::new(),
                },
                cx,
            );
        });
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        self.error = None;
        self.copied_pid = false;
        self.sync_crawford_eligibility(cx);
        self.sync_board(cx);
        cx.notify();
    }

    fn replace_board(&mut self, board: [i32; 26], cx: &mut Context<Self>) {
        if self.ready && !self.busy.is_busy_cx(cx) && board != self.setup.board {
            self.undo
                .push(std::mem::replace(&mut self.setup.board, board));
            self.redo.clear();
            self.changed(cx);
        }
    }

    fn load_position_id(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.ready || self.busy.is_busy_cx(cx) {
            return;
        }
        let value = self.inputs[Field::PositionId as usize].read(cx).value();
        let fallback = self
            .setup_from_inputs(cx)
            .unwrap_or_else(|_| self.setup.clone());
        let Some(parsed) = parse_position_input(&value, &fallback) else {
            let locale = current_locale(cx);
            self.error = Some(I18n::t(locale, "library", "invalidPositionId").into());
            cx.notify();
            return;
        };
        if parsed.board != self.setup.board {
            self.undo.push(self.setup.board);
            self.redo.clear();
        }
        self.setup = parsed;
        self.sync_inputs_preserving_name(window, cx);
        self.changed(cx);
    }

    fn board_point(&self, position: Point<Pixels>, cx: &App) -> Option<i32> {
        self.board.read(cx).last_hitboxes().hit_test_point(position)
    }

    fn apply_tool(&mut self, tool: Tool, position: Point<Pixels>, cx: &mut Context<Self>) {
        if let Some(point) = self.board_point(position, cx)
            && let Some(board) = tool.apply(&self.setup.board, point)
        {
            self.replace_board(board, cx);
        }
    }

    fn prepare_drag(
        &mut self,
        event: &MouseDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.drag_source = if self.busy.is_busy_cx(cx) || event.modifiers.control {
            None
        } else {
            self.board_point(event.position, cx)
        };
    }

    fn drag_preview(
        source: &WeakEntity<Self>,
        cursor_offset: Point<Pixels>,
        _window: &mut Window,
        cx: &mut App,
    ) -> Entity<CheckerDragPreview> {
        let checker = source
            .read_with(cx, |editor, _| {
                let from = editor.drag_source?;
                Tool::checker_at(&editor.setup.board, from)
            })
            .ok()
            .flatten();
        cx.new(|_| CheckerDragPreview {
            checker,
            cursor_offset,
        })
    }

    fn drop_checker(
        &mut self,
        source: &WeakEntity<Self>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if source.entity_id() == cx.entity_id()
            && let Some(from) = self.drag_source.take()
            && let Some(to) = self.board_point(window.mouse_position(), cx)
            && let Some(board) = move_checker(&self.setup.board, from, to)
        {
            self.replace_board(board, cx);
        }
    }

    fn submit(&mut self, _event: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.submit_now(true, window, cx);
    }

    fn submit_and_stay(
        &mut self,
        _event: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.submit_now(false, window, cx);
    }

    fn submit_now(&mut self, close_and_open: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !self.ready || self.busy.is_busy_cx(cx) {
            return;
        }
        let locale = current_locale(cx);
        let label = |key| I18n::t(locale, "position-editor", key);
        let setup = self.setup_from_inputs(cx).and_then(|setup| {
            setup.validate()?;
            Ok(setup)
        });
        let value = self.inputs[Field::Name as usize].read(cx).value();
        let name = value.trim();
        let name = if name.is_empty() {
            label(if self.editing { "variant" } else { "untitled" })
        } else {
            name
        };
        let setup = match setup {
            Ok(setup) if name.chars().count() <= 240 => setup,
            result => {
                let key = match result.err() {
                    Some(PositionSetupError::Board) => "invalidBoard",
                    Some(PositionSetupError::Player) => "invalidPlayer",
                    Some(PositionSetupError::Dice) => "invalidDice",
                    Some(PositionSetupError::Score) => "invalidScore",
                    Some(PositionSetupError::Crawford) => "invalidCrawford",
                    Some(PositionSetupError::Cube) => "invalidCube",
                    None => "invalidName",
                };
                self.error = Some(label(key).into());
                cx.notify();
                return;
            }
        };
        let facade = self.facade.clone();
        let name = name.to_owned();
        self.busy.set_busy_cx(true, cx);
        self.error = None;
        cx.notify();
        let task = TokioBridge::write(cx, move || async move {
            facade.save_manual_position(name, setup).await
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |editor, window, cx| {
                editor.busy.set_busy_cx(false, cx);
                match result {
                    Ok(Ok(position)) => {
                        if close_and_open {
                            window.close_dialog(cx);
                            (editor.on_saved)(&position, cx);
                        } else if let Some(stay_cb) = &editor.on_saved_stay {
                            stay_cb(&position, cx);
                        }
                    }
                    Ok(Err(err)) => editor.error = Some(format_domain_error(locale, &err).into()),
                    Err(err) => editor.error = Some(format_task_interruption(locale, &err).into()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn input(&self, field: Field, locale: Locale, p: NeonPalette, cx: &App) -> gpui_kit::Div {
        let label = I18n::t(locale, "position-editor", field.key());
        labeled(label, p)
            .flex_1()
            .min_w_0()
            .child(self.input_control(field, locale, cx))
    }

    fn input_control_disabled(
        &self,
        field: Field,
        locale: Locale,
        disabled: bool,
        cx: &App,
    ) -> Input {
        let label = I18n::t(locale, "position-editor", field.key());
        Input::new(&self.inputs[field as usize])
            .id(SharedString::from(format!(
                "position-editor-{}",
                field.key()
            )))
            .aria_label(label)
            .disabled(self.busy.is_busy_cx(cx) || disabled)
    }

    fn input_control(&self, field: Field, locale: Locale, cx: &App) -> Input {
        self.input_control_disabled(field, locale, false, cx)
    }
}

impl Render for PositionEditor {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = current_locale(cx);
        let t = |key| I18n::t(locale, "position-editor", key);
        let p = NeonTheme::current_palette(cx);
        let busy = self.busy.is_busy_cx(cx);
        let mut content = div()
            .id("position-editor")
            .test_support()
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::handle_key_down))
            .v_flex()
            .gap(px(14.0));

        if let Some(error) = &self.error {
            content = content.child(
                StatusBanner::new("position-editor-error", BannerKind::Error, error.clone())
                    .palette(p),
            );
        }
        if !self.ready {
            return content.when(busy, |el| el.child(t("loading")));
        }

        let colors = [t("white"), t("black")];
        let tool_index = Tool::ALL.iter().position(|&tool| tool == self.tool);
        let cube_owners = [3, 0, 1];
        let cube_owner = self
            .setup_from_inputs(cx)
            .map_or(self.setup.cube_owner, |setup| setup.cube_owner);
        let cube_value_str = self.inputs[Field::CubeValue as usize].read(cx).value();
        let parsed_cube_value = cube_value_str.trim().parse::<i32>().ok();
        let dice_str = self.inputs[Field::Dice as usize].read(cx).value();
        let position_id_str = self.inputs[Field::PositionId as usize].read(cx).value();

        let parsed_length = self.parsed_number(Field::Length, cx);
        let parsed_scores = self.parsed_scores(cx);
        let is_money = parsed_length == Some(0);
        let is_match_play = parsed_length.is_some_and(|l| l > 0);
        let scores_locked = is_money && parsed_scores == Some([0, 0]);
        let crawford_allowed = parsed_length
            .zip(parsed_scores)
            .is_some_and(|(length, scores)| crawford_eligible(length, scores));
        let cube_locked = !self.setup.cube_enabled || self.setup.crawford;

        let white_on_board: i32 = self.setup.board.iter().filter(|&&c| c > 0).copied().sum();
        let black_on_board: i32 = self
            .setup
            .board
            .iter()
            .copied()
            .filter(|&c| c < 0)
            .map(i32::abs)
            .sum();
        let pips = pip_counts(&self.setup.board);
        let board_valid = validate_active(&self.setup.board).is_ok();
        let live_position_id =
            board_valid.then(|| position_id(&self.setup.board, self.setup.player));
        let board_is_empty = self.setup.board == [0; 26];
        let board_is_opening = self.setup.board == initial_board();
        let count_valid = |count: i32| (1..=15).contains(&count);

        let match_summary = match (parsed_length, parsed_scores) {
            (Some(0), _) => Some(SharedString::from(t("moneyShort"))),
            (Some(length), Some([w, b]))
                if length > 0 && w >= 0 && b >= 0 && w < length && b < length =>
            {
                let w_away = length - w;
                let b_away = length - b;
                if w_away == 1 && b_away == 1 {
                    Some(SharedString::from(t("dmp")))
                } else if self.setup.crawford {
                    Some(SharedString::from(format!(
                        "{w_away}a–{b_away}a · {}",
                        t("crawford")
                    )))
                } else {
                    Some(SharedString::from(format!("{w_away}a–{b_away}a")))
                }
            }
            _ => None,
        };

        let board_controls = div()
            .h_flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(10.0))
            .px(px(10.0))
            .py(px(6.0))
            .rounded(px(8.0))
            .bg(p.surface_alt)
            .border_1()
            .border_color(p.border)
            .child(
                RadioGroup::horizontal("position-editor-tool")
                    .flex_none()
                    .children([colors[0], colors[1], t("remove")])
                    .selected_index(tool_index)
                    .disabled(busy)
                    .on_change(cx.listener(|editor, &index: &usize, _, cx| {
                        editor.tool = Tool::ALL[index];
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .h_flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(4.0))
                    .child(
                        ActionButton::new("position-editor-undo")
                            .icon(ActionIconName::Undo)
                            .tooltip(format!("{} (⌘Z)", t("undo")))
                            .compact()
                            .palette(p)
                            .disabled(busy || self.undo.is_empty())
                            .on_click(cx.listener(|editor, _, _, cx| editor.undo_board(cx))),
                    )
                    .child(
                        ActionButton::new("position-editor-redo")
                            .icon(ActionIconName::Next)
                            .tooltip(format!("{} (⌘⇧Z)", t("redo")))
                            .compact()
                            .palette(p)
                            .disabled(busy || self.redo.is_empty())
                            .on_click(cx.listener(|editor, _, _, cx| editor.redo_board(cx))),
                    )
                    .child(
                        ActionButton::new("position-editor-swap-colors")
                            .icon(ActionIconName::Refresh)
                            .label(t("swapColors"))
                            .palette(p)
                            .disabled(busy || board_is_empty)
                            .on_click(cx.listener(|editor, _, window, cx| {
                                editor.swap_colors(window, cx);
                            })),
                    )
                    .child(
                        ActionButton::new("position-editor-opening")
                            .icon(ActionIconName::Reset)
                            .label(t("opening"))
                            .palette(p)
                            .disabled(busy || board_is_opening)
                            .on_click(cx.listener(|editor, _, _, cx| {
                                editor.replace_board(initial_board(), cx)
                            })),
                    )
                    .child(
                        ActionButton::new("position-editor-clear")
                            .icon(ActionIconName::Clear)
                            .label(t("clear"))
                            .palette(p)
                            .disabled(busy || board_is_empty)
                            .on_click(
                                cx.listener(|editor, _, _, cx| editor.replace_board([0; 26], cx)),
                            ),
                    ),
            );

        let templates_row = div()
            .h_flex()
            .flex_wrap()
            .items_center()
            .gap(px(5.0))
            .child(div().text_meta().text_color(p.muted).child(t("templates")))
            .child(preset_chip(
                "position-editor-tpl-bearoff".into(),
                t("templateBearoff").into(),
                self.setup.board == template_bearoff(),
                busy,
                p,
                cx.listener(|editor, _, _, cx| editor.replace_board(template_bearoff(), cx)),
            ))
            .child(preset_chip(
                "position-editor-tpl-holding".into(),
                t("templateHolding").into(),
                self.setup.board == template_holding(),
                busy,
                p,
                cx.listener(|editor, _, _, cx| editor.replace_board(template_holding(), cx)),
            ))
            .child(preset_chip(
                "position-editor-tpl-backgame".into(),
                t("templateBackgame").into(),
                self.setup.board == template_backgame(),
                busy,
                p,
                cx.listener(|editor, _, _, cx| editor.replace_board(template_backgame(), cx)),
            ));

        let checker_chip = |label: &'static str, count: i32, pip_count: i32, is_white: bool| {
            let valid = count_valid(count);
            let dot_fill = if is_white {
                rgb(0xf6f6f2)
            } else {
                rgb(0x23272e)
            };
            let dot_border = if is_white {
                p.control_border
            } else {
                p.border_strong
            };
            let pips_label = t("pips");
            div()
                .h_flex()
                .items_center()
                .gap(px(5.0))
                .px(px(8.0))
                .py(px(3.0))
                .rounded(px(6.0))
                .border_1()
                .border_color(if valid { p.border } else { p.warning_border })
                .bg(if valid { p.surface_alt } else { p.warning_bg })
                .child(
                    div()
                        .w(px(8.0))
                        .h(px(8.0))
                        .rounded_full()
                        .bg(dot_fill)
                        .border_1()
                        .border_color(dot_border)
                        .flex_shrink_0(),
                )
                .child(
                    div()
                        .text_meta()
                        .tabular_nums()
                        .text_color(if valid { p.text } else { p.warning_text })
                        .child(format!("{label}: {count}")),
                )
                .when(count > 0, |chip| {
                    chip.child(
                        div()
                            .text_meta()
                            .tabular_nums()
                            .text_color(if valid { p.muted } else { p.warning_text })
                            .child(format!("· {pip_count} {pips_label}")),
                    )
                })
        };

        let copy_pid_pill = {
            let copied = self.copied_pid;
            let pid_text = if copied {
                SharedString::from(t("copiedPositionId"))
            } else if let Some(pid) = live_position_id {
                SharedString::from(pid)
            } else {
                SharedString::from("—")
            };
            let can_copy = !busy && board_valid;
            let icon = if copied {
                ActionIconName::Confirm
            } else {
                ActionIconName::Copy
            };
            let fg = if copied {
                p.accent
            } else if can_copy {
                p.text
            } else {
                p.muted
            };
            let copy_tip = t("copyPositionId");
            div()
                .id("position-editor-copy-position-id")
                .test_support()
                .aria_label(copy_tip)
                .tooltip(move |w, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(copy_tip).build(w, cx)
                })
                .h_flex()
                .items_center()
                .gap(px(5.0))
                .px(px(8.0))
                .py(px(3.0))
                .rounded(px(6.0))
                .border_1()
                .border_color(if copied { p.accent } else { p.border })
                .bg(if copied { p.selected } else { p.surface_alt })
                .when(can_copy, |el| {
                    el.cursor_pointer()
                        .hover(move |s| s.bg(p.selected).border_color(p.control_border))
                        .on_click(cx.listener(|editor, _, _, cx| editor.copy_position_id(cx)))
                })
                .when(!can_copy, |el| el.opacity(0.6))
                .child(action_icon(icon, 13.0, fg))
                .child(
                    div()
                        .text_meta()
                        .when(!copied, |el| el.mono_font())
                        .text_color(fg)
                        .child(pid_text),
                )
        };

        let turn_controls = div()
            .h_flex()
            .items_start()
            .gap(px(12.0))
            .child(
                labeled(t("turn"), p).flex_shrink_0().child(
                    div().min_h(px(32.0)).h_flex().items_center().child(
                        RadioGroup::horizontal("position-editor-turn")
                            .flex_none()
                            .children(colors)
                            .selected_index(Some(self.setup.player as usize))
                            .disabled(busy)
                            .on_change(cx.listener(|editor, &index: &usize, _, cx| {
                                editor.setup.player = index as i32;
                                editor.changed(cx);
                            })),
                    ),
                ),
            )
            .child(
                labeled(t("dice"), p).flex_1().min_w_0().child(
                    div()
                        .h_flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(div().flex_1().min_w_0().child(self.input_control(
                            Field::Dice,
                            locale,
                            cx,
                        )))
                        .child(
                            ActionButton::new("position-editor-clear-dice")
                                .icon(ActionIconName::Clear)
                                .tooltip(t("clearDice"))
                                .palette(p)
                                .disabled(busy || dice_str.trim().is_empty())
                                .on_click(cx.listener(|editor, _, window, cx| {
                                    editor.clear_dice(window, cx);
                                })),
                        ),
                ),
            );

        let position_id_controls = labeled(t("positionId"), p)
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .mono_font()
                            .child(self.input_control(Field::PositionId, locale, cx)),
                    )
                    .child(
                        ActionButton::new("position-editor-load-position-id")
                            .label(t("loadBoard"))
                            .palette(p)
                            .disabled(busy || position_id_str.trim().is_empty())
                            .on_click(cx.listener(|editor, _, window, cx| {
                                editor.load_position_id(window, cx)
                            })),
                    ),
            )
            .child(
                div()
                    .text_meta()
                    .text_color(p.muted)
                    .child(t("positionIdHint")),
            );

        let position_card = section_card(t("sectionPosition"), None, p)
            .child(self.input(Field::Name, locale, p, cx))
            .child(turn_controls)
            .child(position_id_controls);

        let mut length_presets = div().h_flex().flex_wrap().items_center().gap(px(5.0));
        for length in MATCH_LENGTH_PRESETS {
            let label = if length == 0 {
                SharedString::from(t("moneyShort"))
            } else {
                SharedString::from(length.to_string())
            };
            let active = parsed_length == Some(length);
            length_presets = length_presets.child(preset_chip(
                SharedString::from(format!("position-editor-length-preset-{length}")),
                label,
                active,
                busy,
                p,
                cx.listener(move |editor, _, window, cx| {
                    editor.apply_match_length_preset(length, window, cx);
                }),
            ));
        }

        let match_card = section_card(t("sectionMatch"), match_summary, p)
            .child(
                div()
                    .v_flex()
                    .gap(px(6.0))
                    .child(self.input(Field::Length, locale, p, cx))
                    .child(length_presets),
            )
            .child(
                div()
                    .h_flex()
                    .items_start()
                    .gap(px(10.0))
                    .child(labeled(t("whiteScore"), p).flex_1().min_w_0().child(
                        self.input_control_disabled(Field::WhiteScore, locale, scores_locked, cx),
                    ))
                    .child(labeled(t("blackScore"), p).flex_1().min_w_0().child(
                        self.input_control_disabled(Field::BlackScore, locale, scores_locked, cx),
                    )),
            );

        let cube_controls = div()
            .h_flex()
            .items_start()
            .gap(px(12.0))
            .child(
                labeled(t("cubeValue"), p)
                    .w(px(88.0))
                    .flex_shrink_0()
                    .child(self.input_control_disabled(Field::CubeValue, locale, cube_locked, cx)),
            )
            .child(
                labeled(t("cubeOwner"), p).flex_1().min_w_0().child(
                    div().min_h(px(32.0)).h_flex().items_center().child(
                        RadioGroup::horizontal("position-editor-owner")
                            .flex_none()
                            .children([t("center"), colors[0], colors[1]])
                            .selected_index(
                                cube_owners.iter().position(|&owner| owner == cube_owner),
                            )
                            .disabled(busy || cube_locked || cube_value_str.trim() == "1")
                            .on_change(cx.listener(move |editor, &index: &usize, _, cx| {
                                editor.setup.cube_owner = cube_owners[index];
                                editor.changed(cx);
                            })),
                    ),
                ),
            );

        let mut cube_presets = div().h_flex().flex_wrap().items_center().gap(px(5.0));
        for value in CUBE_VALUE_PRESETS {
            let active = !cube_locked && parsed_cube_value == Some(value);
            cube_presets = cube_presets.child(preset_chip(
                SharedString::from(format!("position-editor-cube-preset-{value}")),
                SharedString::from(value.to_string()),
                active,
                busy || cube_locked,
                p,
                cx.listener(move |editor, _, window, cx| {
                    editor.apply_cube_value_preset(value, window, cx);
                }),
            ));
        }

        let rules = div()
            .pt(px(8.0))
            .border_t_1()
            .border_color(p.border)
            .h_flex()
            .flex_wrap()
            .items_center()
            .gap_x(px(14.0))
            .gap_y(px(8.0))
            .child(
                Checkbox::new("position-editor-cube-enabled")
                    .label(t("cubeEnabled"))
                    .checked(self.setup.cube_enabled)
                    .disabled(busy)
                    .on_change(cx.listener(|editor, &value: &bool, window, cx| {
                        editor.setup.cube_enabled = value;
                        if !value {
                            editor.reset_cube_to_centered(window, cx);
                        }
                        editor.changed(cx);
                    })),
            )
            .child(
                Checkbox::new("position-editor-crawford")
                    .label(t("crawford"))
                    .checked(self.setup.crawford)
                    .disabled(busy || (!crawford_allowed && !self.setup.crawford))
                    .on_change(cx.listener(|editor, &value: &bool, window, cx| {
                        editor.setup.crawford = value;
                        if value {
                            editor.reset_cube_to_centered(window, cx);
                        }
                        editor.changed(cx);
                    })),
            )
            .child(
                Checkbox::new("position-editor-jacoby")
                    .label(t("jacoby"))
                    .checked(self.setup.jacoby)
                    .disabled(busy || is_match_play)
                    .on_change(cx.listener(|editor, &value: &bool, _, cx| {
                        editor.setup.jacoby = value;
                        editor.changed(cx);
                    })),
            );

        let cube_card = section_card(t("sectionCube"), None, p)
            .child(cube_controls)
            .child(cube_presets)
            .child(rules);

        content
            .child(
                div()
                    .h_flex()
                    .items_start()
                    .gap(px(16.0))
                    .child(
                        div()
                            .v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap(px(8.0))
                            .child(board_controls)
                            .child(templates_row)
                            .child(
                                div()
                                    .id("position-editor-board-target")
                                    .test_support()
                                    .w_full()
                                    .h(px(392.0))
                                    .rounded(px(8.0))
                                    .overflow_hidden()
                                    .border_1()
                                    .border_color(p.border)
                                    .cursor(CursorStyle::PointingHand)
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(Self::prepare_drag),
                                    )
                                    .on_mouse_down(
                                        MouseButton::Right,
                                        cx.listener(|editor, event: &MouseDownEvent, _, cx| {
                                            editor.apply_tool(Tool::Remove, event.position, cx);
                                        }),
                                    )
                                    .on_click(cx.listener(|editor, event: &ClickEvent, _, cx| {
                                        let tool = if event.modifiers().control {
                                            Tool::Remove
                                        } else {
                                            editor.tool
                                        };
                                        editor.apply_tool(tool, event.position(), cx);
                                    }))
                                    .on_drag(cx.entity().downgrade(), Self::drag_preview)
                                    .on_drop(cx.listener(Self::drop_checker))
                                    .child(self.board.clone()),
                            )
                            .child(
                                div()
                                    .v_flex()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .h_flex()
                                            .flex_wrap()
                                            .items_center()
                                            .justify_between()
                                            .gap(px(8.0))
                                            .child(
                                                div()
                                                    .h_flex()
                                                    .flex_wrap()
                                                    .items_center()
                                                    .gap(px(6.0))
                                                    .child(checker_chip(
                                                        colors[0],
                                                        white_on_board,
                                                        pips[0],
                                                        true,
                                                    ))
                                                    .child(checker_chip(
                                                        colors[1],
                                                        black_on_board,
                                                        pips[1],
                                                        false,
                                                    )),
                                            )
                                            .child(
                                                div()
                                                    .h_flex()
                                                    .flex_wrap()
                                                    .items_center()
                                                    .gap(px(4.0))
                                                    .child(copy_pid_pill)
                                                    .child(
                                                        ActionButton::new(
                                                            "position-editor-copy-full-id",
                                                        )
                                                        .icon(ActionIconName::Copy)
                                                        .label(t("copyFullId"))
                                                        .disabled(busy || !board_valid)
                                                        .palette(p)
                                                        .on_click(cx.listener(
                                                            |editor, _, _, cx| {
                                                                editor.copy_full_gnubg_id(cx);
                                                            },
                                                        )),
                                                    )
                                                    .child(
                                                        ActionButton::new(
                                                            "position-editor-copy-xgid",
                                                        )
                                                        .icon(ActionIconName::Copy)
                                                        .label(t("copyXgid"))
                                                        .disabled(busy || !board_valid)
                                                        .palette(p)
                                                        .on_click(cx.listener(
                                                            |editor, _, _, cx| {
                                                                editor.copy_xgid(cx);
                                                            },
                                                        )),
                                                    ),
                                            ),
                                    )
                                    .child(
                                        div().text_meta().text_color(p.muted).child(t("boardHint")),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .v_flex()
                            .w(px(396.0))
                            .flex_shrink_0()
                            .gap(px(10.0))
                            .child(position_card)
                            .child(match_card)
                            .child(cube_card),
                    ),
            )
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .justify_end()
                    .gap(px(8.0))
                    .pt(px(12.0))
                    .border_t_1()
                    .border_color(p.border)
                    .child(
                        ActionButton::new("position-editor-cancel")
                            .label(t("cancel"))
                            .palette(p)
                            .disabled(busy)
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .when(self.on_saved_stay.is_some(), |footer| {
                        footer.child(
                            ActionButton::new("position-editor-save-stay")
                                .icon(ActionIconName::Save)
                                .label(t("saveAndStay"))
                                .palette(p)
                                .disabled(busy)
                                .on_click(cx.listener(Self::submit_and_stay)),
                        )
                    })
                    .child(
                        ActionButton::new("position-editor-save")
                            .icon(ActionIconName::Save)
                            .label(t(if busy {
                                "saving"
                            } else if self.editing {
                                "saveVariant"
                            } else {
                                "save"
                            }))
                            .shortcut("Cmd+Enter")
                            .primary()
                            .palette(p)
                            .disabled(busy)
                            .on_click(cx.listener(Self::submit)),
                    ),
            )
    }
}

fn crawford_eligible(length: i32, scores: [i32; 2]) -> bool {
    length >= 2
        && scores.iter().all(|&s| (0..length).contains(&s))
        && scores.iter().filter(|&&s| s == length - 1).count() == 1
}

fn section_card(title: &'static str, badge: Option<SharedString>, p: NeonPalette) -> gpui_kit::Div {
    div()
        .v_flex()
        .gap(px(10.0))
        .p(px(12.0))
        .rounded(px(8.0))
        .bg(p.surface_alt)
        .border_1()
        .border_color(p.border)
        .child(
            div()
                .h_flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .text_label()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.text)
                        .child(title),
                )
                .when_some(badge, |header, text| {
                    header.child(
                        div()
                            .px(px(6.0))
                            .py(px(1.0))
                            .rounded(px(4.0))
                            .bg(p.surface)
                            .border_1()
                            .border_color(p.border)
                            .text_meta()
                            .tabular_nums()
                            .text_color(p.muted)
                            .child(text),
                    )
                }),
        )
}

fn preset_chip(
    id: SharedString,
    label: SharedString,
    active: bool,
    disabled: bool,
    p: NeonPalette,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let (bg, border, fg) = if disabled {
        (p.surface_alt, p.border, p.muted)
    } else if active {
        (p.selected, p.accent, p.accent)
    } else {
        (p.surface, p.control_border, p.text)
    };
    div()
        .id(id)
        .test_support()
        .h(px(24.0))
        .px(px(8.0))
        .h_flex()
        .items_center()
        .justify_center()
        .rounded(px(5.0))
        .border_1()
        .border_color(border)
        .bg(bg)
        .text_meta()
        .tabular_nums()
        .font_weight(FontWeight::MEDIUM)
        .text_color(fg)
        .when(disabled, |el| el.opacity(0.6).cursor(CursorStyle::Arrow))
        .when(!disabled, |el| {
            el.cursor_pointer()
                .hover(move |s| s.bg(p.selected).border_color(p.accent))
                .on_click(on_click)
        })
        .child(label)
}

fn labeled(label: &'static str, p: NeonPalette) -> gpui_kit::Div {
    div()
        .v_flex()
        .gap(px(4.0))
        .child(div().text_meta().text_color(p.muted).child(label))
}

fn parse_dice(roll: &str) -> Option<[i32; 2]> {
    let roll = roll.trim();
    if roll.is_empty() {
        return Some([0, 0]);
    }
    let digits: Vec<_> = roll
        .split(|c: char| c.is_whitespace() || c == '-')
        .collect::<String>()
        .chars()
        .collect();
    let [first, second] = digits.as_slice() else {
        return None;
    };
    let dice = [first.to_digit(10)? as i32, second.to_digit(10)? as i32];
    dice.iter().all(|d| (1..=6).contains(d)).then_some(dice)
}

/// Swaps White and Black checkers and mirrors points (`1 <-> 24`, `0 <-> 25`).
pub(crate) fn flip_board_colors(board: &[i32; 26]) -> [i32; 26] {
    let mut flipped = [0i32; 26];
    for (i, slot) in flipped.iter_mut().enumerate() {
        *slot = -board[25 - i];
    }
    flipped
}

/// Classic 6-point bearoff study template (15 checkers per side in home boards).
pub(crate) fn template_bearoff() -> [i32; 26] {
    let mut b = [0i32; 26];
    b[1] = 2;
    b[2] = 2;
    b[3] = 2;
    b[4] = 3;
    b[5] = 3;
    b[6] = 3;
    b[19] = -3;
    b[20] = -3;
    b[21] = -3;
    b[22] = -2;
    b[23] = -2;
    b[24] = -2;
    b
}

/// Classic 20-point holding game study template (15 checkers per side).
pub(crate) fn template_holding() -> [i32; 26] {
    let mut b = [0i32; 26];
    b[20] = 2;
    b[13] = 3;
    b[8] = 3;
    b[6] = 4;
    b[5] = 3;
    b[5] = 3;
    b[19] = -4;
    b[18] = -3;
    b[17] = -3;
    b[12] = -3;
    b[4] = -2;
    b
}

/// Classic 22/23 backgame study template (15 checkers per side).
pub(crate) fn template_backgame() -> [i32; 26] {
    let mut b = [0i32; 26];
    b[23] = 2;
    b[22] = 2;
    b[13] = 2;
    b[8] = 3;
    b[6] = 3;
    b[5] = 3;
    b[19] = -3;
    b[20] = -3;
    b[21] = -3;
    b[17] = -2;
    b[16] = -2;
    b[15] = -2;
    b
}

/// Formats a [`PositionSetup`] as a standard `XGID=...` string.
pub(crate) fn format_xgid(setup: &PositionSetup) -> String {
    let mut points = String::with_capacity(26);
    for &count in &setup.board {
        let ch = match count {
            0 => '-',
            1..=15 => (b'A' + (count as u8 - 1)) as char,
            -15..=-1 => (b'a' + ((-count) as u8 - 1)) as char,
            _ => '-',
        };
        points.push(ch);
    }
    let exp = if setup.cube_value >= 1 {
        setup.cube_value.trailing_zeros()
    } else {
        0
    };
    let owner = match setup.cube_owner {
        0 => "1",
        1 => "-1",
        _ => "0",
    };
    let turn = if setup.player == 0 { "1" } else { "-1" };
    let roll = if setup.dice == [0, 0] {
        "00".to_owned()
    } else {
        format!("{}{}", setup.dice[0], setup.dice[1])
    };
    let flags = if setup.length > 0 {
        i32::from(setup.crawford)
    } else {
        i32::from(setup.jacoby)
    };
    let limit = if setup.cube_enabled { exp.max(10) } else { 0 };
    format!(
        "XGID={points}:{exp}:{owner}:{turn}:{roll}:{}:{}:{flags}:{}:{limit}",
        setup.scores[0], setup.scores[1], setup.length
    )
}

/// Parses a plain 14-char GNUbg Position ID, a full `PositionID:MatchID` pair,
/// or an `XGID=...` string into a [`PositionSetup`].
pub(crate) fn parse_position_input(raw: &str, fallback: &PositionSetup) -> Option<PositionSetup> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    // 1. XGID=... format
    if let Some(rest) = trimmed
        .strip_prefix("XGID=")
        .or_else(|| trimmed.strip_prefix("xgid="))
    {
        let parts: [&str; 10] = rest.split(':').collect::<Vec<_>>().try_into().ok()?;
        let [
            points,
            exponent,
            owner,
            turn,
            roll,
            score_x,
            score_o,
            flags,
            length,
            limit,
        ] = parts;
        if points.len() != 26 {
            return None;
        }
        let mut board = [0i32; 26];
        for (slot, byte) in board.iter_mut().zip(points.bytes()) {
            *slot = match byte {
                b'-' => 0,
                b'A'..=b'O' => i32::from(byte - b'A' + 1),
                b'a'..=b'o' => -i32::from(byte - b'a' + 1),
                _ => return None,
            };
        }
        validate(&board).ok()?;
        let player = match turn.trim() {
            "1" => 0,
            "-1" => 1,
            _ => return None,
        };
        let exp: u32 = exponent.trim().parse().ok()?;
        if exp > 15 {
            return None;
        }
        let cube_value = 1i32 << exp;
        let cube_owner = match owner.trim() {
            "0" => 3,
            "1" => 0,
            "-1" => 1,
            _ => return None,
        };
        let cube_owner = if cube_value == 1 { 3 } else { cube_owner };
        let limit: u32 = limit.trim().parse().ok()?;
        let cube_enabled = limit > 0;
        let length: i32 = length.trim().parse().ok()?;
        let scores = [
            score_x.trim().parse::<i32>().ok()?,
            score_o.trim().parse::<i32>().ok()?,
        ];
        if !(0..32768).contains(&length)
            || scores
                .iter()
                .any(|&s| !(0..32768).contains(&s) || (length > 0 && s >= length))
        {
            return None;
        }
        let flags: u8 = flags.trim().parse().ok()?;
        let crawford = length > 0 && flags == 1 && crawford_eligible(length, scores);
        let jacoby = length == 0 && (flags & 1) != 0;
        let dice = match roll.trim().as_bytes() {
            b"" | b"00" | b"D" | b"d" => [0, 0],
            [a @ b'1'..=b'6', b @ b'1'..=b'6'] => [i32::from(a - b'0'), i32::from(b - b'0')],
            _ => return None,
        };
        return Some(PositionSetup {
            board,
            player,
            dice,
            length,
            scores,
            cube_value: if cube_enabled && !crawford {
                cube_value
            } else {
                1
            },
            cube_owner: if cube_enabled && !crawford {
                cube_owner
            } else {
                3
            },
            cube_enabled,
            crawford,
            jacoby,
        });
    }

    // 2. Full GNUbg ID (`PositionID:MatchID`, with optional "GNUbg ID:" prefix)
    let cleaned = trimmed
        .strip_prefix("GNUbg ID:")
        .or_else(|| trimmed.strip_prefix("gnubg id:"))
        .unwrap_or(trimmed)
        .trim();
    if let Some((pos_part, match_part)) = cleaned.split_once(':') {
        let pos_id = pos_part.trim();
        let match_id_str = match_part.trim();
        let mid = MatchId::decode(match_id_str)?;
        let board: [i32; 26] = decode_board(pos_id, match_id_str).ok()?.try_into().ok()?;
        let player = mid.get(MatchIdField::ON_ROLL);
        let cube_log2 = mid.get(MatchIdField::CUBE_LOG2).clamp(0, 15);
        let cube_value = 1i32 << cube_log2;
        let raw_owner = mid.get(MatchIdField::CUBE_OWNER);
        let cube_owner = if cube_value == 1 || raw_owner == 2 {
            3
        } else {
            raw_owner
        };
        let length = mid.get(MatchIdField::LENGTH).clamp(0, 32767);
        let scores = [
            mid.get(MatchIdField::SCORE_0).clamp(0, 32767),
            mid.get(MatchIdField::SCORE_1).clamp(0, 32767),
        ];
        let crawford = mid.get(MatchIdField::CRAWFORD) != 0 && crawford_eligible(length, scores);
        let jacoby = length == 0 && mid.get(MatchIdField::NO_JACOBY) == 0;
        let d0 = mid.get(MatchIdField::DIE_0);
        let d1 = mid.get(MatchIdField::DIE_1);
        let dice = if (1..=6).contains(&d0) && (1..=6).contains(&d1) {
            [d0, d1]
        } else {
            [0, 0]
        };
        return Some(PositionSetup {
            board,
            player,
            dice,
            length,
            scores,
            cube_value: if crawford { 1 } else { cube_value },
            cube_owner: if crawford { 3 } else { cube_owner },
            cube_enabled: true,
            crawford,
            jacoby,
        });
    }

    // 3. Plain 14-char GNUbg Position ID
    let board: [i32; 26] = decode_board(cleaned, &fallback.match_id())
        .ok()?
        .try_into()
        .ok()?;
    Some(PositionSetup {
        board,
        ..fallback.clone()
    })
}

pub(crate) fn open(
    source: Option<Uuid>,
    on_saved: impl Fn(&Position, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    open_inner(source, Rc::new(on_saved), None, window, cx);
}

pub(crate) fn open_with_stay(
    source: Option<Uuid>,
    on_saved_open: impl Fn(&Position, &mut App) + 'static,
    on_saved_stay: impl Fn(&Position, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    open_inner(
        source,
        Rc::new(on_saved_open),
        Some(Rc::new(on_saved_stay)),
        window,
        cx,
    );
}

fn open_inner(
    source: Option<Uuid>,
    on_saved: SavedCallback,
    on_saved_stay: Option<SavedCallback>,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(facade) = cx
        .try_global::<DesktopAppContext>()
        .and_then(DesktopAppContext::facade)
    else {
        return;
    };
    let Some(_) = cx.try_global::<TokioBridge>() else {
        return;
    };
    let locale = current_locale(cx);
    let busy = ModalBusyLock::new_entity(source.is_some(), cx);
    let editor = cx.new(|cx| {
        let inputs = Field::ALL.map(|field| {
            cx.new(|cx| {
                let state = InputState::new(window, cx);
                match field {
                    Field::Name => {
                        state.placeholder(I18n::t(locale, "position-editor", "namePlaceholder"))
                    }
                    Field::Dice => {
                        state.placeholder(I18n::t(locale, "position-editor", "diceHint"))
                    }
                    _ => state,
                }
            })
        });
        let subscriptions = inputs
            .iter()
            .zip(Field::ALL)
            .map(|(input, field)| {
                cx.subscribe_in(
                    input,
                    window,
                    move |editor: &mut PositionEditor, _, event: &InputEvent, window, cx| match (
                        field, event,
                    ) {
                        (Field::PositionId, InputEvent::PressEnter { .. }) => {
                            editor.load_position_id(window, cx);
                        }
                        (_, InputEvent::Change) => editor.changed(cx),
                        _ => {}
                    },
                )
            })
            .collect();

        let mut editor = PositionEditor {
            setup: PositionSetup::default(),
            inputs,
            focus_handle: cx.focus_handle(),
            tool: Tool::White,
            drag_source: None,
            undo: Vec::new(),
            redo: Vec::new(),
            board: cx.new(|cx| themed_board("position-editor-board", cx)),
            editing: source.is_some(),
            ready: source.is_none(),
            busy: busy.clone(),
            error: None,
            copied_pid: false,
            copy_generation: 0,
            facade: facade.clone(),
            on_saved,
            on_saved_stay,
            _subscriptions: subscriptions,
        };
        editor.initialize_inputs(window, cx);
        editor
    });

    let title = if source.is_some() { "edit" } else { "new" };
    let mut config = ModalConfig::new(I18n::t(locale, "position-editor", title))
        .size(ModalSize::ExtraWide)
        .dynamic_width(|window, _| {
            (f32::from(window.viewport_size().width) - 64.0).clamp(880.0, 1100.0)
        })
        .overlay_closable(false)
        .busy_lock(busy);
    if source.is_some() {
        config = config.subtitle(I18n::t(locale, "position-editor", "variantHint"));
    }
    let body = editor.clone();
    open_modal_dialog(
        window,
        cx,
        config,
        move |_, _| body.clone().into_any_element(),
        None::<fn(&mut Window, &mut App) -> AnyElement>,
        None,
    );

    if let Some(id) = source {
        let task = TokioBridge::read(cx, move || async move { facade.position_setup(id).await });
        let window_handle = window.window_handle();
        cx.spawn(async move |cx| {
            let result = task.await;
            let _ = window_handle.update(cx, |_, window, cx| {
                editor.update(cx, |editor, cx| {
                    editor.busy.set_busy_cx(false, cx);
                    match result {
                        Ok(Ok(setup)) => {
                            editor.setup = setup;
                            editor.initialize_inputs(window, cx);
                            editor.ready = true;
                        }
                        Ok(Err(err)) => {
                            editor.error = Some(format_domain_error(locale, &err).into())
                        }
                        Err(err) => {
                            editor.error = Some(format_task_interruption(locale, &err).into())
                        }
                    }
                    cx.notify();
                });
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui_kit::test]
    async fn pasting_a_position_id_loads_an_undoable_board_for_the_selected_player(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::{
            BorrowAppContext, Bounds, ClipboardItem, WindowBounds, WindowOptions, base::Root,
            point, size, test::TestWindowExt,
        };
        use neondojo::runtime::{CoreConfig, CoreRuntime};
        use std::{
            cell::RefCell,
            sync::Arc,
            time::{Duration, Instant},
        };

        struct Host;

        impl Render for Host {
            fn render(
                &mut self,
                _window: &mut Window,
                _cx: &mut Context<Self>,
            ) -> impl IntoElement {
                div().size_full()
            }
        }

        let directory = tempfile::tempdir().unwrap();
        let handle = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::configure_app(Default::default(), false, cx);
            TokioBridge::init(cx).unwrap();
            cx.background_executor().allow_parking();
            TokioBridge::handle(cx)
        });
        let config = CoreConfig::on_library(directory.path().join("editor.sqlite3"));
        let runtime = Arc::new(handle.block_on(CoreRuntime::start(config)).unwrap());
        let facade = runtime.facade();
        let (window, _) = cx
            .update(|cx| {
                cx.update_global::<DesktopAppContext, _>(|context, _| {
                    context.set_connected(runtime, facade);
                });
                gpui_kit::open_window(
                    WindowOptions {
                        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                            point(px(0.0), px(0.0)),
                            size(px(1440.0), px(900.0)),
                        ))),
                        ..WindowOptions::default()
                    },
                    cx,
                    |window, cx| {
                        let host = cx.new(|_| Host);
                        cx.new(|cx| Root::new(host, window, cx))
                    },
                )
            })
            .unwrap();

        // Black on roll, with checkers of both colors on the bar.
        const PID: &str = "YAAABAgAYAAAAA";
        const FIELD: &str = "position-editor-positionId";
        const LOAD: &str = "position-editor-load-position-id";
        let saved = Rc::new(RefCell::new(None));
        cx.update_window(window, |_, window, cx| {
            let on_saved = saved.clone();
            open(
                None,
                move |position, _| *on_saved.borrow_mut() = Some(position.clone()),
                window,
                cx,
            );
            window.render_frame(cx);
            window.within("position-editor-turn").click(1usize, cx);
            window.click("position-editor-dice", cx);
            window.input("5 2", cx);

            window.click(FIELD, cx);
            cx.write_to_clipboard(ClipboardItem::new_string(format!("  {PID}  ")));
            window.press("cmd-v", cx);
            assert_eq!(window.find(FIELD).value().map(str::trim), Some(PID));
            window.press("enter", cx);
        })
        .unwrap();

        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert_ne!(window.find("position-editor-undo").disabled(), Some(true));
            window.click(FIELD, cx);
            window.press("cmd-a", cx);
            window.input("4HPwATDgc/ABMA", cx);
            window.click(LOAD, cx);
            window.click("position-editor-undo", cx);

            window.click(FIELD, cx);
            window.press("cmd-a", cx);
            window.input("/////////////w", cx);
        })
        .unwrap();

        cx.update_window(window, |_, window, cx| {
            window.click(LOAD, cx);
            window.render_frame(cx);
            assert!(window.find("position-editor-error").visible());
            window.click("position-editor-save", cx);
        })
        .unwrap();

        let deadline = Instant::now() + Duration::from_secs(8);
        let position = loop {
            cx.run_until_parked();
            if let Some(position) = saved.borrow_mut().take() {
                break position;
            }
            assert!(
                Instant::now() < deadline,
                "the editor did not save the loaded board"
            );
            std::thread::sleep(Duration::from_millis(10));
        };
        let mut expected = [0; 26];
        expected[0] = -2;
        expected[6] = 2;
        expected[17] = -1;
        expected[25] = 1;
        assert_eq!(position.board.as_slice(), expected);
        assert_eq!(position.position_id, PID);
        assert_eq!(position.player, 1);
        assert_eq!(position.dice, [5, 2]);
    }

    #[test]
    fn places_and_removes_checkers_on_points_and_the_correct_bar() {
        let empty = [0; 26];
        assert!(Tool::White.apply(&empty, 0).is_none());
        assert!(Tool::Black.apply(&empty, 25).is_none());
        assert!(Tool::White.apply(&empty, -1).is_none());
        let board = Tool::White.apply(&empty, 25).unwrap();
        let board = Tool::Black.apply(&board, 0).unwrap();
        let board = Tool::White.apply(&board, 6).unwrap();
        assert_eq!([board[0], board[6], board[25]], [-1, 1, 1]);
        assert!(Tool::Black.apply(&board, 6).is_none());
        assert_eq!(Tool::Remove.apply(&board, 6).unwrap()[6], 0);
        assert!(Tool::White.apply(&initial_board(), 7).is_none());
    }

    #[test]
    fn dragging_moves_one_checker_even_when_all_fifteen_are_on_the_board() {
        let opening = initial_board();
        let board = move_checker(&opening, 6, 5).unwrap();
        assert_eq!((board[6], board[5]), (4, 1));
        assert_eq!(borne_off_counts(&board), [0, 0]);
        assert!(move_checker(&opening, 6, 1).is_none());
        assert!(move_checker(&opening, 6, 0).is_none());
        assert!(move_checker(&opening, WHITE_TRAY, 5).is_none());
    }

    #[test]
    fn dragging_transfers_checkers_between_a_point_the_bar_and_its_tray() {
        let opening = initial_board();
        let on_bar = move_checker(&opening, 19, 0).unwrap();
        assert_eq!((on_bar[19], on_bar[0]), (-4, -1));
        assert!(move_checker(&on_bar, 0, WHITE_TRAY).is_none());
        let off = move_checker(&on_bar, 0, BLACK_TRAY).unwrap();
        assert_eq!(borne_off_counts(&off), [0, 1]);
        assert_eq!(move_checker(&off, BLACK_TRAY, 19), Some(opening));
    }

    #[test]
    fn accepts_blank_or_two_valid_dice() {
        assert_eq!(parse_dice(""), Some([0, 0]));
        for roll in ["52", "5-2", "5 2"] {
            assert_eq!(parse_dice(roll), Some([5, 2]));
        }
        for roll in ["5", "50", "5 7", "123", "3,4"] {
            assert_eq!(parse_dice(roll), None);
        }
    }

    #[test]
    fn crawford_requires_exactly_one_side_one_away_in_match_play() {
        assert!(!crawford_eligible(0, [0, 0]));
        assert!(!crawford_eligible(1, [0, 0]));
        assert!(crawford_eligible(5, [4, 2]));
        assert!(crawford_eligible(5, [1, 4]));
        assert!(!crawford_eligible(5, [4, 4]));
        assert!(!crawford_eligible(5, [3, 2]));
        assert!(!crawford_eligible(5, [5, 2]));
        assert!(!crawford_eligible(5, [-1, 4]));
    }

    #[gpui_kit::test]
    async fn presets_rule_coupling_clear_dice_and_copy_position_id_work(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::{
            BorrowAppContext, Bounds, WindowBounds, WindowOptions, base::Root, point, size,
            test::TestWindowExt,
        };
        use neondojo::runtime::{CoreConfig, CoreRuntime};
        use std::sync::Arc;

        struct Host;

        impl Render for Host {
            fn render(
                &mut self,
                _window: &mut Window,
                _cx: &mut Context<Self>,
            ) -> impl IntoElement {
                div().size_full()
            }
        }

        let directory = tempfile::tempdir().unwrap();
        let handle = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::configure_app(Default::default(), false, cx);
            TokioBridge::init(cx).unwrap();
            cx.background_executor().allow_parking();
            TokioBridge::handle(cx)
        });
        let config = CoreConfig::on_library(directory.path().join("editor-ux.sqlite3"));
        let runtime = Arc::new(handle.block_on(CoreRuntime::start(config)).unwrap());
        let facade = runtime.facade();
        let (window, _) = cx
            .update(|cx| {
                cx.update_global::<DesktopAppContext, _>(|context, _| {
                    context.set_connected(runtime, facade);
                });
                gpui_kit::open_window(
                    WindowOptions {
                        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                            point(px(0.0), px(0.0)),
                            size(px(1440.0), px(900.0)),
                        ))),
                        ..WindowOptions::default()
                    },
                    cx,
                    |window, cx| {
                        let host = cx.new(|_| Host);
                        cx.new(|cx| Root::new(host, window, cx))
                    },
                )
            })
            .unwrap();

        cx.update_window(window, |_, window, cx| {
            open(None, |_, _| {}, window, cx);
            window.render_frame(cx);

            // Default is money game (length 0): Crawford disabled, Jacoby enabled, scores locked at 0.
            assert_eq!(window.find("position-editor-length").value(), Some("0"));
            assert_eq!(
                window.find("position-editor-crawford").disabled(),
                Some(true)
            );
            assert_ne!(window.find("position-editor-jacoby").disabled(), Some(true));
            window.click("position-editor-whiteScore", cx);
            window.input("3", cx);
            window.render_frame(cx);
            assert_eq!(window.find("position-editor-whiteScore").value(), Some("0"));

            // Pick a 7-point match preset: scores unlock, Jacoby disables.
            window.click("position-editor-length-preset-7", cx);
            window.render_frame(cx);
            assert_eq!(window.find("position-editor-length").value(), Some("7"));
            assert_eq!(window.find("position-editor-jacoby").disabled(), Some(true));
            window.click("position-editor-whiteScore", cx);
            window.press("cmd-a", cx);
            window.input("6", cx);
            window.render_frame(cx);
            assert_eq!(window.find("position-editor-whiteScore").value(), Some("6"));
            assert_ne!(
                window.find("position-editor-crawford").disabled(),
                Some(true)
            );

            // Pick cube preset 4, then disable cube: cube resets to 1 and cube presets ignore clicks.
            window.click("position-editor-cube-preset-4", cx);
            window.render_frame(cx);
            assert_eq!(window.find("position-editor-cubeValue").value(), Some("4"));
            window.click("position-editor-cube-enabled", cx);
            window.render_frame(cx);
            assert_eq!(window.find("position-editor-cubeValue").value(), Some("1"));
            window.click("position-editor-cube-preset-8", cx);
            window.render_frame(cx);
            assert_eq!(window.find("position-editor-cubeValue").value(), Some("1"));
            window.click("position-editor-cube-enabled", cx);
            window.render_frame(cx);
            window.click("position-editor-cube-preset-8", cx);
            window.render_frame(cx);
            assert_eq!(window.find("position-editor-cubeValue").value(), Some("8"));

            // Enter dice and clear them in one click.
            window.click("position-editor-dice", cx);
            window.input("6 4", cx);
            window.render_frame(cx);
            assert_eq!(window.find("position-editor-dice").value(), Some("6 4"));
            window.click("position-editor-clear-dice", cx);
            window.render_frame(cx);
            assert_eq!(window.find("position-editor-dice").value(), Some(""));

            // Load starting position and copy its live GNUbg Position ID to clipboard.
            window.click("position-editor-opening", cx);
            window.render_frame(cx);
            window.click("position-editor-copy-position-id", cx);
            window.render_frame(cx);
            let copied = cx
                .read_from_clipboard()
                .and_then(|item| item.text())
                .unwrap_or_default();
            assert_eq!(copied, "4HPwATDgc/ABMA");

            // Switching back to Money resets scores to 0 and re-enables Jacoby.
            window.click("position-editor-length-preset-0", cx);
            window.render_frame(cx);
            assert_eq!(window.find("position-editor-length").value(), Some("0"));
            assert_eq!(window.find("position-editor-whiteScore").value(), Some("0"));
            assert_eq!(window.find("position-editor-blackScore").value(), Some("0"));
            assert_ne!(window.find("position-editor-jacoby").disabled(), Some(true));
        })
        .unwrap();
    }

    #[test]
    fn parse_position_input_handles_xgid_full_gnubg_id_and_plain_position_id() {
        let fallback = PositionSetup::default();

        // 1. XGID round-trip (match play, Crawford, cube centered, dice 6-3, Black on roll)
        let setup = PositionSetup {
            board: template_holding(),
            player: 1,
            dice: [6, 3],
            length: 7,
            scores: [6, 3],
            cube_value: 1,
            cube_owner: 3,
            cube_enabled: true,
            crawford: true,
            jacoby: false,
        };
        let xgid = format_xgid(&setup);
        assert!(xgid.starts_with("XGID="));
        let parsed = parse_position_input(&xgid, &fallback).expect("valid XGID");
        assert_eq!(parsed.board, setup.board);
        assert_eq!(parsed.player, 1);
        assert_eq!(parsed.dice, [6, 3]);
        assert_eq!(parsed.length, 7);
        assert_eq!(parsed.scores, [6, 3]);
        assert!(parsed.crawford);
        assert!(!parsed.jacoby);

        // 2. Full GNUbg ID (`PositionID:MatchID`)
        let money_setup = PositionSetup {
            board: template_bearoff(),
            player: 0,
            dice: [5, 2],
            length: 0,
            scores: [0, 0],
            cube_value: 4,
            cube_owner: 0,
            cube_enabled: true,
            crawford: false,
            jacoby: true,
        };
        let full_id = format!(
            "{}:{}",
            position_id(&money_setup.board, money_setup.player),
            money_setup.match_id()
        );
        let parsed_full = parse_position_input(&full_id, &fallback).expect("valid GNUbg ID");
        assert_eq!(parsed_full.board, money_setup.board);
        assert_eq!(parsed_full.player, 0);
        assert_eq!(parsed_full.dice, [5, 2]);
        assert_eq!(parsed_full.length, 0);
        assert_eq!(parsed_full.cube_value, 4);
        assert_eq!(parsed_full.cube_owner, 0);
        assert!(parsed_full.jacoby);

        // 3. Plain 14-char Position ID preserves fallback match context
        let plain = position_id(&initial_board(), 0);
        let parsed_plain = parse_position_input(&plain, &money_setup).expect("valid 14-char ID");
        assert_eq!(parsed_plain.board, initial_board());
        assert_eq!(parsed_plain.cube_value, 4);
    }

    #[test]
    fn flip_board_colors_and_study_templates_are_valid() {
        for board in [template_bearoff(), template_holding(), template_backgame()] {
            assert!(validate_active(&board).is_ok());
            let flipped = flip_board_colors(&board);
            assert!(validate_active(&flipped).is_ok());
            assert_eq!(flip_board_colors(&flipped), board);
        }
    }
}
