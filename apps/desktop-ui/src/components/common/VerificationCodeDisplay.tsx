import { useI18n } from '../../i18n/useI18n';

export interface VerificationCodeDisplayProps {
  /** Exactly six digits, no separators. */
  readonly code: string;
}

/**
 * Six-digit verification code display (docs/07 §3.3, §5): grouped visually
 * as two triplets for readability, but exposed to assistive technology as
 * six individually-spelled digits via `aria-label` (docs/07 §5: "verification
 * code is grouped visually but read as six digits").
 */
export function VerificationCodeDisplay({ code }: VerificationCodeDisplayProps) {
  const { t } = useI18n();
  const digits = code.padStart(6, '0').slice(0, 6);
  const first = digits.slice(0, 3);
  const second = digits.slice(3, 6);
  const spelledOut = digits.split('').join(' ');

  return (
    <p
      className="otx-verification-code"
      aria-label={t('verification.codeAriaLabel', { groupedDigits: spelledOut })}
    >
      <span aria-hidden="true">{first}</span>
      <span className="otx-verification-code__gap" aria-hidden="true"> </span>
      <span aria-hidden="true">{second}</span>
    </p>
  );
}
