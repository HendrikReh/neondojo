//! Study overview, reports, AI match assessments, recurring mistakes,
//! FSRS flashcards, decks, topics, practice rounds, transfer practice,
//! Anki local-disk transfers/sync, and in-process `WKURLSchemeHandler`
//! Anki card face & media lookups.

use super::{BackendFacade, FacadeFuture};
use crate::{
    configuration::ConfigurationLocale,
    learning::{
        self, AddCards, AddCardsResult, AddDeckCards, AddDeckCardsResult, AnkiCardFaceParts,
        AnkiConnectStatus, AnkiImportReport, AnkiMediaBlob, AnkiReimportPolicy,
        AnkiSyncHistoryEntry, AttemptedCard, AutoSyncSettings, CardAnswer, CardAttemptRequest,
        CardBrowseItem, CardPage, CardQuery, CardSuggestions, CardTags, CardTopic, CreateDeck,
        Deck, DeleteCards, DuplicatePage, DuplicateQuery, EditCardTags, ExportQuery,
        ImportedAnkiDeck, LearningPreferences, LearningSummary, LinkedAnkiDeck, MoveCards,
        MoveCardsResult, NextCard, PipAnswer, PipResult, PracticeRound, RemoveCards, RenameDeck,
        ResolveDuplicate, RevealedCard, ReviewCard, ReviewResult, RoundAdvance, RoundAnswer,
        SaveCardTopic, SaveSuggestions, ScoreAnswer, ScorePractice, SuggestionQuery, SyncAction,
        SyncActionRequest, SyncAttemptResult, SyncResult, TransferRequest, TransferSummary,
    },
    match_assessment::{self, AssessmentState},
    model::MatchSummary,
    play::{PlayHistorySnapshots, PlaySession},
    practice::evaluation::PracticeEvaluation,
    recurring_mistakes::{
        self, MistakeAnswer, MistakeAttempt, MistakeAttemptRequest, MistakePractice,
        MistakePracticeHistory, MistakePracticeRequest, MistakeReference, Mistakes, MistakesQuery,
    },
    study::{self, ReportQuery, StudyReportPage},
};
use std::{
    future::Future,
    path::{Path, PathBuf},
    pin::Pin,
};
use uuid::Uuid;

impl BackendFacade {
    // ── Study Overview, Reports, Assessments & Recurring Mistakes ────────────

    pub fn study_overview(&self) -> FacadeFuture<'_, LearningSummary> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            learning::learning_summary_service(&self.state).await
        })
    }

    pub fn list_study_reports(&self, query: ReportQuery) -> FacadeFuture<'_, StudyReportPage> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            study::list_reports_service(&self.state, query).await
        })
    }

    pub fn get_study_report(&self, report_id: Uuid) -> FacadeFuture<'_, PlaySession> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            study::get_report_service(&self.state, report_id).await
        })
    }

    pub fn study_report_history(
        &self,
        report_id: Uuid,
        version: i64,
    ) -> FacadeFuture<'_, PlayHistorySnapshots> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            study::report_history_service(&self.state, report_id, version).await
        })
    }

    pub fn get_match_assessment(
        &self,
        report_id: Uuid,
        language: ConfigurationLocale,
    ) -> FacadeFuture<'_, AssessmentState> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            match_assessment::get_assessment_service(&self.state, report_id, language).await
        })
    }

    pub fn start_match_assessment(
        &self,
        report_id: Uuid,
        language: ConfigurationLocale,
        report_version: i64,
        prompt_id: Uuid,
    ) -> FacadeFuture<'_, AssessmentState> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            match_assessment::start_assessment_service(
                &self.state,
                report_id,
                language,
                report_version,
                prompt_id,
            )
            .await
        })
    }

    pub fn list_recurring_mistakes(&self, query: MistakesQuery) -> FacadeFuture<'_, Mistakes> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            recurring_mistakes::list_mistakes_service(&self.state, query).await
        })
    }

    pub fn practice_recurring_mistake(
        &self,
        request: MistakePracticeRequest,
    ) -> FacadeFuture<'_, MistakePractice> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            recurring_mistakes::practice_mistakes_service(&self.state, request).await
        })
    }

    pub fn reveal_recurring_mistake<'a>(
        &'a self,
        reference: &'a MistakeReference,
    ) -> FacadeFuture<'a, MistakeAnswer> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            recurring_mistakes::reveal_mistake_service(&self.state, reference).await
        })
    }

    pub fn attempt_recurring_mistake(
        &self,
        request: MistakeAttemptRequest,
    ) -> FacadeFuture<'_, MistakeAttempt> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            recurring_mistakes::attempt_mistake_service(&self.state, request).await
        })
    }

    pub fn list_mistake_practice_history(&self) -> FacadeFuture<'_, MistakePracticeHistory> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            recurring_mistakes::list_history_service(&self.state).await
        })
    }

    pub fn list_unanalyzed_matches<'a>(
        &'a self,
        player: &'a str,
        database_id: Option<Uuid>,
        independent_only: bool,
        limit: Option<i64>,
    ) -> FacadeFuture<'a, Vec<MatchSummary>> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            recurring_mistakes::list_unanalyzed_matches_service(
                &self.state,
                player,
                database_id,
                independent_only,
                limit,
            )
            .await
        })
    }

    // ── Learning Preferences, Decks, Cards, Topics & Duplicates ──────────────

    pub fn get_learning_preferences(&self) -> FacadeFuture<'_, LearningPreferences> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            learning::read_preferences(&self.state).await
        })
    }

    pub fn update_learning_preferences(
        &self,
        preferences: LearningPreferences,
    ) -> FacadeFuture<'_, LearningPreferences> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            learning::write_preferences(&self.state, preferences).await
        })
    }

    pub fn list_decks(&self) -> FacadeFuture<'_, Vec<Deck>> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            learning::list_decks_service(&self.state).await
        })
    }

    pub fn create_deck(&self, name: String) -> FacadeFuture<'_, Deck> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            learning::create_deck_service(&self.state, CreateDeck { name }).await
        })
    }

    pub fn update_deck(
        &self,
        deck_id: Uuid,
        name: String,
        expected_version: i64,
    ) -> FacadeFuture<'_, Deck> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            learning::rename_deck_service(
                &self.state,
                deck_id,
                RenameDeck {
                    name,
                    expected_version,
                },
            )
            .await
        })
    }

    pub fn delete_deck(&self, deck_id: Uuid, expected_version: i64) -> FacadeFuture<'_, ()> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            learning::delete_deck_service(&self.state, deck_id, expected_version).await
        })
    }

    pub fn search_cards(
        &self,
        deck_id: Option<Uuid>,
        query: CardQuery,
    ) -> FacadeFuture<'_, CardPage> {
        self.search_cards_sorted(deck_id, query, None)
    }

    pub fn search_cards_sorted(
        &self,
        deck_id: Option<Uuid>,
        query: CardQuery,
        sort: Option<(learning::CardTableSort, bool)>,
    ) -> FacadeFuture<'_, CardPage> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            learning::search_cards_service(&self.state, deck_id, query, sort).await
        })
    }

    /// Fetch a numbered page without scanning the collection for a count.
    /// The total is the offset plus returned rows and one if another row exists.
    pub fn card_window(
        &self,
        query: CardQuery,
        sort: Option<(learning::CardTableSort, bool)>,
    ) -> FacadeFuture<'_, CardPage> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            Ok(learning::search_window(&self.state, query, sort).await?)
        })
    }

    pub fn count_cards(&self, query: CardQuery) -> FacadeFuture<'_, i64> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            Ok(learning::search_count(&self.state, query).await?)
        })
    }

    pub fn decision_history(
        &self,
        position: crate::model::Position,
        kind: String,
    ) -> FacadeFuture<'_, Option<learning::DecisionHistory>> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            learning::decision_history(self.state.library(), position, kind)
                .await
                .map_err(Into::into)
        })
    }

    pub fn get_card(&self, card_id: Uuid) -> FacadeFuture<'_, CardBrowseItem> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            learning::get_card_service(&self.state, card_id).await
        })
    }

    pub fn preview_card(&self, card_id: Uuid) -> FacadeFuture<'_, CardAnswer> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            learning::preview_card_service(&self.state, card_id).await
        })
    }

    pub fn add_cards(&self, deck_id: Uuid, request: AddCards) -> FacadeFuture<'_, AddCardsResult> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            learning::add_cards_to_deck_service(&self.state, deck_id, request).await
        })
    }

    pub fn suggest_cards(
        &self,
        deck_id: Uuid,
        query: SuggestionQuery,
    ) -> FacadeFuture<'_, CardSuggestions> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            learning::preview_suggestions_service(&self.state, deck_id, query).await
        })
    }

    pub fn save_suggested_cards(
        &self,
        deck_id: Uuid,
        request: SaveSuggestions,
    ) -> FacadeFuture<'_, AddCardsResult> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            learning::save_suggestions_service(&self.state, deck_id, request).await
        })
    }

    pub fn add_deck_cards(
        &self,
        deck_id: Uuid,
        request: AddDeckCards,
    ) -> FacadeFuture<'_, AddDeckCardsResult> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            learning::add_deck_cards_service(&self.state, deck_id, request).await
        })
    }

    pub fn move_cards(
        &self,
        source_deck_id: Uuid,
        request: MoveCards,
    ) -> FacadeFuture<'_, MoveCardsResult> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            learning::move_cards_service(&self.state, source_deck_id, request).await
        })
    }

    pub fn remove_deck_cards(&self, deck_id: Uuid, request: RemoveCards) -> FacadeFuture<'_, ()> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            learning::remove_cards_service(&self.state, deck_id, request).await
        })
    }

    pub fn delete_cards(&self, request: DeleteCards) -> FacadeFuture<'_, ()> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            learning::delete_cards_service(&self.state, request).await
        })
    }

    pub fn suggest_card_tags(&self) -> FacadeFuture<'_, Vec<String>> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            learning::suggest_tags_service(&self.state).await
        })
    }

    pub fn update_card_tags(&self, request: EditCardTags) -> FacadeFuture<'_, Vec<CardTags>> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            learning::edit_tags_service(&self.state, request).await
        })
    }

    pub fn list_card_topics(&self) -> FacadeFuture<'_, Vec<CardTopic>> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            learning::list_topics_service(&self.state).await
        })
    }

    pub fn save_card_topic(&self, request: SaveCardTopic) -> FacadeFuture<'_, CardTopic> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            learning::save_topic_service(&self.state, request).await
        })
    }

    pub fn delete_card_topic(&self, topic_id: Uuid) -> FacadeFuture<'_, ()> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            learning::delete_topic_service(&self.state, topic_id).await
        })
    }

    pub fn list_duplicate_cards(&self, query: DuplicateQuery) -> FacadeFuture<'_, DuplicatePage> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            learning::list_duplicates_service(&self.state, query).await
        })
    }

    pub fn merge_duplicate_cards(&self, request: ResolveDuplicate) -> FacadeFuture<'_, ()> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            learning::resolve_duplicate_service(&self.state, request).await
        })
    }

    // ── FSRS Queue, Practice Rounds, Exercises & Transfer Practice ───────────

    pub fn next_fsrs_card(&self, deck_id: Uuid) -> FacadeFuture<'_, NextCard> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            learning::next_card_service(&self.state, deck_id).await
        })
    }

    pub fn reveal_fsrs_card(
        &self,
        card_id: Uuid,
        expected_version: i64,
    ) -> FacadeFuture<'_, RevealedCard> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            learning::reveal_card_service(&self.state, card_id, expected_version).await
        })
    }

    pub fn submit_fsrs_attempt(
        &self,
        card_id: Uuid,
        request: CardAttemptRequest,
    ) -> FacadeFuture<'_, AttemptedCard> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            learning::submit_card_attempt_service(&self.state, card_id, request).await
        })
    }

    pub fn grade_with_undo(
        &self,
        card: Uuid,
        review: ReviewCard,
    ) -> FacadeFuture<'_, (ReviewResult, Option<learning::RatingUndo>)> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            Ok(learning::rate_with_undo(self.state.library(), card, review).await?)
        })
    }

    pub fn undo_rating(&self, receipt: learning::RatingUndo) -> FacadeFuture<'_, ()> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            Ok(learning::undo_rating(self.state.library(), receipt).await?)
        })
    }

    pub fn submit_fsrs_grade(
        &self,
        card_id: Uuid,
        request: ReviewCard,
    ) -> FacadeFuture<'_, ReviewResult> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            learning::review_card_service(&self.state, card_id, request).await
        })
    }

    pub fn practice_mixed(&self) -> FacadeFuture<'_, PracticeRound> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            Ok(learning::start_mixed(self.state.library()).await?)
        })
    }

    pub fn practice_cards(&self, cards: Vec<Uuid>) -> FacadeFuture<'_, PracticeRound> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            Ok(learning::start_cards(self.state.library(), cards).await?)
        })
    }

    pub fn start_practice_round(&self, query: CardQuery) -> FacadeFuture<'_, PracticeRound> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            learning::start_round_service(&self.state, query).await
        })
    }

    pub fn get_practice_round(&self, round_id: Uuid) -> FacadeFuture<'_, PracticeRound> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            learning::read_round_service(&self.state, round_id).await
        })
    }

    pub fn submit_practice_round_item(
        &self,
        round_id: Uuid,
        answer: RoundAnswer,
    ) -> FacadeFuture<'_, PracticeRound> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            learning::answer_round_service(&self.state, round_id, answer).await
        })
    }

    pub fn advance_practice_round(
        &self,
        round_id: Uuid,
        advance: RoundAdvance,
    ) -> FacadeFuture<'_, PracticeRound> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            learning::advance_round_service(&self.state, round_id, advance).await
        })
    }

    pub fn mark_practice_round(
        &self,
        round_id: Uuid,
        mark: RoundAdvance,
    ) -> FacadeFuture<'_, PracticeRound> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            learning::mark_round_service(&self.state, round_id, mark).await
        })
    }

    pub fn retry_practice_round(
        &self,
        round_id: Uuid,
        version: i64,
    ) -> FacadeFuture<'_, PracticeRound> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            learning::retry_round_service(&self.state, round_id, version).await
        })
    }

    pub fn check_card_pips(&self, answer: PipAnswer) -> FacadeFuture<'_, PipResult> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            learning::check_pips_service(&self.state, answer).await
        })
    }

    pub fn start_score_variants(&self, card_id: Uuid) -> FacadeFuture<'_, ScorePractice> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            learning::score_questions_service(&self.state, card_id).await
        })
    }

    pub fn score_practice_variants(
        &self,
        card_id: Uuid,
        answer: ScoreAnswer,
    ) -> FacadeFuture<'_, PracticeEvaluation> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            learning::score_answer_service(&self.state, card_id, answer).await
        })
    }

    pub fn transfer_practice_history(&self) -> FacadeFuture<'_, Vec<TransferSummary>> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            learning::transfer_history_service(&self.state).await
        })
    }

    pub fn start_transfer_practice(
        &self,
        request: TransferRequest,
    ) -> FacadeFuture<'_, PracticeRound> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            learning::start_transfer_service(&self.state, request).await
        })
    }

    // ── Anki Local-Disk Transfers, Sync & WKURLSchemeHandler Lookups ─────────

    pub fn export_deck_ndeck_to_path<'a>(
        &'a self,
        deck_id: Uuid,
        with_progress: bool,
        destination: &'a Path,
    ) -> FacadeFuture<'a, PathBuf> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            learning::ndeck::export(&self.state, deck_id, with_progress, false, destination).await
        })
    }

    /// Include all media from the selected cards' source packages, including
    /// assets chosen dynamically by a template shared across several decks.
    pub fn export_deck_ndeck_with_source_media_to_path<'a>(
        &'a self,
        deck_id: Uuid,
        with_progress: bool,
        destination: &'a Path,
    ) -> FacadeFuture<'a, PathBuf> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            learning::ndeck::export(&self.state, deck_id, with_progress, true, destination).await
        })
    }

    pub fn import_ndeck_from_path<'a>(
        &'a self,
        path: &'a Path,
        with_progress: bool,
    ) -> FacadeFuture<'a, Uuid> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            learning::ndeck::import(&self.state, path, with_progress).await
        })
    }

    pub fn export_deck_apkg_to_path<'a>(
        &'a self,
        deck_id: Uuid,
        locale: Option<ConfigurationLocale>,
        destination: &'a Path,
    ) -> FacadeFuture<'a, PathBuf> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            learning::export_deck_apkg_to_path_service(
                &self.state,
                deck_id,
                locale,
                destination,
                false,
            )
            .await
        })
    }

    pub fn export_anki_compatible_copy_to_path<'a>(
        &'a self,
        deck_id: Uuid,
        locale: Option<ConfigurationLocale>,
        destination: &'a Path,
    ) -> FacadeFuture<'a, PathBuf> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            learning::export_deck_apkg_to_path_service(
                &self.state,
                deck_id,
                locale,
                destination,
                true,
            )
            .await
        })
    }

    pub fn import_deck_apkg_from_path<'a>(
        &'a self,
        deck_id: Uuid,
        path: &'a Path,
    ) -> FacadeFuture<'a, AddCardsResult> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            learning::import_deck_apkg_from_path(&self.state, deck_id, path).await
        })
    }

    pub fn import_anki_package_from_path<'a>(
        &'a self,
        path: &'a Path,
    ) -> FacadeFuture<'a, Vec<ImportedAnkiDeck>> {
        self.import_anki_package_with_progress(path, false)
    }

    /// Opt in to importing the package's original scheduling and review history.
    pub fn import_anki_package_with_progress<'a>(
        &'a self,
        path: &'a Path,
        with_progress: bool,
    ) -> FacadeFuture<'a, Vec<ImportedAnkiDeck>> {
        Box::pin(async move {
            Ok(self
                .import_anki_package_report(path, with_progress)
                .await?
                .decks)
        })
    }

    pub fn import_anki_package_report<'a>(
        &'a self,
        path: &'a Path,
        with_progress: bool,
    ) -> FacadeFuture<'a, AnkiImportReport> {
        self.import_anki_package_with_policy(path, with_progress, AnkiReimportPolicy::Update)
    }

    /// Merge a package into the selected library using the requested GUID conflict rule.
    /// Parses once. Confirmation consumes this exact package even if the file changes.
    pub fn preview_anki_package<'a>(
        &'a self,
        path: &'a Path,
        with_progress: bool,
    ) -> FacadeFuture<'a, learning::AnkiPackagePreview> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            learning::anki_flashcards::preview_package(&self.state, path, with_progress).await
        })
    }

    pub fn import_anki_preview(
        &self,
        preview: learning::AnkiPackagePreview,
        policy: AnkiReimportPolicy,
    ) -> FacadeFuture<'_, AnkiImportReport> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            learning::anki_flashcards::save_preview(&self.state, preview, policy).await
        })
    }

    pub fn import_anki_package_with_policy<'a>(
        &'a self,
        path: &'a Path,
        with_progress: bool,
        policy: AnkiReimportPolicy,
    ) -> FacadeFuture<'a, AnkiImportReport> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            learning::import_anki_package_from_path(&self.state, path, with_progress, policy).await
        })
    }

    /// Probes the local AnkiConnect instance without touching the database.
    pub fn anki_connect_status(
        &self,
    ) -> Pin<Box<dyn Future<Output = AnkiConnectStatus> + Send + '_>> {
        Box::pin(async move { learning::probe_connect_status(&self.state).await })
    }

    pub fn send_deck_to_anki(
        &self,
        deck_id: Uuid,
        locale: Option<ConfigurationLocale>,
    ) -> FacadeFuture<'_, ()> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            learning::send_deck_to_anki_service(&self.state, deck_id, ExportQuery { locale }).await
        })
    }

    pub fn sync_deck_with_anki(&self, deck_id: Uuid) -> FacadeFuture<'_, SyncResult> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            learning::sync_deck_with_anki_service(&self.state, deck_id).await
        })
    }

    pub fn anki_sync_overview(&self) -> FacadeFuture<'_, Vec<LinkedAnkiDeck>> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            learning::anki_sync_overview_service(&self.state).await
        })
    }

    pub fn anki_sync_history(&self, deck_id: Uuid) -> FacadeFuture<'_, Vec<AnkiSyncHistoryEntry>> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            learning::anki_sync_history_service(&self.state, deck_id).await
        })
    }

    pub fn get_anki_auto_sync(&self, deck_id: Uuid) -> FacadeFuture<'_, AutoSyncSettings> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            learning::get_anki_auto_sync_service(&self.state, deck_id).await
        })
    }

    pub fn update_anki_auto_sync(
        &self,
        deck_id: Uuid,
        enabled: bool,
    ) -> FacadeFuture<'_, AutoSyncSettings> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            learning::set_anki_auto_sync_service(&self.state, deck_id, enabled).await
        })
    }

    pub fn anki_auto_sync_action(
        &self,
        deck_id: Uuid,
        request: SyncActionRequest,
    ) -> FacadeFuture<'_, Option<SyncAttemptResult>> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            learning::anki_auto_sync_act_service(&self.state, deck_id, request).await
        })
    }

    pub fn retry_anki_sync_error(
        &self,
        deck_id: Uuid,
        retry_of: Option<Uuid>,
        include_result: bool,
    ) -> FacadeFuture<'_, Option<SyncAttemptResult>> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            let request = match retry_of {
                Some(entry_id) => SyncActionRequest {
                    action: SyncAction::SyncNow,
                    retry_of: Some(entry_id),
                    include_result: false,
                },
                None => SyncActionRequest {
                    action: SyncAction::RetryOpenErrors,
                    retry_of: None,
                    include_result,
                },
            };
            learning::anki_auto_sync_act_service(&self.state, deck_id, request).await
        })
    }

    /// Loads the template fields and package identity for an imported Anki card side.
    pub fn get_anki_card_face_parts(
        &self,
        card_id: Uuid,
        side: learning::Side,
    ) -> FacadeFuture<'_, AnkiCardFaceParts> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            learning::load_card_face_parts(&self.state, card_id, side).await
        })
    }

    /// Returns the HTML document with HTTP media URLs for this card side.
    pub fn get_anki_card_face_html<'a>(
        &'a self,
        card_id: Uuid,
        side: &'a str,
    ) -> FacadeFuture<'a, String> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            let side = learning::Side::parse(side).ok_or_else(|| {
                crate::domain_error::DomainError::invalid(
                    "Card face side must be 'front' or 'back'",
                )
            })?;
            Ok(learning::load_card_face_parts(&self.state, card_id, side)
                .await?
                .http_document())
        })
    }

    /// Returns the stored media MIME type and bytes for an imported Anki package fingerprint
    /// (64-character hex string in `anki_media.package`) and asset `name`, for in-process
    /// `WKURLSchemeHandler` media serving without loopback HTTP.
    pub fn get_anki_media_blob<'a>(
        &'a self,
        package: &'a str,
        name: &'a str,
    ) -> FacadeFuture<'a, AnkiMediaBlob> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            learning::load_media_blob(&self.state, package, name).await
        })
    }
}
