import { useCallback, useMemo, useState } from 'react';
import type { ReactNode } from 'react';
import { I18nContext, type I18nContextValue } from './I18nContext';
import { DEFAULT_LOCALE, resolveMessage, resolvePluralMessage, type Locale } from './messages';

export function I18nProvider({
  children,
  initialLocale = DEFAULT_LOCALE,
}: {
  readonly children: ReactNode;
  readonly initialLocale?: Locale;
}) {
  const [locale, setLocale] = useState<Locale>(initialLocale);

  const t = useCallback<I18nContextValue['t']>(
    (key, params) => resolveMessage(locale, key, params),
    [locale],
  );
  const tPlural = useCallback<I18nContextValue['tPlural']>(
    (baseKey, count, params) => resolvePluralMessage(locale, baseKey, count, params),
    [locale],
  );

  const value = useMemo<I18nContextValue>(
    () => ({ locale, setLocale, t, tPlural }),
    [locale, t, tPlural],
  );

  return <I18nContext.Provider value={value}>{children}</I18nContext.Provider>;
}
