use super::{
    CUBE_NOTE, NOTE,
    recovery::{enter_note, note_field, save_note},
};
use anyhow::{Result, ensure};
use gpui_kit::{App, Window, test::TestWindowExt};
use neondojo::decision_library::DecisionLibrary;
use neondojo_desktop::decision_review::{BackupReviewTo, RestoreReviewFrom, Storage};
use std::{
    ffi::OsString,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

const NAME: &str = "WC2014 final";
const DATE: &str = "2014-08-03";
const EVENT: &str = "World Championship";

pub(super) fn fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../backend/tests/fixtures/WC2014.xg")
}

enum Phase {
    Edit(Option<PathBuf>),
    Reopen,
    Restore(PathBuf),
}

pub(super) struct Plan {
    phase: Phase,
    sqlite: bool,
}

impl Plan {
    pub(super) fn new(args: &[OsString], sqlite: bool) -> Result<Self> {
        let archive = args.get(2).map(PathBuf::from);
        let phase = match args[0].to_str() {
            Some("metadata-edit") if args.len() <= 3 => Phase::Edit(archive),
            Some("metadata-reopen") if args.len() == 2 => Phase::Reopen,
            Some("metadata-restore") if args.len() == 3 && sqlite => {
                Phase::Restore(archive.unwrap())
            }
            _ => anyhow::bail!(
                "Usage: decision_review_smoke metadata-edit|metadata-reopen|metadata-restore STORAGE [SQLITE_ARCHIVE]"
            ),
        };
        Ok(Self { phase, sqlite })
    }

    pub(super) fn importing(&self) -> bool {
        matches!(self.phase, Phase::Edit(_))
    }

    pub(super) fn advance(&self, stage: &mut u8, window: &mut Window, cx: &mut App) -> bool {
        match &self.phase {
            Phase::Edit(archive) => self.edit(archive, stage, window, cx),
            Phase::Reopen => self.verify(stage, window, cx),
            Phase::Restore(archive) => {
                if *stage == 0 && enabled(window, "review-restore") {
                    window.dispatch_action(Box::new(RestoreReviewFrom(archive.clone())), cx);
                    *stage = 1;
                } else if status(window, "Library restored") {
                    return self.verify(stage, window, cx);
                }
                false
            }
        }
    }

    fn edit(
        &self,
        archive: &Option<PathBuf>,
        stage: &mut u8,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        if *stage < 8 && !enabled(window, "review-reload") {
            return false;
        }
        match *stage {
            0 => enter_note(window, cx, NOTE),
            1 if !save_note(window, cx, NOTE) => return false,
            1 => {}
            2 if self.sqlite => window.click("review-save-position", cx),
            2 => {}
            3 => window.click("nextCube", cx),
            4 => enter_note(window, cx, CUBE_NOTE),
            5 if !save_note(window, cx, CUBE_NOTE) => return false,
            5 => {}
            6 if self.sqlite => window.click("review-save-position", cx),
            6 => {}
            7 => window.click("review-edit-match", cx),
            8 if enabled(window, "review-meta-save") => {
                assert_eq!(window.find("review-meta-name").value(), Some("WC2014.xg"));
                replace(window, cx, "review-meta-name", NAME);
                replace(window, cx, "review-meta-date", "2014-02-30");
                replace(window, cx, "review-meta-event", EVENT);
                window.click("review-meta-save", cx);
            }
            9 if window.try_find("review-meta-error").is_some() => {
                replace(window, cx, "review-meta-date", DATE);
                window.click("review-meta-save", cx);
            }
            10 if enabled(window, "review-reload")
                && window.try_find("review-meta-save").is_none() =>
            {
                window.click("review-library", cx);
            }
            11 if enabled(window, "library-search")
                && window.try_find("library-match-0").is_some() =>
            {
                assert_eq!(window.find("library-match-0").label(), Some(NAME));
                if let Some(path) = archive {
                    window.dispatch_action(Box::new(BackupReviewTo(path.clone())), cx);
                } else {
                    return true;
                }
            }
            12 => return status(window, "Backup saved"),
            _ => return false,
        }
        *stage += 1;
        false
    }

    fn verify(&self, stage: &mut u8, window: &mut Window, cx: &mut App) -> bool {
        match *stage {
            0 | 1 if enabled(window, "review-reload") => {
                self.check_decision(window, true);
                window.click("review-edit-match", cx);
                *stage = 2;
                return false;
            }
            2 if enabled(window, "review-meta-save") => {
                assert_eq!(window.find("review-meta-name").value(), Some(NAME));
                assert_eq!(window.find("review-meta-date").value(), Some(DATE));
                assert_eq!(window.find("review-meta-event").value(), Some(EVENT));
                window.click("review-meta-cancel", cx);
            }
            3 if enabled(window, "review-reload")
                && window.try_find("review-meta-save").is_none() =>
            {
                window.click("first", cx);
            }
            4 if enabled(window, "review-reload") => {
                self.check_decision(window, false);
                return true;
            }
            _ => return false,
        }
        *stage += 1;
        false
    }

    fn check_decision(&self, window: &Window, cube: bool) {
        let (ids, analysis, note) = if cube {
            (
                "GNUbg   4NvBAWBjnikBMA:cAlgAQAAAAAE",
                "Imported analysis · Source decision 9",
                CUBE_NOTE,
            )
        } else {
            (
                "GNUbg   4HPwATDgc/ABMA:cAlrAQAAAAAE",
                "Imported analysis · Source decision 1",
                NOTE,
            )
        };
        assert_eq!(window.find("review-gnubg").label(), Some(ids));
        assert!(
            window
                .find("review-imported-analysis")
                .label()
                .unwrap()
                .starts_with(analysis)
        );
        assert_eq!(note_field(window).1, note);
        if self.sqlite {
            assert_eq!(
                window.find("review-save-position").label(),
                Some("Remove saved position")
            );
        }
    }
}

fn enabled(window: &Window, id: &'static str) -> bool {
    window
        .try_find(id)
        .is_some_and(|element| element.disabled() != Some(true))
}

fn status(window: &Window, text: &str) -> bool {
    window
        .try_find("review-recovery-status")
        .is_some_and(|element| element.label() == Some(text))
}

fn replace(window: &mut Window, cx: &mut App, id: &'static str, text: &str) {
    window.click(id, cx);
    window.press("cmd-a", cx);
    window.press("backspace", cx);
    window.input(text, cx);
}

pub(super) fn bench(storage: Storage, folder: PathBuf) -> Result<()> {
    let mut files = std::fs::read_dir(folder)?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<std::io::Result<Vec<_>>>()?;
    files.retain(|path| {
        path.extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("xg"))
    });
    files.sort();
    ensure!(!files.is_empty(), "Supply a folder of distinct XG matches");
    let count = files.len();
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()?
        .block_on(async {
            let db = Arc::new(match storage {
                Storage::Sqlite(path) => DecisionLibrary::sqlite(path).await?,
                Storage::Postgres => {
                    DecisionLibrary::postgres(&std::env::var("DATABASE_URL")?).await?
                }
            });
            let (id, _) = db.import_file(fixture()).await?;
            let mut details = db.match_details(id).await?;
            details.tournament = Some(EVENT.into());
            details.played_on = chrono::NaiveDate::from_ymd_opt(2014, 8, 3);
            details = db.update_match_details(id, details).await?;
            let import = tokio::spawn({
                let db = db.clone();
                async move {
                    let start = Instant::now();
                    for path in files {
                        ensure!(
                            !db.import_file(path).await?.1,
                            "Import fixture was a duplicate"
                        );
                    }
                    Ok::<_, anyhow::Error>(start.elapsed().as_micros())
                }
            });
            let mut samples = Vec::new();
            for index in 0..40 {
                tokio::time::sleep(Duration::from_millis(12)).await;
                ensure!(
                    !import.is_finished(),
                    "Folder import finished before the save samples"
                );
                details.display_name = format!("WC2014 edited title {index:02}");
                let start = Instant::now();
                details = db.update_match_details(id, details).await?;
                samples.push(start.elapsed().as_micros());
            }
            ensure!(
                !import.is_finished(),
                "The final save must finish during folder import"
            );
            let import_us = import.await??;
            ensure!(
                db.match_details(id).await? == details,
                "Final details did not commit"
            );
            println!(
                "{}",
                serde_json::json!({"imported": count, "import_us": import_us, "save_us": samples})
            );
            Ok(())
        })
}
