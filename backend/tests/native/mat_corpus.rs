//! Library MAT/TXT imports with a missing GNUbg executable and optional local corpus checks.
use neondojo::import::{mat::normalize_mat, parse_sgf};
use std::path::{Path, PathBuf};

#[tokio::test]
async fn imports_mat_and_txt_on_a_library_without_gnubg() {
    let (_directory, library, facade) = super::open_library().await;
    for (name, length, count) in [
        ("tutorial.mat", 7, 4),
        ("WC2014.mat", 11, 460),
        ("WC1988-final.txt", 41, 1383),
    ] {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name);
        let result = facade.import_match_path(&path, None).await.unwrap();
        assert_eq!(result.r#match.format, "mat");
        assert_eq!(result.r#match.match_length, length);
        assert_eq!(
            result.r#match.position_count, count,
            "{name}: {:?}",
            result.warnings
        );
        if name == "WC1988-final.txt" {
            // Game 10 ends with a one-point drop at 12-5. The published
            // transcript starts game 11 at 12-8. Preserve that discrepancy.
            assert_eq!(result.warnings.len(), 1);
            let warning = &result.warnings[0];
            assert_eq!(
                warning.kind,
                neondojo::model::ImportWarningKind::ScoreMismatch
            );
            assert_eq!(warning.game_no, 11);
            assert_eq!(warning.expected_score, Some([12, 6]));
            assert_eq!(warning.recorded_score, Some([12, 8]));
        } else {
            assert!(result.warnings.is_empty(), "{name}: {:?}", result.warnings);
        }
    }
    library.close().await.unwrap();
}

#[test]
#[ignore = "requires the optional local games/mat corpus"]
fn local_mat_corpus_normalizes_to_strictly_replayable_sgf() {
    let root = std::env::var_os("NEONDOJO_GAMES_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .parent()
                .unwrap()
                .join("games")
        });
    let directory = root.join("mat");
    if !directory.is_dir() {
        eprintln!("SKIP optional MAT corpus: {}", directory.display());
        return;
    }
    let mut files = std::fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("mat"))
        })
        .collect::<Vec<_>>();
    files.sort();
    assert!(!files.is_empty());
    let mut failures = Vec::new();
    for path in files {
        let bytes = std::fs::read(&path).unwrap();
        let imported = match normalize_mat(&bytes).and_then(|sgf| parse_sgf(&sgf)) {
            Ok(imported) => imported,
            Err(error) => {
                failures.push(format!("{}: {error:#}", path.display()));
                continue;
            }
        };
        println!(
            "PASS {}: {} checker decisions",
            path.file_name().unwrap().to_string_lossy(),
            imported.positions.len()
        );
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
