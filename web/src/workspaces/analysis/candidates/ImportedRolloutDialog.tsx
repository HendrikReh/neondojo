import { Fragment, useEffect, useState } from 'react';
import type { components } from '../../../generated-api';
import { request } from '../../../shared/http/api';
import { useI18n } from '../../../shared/i18n/i18n';
import LibraryDialog from '../../../shared/ui/LibraryDialog';
import { useSourceText } from './analysis-source-messages';
import {
  outcomeKeys,
  OutcomeTable,
  useRolloutLineLabel,
  useRolloutText,
} from './rollout-view';

type Detail = components['schemas']['XgRolloutDetail'];
const settingKeys = [
  'min_trials',
  'max_trials',
  'truncated',
  'truncation',
  'truncation_level',
  'checker_level_early',
  'checker_level_late',
  'level_cutoff',
  'cube_level_early',
  'cube_level_late',
  'variance_reduction',
  'cubeless',
  'roll_both',
  'as_take',
  'do_double',
  'first_roll',
  'error_limited',
  'error_limit',
  'time_limited',
  'time_limit_minutes',
  'search_interval',
  'bearoff_truncation',
  'dice_rotation',
  'configured_seed',
  'effective_seed',
  'multiple_min_trials',
  'multiple_stop_all',
  'multiple_stop_all_value',
  'multiple_stop_one',
  'multiple_stop_one_value',
] as const;

function XgSettings({ detail }: { detail: Detail }) {
  const l = useRolloutText();
  const { formatNumber } = useI18n();
  function value(key: (typeof settingKeys)[number]) {
    const v = detail.settings[key];
    const policy = detail.level_names[key];
    if (policy) return `${policy} (${v})`;
    if (typeof v === 'boolean') return l(v ? 'yes' : 'no');
    if (key === 'bearoff_truncation') {
      const names = ['deadCube', 'always', 'never'] as const;
      if (names[v]) return l(names[v]);
    }
    return formatNumber(v, {
      maximumFractionDigits: 7,
      useGrouping: !key.includes('seed'),
    });
  }
  return (
    <dl>
      {settingKeys.map((key) => (
        <Fragment key={key}>
          <dt>{l(key)}</dt>
          <dd>{value(key)}</dd>
        </Fragment>
      ))}
    </dl>
  );
}

export function RolloutDetailButton({
  slot,
  move,
  onOpen,
}: {
  slot: number;
  move: string;
  onOpen: (slot: number) => void;
}) {
  const text = useSourceText();
  return (
    <button
      type="button"
      data-rollout-slot={slot}
      aria-label={text('rolloutForMove', { move })}
      onKeyDown={(event) => event.stopPropagation()}
      onClick={(event) => {
        event.stopPropagation();
        onOpen(slot);
      }}
    >
      {text('rolloutDetails')}
    </button>
  );
}

export function ImportedRolloutDialog({
  analysisId,
  slot,
  move,
  onClose,
}: {
  analysisId: string;
  slot?: number;
  move?: string;
  onClose: () => void;
}) {
  const { formatDecision, formatEquity, formatError, formatNumber } = useI18n();
  const source = useSourceText();
  const l = useRolloutText();
  const label = useRolloutLineLabel();
  const [attempt, setAttempt] = useState(0);
  const url = `/imported-analyses/${encodeURIComponent(analysisId)}/rollout${slot == null ? '' : `?candidate_slot=${slot}`}`;
  const [state, setState] = useState<{
    url: string;
    detail?: Detail;
    error?: unknown;
  }>();
  useEffect(() => {
    const abort = new AbortController();
    setState({ url });
    void request<Detail>(url, { signal: abort.signal }).then(
      (detail) => {
        if (!abort.signal.aborted) setState({ url, detail });
      },
      (error: unknown) => {
        if (!abort.signal.aborted) setState({ url, error });
      },
    );
    return () => abort.abort();
  }, [url, attempt]);
  const current = state?.url === url ? state : undefined;
  const detail = current?.detail;
  const title = `XG · ${source('rolloutDetails')}${move ? ` · ${formatDecision(move)}` : ''}`;
  return (
    <LibraryDialog native title={title} onClose={onClose}>
      <section className="rollout-detail">
        {current?.error != null ? (
          <div role="alert">
            {formatError(current.error)}{' '}
            <button type="button" onClick={() => setAttempt(attempt + 1)}>
              {source('retry')}
            </button>
          </div>
        ) : !detail ? (
          <p role="status">{l('loaded')}</p>
        ) : (
          <>
            <p>
              {l(slot == null ? 'doublerPerspective' : 'checkerPerspective')}
            </p>
            <p>
              {detail.engine_version &&
                `eXtreme Gammon ${detail.engine_version} · `}
              {l('elapsed')}{' '}
              {formatNumber(detail.duration_seconds, {
                maximumFractionDigits: 2,
              })}
              {detail.extended && ` · ${l('extended')}`}
              {detail.user_interrupted && ` · ${l('interrupted')}`}
            </p>
            <table className="candidates">
              <thead>
                <tr>
                  <th>{l('lines')}</th>
                  <th>{l('trialsDone')}</th>
                  <th>{l('equity')}</th>
                  <th>{l('ci')}</th>
                </tr>
              </thead>
              <tbody>
                {detail.lines.map((line) => (
                  <tr key={line.label}>
                    <th scope="row">{label(line.label)}</th>
                    <td>{formatNumber(line.trials)}</td>
                    <td>
                      {line.equity == null ? '—' : formatEquity(line.equity, 5)}
                    </td>
                    <td>
                      {line.confidence_95 == null
                        ? '—'
                        : formatNumber(line.confidence_95, {
                            maximumFractionDigits: 6,
                          })}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
            {detail.lines.some((line) => line.trials > 0 && !line.outcomes) && (
              <p>{l('invalidProbabilities')}</p>
            )}
            <OutcomeTable
              rows={detail.lines.flatMap((line) => {
                const outcomes = line.outcomes;
                return outcomes
                  ? [
                      {
                        label: label(line.label),
                        probabilities: outcomeKeys.map((key) => outcomes[key]),
                      },
                    ]
                  : [];
              })}
            />
            <details>
              <summary>{l('settings')}</summary>
              <XgSettings detail={detail} />
            </details>
            <details>
              <summary>{l('firstRolls')}</summary>
              <p className="fineprint">{l('firstRollHelp')}</p>
              <div className="rollout-table-scroll">
                <table className="candidates">
                  <thead>
                    <tr>
                      <th>{l('slot')}</th>
                      <th>{l('trialsDone')}</th>
                      {detail.lines.map((line) => (
                        <th key={line.label} colSpan={3}>
                          {label(line.label)}
                        </th>
                      ))}
                    </tr>
                    <tr>
                      <td colSpan={2} />
                      {detail.lines.flatMap((line) =>
                        (['sum', 'sumSq', 'sd'] as const).map((key) => (
                          <th key={line.label + key}>{l(key)}</th>
                        )),
                      )}
                    </tr>
                  </thead>
                  <tbody>
                    {detail.first_rolls.map((row) => (
                      <tr key={row.slot}>
                        <th>{row.slot === 0 ? l('aggregate') : row.slot}</th>
                        <td>{formatNumber(row.trials)}</td>
                        {(detail.lines.length > 1
                          ? [
                              row.sum1,
                              row.sum_squares1,
                              row.deviation1,
                              row.sum2,
                              row.sum_squares2,
                              row.deviation2,
                            ]
                          : [row.sum1, row.sum_squares1, row.deviation1]
                        ).map((v, i) => (
                          <td key={i}>
                            {formatNumber(v, { maximumFractionDigits: 6 })}
                          </td>
                        ))}
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            </details>
            <details>
              <summary>{l('sourceValues')}</summary>
              <pre>{JSON.stringify(detail, null, 2)}</pre>
            </details>
          </>
        )}
      </section>
    </LibraryDialog>
  );
}
