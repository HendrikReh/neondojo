use super::*;
use crate::domain_error::DomainError;

/// Computes legal absolute checker paths without a live match or a database.
pub fn compute_checker_turns(
    board: &[i32; 26],
    player: i32,
    dice: [i32; 2],
) -> Result<Vec<CheckerTurn>, DomainError> {
    crate::backgammon::checker_paths(board, player, dice)
        .map(|paths| {
            paths
                .iter()
                .map(|path| CheckerTurn::from_path(path, player))
                .collect()
        })
        .map_err(|error| DomainError::invalid(error.to_string()))
}

pub(crate) async fn list_sessions_service(
    state: &AppState,
) -> Result<Vec<PlaySession>, DomainError> {
    let rows = recent_sessions(state).await?;
    let mut sessions = Vec::with_capacity(rows.len());
    for (session, sgf) in rows {
        // Keep the list bounded: only one source replay is queued at a time.
        sessions.push(present_with_results(session, sgf).await?);
    }
    Ok(sessions)
}

pub(crate) async fn get_session_service(
    state: &AppState,
    id: Uuid,
) -> Result<PlaySession, DomainError> {
    let row = saved(state, id).await?;
    let session = present_with_results(row.state, row.sgf).await?;
    neongammon::schedule_warmup(&session, state);
    Ok(session)
}

pub(crate) async fn history_snapshots_service(
    state: &AppState,
    id: Uuid,
    version: i64,
) -> Result<PlayHistorySnapshots, DomainError> {
    // Fetch state and its exact raw checkpoint together. No archive lookup or
    // native replay: detached sessions and unavailable engines remain readable.
    let checkpoint = saved(state, id).await?;
    if checkpoint.state.version != version {
        return Err(DomainError::conflict("Session changed; refresh history"));
    }
    let response = tokio::task::spawn_blocking(move || {
        build_history_snapshots(&checkpoint.state, &checkpoint.sgf)
    })
    .await
    .map_err(anyhow::Error::from)??;
    Ok(response)
}

pub(crate) async fn create_session_service(
    state: &AppState,
    request: CreatePlaySession,
) -> Result<PlaySession, DomainError> {
    let session = crate::engine::try_play_start(start_session(state.clone(), request))
        .await
        .ok_or_else(benchmark_conflict)??;
    Ok(session)
}

pub(crate) async fn act_in_session_service(
    state: &AppState,
    id: Uuid,
    request: PlayActionRequest,
) -> Result<PlaySession, DomainError> {
    perform_action(state, id, request).await
}

pub(crate) async fn change_mode_service(
    state: &AppState,
    id: Uuid,
    request: PlayModeRequest,
) -> Result<PlaySession, DomainError> {
    let previous = saved(state, id).await?;
    let mut session = previous.state;
    check_session_version(
        request.version,
        session.version,
        "Session changed; reload before changing playing mode",
    )?;
    pause::require_active(&session)?;
    if matches!(session.phase, PlayPhase::MatchOver) || reports::money_finished(&session) {
        return Err(DomainError::invalid(
            "Completed matches keep their playing mode",
        ));
    }
    if let Some(threshold) = validate_tutor_threshold(request.tutor_threshold)? {
        session.tutor_threshold = threshold;
    }
    if session.is_unplayed() {
        // Nothing was decided in the previous mode, so only the new one counts.
        session.learning_used = request.play_mode != PlayMode::Competition;
        session.game_learning_used = session.learning_used;
    } else {
        let learning = session.play_mode != PlayMode::Competition
            || request.play_mode != PlayMode::Competition;
        session.learning_used |= learning;
        session.game_learning_used |= learning;
    }
    session.play_mode = request.play_mode;
    if let Some(pending) = session.pending_decision.as_mut() {
        if session.play_mode == PlayMode::Coach
            || (session.play_mode == PlayMode::Training && session.training_auto_analysis)
        {
            pending.revealed = true;
        }
        pending.warning = session.play_mode == PlayMode::Tutor
            && pending.action.is_some()
            && pending
                .loss
                .is_some_and(|loss| loss >= session.tutor_threshold);
    }
    session.version += 1;
    persist_session(
        state,
        &session,
        &previous.undo_stack,
        &previous.sgf,
        &previous.native_id,
        request.version,
        false,
    )
    .await
}

pub(crate) async fn update_feedback_service(
    state: &AppState,
    id: Uuid,
    request: PlayFeedbackRequest,
) -> Result<PlaySession, DomainError> {
    let previous = saved(state, id).await?;
    let mut session = previous.state;
    check_session_version(
        request.version,
        session.version,
        "Session changed; reload before requesting feedback",
    )?;
    pause::require_active(&session)?;
    if session.play_mode == PlayMode::Competition {
        return Err(DomainError::invalid(
            "Feedback is available after a competition match",
        ));
    }
    if !session.is_human_turn()
        || !(matches!(session.phase, PlayPhase::Move | PlayPhase::DoubleResponse)
            || matches!(session.phase, PlayPhase::Roll) && session.can_double)
    {
        return Err(DomainError::invalid(
            "No human decision available for feedback",
        ));
    }
    if let Some(decision_id) = request.decision_id
        && session
            .pending_decision
            .as_ref()
            .is_none_or(|d| d.id != decision_id)
    {
        return Err(DomainError::invalid(
            "Feedback decision does not match pending decision",
        ));
    }
    session.game_learning_used = true;
    match request.operation {
        FeedbackOperation::Hint => {
            if session.pending_decision.is_none() {
                let alternatives = analyze_decision(&session, &previous.gnubg_path)
                    .await
                    .map_err(native_error)?;
                let mut decision = feedback::empty_decision(alternatives);
                decision.game_no = session.game_no;
                decision.history_index = session.history.len();
                session.pending_decision = Some(decision);
            }
            let pending = session
                .pending_decision
                .as_mut()
                .context("Hint analysis did not create a pending decision")?;
            pending.revealed = true;
            pending.assisted = true;
        }
        FeedbackOperation::Reveal => {
            let pending = session
                .pending_decision
                .as_mut()
                .ok_or_else(|| DomainError::invalid("No decision to reveal"))?;
            pending.revealed = true;
            pending.assisted = true;
        }
        FeedbackOperation::Retry => {
            let pending = session
                .pending_decision
                .as_mut()
                .ok_or_else(|| DomainError::invalid("No decision to retry"))?;
            if pending.action.is_none() {
                return Err(DomainError::invalid("Choose a move before retrying"));
            }
            pending.action = None;
            pending.move_index = None;
            pending.retry_count += 1;
            pending.assisted = true;
            pending.warning = false;
        }
    }
    session.version += 1;
    persist_session(
        state,
        &session,
        &previous.undo_stack,
        &previous.sgf,
        &previous.native_id,
        request.version,
        false,
    )
    .await
}

pub(crate) async fn review_session_service(
    state: &AppState,
    id: Uuid,
    request: PlayReviewRequest,
) -> Result<PlaySession, DomainError> {
    let previous = saved(state, id).await?;
    let mut session = previous.state;
    check_session_version(
        request.version,
        session.version,
        "Session changed; reload before reviewing",
    )?;
    pause::require_active(&session)?;
    if !matches!(session.phase, PlayPhase::MatchOver) && !reports::money_finished(&session) {
        return Err(DomainError::invalid(
            "Complete the match or money game before reviewing",
        ));
    }
    if session.review.is_some() {
        return present_with_results(session, previous.sgf).await;
    }
    reports::build(&mut session, &previous.sgf, &previous.gnubg_path)
        .await
        .map_err(native_error)?;

    session.version += 1;
    persist_session(
        state,
        &session,
        &previous.undo_stack,
        &previous.sgf,
        &previous.native_id,
        request.version,
        false,
    )
    .await
}

pub(crate) async fn export_session_sgf_service(
    state: &AppState,
    id: Uuid,
) -> Result<String, DomainError> {
    let row = saved(state, id).await?;
    Ok(forfeit::annotate(
        &row.state,
        named_export(
            &if row.sgf.is_empty() {
                format!(
                    "(;FF[4]GM[6]MI[length:{}][game:0][ws:0][bs:0]PW[White]PB[Black]RU[Crawford])\n",
                    row.state.match_length
                )
            } else {
                row.sgf
            },
            &row.state.human_name,
            row.state.human_player,
            row.state.player_name(1 - row.state.human_player),
        ),
    ))
}

pub(super) fn benchmark_conflict() -> DomainError {
    DomainError::conflict("A benchmark is using the engines; retry after it finishes")
}

pub(super) fn native_error(error: anyhow::Error) -> DomainError {
    tracing::warn!(error=?error,"Play action failed; no session changes saved");
    if let Some(profile) = error.downcast_ref::<crate::engines::UnsupportedNeonGammonProfile>() {
        let mut domain = DomainError::invalid(format!(
            "This session was saved for NeonGammon {}, which this NeonDojo release does not include, \
             so the bot cannot continue it. The saved session is unchanged. Start a new match to play NeonGammon.",
            profile.package_version
        ));
        domain.body.code = Some("neongammon_profile_unsupported".into());
        return domain;
    }
    DomainError::unavailable(format!(
        "The engines could not complete this action; the saved session is unchanged. {error}"
    ))
}

pub(super) fn check_session_version(
    expected: i64,
    actual: i64,
    conflict_message: &str,
) -> Result<(), DomainError> {
    if expected != actual {
        return Err(DomainError::conflict(conflict_message));
    }
    if expected < 0 || expected == i64::MAX {
        return Err(DomainError::invalid("Invalid session version"));
    }
    Ok(())
}

pub(super) fn validate_tutor_threshold(threshold: Option<f64>) -> Result<Option<f64>, DomainError> {
    if let Some(value) = threshold {
        if !crate::settings::valid_tutor_threshold(value) {
            return Err(DomainError::invalid(
                "tutor_threshold must be greater than 0 and at most 1",
            ));
        }
        return Ok(Some(value));
    }
    Ok(None)
}

pub(super) async fn start_session(
    state: AppState,
    request: CreatePlaySession,
) -> Result<PlaySession, DomainError> {
    if !crate::settings::valid_human_player(request.human_player)
        || !crate::settings::valid_play_match_length(request.match_length)
    {
        return Err(DomainError::invalid(
            "human_player must be 0 or 1 and match_length must be 0 (money game) or 1..25",
        ));
    }
    let (mut settings, error_thresholds) = crate::settings::load_play_settings(&state).await?;
    request.apply_match_choices(&mut settings)?;
    let tutor_threshold =
        validate_tutor_threshold(request.tutor_threshold)?.unwrap_or(error_thresholds.error);
    if crate::benchmarks::has_live_run(&state).await? {
        return Err(benchmark_conflict());
    }
    let gnubg_bot =
        request.opponent == PlayOpponent::Bot && settings.play_engine == EngineId::Gnubg.id();
    let (pinned_path, gnu_version) =
        if gnubg_bot || settings.analysis_engine == EngineId::Gnubg.id() {
            let path = resolve_binary_async(&settings.gnubg_path)
                .await
                .map_err(native_error)?;
            let version = Engine::new(path.clone())
                .interactive()
                .version()
                .await
                .map_err(native_error)?;
            (path, Some(version))
        } else {
            (settings.gnubg_path.clone(), None)
        };
    let rules_version = if gnubg_bot {
        gnu_version.clone().context("Missing GNUbg version")?
    } else {
        RULES_VERSION.into()
    };
    let rules = crate::settings::EngineSnapshot {
        engine_id: if gnubg_bot {
            EngineId::Gnubg.id()
        } else {
            "neondojo"
        }
        .into(),
        gnubg_path: pinned_path.clone(),
        engine_version: Some(rules_version.clone()),
        // The rules process plays the bot's turns itself when the bot is GNUbg.
        gnubg_threads: settings.gnubg_play_threads.filter(|_| gnubg_bot),
        gnubg_move_filter: None,
        neongammon: None,
        tachiai: None,
        puretd: None,
    };
    let play_snapshot = async |id: &str,
                               gnubg_threads: Option<i32>,
                               neongammon_threads: u32,
                               plies: i32|
           -> Result<crate::settings::EngineSnapshot, DomainError> {
        if id == EngineId::Gnubg.id() {
            return Ok(crate::settings::EngineSnapshot {
                engine_id: id.into(),
                engine_version: gnu_version.clone(),
                gnubg_threads: gnubg_threads.filter(|&n| n != 1),
                ..rules.clone()
            });
        }
        crate::settings::snapshot_for(
            &state,
            id,
            &pinned_path,
            gnubg_threads,
            neongammon_threads,
            plies,
        )
        .await
        .map_err(native_error)
    };
    let (bot, engine_info) = if request.opponent == PlayOpponent::Human {
        (
            rules.clone(),
            PlayEngine {
                id: "human".into(),
                version: rules_version,
                plies: 1,
                top_two: false,
                difficulty: None,
            },
        )
    } else {
        let bot = crate::settings::for_play(
            play_snapshot(
                &settings.play_engine,
                settings.gnubg_play_threads,
                settings.neongammon_play_threads(),
                settings.play_plies,
            )
            .await?,
        )
        .await;
        if request.play_difficulty.is_some() && bot.neongammon.is_none() {
            return Err(DomainError::invalid(
                "Difficulty presets require NeonGammon",
            ));
        }
        let version = bot
            .engine_version
            .clone()
            .context("Playing engine has no verified version")
            .map_err(native_error)?;
        let engine_info = PlayEngine {
            id: settings.play_engine.clone(),
            version,
            plies: settings.play_plies,
            top_two: settings.play_top_two,
            difficulty: request.play_difficulty,
        };
        (bot, engine_info)
    };
    let analysis = if let Some(profile) = &bot.neongammon
        && settings.analysis_engine == settings.play_engine
        && settings.analysis_plies == profile.plies
        && settings.neongammon_analysis_threads() == profile.threads
    {
        bot.clone()
    } else {
        play_snapshot(
            &settings.analysis_engine,
            settings.gnubg_threads,
            settings.neongammon_analysis_threads(),
            settings.analysis_plies,
        )
        .await?
    };
    let play_mode = request.play_mode.unwrap_or(match request.opponent {
        PlayOpponent::Human => PlayMode::Competition,
        PlayOpponent::Bot => settings.default_play_mode,
    });
    let learning_used = play_mode != PlayMode::Competition;
    let human_name = if settings.player_name.is_empty() {
        match request.opponent {
            PlayOpponent::Human => {
                if request.human_player == 0 {
                    "White".into()
                } else {
                    "Black".into()
                }
            }
            PlayOpponent::Bot => "Human".into(),
        }
    } else {
        settings.player_name
    };
    let opponent_name = (request.opponent == PlayOpponent::Human).then(|| {
        request
            .opponent_name
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| {
                if request.human_player == 0 {
                    "Black".into()
                } else {
                    "White".into()
                }
            })
    });
    let id = Uuid::new_v4();
    let mut session = PlaySession {
        opponent: request.opponent,
        opponent_name,
        manual_dice: request.manual_dice,
        can_take_back: false,
        take_back_count: 0,
        paused: false,
        engine_snapshots: PlayEngineSnapshots {
            rules,
            bot,
            analysis,
        },
        money_session_ended: false,
        match_forfeited: false,
        game_results: None,
        study_report_id: None,
        study_report_version: None,
        review_game_no: None,
        game_learning_used: learning_used,
        library_match_id: None,
        learning_used,
        play_mode,
        tutor_threshold,
        error_thresholds,
        training_auto_analysis: request
            .training_auto_analysis
            .unwrap_or(settings.training_auto_analysis),
        analysis_plies: settings.analysis_plies,
        pending_decision: None,
        review: None,
        decisions: vec![],
        id,
        version: 0,
        human_player: request.human_player,
        human_name,
        match_length: request.match_length,
        bearoff_direction: settings.bearoff_direction,
        engine: engine_info,
        position: Position {
            cube_enabled: None,
            id,
            match_uuid: id,
            ordinal: 0,
            game_no: 1,
            ply: 0,
            player: request.human_player,
            dice: vec![],
            board: vec![],
            position_id: String::new(),
            gnubg_match_id: String::new(),
            notation: String::new(),
        },
        phase: PlayPhase::OpeningRoll,
        can_double: false,
        legal_moves: vec![],
        legal_turns: None,
        history: vec![],
        scores: [0, 0],
        game_no: 1,
        winner: None,
        opening: None,
    };
    if gnubg_bot {
        probe_native(&session.rules_engine()?)
            .await
            .map_err(native_error)?;
    }
    stage_opening(&mut session, None)?;
    insert_saved_session(&state, &mut session, &pinned_path).await?;
    neongammon::schedule_warmup(&session, &state);
    Ok(session)
}

pub(super) async fn perform_action(
    state: &AppState,
    id: Uuid,
    request: PlayActionRequest,
) -> Result<PlaySession, DomainError> {
    let previous = saved(state, id).await?;
    check_session_version(
        request.version,
        previous.state.version,
        "Session changed; reload before playing",
    )?;
    if matches!(request.action, PlayAction::Pause | PlayAction::Resume) {
        if request.move_index.is_some()
            || request.resign_level.is_some()
            || request.decision_id.is_some()
            || request.dice.is_some()
        {
            return Err(DomainError::invalid(
                "Pausing and resuming only require a session version",
            ));
        }
        return pause::transition(state, previous, matches!(request.action, PlayAction::Pause))
            .await;
    }
    if matches!(request.action, PlayAction::ForfeitMatch) {
        return forfeit::finish(state, previous, &request).await;
    }
    if matches!(request.action, PlayAction::TakeBack) {
        return take_back(state, previous, &request).await;
    }
    let (action, notation) = validate_action(&previous.state, &request)?;
    let mut working = previous.state.clone();
    let mut undo_stack = previous.undo_stack;
    working.learning_used |= working.play_mode != PlayMode::Competition;
    working.game_learning_used |= working.play_mode != PlayMode::Competition;
    if matches!(request.action, PlayAction::EndSession) {
        if working.review.is_none() {
            reports::build(&mut working, &previous.sgf, &previous.gnubg_path)
                .await
                .map_err(native_error)?;
        }
        working.phase = PlayPhase::MatchOver;
        working.money_session_ended = true;
        working.version += 1;
        return persist_session(
            state,
            &working,
            &undo_stack,
            &previous.sgf,
            &previous.native_id,
            request.version,
            false,
        )
        .await;
    }
    validate_pending_decision(&working, &request, action)?;
    let is_decision = working.is_human_turn()
        && (matches!(
            request.action,
            PlayAction::Move
                | PlayAction::Pass
                | PlayAction::Double
                | PlayAction::Take
                | PlayAction::Drop
        ) || (matches!(request.action, PlayAction::Roll) && working.can_double));
    if is_decision
        && request.decision_id.is_none()
        && (working.play_mode != PlayMode::Competition || working.pending_decision.is_some())
    {
        let alternatives = if let Some(pending) = &working.pending_decision {
            pending.alternatives.clone()
        } else {
            let start = std::time::Instant::now();
            let alternatives = analyze_decision(&working, &previous.gnubg_path)
                .await
                .map_err(native_error)?;
            tracing::debug!(elapsed_ms=start.elapsed().as_millis() as u64, engine=%working.engine_snapshots.analysis.engine_id,"Play decision analysis");
            alternatives
        };
        stage_choice(&mut working, action, request.move_index, alternatives)?;
        if should_pause_for_feedback(&working, &request.action) {
            working.version += 1;
            return persist_session(
                state,
                &working,
                &undo_stack,
                &previous.sgf,
                &previous.native_id,
                request.version,
                false,
            )
            .await;
        }
    }
    // Native action is the sole commit point. A failed process leaves the
    // original pending checkpoint and its version untouched.
    let should_checkpoint = working.supports_take_back()
        && match request.action {
            PlayAction::OpeningRoll => working.manual_dice,
            PlayAction::StartOpeningMove => false,
            PlayAction::Roll
            | PlayAction::Move
            | PlayAction::Pass
            | PlayAction::Double
            | PlayAction::Take
            | PlayAction::Drop
            | PlayAction::Resign
            | PlayAction::NextGame => true,
            PlayAction::EndSession
            | PlayAction::Pause
            | PlayAction::Resume
            | PlayAction::ForfeitMatch
            | PlayAction::TakeBack => false,
        };
    let checkpoint = should_checkpoint
        .then(|| PlayCheckpoint::capture(&previous.state, &previous.sgf, &previous.native_id));
    let mut completed_report = None;
    let (mut session, sgf, native_id) = if matches!(request.action, PlayAction::NextGame) {
        if reports::money_finished(&working) {
            if working.review.is_none() {
                reports::build(&mut working, &previous.sgf, &previous.gnubg_path)
                    .await
                    .map_err(native_error)?;
            }
            completed_report = Some(working.clone());
            working.review = None;
            working.study_report_id = None;
            working.study_report_version = None;
            working.review_game_no = None;
            working.game_learning_used = working.play_mode != PlayMode::Competition;
        }
        working.version += 1;
        stage_opening(&mut working, Some(&previous.sgf))?;
        (working, previous.sgf, previous.native_id)
    } else {
        let checkpoint = if previous.sgf.is_empty() {
            None
        } else {
            Some((previous.sgf.as_str(), previous.native_id.as_str()))
        };
        let start = std::time::Instant::now();
        let (snapshot, sgf) = native(
            &working,
            checkpoint,
            action,
            notation,
            request.resign_level,
            request.dice,
        )
        .await
        .map_err(native_error)?;
        tracing::debug!(
            elapsed_ms = start.elapsed().as_millis() as u64,
            "Play native turn"
        );
        if snapshot.resignation_declined {
            return Err(DomainError::invalid(
                "The bot declined this resignation. Choose a higher level or continue playing; the saved game is unchanged",
            ));
        }
        working.version += 1;
        let native_id = apply_snapshot(&mut working, snapshot)?;
        (working, sgf, native_id)
    };
    // Resignation abandons a hint/retry checkpoint; its checker/cube choice
    // was never played and must not become a committed learning decision.
    if let Some(mut decision) = session.pending_decision.take()
        && !matches!(request.action, PlayAction::Resign)
    {
        decision.committed = true;
        session.decisions.push(decision);
    }
    if let Some(checkpoint) = checkpoint {
        push_take_back_checkpoint(&session, &mut undo_stack, checkpoint);
    }
    let start = std::time::Instant::now();
    let result = persist_session_with_report(
        state,
        &session,
        &undo_stack,
        &sgf,
        &native_id,
        request.version,
        true,
        completed_report.as_ref(),
    )
    .await;
    tracing::debug!(
        elapsed_ms = start.elapsed().as_millis() as u64,
        "Play persistence"
    );
    result
}

pub(super) fn validate_take_back(
    session: &PlaySession,
    undo_stack: &[PlayCheckpoint],
    request: &PlayActionRequest,
) -> Result<(), DomainError> {
    if request.move_index.is_some()
        || request.resign_level.is_some()
        || request.decision_id.is_some()
        || request.dice.is_some()
    {
        return Err(DomainError::invalid(
            "Taking back a turn only requires a session version",
        ));
    }
    pause::require_active(session)?;
    if session.money_session_ended {
        return Err(DomainError::invalid("This money session has ended"));
    }
    if !session.supports_take_back() {
        return Err(DomainError::invalid(
            "Take-back is only available for Two Humans or manual dice matches",
        ));
    }
    if undo_stack.is_empty() {
        return Err(DomainError::invalid("No previous turn to take back"));
    }
    Ok(())
}

async fn take_back(
    state: &AppState,
    previous: Saved,
    request: &PlayActionRequest,
) -> Result<PlaySession, DomainError> {
    validate_take_back(&previous.state, &previous.undo_stack, request)?;
    let mut session = previous.state;
    let mut undo_stack = previous.undo_stack;
    let checkpoint = undo_stack
        .pop()
        .ok_or_else(|| DomainError::invalid("No previous turn to take back"))?;
    let (sgf, native_id) = session.restore_checkpoint(checkpoint);
    session.version += 1;
    persist_session_rewind(
        state,
        &session,
        &undo_stack,
        &sgf,
        &native_id,
        request.version,
    )
    .await
}

fn validate_pending_decision(
    working: &PlaySession,
    request: &PlayActionRequest,
    action: &str,
) -> Result<(), DomainError> {
    if let Some(pending) = &working.pending_decision {
        if let Some(choice) = &pending.action {
            if request.decision_id != Some(pending.id)
                || choice != action
                || pending.move_index != request.move_index
            {
                return Err(DomainError::invalid(
                    "Continue or retry the pending decision before playing",
                ));
            }
        } else if request.decision_id.is_some() {
            return Err(DomainError::invalid("Choose a decision before continuing"));
        }
    } else if request.decision_id.is_some() {
        return Err(DomainError::invalid("No pending decision to continue"));
    }
    Ok(())
}

pub(super) async fn present_with_results(
    session: PlaySession,
    sgf: String,
) -> Result<PlaySession, DomainError> {
    Ok(
        tokio::task::spawn_blocking(move || {
            let mut session = project_game_results(session, &sgf);
            session.legal_turns = None;
            if matches!(session.phase, PlayPhase::Move) {
                match live_checker_turns(&session) {
                    Ok(turns) => session.legal_turns = Some(turns),
                    Err(error) => tracing::warn!(session_id = %session.id, %error, "Cannot project live checker turns"),
                }
            }
            session
        })
            .await
            .map_err(anyhow::Error::from)?,
    )
}

pub(super) fn native_move_board(
    board: &[i32],
    player: i32,
    dice: &[i32],
    choice: &PlayMove,
) -> anyhow::Result<[i32; 26]> {
    let before: [i32; 26] = board.try_into().context("Invalid legal-move board")?;
    let dice: [i32; 2] = dice.try_into().context("Invalid legal-move dice")?;
    let mut pairs = Vec::new();
    for step in &choice.steps {
        let point = |point: i32| -> anyhow::Result<usize> {
            if point == -1 && player == 0 || point == 26 && player == 1 {
                return Ok(0);
            }
            let relative = if player == 0 { point } else { 25 - point };
            ensure!(
                (0..=25).contains(&relative),
                "Invalid native legal move coordinate"
            );
            Ok(relative as usize)
        };
        pairs.push((point(step.from)?, point(step.to)?));
    }
    let mut expanded = before;
    let steps = crate::backgammon::expand_joined_play(&mut expanded, player, dice, &pairs)?;
    crate::backgammon::apply_checker_turn(&before, player, dice, &steps)
}

/// Matches individual legal paths to the session's engine move catalog, including joined moves.
pub fn live_checker_turns(session: &PlaySession) -> anyhow::Result<Vec<LiveCheckerTurn>> {
    if session.legal_moves.is_empty() {
        return Ok(Vec::new());
    }
    let position = &session.position;
    let board = position
        .board
        .as_slice()
        .try_into()
        .context("Invalid saved board")?;
    let dice = position
        .dice
        .as_slice()
        .try_into()
        .context("Invalid saved roll")?;
    let paths = crate::backgammon::checker_paths(board, position.player, dice)?;
    let mut native_boards = HashMap::new();
    for (index, choice) in session.legal_moves.iter().enumerate() {
        let end = native_move_board(&position.board, position.player, &position.dice, choice)?;
        native_boards.entry(end).or_insert(index);
    }
    let turns = paths
        .into_iter()
        .filter_map(|path| {
            let &move_index = native_boards.get(&path.board)?;
            Some(LiveCheckerTurn {
                turn: CheckerTurn::from_path(&path, position.player),
                move_index,
            })
        })
        .collect::<Vec<_>>();
    ensure!(
        !turns.is_empty(),
        "No checker path matches the rule engine's legal moves"
    );
    Ok(turns)
}

fn aligned_history_events(
    history: &[PlayHistory],
    sgf: &str,
) -> anyhow::Result<(
    Option<crate::import::ImportedMatch>,
    Vec<crate::import::sgf::SourceMove>,
)> {
    let (imported, events) = if sgf.trim().is_empty() {
        (None, Vec::new())
    } else {
        let mut events = Vec::new();
        let (_, imported) =
            library::normalize_and_replay_native(sgf.to_owned(), true, Some(&mut events))?;
        (Some(imported), events)
    };
    ensure!(
        events.len() == history.len(),
        "Saved history differs from checkpoint event count"
    );
    for (event, record) in events.iter().zip(history) {
        ensure!(
            event.player == record.player,
            "Saved history differs from checkpoint player"
        );
        let action = record.notation.trim().to_ascii_lowercase();
        let record_kind = match action.as_str() {
            "double" | "take" | "drop" => "cube",
            "resign" => "resign",
            _ => "checker",
        };
        ensure!(
            event.kind == record_kind,
            "Saved history differs from checkpoint action kind"
        );
        if event.kind != "checker" {
            ensure!(
                event.notation.eq_ignore_ascii_case(&action),
                "Saved history differs from checkpoint action"
            );
            ensure!(
                record.dice.is_empty(),
                "Cube/resignation history contains dice"
            );
        } else {
            let mut record_dice = record.dice.clone();
            record_dice.sort_unstable();
            let mut source_dice = event.dice.to_vec();
            source_dice.sort_unstable();
            ensure!(
                record_dice == source_dice,
                "Saved history differs from checkpoint dice"
            );
        }
    }
    Ok((imported, events))
}

pub(super) fn project_game_results(mut session: PlaySession, sgf: &str) -> PlaySession {
    // Project after persistence, never write derived results into legacy state.
    session.game_results = None;
    if let Ok((Some(imported), events)) = aligned_history_events(&session.history, sgf) {
        let results = imported
            .games
            .into_iter()
            .filter_map(|game| {
                let result = game.result?;
                let history_index = events
                    .iter()
                    .rposition(|event| event.game_no == game.game_no)?;
                Some(PlayGameResult {
                    game_no: game.game_no,
                    history_index,
                    result,
                })
            })
            .collect::<Vec<_>>();
        session.game_results = Some(results);
    }
    present(session)
}

pub(crate) fn build_history_snapshots(
    session: &PlaySession,
    sgf: &str,
) -> anyhow::Result<PlayHistorySnapshots> {
    let (_, events) = aligned_history_events(&session.history, sgf)?;
    let mut ply = 0;
    let mut game_no = 0;
    let mut items = Vec::with_capacity(events.len());
    for (index, (event, record)) in events.into_iter().zip(&session.history).enumerate() {
        if event.game_no != game_no {
            game_no = event.game_no;
            ply = 0;
        }
        if let Some(checker_ply) = event.checker_ply {
            ply = checker_ply;
        }
        let before = Position {
            cube_enabled: None,
            id: session.id,
            match_uuid: session.id,
            ordinal: index.try_into()?,
            game_no: event.game_no,
            ply,
            player: event.player,
            dice: record.dice.clone(),
            board: event.board,
            position_id: event.position_id,
            gnubg_match_id: event.match_id,
            notation: event.notation,
        };
        let after_board: [i32; 26] = event.after_board.as_slice().try_into()?;
        // IDs encode checkers relative to player-on-roll, while the review
        // perspective remains the action's actor (also true for cube replies).
        let after_on_roll = crate::backgammon::ids::on_roll(&event.after_match_id)
            .context("Invalid GNUbg Match ID")?;
        let after = Position {
            board: event.after_board,
            position_id: crate::backgammon::ids::position_id(&after_board, after_on_roll),
            gnubg_match_id: event.after_match_id,
            dice: vec![],
            notation: String::new(),
            ..before.clone()
        };
        items.push(PlayHistorySnapshot {
            index,
            game_no: event.game_no,
            move_no: event.move_no,
            kind: event.kind.into(),
            before,
            after,
        });
    }
    Ok(PlayHistorySnapshots {
        session_id: session.id,
        version: session.version,
        items,
    })
}

// Staging does not consume RNG or begin a native game. For later games the
// previous native checkpoint already contains NextTurn's Crawford transition.
pub(super) fn stage_opening(
    session: &mut PlaySession,
    previous: Option<&str>,
) -> anyhow::Result<()> {
    let crawford = crate::backgammon::game::is_crawford(
        session.match_length,
        session.scores,
        previous.is_some_and(|sgf| sgf.contains("CrawfordGame")),
    );
    if previous.is_some() {
        session.game_no += 1;
    }
    let board = crate::backgammon::initial_board();
    session.position = Position {
        cube_enabled: None,
        id: session.id,
        match_uuid: session.id,
        ordinal: session.version.try_into()?,
        game_no: session.game_no,
        ply: session.history.len().try_into()?,
        player: session.human_player,
        dice: vec![],
        board: board.to_vec(),
        position_id: crate::backgammon::ids::position_id(&board, session.human_player),
        gnubg_match_id: crate::backgammon::ids::match_id(
            session.match_length,
            session.scores,
            1,
            -1,
            crawford,
            session.match_length == 0,
            session.human_player,
            [0, 0],
        ),
        notation: String::new(),
    };
    session.phase = PlayPhase::OpeningRoll;
    session.opening = None;
    session.winner = None;
    session.legal_moves.clear();
    session.can_double = false;
    Ok(())
}

// Internal checkpoints keep native names so old GNUbg's 31-byte name buffer
// cannot truncate a user's UTF-8 name during restore. Export full saved names
// by replacing root player properties outside escaped SGF values.
pub(crate) fn named_export(sgf: &str, human: &str, player: i32, bot: &str) -> String {
    let names = if player == 0 {
        [
            crate::import::sgf::escape_value(human),
            crate::import::sgf::escape_value(bot),
        ]
    } else {
        [
            crate::import::sgf::escape_value(bot),
            crate::import::sgf::escape_value(human),
        ]
    };
    let bytes = sgf.as_bytes();
    let mut replacements = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_uppercase() {
            let start = i;
            while i < bytes.len() && bytes[i].is_ascii_uppercase() {
                i += 1;
            }
            let key = &sgf[start..i];
            while i < bytes.len() && bytes[i] == b'[' {
                i += 1;
                let start = i;
                while i < bytes.len() && bytes[i] != b']' {
                    if bytes[i] == b'\\' {
                        i += 1;
                    }
                    i += 1;
                }
                if let Some(index) = match key {
                    "PW" => Some(0),
                    "PB" => Some(1),
                    _ => None,
                } {
                    replacements.push((start, i, names[index].as_str()));
                }
                i += 1;
            }
        } else {
            i += 1;
        }
    }
    let mut result = sgf.to_owned();
    for (start, end, name) in replacements.into_iter().rev() {
        result.replace_range(start..end, name);
    }
    result
}

pub(super) fn validate_action<'a>(
    session: &'a PlaySession,
    request: &PlayActionRequest,
) -> Result<(&'static str, Option<&'a str>), DomainError> {
    pause::require_active(session)?;
    if !matches!(request.action, PlayAction::Move) && request.move_index.is_some() {
        return Err(DomainError::invalid("move is only valid for checker moves"));
    }
    if matches!(request.action, PlayAction::Resign) {
        if !request
            .resign_level
            .is_some_and(|level| (1..=3).contains(&level))
        {
            return Err(DomainError::invalid("Choose resignation level 1, 2, or 3"));
        }
    } else if request.resign_level.is_some() {
        return Err(DomainError::invalid(
            "resign_level is only valid for resignation",
        ));
    }
    if session.money_session_ended {
        return Err(DomainError::invalid("This money session has ended"));
    }
    let expects_dice =
        session.manual_dice && matches!(request.action, PlayAction::OpeningRoll | PlayAction::Roll);
    if expects_dice {
        let Some([d1, d2]) = request.dice else {
            return Err(DomainError::invalid(
                "Enter both dice (1 to 6) for manual dice mode",
            ));
        };
        if !(1..=6).contains(&d1) || !(1..=6).contains(&d2) {
            return Err(DomainError::invalid("Each die must be between 1 and 6"));
        }
        if matches!(request.action, PlayAction::OpeningRoll) && d1 == d2 {
            return Err(DomainError::invalid(
                "Opening roll dice must be different so one player starts",
            ));
        }
    } else if request.dice.is_some() {
        return Err(DomainError::invalid(
            "Manual dice are only valid for roll actions when manual dice mode is enabled",
        ));
    }
    if !session.is_human_turn()
        && !matches!(
            (&session.phase, &request.action),
            (PlayPhase::OpeningRoll, PlayAction::OpeningRoll)
                | (PlayPhase::OpeningResult, PlayAction::StartOpeningMove)
                | (PlayPhase::Roll, PlayAction::Roll)
                | (
                    PlayPhase::GameOver | PlayPhase::MatchOver,
                    PlayAction::NextGame | PlayAction::EndSession
                )
        )
    {
        return Err(DomainError::invalid(
            "Action is not available during the bot's roll",
        ));
    }
    let action = match (&session.phase, &request.action) {
        (PlayPhase::OpeningRoll, PlayAction::OpeningRoll) => "opening_roll",
        (PlayPhase::OpeningResult, PlayAction::StartOpeningMove) => "start_opening_move",
        (PlayPhase::Roll | PlayPhase::Move, PlayAction::Resign) => "resign",
        (PlayPhase::Roll, PlayAction::Roll) => "roll",
        (PlayPhase::Roll, PlayAction::Double) if session.can_double => "double",
        (PlayPhase::Move, PlayAction::Move) => {
            let selected = request
                .move_index
                .and_then(|index| session.legal_moves.get(index))
                .ok_or_else(|| DomainError::invalid("Choose a legal move index"))?;
            return Ok(("move", Some(&selected.notation)));
        }
        (PlayPhase::Move, PlayAction::Pass) if session.legal_moves.is_empty() => "pass",
        (PlayPhase::DoubleResponse, PlayAction::Take) => "take",
        (PlayPhase::DoubleResponse, PlayAction::Drop) => "drop",
        (PlayPhase::GameOver | PlayPhase::MatchOver, PlayAction::EndSession)
            if reports::money_finished(session) =>
        {
            "end_session"
        }
        (PlayPhase::GameOver, PlayAction::NextGame) => "next_game",
        (PlayPhase::MatchOver, PlayAction::NextGame) if session.match_length == 0 => "next_game",
        _ => {
            return Err(DomainError::invalid(
                "Action is not available at this decision",
            ));
        }
    };
    Ok((action, None))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unsupported_neongammon_profiles_get_a_coded_error() {
        let unsupported = native_error(anyhow::Error::new(
            crate::engines::UnsupportedNeonGammonProfile {
                package_version: "5.0.0".into(),
            },
        ));
        assert_eq!(
            unsupported.kind,
            crate::domain_error::ErrorKind::UnprocessableEntity
        );
        assert_eq!(
            unsupported.body.code.as_deref(),
            Some("neongammon_profile_unsupported")
        );
        assert!(
            unsupported.body.error.contains("5.0.0"),
            "{}",
            unsupported.body.error
        );

        // Other engine failures keep the generic, uncoded message.
        let other = native_error(anyhow::anyhow!("engine crashed"));
        assert_eq!(
            other.kind,
            crate::domain_error::ErrorKind::ServiceUnavailable
        );
        assert!(other.body.code.is_none());
    }

    #[test]
    fn project_game_results_normalizes_black_first_native_setup_turns() {
        // Native SETBOARD export says PL[W] despite a Black first action.
        let sgf = "(;GM[6]FF[4]MI[length:5][ws:0][bs:0]RE[W+1R];PL[W]AE[a:y]AW[e]AB[b];B[31beef])\n(;GM[6]FF[4]MI[length:5][ws:1][bs:0];PL[W]AE[a:y]AW[y]AB[s][s][t][t][u][u][v][v][w][w][x][x];W[61])";
        let id = Uuid::new_v4();
        let session: PlaySession = serde_json::from_value(crate::play::test_session_json(
            id,
            serde_json::json!({
                "version": 3,
                "engine": {"id": "gnubg", "version": "fixture", "plies": 1},
                "position": {
                    "id": id,
                    "match_uuid": id,
                    "ordinal": 0,
                    "game_no": 2,
                    "ply": 1,
                    "player": 0,
                    "dice": [],
                    "board": vec![0; 26],
                    "position_id": "",
                    "gnubg_match_id": "",
                    "notation": ""
                },
                "phase": "roll",
                "history": [
                    {"player": 1, "dice": [3, 1], "notation": "23/20*/19"},
                    {"player": 1, "dice": [], "notation": "resign"},
                    {"player": 0, "dice": [6, 1], "notation": "pass"}
                ],
                "scores": [1, 0],
                "game_no": 2
            }),
        ))
        .unwrap();

        let projected = project_game_results(session, sgf);
        let results = projected
            .game_results
            .expect("setup turn should align with history and project results");
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].game_no, 1);
        assert_eq!(results[0].history_index, 1);
        assert_eq!(results[0].result.winner, 0);
        assert_eq!(results[0].result.points, 1);
    }

    #[test]
    fn manual_dice_validation_enforces_mode_range_and_distinct_opening() {
        let id = Uuid::new_v4();
        let make = |manual_dice: bool, opponent: PlayOpponent, phase: PlayPhase, player: i32| {
            let mut session: PlaySession = serde_json::from_value(crate::play::test_session_json(
                id,
                serde_json::json!({
                    "opponent": opponent,
                    "opponent_name": if opponent == PlayOpponent::Human { Some("Bob") } else { None },
                    "manual_dice": manual_dice,
                    "human_name": "Alice",
                    "position": {
                        "id": id, "match_uuid": id, "ordinal": 0, "game_no": 1, "ply": 0,
                        "player": player, "dice": [], "board": vec![0; 26],
                        "position_id": "", "gnubg_match_id": "", "notation": ""
                    },
                    "phase": phase,
                    "can_double": true
                }),
            ))
            .unwrap();
            session.can_double = matches!(phase, PlayPhase::Roll) && session.is_human_turn();
            session
        };
        let req = |action: PlayAction, dice: Option<[i32; 2]>| PlayActionRequest {
            decision_id: None,
            version: 1,
            action,
            move_index: None,
            resign_level: None,
            dice,
        };

        // Automatic dice rejects supplied dice.
        let auto = make(false, PlayOpponent::Bot, PlayPhase::Roll, 0);
        assert!(validate_action(&auto, &req(PlayAction::Roll, Some([3, 1]))).is_err());
        assert!(validate_action(&auto, &req(PlayAction::Roll, None)).is_ok());

        // Manual opening roll requires two distinct dice in 1..=6.
        let manual_open = make(true, PlayOpponent::Human, PlayPhase::OpeningRoll, 0);
        assert!(validate_action(&manual_open, &req(PlayAction::OpeningRoll, None)).is_err());
        assert!(
            validate_action(&manual_open, &req(PlayAction::OpeningRoll, Some([4, 4]))).is_err()
        );
        assert!(
            validate_action(&manual_open, &req(PlayAction::OpeningRoll, Some([0, 5]))).is_err()
        );
        assert!(
            validate_action(&manual_open, &req(PlayAction::OpeningRoll, Some([7, 2]))).is_err()
        );
        assert!(validate_action(&manual_open, &req(PlayAction::OpeningRoll, Some([5, 3]))).is_ok());

        // Manual turn roll allows doubles and rejects dice on Double.
        let manual_roll = make(true, PlayOpponent::Human, PlayPhase::Roll, 1);
        assert!(validate_action(&manual_roll, &req(PlayAction::Roll, None)).is_err());
        assert!(validate_action(&manual_roll, &req(PlayAction::Roll, Some([6, 6]))).is_ok());
        assert!(validate_action(&manual_roll, &req(PlayAction::Double, Some([6, 6]))).is_err());
        assert!(validate_action(&manual_roll, &req(PlayAction::Double, None)).is_ok());

        // Manual bot roll allows Roll with dice, but rejects Double / Resign on bot's turn.
        let bot_roll = make(true, PlayOpponent::Bot, PlayPhase::Roll, 1);
        assert!(validate_action(&bot_roll, &req(PlayAction::Roll, Some([4, 2]))).is_ok());
        assert!(validate_action(&bot_roll, &req(PlayAction::Double, None)).is_err());
        assert!(
            validate_action(
                &bot_roll,
                &PlayActionRequest {
                    decision_id: None,
                    version: 1,
                    action: PlayAction::Resign,
                    move_index: None,
                    resign_level: Some(1),
                    dice: None,
                }
            )
            .is_err()
        );
    }

    #[test]
    fn create_session_rejects_mismatched_opponent_options() {
        let mut settings: crate::settings::AppSettings =
            serde_json::from_value(serde_json::json!({
                "version": 1,
                "player_name": "Saved",
                "analysis_engine": "gnubg",
                "analysis_plies": 3,
                "play_engine": "gnubg",
                "play_plies": 1,
                "play_top_two": false,
                "gnubg_path": "gnubg",
                "gnubg_threads": null,
                "gnubg_play_threads": null,
                "neongammon_threads": null,
                "neongammon_play_threads": null,
                "parallel_analysis_jobs": null
            }))
            .unwrap();
        let hvh_with_bot_engine: CreatePlaySession = serde_json::from_value(serde_json::json!({
            "opponent": "human",
            "human_player": 0,
            "match_length": 5,
            "play_engine": "gnubg"
        }))
        .unwrap();
        assert!(
            hvh_with_bot_engine
                .apply_match_choices(&mut settings)
                .is_err()
        );

        let bot_with_opponent_name: CreatePlaySession = serde_json::from_value(serde_json::json!({
            "opponent": "bot",
            "human_player": 0,
            "match_length": 5,
            "opponent_name": "Bob"
        }))
        .unwrap();
        assert!(
            bot_with_opponent_name
                .apply_match_choices(&mut settings)
                .is_err()
        );

        let valid_hvh: CreatePlaySession = serde_json::from_value(serde_json::json!({
            "opponent": "human",
            "manual_dice": true,
            "human_player": 0,
            "match_length": 5,
            "human_name": "Alice",
            "opponent_name": "Bob"
        }))
        .unwrap();
        assert!(valid_hvh.apply_match_choices(&mut settings).is_ok());
        assert_eq!(settings.player_name, "Alice");
    }

    #[test]
    fn stored_sessions_before_manual_dice_and_take_backs_still_open() {
        let id = Uuid::new_v4();
        let mut state = crate::play::test_session_json(id, serde_json::json!({}));
        let fields = state.as_object_mut().unwrap();
        for field in [
            "opponent",
            "manual_dice",
            "can_take_back",
            "take_back_count",
        ] {
            fields.remove(field);
        }
        let stored: StoredPlaySession = serde_json::from_value(state).unwrap();
        assert_eq!(stored.session.id, id);
        assert_eq!(stored.session.opponent, PlayOpponent::Bot);
        assert!(!stored.session.manual_dice);
        assert!(!stored.session.can_take_back);
        assert_eq!(stored.session.take_back_count, 0);
    }

    #[test]
    fn take_back_validation_presentation_and_checkpoint_restore() {
        let id = Uuid::new_v4();
        let make = |opponent: PlayOpponent, manual_dice: bool| -> PlaySession {
            serde_json::from_value(crate::play::test_session_json(
                id,
                serde_json::json!({
                    "version": 2,
                    "opponent": opponent,
                    "opponent_name": if opponent == PlayOpponent::Human { Some("Bob") } else { None },
                    "manual_dice": manual_dice,
                    "human_name": "Alice",
                    "phase": "roll",
                    "can_double": true
                }),
            ))
            .unwrap()
        };
        let bare_req = PlayActionRequest {
            decision_id: None,
            version: 2,
            action: PlayAction::TakeBack,
            move_index: None,
            resign_level: None,
            dice: None,
        };

        // Regular auto-dice Bot session never supports take-back.
        let bot_auto = make(PlayOpponent::Bot, false);
        let mut bot_stack = Vec::new();
        assert!(!bot_auto.supports_take_back());
        let cp = PlayCheckpoint::capture(&bot_auto, "", "");
        push_take_back_checkpoint(&bot_auto, &mut bot_stack, cp);
        assert!(bot_stack.is_empty());
        assert!(validate_take_back(&bot_auto, &bot_stack, &bare_req).is_err());

        // Manual-dice Bot and Two Humans sessions support take-back.
        assert!(make(PlayOpponent::Bot, true).supports_take_back());
        let mut hvh = make(PlayOpponent::Human, false);
        let mut hvh_stack = Vec::new();
        assert!(hvh.supports_take_back());
        // Empty stack rejected.
        assert!(validate_take_back(&hvh, &hvh_stack, &bare_req).is_err());

        // Extra fields rejected even when checkpoints exist.
        let cp = PlayCheckpoint::capture(&hvh, "(;GM[6])", "native-0");
        push_take_back_checkpoint(&hvh, &mut hvh_stack, cp);
        hvh.project_take_back(hvh_stack.len());
        assert!(validate_take_back(&hvh, &hvh_stack, &bare_req).is_ok());
        assert!(
            validate_take_back(
                &hvh,
                &hvh_stack,
                &PlayActionRequest {
                    move_index: Some(0),
                    ..PlayActionRequest {
                        decision_id: None,
                        version: 2,
                        action: PlayAction::TakeBack,
                        move_index: None,
                        resign_level: None,
                        dice: None,
                    }
                }
            )
            .is_err()
        );
        assert!(
            validate_take_back(
                &hvh,
                &hvh_stack,
                &PlayActionRequest {
                    dice: Some([3, 1]),
                    ..PlayActionRequest {
                        decision_id: None,
                        version: 2,
                        action: PlayAction::TakeBack,
                        move_index: None,
                        resign_level: None,
                        dice: None,
                    }
                }
            )
            .is_err()
        );

        // Paused or ended money session rejected and presented with can_take_back=false.
        let mut paused = hvh.clone();
        paused.paused = true;
        assert!(validate_take_back(&paused, &hvh_stack, &bare_req).is_err());
        let presented_paused = present(paused);
        assert!(!presented_paused.can_take_back);
        assert_eq!(presented_paused.take_back_count, 0);

        let mut ended = hvh.clone();
        ended.money_session_ended = true;
        assert!(validate_take_back(&ended, &hvh_stack, &bare_req).is_err());
        let presented_ended = present(ended);
        assert!(!presented_ended.can_take_back);
        assert_eq!(presented_ended.take_back_count, 0);

        // Presentation exposes count and wire payload never contains undo_stack.
        let presented = present(hvh.clone());
        assert!(presented.can_take_back);
        assert_eq!(presented.take_back_count, 1);
        let wire = serde_json::to_value(&presented).unwrap();
        assert!(wire.get("undo_stack").is_none());

        // Restore resets mutated state and truncates decisions.
        hvh.phase = PlayPhase::MatchOver;
        hvh.scores = [5, 0];
        hvh.winner = Some(0);
        hvh.match_forfeited = true;
        hvh.study_report_id = Some(Uuid::new_v4());
        hvh.decisions
            .push(super::super::feedback::empty_decision(vec![]));
        let popped = hvh_stack.pop().unwrap();
        let (sgf, native_id) = hvh.restore_checkpoint(popped);
        assert_eq!(sgf, "(;GM[6])");
        assert_eq!(native_id, "native-0");
        assert!(matches!(hvh.phase, PlayPhase::Roll));
        assert_eq!(hvh.scores, [0, 0]);
        assert_eq!(hvh.winner, None);
        assert!(!hvh.match_forfeited);
        assert!(hvh.study_report_id.is_none());
        assert!(hvh.decisions.is_empty());

        // Stack depth is bounded to MAX_TAKE_BACK_DEPTH.
        let capped = make(PlayOpponent::Human, true);
        let mut capped_stack = Vec::new();
        for step in 0..(MAX_TAKE_BACK_DEPTH + 10) {
            let mut snapshot = capped.clone();
            snapshot.scores = [step as i32, 0];
            push_take_back_checkpoint(
                &capped,
                &mut capped_stack,
                PlayCheckpoint::capture(&snapshot, "", ""),
            );
        }
        assert_eq!(capped_stack.len(), MAX_TAKE_BACK_DEPTH);
        assert_eq!(capped_stack.first().unwrap().scores, [10, 0]);
        assert_eq!(
            capped_stack.last().unwrap().scores,
            [(MAX_TAKE_BACK_DEPTH + 9) as i32, 0]
        );
    }
}
