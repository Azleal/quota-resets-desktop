import { useCallback, useEffect, useRef, useState } from "react";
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

const MAX_PTY_WRITE_BYTES = 2048;

function splitUtf8Chunks(input: string, maxBytes: number): string[] {
  const encoder = new TextEncoder();
  if (encoder.encode(input).length <= maxBytes) {
    return [input];
  }
  const chunks: string[] = [];
  let current = "";
  let currentBytes = 0;
  for (const ch of input) {
    const chBytes = encoder.encode(ch).length;
    if (currentBytes + chBytes > maxBytes && current.length > 0) {
      chunks.push(current);
      current = ch;
      currentBytes = chBytes;
    } else {
      current += ch;
      currentBytes += chBytes;
    }
  }
  if (current.length > 0) chunks.push(current);
  return chunks;
}

export function AuthTerminalModal({
  account,
  locale,
  api,
  onVerified,
  onClose,
}: AuthTerminalModalProps) {
  const t = MESSAGES[locale];
  const localeRef = useRef<Locale>(locale);
  localeRef.current = locale;
  const hostRef = useRef<HTMLDivElement | null>(null);
  const [sessionInfo, setSessionInfo] = useState<AuthSessionInfo | null>(null);
  const [statusText, setStatusText] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [verifying, setVerifying] = useState(false);
  const [ptyClosed, setPtyClosed] = useState(false);
  const ptyClosedRef = useRef(false);
  const [sessionNonce, setSessionNonce] = useState(0);
  const writeChainRef = useRef<Promise<void>>(Promise.resolve());
  const closeInFlightRef = useRef<Promise<void> | null>(null);

  function markPtyClosed(closedFlag: boolean) {
    ptyClosedRef.current = closedFlag;
    setPtyClosed(closedFlag);
  }

  const closePtyOnce = useCallback((): Promise<void> => {
    if (closeInFlightRef.current) {
      return closeInFlightRef.current;
    }
    if (ptyClosedRef.current) {
      return Promise.resolve();
    }
    markPtyClosed(true);
    const pending = api
      .closeAuthSession(account.id)
      .catch(() => undefined)
      .finally(() => {
        if (closeInFlightRef.current === pending) {
          closeInFlightRef.current = null;
        }
      });
    closeInFlightRef.current = pending;
    return pending;
  }, [account.id, api]);

  useEffect(() => {
    let closed = false;
    let sessionStarted = false;
    markPtyClosed(false);
    setSessionInfo(null);
    setStatusText(null);
    writeChainRef.current = Promise.resolve();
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
        term.focus();
        term.onData((data) => {
          writeChainRef.current = writeChainRef.current.then(async () => {
            if (closed || ptyClosedRef.current) return;
            try {
              for (const chunk of splitUtf8Chunks(data, MAX_PTY_WRITE_BYTES)) {
                if (closed || ptyClosedRef.current) return;
                await api.writeAuthInput(account.id, chunk);
              }
            } catch (err) {
              if (!closed && !ptyClosedRef.current) {
                setError(err instanceof Error ? err.message : String(err));
              }
            }
          });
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
      if (closed) return;
      await new Promise<void>((resolve) => {
        if (typeof requestAnimationFrame === "function") {
          requestAnimationFrame(() => resolve());
        } else {
          resolve();
        }
      });
      if (closed) return;
      try {
        fitAddon?.fit();
      } catch {
        // ignore in jsdom
      }
      const { cols, rows } = getDims();

      try {
        if (closeInFlightRef.current) {
          await closeInFlightRef.current.catch(() => undefined);
          if (closed) return;
        }
        // 必须先绑定事件监听器再拉起 PTY，避免错过初始屏幕输出或在快速卸载时泄漏监听器
        if (isTauriRuntime()) {
          const results = await Promise.allSettled([
            listen<AuthOutputPayload>("auth-pty-output", (ev) => {
              if (!closed && ev.payload.accountId === account.id) {
                term?.write(ev.payload.data);
              }
            }),
            listen<AuthExitPayload>("auth-pty-exit", (ev) => {
              if (!closed && ev.payload.accountId === account.id) {
                markPtyClosed(true);
                const curLoc = localeRef.current;
                setStatusText(
                  curLoc === "zh"
                    ? `登录进程已退出 (code=${ev.payload.exitCode ?? "?"})，请点击「${MESSAGES[curLoc].authFinishBtn}」刷新额度状态。`
                    : `Auth process exited (code=${ev.payload.exitCode ?? "?"}). Click "${MESSAGES[curLoc].authFinishBtn}" to verify.`,
                );
              }
            }),
          ]);
          const rejected = results.find((r) => r.status === "rejected");
          if (rejected || closed) {
            for (const r of results) {
              if (r.status === "fulfilled") r.value();
            }
            if (rejected && rejected.status === "rejected") throw rejected.reason;
            return;
          }
          if (results[0]?.status === "fulfilled") unlistenOut = results[0].value;
          if (results[1]?.status === "fulfilled") unlistenExit = results[1].value;
        }

        const info = await api.startAuthSession(account.id, cols, rows);
        sessionStarted = true;
        if (closed) {
          void closePtyOnce();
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
          markPtyClosed(true);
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
        void closePtyOnce();
      }
    };
  }, [account.id, api, closePtyOnce, sessionNonce]);

  async function handleVerify() {
    setVerifying(true);
    setError(null);
    try {
      await closePtyOnce();
      const res = await api.probeAccountUsage(account.id);
      onVerified(res.dashboard, res.summary);
      onClose();
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      setError(`${msg} — ${t.authClosedRetryHint}`);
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
          <span className="status-pill status-unknown">{t.authPtyBadge}</span>
        </div>

        <p className="hint-text" style={{ marginBottom: 10 }}>
          {t.authModalHint}
        </p>

        {error ? (
          <div className="error-box" role="alert">
            {error}
          </div>
        ) : null}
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
              void closePtyOnce();
              onClose();
            }}
          >
            {t.cancelBtn}
          </button>
          {ptyClosed && !verifying ? (
            <button
              type="button"
              className="pill-btn"
              onClick={() => {
                setError(null);
                setSessionNonce((n) => n + 1);
              }}
            >
              {t.authReconnectBtn}
            </button>
          ) : null}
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
