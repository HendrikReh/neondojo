import { defineMessages } from '../../../shared/i18n/messages';
import { useI18n } from '../../../shared/i18n/i18n';
import { useSourceText } from './analysis-source-messages';
import './rollout.css';

export const useRolloutText = defineMessages('rollout').useText;
export const outcomeKeys = [
  'win',
  'win_gammon',
  'win_backgammon',
  'lose',
  'lose_gammon',
  'lose_backgammon',
] as const;

export function useRolloutLineLabel() {
  const source = useSourceText();
  const rollout = useRolloutText();
  const { formatDecision } = useI18n();
  return (label: string) => {
    switch (label) {
      case 'checker':
        return source('checker');
      case 'no_double':
        return source('noDouble');
      case 'double_take':
        return source('doubleTake');
      case 'double_beaver':
        return rollout('doubleBeaver');
      case 'double_pass':
        return source('doublePass');
      default:
        return formatDecision(label);
    }
  };
}

export function OutcomeTable({
  rows,
}: {
  rows: { label: string; probabilities: readonly number[] }[];
}) {
  const l = useRolloutText();
  const { formatPercent } = useI18n();
  if (rows.length === 0) return null;
  return (
    <details>
      <summary>{l('outcomes')}</summary>
      <table className="candidates">
        <thead>
          <tr>
            <th scope="col">{l('outcomes')}</th>
            {rows.map((row) => (
              <th scope="col" key={row.label}>
                {row.label}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {outcomeKeys.map((key, i) => (
            <tr key={key}>
              <th scope="row">{l(key)}</th>
              {rows.map((row) => (
                <td key={row.label}>
                  {row.probabilities[i] != null
                    ? formatPercent(row.probabilities[i], 2)
                    : '—'}
                </td>
              ))}
            </tr>
          ))}
        </tbody>
      </table>
    </details>
  );
}
