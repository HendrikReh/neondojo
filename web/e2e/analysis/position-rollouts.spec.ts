import type { Page } from '@playwright/test';
import { seedLocale } from '../helpers/navigation';
import { expect, test } from '../helpers/test';

async function verifyRolloutEngine(page: Page) {
  const installation = await (
    await page.request.get('/api/engines/bgsage')
  ).json();
  const verified = await page.request.put('/api/engines/bgsage', {
    data: {
      version: installation.version,
      path: process.env.NEONDOJO_SAGE_PYTHON,
    },
  });
  expect(verified.status(), await verified.text()).toBe(200);
}

test('opens attached XG checker and cube rollouts from the retained match', async ({
  page,
}, testInfo) => {
  await seedLocale(page, 'en');
  await page.setViewportSize({ width: 1800, height: 1169 });
  await page.goto('/');
  const detailRequests: string[] = [];
  page.on('request', (req) => {
    if (new URL(req.url()).pathname.endsWith('/rollout'))
      detailRequests.push(req.url());
  });
  await page
    .getByLabel('Match file', { exact: true })
    .setInputFiles('../backend/tests/fixtures/xg-rollout.xg');
  const workspace = page.locator('#workspace-panel-analysis');
  await workspace.getByRole('button', { name: /^1\.15 / }).click();
  const checker = workspace
    .getByRole('button', { name: /Rollout details for/ })
    .first();
  await expect(checker).toBeVisible();
  expect(detailRequests).toHaveLength(0);
  await checker.click();
  const dialog = page.getByRole('dialog', { name: /XG · Rollout details/ });
  await expect(dialog).toContainText('1,296');
  await expect(dialog).toContainText('+1.06144');
  await dialog.getByText('Rollout settings', { exact: true }).click();
  await expect(dialog.getByText('Configured seed')).toBeVisible();
  await dialog.getByText('First-roll statistics', { exact: true }).click();
  await expect(
    dialog.getByRole('rowheader', { name: 'All first rolls' }),
  ).toBeVisible();
  await page.screenshot({
    path: testInfo.outputPath('imported-checker-rollout.png'),
  });
  await dialog.getByRole('button', { name: 'Close', exact: true }).click();
  await workspace
    .getByRole('tab', { name: 'Compare moves', exact: true })
    .click();
  await workspace
    .getByRole('button', { name: /Rollout details for/ })
    .last()
    .click({ timeout: 4000 });
  await expect(dialog).toContainText('+1.03057');
  await dialog.getByRole('button', { name: 'Close', exact: true }).click();
  await workspace.getByLabel('Select game', { exact: true }).selectOption('2');
  await workspace
    .locator('[data-cube-action]')
    .filter({ hasText: /double/i })
    .last()
    .click();
  await workspace
    .getByRole('button', { name: 'Rollout details', exact: true })
    .click();
  await expect(dialog).toContainText('Double / take');
  await expect(dialog).toContainText('+1.48863');
  expect(detailRequests.at(-1)).not.toContain('candidate_slot');
});

test('inspects the cube rollout in German', async ({ page }, info) => {
  await seedLocale(page, 'de');
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto('/');
  await page
    .getByLabel('Matchdatei', { exact: true })
    .setInputFiles('../backend/tests/fixtures/xg-rollout.xg');
  const workspace = page.locator('#workspace-panel-analysis');
  await workspace
    .getByLabel('Spiel auswählen', { exact: true })
    .selectOption('2');
  await workspace
    .locator('[data-cube-action]')
    .filter({ hasText: /double|doppel/i })
    .last()
    .click();
  await workspace
    .getByRole('button', { name: 'Rollout-Details', exact: true })
    .click();
  const dialog = page.getByRole('dialog', { name: /XG · Rollout-Details/ });
  await expect(dialog).toContainText('+1,48863');
  await page.screenshot({ path: info.outputPath('cube-rollout-de.png') });
});

test('runs, reopens and previews a local checker comparison and rolls its source cube', async ({
  page,
}, info) => {
  test.skip(
    !process.env.NEONDOJO_SAGE_PYTHON,
    'Requires the verified local NeonGammon wheel',
  );
  test.setTimeout(120000);
  await seedLocale(page, 'en');
  await page.goto('/');
  await verifyRolloutEngine(page);
  await page
    .getByLabel('Match file', { exact: true })
    .setInputFiles('../backend/tests/fixtures/xg-rollout.xg');
  const workspace = page.locator('#workspace-panel-analysis');
  await workspace.getByRole('button', { name: /^1\.15 / }).click();
  const launch = workspace.getByRole('button', {
    name: 'Roll out selected moves',
  });
  await launch.click();
  const dialog = page.getByRole('dialog', { name: 'NeonGammon rollout' });
  await expect(dialog.getByLabel('Trials per line')).toHaveValue('1296');
  await expect(dialog.getByLabel('Trials per line')).toHaveAttribute(
    'max',
    '20736',
  );
  await expect(dialog.getByLabel('Simulation length')).toHaveValue('full');
  const depth = dialog.getByLabel('Simulation depth');
  await expect(depth).toHaveValue('2');
  await depth.selectOption('1');
  await expect(dialog.getByLabel('Other play')).not.toHaveValue('-1');
  await expect(dialog.locator('.rollout-play .board-shell')).toHaveCount(2);
  await dialog.getByLabel('Trials per line').fill('36');
  await dialog.getByRole('button', { name: 'Start rollout' }).click();
  await expect(dialog.getByRole('status')).toHaveText('Completed', {
    timeout: 30000,
  });
  await expect(dialog.getByRole('rowheader').getByRole('button')).toHaveCount(
    2,
  );
  await expect(dialog).toContainText('95% interval for the difference');
  await dialog.getByRole('button', { name: 'Close', exact: true }).click();
  await workspace
    .getByRole('tab', { name: 'Compare moves', exact: true })
    .click();
  await launch.click();
  await expect(dialog.getByRole('status')).toHaveText('Completed');
  await expect(depth).toHaveValue('2');
  await dialog.getByText('Saved rollout settings', { exact: true }).click();
  await expect(dialog.locator('dd').filter({ hasText: /^1-ply$/ })).toHaveCount(
    2,
  );
  await page.screenshot({ path: info.outputPath('local-checker-rollout.png') });
  await dialog.getByRole('rowheader').getByRole('button').first().click();
  await expect(dialog).toBeHidden();
  await workspace.getByLabel('Select game', { exact: true }).selectOption('2');
  await workspace
    .locator('[data-cube-action]')
    .filter({ hasText: /double/i })
    .last()
    .click();
  await workspace
    .getByRole('button', { name: 'Roll out cube decision' })
    .click();
  await dialog.getByLabel('Trials per line').fill('36');
  await dialog.getByRole('button', { name: 'Start rollout' }).click();
  await expect(dialog.getByRole('status')).toHaveText('Completed', {
    timeout: 30000,
  });
  await expect(dialog).toContainText('Double / take');
  await expect(dialog).toContainText('Double / pass');
  await expect(dialog).toContainText(
    'Uncertainty of the difference is unavailable.',
  );
});

test('opens an unrated response in a cube-only game', async ({ page }) => {
  await seedLocale(page, 'en');
  await page.goto('/');
  await page.getByLabel('Match file', { exact: true }).setInputFiles({
    name: 'cube-only.sgf',
    mimeType: 'application/octet-stream',
    buffer: Buffer.from(
      '(;GM[6]FF[4]PW[Alice]PB[Bob]MI[length:7][game:0][ws:0][bs:0];W[31hefe];B[42qusu])\n(;GM[6]FF[4]MI[length:7][game:1][ws:1][bs:0];W[double];B[drop])',
    ),
  });
  const workspace = page.locator('#workspace-panel-analysis');
  await workspace.getByLabel('Select game', { exact: true }).selectOption('2');
  await workspace.locator('[data-cube-action]').last().click();
  await workspace
    .getByRole('button', { name: 'Roll out cube decision' })
    .click();
  const dialog = page.getByRole('dialog', { name: 'NeonGammon rollout' });
  await expect(
    dialog.getByRole('button', { name: 'Start rollout' }),
  ).toBeEnabled();
});

test('reopens a running local job and cancels it from Compare moves', async ({
  page,
}) => {
  test.skip(
    !process.env.NEONDOJO_SAGE_PYTHON,
    'Requires the verified local NeonGammon wheel',
  );
  test.setTimeout(90000);
  await seedLocale(page, 'en');
  await page.goto('/');
  await verifyRolloutEngine(page);
  await page.getByLabel('Match file', { exact: true }).setInputFiles({
    name: 'local-comparison.sgf',
    mimeType: 'application/octet-stream',
    buffer: Buffer.from(
      '(;GM[6]FF[4]PW[Alice]PB[Bob]MI[length:5][ws:0][bs:0];W[31hefe])',
    ),
  });
  const workspace = page.locator('#workspace-panel-analysis');
  await workspace.getByRole('tab', { name: 'Compare moves' }).click();
  const launch = workspace.getByRole('button', {
    name: 'Roll out selected moves',
  });
  await launch.click();
  const dialog = page.getByRole('dialog', { name: 'NeonGammon rollout' });
  const alternatives = dialog.getByLabel('Other play');
  const alternative = await alternatives
    .locator('option:enabled')
    .first()
    .getAttribute('value');
  if (alternative == null) throw new Error('Expected a second legal move');
  await alternatives.selectOption(alternative);
  await dialog.getByLabel('Trials per line').fill('1296');
  await dialog.getByLabel('Simulation length').selectOption('full');
  await dialog.getByRole('button', { name: 'Start rollout' }).click();
  await expect(
    dialog.getByRole('button', { name: 'Cancel rollout' }),
  ).toBeEnabled();
  await dialog.getByRole('button', { name: 'Close', exact: true }).click();
  await workspace
    .getByRole('tab', { name: 'Candidate moves', exact: true })
    .click();
  await workspace.getByRole('tab', { name: 'Compare moves' }).click();
  await launch.click();
  await dialog.getByRole('button', { name: 'Cancel rollout' }).click();
  await expect(dialog.getByRole('status')).toHaveText('Cancelled');
});
