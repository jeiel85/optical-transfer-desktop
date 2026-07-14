import { describe, expect, it } from 'vitest';
import { messagesByLocale, resolveMessage, resolvePluralMessage } from './messages';

describe('locale catalogs', () => {
  it('have exactly the same key set in every supported locale (no missing translations)', () => {
    const [firstLocale, ...restLocales] = Object.keys(messagesByLocale) as Array<
      keyof typeof messagesByLocale
    >;
    if (firstLocale === undefined) {
      throw new Error('expected at least one locale to be configured');
    }
    const referenceKeys = Object.keys(messagesByLocale[firstLocale]).sort();

    for (const locale of restLocales) {
      const keys = Object.keys(messagesByLocale[locale]).sort();
      expect(keys, `locale "${locale}" key set must match "${firstLocale}"`).toEqual(
        referenceKeys,
      );
    }
  });

  it('leaves no key with an empty string value in any locale', () => {
    for (const [locale, catalog] of Object.entries(messagesByLocale)) {
      for (const [key, value] of Object.entries(catalog)) {
        expect(value.length, `${locale}:${key} must not be empty`).toBeGreaterThan(0);
      }
    }
  });
});

describe('resolveMessage', () => {
  it('interpolates {{param}} placeholders', () => {
    expect(resolveMessage('en', 'transfer.percentLabel', { percent: 34 })).toBe('34%');
  });

  it('falls back to the default locale when a key is missing from the target locale', () => {
    // Temporarily removes a key from the live ko catalog so resolveMessage's
    // fallback-to-default branch actually runs, then restores it — the
    // locale-parity test above guarantees this never happens in practice.
    const originalValue = messagesByLocale.ko['common.cancel'];
    if (originalValue === undefined) {
      throw new Error('expected "common.cancel" to exist in the ko catalog before this test');
    }
    delete (messagesByLocale.ko as Record<string, string>)['common.cancel'];
    try {
      expect(resolveMessage('ko', 'common.cancel')).toBe(messagesByLocale.en['common.cancel']);
    } finally {
      messagesByLocale.ko['common.cancel'] = originalValue;
    }
  });
});

describe('resolvePluralMessage', () => {
  it('selects the singular form for count === 1', () => {
    expect(resolvePluralMessage('en', 'incomingBatch.fileCount', 1)).toBe('1 file');
  });

  it('selects the plural form for count !== 1', () => {
    expect(resolvePluralMessage('en', 'incomingBatch.fileCount', 3)).toBe('3 files');
    expect(resolvePluralMessage('en', 'incomingBatch.fileCount', 0)).toBe('0 files');
  });
});
