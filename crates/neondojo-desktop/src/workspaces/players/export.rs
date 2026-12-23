//! Native CSV export. Report rows come from the displayed snapshot and the
//! match table is streamed in browse order, independently of page size.
use super::*;
use neondojo::domain_error::DomainError;
use neondojo::facade::BackendFacade;
use neondojo::player_insights::{PlayerInsights, PlayerStatsQuery};
use std::io::Write;
use std::path::Path;
use tempfile::NamedTempFile;

enum Export {
    Matches(Box<LibraryQuery>),
    Stats(PlayerStatsQuery, Box<stats::StatsSnapshot>),
    Insights(
        PlayerStatsQuery,
        Box<PlayerInsights>,
        Option<(PlayerStatsQuery, Box<PlayerInsights>)>,
    ),
}

impl PlayersWorkspace {
    fn csv_snapshot(&self, cx: &App) -> Option<Export> {
        let selection = self.selection?;
        Some(match self.detail_tab {
            DetailTab::Profile => Export::Matches(Box::new(self.match_query(selection, cx))),
            DetailTab::Stats => {
                let stats = self.stats_view.as_ref()?.0.read(cx);
                Export::Stats(stats.report_query?, Box::new(stats.snapshot()?))
            }
            DetailTab::Insights => {
                let view = self.insights_view.as_ref()?.0.read(cx);
                Export::Insights(
                    view.report_query?,
                    Box::new(view.exportable()?.clone()),
                    view.comparison_export()
                        .map(|(scope, report)| (scope, Box::new(report.clone()))),
                )
            }
        })
    }

    pub(super) fn export_ready(&self, cx: &App) -> bool {
        match self.detail_tab {
            DetailTab::Profile => !self.matches_loading && !self.matches.is_empty(),
            DetailTab::Stats => self
                .stats_view
                .as_ref()
                .is_some_and(|(v, _)| v.read(cx).exportable().is_some()),
            DetailTab::Insights => self
                .insights_view
                .as_ref()
                .is_some_and(|(v, _)| v.read(cx).exportable().is_some()),
        }
    }

    pub(super) fn export_button(
        &self,
        p: NeonPalette,
        locale: Locale,
        cx: &Context<Self>,
    ) -> ActionButton {
        let ready = self.export_ready(cx);
        ActionButton::new("player-csv")
            .icon(ActionIconName::Export)
            .tooltip(I18n::t(
                locale,
                "player-directory",
                if self.exporting {
                    "csvBusy"
                } else {
                    "profileCsv"
                },
            ))
            .dense_nav()
            .ghost()
            .palette(p)
            .disabled(self.exporting || !ready)
            .on_click(cx.listener(|ws, _, _, cx| ws.export_csv(cx)))
    }

    fn export_csv(&mut self, cx: &mut Context<Self>) {
        if self.exporting {
            return;
        }
        let Some(snapshot) = self.csv_snapshot(cx) else {
            return;
        };
        let locale = current_locale(cx);
        let dir = dirs::download_dir()
            .or_else(dirs::desktop_dir)
            .unwrap_or_default();
        let name = format!("neondojo-{}.csv", self.detail_tab.id());
        let rx = cx.prompt_for_new_path(&dir, Some(&name));
        self.exporting = true;
        self.status_notice = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let outcome = match rx.await {
                Ok(Ok(Some(path))) => {
                    if path
                        .extension()
                        .is_none_or(|ext| !ext.eq_ignore_ascii_case("csv"))
                    {
                        Err(I18n::t(locale, "player-directory", "csvFileType").to_string())
                    } else {
                        let task = cx.update(|cx| {
                            spawn_facade_write(cx, move |facade| async move {
                                write_snapshot(&facade, &path, snapshot, locale).await
                            })
                        });
                        match task {
                            Some(task) => match task.await {
                                Ok(result) => result.map(|_| true),
                                Err(err) => Err(format_task_interruption(locale, &err)),
                            },
                            None => Err(I18n::t(locale, "player-directory", "reload").to_string()),
                        }
                    }
                }
                Ok(Err(err)) => Err(err.to_string()),
                _ => Ok(false),
            };
            let _ = this.update(cx, |ws, cx| {
                ws.exporting = false;
                match outcome {
                    Ok(true) => {
                        ws.status_notice =
                            Some(I18n::t(locale, "player-directory", "csvSaved").into())
                    }
                    Err(err) => ws.error_message = Some(err.into()),
                    _ => {}
                }
                cx.notify();
            });
        })
        .detach();
    }
}

fn text(value: &str) -> String {
    // Quote all text and keep user-supplied formulas inert in spreadsheets.
    let prefix = if value.trim_start().starts_with(['=', '+', '-', '@'])
        || value.starts_with(['\t', '\r', '\n'])
    {
        "'"
    } else {
        ""
    };
    format!("\"{prefix}{}\"", value.replace('"', "\"\""))
}

fn number(value: Option<impl ToString>) -> String {
    value.map(|v| v.to_string()).unwrap_or_default()
}

pub(super) fn difference(m: &DatabaseMatch, view: &summary::PlayerMatchView) -> Option<f64> {
    if view.both_sides
        || m.white_pr_override.is_some()
        || m.black_pr_override.is_some()
        || m.pr_profile.as_deref().is_none_or(str::is_empty)
    {
        return None;
    }
    Some(view.player_pr? - view.opponent_pr?)
}

pub(super) fn source(m: &DatabaseMatch, locale: Locale) -> String {
    let base = m
        .pr_profile
        .as_deref()
        .or(m.pr_method.as_deref())
        .unwrap_or("—");
    let manual = I18n::t(locale, "player-directory", "manualSource");
    match (m.white_pr_override.is_some(), m.black_pr_override.is_some()) {
        (false, false) => base.into(),
        (true, true) => manual.into(),
        (white, _) => {
            let own = m.player_sides.as_deref() == Some(if white { &[0] } else { &[1] });
            let side = if own {
                I18n::t(locale, "player-directory", "player")
            } else if m.player_sides.as_ref().is_some_and(|s| s.len() == 2) {
                return format!("{manual} / {base}");
            } else {
                I18n::t(locale, "position-browser", "opponent")
            };
            format!("{base} · {manual} ({side})")
        }
    }
}

fn match_line(m: &DatabaseMatch) -> String {
    let view = resolve_match_perspective(m);
    let mut line = [
        m.id.to_string(),
        m.database_id.to_string(),
        m.match_no.to_string(),
        number(m.played_on),
        text(&m.white),
        text(&m.black),
        text(match m.player_sides.as_deref() {
            Some([0]) => "white",
            Some([1]) => "black",
            _ => "both",
        }),
        m.match_length.to_string(),
        number(m.white_score),
        number(m.black_score),
        number(view.player_pr),
        number(view.opponent_pr),
        number(difference(m, &view)),
        text(m.pr_profile.as_deref().unwrap_or_default()),
        text(m.pr_method.as_deref().unwrap_or_default()),
        number(m.white_pr_override),
        number(m.black_pr_override),
        text(m.tournament.as_deref().unwrap_or_default()),
        text(m.analysis_status.as_deref().unwrap_or_default()),
        m.play_assisted.to_string(),
    ]
    .join(",");
    line.push_str("\r\n");
    line
}

// Keep report keys stable across locales. A metric path preserves denominators,
// missing values and the original group index even for nested dice and cube data.
fn metrics(
    out: &mut impl Write,
    role: &str,
    path: &str,
    value: &serde_json::Value,
) -> std::io::Result<()> {
    use serde_json::Value;
    match value {
        Value::Array(values) => {
            for (index, item) in values.iter().enumerate() {
                metrics(out, role, &format!("{path}[{index}]"), item)?;
            }
        }
        Value::Object(object) => {
            for (key, item) in object {
                metrics(out, role, &format!("{path}.{key}"), item)?;
            }
        }
        scalar => {
            let cell = match scalar {
                Value::String(s) => text(s),
                Value::Null => String::new(),
                value => value.to_string(),
            };
            write!(out, "{role},{},{cell}\r\n", text(path))?;
        }
    }
    Ok(())
}

fn report_rows(
    out: &mut impl Write,
    role: &str,
    query: PlayerStatsQuery,
    report: impl serde::Serialize,
) -> std::io::Result<()> {
    metrics(out, role, "filters", &serde_json::to_value(query)?)?;
    metrics(out, role, "report", &serde_json::to_value(report)?)
}

async fn write_snapshot(
    facade: &BackendFacade,
    path: &Path,
    snapshot: Export,
    locale: Locale,
) -> Result<(), String> {
    let path = path.to_owned();
    let dir = path.parent().unwrap_or(Path::new(".")).to_owned();
    let temp = blocking(locale, move || NamedTempFile::new_in(dir)).await?;
    let (temp, report) = match snapshot {
        Export::Matches(query) => {
            const HEADER: &str = concat!(
                "match_id,database_id,match_no,played_on,white,black,profile_side,match_length,",
                "white_score,black_score,player_pr,opponent_pr,pr_delta,pr_profile,pr_method,",
                "white_override,black_override,event,analysis_status,assisted\r\n"
            );
            let (temp, mut file) = blocking(locale, move || {
                let mut file = temp.reopen()?;
                file.write_all(HEADER.as_bytes())?;
                Ok((temp, file))
            })
            .await?;
            facade
                .visit_player_matches(*query, move |row| {
                    file.write_all(match_line(&row).as_bytes())
                        .map_err(|error| DomainError::unavailable(error.to_string()))
                })
                .await
                .map_err(|error| format_domain_error(locale, &error).to_string())?;
            (temp, None)
        }
        report => (temp, Some(report)),
    };
    blocking(locale, move || {
        let mut temp = temp;
        if let Some(report) = report {
            let mut writer = std::io::BufWriter::new(temp.as_file_mut());
            writer.write_all(b"role,metric,value\r\n")?;
            match report {
                Export::Stats(query, stats) => report_rows(&mut writer, "player", query, stats)?,
                Export::Insights(query, insights, comparison) => {
                    report_rows(&mut writer, "player", query, insights)?;
                    if let Some((scope, insights)) = comparison {
                        report_rows(&mut writer, "comparison", scope, insights)?;
                    }
                }
                Export::Matches(_) => unreachable!(),
            }
            writer.flush()?;
        }
        temp.as_file().sync_all()?;
        temp.persist(path)?;
        Ok(())
    })
    .await
}

async fn blocking<T: Send + 'static>(
    locale: Locale,
    work: impl FnOnce() -> std::io::Result<T> + Send + 'static,
) -> Result<T, String> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|err| format_task_interruption(locale, &err.into()))?
        .map_err(|err| err.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn csv_quotes_text_but_preserves_numbers_and_missing_values() {
        assert_eq!(text("a,\"b\"\nc"), "\"a,\"\"b\"\"\nc\"");
        assert_eq!(text("  =1+1"), "\"'  =1+1\"");
        let mut out = Vec::new();
        metrics(
            &mut out,
            "comparison",
            "test",
            &serde_json::json!([null, -2.5, "+formula"]),
        )
        .unwrap();
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "comparison,\"test[0]\",\r\ncomparison,\"test[1]\",-2.5\r\ncomparison,\"test[2]\",\"'+formula\"\r\n"
        );
    }
}
