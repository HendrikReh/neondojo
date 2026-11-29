import { seedLocale } from '../helpers/navigation';
import { expect, test } from '../helpers/test';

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
  await page
    .getByLabel('Match file', { exact: true })
    .setInputFiles('../backend/tests/fixtures/xg-rollout.xg');
  const workspace = page.locator('#workspace-panel-analysis');
  await workspace.getByRole('button', { name: /^1\.15 / }).click();
  await workspace
    .getByRole('tab', { name: 'Compare moves', exact: true })
    .click();
  const launch = workspace.getByRole('button', {
    name: 'Roll out selected moves',
  });
  await launch.click();
  const dialog = page.getByRole('dialog', { name: 'NeonGammon rollout' });
  await expect(dialog.getByLabel('Other play')).not.toHaveValue('-1');
  await dialog.getByLabel('Trials per line').fill('36');
  await dialog.getByRole('button', { name: 'Start rollout' }).click();
  await expect(dialog.getByRole('status')).toHaveText('Completed', {
    timeout: 30000,
  });
  await expect(dialog.getByRole('rowheader').getByRole('button')).toHaveCount(
    2,
  );
  await dialog.getByRole('button', { name: 'Close', exact: true }).click();
  await launch.click();
  await expect(dialog.getByRole('status')).toHaveText('Completed');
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
