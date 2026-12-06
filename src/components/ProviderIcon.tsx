import type { ProviderId } from "../types";

export function ProviderIcon({
  providerId,
  color,
  size = 20,
}: {
  providerId: ProviderId;
  color?: string;
  size?: number;
}) {
  const wrapStyle = {
    display: "inline-flex",
    alignItems: "center",
    justifyContent: "center",
    color,
    flexShrink: 0,
  } as const;

  switch (providerId) {
    case "claude":
      return (
        <span style={wrapStyle}>
          <svg width={size} height={size} viewBox="0 0 24 24" fill="none" aria-hidden="true">
            <path
              d="M12 2.5L13.8 8.8L19.6 5.4L15.6 10.6L21.5 12L15.6 13.4L19.6 18.6L13.8 15.2L12 21.5L10.2 15.2L4.4 18.6L8.4 13.4L2.5 12L8.4 10.6L4.4 5.4L10.2 8.8L12 2.5Z"
              stroke="currentColor"
              strokeWidth="1.6"
              strokeLinejoin="round"
            />
          </svg>
        </span>
      );
    case "codex":
      return (
        <span style={wrapStyle}>
          <svg width={size} height={size} viewBox="0 0 24 24" fill="none" aria-hidden="true">
            <rect x="2" y="2" width="20" height="20" rx="6" stroke="currentColor" strokeWidth="1.8" />
            <path d="M8.5 9L5.5 12L8.5 15M15.5 9L18.5 12L15.5 15M13 8L11 16" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" />
          </svg>
        </span>
      );
    case "agy":
      return (
        <span style={wrapStyle}>
          <svg width={size} height={size} viewBox="0 0 24 24" fill="none" aria-hidden="true">
            <circle cx="12" cy="12" r="9.5" stroke="currentColor" strokeWidth="1.8" />
            <path d="M7.5 13.5C9.5 8.5 14.5 7 17 11.5C14.8 11 11.8 12.2 10.2 15.5" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" />
          </svg>
        </span>
      );
    case "grok":
      return (
        <span style={wrapStyle}>
          <svg width={size} height={size} viewBox="0 0 24 24" fill="none" aria-hidden="true">
            <circle cx="12" cy="12" r="9" stroke="currentColor" strokeWidth="1.8" />
            <path d="M8 16L16 8M13.5 8H16V10.5" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" />
          </svg>
        </span>
      );
  }
}
