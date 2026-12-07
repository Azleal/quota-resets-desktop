import type { Locale } from "../lib/i18n";

export interface TimeSelectPairProps {
  activeStart: string;
  activeEnd: string;
  locale: Locale;
  onChangeStart: (hhmm: string) => void;
  onChangeEnd: (hhmm: string) => void;
}

const HOURS = Array.from({ length: 24 }, (_, i) => String(i).padStart(2, "0"));
const BASE_MINUTES = Array.from({ length: 12 }, (_, i) => String(i * 5).padStart(2, "0"));

export function TimeSelectPair({
  activeStart,
  activeEnd,
  locale,
  onChangeStart,
  onChangeEnd,
}: TimeSelectPairProps) {
  const fields = [
    {
      key: "start",
      label: locale === "zh" ? "唤醒起始时间" : "Active Start",
      value: activeStart,
      onChange: onChangeStart,
    },
    {
      key: "end",
      label: locale === "zh" ? "唤醒结束时间" : "Active End",
      value: activeEnd,
      onChange: onChangeEnd,
    },
  ];

  return (
    <div className="form-grid">
      {fields.map((field) => {
        const [rawH = "09", rawM = "00"] = field.value.split(":");
        const curH = /^\d{2}$/.test(rawH) ? rawH : "09";
        const curM = /^\d{2}$/.test(rawM) ? rawM : "00";
        const minutes = BASE_MINUTES.includes(curM)
          ? BASE_MINUTES
          : [...BASE_MINUTES, curM].sort();

        return (
          <div key={field.key} className="field-label" role="group" aria-label={field.label}>
            <span>{field.label}</span>
            <div className="time-select-pair">
              <select
                className="field-input time-select"
                aria-label={`${field.label} ${locale === "zh" ? "时" : "Hour"}`}
                value={curH}
                onChange={(e) => field.onChange(`${e.target.value}:${curM}`)}
              >
                {HOURS.map((h) => (
                  <option key={h} value={h}>
                    {h}
                  </option>
                ))}
              </select>
              <span className="time-select-sep" aria-hidden="true">
                :
              </span>
              <select
                className="field-input time-select"
                aria-label={`${field.label} ${locale === "zh" ? "分" : "Minute"}`}
                value={curM}
                onChange={(e) => field.onChange(`${curH}:${e.target.value}`)}
              >
                {minutes.map((m) => (
                  <option key={m} value={m}>
                    {m}
                  </option>
                ))}
              </select>
            </div>
          </div>
        );
      })}
    </div>
  );
}
