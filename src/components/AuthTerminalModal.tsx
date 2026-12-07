import { useEffect, useRef, useState } from "react";
import { FitAddon } from "@xterm/addon-fit";
import { Terminal } from "@xterm/xterm";
import "@xterm/xterm/css/xterm.css";
import { listen } from "@tauri-apps/api/event";
import { MESSAGES, type Locale } from "../lib/i18n";
import { isTauriRuntime, type DesktopApi } from "../lib/tauri";
import type { AccountView, AuthSessionInfo, DashboardSnapshot } from "../types";

export interface AuthTerminalModalProps {
  account: AccountView;
  locale: Locale;
  api: DesktopApi;
  onVerified: (dashboard: DashboardSnapshot, summary: string) => void;
  onClose: () => void;
}

interface AuthOutputPayload {
  accountId: string;
  data: string;
}

interface AuthExitPayload {
  accountId: string;
  exitCode: number | null;
}

export function AuthTerminalModal({
  account,
  locale,
  api,
  onVerified,
  onClose,
}: AuthTerminalModalProps) {
  const t = MESSAGES[locale];
  const hostRef = useRef<HTMLDivElement | null>(null);
  const [sessionInfo, setSessionInfo] = useState<AuthSessionInfo | null>(null);
  const [statusText, setStatusText] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [verifying, setVerifying] = useState(false);

  useEffect(() => {
    let closed = false;
    let sessionStarted = false;
    let term: Terminal | null = null;
    let fitAddon: FitAddon | null = null;
    let resizeObserver: ResizeObserver | null = null;
    let unlistenOut: (() => void) | undefined;
    let unlistenExit: (() => void) | undefined;

    if (hostRef.current && typeof window !== "undefined") {
      try {
        term = new Terminal({
          cursorBlink: true,
          fontFamily:
            '"Menlo", "SF Mono", "Monaco", "DejaVu Sans Mono", "Cascadia Mono", "Consolas", monospace',
          fontSize: 13,
          lineHeight: 1.0,
          letterSpacing: 0,
          scrollback: 3000,
          scrollOnUserInput: true,
          convertEol: false,
          theme: {
            background: "#0d1117",
            foreground: "#e6edf3",
          },
        });
        fitAddon = new FitAddon();
        term.loadAddon(fitAddon);
        term.open(hostRef.current);
        fitAddon.fit();
        term.onData((data) => {
          void api.writeAuthInput(account.id, data).catch(() => undefined);
        });
      } catch {
        term = null;
      }
    }

    const getDims = () => ({
      cols: Math.max(80, term?.cols ?? 110),
      rows: Math.max(30, term?.rows ?? 36),
    });

    if (hostRef.current && typeof ResizeObserver !== "undefined" && term && fitAddon) {
      resizeObserver = new ResizeObserver(() => {
        try {
          fitAddon?.fit();
          if (term && sessionStarted) {
            void api.resizeAuthPty(account.id, term.cols, term.rows).catch(() => undefined);
          }
        } catch {
          // ignore resize noise in headless test environments
        }
      });
      resizeObserver.observe(hostRef.current);
    }

    async function bootSession() {
      // 等待字体与大尺寸弹窗布局稳定后再测算列数/行数，确保 ASCII/Unicode 方块字符与输入光标像素对齐
      try {
        if (typeof document !== "undefined" && "fonts" in document) {
          await Promise.race([
            document.fonts.ready,
            new Promise((resolve) => window.setTimeout(resolve, 120)),
          ]);
        }
      } catch {
        // ignore font loading quirks in test envs
      }
      await new Promise<void>((resolve) => {
        if (typeof requestAnimationFrame === "function") {
          requestAnimationFrame(() => resolve());
        } else {
          resolve();
        }
      });
      try {
        fitAddon?.fit();
      } catch {
        // ignore in jsdom
      }
      const { cols, rows } = getDims();

      // 必须先绑定事件监听器再拉起 PTY，避免错过初始屏幕输出或在快速卸载时泄漏监听器
      if (isTauriRuntime()) {
        const [uOut, uExit] = await Promise.all([
          listen<AuthOutputPayload>("auth-pty-output", (ev) => {
            if (!closed && ev.payload.accountId === account.id) {
              term?.write(ev.payload.data);
            }
          }),
          listen<AuthExitPayload>("auth-pty-exit", (ev) => {
            if (!closed && ev.payload.accountId === account.id) {
              setStatusText(
                locale === "zh"
                  ? `登录进程已退出 (code=${ev.payload.exitCode ?? "?"})，请点击「${t.authFinishBtn}」刷新额度状态。`
                  : `Auth process exited (code=${ev.payload.exitCode ?? "?"}). Click "${t.authFinishBtn}" to verify.`,
              );
            }
          }),
        ]);
        if (closed) {
          uOut();
          uExit();
          return;
        }
        unlistenOut = uOut;
        unlistenExit = uExit;
      }

      try {
        const info = await api.startAuthSession(account.id, cols, rows);
        sessionStarted = true;
        if (closed) {
          void api.closeAuthSession(account.id).catch(() => undefined);
          return;
        }
        setSessionInfo(info);
        window.setTimeout(() => {
          if (closed || !term || !fitAddon) return;
          try {
            fitAddon.fit();
            void api.resizeAuthPty(account.id, term.cols, term.rows).catch(() => undefined);
          } catch {
            // ignore
          }
        }, 80);
      } catch (err) {
        if (!closed) {
          setError(err instanceof Error ? err.message : String(err));
        }
      }
    }

    void bootSession();

    return () => {
      closed = true;
      resizeObserver?.disconnect();
      unlistenOut?.();
      unlistenExit?.();
      term?.dispose();
      if (sessionStarted) {
        void api.closeAuthSession(account.id).catch(() => undefined);
      }
    };
  }, [account.id, api, locale, t.authFinishBtn]);

  async function handleVerify() {
    setVerifying(true);
    setError(null);
    try {
      await api.closeAuthSession(account.id).catch(() => undefined);
      const res = await api.probeAccountUsage(account.id);
      onVerified(res.dashboard, res.summary);
      onClose();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setVerifying(false);
    }
  }

  return (
    <div className="modal-backdrop" role="dialog" aria-modal="true" aria-label={t.authModalTitle}>
      <div className="modal-card auth-terminal-card">
        <div className="modal-head-row">
          <div>
            <h2>{t.authModalTitle}</h2>
            <p className="hint-text">
              <strong>{account.alias}</strong> ·{" "}
              {sessionInfo ? (
                <code>
                  {sessionInfo.program} {sessionInfo.args.join(" ")}
                </code>
              ) : (
                <span>{account.providerId}</span>
              )}
            </p>
          </div>
          <span className="status-pill status-unknown">Auth-Only PTY</span>
        </div>

        <p className="hint-text" style={{ marginBottom: 10 }}>
          {t.authModalHint}
        </p>

        {error ? <div className="error-box">{error}</div> : null}
        {statusText ? (
          <p className="hint-text" style={{ marginBottom: 8 }}>
            {statusText}
          </p>
        ) : null}

        <div className="xterm-frame">
          <div ref={hostRef} className="xterm-host" data-testid="auth-xterm-host" />
        </div>

        {verifying ? (
          <div className="verifying-banner" role="status" aria-live="polite">
            <span className="spinner-dot" aria-hidden="true" />
            <span>
              {locale === "zh"
                ? "正在通过官方 CLI /usage 拉取账号邮箱、订阅档位与最新余量（约需 5–8 秒）..."
                : "Probing official CLI /usage for email, subscription tier, and quota (5–8s)..."}
            </span>
          </div>
        ) : null}

        <div className="modal-actions">
          <button
            type="button"
            className="pill-btn"
            disabled={verifying}
            onClick={() => {
              void api.closeAuthSession(account.id).catch(() => undefined);
              onClose();
            }}
          >
            {t.cancelBtn}
          </button>
          <button
            type="button"
            className="primary-btn"
            disabled={verifying}
            onClick={() => void handleVerify()}
          >
            {verifying ? (
              <span className="btn-inline-loading">
                <span className="spinner-dot" aria-hidden="true" />
                {locale === "zh" ? "验证探测中..." : "Verifying & Probing..."}
              </span>
            ) : (
              t.authFinishBtn
            )}
          </button>
        </div>
      </div>
    </div>
  );
}
