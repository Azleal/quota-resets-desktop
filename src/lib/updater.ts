import { RELEASES_PAGE_URL } from "./constants";
import { isTauriRuntime } from "./tauri";

export { RELEASES_PAGE_URL };

export type UpdateStatus =
  | "idle"
  | "checking"
  | "up_to_date"
  | "available"
  | "downloading"
  | "ready_to_restart"
  | "error";

export interface AvailableUpdateInfo {
  version: string;
  currentVersion: string;
  date?: string;
  body?: string;
  downloadAndInstall: (
    onProgress?: (pct: number | null, downloadedBytes: number, totalBytes: number | null) => void,
  ) => Promise<void>;
}

export interface AppUpdateState {
  status: UpdateStatus;
  info: AvailableUpdateInfo | null;
  progressPct: number | null;
  downloadedBytes: number;
  totalBytes: number | null;
  error: string | null;
  lastCheckedAt?: string | null;
}

export const INITIAL_UPDATE_STATE: AppUpdateState = {
  status: "idle",
  info: null,
  progressPct: null,
  downloadedBytes: 0,
  totalBytes: null,
  error: null,
  lastCheckedAt: null,
};

export function hasPendingUpdate(state?: AppUpdateState | null): boolean {
  return Boolean(
    state?.info &&
      (state.status === "available" ||
        state.status === "downloading" ||
        state.status === "ready_to_restart" ||
        state.status === "error"),
  );
}

export async function checkTauriAppUpdate(): Promise<AvailableUpdateInfo | null> {
  if (!isTauriRuntime()) {
    return null;
  }
  const { check } = await import("@tauri-apps/plugin-updater");
  const update = await check();
  if (!update) {
    return null;
  }
  return {
    version: update.version,
    currentVersion: update.currentVersion,
    date: update.date,
    body: update.body,
    downloadAndInstall: async (onProgress) => {
      let downloaded = 0;
      let total: number | null = null;
      await update.downloadAndInstall((event) => {
        if (event.event === "Started") {
          total = event.data.contentLength ?? null;
          downloaded = 0;
          onProgress?.(total ? 0 : null, 0, total);
        } else if (event.event === "Progress") {
          downloaded += event.data.chunkLength;
          const pct = total && total > 0 ? Math.min(100, Math.round((downloaded / total) * 100)) : null;
          onProgress?.(pct, downloaded, total);
        } else if (event.event === "Finished") {
          onProgress?.(100, total ?? downloaded, total);
        }
      });
    },
  };
}

export async function relaunchTauriApp(): Promise<void> {
  if (!isTauriRuntime()) return;
  const { relaunch } = await import("@tauri-apps/plugin-process");
  await relaunch();
}
