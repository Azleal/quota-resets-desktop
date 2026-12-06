export type Locale = "zh" | "en";

const ZH = {
  appName: "Quota Resets",
  appSubtitle: "桌面智能窗口管家",
  navOverview: "总览看板",
  navAccounts: "多账号隔离",
  navNotifications: "设置与告警",
  navLogs: "审计日志",
  openWebsite: "前往 quota-resets.com ↗",
  modeAuto: "自动激活",
  modeScheduled: "定时激活",
  modeManual: "仅手动",
  modePaused: "已暂停",
  allProviders: "全部厂商",
  statusActiveCounting: "计时滚动中",
  statusReadyIdle: "已就绪 · 待激活",
  statusExhaustedWaiting: "已耗尽 · 等待 Reset",
  statusFixedAuto: "固定周期 · 自动恢复",
  statusUnknown: "待校准时间",
  triggerNow: "立即激活",
  calibrateBtn: "校准窗口",
  probeUsageBtn: "检测 /usage",
  authLoginBtn: "登录授权",
  reauthRequiredBtn: "重新授权",
  sessionNeedReauth: "未登录 / 需重新授权",
  remaining5hLabel: "5h 余量",
  remainingWeeklyLabel: "周余量",
  unstartedWindow: "未开窗 · 待激活",
  accountEmailLabel: "登录账号",
  workspaceLabel: "工作区",
  tierUnknownLabel: "隔离环境",
  emptyAccountsHint: "暂无配置账号，请点击右上角「+ 新增隔离账号」添加并连接官方 CLI。",
  authModalTitle: "官方 CLI 授权终端（仅限登录）",
  authModalHint:
    "仅拉起隔离环境下的官方登录命令（不托管 Token，也不允许作日常对话 REPL）。完成浏览器 OAuth 授权后点击「验证并完成」。",
  authFinishBtn: "验证并完成",
  resetBreakerBtn: "解除熔断",
  officialPulseLabel: "官网兜底参考",
  noPulseYet: "暂无公告时间",
  viewOnWeb: "查看详情 ↗",
  isolationDefault: "默认系统配置",
  addAccountBtn: "+ 新增隔离账号",
  editBtn: "编辑策略",
  deleteBtn: "删除",
  saveBtn: "保存",
  cancelBtn: "取消",
  testWebhookBtn: "发送测试通知",
  zeroCustodyNote:
    "安全承诺：软件仅记录账号别名与隔离目录路径，由本地官方 CLI 自行维护授权与会话刷新，绝不读取或存储您的私钥、Cookie 或明文 Token。",
  noLogsYet: "暂无执行日志。",
  tplWorkday: "工作日早间预热（07:30–21:30）",
  tplAlways: "全天候即刻滚动（推荐）",
  tplScheduled: "每日固定时刻触发",
  tplNotifyOnly: "仅通知不发消息",
} as const;

export type MsgKey = keyof typeof ZH;

const EN: Record<MsgKey, string> = {
  appName: "Quota Resets",
  appSubtitle: "Desktop Window Companion",
  navOverview: "Overview",
  navAccounts: "Accounts",
  navNotifications: "Settings & Alerts",
  navLogs: "Audit Logs",
  openWebsite: "Open quota-resets.com ↗",
  modeAuto: "Auto",
  modeScheduled: "Scheduled",
  modeManual: "Manual",
  modePaused: "Paused",
  allProviders: "All Vendors",
  statusActiveCounting: "Active Counting",
  statusReadyIdle: "Ready · Idle",
  statusExhaustedWaiting: "Exhausted · Waiting",
  statusFixedAuto: "Fixed Schedule · Auto",
  statusUnknown: "Uncalibrated",
  triggerNow: "Trigger Now",
  calibrateBtn: "Calibrate",
  probeUsageBtn: "Probe /usage",
  authLoginBtn: "Auth Login",
  reauthRequiredBtn: "Re-auth Required",
  sessionNeedReauth: "Re-auth Required",
  remaining5hLabel: "5h Left",
  remainingWeeklyLabel: "Weekly",
  unstartedWindow: "Unstarted · Ready",
  accountEmailLabel: "Account",
  workspaceLabel: "Workspace",
  tierUnknownLabel: "Isolated Profile",
  emptyAccountsHint: "No accounts configured yet. Click \"+ Add Account\" to connect your CLI profiles.",
  authModalTitle: "Official CLI Auth (Login Only)",
  authModalHint:
    "Runs only the official vendor login inside this account's isolated directory (no token custody, no general REPL). Click Verify & Finish once signed in.",
  authFinishBtn: "Verify & Finish",
  resetBreakerBtn: "Reset Breaker",
  officialPulseLabel: "Official Fallback",
  noPulseYet: "No timestamp",
  viewOnWeb: "Details ↗",
  isolationDefault: "Default Profile",
  addAccountBtn: "+ Add Account",
  editBtn: "Edit Policy",
  deleteBtn: "Delete",
  saveBtn: "Save",
  cancelBtn: "Cancel",
  testWebhookBtn: "Test Webhook",
  zeroCustodyNote:
    "Zero Credential Custody: Only aliases and isolated directory paths are stored. Official CLIs handle OAuth & sessions locally without exposing private keys or cookies.",
  noLogsYet: "No audit logs recorded yet.",
  tplWorkday: "Workday Pre-warm (07:30–21:30)",
  tplAlways: "Always Rolling (24/7 Recommended)",
  tplScheduled: "Fixed Daily Times",
  tplNotifyOnly: "Notify Only",
};

export const MESSAGES: Record<Locale, Record<MsgKey, string>> = { zh: ZH, en: EN };

export function formatCountdown(seconds: number | null): string {
  if (seconds === null || seconds < 0) return "--";
  if (seconds === 0) return "0m";
  const mins = Math.floor(seconds / 60);
  const h = Math.floor(mins / 60);
  const m = mins % 60;
  const d = Math.floor(h / 24);
  if (d > 0) return `${d}d ${h % 24}h ${m}m`;
  if (h > 0) return `${h}h ${m}m`;
  return `${m}m`;
}
