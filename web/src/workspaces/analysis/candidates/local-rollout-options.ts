export function startingPair(
  choices: readonly { board: readonly number[]; played?: boolean }[],
  played: string | undefined,
  ranked: readonly string[],
): [number, number] {
  const keys = choices.map((choice) => `board:${choice.board.join(',')}`);
  const playedIndex = choices.findIndex(
    (choice, index) => choice.played || keys[index] === played,
  );
  const first = playedIndex >= 0 ? playedIndex : choices.length ? 0 : -1;
  for (const key of ranked) {
    const i = keys.indexOf(key);
    if (i >= 0 && i !== first) return [first, i];
  }
  return [first, choices.findIndex((_, i) => i !== first)];
}
