import options from '../../../../../shared/configuration-options.json' with { type: 'json' };
import { useEffect, useState } from 'react';
import type { components } from '../../../generated-api';
import {
  cancelJob,
  isCancelledJob,
  mergeJob,
  request,
  terminal,
  type Job,
  type Match,
  type Position,
} from '../../../shared/http/api';
import { useIsMounted } from '../../../shared/hooks/useIsMounted';
import { watchJob } from '../../../shared/jobs/job-watch';
import { useI18n } from '../../../shared/i18n/i18n';
import type { PreviewCandidate } from '../../../shared/review/candidate-preview';
import LibraryDialog from '../../../shared/ui/LibraryDialog';
import { startingPair } from './local-rollout-options';
import {
  OutcomeTable,
  useRolloutLineLabel,
  useRolloutText,
} from './rollout-view';
import { useSourceText } from './analysis-source-messages';

import Board from '../../../shared/board/Board';
import { useConfirmedConfiguration } from '../../../settings/configuration/ConfigurationProvider';
import { readTheme } from '../../../settings/ui-preferences';

type Schema = components['schemas'];
type Result = Schema['LocalRolloutResult'];
type Target = Schema['RolloutTargetView'];
type Subject = Schema['RolloutSubject'];

interface Props {
  id: string;
  subject: Subject;
  position?: Position;
  players?: Pick<Match, 'white' | 'black'>;
  played?: string;
  ranked?: readonly string[];
  onPreview?: (candidate: PreviewCandidate) => void;
}

export function LocalRolloutAction(props: Props) {
  const l = useRolloutText();
  const [open, setOpen] = useState(false);
  return (
    <>
      <button type="button" onClick={() => setOpen(true)}>
        {l(props.subject === 'checker' ? 'checkerAction' : 'cubeAction')}
      </button>
      {open && (
        <LocalRolloutDialog
          {...props}
          key={props.id}
          onClose={() => setOpen(false)}
        />
      )}
    </>
  );
}

function localResult(job: Job | undefined): Result | undefined {
  const r = job?.result;
  return r && 'lines' in r && 'subject' in r ? r : undefined;
}

function ResultView({
  result,
  onPreview,
}: {
  result: Result;
  onPreview?: (notation: string, rank: number) => void;
}) {
  const l = useRolloutText();
  const lineLabel = useRolloutLineLabel();
  const { formatEquity, formatNumber } = useI18n();
  const interval = result.gap_interval;
  const lines = result.lines;
  const outcomes = lines.flatMap((line) =>
    line.probabilities
      ? [{ label: lineLabel(line.label), probabilities: line.probabilities }]
      : [],
  );
  if (result.pre_roll_probabilities)
    outcomes.push({
      label: l('preRoll'),
      probabilities: result.pre_roll_probabilities,
    });
  return (
    <>
      <p>
        {l(
          result.subject === 'checker'
            ? 'checkerPerspective'
            : result.responder
              ? 'responderPerspective'
              : 'doublerPerspective',
        )}
      </p>
      <table className="candidates">
        <thead>
          <tr>
            <th>{l('lines')}</th>
            <th>{l('trialsDone')}</th>
            <th>{l('equity')}</th>
            <th>{l('uncertainty')}</th>
          </tr>
        </thead>
        <tbody>
          {lines.map((line) => (
            <tr key={line.label}>
              <th scope="row">
                {onPreview && line.board ? (
                  <button
                    type="button"
                    onClick={() =>
                      onPreview(
                        line.label,
                        1 +
                          lines.filter((other) => other.equity > line.equity)
                            .length,
                      )
                    }
                  >
                    {lineLabel(line.label)}
                  </button>
                ) : (
                  lineLabel(line.label)
                )}
              </th>
              <td>
                {line.board || line.label !== 'double_pass'
                  ? formatNumber(line.trials)
                  : '—'}
              </td>
              <td>{formatEquity(line.equity, 5)}</td>
              <td>
                {line.standard_error == null
                  ? '—'
                  : formatNumber(line.standard_error, {
                      maximumFractionDigits: 6,
                    })}
              </td>
            </tr>
          ))}
        </tbody>
      </table>
      {result.gap != null && (
        <div>
          <strong>
            {result.subject === 'checker' && lines.length === 2
              ? `${lineLabel(lines[0].label)} − ${lineLabel(lines[1].label)}`
              : l(result.responder ? 'responseGap' : 'offerGap')}{' '}
            {formatEquity(result.gap, 5)}
          </strong>
          {interval ? (
            <p>
              {l('gap95')} [{formatEquity(interval[0], 5)},{' '}
              {formatEquity(interval[1], 5)}]
              {interval[0] <= 0 && interval[1] >= 0 && ` · ${l('closeCall')}`}
            </p>
          ) : (
            <p>{l('noInterval')}</p>
          )}
        </div>
      )}
      <OutcomeTable rows={outcomes} />
    </>
  );
}

function LocalRolloutDialog({
  id,
  subject,
  played,
  ranked = [],
  position,
  players,
  onPreview,
  onClose,
}: Props & { onClose: () => void }) {
  const l = useRolloutText();
  const source = useSourceText();
  const { t, formatDecision, formatError, formatNumber, locale } = useI18n();
  const theme =
    useConfirmedConfiguration()?.appearance.board_theme ?? readTheme();
  const mounted = useIsMounted();
  const [target, setTarget] = useState<Target>();
  const [jobs, setJobs] = useState<Job[]>([]);
  const [selected, setSelected] = useState<string>();
  const [error, setError] = useState<unknown>();
  const [pending, setPending] = useState(false);
  const [retry, setRetry] = useState(0);
  const [first, setFirst] = useState<number>();
  const [other, setOther] = useState<number>();
  const settings = options.position_rollouts[subject];
  const [trials, setTrials] = useState(String(settings.default_trials));
  const [halfMoves, setHalfMoves] = useState(
    String(
      settings.truncation_plies ??
        options.position_rollouts.cube.truncation_plies,
    ),
  );
  const [full, setFull] = useState(settings.truncation_plies === null);
  const [seed, setSeed] = useState('1');
  const [decisionPlies, setDecisionPlies] = useState(settings.decision_plies);
  const checker = subject === 'checker';
  const key = checker ? 'position_id' : 'move_id';
  useEffect(() => {
    const abort = new AbortController();
    setError(undefined);
    void request<Target>(`/rollouts?${new URLSearchParams({ [key]: id })}`, {
      signal: abort.signal,
    }).then(
      (data) => {
        if (abort.signal.aborted) return;
        setTarget(data);
        setJobs(data.jobs.filter((j) => localResult(j)?.subject === subject));
      },
      (err: unknown) => {
        if (!abort.signal.aborted) setError(err);
      },
    );
    return () => abort.abort();
  }, [id, key, subject, retry]);
  const active = jobs
    .filter((job) => !terminal(job))
    .map((job) => job.id)
    .sort()
    .join(',');
  useEffect(() => {
    if (!active) return;
    const stops = active.split(',').map((jobId) =>
      watchJob(
        jobId,
        (update) => {
          setJobs((current) =>
            current.map((job) =>
              job.id === update.id ? mergeJob(job, update) : job,
            ),
          );
        },
        setError,
      ),
    );
    return () => stops.forEach((stop) => stop());
  }, [active]);
  const job = jobs.find((row) => row.id === selected) ?? jobs[0];
  const result = localResult(job);
  const engine = job?.engine_snapshot?.open_sage;
  const choices = target?.choices ?? [];
  const [defaultFirst, defaultOther] = startingPair(choices, played, ranked);
  const a = first ?? defaultFirst;
  const b = other ?? defaultOther;
  async function start() {
    if (
      pending ||
      !target ||
      (checker && (!choices[a] || !choices[b] || a === b))
    )
      return;
    setError(undefined);
    setPending(true);
    try {
      const body: Schema['CreateRolloutRequest'] = {
        [key]: id,
        subject,
        boards: checker ? [choices[a].board, choices[b].board] : [],
        decision_plies: decisionPlies,
        trials: Number(trials),
        truncation_plies: full ? null : Number(halfMoves),
        seed: Number(seed),
      };
      const saved = await request<Job>('/rollouts', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(body),
      });
      if (mounted.current) {
        setJobs((current) => [
          mergeJob(
            current.find((row) => row.id === saved.id),
            saved,
          ),
          ...current.filter((row) => row.id !== saved.id),
        ]);
        setSelected(saved.id);
      }
    } catch (err) {
      if (mounted.current) setError(err);
    } finally {
      if (mounted.current) setPending(false);
    }
  }
  async function cancel(jobId: string) {
    setPending(true);
    try {
      const update = await cancelJob(jobId);
      if (mounted.current)
        setJobs((current) =>
          current.map((j) => (j.id === jobId ? mergeJob(j, update) : j)),
        );
    } catch (err) {
      if (mounted.current) setError(err);
    } finally {
      if (mounted.current) setPending(false);
    }
  }
  const status = (row: Job) =>
    l(
      isCancelledJob(row)
        ? 'cancelled'
        : row.status === 'completed'
          ? 'complete'
          : row.status === 'running'
            ? 'inProgress'
            : row.status === 'queued'
              ? 'queue'
              : 'failed',
      { progress: row.progress },
    );
  function choiceField(second: boolean) {
    const choice = choices[second ? b : a];
    return (
      <div className="rollout-play">
        <label>
          {l(second ? 'otherPlay' : 'firstPlay')}
          <select
            value={second ? b : a}
            onChange={(e) =>
              (second ? setOther : setFirst)(Number(e.target.value))
            }
          >
            <option value={-1} disabled>
              {l('selectMove')}
            </option>
            {choices.map((c, i) => (
              <option
                key={c.board.join(',')}
                value={i}
                disabled={i === (second ? a : b)}
              >
                {formatDecision(c.notation)}
                {c.played ? ` · ${l('played')}` : ''}
              </option>
            ))}
          </select>
        </label>
        {position && choice && (
          <Board
            position={position}
            preview={{
              ok: true,
              board: choice.board,
              steps: [],
              forced: false,
            }}
            previewMode="after"
            previewLabel={formatDecision(choice.notation)}
            white={players?.white ?? t('common.white')}
            black={players?.black ?? t('common.black')}
            theme={theme}
          />
        )}
      </div>
    );
  }
  return (
    <LibraryDialog native title={l('local')} onClose={onClose}>
      <div className="rollout-detail">
        {error != null && (
          <div role="alert" className="error">
            {formatError(error)}{' '}
            <button type="button" onClick={() => setRetry(retry + 1)}>
              {source('retry')}
            </button>
          </div>
        )}
        {!target && error == null && <p role="status">{l('loaded')}</p>}
        {target && (
          <form
            onSubmit={(e) => {
              e.preventDefault();
              void start();
            }}
          >
            {checker &&
              (choices.length < 2 ? (
                <p>{l('noComparison')}</p>
              ) : (
                <div className="rollout-fields">
                  {choiceField(false)}
                  {choiceField(true)}
                </div>
              ))}
            <div className="rollout-fields">
              <label>
                {l('trials')}
                <input
                  type="number"
                  required
                  min={36}
                  max={settings.max_trials}
                  value={trials}
                  onChange={(e) => setTrials(e.target.value)}
                />
              </label>
              {checker && (
                <label>
                  {l('simulationDepth')}
                  <select
                    value={decisionPlies}
                    onChange={(e) => setDecisionPlies(Number(e.target.value))}
                  >
                    {Array.from(
                      { length: settings.decision_plies },
                      (_, i) => i + 1,
                    ).map((depth) => (
                      <option key={depth} value={depth}>
                        {depth}-ply
                      </option>
                    ))}
                  </select>
                </label>
              )}
              <label>
                {l('policy')}
                <select
                  value={full ? 'full' : 'truncated'}
                  onChange={(e) => setFull(e.target.value === 'full')}
                >
                  <option value="truncated">{l('truncated')}</option>
                  <option value="full">{l('full')}</option>
                </select>
              </label>
              {!full && (
                <label>
                  {l('halfMoves')}
                  <input
                    type="number"
                    required
                    min={1}
                    max={24}
                    value={halfMoves}
                    onChange={(e) => setHalfMoves(e.target.value)}
                  />
                </label>
              )}
              <label>
                {l('seed')}
                <input
                  type="number"
                  required
                  min={0}
                  max={4294967295}
                  value={seed}
                  onChange={(e) => setSeed(e.target.value)}
                />
              </label>
              <button
                type="submit"
                disabled={
                  pending ||
                  (checker && (!choices[a] || !choices[b] || a === b))
                }
              >
                {l('start')}
              </button>
            </div>
          </form>
        )}
        {job && (
          <section className="rollout-detail">
            <label>
              {l('history')}
              <select
                value={job.id}
                onChange={(e) => setSelected(e.target.value)}
              >
                {jobs.map((row) => (
                  <option key={row.id} value={row.id}>
                    {new Date(row.created_at).toLocaleString(locale)} ·{' '}
                    {status(row)}
                  </option>
                ))}
              </select>
            </label>
            <p role="status">
              {status(job)}
              {job.status === 'failed' &&
                !!result?.lines.length &&
                ` · ${l('partial')}`}
            </p>
            {job.error && !isCancelledJob(job) && (
              <p role="alert" className="error">
                {job.error}
              </p>
            )}
            {!terminal(job) && (
              <button
                type="button"
                disabled={pending}
                onClick={() => void cancel(job.id)}
              >
                {l('stop')}
              </button>
            )}
            {result && (
              <>
                <p>
                  {l('trials')} {formatNumber(result.trials)} ·{' '}
                  {result.truncation_plies
                    ? `${l('halfMoves')} ${result.truncation_plies}`
                    : l('full')}{' '}
                  · {l('seed')} {result.seed}
                  {engine && ` · NeonGammon ${engine.package_version}`}
                </p>
                {result.choices.length === 2 && (
                  <p>
                    {result.choices
                      .map((choice) => formatDecision(choice.notation))
                      .join(' / ')}
                  </p>
                )}
                <details>
                  <summary>{l('savedSettings')}</summary>
                  <dl>
                    {engine && (
                      <>
                        <dt>{l('model')}</dt>
                        <dd>{engine.artifact_fingerprint}</dd>
                        <dt>{l('threads')}</dt>
                        <dd>{engine.threads}</dd>
                      </>
                    )}
                    <dt>{l('unit')}</dt>
                    <dd>
                      {l(result.cube_enabled ? 'cubefulUnit' : 'cubelessUnit')}
                    </dd>
                    <dt>{l('streamSeeds')}</dt>
                    <dd>{result.stream_seeds.join(', ')}</dd>
                    <dt>{l('checkerPolicy')}</dt>
                    <dd>{result.checker_plies}-ply</dd>
                    <dt>{l('cubePolicy')}</dt>
                    <dd>{result.cube_plies}-ply</dd>
                    <dt>{l('cubeLimit')}</dt>
                    <dd>{result.max_cube_value}</dd>
                    <dt>{l('matchId')}</dt>
                    <dd>{result.evaluation_match_id}</dd>
                  </dl>
                </details>
                {result.lines.length > 0 && (
                  <ResultView
                    result={result}
                    onPreview={
                      onPreview &&
                      ((notation, rank) => {
                        onClose();
                        onPreview({ notation, rank, source: l('local') });
                      })
                    }
                  />
                )}
              </>
            )}
          </section>
        )}
      </div>
    </LibraryDialog>
  );
}
