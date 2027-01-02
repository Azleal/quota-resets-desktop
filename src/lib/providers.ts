import type { ProviderId } from "../types";
import { WEBSITE_BASE_URL } from "./constants";

export interface ProviderUiMeta {
  id: ProviderId;
  displayName: string;
  vendorName: string;
  accentDark: string;
  accentLight: string;
  glowDark: string;
  glowLight: string;
  isolationVarLabel: string;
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
    glowDark: "#a78bfa",
    glowLight: "#7c3aed",
    isolationVarLabel: "Isolated HOME / Workspace",
    supportsAutoWarmup: true,
    detailUrl: `${WEBSITE_BASE_URL}/providers/agy`,
  },
  {
    id: "codex",
    displayName: "OpenAI Codex",
    vendorName: "OpenAI",
    accentDark: "#fafafa",
    accentLight: "#0f0f0f",
    glowDark: "#10a37f",
    glowLight: "#10a37f",
    isolationVarLabel: "CODEX_HOME",
    supportsAutoWarmup: true,
    detailUrl: `${WEBSITE_BASE_URL}/providers/codex`,
  },
  {
    id: "grok",
    displayName: "xAI Grok",
    vendorName: "xAI",
    accentDark: "#f4f4f5",
    accentLight: "#18181b",
    glowDark: "#f4f4f5",
    glowLight: "#18181b",
    isolationVarLabel: "Official Reset Notice Only",
    supportsAutoWarmup: false,
    detailUrl: `${WEBSITE_BASE_URL}/providers/grok`,
  },
  {
    id: "claude",
    displayName: "Claude Code",
    vendorName: "Anthropic",
    accentDark: "#e08b6d",
    accentLight: "#d97757",
    glowDark: "#e08b6d",
    glowLight: "#d97757",
    isolationVarLabel: "CLAUDE_CONFIG_DIR",
    supportsAutoWarmup: true,
    detailUrl: `${WEBSITE_BASE_URL}/providers/claude`,
  },
];

export const PROVIDER_META_MAP: Record<ProviderId, ProviderUiMeta> = Object.fromEntries(
  PROVIDER_META_LIST.map((meta) => [meta.id, meta]),
) as Record<ProviderId, ProviderUiMeta>;
