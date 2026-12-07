import { MESSAGES, type Locale } from "../lib/i18n";
import type { AppUpdateState } from "../lib/updater";

export interface UpdateModalProps {
  updateState: AppUpdateState;
  locale: Locale;
  onDownloadInstall: () => void;
  onRelaunch: () => void;
  onOpenReleases: () => void;
  onClose: () => void;
}

function formatBytesMb(bytes: number): string {
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

export function UpdateModal({
  updateState,
  locale,
  onDownloadInstall,
  onRelaunch,
  onOpenReleases,
  onClose,
}: UpdateModalProps) {
  const t = MESSAGES[locale];
  const info = updateState.info;
  if (!info) return null;

  const isDownloading = updateState.status === "downloading";
  const isReady = updateState.status === "ready_to_restart";
  const pct = updateState.progressPct ?? 0;

  return (
    <div className="modal-backdrop" role="dialog" aria-modal="true" aria-label={t.updateModalTitle}>
      <div className="modal-card modal-spacious">
        <div className="modal-head-row">
          <div>
            <h3 style={{ margin: 0 }}>
              {locale === "zh"
                ? `发现新版本 v${info.version}`
                : `New Version Available: v${info.version}`}
            </h3>
            <p className="hint-text" style={{ marginTop: 4 }}>
              {locale === "zh"
                ? `当前版本 v${info.currentVersion}${info.date ? ` · 发布于 ${info.date.slice(0, 10)}` : ""}`
                : `Current v${info.currentVersion}${info.date ? ` · Released ${info.date.slice(0, 10)}` : ""}`}
            </p>
          </div>
          <span className="tier-badge tabular">v{info.version}</span>
        </div>

        {info.body ? (
          <div className="log-detail-block">
            <div className="log-detail-label">{locale === "zh" ? "更新说明" : "Release Notes"}</div>
            <pre className="log-detail-pre update-notes-pre">{info.body}</pre>
          </div>
        ) : null}

        {isDownloading || isReady ? (
          <div className="update-progress-wrap">
            <div className="template-select-head">
              <span className="hint-text">
                {isReady
                  ? locale === "zh"
                    ? "安装包校验完成，重启即可生效"
                    : "Update verified and ready to install"
                  : locale === "zh"
                    ? `正在下载更新包... ${pct}%`
                    : `Downloading update... ${pct}%`}
              </span>
              {updateState.totalBytes ? (
                <span className="table-sub-muted tabular">
                  {formatBytesMb(updateState.downloadedBytes)} / {formatBytesMb(updateState.totalBytes)}
                </span>
              ) : null}
            </div>
            <div className="update-progress-track" aria-hidden="true">
              <div className="update-progress-fill" style={{ width: `${isReady ? 100 : pct}%` }} />
            </div>
          </div>
        ) : null}

        {updateState.error ? (
          <div className="error-box" role="alert" style={{ marginTop: 12 }}>
            {updateState.error}
          </div>
        ) : null}

        <div className="modal-actions">
          <button
            type="button"
            className="pill-btn"
            style={{ marginRight: "auto" }}
            onClick={onOpenReleases}
          >
            {t.openReleasesBtn}
          </button>
          <button type="button" className="pill-btn" disabled={isDownloading} onClick={onClose}>
            {locale === "zh" ? "稍后更新" : "Later"}
          </button>
          {isReady ? (
            <button type="button" className="primary-btn" onClick={onRelaunch}>
              {t.restartToUpdateBtn}
            </button>
          ) : (
            <button
              type="button"
              className="primary-btn"
              disabled={isDownloading}
              onClick={onDownloadInstall}
            >
              {isDownloading ? t.downloadingUpdateBtn : t.downloadAndUpdateBtn}
            </button>
          )}
        </div>
      </div>
    </div>
  );
}
