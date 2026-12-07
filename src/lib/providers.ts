import type { ProviderId } from "../types";

export interface ProviderUiMeta {
  id: ProviderId;
  displayName: string;
  vendorName: string;
  accentDark: string;
  accentLight: string;
  isolationVarLabel: string;
  suggestedIsolationPrefix: string;
  supportsAutoWarmup: boolean;
  detailUrl: string;
}

export const PROVIDER_META_LIST: readonly ProviderUiMeta[] = [
  {
    id: "agy",
    displayName: "Google Antigravity",
    vendorName: "Google DeepMind",
    accentDark: "#a78bfa",
    accentLight: "#7c3aed",
    isolationVarLabel: "Isolated HOME / Workspace",
    suggestedIsolationPrefix: "~/.quota-resets-desktop/profiles/agy/",
    supportsAutoWarmup: true,
    detailUrl: "https://quota-resets.com/providers/agy",
  },
  {
    id: "codex",
    displayName: "OpenAI Codex",
    vendorName: "OpenAI",
    accentDark: "#fafafa",
    accentLight: "#0f0f0f",
    isolationVarLabel: "CODEX_HOME",
    suggestedIsolationPrefix: "~/.quota-resets-desktop/profiles/codex/",
    supportsAutoWarmup: true,
    detailUrl: "https://quota-resets.com/providers/codex",
  },
  {
    id: "grok",
    displayName: "xAI Grok",
    vendorName: "xAI",
    accentDark: "#a1a1aa",
    accentLight: "#52525b",
    isolationVarLabel: "仅官网 Reset 提醒",
    suggestedIsolationPrefix: "",
    supportsAutoWarmup: false,
    detailUrl: "https://quota-resets.com/providers/grok",
  },
  {
    id: "claude",
    displayName: "Claude Code",
    vendorName: "Anthropic",
    accentDark: "#e08b6d",
    accentLight: "#d97757",
    isolationVarLabel: "CLAUDE_CONFIG_DIR",
    suggestedIsolationPrefix: "~/.quota-resets-desktop/profiles/claude/",
    supportsAutoWarmup: true,
    detailUrl: "https://quota-resets.com/providers/claude",
  },
];

export const PROVIDER_META_MAP: Record<ProviderId, ProviderUiMeta> = Object.fromEntries(
  PROVIDER_META_LIST.map((meta) => [meta.id, meta]),
) as Record<ProviderId, ProviderUiMeta>;
