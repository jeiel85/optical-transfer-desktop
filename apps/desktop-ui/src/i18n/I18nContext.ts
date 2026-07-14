import { createContext } from 'react';
import type { Locale, MessageKey, MessageParams } from './messages';

export interface I18nContextValue {
  readonly locale: Locale;
  readonly setLocale: (locale: Locale) => void;
  readonly t: (key: MessageKey, params?: MessageParams) => string;
  readonly tPlural: (baseKey: string, count: number, params?: MessageParams) => string;
}

export const I18nContext = createContext<I18nContextValue | null>(null);
