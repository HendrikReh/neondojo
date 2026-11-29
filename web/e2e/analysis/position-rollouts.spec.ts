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
