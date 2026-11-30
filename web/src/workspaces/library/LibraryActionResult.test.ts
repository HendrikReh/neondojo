import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { expect, it } from 'vitest';
import { I18nProvider } from '../../shared/i18n/i18n';
import LibraryActionResult from './LibraryActionResult';

it.each([
  ['en', 'At most 30 tags per match', 'Resume the paused match'],
  ['de', 'Höchstens 30 Tags pro Match', 'Setze das pausierte Match fort'],
] as const)(
  'renders application errors and preserves unknown diagnostics in %s',
  (locale, limit, paused) => {
    const results = [
      {
        match_id: '1',
        status: 'invalid',
        error_code: 'too_many_tags' as const,
        error: 'At most 30 tags per match',
      },
      {
        match_id: '2',
        status: 'invalid',
        error_code: 'paused_match' as const,
        error: 'Resume the paused match before copying, moving or deleting it',
      },
      { match_id: '3', status: 'invalid', error: 'Unrecognised diagnostic' },
    ];
    const markup = renderToStaticMarkup(
      createElement(I18nProvider, {
        initialLocale: locale,
        children: createElement(LibraryActionResult, {
          result: { results },
          names: {},
        }),
      }),
    );
    expect(markup).toContain(limit);
    expect(markup).toContain(paused);
    expect(markup).toContain('Unrecognised diagnostic');
    if (locale === 'de')
      expect(markup).not.toContain('At most 30 tags per match');
  },
);
