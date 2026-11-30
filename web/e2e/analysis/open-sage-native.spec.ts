import { DESKTOP_VIEWPORTS, openWorkspace } from '../helpers/navigation';
import { applyAndCloseSettings } from '../helpers/settings-actions';
import {
  openFullMatchAnalysis,
  openMatchAnalysisOptions,
  submitFullMatchAnalysis,
} from '../helpers/analysis-controls';
import { backendTest as test, expect } from '../helpers/test';
import type { components } from '../../src/generated-api';
test.skip(
  !process.env.NEONDOJO_SAGE_PYTHON,
  'Requires locked local NeonGammon and GNUbg',
);

test('independent native engines, immutable sessions and desktop settings', async ({
  page,
}, info) => {
  test.setTimeout(120000);
  await page.goto('/');
  await expect(page.getByRole('button', { name: /^Profile:/ })).toBeVisible();
  const installation = await page.request.get('/api/engines/bgsage');
  const saved = await installation.json();
  const verified = await page.request.put('/api/engines/bgsage', {
    data: { version: saved.version, path: process.env.NEONDOJO_SAGE_PYTHON },
  });
  expect(verified.status(), await verified.text()).toBe(200);
  await page.getByRole('button', { name: 'Settings', exact: true }).click();
  const dialog = page.getByRole('dialog', { name: 'Settings', exact: true });
  await dialog.getByRole('button', { name: 'Engines', exact: true }).click();
  await expect(dialog.getByLabel('Python path', { exact: true })).toHaveValue(
    process.env.NEONDOJO_SAGE_PYTHON!,
  );
  const latest = await (await page.request.get('/api/engines/bgsage')).json();
  expect(
    (
      await page.request.put('/api/engines/bgsage', {
        data: {
          version: latest.version,
          path: process.env.NEONDOJO_SAGE_PYTHON,
        },
      })
    ).status(),
  ).toBe(200);
  await dialog
    .getByRole('button', { name: 'Verify and save', exact: true })
    .click();
  await expect(
    dialog.getByRole('button', {
      name: 'Load latest and discard draft',
      exact: true,
    }),
  ).toBeVisible();
  await dialog
    .getByRole('button', { name: 'Load latest and discard draft', exact: true })
    .click();
  await expect(dialog.getByRole('alert')).toHaveCount(0);

  await dialog.getByRole('button', { name: 'Analysis', exact: true }).click();
  await dialog
    .getByLabel('Analysis engine', { exact: true })
    .selectOption('bgsage');
  await expect(
    dialog.getByLabel('Default analysis profile', { exact: true }),
  ).toHaveValue('2');
  const engines: components['schemas']['EngineInfo'][] = await (
    await page.request.get('/api/engines')
  ).json();
  const sage = engines.find((engine) => engine.id === 'bgsage');
  expect(sage?.available).toBe(true);
  for (const plies of [1, 2, 3, 4, 5]) {
    await expect(
      dialog
        .getByLabel('Default analysis profile', { exact: true })
        .locator(`option[value="${plies}"]`),
    ).toHaveJSProperty('disabled', !sage?.plies.includes(plies));
  }
  for (const { width, height } of DESKTOP_VIEWPORTS) {
    await page.setViewportSize({ width, height });
    await expect(
      dialog.getByLabel('Analysis engine', { exact: true }),
    ).toBeVisible();
    await page.screenshot({ path: info.outputPath(`settings-${width}x${height}.png`) });
  }
  await dialog.getByRole('button', { name: 'Playing', exact: true }).click();
  await expect(
    dialog.getByLabel('Engine for future games', { exact: true }),
  ).toHaveValue('gnubg');
  await applyAndCloseSettings(dialog);
  const firstResponse = await page.request.post('/api/play/sessions', {
    data: { human_player: 0, match_length: 1, play_mode: 'competition' },
  });
  expect(firstResponse.status(), await firstResponse.text()).toBe(201);
  const first = await firstResponse.json();
  expect(first.engine.id).toBe('gnubg');
  expect(first.engine_snapshots.analysis.engine_id).toBe('bgsage');
  const state = await (await page.request.get('/api/configuration')).json();
  state.current_configuration.analysis.engine = 'gnubg';
  state.current_configuration.analysis.plies = 1;
  state.current_configuration.play.engine = 'bgsage';
  state.current_configuration.play.plies = 2;
  const changed = await page.request.put('/api/configuration', {
    data: {
      expected_revision: state.revision,
      configuration: state.current_configuration,
    },
  });
  expect(changed.status(), await changed.text()).toBe(200);
  const secondResponse = await page.request.post('/api/play/sessions', {
    data: { human_player: 1, match_length: 0, play_mode: 'competition' },
  });
  expect(secondResponse.status(), await secondResponse.text()).toBe(201);
  const second = await secondResponse.json();
  expect(second.engine.id).toBe('bgsage');
  expect(second.engine_snapshots.analysis.engine_id).toBe('gnubg');
  const resumed = await (
    await page.request.get(`/api/play/sessions/${first.id}`)
  ).json();
  expect(resumed.engine_snapshots).toEqual(first.engine_snapshots);
});

test('NeonGammon Top-2 is opt-in and saved with the match', async ({
  page,
}, info) => {
  test.setTimeout(90_000);
  const { version } = await (
    await page.request.get('/api/engines/bgsage')
  ).json();
  const installed = await page.request.put('/api/engines/bgsage', {
    data: { version, path: process.env.NEONDOJO_SAGE_PYTHON },
  });
  expect(installed.status(), await installed.text()).toBe(200);

  await page.goto('/');
  await page.getByRole('button', { name: 'Settings', exact: true }).click();
  const settings = page.getByRole('dialog', { name: 'Settings', exact: true });
  await settings.getByRole('button', { name: 'Playing', exact: true }).click();
  const futureStrength = settings.getByLabel('Strength for future games', {
    exact: true,
  });
  await expect(futureStrength.locator('option[value="top-two"]')).toHaveCount(
    0,
  );
  await settings
    .getByLabel('Engine for future games', { exact: true })
    .selectOption('bgsage');
  await expect(futureStrength).toHaveValue('2');
  await futureStrength.selectOption('top-two');
  await applyAndCloseSettings(settings);
  const profile = await (await page.request.get('/api/configuration')).json();
  expect(profile.current_configuration.play).toMatchObject({
    engine: 'bgsage',
    plies: 2,
    top_two: true,
  });
  const legacy = await (await page.request.get('/api/settings')).json();
  expect(legacy.play_top_two).toBe(true);

  await openWorkspace(page, 'play');
  const playing = page.getByRole('tabpanel', { name: 'Playing', exact: true });
  const strength = playing.getByRole('combobox', {
    name: 'Playing strength',
    exact: true,
  });
  await expect(strength).toHaveValue('top-two');
  for (const { width, height } of DESKTOP_VIEWPORTS) {
    await page.setViewportSize({ width, height });
    await expect(strength).toBeInViewport();
    await playing
      .getByRole('dialog')
      .screenshot({ path: info.outputPath(`top-two-${width}x${height}.png`) });
  }
  const create = page.waitForResponse(
    (response) =>
      response.url().endsWith('/api/play/sessions') &&
      response.request().method() === 'POST',
  );
  await playing
    .getByRole('button', { name: 'Start match', exact: true })
    .click();
  const started = await create;
  expect(started.status(), await started.text()).toBe(201);
  const match = await started.json();
  expect(match.engine).toMatchObject({ id: 'bgsage', plies: 2, top_two: true });
  await expect(
    playing.getByText('2-ply + Top-2 (10 mEq)', { exact: true }),
  ).toBeVisible();

  const rejected = await page.request.post('/api/play/sessions', {
    data: {
      human_player: 0,
      match_length: 1,
      play_plies: 1,
      play_top_two: true,
    },
  });
  expect(rejected.status()).toBe(422);
  profile.current_configuration.play.top_two = false;
  const saved = await page.request.put('/api/configuration', {
    data: {
      expected_revision: profile.revision,
      configuration: profile.current_configuration,
    },
  });
  expect(saved.status(), await saved.text()).toBe(200);
  const existing = await (
    await page.request.get(`/api/play/sessions/${match.id}`)
  ).json();
  expect(existing.engine).toEqual(match.engine);
  const plain = await page.request.post('/api/play/sessions', {
    data: { human_player: 0, match_length: 1, play_mode: 'competition' },
  });
  expect(plain.status(), await plain.text()).toBe(201);
  const ordinary = await plain.json();
  expect(ordinary.engine).toMatchObject({ id: 'bgsage', plies: 2 });
  expect(ordinary.engine.top_two).toBeFalsy();
});

test('completes NeonGammon 4-ply for one game and the entire match', async ({
  page,
}) => {
  test.setTimeout(120_000);
  const installation = await page.request.get('/api/engines/bgsage');
  const { version } = await installation.json();
  const verified = await page.request.put('/api/engines/bgsage', {
    data: { version, path: process.env.NEONDOJO_SAGE_PYTHON },
  });
  expect(verified.status(), await verified.text()).toBe(200);
  await page.goto('/');
  const imported = page.waitForResponse(
    (response) => new URL(response.url()).pathname === '/api/imports',
  );
  await page.getByLabel('Match file', { exact: true }).setInputFiles({
    name: 'open-sage-four-ply.sgf',
    mimeType: 'application/octet-stream',
    buffer: Buffer.from(
      '(;GM[6]FF[4]PW[Sage Four Ply]PB[Opponent]MI[length:5][ws:0][bs:0];W[31hefe])' +
        '(;GM[6]FF[4]PW[Sage Four Ply]PB[Opponent]MI[length:5][ws:1][bs:0];W[31hefe])',
    ),
  });
  const { match } = await (await imported).json();
  await openMatchAnalysisOptions(page);
  const engine = page.getByLabel('Analysis engine', { exact: true });
  const depth = page.getByLabel('Match analysis depth', { exact: true });
  await engine.selectOption('bgsage');
  await expect(depth.locator('option[value="4"]')).toBeEnabled();
  await depth.selectOption('4');
  for (const [scope, gameNo, games] of [
    ['game', 1, 1],
    ['match', null, 2],
  ] as const) {
    await openMatchAnalysisOptions(page);
    const accepted = page.waitForResponse(
      (response) =>
        new URL(response.url()).pathname ===
          `/api/matches/${match.id}/analysis` &&
        response.request().method() === 'POST',
    );
    if (scope === 'match') {
      const dialog = await openFullMatchAnalysis(page);
      await dialog
        .getByLabel('Analysis engine', { exact: true })
        .selectOption('bgsage');
      await dialog
        .getByLabel('Match analysis depth', { exact: true })
        .selectOption('4');
      await submitFullMatchAnalysis(page, dialog);
    } else {
      await page
        .getByRole('button', { name: 'Analyze game', exact: true })
        .click();
    }
    const response = await accepted;
    expect(response.status(), await response.text()).toBe(202);
    const job = await response.json();
    expect(job.game_no ?? null).toBe(gameNo);
    expect(job).toMatchObject({
      plies: 4,
      total_games: games,
      engine_snapshot: { engine_id: 'bgsage', open_sage: { plies: 4 } },
    });
    await expect
      .poll(
        async () => {
          const current = await page.request.get(`/api/jobs/${job.id}`);
          return (await current.json()).status;
        },
        { timeout: 45_000 },
      )
      .toBe('completed');
    const completed = await (
      await page.request.get(`/api/jobs/${job.id}`)
    ).json();
    expect(completed).toMatchObject({
      completed_games: games,
      result: { analyzed_moves: games, plies: 4 },
    });
  }
});

test.afterEach(async ({ request }) => {
  if (!process.env.NEONDOJO_SAGE_PYTHON) return;
  const state = await (await request.get('/api/configuration')).json();
  if (!state.current_configuration) return;
  state.current_configuration.analysis.engine = 'gnubg';
  state.current_configuration.analysis.plies = 3;
  state.current_configuration.play.engine = 'gnubg';
  state.current_configuration.play.plies = 1;
  state.current_configuration.play.top_two = false;
  const response = await request.put('/api/configuration', {
    data: {
      expected_revision: state.revision,
      configuration: state.current_configuration,
    },
  });
  expect(response.status(), await response.text()).toBe(200);
});
