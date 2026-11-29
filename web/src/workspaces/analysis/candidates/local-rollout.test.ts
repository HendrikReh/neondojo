import { expect, test } from 'vitest';
import { startingPair } from './local-rollout-options';

test('starts with the played end board and the highest ranked different legal board', () => {
  const choices = [
    [1, 2],
    [2, 1],
    [3, 1],
  ].map((board, i) => ({ board, notation: String(i) }));
  expect(
    startingPair(choices, 'board:3,1', ['board:3,1', 'board:2,1']),
  ).toEqual([2, 1]);
  expect(startingPair(choices.slice(0, 1), undefined, [])).toEqual([0, -1]);
  expect(startingPair(choices, 'board:3,1', ['board:3,1'])).toEqual([2, -1]);
});
