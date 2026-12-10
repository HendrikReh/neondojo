//! Finder may deliver files before the window or its library is ready.
use crate::{
    app_context::DesktopAppContext,
    shell::{AppShell, WorkspaceId},
    workspaces::study::common::StudyTab,
};
use gpui_kit::{AnyWindowHandle, Context, Global, WeakEntity, Window};
use std::path::PathBuf;

#[derive(Default)]
pub(crate) struct DeckDocuments {
    pub paths: Vec<PathBuf>,
    pub window: Option<(AnyWindowHandle, WeakEntity<AppShell>)>,
}
impl Global for DeckDocuments {}

pub(crate) fn paths(urls: Vec<String>) -> Vec<PathBuf> {
    urls.into_iter()
        .filter_map(|s| url::Url::parse(&s).ok()?.to_file_path().ok())
        .filter(|p| {
            p.extension().and_then(|e| e.to_str()).is_some_and(|ext| {
                ["ndeck", "apkg", "colpkg"]
                    .iter()
                    .any(|e| ext.eq_ignore_ascii_case(e))
            })
        })
        .collect()
}

pub(crate) fn open_pending(shell: &mut AppShell, window: &mut Window, cx: &mut Context<AppShell>) {
    if shell.is_awaiting_startup_profile()
        || !cx
            .try_global::<DeckDocuments>()
            .is_some_and(|d| !d.paths.is_empty())
        || !cx
            .try_global::<DesktopAppContext>()
            .is_some_and(|app| app.connection.is_connected())
    {
        return;
    }
    shell.select_workspace(WorkspaceId::Study, window, cx);
    if let Some(study) = shell.study_workspace() {
        study.update(cx, |ws, cx| {
            ws.select_tab(StudyTab::Flashcards, window, cx);
            ws.import_pending_documents(cx);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn finder_opens_local_deck_urls_with_escaped_names() {
        let urls = [
            "file:///tmp/Study%20Plan.NDECK",
            "file:///tmp/Study.apkg",
            "file:///tmp/Study.colpkg",
            "https://example.com/Study.ndeck",
            "file:///tmp/library.sqlite3",
        ];
        assert_eq!(
            paths(urls.into_iter().map(str::to_owned).collect()),
            [
                "/tmp/Study Plan.NDECK",
                "/tmp/Study.apkg",
                "/tmp/Study.colpkg"
            ]
            .map(PathBuf::from)
        );
    }
}
