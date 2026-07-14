import en from '../locales/en.json';
import ko from '../locales/ko.json';

/**
 * i18n approach (deliberately hand-rolled, not i18next/react-i18next):
 *
 * The app only ships two flat, fully-static locale catalogs and needs
 * `{{param}}` interpolation plus a one-/other- plural split (English) — no
 * async namespace loading, no ICU MessageFormat, no runtime language packs.
 * A ~40-line typed key-lookup hook covers that completely, keeps the
 * dependency graph smaller, and lets `MessageKey` be a literal union derived
 * directly from en.json so a typo in a component is a TypeScript error
 * instead of a silent missing-key fallback. If richer i18n features (RTL
 * pluralization tables, date/number formatting per locale, lazy-loaded
 * namespaces) become necessary, migrate to react-i18next then.
 */

export const SUPPORTED_LOCALES = ['en', 'ko'] as const;
export type Locale = (typeof SUPPORTED_LOCALES)[number];

export const DEFAULT_LOCALE: Locale = 'en';

export const messagesByLocale: Record<Locale, Record<string, string>> = {
  en,
  ko,
};

/** Every valid lookup key, derived from the English catalog (the source of truth). */
export type MessageKey = keyof typeof en;

export type MessageParams = Readonly<Record<string, string | number>>;

function interpolate(template: string, params?: MessageParams): string {
  if (!params) {
    return template;
  }
  return template.replace(/\{\{\s*(\w+)\s*\}\}/g, (match, paramName: string) => {
    const value = params[paramName];
    return value === undefined ? match : String(value);
  });
}

/**
 * Resolves `key` in `locale`, falling back to the default locale's string
 * (never to the raw key in production paths) and finally to the key itself
 * only if both catalogs are missing it, which a locale-parity test prevents.
 */
export function resolveMessage(
  locale: Locale,
  key: MessageKey,
  params?: MessageParams,
): string {
  const template =
    messagesByLocale[locale][key] ?? messagesByLocale[DEFAULT_LOCALE][key] ?? key;
  return interpolate(template, params);
}

/** English-style one/other plural key selection, e.g. "incomingBatch.fileCount". */
export function resolvePluralMessage(
  locale: Locale,
  baseKey: string,
  count: number,
  params?: MessageParams,
): string {
  const suffix = count === 1 ? '_one' : '_other';
  const key = `${baseKey}${suffix}` as MessageKey;
  return resolveMessage(locale, key, { count, ...params });
}
