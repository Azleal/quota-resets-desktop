import type { ProviderId } from "../types";

export function formatErrorMessage(err: unknown): string {
  return err instanceof Error ? err.message : String(err);
}

export function formatLocalShortTime(iso: string, locale: "zh" | "en"): string {
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return iso;
  return new Intl.DateTimeFormat(locale === "zh" ? "zh-CN" : "en-US", {
    hour: "2-digit",
    minute: "2-digit",
    hour12: false,
  }).format(date);
}

export function buildAccountId(
  providerId: ProviderId,
  alias: string,
  suffix: string = `${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 6)}`,
): string {
  const slug = alias
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/(^-|-$)/g, "");
  return `${providerId}-${slug || "acc"}-${suffix}`;
}
