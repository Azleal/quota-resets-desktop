interface IconProps {
  size?: number;
  className?: string;
}

export function IconBolt({ size = 13, className }: IconProps) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 16 16"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.7"
      strokeLinecap="round"
      strokeLinejoin="round"
      className={className}
      aria-hidden="true"
    >
      <path d="M9.2 1.5L3.4 9h4.4l-.8 5.5 5.6-7.5H8.2l1-5.5z" />
    </svg>
  );
}

export function IconRefresh({ size = 14, className }: IconProps) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 16 16"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.6"
      strokeLinecap="round"
      strokeLinejoin="round"
      className={className}
      aria-hidden="true"
    >
      <path d="M13.5 8a5.5 5.5 0 1 1-1.35-3.6" />
      <path d="M13.5 2.5v2.8h-2.8" />
    </svg>
  );
}

export function IconKey({ size = 14, className }: IconProps) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 16 16"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.6"
      strokeLinecap="round"
      strokeLinejoin="round"
      className={className}
      aria-hidden="true"
    >
      <circle cx="5.2" cy="10.2" r="3" />
      <path d="M7.5 8l6-6" />
      <path d="M11.5 4l2 2" />
      <path d="M10 5.5l1.5 1.5" />
    </svg>
  );
}

export function IconSliders({ size = 14, className }: IconProps) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 16 16"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.6"
      strokeLinecap="round"
      strokeLinejoin="round"
      className={className}
      aria-hidden="true"
    >
      <path d="M2.5 4.5h11" />
      <path d="M2.5 11.5h11" />
      <circle cx="6" cy="4.5" r="1.6" fill="var(--surface)" />
      <circle cx="10.5" cy="11.5" r="1.6" fill="var(--surface)" />
    </svg>
  );
}

export function IconDashboard({ size = 15, className }: IconProps) {
  return (
    <svg width={size} height={size} viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" className={className} aria-hidden="true">
      <rect x="2" y="2" width="5" height="5" rx="1" />
      <rect x="9" y="2" width="5" height="5" rx="1" />
      <rect x="2" y="9" width="5" height="5" rx="1" />
      <rect x="9" y="9" width="5" height="5" rx="1" />
    </svg>
  );
}

export function IconUsers({ size = 15, className }: IconProps) {
  return (
    <svg width={size} height={size} viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" className={className} aria-hidden="true">
      <circle cx="6" cy="5.5" r="2.3" />
      <path d="M2 13.2c.5-2.1 2-3.2 4-3.2s3.5 1.1 4 3.2" />
      <circle cx="11.5" cy="6" r="1.7" />
      <path d="M11 10.2c1.6.2 2.8 1.2 3.2 3" />
    </svg>
  );
}

export function IconList({ size = 15, className }: IconProps) {
  return (
    <svg width={size} height={size} viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" className={className} aria-hidden="true">
      <path d="M3 4h10M3 8h10M3 12h7" />
    </svg>
  );
}

export function IconGear({ size = 15, className }: IconProps) {
  return (
    <svg width={size} height={size} viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" className={className} aria-hidden="true">
      <circle cx="8" cy="8" r="2.2" />
      <path d="M8 1.8v1.4M8 12.8v1.4M2.6 4.9l1.2.7M12.2 10.4l1.2.7M2.6 11.1l1.2-.7M12.2 5.6l1.2-.7" />
    </svg>
  );
}

export function IconChevron({
  size = 14,
  collapsed = false,
  direction,
  className,
}: {
  size?: number;
  collapsed?: boolean;
  direction?: "left" | "right" | "down";
  className?: string;
}) {
  const resolved = direction ?? (collapsed ? "right" : "left");
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 16 16"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.7"
      strokeLinecap="round"
      strokeLinejoin="round"
      className={className}
      aria-hidden="true"
    >
      {resolved === "down" ? (
        <path d="M4 6l4 4.2L12 6" />
      ) : resolved === "right" ? (
        <path d="M6 3.5L10.5 8 6 12.5" />
      ) : (
        <path d="M10 3.5L5.5 8 10 12.5" />
      )}
    </svg>
  );
}

export function IconUpgrade({ size = 14, className }: IconProps) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 16 16"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.7"
      strokeLinecap="round"
      strokeLinejoin="round"
      className={className}
      aria-hidden="true"
    >
      <circle cx="8" cy="8" r="6" />
      <path d="M8 10.8V5.2M5.5 7.6L8 5.1l2.5 2.5" />
    </svg>
  );
}
