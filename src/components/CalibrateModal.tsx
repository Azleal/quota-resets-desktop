import { useState } from "react";
import { MESSAGES, type Locale } from "../lib/i18n";
import type { AccountView } from "../types";

export interface CalibrateModalProps {
  account: AccountView;
  locale: Locale;
  onSubmit: (input: {
    accountId: string;
    windowStartedAt: string | null;
    nextResetAt: string | null;
    exhausted: boolean;
  }) => Promise<void>;
  onClose: () => void;
}

function toLocalInputValue(iso: string | null): string {
  if (!iso) return "";
  const ms = Date.parse(iso);
  if (!Number.isFinite(ms)) return "";
  const dt = new Date(ms - new Date(ms).getTimezoneOffset() * 60_000);
  return dt.toISOString().slice(0, 16);
}

function fromLocalInputValue(val: string): string | null {
  if (!val.trim()) return null;
  const ms = Date.parse(val);
  return Number.isFinite(ms) ? new Date(ms).toISOString() : null;
}

export function CalibrateModal({ account, locale, onSubmit, onClose }: CalibrateModalProps) {
  const t = MESSAGES[locale];
  const [started, setStarted] = useState(toLocalInputValue(account.windowStartedAt));
  const [nextReset, setNextReset] = useState(toLocalInputValue(account.nextResetAt));
  const [exhausted, setExhausted] = useState(account.exhausted);

  async function handleSave(e: React.FormEvent) {
    e.preventDefault();
    await onSubmit({
      accountId: account.id,
      windowStartedAt: fromLocalInputValue(started),
      nextResetAt: fromLocalInputValue(nextReset),
      exhausted,
    });
    onClose();
  }

  return (
    <div className="modal-backdrop" role="dialog" aria-modal="true">
      <form className="modal-card" onSubmit={handleSave}>
        <h3>
          {t.calibrateBtn} · {account.alias}
        </h3>
        <div className="form-grid">
          <label className="field-label">
            <span>{locale === "zh" ? "窗口起始时间" : "Window Started At"}</span>
            <input
              type="datetime-local"
              className="field-input"
              value={started}
              onChange={(e) => setStarted(e.target.value)}
            />
          </label>
          <label className="field-label">
            <span>{locale === "zh" ? "下次预计 Reset（可选）" : "Next Reset At (Optional)"}</span>
            <input
              type="datetime-local"
              className="field-input"
              value={nextReset}
              onChange={(e) => setNextReset(e.target.value)}
            />
          </label>
        </div>
        <label className="check-row" style={{ marginTop: 12 }}>
          <input
            type="checkbox"
            checked={exhausted}
            onChange={(e) => setExhausted(e.target.checked)}
          />
          <span>{locale === "zh" ? "当前额度已耗尽" : "Quota Exhausted"}</span>
        </label>
        <div className="modal-actions">
          <button type="button" className="pill-btn" onClick={onClose}>
            {t.cancelBtn}
          </button>
          <button type="submit" className="primary-btn">
            {t.saveBtn}
          </button>
        </div>
      </form>
    </div>
  );
}
