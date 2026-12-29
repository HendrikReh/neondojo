use super::state::*;
use super::*;
use crate::{configure_app, ui::pagination::DEFAULT_PAGE_SIZE};
use chrono::{NaiveDate, Utc};
use gpui_kit::{
    WindowOptions,
    test::{TestQueryExt, TestWindowExt},
};
use neondojo::databases::{
    ActionItem, ActionResponse, Database, DatabaseMatch, LibraryActionErrorCode, LibraryOccurrence,
};
use neondojo::duplicate_matches::{DuplicateMatchGroup, DuplicateMatchKind};
use neondojo::model::{ImportWarning, ImportWarningKind, Job};
use neondojo::play::{BOT_DATABASE_ID, PAUSED_MATCHES_DATABASE_ID, PlayMode};
use neondojo_i18n::Locale;
use std::fs;
use std::sync::{Arc, Mutex};
use tempfile::tempdir;
use uuid::Uuid;

#[test]
fn smart_collection_keeps_exact_pr_limits() {
    let filters = LibraryFilterState::from_library_query(&neondojo::databases::LibraryQuery {
        pr_min: Some(4.125),
        pr_max: Some(4.129),
        ..Default::default()
    });
    assert_eq!(filters.pr_min, "4.125");
    assert_eq!(filters.pr_max, "4.129");
}

fn sample_database(
    id: Uuid,
    name: &str,
    is_system: bool,
    is_default: bool,
    count: i64,
) -> Database {
    let now = Utc::now();
    Database {
        id,
        name: name.to_string(),
        description: format!("{name} description"),
        version: 1,
        is_default,
        is_system,
        created_at: now,
        updated_at: now,
        match_count: count,
        analyzed_count: 0,
        eligible_count: 0,
    }
}

#[gpui_kit::test]
async fn match_table_page_size_updates_navigation_and_survives_reopen(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (window, workspace) = cx.update(|cx| {
        gpui_kit::init(cx);
        configure_app(LocalUiState::default(), false, cx);
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| LibraryWorkspace::new(window, cx))
        })
        .unwrap()
    });
    let row = sample_match(Uuid::new_v4(), 1, Uuid::new_v4());
    workspace.update(cx, |ws, cx| {
        ws.selection.set_many(std::slice::from_ref(&row), true);
        ws.seed_test_data(cx, Vec::new(), vec![row]);
        ws.total_matches = Some(151);
        ws.page = 3;
        ws.draft_filters.player = "Unsaved".into();
        ws.draft_filters.date_from = "not a date".into();
        ws.applied_filters.player = "Alice".into();
        cx.notify();
    });

    let group = "library-match-page-size";
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(
            window.within(group).find_by_label("50").checked(),
            Some(true)
        );
        for (index, label, last_page, next_page) in [
            (1usize, "75", "Page 3", "Page 4"),
            (2, "100", "Page 2", "Page 3"),
        ] {
            window.within(group).click(index, cx);
            window.render_frame(cx);
            assert_eq!(
                window.within(group).find_by_label(label).checked(),
                Some(true)
            );
            assert!(window.find_by_label(last_page).visible());
            assert!(window.try_find_by_label(next_page).is_none());
            assert_eq!(workspace.read(cx).page, 1);
            assert_eq!(workspace.read(cx).selection.len(), 1);
            assert_eq!(workspace.read(cx).applied_filters.player, "Alice");
            assert_eq!(workspace.read(cx).draft_filters.player, "Unsaved");
            assert!(workspace.read(cx).draft_filters.has_invalid_date());
        }
    })
    .unwrap();

    let (reopened, _) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| LibraryWorkspace::new(window, cx))
        })
        .unwrap()
    });
    cx.update_window(reopened, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(
            window.within(group).find_by_label("100").checked(),
            Some(true)
        );
    })
    .unwrap();
}

#[test]
fn german_seed_labels_respect_database_identity_and_custom_names() {
    let id = Uuid::from_u128(1);
    for (db, expected) in [
        (
            sample_database(id, "My matches", false, false, 1),
            "Meine Matches",
        ),
        (sample_database(id, "Club", false, false, 1), "Club"),
        (
            sample_database(Uuid::new_v4(), "My matches", false, false, 1),
            "My matches",
        ),
        (
            sample_database(Uuid::new_v4(), "Unsorted", true, true, 1),
            "Unsortiert",
        ),
    ] {
        assert_eq!(database_display_name(&db, Locale::De), expected);
    }
}

pub(super) fn sample_match(id: Uuid, match_no: i64, db_id: Uuid) -> DatabaseMatch {
    DatabaseMatch {
        source_revision: 0,
        analysis_id: None,
        analysis_revision: None,
        review_state: Default::default(),
        occurrence: None,
        player_sides: None,
        opponent_player_id: None,
        id,
        source_available: true,
        play_session_id: None,
        play_paused: false,
        study_report_id: None,
        play_phase: None,
        play_mode: None,
        play_assisted: false,
        match_no,
        filename: format!("match-{match_no}.sgf"),
        format: "sgf".to_string(),
        white: format!("Alice {match_no}"),
        black: format!("Bob {match_no}"),
        white_player_id: None,
        black_player_id: None,
        match_length: 7,
        position_count: 142,
        created_at: Utc::now(),
        database_id: db_id,
        display_name: format!("Open {match_no}"),
        played_on: NaiveDate::from_ymd_opt(2026, 4, 15).map(Into::into),
        tournament: Some("Berlin Open".to_string()),
        round: Some("Final".to_string()),
        place: Some("Berlin".to_string()),
        result_state: "completed".to_string(),
        white_score: Some(7),
        black_score: Some(5),
        white_pr: Some(4.12),
        black_pr: Some(6.85),
        white_pr_override: None,
        black_pr_override: None,
        white_net_luck: None,
        black_net_luck: None,
        pr_method: Some("gnubg".to_string()),
        pr_profile: Some("3-ply".to_string()),
        analysis_status: Some("completed".to_string()),
        game_count: 8,
        import_warning_count: 0,
        tags: vec!["holding game".to_string()],
        comment: "Strong cube decision in game 3.".to_string(),
        annotation_version: 0,
        version: 1,
    }
}

fn sample_job(id: Uuid, match_id: Uuid, status: &str, progress: i32) -> Job {
    let now = Utc::now();
    Job {
        engine_snapshot: neondojo::settings::EngineSnapshot::gnubg("gnubg"),
        id,
        position_uuid: None,
        match_uuid: Some(match_id),
        game_no: None,
        total_games: 5,
        completed_games: if status == "completed" { 5 } else { 1 },
        kind: "match".to_string(),
        plies: 3,
        status: status.to_string(),
        progress,
        result: None,
        error: None,
        attempts: 1,
        created_at: now,
        updated_at: now,
    }
}

// ── Pure Unit Tests ──────────────────────────────────────────────────────────

#[test]
fn validates_14_char_gnubg_position_ids_strictly() {
    assert!(is_valid_position_id("4HPwATDgc/ABMA"));
    assert!(is_valid_position_id("  4HPwATDgc/ABMA  "));
    assert!(is_valid_position_id("A+B/0123456789"));

    // Invalid lengths & characters
    assert!(!is_valid_position_id(""));
    assert!(!is_valid_position_id("4HPwATDgc/ABM")); // 13 chars
    assert!(!is_valid_position_id("4HPwATDgc/ABMAA")); // 15 chars
    assert!(!is_valid_position_id("4HPwATDgc-ABMA")); // '-' invalid
    assert!(!is_valid_position_id("4HPwATDgc_ABMA")); // '_' invalid
    assert!(!is_valid_position_id("4HPwATDgc=ABMA")); // '=' invalid
    assert!(!is_valid_position_id("4HPwATDgc ABMA")); // space inside
    assert!(!is_valid_position_id("4HPwATDgcäABMA")); // non-ASCII
}

#[test]
fn only_the_original_unsorted_description_is_translated() {
    let mut db = sample_database(Uuid::new_v4(), "Unsorted", true, true, 0);
    db.description = "Matches ohne konkrete Zuordnung".into();
    assert_eq!(
        database_description(&db, Locale::En),
        "Matches without a collection"
    );
    assert_eq!(database_description(&db, Locale::De), db.description);
    assert!(
        database_tooltip(&db, Locale::En)
            .unwrap()
            .contains("Matches without a collection")
    );
    db.description = "Custom text".into();
    assert_eq!(database_description(&db, Locale::En), "Custom text");
}

#[test]
fn parses_iso_german_and_english_filter_dates() {
    for (locale, forms) in [
        (Locale::En, ["YYYY-MM-DD", "D.M.YYYY", "M/D/YYYY"]),
        (Locale::De, ["JJJJ-MM-TT", "T.M.JJJJ", "M/T/JJJJ"]),
    ] {
        let message = neondojo_i18n::I18n::t(locale, "library", "invalidDate");
        assert!(forms.iter().all(|form| message.contains(form)));
    }
    let dec_1 = NaiveDate::from_ymd_opt(2026, 12, 1);
    assert_eq!(parse_filter_date("2026-12-01"), dec_1);
    assert_eq!(parse_filter_date(" 2026-12-1 "), dec_1);
    assert_eq!(parse_filter_date("01.12.2026"), dec_1);
    assert_eq!(parse_filter_date("1.12.2026"), dec_1);
    assert_eq!(parse_filter_date("12/1/2026"), dec_1);
    assert_eq!(parse_filter_date("12/01/2026"), dec_1);
    assert_eq!(
        parse_filter_date("29.02.2028"),
        NaiveDate::from_ymd_opt(2028, 2, 29)
    );

    for raw in [
        "",
        "abc",
        "2026-13-01",
        "31.02.2026",
        "01.12.26",
        "12/1/26",
        "26-12-01",
        "2026/12/01",
        "1.12.2026.",
        "+1.12.2026",
        "1. 12.2026",
        "001.12.2026",
        "2026-12-01T10:00",
    ] {
        assert_eq!(parse_filter_date(raw), None, "{raw:?}");
    }
}

#[test]
fn date_filters_apply_locale_dates_and_drop_unreadable_ones() {
    let mut filters = LibraryFilterState {
        date_from: "01.12.2026".to_string(),
        date_to: "12/31/2026".to_string(),
        ..LibraryFilterState::default()
    };
    assert!(!filters.has_invalid_date());
    let query = filters.to_library_query(
        None,
        "created_at",
        SortDirection::Desc,
        1,
        DEFAULT_PAGE_SIZE,
    );
    assert_eq!(query.date_from, NaiveDate::from_ymd_opt(2026, 12, 1));
    assert_eq!(query.date_to, NaiveDate::from_ymd_opt(2026, 12, 31));
    let values = |filters: &LibraryFilterState, locale| {
        filters
            .applied_chips(locale)
            .into_iter()
            .map(|chip| format!("{}={}", chip.id, chip.value.unwrap_or_default()))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        values(&filters, Locale::De),
        ["date_from=01.12.2026", "date_to=31.12.2026"]
    );
    assert_eq!(
        values(&filters, Locale::En),
        ["date_from=Dec 1, 2026", "date_to=Dec 31, 2026"]
    );

    // An unreadable date stays out of the query and gets no chip.
    filters.date_from = "31.02.2026".to_string();
    assert!(filters.has_invalid_date());
    let query = filters.to_library_query(
        None,
        "created_at",
        SortDirection::Desc,
        1,
        DEFAULT_PAGE_SIZE,
    );
    assert_eq!(query.date_from, None);
    assert_eq!(query.date_to, NaiveDate::from_ymd_opt(2026, 12, 31));
    assert_eq!(values(&filters, Locale::En), ["date_to=Dec 31, 2026"]);

    filters.date_from = "  ".to_string();
    assert!(!filters.has_invalid_date());
}

#[test]
fn cross_page_selection_dedupes_enforces_100_and_50_export_caps_and_retains_failures() {
    let db_id = Uuid::from_u128(1);
    let mut sel = LibrarySelectionState::default();
    assert!(sel.is_empty());
    assert!(!sel.can_export());

    // Build 110 unique matches spanning multiple pages.
    let all_matches: Vec<DatabaseMatch> = (1..=110)
        .map(|i| sample_match(Uuid::from_u128(1000 + i), i as i64, db_id))
        .collect();

    // Selecting first 50 allows export.
    sel.set_many(&all_matches[0..50], true);
    assert_eq!(sel.len(), 50);
    assert!(sel.can_export());
    assert!(sel.can_mutate_membership());

    // Selecting 51st disables export (50-match export cap).
    sel.set_many(&all_matches[50..51], true);
    assert_eq!(sel.len(), 51);
    assert!(!sel.can_export());

    // Re-selecting an already-selected ID deduplicates cleanly.
    sel.set_many(&all_matches[0..10], true);
    assert_eq!(sel.len(), 51);

    // Selecting remaining matches enforces hard 100 cap.
    sel.set_many(&all_matches[51..110], true);
    assert_eq!(sel.len(), MAX_SELECTION);
    assert!(sel.is_at_cap());

    // Partial batch failure retention keeps ONLY failed IDs selected.
    let ok_id = all_matches[0].id;
    let dup_id = all_matches[1].id;
    let busy_id = all_matches[2].id;
    let err_id = all_matches[3].id;
    let response = ActionResponse {
        results: vec![
            ActionItem {
                match_id: ok_id,
                status: "moved".to_string(),
                created_id: None,
                existing_id: None,
                error: None,
                error_code: None,
            },
            ActionItem {
                match_id: dup_id,
                status: "duplicate".to_string(),
                created_id: None,
                existing_id: Some(dup_id),
                error: None,
                error_code: None,
            },
            ActionItem {
                match_id: busy_id,
                status: "busy".to_string(),
                created_id: None,
                existing_id: None,
                error_code: None,
                error: Some("Analysis running".to_string()),
            },
            ActionItem {
                match_id: err_id,
                status: "error".to_string(),
                created_id: None,
                existing_id: None,
                error_code: Some(LibraryActionErrorCode::TooManyTags),
                error: Some("At most 30 tags per match".to_string()),
            },
        ],
    };
    let summary = sel.retain_failed(&response);
    assert_eq!(summary.succeeded, 2);
    assert_eq!(summary.failed, 2);
    assert!(summary.has_failures());
    let german = summary.format_message(Locale::De);
    assert!(german.contains("Höchstens 30 Tags pro Match"));
    assert!(!german.contains("At most 30 tags per match"));
    assert!(german.contains("Analysis running"));
    assert!(
        summary
            .format_message(Locale::En)
            .contains("At most 30 tags per match")
    );
    assert_eq!(sel.len(), 2);
    assert!(sel.contains(busy_id));
    assert!(sel.contains(err_id));
    assert!(!sel.contains(ok_id));
    assert!(!sel.contains(dup_id));
}

#[test]
fn stopped_batch_keeps_failed_and_skipped_matches_selected_with_localized_reasons() {
    let db_id = Uuid::from_u128(1);
    let matches: Vec<DatabaseMatch> = (1..=3)
        .map(|i| sample_match(Uuid::from_u128(2000 + i), i as i64, db_id))
        .collect();
    let (moved_id, failed_id, skipped_id) = (matches[0].id, matches[1].id, matches[2].id);
    let mut sel = LibrarySelectionState::default();
    sel.set_many(&matches, true);

    let item = |match_id, status: &str| ActionItem {
        match_id,
        status: status.to_string(),
        created_id: None,
        existing_id: None,
        error: None,
        error_code: None,
    };
    let response = ActionResponse {
        results: vec![
            item(moved_id, "moved"),
            ActionItem {
                error_code: Some(LibraryActionErrorCode::ActionFailed),
                error: Some(
                    "A database error stopped the action; the remaining matches were not changed"
                        .to_string(),
                ),
                ..item(failed_id, "failed")
            },
            item(skipped_id, "skipped"),
        ],
    };
    let summary = sel.retain_failed(&response);
    assert_eq!(summary.succeeded, 1);
    assert_eq!(summary.failed, 2);
    let german = summary.format_message(Locale::De);
    assert!(german.contains("Ein Datenbankfehler hat die Aktion abgebrochen"));
    assert!(german.contains("Nicht geändert; bleibt ausgewählt"));
    assert!(!german.contains("remaining matches were not changed"));
    let english = summary.format_message(Locale::En);
    assert!(english.contains("A database error stopped the action"));
    assert!(english.contains("Not changed; still selected"));
    assert_eq!(sel.len(), 2);
    assert!(sel.contains(failed_id));
    assert!(sel.contains(skipped_id));
    assert!(!sel.contains(moved_id));
}

#[test]
fn a_running_competition_match_blocks_copy_until_it_is_over() {
    let db_id = Uuid::from_u128(1);
    let mut running = sample_match(Uuid::new_v4(), 1, db_id);
    running.play_mode = Some(PlayMode::Competition);
    running.play_session_id = Some(Uuid::new_v4());
    running.play_phase = Some("awaiting_roll".to_string());
    let finished = sample_match(Uuid::new_v4(), 2, db_id);

    let mut sel = LibrarySelectionState::default();
    sel.set_many(&[clone_database_match(&running), finished], true);
    // Move and delete keep the match's id, and with it the session's gate.
    assert!(sel.can_mutate_membership());
    assert!(!sel.can_copy());

    running.play_phase = Some("match_over".to_string());
    sel.sync_visible_page(&[clone_database_match(&running)]);
    assert!(sel.can_copy());

    // A Tutor match is open to analysis while it runs, so its copy is too.
    running.play_mode = Some(PlayMode::Tutor);
    running.play_phase = Some("awaiting_roll".to_string());
    sel.sync_visible_page(&[running]);
    assert!(sel.can_copy());

    let refused = ActionResponse {
        results: vec![ActionItem {
            match_id: sel.items()[0].id,
            status: "invalid".to_string(),
            created_id: None,
            existing_id: None,
            error: Some("Complete the competition match before copying it".to_string()),
            error_code: Some(LibraryActionErrorCode::RunningCompetitionMatch),
        }],
    };
    let summary = sel.retain_failed(&refused);
    assert!(
        summary
            .format_message(Locale::De)
            .contains("Beende das Wettkampf-Match, bevor du es kopierst.")
    );
}

#[test]
fn paused_selection_blocks_membership_mutations_and_duplicate_select_copies_skips_oldest() {
    let db_id = Uuid::from_u128(1);
    let mut paused = sample_match(Uuid::new_v4(), 1, PAUSED_MATCHES_DATABASE_ID);
    paused.play_paused = true;
    paused.play_session_id = Some(Uuid::new_v4());

    let mut sel = LibrarySelectionState::default();
    sel.set_many(&[paused], true);
    assert!(sel.has_paused());
    assert!(!sel.can_mutate_membership());
    assert_eq!(sel.partition_analyzable().1, 1);

    // Duplicate finder "Select copies" keeps index 0 (oldest) unselected and selects copies.
    sel.clear();
    let g1_oldest = sample_match(Uuid::new_v4(), 10, db_id);
    let g1_copy1 = sample_match(Uuid::new_v4(), 11, db_id);
    let g1_copy2 = sample_match(Uuid::new_v4(), 12, db_id);
    let g2_oldest = sample_match(Uuid::new_v4(), 20, db_id);
    let g2_copy1 = sample_match(Uuid::new_v4(), 21, db_id);

    let g1_oldest_id = g1_oldest.id;
    let g1_copy1_id = g1_copy1.id;
    let g1_copy2_id = g1_copy2.id;
    let g2_oldest_id = g2_oldest.id;
    let g2_copy1_id = g2_copy1.id;

    let groups = vec![
        DuplicateMatchGroup {
            kind: DuplicateMatchKind::IdenticalFiles,
            match_count: 3,
            items: vec![g1_oldest, g1_copy1, g1_copy2],
        },
        DuplicateMatchGroup {
            kind: DuplicateMatchKind::SameMoves,
            match_count: 2,
            items: vec![g2_oldest, g2_copy1],
        },
    ];
    let added = sel.select_duplicate_copies(&groups);
    assert_eq!(added, 3);
    assert!(!sel.contains(g1_oldest_id));
    assert!(sel.contains(g1_copy1_id));
    assert!(sel.contains(g1_copy2_id));
    assert!(!sel.contains(g2_oldest_id));
    assert!(sel.contains(g2_copy1_id));
}

#[test]
fn delete_preview_keeps_selected_matches_across_pages_occurrences_and_duplicate_groups() {
    let first = sample_database(Uuid::new_v4(), "League", false, false, 1);
    let second = sample_database(Uuid::new_v4(), "Archive", false, false, 2);
    let mut m = sample_match(Uuid::new_v4(), 1001, first.id);
    m.filename = "final.sgf".into();
    let first_id = m.id;
    let imported_at = m.created_at;
    let mut selection = LibrarySelectionState::default();
    selection.set_many(std::slice::from_ref(&m), true);
    m.occurrence = Some(LibraryOccurrence {
        id: Uuid::new_v4(),
        game_no: 2,
        move_no: 4,
        database_name: first.name.clone(),
    });
    selection.set_many(&[m], true);
    let oldest = sample_match(Uuid::new_v4(), 1002, second.id);
    let mut copy = sample_match(Uuid::new_v4(), 1003, second.id);
    copy.filename = "final.sgf".into();
    copy.created_at = imported_at;
    let copy_id = copy.id;
    let group = DuplicateMatchGroup {
        kind: DuplicateMatchKind::IdenticalFiles,
        match_count: 2,
        items: vec![oldest, copy],
    };
    selection.select_duplicate_copies(&[group]);

    let preview = selection.batch_matches(&[first, second], Locale::En);
    selection.clear();
    assert_eq!(
        preview.iter().map(|m| m.id).collect::<Vec<_>>(),
        [first_id, copy_id]
    );
    for (m, no, database) in [
        (&preview[0], 1001, "League"),
        (&preview[1], 1003, "Archive"),
    ] {
        assert_eq!(m.filename.as_ref(), "final.sgf");
        for (locale, label) in [(Locale::En, "Imported"), (Locale::De, "Importiert am")] {
            let time = neondojo_i18n::format_datetime_medium_local(locale, imported_at);
            assert_eq!(
                m.details(locale),
                format!("ID {no} · {database} · {label} {time}")
            );
        }
    }
}

#[gpui_kit::test]
async fn delete_preview_scrolls_to_last_match_and_cancel_keeps_selection(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        configure_app(LocalUiState::default(), false, cx);
        TokioBridge::init(cx).unwrap();
    });
    let (window, workspace) = cx
        .update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| LibraryWorkspace::new(window, cx))
            })
        })
        .unwrap();
    cx.update_window(window, |_, window, cx| {
        let facade = crate::app_context::closed_test_facade(cx);
        let db = sample_database(Uuid::new_v4(), "League", false, false, 20);
        let matches = (1..=20)
            .map(|no| sample_match(Uuid::from_u128(no), no as i64, db.id))
            .collect::<Vec<_>>();
        workspace.update(cx, |ws, cx| {
            ws.facade = Some(facade);
            ws.databases = vec![db].into();
            ws.selection.set_many(&matches, true);
            ws.open_batch_modal(dialogs::BatchDialogKind::Delete, window, cx);
        });
        window.render_frame(cx);
        let last_row = SharedString::from(format!(
            "library-delete-match-{}",
            matches.last().unwrap().id
        ));
        assert!(!window.find(last_row.clone()).visible());
        window.scroll(
            "library-delete-match-list",
            gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(-2000.))),
            cx,
        );
        assert!(window.find(last_row).visible());
        assert!(window.find("library-batch-modal-confirm").visible());
        window.click("library-batch-modal-cancel", cx);
        assert!(window.try_find("library-delete-match-list").is_none());
        assert_eq!(workspace.read(cx).selection.len(), matches.len());
    })
    .unwrap();
}

#[gpui_kit::test]
async fn interrupted_reads_release_the_library_and_show_an_error(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (_window, workspace) = cx.update(|cx| {
        gpui_kit::init(cx);
        crate::configure_app(Default::default(), false, cx);
        let opened = gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| LibraryWorkspace::new(window, cx))
        })
        .unwrap();
        let facade = crate::app_context::connect_interrupted_test_backend(cx);
        opened.1.update(cx, |ws, _| ws.facade = Some(facade));
        opened
    });
    let message = I18n::t(Locale::En, "app", "error.taskInterrupted");
    let db = sample_database(Uuid::new_v4(), "League", false, false, 1);
    let row = sample_match(Uuid::new_v4(), 1, db.id);
    let match_id = row.id;

    workspace.update(cx, |ws, cx| {
        ws.load_matches(cx);
        assert!(ws.loading_matches);
        ws.load_duplicates(false, cx);
        assert!(ws.duplicates.loading);
    });
    cx.run_until_parked();
    workspace.update(cx, |ws, cx| {
        assert!(!ws.loading_matches && !ws.duplicates.loading);
        assert_eq!(ws.load_error.as_deref(), Some(message));
        assert_eq!(ws.duplicates.error.as_deref(), Some(message));

        ws.matches = vec![row].into();
        ws.focused_row = Some(0);
        ws.load_inspector_details(match_id, cx);
        assert!(ws.inspector_loading);
        ws.toggle_insights(cx);
        assert!(ws.insights_task.is_some());
    });
    cx.run_until_parked();
    workspace.update(cx, |ws, cx| {
        assert!(!ws.inspector_loading && ws.insights_task.is_none());
        assert_eq!(ws.details.errors, [message]);
        assert!(
            ws.detail_cache.is_empty(),
            "an interrupted read is not cached"
        );
        assert_eq!(
            ws.insights.as_ref().unwrap().as_ref().err().unwrap(),
            message
        );

        // Closing the summary while it loads must not report the dropped read.
        ws.toggle_insights(cx);
        ws.toggle_insights(cx);
        assert!(ws.insights_task.is_some());
        ws.toggle_insights(cx);
        // A newer inspector request discards the reply of the one it replaced.
        ws.load_inspector_details(match_id, cx);
        ws.stop_inspector();
    });
    cx.run_until_parked();
    workspace.read_with(cx, |ws, _| {
        assert!(ws.insights.is_none() && ws.insights_task.is_none());
        assert!(ws.details.errors.is_empty());
    });
}

#[test]
fn mutually_exclusive_search_panels_switch_and_collapse() {
    let mut active: Option<SearchPanelKind> = None;

    toggle_search_panel(&mut active, SearchPanelKind::Filters);
    assert_eq!(active, Some(SearchPanelKind::Filters));

    toggle_search_panel(&mut active, SearchPanelKind::Notes);
    assert_eq!(active, Some(SearchPanelKind::Notes));

    toggle_search_panel(&mut active, SearchPanelKind::Position);
    assert_eq!(active, Some(SearchPanelKind::Position));

    toggle_search_panel(&mut active, SearchPanelKind::Duplicates);
    assert_eq!(active, Some(SearchPanelKind::Duplicates));

    // Clicking active panel collapses it cleanly.
    toggle_search_panel(&mut active, SearchPanelKind::Duplicates);
    assert_eq!(active, None);
}

#[test]
fn row_click_routing_sends_paused_and_unfinished_competition_to_play_never_analysis() {
    let db_id = Uuid::from_u128(1);

    // 1. Paused match -> OpenPlaySession { resume: true }
    let paused_session = Uuid::new_v4();
    let mut paused = sample_match(Uuid::new_v4(), 1, PAUSED_MATCHES_DATABASE_ID);
    paused.play_paused = true;
    paused.play_session_id = Some(paused_session);
    paused.play_mode = Some(PlayMode::Coach);
    paused.play_phase = Some("move".to_string());
    assert!(matches!(
        row_open_event(&paused),
        WorkspaceEvent::OpenPlaySession { session_id, resume: true } if session_id == paused_session
    ));
    assert!(!can_analyze_match(&paused));

    // 2. Unfinished Competition match (even not paused!) -> OpenPlaySession { resume: true }
    let comp_session = Uuid::new_v4();
    let mut comp_active = sample_match(Uuid::new_v4(), 2, BOT_DATABASE_ID);
    comp_active.play_mode = Some(PlayMode::Competition);
    comp_active.play_session_id = Some(comp_session);
    comp_active.play_phase = Some("roll".to_string());
    comp_active.match_length = 7;
    assert!(is_unfinished_competition(&comp_active));
    assert!(!can_analyze_match(&comp_active));
    assert!(!can_show_match_pr(&comp_active));
    assert!(matches!(
        row_open_event(&comp_active),
        WorkspaceEvent::OpenPlaySession { session_id, resume: true } if session_id == comp_session
    ));

    // 3. Finished Competition match -> OpenMatchInAnalysis
    let mut comp_done = sample_match(Uuid::new_v4(), 3, BOT_DATABASE_ID);
    comp_done.play_mode = Some(PlayMode::Competition);
    comp_done.play_session_id = Some(Uuid::new_v4());
    comp_done.play_phase = Some("match_over".to_string());
    assert!(!is_unfinished_competition(&comp_done));
    assert!(can_analyze_match(&comp_done));
    assert!(can_show_match_pr(&comp_done));
    assert!(matches!(
        row_open_event(&comp_done),
        WorkspaceEvent::OpenMatchInAnalysis { match_id, game_no: None, position_id: None, .. }
            if match_id == comp_done.id
    ));

    // 4. Finished Competition money game (match_length == 0, play_phase == "game_over") -> Analysis
    let mut comp_money_done = sample_match(Uuid::new_v4(), 4, BOT_DATABASE_ID);
    comp_money_done.match_length = 0;
    comp_money_done.play_mode = Some(PlayMode::Competition);
    comp_money_done.play_session_id = Some(Uuid::new_v4());
    comp_money_done.play_phase = Some("game_over".to_string());
    assert!(!is_unfinished_competition(&comp_money_done));
    assert!(matches!(
        row_open_event(&comp_money_done),
        WorkspaceEvent::OpenMatchInAnalysis { match_id, .. } if match_id == comp_money_done.id
    ));

    // 5. Position-ID occurrence row -> OpenMatchInAnalysis preserving game_no & occurrence UUID
    let occ_id = Uuid::new_v4();
    let mut occ_match = sample_match(Uuid::new_v4(), 5, db_id);
    occ_match.occurrence = Some(LibraryOccurrence {
        id: occ_id,
        game_no: 3,
        move_no: 14,
        database_name: "Unsorted".to_string(),
    });
    assert!(matches!(
        row_open_event(&occ_match),
        WorkspaceEvent::OpenMatchInAnalysis {
            match_id,
            game_no: Some(3),
            position_id: Some(pid),
            decision_no: None,
        } if match_id == occ_match.id && pid == occ_id
    ));
}

#[test]
fn column_layout_visibility_min_one_reorder_resize_hidden_sort_and_prefs_round_trip() {
    let mut layout = ColumnLayoutState::default();
    assert_eq!(layout.order().len(), 21);
    assert_eq!(layout.ordered_visible().len(), 12);
    assert!(!layout.is_visible(LibraryDataColumn::from_id("place").unwrap()));
    assert!(!layout.is_visible(LibraryDataColumn::Tournament));
    assert!(!layout.is_visible(LibraryDataColumn::Comment));

    // Sorting by a hidden column triggers the hidden-sort badge.
    assert!(layout.is_sort_column_hidden("tournament", false));
    assert!(!layout.is_sort_column_hidden("created_at", false));
    assert!(!layout.is_sort_column_hidden("occurrence_game", true));

    // Hide all columns except one -> min-1 guard refuses hiding the final visible column.
    for &col in LibraryDataColumn::ALL {
        if col != LibraryDataColumn::White {
            layout.toggle_visible(col, false);
        }
    }
    assert_eq!(layout.ordered_visible(), vec![LibraryDataColumn::White]);
    assert!(!layout.toggle_visible(LibraryDataColumn::White, false));
    assert_eq!(layout.ordered_visible(), vec![LibraryDataColumn::White]);

    // Show all, reorder, and resize with clamping.
    layout.show_all();
    assert_eq!(layout.ordered_visible().len(), 21);
    assert!(layout.move_column(LibraryDataColumn::White, -1));
    assert_eq!(layout.order()[0], LibraryDataColumn::White);
    assert_eq!(layout.order()[1], LibraryDataColumn::Id);

    layout.set_width("white", LibraryDataColumn::White.min_width(), 9999);
    assert_eq!(layout.width_of(LibraryDataColumn::White), MAX_COLUMN_WIDTH);
    layout.set_width("white", LibraryDataColumn::White.min_width(), 10);
    assert_eq!(
        layout.width_of(LibraryDataColumn::White),
        LibraryDataColumn::White.min_width()
    );

    // Round-trip through LocalUiState::library preferences.
    let mut prefs = crate::local_state::LibraryUiPrefs::default();
    layout.write_to_prefs(&mut prefs);
    let restored = ColumnLayoutState::from_prefs(&prefs);
    assert_eq!(restored, layout);
}

#[test]
fn restored_bulk_jobs_count_completed_failed_and_missing_separately() {
    let db = Uuid::new_v4();
    let completed = sample_job(Uuid::new_v4(), Uuid::new_v4(), "completed", 100);
    let mut cancelled = sample_job(Uuid::new_v4(), Uuid::new_v4(), "failed", 45);
    cancelled.error = Some("Cancelled by user".into());
    let missing = sample_job(Uuid::new_v4(), Uuid::new_v4(), "queued", 0);

    let mut original = BulkAnalysisTracker::default();
    original.track_jobs(
        &[
            (completed.clone(), db),
            (cancelled.clone(), db),
            (missing.clone(), db),
        ],
        false,
    );
    let mut prefs = crate::local_state::LibraryUiPrefs::default();
    original.write_to_prefs(&mut prefs);
    let mut restored = BulkAnalysisTracker::from_prefs(&prefs);
    assert!(restored.scope_progress(Some(db)).unwrap().loading);
    let mut unavailable = neondojo::databases::LibraryBulkJobStatus::from(&missing);
    unavailable.status = "missing".into();

    assert_eq!(
        restored.apply_batch(vec![(&completed).into(), (&cancelled).into(), unavailable]),
        (true, true)
    );
    assert_eq!(
        restored.scope_progress(Some(db)),
        Some(BulkAnalysisProgress {
            total: 3,
            completed: 1,
            failed: 1,
            missing: 1,
            loading: false
        })
    );
    // A previously queued snapshot cannot undo the terminal reconciliation.
    assert_eq!(
        restored.apply_batch(vec![(&missing).into()]),
        (false, false)
    );
    assert!(restored.active_job_ids().is_empty());
    restored.dismiss_if_finished();
    assert!(restored.scope_progress(None).is_none());
}

#[test]
fn database_rules_filter_chips_notes_validation_and_bulk_tracker_work() {
    let unsorted = sample_database(Uuid::from_u128(1), "Unsorted", true, true, 12);
    let empty_bot = sample_database(BOT_DATABASE_ID, "Bot Matches", true, false, 0);
    let paused = sample_database(PAUSED_MATCHES_DATABASE_ID, "Paused Matches", true, false, 4);
    let duels = sample_database(ENGINE_DUELS_DATABASE_ID, "Engine Duels", true, false, 3);

    assert!(accepts_library_matches(unsorted.id));
    assert!(accepts_library_matches(empty_bot.id));
    assert!(!accepts_library_matches(paused.id));
    assert!(!accepts_library_matches(duels.id));

    assert!(can_empty_database(&unsorted));
    assert!(!can_empty_database(&empty_bot));
    assert!(!can_empty_database(&paused));
    assert!(can_empty_database(&duels));

    // Filter state -> chips & LibraryQuery mapping + occurrence sort fallback.
    let mut filters = LibraryFilterState {
        q: "Alice".to_string(),
        tournament: "Berlin".to_string(),
        match_type: "match".to_string(),
        position_id: "4HPwATDgc/ABMA".to_string(),
        ..LibraryFilterState::default()
    };
    let chips = filters.applied_chips(Locale::En);
    assert_eq!(chips.len(), 4);
    let q_with_pos = filters.to_library_query(None, "occurrence_game", SortDirection::Asc, 2, 100);
    assert_eq!(q_with_pos.limit, Some(100));
    assert_eq!(q_with_pos.sort.as_deref(), Some("occurrence_game"));
    assert_eq!(q_with_pos.position_id.as_deref(), Some("4HPwATDgc/ABMA"));
    assert_eq!(q_with_pos.page, Some(2));

    assert!(filters.remove_filter("position_id"));
    let q_without_pos = filters.to_library_query(
        None,
        "occurrence_game",
        SortDirection::Asc,
        1,
        DEFAULT_PAGE_SIZE,
    );
    assert_eq!(q_without_pos.sort.as_deref(), Some("created_at"));

    // Notes validation
    let mut notes = NotesSearchState::new();
    assert!(notes.validate(Locale::En).is_err());
    notes.query = "ab".to_string();
    assert!(notes.validate(Locale::En).is_err());
    notes.query = "cube".to_string();
    assert!(notes.validate(Locale::En).is_ok());

    // Bulk analysis tracker
    let mut tracker = BulkAnalysisTracker::default();
    let j1 = sample_job(Uuid::new_v4(), Uuid::new_v4(), "queued", 0);
    let j2 = sample_job(Uuid::new_v4(), Uuid::new_v4(), "running", 40);
    tracker.track_jobs(&[(j1.clone(), unsorted.id), (j2, unsorted.id)], false);
    assert_eq!(
        tracker.scope_progress(Some(unsorted.id)),
        Some(BulkAnalysisProgress {
            total: 2,
            ..Default::default()
        })
    );

    let mut j1_done = j1;
    j1_done.status = "completed".to_string();
    j1_done.progress = 100;
    let (changed, finished) = tracker.apply_batch(vec![(&j1_done).into()]);
    assert!(changed && finished);
    assert_eq!(
        tracker.scope_progress(Some(unsorted.id)),
        Some(BulkAnalysisProgress {
            total: 2,
            completed: 1,
            ..Default::default()
        })
    );

    // Import warning formatter covers all 6 variants cleanly.
    for kind in [
        ImportWarningKind::IllegalPlayReplaced,
        ImportWarningKind::CustomStartPosition,
        ImportWarningKind::UnfinishedGame,
        ImportWarningKind::IllegalPlayTruncated,
        ImportWarningKind::UnreadablePlayTruncated,
        ImportWarningKind::ScoreMismatch,
    ] {
        let mut w = ImportWarning::at(kind, 2, Some(7));
        w.source_line = Some(42);
        w.source_text = Some("bad move".to_string());
        w.recorded_score = Some([3, 1]);
        w.expected_score = Some([2, 1]);
        let text = format_import_warning(&w, Locale::En);
        assert!(!text.is_empty());
    }
}

// ── Headless GPUI Integration Tests ──────────────────────────────────────────

fn open_match_filters(
    cx: &mut gpui_kit::TestAppContext,
) -> (gpui_kit::AnyWindowHandle, Entity<LibraryWorkspace>) {
    let (window, workspace) = cx.update(|cx| {
        gpui_kit::init(cx);
        configure_app(LocalUiState::default(), false, cx);
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| LibraryWorkspace::new(window, cx))
        })
        .unwrap()
    });
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.click("library-panel-toggle-filters", cx);
    })
    .unwrap();
    (window, workspace)
}

#[gpui_kit::test]
fn retention_filter_typing_reuses_match_table(cx: &mut gpui_kit::TestAppContext) {
    let (window, workspace) = open_match_filters(cx);
    let grid = cx.update(|cx| {
        workspace.update(cx, |ws, cx| {
            ws.seed_test_data(
                cx,
                Vec::new(),
                vec![sample_match(Uuid::new_v4(), 1, Uuid::new_v4())],
            );
            cx.notify();
            ws.match_table.clone()
        })
    });
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.click("library-filter-round-input", cx);
    })
    .unwrap();
    cx.run_until_parked();
    // The first non-empty filter adds a chip row, legitimately resizing the table.
    cx.simulate_input(window, "R");
    let before = cx
        .update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.reset_layout_stats();
            grid.read(cx).delegate().rendered_cells
        })
        .unwrap();
    assert!(before > 0, "test fixture must render actual match cells");
    // Dispatch a real keystroke without the test-window helper forcing full redraws.
    cx.simulate_input(window, "Q");
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| {
        window.draw(cx).clear(cx);
        assert_eq!(workspace.read(cx).draft_filters.round, "RQ");
        assert!(window.layout_stats().views_reused > 0);
        assert_eq!(
            grid.read(cx).delegate().rendered_cells,
            before,
            "typing rebuilt match cells"
        );
    })
    .unwrap();
}

#[gpui_kit::test]
async fn match_filters_align_controls_when_the_window_resizes(cx: &mut gpui_kit::TestAppContext) {
    let (window, workspace) = open_match_filters(cx);
    let round_id = "library-filter-round-input";
    let numbered = cx
        .update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.click("library-filter-max-points-input", cx);
            window.input("9999", cx);
            window.render_frame(cx);
            let max_points = workspace.read(cx).inputs.match_points_max.read(cx);
            assert_eq!(max_points.value().as_str(), "9999");
            assert_eq!(
                max_points.scroll_offset().x,
                px(0.),
                "the largest value must fit while editing"
            );
            window.click(round_id, cx);
            window.input("12", cx);
            window.render_frame(cx);
            let numbered = window.find(round_id).bounds();
            assert!(numbered.size.width < px(72.));
            numbered
        })
        .unwrap();
    cx.update_window(window, |_, window, cx| {
        window.input(" - Quarterfinal", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        let named = window.find(round_id).bounds();
        assert!(named.size.width > numbered.size.width);
        assert_eq!(named.left(), numbered.left());
        assert_eq!(workspace.read(cx).draft_filters.round, "12 - Quarterfinal");
    })
    .unwrap();
    let controls = [
        "library-filter-player-input",
        "library-filter-match-name-input",
        "library-filter-tournament-input",
        "library-filter-location-input",
        "library-filter-tag-input",
        "library-filter-comment-input",
        "library-filter-round-input",
        "library-filter-date-field",
        "library-filter-date-from-input",
        "library-filter-date-to-input",
        "library-filter-type",
        "library-filter-result",
        "library-filter-min-points-input",
        "library-filter-max-points-input",
    ];
    for (width, text_columns) in [(1440., 4), (1024., 3), (760., 2)] {
        cx.simulate_window_resize(window, gpui_kit::size(px(width), px(900.)));
        cx.update_window(window, |_, window, cx| {
            for locale in Locale::LANGUAGES {
                crate::i18n::set_locale(locale, cx);
                window.render_frame(cx);
                let panel = window.find("library-panel-filters").bounds();
                let player = window.find("library-filter-player-input").bounds();
                let date_from = window.find("library-filter-date-from-input").bounds();
                let date_to = window.find("library-filter-date-to-input").bounds();
                let min = window.find("library-filter-min-points-input").bounds();
                let max = window.find("library-filter-max-points-input").bounds();
                let comment = window.find("library-filter-comment-input").bounds();

                assert!((px(72.)..=px(110.)).contains(&max.size.width));
                assert!(max.size.width < player.size.width);
                assert!(
                    window
                        .find("library-filter-round-input")
                        .bounds()
                        .size
                        .width
                        <= px(100.)
                );
                assert!(date_from.size.width < comment.size.width);
                for id in [
                    "library-filter-date-field",
                    "library-filter-type",
                    "library-filter-result",
                ] {
                    assert!(window.find(id).bounds().size.width < comment.size.width);
                }
                for (first, last) in [(min, max), (date_from, date_to)] {
                    assert_eq!(first.size, last.size);
                    assert_eq!(first.top(), last.top());
                    assert!(last.left() > first.right());
                }
                let fields = controls.map(|id| window.find(id).bounds());
                for (i, field) in fields[..7].iter().enumerate() {
                    assert_eq!(field.left(), fields[i % text_columns].left());
                    assert_eq!(field.top(), fields[i - i % text_columns].top());
                }
                for (i, field) in fields.iter().enumerate() {
                    assert_eq!(
                        field.size.height, player.size.height,
                        "{} at {width}",
                        controls[i]
                    );
                    assert!(panel.contains(&field.origin) && panel.contains(&field.bottom_right()));
                    for other in &fields[..i] {
                        assert!(
                            !field.intersects(other),
                            "{} overlaps a filter at {width}",
                            controls[i]
                        );
                    }
                }
                for action in ["library-filters-apply-btn", "library-filters-clear-btn"] {
                    let bounds = window.find(action).bounds();
                    assert!(
                        panel.contains(&bounds.origin) && panel.contains(&bounds.bottom_right())
                    );
                }
            }
        })
        .unwrap();
    }

    let input = "library-filter-location-input";
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.click(input, cx);
        window.input("Zürich", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        // Draft typing shows pending badge without prematurely emitting an applied chip.
        assert!(window.find("library-filters-pending-badge").visible());
        assert!(window.try_find("filter-chip-remove-place").is_none());
        window.press("enter", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        let query = workspace.read(cx).applied_filters.to_library_query(
            None,
            "created_at",
            SortDirection::Desc,
            1,
            DEFAULT_PAGE_SIZE,
        );
        assert_eq!(query.place.as_deref(), Some("Zürich"));
        window.click("filter-chip-remove-place", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert!(workspace.read(cx).applied_filters.place.is_empty());
        assert!(workspace.read(cx).draft_filters.place.is_empty());
        assert_eq!(window.find(input).value(), Some(""));
    })
    .unwrap();
}

#[gpui_kit::test]
async fn match_filter_dropdowns_apply_and_clear_the_selected_values(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (window, workspace) = open_match_filters(cx);
    for (id, steps) in [
        ("library-filter-date-field", 1),
        ("library-filter-type", 2),
        ("library-filter-result", 6),
    ] {
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.click(id, cx);
            assert_eq!(window.find(id).expanded(), Some(true));
            for _ in 0..steps {
                window.press("down", cx);
            }
            window.press("enter", cx);
        })
        .unwrap();
        cx.run_until_parked();
    }
    cx.update_window(window, |_, window, cx| {
        let filters = &workspace.read(cx).applied_filters;
        assert_eq!(filters.date_field, "imported");
        assert_eq!(filters.match_type, "money");
        assert_eq!(filters.result, "unknown");
        for locale in Locale::LANGUAGES {
            crate::i18n::set_locale(locale, cx);
            window.render_frame(cx);
            for (id, key) in [
                ("library-filter-date-field", "imported"),
                ("library-filter-type", "money"),
                ("library-filter-result", "unknown"),
            ] {
                assert_eq!(
                    window.find(id).value(),
                    Some(I18n::t(locale, "library", key))
                );
            }
        }
        window.click("library-filters-clear-btn", cx);
        window.render_frame(cx);
        assert_eq!(
            workspace.read(cx).applied_filters,
            LibraryFilterState::default()
        );
        let locale = current_locale(cx);
        assert_eq!(
            window.find("library-filter-result").value(),
            Some(I18n::t(locale, "library", "any"))
        );
    })
    .unwrap();
}

#[gpui_kit::test]
async fn headless_offline_render_and_mutually_exclusive_accordion_panels(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        configure_app(LocalUiState::default(), false, cx);
    });

    let (window, workspace) = cx
        .update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| LibraryWorkspace::new(window, cx))
            })
        })
        .expect("open library window");

    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("library-workspace").visible());
        assert!(window.find("library-database-sidebar").visible());
        assert!(window.find("library-empty-state").visible());

        // Toggle Filters panel on
        window.click("library-panel-toggle-filters", cx);
        window.render_frame(cx);
        assert_eq!(
            workspace.read(cx).active_search_panel,
            Some(SearchPanelKind::Filters)
        );
        assert!(window.find("library-panel-filters").visible());

        // Switch to Notes panel (mutually exclusive: Filters closes)
        window.click("library-panel-toggle-notes", cx);
        window.render_frame(cx);
        assert_eq!(
            workspace.read(cx).active_search_panel,
            Some(SearchPanelKind::Notes)
        );
        assert!(window.find("library-panel-notes").visible());

        assert_eq!(
            window.find("library-panel-toggle-filters").checked(),
            Some(false)
        );
        assert_eq!(
            window.find("library-panel-toggle-notes").checked(),
            Some(true)
        );
        window.click("library-notes-query-input", cx);
        window.input("cube", cx);

        let kinds = "library-notes-kind-group";
        assert_eq!(
            window
                .within(kinds)
                .find_by_label("All note types")
                .checked(),
            Some(true)
        );
        for (index, label, kind) in [
            (1usize, "Matches", Some(AnnotationKind::Match)),
            (2, "Positions", Some(AnnotationKind::Position)),
            (0, "All note types", None),
        ] {
            window.within(kinds).click(index, cx);
            window.render_frame(cx);
            assert_eq!(
                window.within(kinds).find_by_label(label).checked(),
                Some(true)
            );
            assert_eq!(workspace.read(cx).notes_search.kind, kind);
            assert!(!workspace.read(cx).notes_search.searched);
        }

        // Switch to Position ID panel
        window.click("library-panel-toggle-position", cx);
        window.render_frame(cx);
        assert_eq!(
            workspace.read(cx).active_search_panel,
            Some(SearchPanelKind::Position)
        );
        assert!(window.find("library-panel-position").visible());

        // Switch to Duplicates panel and collapse it by clicking again
        window.click("library-panel-toggle-duplicates", cx);
        window.render_frame(cx);
        assert_eq!(
            workspace.read(cx).active_search_panel,
            Some(SearchPanelKind::Duplicates)
        );
        assert!(window.find("library-panel-duplicates").visible());

        window.click("library-panel-toggle-duplicates", cx);
        window.render_frame(cx);
        assert_eq!(workspace.read(cx).active_search_panel, None);
        assert_eq!(
            window.find("library-panel-toggle-duplicates").checked(),
            Some(false)
        );
        window.click("library-panel-toggle-notes", cx);
        assert_eq!(
            window.find("library-notes-query-input").value(),
            Some("cube")
        );
    })
    .expect("update window");
}

#[gpui_kit::test]
async fn headless_row_clicks_route_paused_and_competition_to_play_and_normal_to_analysis(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        configure_app(LocalUiState::default(), false, cx);
    });

    let emitted: Arc<Mutex<Vec<WorkspaceEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let emitted_sink = Arc::clone(&emitted);

    let (window, workspace) = cx
        .update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                let entity = cx.new(|cx| LibraryWorkspace::new(window, cx));
                cx.subscribe(&entity, move |_, event: &WorkspaceEvent, _| {
                    emitted_sink.lock().unwrap().push(event.clone());
                })
                .detach();
                entity
            })
        })
        .expect("open library window");

    let unsorted_id = Uuid::from_u128(1);
    let paused_session = Uuid::new_v4();
    let comp_session = Uuid::new_v4();
    let normal_match = sample_match(Uuid::new_v4(), 101, unsorted_id);
    let normal_id = normal_match.id;

    let mut paused_match = sample_match(Uuid::new_v4(), 102, PAUSED_MATCHES_DATABASE_ID);
    paused_match.play_paused = true;
    paused_match.play_session_id = Some(paused_session);
    paused_match.play_phase = Some("move".to_string());
    let paused_id = paused_match.id;

    let mut comp_match = sample_match(Uuid::new_v4(), 103, BOT_DATABASE_ID);
    comp_match.play_mode = Some(PlayMode::Competition);
    comp_match.play_session_id = Some(comp_session);
    comp_match.play_phase = Some("roll".to_string());
    let comp_id = comp_match.id;

    let dbs = vec![
        sample_database(unsorted_id, "Unsorted", true, true, 1),
        sample_database(BOT_DATABASE_ID, "Bot Matches", true, false, 1),
        sample_database(PAUSED_MATCHES_DATABASE_ID, "Paused Matches", true, false, 1),
        sample_database(ENGINE_DUELS_DATABASE_ID, "Engine Duels", true, false, 0),
    ];

    cx.update_window(window, |_, window, cx| {
        workspace.update(cx, |ws, cx| {
            ws.seed_test_data(cx, dbs, vec![normal_match, paused_match, comp_match]);
            cx.notify();
        });
        window.render_frame(cx);

        // Clicking normal match -> OpenMatchInAnalysis
        window.click(
            SharedString::from(format!("library-row-open-{normal_id}")),
            cx,
        );
        // Clicking paused match -> OpenPlaySession { resume: true }
        window.click(
            SharedString::from(format!("library-row-open-{paused_id}")),
            cx,
        );
        // Clicking unfinished Competition match -> OpenPlaySession { resume: true }
        window.click(
            SharedString::from(format!("library-row-open-{comp_id}")),
            cx,
        );
        window.render_frame(cx);
    })
    .expect("click rows");

    let events = emitted.lock().unwrap();
    assert_eq!(events.len(), 3);
    assert!(matches!(
        &events[0],
        WorkspaceEvent::OpenMatchInAnalysis { match_id, .. } if *match_id == normal_id
    ));
    assert!(matches!(
        &events[1],
        WorkspaceEvent::OpenPlaySession { session_id, resume: true } if *session_id == paused_session
    ));
    assert!(matches!(
        &events[2],
        WorkspaceEvent::OpenPlaySession { session_id, resume: true } if *session_id == comp_session
    ));
}

#[gpui_kit::test]
async fn new_match_picker_opens_the_paused_database_and_resumes_either_row(
    cx: &mut gpui_kit::TestAppContext,
) {
    use crate::shell::{AppShell, AppView, WorkspaceId};
    use std::{cell::Cell, rc::Rc};

    let (window, shell) = cx.update(|cx| {
        gpui_kit::init(cx);
        configure_app(LocalUiState::default(), false, cx);
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| AppShell::new(None, window, cx))
        })
        .unwrap()
    });
    let rows = [
        (Uuid::new_v4(), Uuid::new_v4()),
        (Uuid::new_v4(), Uuid::new_v4()),
    ];
    let resumed = Rc::new(Cell::new(None));

    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.click("workspace-tab-library", cx);
        let library = shell.read(cx).library_workspace().unwrap();
        library.update(cx, |ws, cx| {
            let matches = rows
                .iter()
                .enumerate()
                .map(|(i, &(match_id, session_id))| {
                    let mut m = sample_match(match_id, i as i64 + 1, PAUSED_MATCHES_DATABASE_ID);
                    m.play_paused = true;
                    m.play_session_id = Some(session_id);
                    m
                })
                .collect();
            ws.seed_test_data(
                cx,
                vec![sample_database(
                    PAUSED_MATCHES_DATABASE_ID,
                    "Paused Matches",
                    true,
                    false,
                    2,
                )],
                matches,
            );
            cx.notify();
        });
        let observed = resumed.clone();
        cx.subscribe(&library, move |_, event, _| {
            if let WorkspaceEvent::OpenPlaySession {
                session_id,
                resume: true,
            } = event
            {
                observed.set(Some(*session_id));
            }
        })
        .detach();

        window.render_frame(cx);
        window.click("workspace-tab-play", cx);
    })
    .unwrap();
    for (match_id, session_id) in rows {
        cx.update_window(window, |_, window, cx| {
            window.press("cmd-n", cx);
            window.render_frame(cx);
            window.click("play-setup-paused-matches", cx);
        })
        .unwrap();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert_eq!(
                shell.read(cx).active_view(),
                AppView::Workspace(WorkspaceId::Library)
            );
            assert_eq!(
                shell
                    .read(cx)
                    .library_workspace()
                    .unwrap()
                    .read(cx)
                    .selected_database_id,
                Some(PAUSED_MATCHES_DATABASE_ID)
            );
            window.click(
                SharedString::from(format!("library-row-check-{match_id}")),
                cx,
            );
            window.click("library-batch-resume-btn", cx);
        })
        .unwrap();
        assert_eq!(resumed.get(), Some(session_id));
        assert_eq!(
            cx.update(|cx| shell.read(cx).active_view()),
            AppView::Workspace(WorkspaceId::Play)
        );
    }
}

pub(super) fn open_library_for_batch_action(
    cx: &mut gpui_kit::TestAppContext,
    databases: Vec<Database>,
    source: Uuid,
) -> (gpui_kit::AnyWindowHandle, Entity<LibraryWorkspace>) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        configure_app(LocalUiState::default(), false, cx);
        TokioBridge::init(cx).unwrap();
        let facade = crate::app_context::closed_test_facade(cx);
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| {
                let mut ws = LibraryWorkspace::new(window, cx);
                ws.seed_test_data(cx, databases, vec![sample_match(Uuid::new_v4(), 1, source)]);
                ws.selected_database_id = Some(source);
                ws.selection.set_many(&ws.matches, true);
                ws.sync_match_rows(cx);
                ws.facade = Some(facade);
                ws
            })
        })
        .unwrap()
    })
}

#[gpui_kit::test]
fn batch_actions_follow_selection_and_row_keeps_its_job_outcome(cx: &mut gpui_kit::TestAppContext) {
    let db = Uuid::new_v4();
    let (window, workspace) =
        open_library_for_batch_action(cx, vec![sample_database(db, "Club", false, false, 2)], db);
    cx.update_window(window, |_, window, cx| {
        let match_id = workspace.read(cx).matches[0].id;
        let job = sample_job(Uuid::new_v4(), match_id, "running", 40);
        let progress_row = SharedString::from(format!("library-row-{match_id}-status"));
        workspace.update(cx, |ws, cx| {
            ws.matches = vec![
                clone_database_match(&ws.matches[0]),
                sample_match(Uuid::new_v4(), 2, db),
            ]
            .into();
            ws.selection.clear();
            for &col in LibraryDataColumn::ALL {
                if col != LibraryDataColumn::AnalysisStatus {
                    ws.columns.toggle_visible(col, false);
                }
            }
            ws.bulk_tracker.track_jobs(&[(job.clone(), db)], false);
            ws.sync_match_rows(cx);
            cx.notify();
        });
        window.render_frame(cx);
        assert!(window.try_find("library-batch-bar").is_none());
        assert_eq!(
            window.find(progress_row.clone()).label(),
            Some("Batch · Running · 40% / Completed")
        );
        window.click(
            SharedString::from(format!("library-row-check-{match_id}")),
            cx,
        );
        window.render_frame(cx);
        window.find("library-batch-open-btn");
        window.find("library-batch-edit-btn");
        assert!(window.try_find("library-batch-resume-btn").is_none());
        window.click("library-select-all-checkbox", cx);
        workspace.update(cx, |ws, cx| {
            let mut finished = neondojo::databases::LibraryBulkJobStatus::from(&job);
            finished.status = "failed".into();
            ws.bulk_tracker.apply_batch(vec![finished]);
            ws.sync_match_rows(cx);
            cx.notify();
        });
        window.render_frame(cx);
        assert!(window.try_find("library-batch-open-btn").is_none());
        assert_eq!(
            window.find("library-batch-edit-btn").label(),
            Some("Edit selected matches")
        );
        window.find("library-batch-export-btn");
        assert_eq!(
            window.find(progress_row.clone()).label(),
            Some("Batch · Failed / Completed")
        );

        workspace.update(cx, |ws, cx| {
            let completed = sample_job(Uuid::new_v4(), match_id, "completed", 100);
            ws.bulk_tracker.track_jobs(&[(completed, db)], false);
            ws.sync_match_rows(cx);
            cx.notify();
        });
        window.render_frame(cx);
        assert_eq!(window.find(progress_row).label(), Some("Completed"));
    })
    .unwrap();
}

#[gpui_kit::test]
async fn move_and_copy_dialogs_switch_to_search_at_five_eligible_destinations(
    cx: &mut gpui_kit::TestAppContext,
) {
    let [source, league, finals, club, archive] = std::array::from_fn(|_| Uuid::new_v4());
    let (window, workspace) = open_library_for_batch_action(
        cx,
        vec![
            sample_database(source, "Source", false, false, 1),
            sample_database(PAUSED_MATCHES_DATABASE_ID, "Paused Matches", true, false, 0),
            sample_database(league, "League", false, false, 0),
            sample_database(finals, "Finals", false, false, 0),
            sample_database(club, "Club", false, false, 0),
        ],
        source,
    );
    let group = "library-batch-destination-radios";
    let picker = "library-batch-destination-select";
    let actions = ["library-batch-move-btn", "library-batch-copy-btn"];
    cx.update_window(window, |_, window, cx| {
        for action in actions {
            window.render_frame(cx);
            window.click(action, cx);
            window.render_frame(cx);
            assert!(window.try_find(picker).is_none());
            let radios = window
                .within(group)
                .find_all_by_role(gpui_kit::Role::RadioButton);
            assert_eq!(radios.len(), 4);
            for (radio, label) in radios.iter().zip(["Source", "League", "Finals", "Club"]) {
                assert_eq!(radio.label(), Some(label));
                assert_eq!(radio.checked(), Some(label == "League"));
            }
            window.within(group).click(3usize, cx);
            assert_eq!(
                window.within(group).find_by_label("Club").checked(),
                Some(true)
            );
            window.click("library-batch-modal-cancel", cx);
        }
        workspace.update(cx, |ws, cx| {
            Rc::make_mut(&mut ws.databases).push(sample_database(
                archive,
                "Club Archive",
                false,
                false,
                0,
            ));
            cx.notify();
        });
    })
    .unwrap();

    for action in actions {
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.click(action, cx);
            window.render_frame(cx);
            assert!(window.try_find(group).is_none());
            assert_eq!(window.find(picker).value(), Some("League"));
            window.click(picker, cx);
            window.input("arch", cx);
        })
        .unwrap();
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(150));
        cx.update_window(window, |_, window, cx| window.press("enter", cx))
            .unwrap();
        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert_eq!(window.find(picker).value(), Some("Club Archive"));
            window.click("library-batch-modal-cancel", cx);
            window.render_frame(cx);
            assert_eq!(
                workspace.read(cx).effective_import_database_id(),
                Some(source)
            );
            assert_eq!(workspace.read(cx).selection.len(), 1);
        })
        .unwrap();
    }
}

#[gpui_kit::test]
fn export_dialog_has_three_one_click_radio_formats(cx: &mut gpui_kit::TestAppContext) {
    let source = Uuid::new_v4();
    let (window, _) = open_library_for_batch_action(
        cx,
        vec![sample_database(source, "Source", false, false, 1)],
        source,
    );
    let group = "library-export-format-group";
    let labels = ["Original files", "SGF", "XG"];
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.click("library-batch-export-btn", cx);
        window.render_frame(cx);
        let assert_format = |window: &mut Window, selected: usize| {
            let radios = window
                .within(group)
                .find_all_by_role(gpui_kit::Role::RadioButton);
            assert_eq!(radios.len(), labels.len());
            for (index, (radio, label)) in radios.iter().zip(labels).enumerate() {
                assert_eq!(radio.label(), Some(label));
                assert_eq!(radio.checked(), Some(index == selected));
            }
        };
        assert_format(window, 0);
        for index in [1usize, 0, 2] {
            window.within(group).click(index, cx);
            window.render_frame(cx);
            assert_format(window, index);
        }
        window.click("library-batch-modal-confirm", cx);
        window.render_frame(cx);
        for index in 0usize..labels.len() {
            assert_eq!(window.within(group).find(index).disabled(), Some(true));
        }
        window.within(group).click(0usize, cx);
        window.render_frame(cx);
        assert_format(window, 2);
    })
    .unwrap();
    assert!(cx.did_prompt_for_new_path());
    cx.simulate_new_path_selection(|_| None);
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.within(group).click(1usize, cx);
        window.render_frame(cx);
        assert_eq!(window.within(group).find(1usize).checked(), Some(true));
    })
    .unwrap();
}

#[gpui_kit::test]
async fn import_destination_switches_from_radios_to_search_at_five_eligible_databases(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (window, workspace) = cx.update(|cx| {
        gpui_kit::init(cx);
        configure_app(LocalUiState::default(), false, cx);
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| LibraryWorkspace::new(window, cx))
        })
        .unwrap()
    });
    let [unsorted, league, practice, finals, archive] = std::array::from_fn(|_| Uuid::new_v4());
    let picker = "library-import-destination-select";
    let group = "library-import-destination-radios";

    cx.update_window(window, |_, window, cx| {
        workspace.update(cx, |ws, cx| {
            ws.seed_test_data(
                cx,
                vec![
                    sample_database(unsorted, "Unsorted", true, true, 0),
                    sample_database(league, "League", false, false, 0),
                    sample_database(practice, "Practice", false, false, 0),
                    sample_database(finals, "Finals", false, false, 0),
                    sample_database(PAUSED_MATCHES_DATABASE_ID, "Paused Matches", true, false, 0),
                ],
                vec![],
            );
            ws.select_database(Some(practice), cx);
        });
        window.render_frame(cx);
        assert!(window.try_find(picker).is_none());
        assert_eq!(
            workspace.read(cx).effective_import_database_id(),
            Some(practice)
        );
        let radios = window
            .within(group)
            .find_all_by_role(gpui_kit::Role::RadioButton);
        assert_eq!(radios.len(), 4);
        assert_eq!(
            window
                .within(group)
                .find_by_label("Import into: Practice")
                .checked(),
            Some(true)
        );
        window.within(group).click(1usize, cx);
        assert_eq!(
            window
                .within(group)
                .find_by_label("Import into: League")
                .checked(),
            Some(true)
        );
        assert_eq!(
            workspace.read(cx).effective_import_database_id(),
            Some(league)
        );

        workspace.update(cx, |ws, cx| {
            Rc::make_mut(&mut ws.databases).push(sample_database(
                archive,
                "Club Archive",
                false,
                false,
                0,
            ));
            cx.notify();
        });
        window.render_frame(cx);
        assert!(window.try_find(group).is_none());
        assert_eq!(window.find(picker).value(), Some("League"));
        window.click(picker, cx);
        window.input("arch", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(150));
    cx.update_window(window, |_, window, cx| {
        assert_eq!(
            workspace.read(cx).effective_import_database_id(),
            Some(league)
        );
        window.press("enter", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find(picker).value(), Some("Club Archive"));
        assert_eq!(
            workspace.read(cx).effective_import_database_id(),
            Some(archive)
        );
        assert_eq!(workspace.read(cx).selected_database_id, Some(practice));
        workspace.update(cx, |ws, cx| {
            Rc::make_mut(&mut ws.databases)
                .iter_mut()
                .find(|db| db.id == archive)
                .unwrap()
                .name = "Archive 2026".into();
            ws.import_run = Some(ImportRunState::start(1, 0, 0, "Club Archive"));
            cx.notify();
        });
        window.render_frame(cx);
        assert_eq!(window.find(picker).value(), Some("Archive 2026"));
        assert_eq!(window.find(picker).disabled(), Some(true));
        workspace.update(cx, |ws, cx| {
            ws.import_run = None;
            Rc::make_mut(&mut ws.databases).retain(|db| db.id != archive);
            cx.notify();
        });
        window.render_frame(cx);
        assert!(window.try_find(picker).is_none());
        assert_eq!(
            window
                .within(group)
                .find_by_label("Import into: Practice")
                .checked(),
            Some(true)
        );
        assert_eq!(
            workspace.read(cx).effective_import_database_id(),
            Some(practice)
        );
    })
    .unwrap();
}

#[gpui_kit::test]
async fn table_checkboxes_reflect_page_selection_and_the_cross_page_cap(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (window, workspace) = cx.update(|cx| {
        gpui_kit::init(cx);
        configure_app(LocalUiState::default(), false, cx);
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| LibraryWorkspace::new(window, cx))
        })
        .unwrap()
    });
    let db_id = Uuid::new_v4();
    let matches: Vec<_> = (1..=101)
        .map(|n| sample_match(Uuid::from_u128(n), n as i64, db_id))
        .collect();
    let row = |index: usize| SharedString::from(format!("library-row-check-{}", matches[index].id));
    let header = "library-select-all-checkbox";

    cx.update_window(window, |_, window, cx| {
        workspace.update(cx, |ws, cx| {
            ws.selection.set_many(&matches[..98], true);
            ws.seed_test_data(
                cx,
                vec![],
                matches[98..].iter().map(clone_database_match).collect(),
            );
            ws.duplicates.groups = vec![DuplicateMatchGroup {
                kind: DuplicateMatchKind::SameMoves,
                match_count: 2,
                items: matches[99..].iter().map(clone_database_match).collect(),
            }];
            ws.duplicates.searched = true;
            cx.notify();
        });
        window.render_frame(cx);
        assert_eq!(window.find(header).checked(), Some(false));
        window.click(row(98), cx);
        window.render_frame(cx);
        assert_eq!(window.find(header).indeterminate(), Some(true));

        window.click(header, cx);
        window.render_frame(cx);
        assert_eq!(workspace.read(cx).selection.len(), 100);
        assert_eq!(window.find(header).indeterminate(), Some(true));
        assert_eq!(window.find(row(99)).checked(), Some(true));
        assert_eq!(window.find(row(100)).disabled(), Some(true));
        window.click(row(100), cx);
        assert!(!workspace.read(cx).selection.contains(matches[100].id));
        window.click("library-panel-toggle-duplicates", cx);
        window.render_frame(cx);
        assert_eq!(window.find("library-dup-check-0-0").checked(), Some(true));
        assert_eq!(window.find("library-dup-check-0-1").disabled(), Some(true));
        window.click("library-dup-check-0-0", cx);
        window.click("library-panel-toggle-duplicates", cx);
        window.render_frame(cx);
        assert_eq!(window.find(row(99)).checked(), Some(false));
        window.click(row(100), cx);
        assert!(workspace.read(cx).selection.contains(matches[100].id));

        // A fully selected page can be cleared even when the global selection is full.
        workspace.update(cx, |ws, cx| {
            ws.matches = vec![
                clone_database_match(&matches[98]),
                clone_database_match(&matches[100]),
            ]
            .into();
            ws.sync_match_rows(cx);
            cx.notify();
        });
        window.render_frame(cx);
        assert_eq!(window.find(header).checked(), Some(true));
        window.click(header, cx);
        window.render_frame(cx);
        assert_eq!(window.find(header).checked(), Some(false));
        let selected = workspace.read(cx).selection.items();
        assert_eq!(
            selected.iter().map(|m| m.id).collect::<Vec<_>>(),
            matches[..98].iter().map(|m| m.id).collect::<Vec<_>>()
        );
    })
    .unwrap();
}

#[gpui_kit::test]
async fn headless_position_search_occurrence_columns_column_picker_and_import_paths(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        configure_app(LocalUiState::default(), false, cx);
    });

    let (window, workspace) = cx
        .update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| LibraryWorkspace::new(window, cx))
            })
        })
        .expect("open library window");

    let unsorted_id = Uuid::from_u128(1);
    let mut occ_match = sample_match(Uuid::new_v4(), 7, unsorted_id);
    occ_match.analysis_status = Some("partial".to_string());
    occ_match.occurrence = Some(LibraryOccurrence {
        id: Uuid::new_v4(),
        game_no: 2,
        move_no: 9,
        database_name: "Unsorted".to_string(),
    });
    let row_key = library_row_key(&occ_match);
    let dbs = vec![sample_database(unsorted_id, "Unsorted", true, true, 1)];

    // Non-hidden subfolder containing unsupported & hidden files to verify offline import_paths.
    let tmp = tempdir().expect("tempdir");
    let import_dir = tmp.path().join("Matches");
    fs::create_dir_all(&import_dir).unwrap();
    fs::write(import_dir.join("notes.pdf"), b"ignored").unwrap();
    fs::write(import_dir.join(".DS_Store"), b"hidden").unwrap();

    cx.update_window(window, |_, window, cx| {
        workspace.update(cx, |ws, cx| {
            ws.seed_test_data(cx, dbs, vec![occ_match]);
            // Invalid Position ID sets validation error without activating position filter.
            ws.apply_position_search("short".to_string(), cx);
            assert!(ws.position_error.is_some());
            assert!(!ws.applied_filters.has_position_filter());

            // Valid 14-char Position ID activates dynamic occurrence columns.
            ws.apply_position_search("4HPwATDgc/ABMA".to_string(), cx);
            assert!(ws.position_error.is_none());
            assert!(ws.applied_filters.has_position_filter());
        });
        window.render_frame(cx);

        // All 3 dynamic occurrence headers & applied position chip render.
        assert!(window.find("library-th-occurrence_database").visible());
        assert!(window.find("library-th-occurrence_game").visible());
        assert!(window.find("library-th-occurrence_move").visible());
        assert!(window.find("library-applied-filter-chips").visible());

        // Select row via checkbox and verify selection state updates.
        window.click(
            SharedString::from(format!("library-row-check-{row_key}")),
            cx,
        );
        window.render_frame(cx);
        assert_eq!(workspace.read(cx).selection.len(), 1);

        // Open column picker, hide `created_at` (currently sorted column), verify hidden-sort badge.
        window.click("library-columns-picker-btn", cx);
        window.render_frame(cx);
        assert!(window.find("library-columns-popover").visible());
        let place_toggle = "library-col-toggle-place";
        assert_eq!(window.find(place_toggle).checked(), Some(false));
        window.click(place_toggle, cx);
        window.render_frame(cx);
        assert_eq!(window.find(place_toggle).checked(), Some(true));
        assert!(
            workspace
                .read(cx)
                .columns
                .is_visible(LibraryDataColumn::Place)
        );

        assert_eq!(
            window.find("library-col-toggle-created_at").checked(),
            Some(true)
        );
        // The width controls support a pointer click followed by keyboard-only adjustments.
        let white = LibraryDataColumn::White;
        let initial_width = workspace.read(cx).columns.width_of(white);
        window.click("library-col-grow-white", cx);
        assert!(workspace.read(cx).columns.width_of(white) > initial_width);
        window.press("shift-tab", cx);
        window.press("space", cx);
        assert_eq!(workspace.read(cx).columns.width_of(white), initial_width);
        window.press("tab", cx);
        window.press("enter", cx);
        assert!(workspace.read(cx).columns.width_of(white) > initial_width);

        window.click("library-col-toggle-created_at", cx);
        window.render_frame(cx);
        assert_eq!(
            window.find("library-col-toggle-created_at").checked(),
            Some(false)
        );
        assert!(window.find("library-hidden-sort-badge").visible());
        assert!(
            !cx.global::<LocalUiState>()
                .library
                .visible_columns
                .iter()
                .any(|c| c == "created_at")
        );

        // Reorder White column left and verify persisted order updates.
        window.click("library-col-left-white", cx);
        window.render_frame(cx);
        assert_eq!(
            cx.global::<LocalUiState>()
                .library
                .column_order
                .first()
                .map(String::as_str),
            Some("white")
        );

        // import_paths returns before the folder is walked: the walk runs on the
        // background executor, so the UI thread never blocks on a large folder.
        workspace.update(cx, |ws, cx| {
            ws.import_paths(vec![import_dir.clone()], cx);
        });
        assert!(workspace.read(cx).import_run.is_none());
    })
    .expect("headless position and columns checks");

    cx.run_until_parked();

    cx.update_window(window, |_, window, cx| {
        // The walked folder holds only unsupported and hidden files, which the
        // import reports offline.
        window.render_frame(cx);
        assert!(window.find("library-import-run-panel").visible());
        let run = workspace.read(cx).import_run.as_ref().expect("import run");
        assert!(!run.running);
        assert_eq!(run.skipped_unsupported, 1);
        assert_eq!(run.ignored_hidden, 1);
        assert!(run.error.is_some());
    })
    .expect("headless import checks");
}

#[gpui_kit::test]
async fn import_report_rows_expand_to_fit_warnings_and_errors(cx: &mut gpui_kit::TestAppContext) {
    let (window, workspace) = cx.update(|cx| {
        gpui_kit::init(cx);
        configure_app(LocalUiState::default(), false, cx);
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(gpui_kit::WindowBounds::Windowed(gpui_kit::Bounds::new(
                    Default::default(),
                    gpui_kit::size(px(1120.), px(900.)),
                ))),
                ..Default::default()
            },
            cx,
            |window, cx| cx.new(|cx| LibraryWorkspace::new(window, cx)),
        )
        .unwrap()
    });
    let imported_id = Uuid::from_u128(1);
    let duplicate_id = Uuid::from_u128(2);
    let mut run = ImportRunState::start(3, 0, 0, "Unsorted");
    for (name, status) in [
        (
            "first.mat",
            ImportFileStatus::Imported {
                match_id: imported_id,
                position_count: 7,
                warnings: Vec::new(),
            },
        ),
        (
            "warning.mat",
            ImportFileStatus::Duplicate {
                match_id: duplicate_id,
                warnings: vec![
                    ImportWarning::at(ImportWarningKind::CustomStartPosition, 1, None),
                    ImportWarning::at(ImportWarningKind::UnfinishedGame, 2, None),
                ],
            },
        ),
        (
            "error.mat",
            ImportFileStatus::Failed(
                "MAT game 1 cannot be read because the source contains no checker-play decisions. "
                    .repeat(3),
            ),
        ),
    ] {
        run.record_row(ImportFileRow {
            display_name: name.into(),
            status,
        });
    }
    run.finish(false);

    workspace.update(cx, |ws, cx| {
        ws.import_run = Some(run);
        cx.notify();
    });
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        let imported_row = format!("library-import-row-{imported_id}-0");
        let duplicate_row = format!("library-import-row-{duplicate_id}-1");
        let failed_row = "library-import-row-error.mat-2";
        let warning = window
            .within(duplicate_row)
            .find("library-import-warnings")
            .bounds();
        let failure = window.find(failed_row).bounds();
        assert!(
            warning.bottom() <= failure.top(),
            "import warning {warning:?} overlaps the following row {failure:?}"
        );
        let imported_status = window
            .within(imported_row)
            .find("library-import-status")
            .bounds();
        let error = window
            .within(failed_row)
            .find("library-import-status")
            .bounds();
        assert!(
            error.size.height > imported_status.size.height,
            "the long error should wrap"
        );
        assert!(error.right() <= failure.right() && error.bottom() <= failure.bottom());
    })
    .unwrap();
}

#[test]
fn single_import_opens_success_or_duplicate_only_after_completion() {
    let id = Uuid::new_v4();
    for (status, expected) in [
        (
            ImportFileStatus::Imported {
                match_id: id,
                position_count: 4,
                warnings: vec![],
            },
            Some(id),
        ),
        (
            ImportFileStatus::Duplicate {
                match_id: id,
                warnings: vec![],
            },
            Some(id),
        ),
        (ImportFileStatus::Failed("invalid".into()), None),
    ] {
        let mut run = ImportRunState::start(1, 0, 0, "Unsorted");
        run.open_single_match = true;
        run.record_row(ImportFileRow {
            display_name: "game.xg".into(),
            status,
        });
        assert_eq!(run.completed_match_to_open(), None);
        let mut cancelled = run.clone();
        run.finish(false);
        assert_eq!(run.completed_match_to_open(), expected);
        run.open_single_match = false;
        assert_eq!(run.completed_match_to_open(), None);
        cancelled.request_stop();
        cancelled.finish(false);
        assert_eq!(cancelled.completed_match_to_open(), None);
    }
}

#[test]
fn import_run_cooperative_cancel_and_warning_accounting() {
    let mut run = ImportRunState::start(3, 1, 2, "Unsorted");
    assert!(run.running);
    assert!(!run.cancel_flag.load(std::sync::atomic::Ordering::SeqCst));

    run.record_row(ImportFileRow {
        display_name: "a.sgf".to_string(),
        status: ImportFileStatus::Imported {
            match_id: Uuid::new_v4(),
            position_count: 88,
            warnings: vec![ImportWarning::at(
                ImportWarningKind::CustomStartPosition,
                1,
                None,
            )],
        },
    });
    assert_eq!(run.done, 1);
    assert_eq!(run.imported, 1);

    run.request_stop();
    assert!(run.stopping);
    assert!(run.cancel_flag.load(std::sync::atomic::Ordering::SeqCst));

    run.finish(true);
    assert!(!run.running);
    assert!(!run.stopping);
    assert!(run.stopped);
}

#[gpui_kit::test]
async fn headless_sidebar_switching_sort_toggle_and_visibility_lifecycle(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        configure_app(LocalUiState::default(), false, cx);
    });

    let (window, workspace) = cx
        .update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| LibraryWorkspace::new(window, cx))
            })
        })
        .expect("open library window");

    let unsorted_id = Uuid::from_u128(1);
    let custom_id = Uuid::new_v4();
    let m1 = sample_match(Uuid::new_v4(), 1, custom_id);
    let dbs = vec![
        sample_database(unsorted_id, "Unsorted", true, true, 0),
        sample_database(BOT_DATABASE_ID, "Bot Matches", true, false, 0),
        sample_database(PAUSED_MATCHES_DATABASE_ID, "Paused Matches", true, false, 0),
        sample_database(ENGINE_DUELS_DATABASE_ID, "Engine Duels", true, false, 0),
        sample_database(custom_id, "League 2026", false, false, 1),
    ];

    cx.update_window(window, |_, window, cx| {
        workspace.update(cx, |ws, cx| {
            ws.seed_test_data(cx, dbs, vec![m1]);
            cx.notify();
        });
        window.render_frame(cx);

        // Select custom database in sidebar -> active DB actions appear & prefs persist.
        window.click(SharedString::from(format!("library-db-{custom_id}")), cx);
        window.render_frame(cx);
        assert_eq!(workspace.read(cx).selected_database_id, Some(custom_id));
        assert!(window.find("library-active-db-actions").visible());
        assert_eq!(
            cx.global::<LocalUiState>().library.database_id,
            custom_id.to_string()
        );

        // Click White column header twice -> toggles sort to Desc then Asc.
        window.click("library-th-white", cx);
        window.render_frame(cx);
        assert_eq!(workspace.read(cx).sort, "white");
        assert_eq!(workspace.read(cx).direction, SortDirection::Desc);

        window.click("library-th-white", cx);
        window.render_frame(cx);
        assert_eq!(workspace.read(cx).direction, SortDirection::Asc);

        // Hide and re-show workspace cleanly via set_visible + refresh_on_library_mutated.
        // While hidden, external mutations defer behind `dirty_while_hidden` without reloading.
        workspace.update(cx, |ws, cx| {
            ws.set_visible(false, cx);
            assert!(!ws.visible);
            assert!(!ws.dirty_while_hidden);
            let epoch_before = ws.matches_epoch;
            for _ in 0..10 {
                ws.refresh_on_library_mutated(cx);
            }
            assert!(ws.dirty_while_hidden);
            assert_eq!(ws.matches_epoch, epoch_before);
            ws.set_visible(true, cx);
            assert!(ws.visible);
            assert!(!ws.dirty_while_hidden);
            ws.refresh_on_library_mutated(cx);
        });
        window.render_frame(cx);
        assert!(window.find("library-workspace").visible());
    })
    .expect("sidebar, sort, and visibility checks");
}

#[gpui_kit::test]
fn match_table_virtualizes_a_full_page_and_persists_dragged_widths(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (window, workspace) = cx.update(|cx| {
        gpui_kit::init(cx);
        configure_app(LocalUiState::default(), false, cx);
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| LibraryWorkspace::new(window, cx))
        })
        .unwrap()
    });
    cx.update_window(window, |_, window, cx| {
        let db_id = Uuid::new_v4();
        workspace.update(cx, |ws, cx| {
            let matches = (1..=DEFAULT_PAGE_SIZE)
                .map(|i| sample_match(Uuid::from_u128(i as u128), i as i64, db_id))
                .collect();
            ws.seed_test_data(cx, vec![], matches);
            cx.notify();
        });
        window.render_frame(cx);
        let table = workspace.read(cx).match_table.clone();
        let table_nodes = window.find_all_by_role(gpui_kit::Role::Table);
        assert!(
            table_nodes
                .iter()
                .any(|el| el.label() == Some(I18n::t(current_locale(cx), "workspace", "database")))
        );
        let first_rows = table.read(cx).visible_range().rows();
        assert_eq!(first_rows.start, 0);
        assert!((1..DEFAULT_PAGE_SIZE).contains(&first_rows.end));

        // The native handle is the right edge of the ID column, after selection.
        let header = window.find(("col-header", 1usize)).bounds();
        let start = gpui_kit::point(header.right() - px(1.), header.center().y);
        window.drag(start, start + gpui_kit::point(px(24.), px(0.)), cx);
        window.render_frame(cx);
        assert_eq!(
            table.read(cx).col_width(1),
            Some(px((LibraryDataColumn::Id.default_width() + 24) as f32))
        );
    })
    .unwrap();

    cx.update_window(window, |_, window, cx| {
        let table = workspace.read(cx).match_table.clone();
        let width = LibraryDataColumn::Id.default_width() + 24;
        assert_eq!(
            cx.global::<LocalUiState>().library.column_widths.get("id"),
            Some(&width)
        );
        assert_eq!(table.read(cx).col_width(1), Some(px(width as f32)));

        window.scroll(
            "library-table-scroll-container",
            gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(-2000.))),
            cx,
        );
        window.render_frame(cx);
        let last_id = Uuid::from_u128(DEFAULT_PAGE_SIZE as u128);
        window.click(
            SharedString::from(format!("library-row-check-{last_id}")),
            cx,
        );
        assert!(workspace.read(cx).selection.contains(last_id));
        assert_eq!(table.read(cx).visible_range().rows().end, DEFAULT_PAGE_SIZE);
    })
    .unwrap();
}

#[gpui_kit::test]
fn match_table_sort_arrow_is_part_of_the_translated_title(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::component::table::{ColumnSort, TableDelegate};

    let (window, workspace) = cx.update(|cx| {
        gpui_kit::init(cx);
        configure_app(LocalUiState::default(), false, cx);
        crate::i18n::set_locale(Locale::De, cx);
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| LibraryWorkspace::new(window, cx))
        })
        .unwrap()
    });
    cx.update_window(window, |_, window, cx| {
        let db_id = Uuid::new_v4();
        workspace.update(cx, |ws, cx| {
            let matches = (1..=2)
                .map(|i| sample_match(Uuid::from_u128(i as u128), i, db_id))
                .collect();
            ws.seed_test_data(cx, vec![], matches);
            cx.notify();
        });
        window.render_frame(cx);
        assert_ne!(workspace.read(cx).sort, LibraryDataColumn::Id.id());

        // The ID column follows the selection column.
        let labels: Vec<_> = window
            .within(("col-header", 1usize))
            .find_all_by_role(gpui_kit::Role::Button)
            .iter()
            .map(|button| button.label().map(str::to_owned))
            .collect();
        assert_eq!(labels, [Some("Nach ID sortieren".to_owned())]);
    })
    .unwrap();

    for (direction, shown) in [
        (SortDirection::Desc, ColumnSort::Descending),
        (SortDirection::Asc, ColumnSort::Ascending),
        (SortDirection::Desc, ColumnSort::Descending),
    ] {
        cx.update_window(window, |_, window, cx| {
            window.click("library-sort-arrow-id", cx);
        })
        .unwrap();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let ws = workspace.read(cx);
            assert_eq!(ws.sort, LibraryDataColumn::Id.id());
            assert!(ws.direction == direction);
            let column = ws.match_table.read(cx).delegate().column(1, cx);
            assert_eq!(column.key, LibraryDataColumn::Id.id());
            assert!(column.sort == Some(shown));
        })
        .unwrap();
    }
}

#[gpui_kit::test]
async fn library_disables_destination_radios_while_running_and_accepts_drops_when_drop_zone_hidden(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (window, workspace) = cx.update(|cx| {
        gpui_kit::init(cx);
        configure_app(LocalUiState::default(), false, cx);
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| LibraryWorkspace::new(window, cx))
        })
        .unwrap()
    });

    let [unsorted, league] = std::array::from_fn(|_| Uuid::new_v4());
    let group = "library-import-destination-radios";

    cx.update_window(window, |_, window, cx| {
        workspace.update(cx, |ws, cx| {
            ws.seed_test_data(
                cx,
                vec![
                    sample_database(unsorted, "Unsorted", true, true, 0),
                    sample_database(league, "League", false, false, 0),
                ],
                vec![],
            );
            ws.show_drop_zone = false;
            ws.import_run = Some(ImportRunState::start(1, 0, 0, "Unsorted"));
            cx.notify();
        });
        window.render_frame(cx);

        assert_eq!(
            window
                .within(group)
                .find_by_label("Import into: League")
                .disabled(),
            Some(true)
        );
        window.within(group).click(1usize, cx);
        assert_eq!(
            workspace.read(cx).effective_import_database_id(),
            Some(unsorted)
        );
        assert!(!workspace.read(cx).show_drop_zone);

        workspace.update(cx, |ws, cx| {
            ws.import_run = None;
            cx.notify();
        });
        window.render_frame(cx);
        window.within(group).click(1usize, cx);
        assert_eq!(
            workspace.read(cx).effective_import_database_id(),
            Some(league)
        );
        assert!(window.find("library-workspace").visible());
    })
    .unwrap();
}

#[gpui_kit::test]
async fn batch_actions_report_the_matches_they_changed(cx: &mut gpui_kit::TestAppContext) {
    use crate::events::ChangedMatches;
    use neondojo::databases::{ActionItem, ActionResponse};

    cx.update(|cx| {
        gpui_kit::init(cx);
        configure_app(LocalUiState::default(), false, cx);
    });
    let emitted: Arc<Mutex<Vec<WorkspaceEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let emitted_sink = Arc::clone(&emitted);
    let (window, workspace) = cx
        .update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                let entity = cx.new(|cx| LibraryWorkspace::new(window, cx));
                cx.subscribe(&entity, move |_, event: &WorkspaceEvent, _| {
                    emitted_sink.lock().unwrap().push(event.clone());
                })
                .detach();
                entity
            })
        })
        .expect("open library window");

    let (deleted, busy) = (Uuid::new_v4(), Uuid::new_v4());
    let item = |match_id, status: &str| ActionItem {
        match_id,
        status: status.into(),
        created_id: None,
        existing_id: None,
        error: None,
        error_code: None,
    };
    let response = ActionResponse {
        results: vec![item(deleted, "deleted"), item(busy, "busy")],
    };
    cx.update_window(window, |_, _, cx| {
        workspace.update(cx, |ws, cx| ws.apply_batch_action_response(&response, cx));
    })
    .unwrap();

    let events = emitted.lock().unwrap();
    let changed: Vec<_> = events
        .iter()
        .filter_map(|event| match event {
            WorkspaceEvent::LibraryMutated { changed } => Some(changed.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(changed, [ChangedMatches::Some(vec![deleted, busy])]);
}

struct ConnectedLibrary {
    _directory: tempfile::TempDir,
    runtime: Arc<neondojo::runtime::CoreRuntime>,
    rows: Vec<DatabaseMatch>,
    window: gpui_kit::AnyWindowHandle,
    workspace: Entity<LibraryWorkspace>,
}

fn open_connected_library(cx: &mut gpui_kit::TestAppContext) -> ConnectedLibrary {
    use crate::app_context::DesktopAppContext;
    use gpui_kit::BorrowAppContext;
    use neondojo::runtime::{CoreConfig, CoreRuntime};

    cx.update(|cx| {
        gpui_kit::init(cx);
        TokioBridge::init(cx).unwrap();
        configure_app(LocalUiState::default(), false, cx);
        cx.background_executor().allow_parking();
    });
    let directory = tempdir().unwrap();
    let handle = cx.update(|cx| TokioBridge::handle(cx));
    let (runtime, rows) = handle.block_on(async {
        let runtime = Arc::new(
            CoreRuntime::start(CoreConfig::on_library(
                directory.path().join("library.sqlite3"),
            ))
            .await
            .unwrap(),
        );
        let facade = runtime.facade();
        let mut rows = Vec::new();
        for filename in ["tutorial.bgf", "analysis-game1.sgf"] {
            let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../backend/tests/fixtures")
                .join(filename);
            let id = facade
                .import_match_path(&path, None)
                .await
                .unwrap()
                .r#match
                .id;
            rows.push(facade.get_match_metadata(id).await.unwrap());
        }
        (runtime, rows)
    });

    let (window, workspace) = cx.update(|cx| {
        cx.update_global::<DesktopAppContext, _>(|ctx, _| {
            ctx.set_connected(runtime.clone(), runtime.facade());
        });
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| LibraryWorkspace::new(window, cx))
        })
        .unwrap()
    });
    ConnectedLibrary {
        _directory: directory,
        runtime,
        rows,
        window,
        workspace,
    }
}

impl ConnectedLibrary {
    fn shutdown(self, cx: &mut gpui_kit::TestAppContext) {
        use crate::app_context::DesktopAppContext;
        use gpui_kit::BorrowAppContext;

        let handle = cx.update(|cx| {
            cx.update_global::<DesktopAppContext, _>(|ctx, _| ctx.take_runtime_for_shutdown());
            TokioBridge::handle(cx)
        });
        handle.block_on(crate::app_context::shutdown_core_runtime(self.runtime));
    }
}

#[gpui_kit::test]
async fn inspector_saves_review_state_and_insights_count_the_refreshed_matches(
    cx: &mut gpui_kit::TestAppContext,
) {
    use neondojo::databases::ReviewState;
    use std::time::{Duration, Instant};

    let library = open_connected_library(cx);
    let window = library.window;
    let workspace = &library.workspace;
    let wait_for = |cx: &mut gpui_kit::TestAppContext, ready: fn(&LibraryWorkspace) -> bool| {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            cx.run_until_parked();
            if cx
                .update_window(window, |_, window, cx| {
                    window.render_frame(cx);
                    let ws = workspace.read(cx);
                    assert!(ws.load_error.is_none(), "{:?}", ws.load_error);
                    ready(ws)
                })
                .unwrap()
            {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for the library"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    wait_for(cx, |ws| ws.matches.len() == 2 && !ws.loading_matches);
    let id = cx
        .update_window(window, |_, window, cx| {
            window.click("library-inspector-toggle-btn", cx);
            window.render_frame(cx);
            let id = workspace.read(cx).focused_match().unwrap().id;
            window.click("library-inspector-revisit", cx);
            id
        })
        .unwrap();
    wait_for(cx, |ws| {
        !ws.loading_matches
            && ws
                .focused_match()
                .is_some_and(|m| m.review_state == ReviewState::Revisit)
    });
    let handle = cx.update(|cx| TokioBridge::handle(cx));
    let saved = handle
        .block_on(library.runtime.facade().get_match_metadata(id))
        .unwrap();
    assert_eq!(saved.review_state, ReviewState::Revisit);
    cx.update_window(window, |_, window, cx| {
        window.click("library-insights", cx);
    })
    .unwrap();
    wait_for(cx, |ws| ws.insights.is_some());
    cx.update(|cx| {
        let ws = workspace.read(cx);
        let insights = ws.insights.as_ref().unwrap().as_ref().unwrap();
        assert_eq!(insights.total, 2);
        assert_eq!(insights.months.iter().map(|(_, n)| n).sum::<i64>(), 2);
    });
    library.shutdown(cx);
}

#[gpui_kit::test]
async fn match_toolbar_saves_single_and_bulk_edits(cx: &mut gpui_kit::TestAppContext) {
    use std::time::{Duration, Instant};
    let library = open_connected_library(cx);
    let window = library.window;
    let workspace = &library.workspace;
    let rows = &library.rows;
    let runtime = &library.runtime;
    let handle = cx.update(|cx| TokioBridge::handle(cx));
    let wait_for = |cx: &mut gpui_kit::TestAppContext, id, visible| {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            cx.run_until_parked();
            let ready = cx
                .update_window(window, |_, window, cx| {
                    window.render_frame(cx);
                    window.try_find(id).is_some_and(|element| element.visible()) == visible
                })
                .unwrap();
            if ready {
                break;
            }
            assert!(Instant::now() < deadline, "timed out waiting for {id}");
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    for count in [1, 2] {
        cx.update_window(window, |_, window, cx| {
            workspace.update(cx, |ws, cx| {
                ws.selection.clear();
                ws.selection.set_many(&rows[..count], true);
                cx.notify();
            });
            window.render_frame(cx);
            window.click("library-batch-edit-btn", cx);
        })
        .unwrap();
        wait_for(cx, "library-meta-tournament", true);
        if count == 1 {
            let group = "library-edit-result-group";
            let saved = I18n::t(Locale::En, "library", &rows[0].result_state);
            cx.update_window(window, |_, window, cx| {
                assert_eq!(
                    window.within(group).find_by_label(saved).checked(),
                    Some(true)
                );
                for (index, label) in ["Unknown", "Ongoing", "Completed"].iter().enumerate() {
                    window.within(group).click(index, cx);
                    window.render_frame(cx);
                    assert_eq!(
                        window.within(group).find_by_label(label).checked(),
                        Some(true)
                    );
                }
                if saved == "Completed" {
                    window.within(group).click(1usize, cx);
                }
                window.click("library-edit-match-cancel", cx);
                window.render_frame(cx);
                window.click("library-batch-edit-btn", cx);
            })
            .unwrap();
            wait_for(cx, "library-meta-tournament", true);
            cx.update_window(window, |_, window, _| {
                assert_eq!(
                    window.within(group).find_by_label(saved).checked(),
                    Some(true)
                );
            })
            .unwrap();
        }
        cx.update_window(window, |_, window, cx| {
            if count == 2 {
                assert_eq!(
                    window.find("library-meta-tournament-apply").checked(),
                    Some(false)
                );
                window.click("library-meta-tournament-apply", cx);
                window.render_frame(cx);
                assert_eq!(
                    window.find("library-meta-tournament-apply").checked(),
                    Some(true)
                );
                window.click("library-meta-tournament", cx);
            } else {
                window.click("library-meta-white", cx);
            }
        })
        .unwrap();
        if count == 1 {
            cx.simulate_keystrokes(window, "cmd-a");
        }
        cx.simulate_input(
            window,
            if count == 1 {
                "Corrected player"
            } else {
                "Club finals"
            },
        );
        if count == 1 {
            cx.update_window(window, |_, window, cx| {
                window.click("library-meta-date", cx);
            })
            .unwrap();
            cx.simulate_keystrokes(window, "cmd-a");
            cx.simulate_input(window, "1998");
        }
        cx.update_window(window, |_, window, cx| {
            if count == 1 {
                window.scroll(
                    "library-match-editor-fields",
                    gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(-2400.))),
                    cx,
                );
                let scope = "library-edit-tags-picker";
                window.within(scope).click("tag-cloud-search", cx);
                window.input("opening", cx);
                window.within(scope).click("tag-cloud-opening", cx);
            }
            window.render_frame(cx);
            window.click("library-edit-match-save", cx);
        })
        .unwrap();
        wait_for(cx, "library-edit-match-modal", false);
    }

    handle.block_on(async {
        let facade = runtime.facade();
        let first = facade.get_match_metadata(rows[0].id).await.unwrap();
        let second = facade.get_match_metadata(rows[1].id).await.unwrap();
        assert_eq!(first.white, "Corrected player");
        assert_eq!(first.played_on.unwrap().to_string(), "1998");
        assert_eq!(second.played_on, rows[1].played_on);
        assert_eq!(second.white, rows[1].white);
        assert_eq!(first.black, rows[0].black);
        assert_eq!(second.black, rows[1].black);
        assert_eq!(first.tournament.as_deref(), Some("Club finals"));
        assert_eq!(second.tournament.as_deref(), Some("Club finals"));
    });
    for count in [1, 2] {
        let cloud = if count == 1 {
            "record-tag-cloud"
        } else {
            "library-batch-add-tags-cloud"
        };
        let save = if count == 1 {
            "record-tag-save"
        } else {
            "library-batch-modal-confirm"
        };
        cx.update_window(window, |_, window, cx| {
            workspace.update(cx, |ws, cx| {
                ws.selection.clear();
                ws.selection.set_many(&rows[..count], true);
                cx.notify();
            });
            window.render_frame(cx);
            window.click("library-batch-tags-btn", cx);
        })
        .unwrap();
        wait_for(cx, cloud, true);
        cx.update_window(window, |_, window, cx| {
            if count == 1 {
                window.within(cloud).click("tag-cloud-search", cx);
                window.input("opening", cx);
                assert_eq!(
                    window.within(cloud).find("tag-cloud-opening").checked(),
                    Some(true)
                );
                window.click("record-tag-lines-clear", cx);
                assert_eq!(
                    window.within(cloud).find("tag-cloud-opening").checked(),
                    Some(false)
                );
                window.click("record-tag-lines", cx);
                window.input("Study Plan", cx);
            } else {
                window.within(cloud).click("tag-cloud-search", cx);
                window.input("bearoff", cx);
                window.within(cloud).click("tag-cloud-bearoff", cx);
                let remove = "library-batch-remove-tags-cloud";
                window.within(remove).click("tag-cloud-search", cx);
                window.input("study plan", cx);
                window.within(remove).click("tag-cloud-study plan", cx);
            }
            window.click(save, cx);
        })
        .unwrap();
        wait_for(cx, save, false);

        handle.block_on(async {
            let facade = runtime.facade();
            let first = facade.get_match_metadata(rows[0].id).await.unwrap();
            let second = facade.get_match_metadata(rows[1].id).await.unwrap();
            assert_eq!(first.comment, rows[0].comment);
            assert_eq!(second.comment, rows[1].comment);
            assert_eq!(first.tournament.as_deref(), Some("Club finals"));
            if count == 1 {
                assert_eq!(first.tags, ["study plan"]);
                assert_eq!(second.tags, rows[1].tags);
            } else {
                assert_eq!(first.tags, ["bearoff"]);
                assert!(second.tags.iter().any(|tag| tag == "bearoff"));
            }
        });
    }

    library.shutdown(cx);
}

#[test]
fn engine_duels_excluded_from_targets_and_copy_move_disabled_while_delete_enabled() {
    assert!(!accepts_library_matches(ENGINE_DUELS_DATABASE_ID));
    assert!(!accepts_library_matches(PAUSED_MATCHES_DATABASE_ID));
    assert!(accepts_library_matches(BOT_DATABASE_ID));

    let duel_match = sample_match(Uuid::new_v4(), 501, ENGINE_DUELS_DATABASE_ID);
    let mut sel = LibrarySelectionState::default();
    sel.set_many(&[duel_match], true);
    assert!(sel.has_engine_duel());
    assert!(!sel.can_copy());
    assert!(!sel.can_mutate_membership());
    assert!(sel.can_delete());

    let resp = neondojo::databases::ActionResponse {
        results: vec![neondojo::databases::ActionItem {
            match_id: Uuid::new_v4(),
            status: "invalid".into(),
            created_id: None,
            existing_id: None,
            error: Some("raw english".into()),
            error_code: Some(neondojo::databases::LibraryActionErrorCode::EngineDuelMatch),
        }],
    };
    let summary = sel.retain_failed(&resp);
    let de_msg = summary.format_message(Locale::De);
    assert!(de_msg.contains("Engine-Duell"));
    assert!(!de_msg.contains("raw english"));
}

#[test]
fn inline_points_and_pr_validation_block_invalid_chips_and_queries() {
    let mut filters = LibraryFilterState {
        match_points_min: "abc".into(),
        ..Default::default()
    };
    assert!(filters.has_invalid_points());
    assert!(filters.applied_chips(Locale::En).is_empty());
    let q = filters.to_library_query(None, "created_at", SortDirection::Desc, 1, 50);
    assert_eq!(q.match_points_min, None);

    filters.match_points_min = "9".into();
    filters.match_points_max = "5".into();
    assert!(filters.has_invalid_points());
    assert!(filters.applied_chips(Locale::En).is_empty());

    filters.match_points_min = "5".into();
    filters.match_points_max = "9".into();
    assert!(!filters.has_invalid_points());
    let q = filters.to_library_query(None, "created_at", SortDirection::Desc, 1, 50);
    assert_eq!(q.match_points_min, Some(5));
    assert_eq!(q.match_points_max, Some(9));
    assert_eq!(filters.applied_chips(Locale::En).len(), 2);

    filters.pr_min = "10.0".into();
    filters.pr_max = "4.0".into();
    assert!(filters.has_invalid_pr());
    let q = filters.to_library_query(None, "created_at", SortDirection::Desc, 1, 50);
    assert_eq!(q.pr_min, None);
    assert_eq!(q.pr_max, None);

    filters.pr_min = "4,5".into();
    filters.pr_max = "8.0".into();
    assert!(!filters.has_invalid_pr());
    let q = filters.to_library_query(None, "created_at", SortDirection::Desc, 1, 50);
    assert_eq!(q.pr_min, Some(4.5));
    assert_eq!(q.pr_max, Some(8.0));
}

#[test]
fn play_mode_hidden_by_default_and_auto_shown_for_bot_and_paused_databases() {
    let layout = ColumnLayoutState::default();
    assert!(!layout.is_visible(LibraryDataColumn::PlayMode));
    assert!(
        !layout
            .ordered_visible_for_database(None)
            .contains(&LibraryDataColumn::PlayMode)
    );
    assert!(
        layout
            .ordered_visible_for_database(Some(BOT_DATABASE_ID))
            .contains(&LibraryDataColumn::PlayMode)
    );
    assert!(
        layout
            .ordered_visible_for_database(Some(PAUSED_MATCHES_DATABASE_ID))
            .contains(&LibraryDataColumn::PlayMode)
    );
    assert_eq!(LibraryDataColumn::WhitePr.default_width(), 78);
    assert_eq!(LibraryDataColumn::BlackPr.default_width(), 78);
}

#[test]
fn smart_duplicate_selection_keeps_best_analyzed_annotated_copy() {
    let db = Uuid::new_v4();
    let mut unanalyzed = sample_match(Uuid::new_v4(), 1, db);
    unanalyzed.analysis_status = None;
    unanalyzed.tags.clear();
    unanalyzed.comment.clear();

    let mut analyzed = sample_match(Uuid::new_v4(), 2, db);
    analyzed.analysis_status = Some("completed".into());
    analyzed.tags = vec!["study".into()];

    let group = neondojo::duplicate_matches::DuplicateMatchGroup {
        kind: neondojo::duplicate_matches::DuplicateMatchKind::IdenticalFiles,
        match_count: 2,
        items: vec![unanalyzed, analyzed],
    };
    let unanalyzed_id = group.items[0].id;
    let analyzed_id = group.items[1].id;

    let mut sel = LibrarySelectionState::default();
    sel.set_many(&[sample_match(Uuid::new_v4(), 3, db)], true);
    sel.set_many(&group.items, true);
    assert_eq!(sel.select_duplicate_copies_smart(&[group]), 1);
    assert_eq!(sel.len(), 1);
    assert!(sel.contains(unanalyzed_id));
    assert!(!sel.contains(analyzed_id));
}

#[gpui_kit::test]
async fn keyboard_navigation_selection_inspector_and_both_player_links_work(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (window, workspace) = cx.update(|cx| {
        gpui_kit::init(cx);
        configure_app(LocalUiState::default(), false, cx);
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| LibraryWorkspace::new(window, cx))
        })
        .unwrap()
    });
    let emitted = std::sync::Arc::new(std::sync::Mutex::new(Vec::<WorkspaceEvent>::new()));
    let emitted_sub = emitted.clone();
    cx.update(|cx| {
        cx.subscribe(&workspace, move |_, event: &WorkspaceEvent, _| {
            emitted_sub.lock().unwrap().push(event.clone());
        })
        .detach();
    });

    let db_id = Uuid::new_v4();
    let white_pid = Uuid::new_v4();
    let black_pid = Uuid::new_v4();
    let mut m1 = sample_match(Uuid::new_v4(), 11, db_id);
    m1.white_player_id = Some(white_pid);
    m1.black_player_id = Some(black_pid);
    let mut m2 = sample_match(Uuid::new_v4(), 12, db_id);
    let m1_id = m1.id;
    let m2_id = m2.id;
    m2.white_net_luck = Some(1.25);
    m2.black_net_luck = Some(-1.25);

    cx.update_window(window, |_, window, cx| {
        workspace.update(cx, |ws, cx| {
            ws.seed_test_data(
                cx,
                vec![sample_database(db_id, "Club", false, false, 2)],
                vec![m1, m2],
            );
            // Keyboard nav: move down -> focus row 0, down -> row 1, Space -> select row 1
            ws.move_focus_row(1, cx);
            assert_eq!(ws.focused_row, Some(0));
            ws.move_focus_row(1, cx);
            assert_eq!(ws.focused_row, Some(1));
            ws.toggle_focused_row_selection(cx);
            assert!(ws.selection.contains(m2_id));
            // Toggle inspector on and render
            ws.toggle_inspector(cx);
            assert!(ws.inspector_open);
            // Enter opens focused match (m2)
            ws.open_focused_row(cx);
        });
        window.render_frame(cx);
        assert!(window.find("library-match-inspector").visible());

        // Clicking BOTH White and Black opens their exact player profiles
        window.click(
            SharedString::from(format!("library-row-player-white-{m1_id}")),
            cx,
        );
        window.click(
            SharedString::from(format!("library-row-player-black-{m1_id}")),
            cx,
        );
        window.render_frame(cx);

        // Cmd+A selects page; Esc clears selection
        workspace.update(cx, |ws, cx| {
            ws.select_current_page(cx);
            assert_eq!(ws.selection.len(), 2);
            ws.handle_escape(cx);
            assert!(ws.selection.is_empty());
        });
    })
    .unwrap();

    let events = emitted.lock().unwrap();
    assert!(events.iter().any(|e| matches!(
        e,
        WorkspaceEvent::OpenMatchInAnalysis { match_id, .. } if *match_id == m2_id
    )));
    assert!(events.iter().any(|e| matches!(
        e,
        WorkspaceEvent::OpenPlayer {
            selection: crate::workspaces::players::summary::PlayerSelection::Real(id),
            ..
        } if *id == white_pid
    )));
    assert!(events.iter().any(|e| matches!(
        e,
        WorkspaceEvent::OpenPlayer {
            selection: crate::workspaces::players::summary::PlayerSelection::Real(id),
            ..
        } if *id == black_pid
    )));
}

#[test]
fn restores_the_exact_occurrence_or_clears_the_anchor() {
    let mut m = sample_match(Uuid::new_v4(), 1, Uuid::new_v4());
    m.occurrence = Some(LibraryOccurrence {
        id: Uuid::new_v4(),
        game_no: 1,
        move_no: 1,
        database_name: "League".into(),
    });
    let mut second = super::state::clone_database_match(&m);
    second.occurrence.as_mut().unwrap().id = Uuid::new_v4();
    let first = super::state::clone_database_match(&m);
    let next = [second, first];
    let previous = [m];
    assert_eq!(
        super::state::restore_row(&previous, Some(0), &next),
        Some(1)
    );
    assert_eq!(
        super::state::restore_row(&previous, Some(0), &next[..1]),
        None
    );
    assert_eq!(super::state::restore_row(&previous, Some(0), &[]), None);
}

#[test]
fn smart_collections_round_trip_profile_relative_filters() {
    use neondojo::databases::{LibraryQuery, LibraryRefinements, ReviewState};
    let q = LibraryQuery {
        virtual_player_id: Some(Uuid::new_v4()),
        result: Some("player_won".into()),
        refinements: LibraryRefinements {
            recent_days: Some(30),
            min_plies: Some(3),
            engine: Some("neongammon".into()),
            review: Some(ReviewState::Revisit),
            loss_milli: Some(80),
        },
        ..Default::default()
    };
    let mut state = LibraryFilterState::from_library_query(&q);
    let actual =
        state.to_library_query(None, "created_at", super::state::SortDirection::Desc, 1, 50);
    assert_eq!(actual.refinements, q.refinements);
    assert_eq!(actual.virtual_player_id, q.virtual_player_id);
    assert_eq!(actual.result, q.result);
    assert!(state.has_active_filters());
    for id in ["scope", "recent", "depth", "engine", "loss", "review"] {
        assert!(state.remove_filter(id));
    }
    assert!(!state.has_active_filters());
}

#[gpui_kit::test]
async fn preset_changes_restore_custom_width_and_sort(cx: &mut gpui_kit::TestAppContext) {
    let (_window, ws) = cx.update(|cx| {
        gpui_kit::init(cx);
        configure_app(LocalUiState::default(), false, cx);
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| LibraryWorkspace::new(window, cx))
        })
        .unwrap()
    });
    ws.update(cx, |ws, cx| {
        let column = super::state::LibraryDataColumn::White;
        ws.columns.set_width(column.id(), column.min_width(), 256);
        ws.sort = "white".to_owned();
        ws.switch_layout("review", cx);
        assert!(
            ws.columns
                .is_visible(super::state::LibraryDataColumn::WhitePr)
        );
        assert_ne!(ws.columns.width_of(column), 256);
        ws.switch_layout("organize", cx);
        assert!(ws.columns.is_visible(super::state::LibraryDataColumn::Tags));
        ws.switch_layout("", cx);
        assert_eq!(ws.columns.width_of(column), 256);
        assert_eq!(ws.sort, "white");
    });
}

#[gpui_kit::test]
fn review_controls_include_hidden_selections_and_restore_the_sidebar(
    cx: &mut gpui_kit::TestAppContext,
) {
    let db = Uuid::new_v4();
    let (window, workspace) =
        open_library_for_batch_action(cx, vec![sample_database(db, "Club", false, false, 2)], db);
    let hidden = sample_match(Uuid::new_v4(), 2, db);
    let hidden_id = SharedString::from(format!("selected-{}", hidden.id));
    workspace.update(cx, |ws, cx| {
        ws.selection.set_many(&[hidden], true);
        ws.sync_match_rows(cx);
        cx.notify();
    });
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.click("library-sidebar-toggle", cx);
        window.render_frame(cx);
        assert!(workspace.read(cx).sidebar_collapsed);
        window.click("library-sidebar-toggle", cx);
        window.render_frame(cx);
        assert!(!workspace.read(cx).sidebar_collapsed);
        window.click("library-compare-selection", cx);
        window.render_frame(cx);
        assert!(window.find("library-deck-name").visible());
        assert_eq!(window.find(hidden_id.clone()).checked(), Some(true));
        window.click(hidden_id, cx);
        window.render_frame(cx);
        assert_eq!(workspace.read(cx).selection.len(), 1);
    })
    .unwrap();
}

#[gpui_kit::test]
fn narrow_inspector_respects_sort_custom_widths_and_expansion(cx: &mut gpui_kit::TestAppContext) {
    let (_window, ws) = cx.update(|cx| {
        gpui_kit::init(cx);
        configure_app(LocalUiState::default(), false, cx);
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| LibraryWorkspace::new(window, cx))
        })
        .unwrap()
    });
    ws.update(cx, |ws, _| {
        use LibraryDataColumn::*;
        ws.center_width = 860;
        ws.inspector_open = true;
        ws.sort = CreatedAt.id().into();
        let cols = ws.displayed_columns();
        assert!(cols.contains(&CreatedAt) && cols.contains(&AnalysisStatus));
        assert!(!cols.contains(&PlayedAt) && !cols.contains(&Tags));
        ws.columns.set_width(Tags.id(), Tags.min_width(), 200);
        ws.sort = PositionCount.id().into();
        let cols = ws.displayed_columns();
        assert!(cols.contains(&Tags) && cols.contains(&PositionCount));
        ws.expand_columns = true;
        assert_eq!(ws.displayed_columns(), LibraryDataColumn::DEFAULT_VISIBLE);
    });
}

/// These actions disable no control, so their error is the only sign that they failed.
#[gpui_kit::test]
async fn interrupted_library_actions_show_an_error(cx: &mut gpui_kit::TestAppContext) {
    let (window, workspace) = cx.update(|cx| {
        gpui_kit::init(cx);
        crate::configure_app(Default::default(), false, cx);
        let opened = gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| LibraryWorkspace::new(window, cx))
        })
        .unwrap();
        let facade = crate::app_context::connect_interrupted_test_backend(cx);
        opened.1.update(cx, |ws, _| ws.facade = Some(facade));
        opened
    });
    cx.run_until_parked();
    let message = I18n::t(Locale::En, "app", "error.taskInterrupted");
    type Action = fn(&mut LibraryWorkspace, &mut gpui_kit::Context<LibraryWorkspace>);
    let actions: [(&str, Action); 3] = [
        ("review state", |ws, cx| {
            let target = neondojo::databases::MatchEditTarget {
                id: Uuid::new_v4(),
                version: 1,
                annotation_version: 1,
            };
            ws.set_review_state(vec![target], neondojo::databases::ReviewState::Reviewed, cx);
        }),
        ("delete filter", |ws, cx| {
            ws.delete_saved_filter(Uuid::new_v4(), 1, cx);
        }),
        ("cancel jobs", |ws, cx| {
            ws.cancel_bulk_jobs(vec![Uuid::new_v4()], cx);
        }),
    ];
    for (name, action) in actions {
        workspace.update(cx, |ws, cx| {
            ws.action_notice = None;
            action(ws, cx);
        });
        cx.run_until_parked();
        workspace.read_with(cx, |ws, _| {
            assert_eq!(ws.action_notice.as_deref(), Some(message), "{name}");
        });
    }

    workspace.update(cx, |ws, cx| {
        ws.load_error = None;
        ws.analyze_unanalyzed_in_database(None, cx);
    });
    cx.run_until_parked();
    workspace.read_with(cx, |ws, _| {
        assert_eq!(ws.load_error.as_deref(), Some(message));
    });

    // Cancelling the preparation of a batch stays silent; an interruption does not.
    for cancelled in [true, false] {
        cx.update_window(window, |_, window, cx| {
            workspace.update(cx, |ws, cx| {
                ws.load_error = None;
                ws.start_bulk_analysis(vec![Uuid::new_v4()], cx);
                ws.flush_pending_window_actions(window, cx);
                assert!(ws.bulk_preparation.is_some());
                if cancelled {
                    ws.bulk_preparation = None;
                    ws.preparation_progress = None;
                }
            });
        })
        .unwrap();
        cx.run_until_parked();
        workspace.read_with(cx, |ws, _| {
            assert!(ws.bulk_preparation.is_none() && ws.preparation_progress.is_none());
            assert_eq!(
                ws.load_error.as_deref(),
                (!cancelled).then_some(message),
                "cancelled: {cancelled}"
            );
        });
    }
}
