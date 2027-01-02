export type Locale = "zh" | "en";

const ZH = {
  appName: "Quota Resets",
  appSubtitle: "AI 额度周期监测",
  navOverview: "总览看板",
  navAccounts: "多账号隔离",
  navTemplates: "策略模板配置",
  navLogs: "审计日志",
  navSettings: "设置",
  navSettingsAlerts: "通知与探测",
  navSettingsPrefs: "外观与语言",
  navSettingsAbout: "关于",
  navNotifications: "通知与探测",
  collapseSidebar: "收起菜单栏",
  expandSidebar: "展开菜单栏",
  doubleClickRenameHint: "双击修改备注名称",
  renameEmptyErr: "备注名称不能为空",
  aliasTooLongErr: "备注名称不能超过 24 个字符",
  dismissToast: "关闭提示",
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
  fixedWeeklyBadge: "固定周期",
  triggerNow: "立即激活",
  triggerNowHint: "当前未命中自动激活时段或策略限制，可点击手动立即激活",
  triggeringLabel: "激活中",
  probeUsageBtn: "刷新余量",
  probeUsageHint: "立刻通过本地 CLI /usage 检测最新余量与订阅档位",
  probingLabel: "探测中",
  authLoginBtn: "登录授权",
  authLoginHint: "打开隔离终端重新登录或切换该槽位账号",
  reauthRequiredBtn: "重新授权",
  reauthHint: "当前独立环境授权已失效，点击打开官方 CLI 登录",
  sessionNeedReauth: "独立环境未登录或会话已失效",
  remaining5hLabel: "5h 余量",
  remainingWeeklyLabel: "周余量",
  remaining5hShort: "5h",
  remainingWeeklyShort: "周",
  unstartedWindow: "未开窗 · 待激活",
  resetsPrefix: "重置",
  lastProbeShort: "探测",
  lastWarmupShort: "激活",
  warmupModelLabel: "预热模型",
  emailPending: "待登录读取",
  tierPending: "待识别",
  tierPendingHint: "完成授权探测后自动识别订阅档位",
  grokResetOnlyLabel: "仅官网 Reset 提醒",
  loadingDashboard: "正在加载 Quota Resets...",
  defaultCircuitReason: "已触发异常熔断保护",
  vendorsTablistLabel: "厂商分类",
  authPtyBadge: "独立授权终端",
  authReconnectBtn: "重新连接终端",
  authClosedRetryHint: "授权终端已关闭且探测未通过，请点击“重新连接终端”重新登录。",
  keepPausedLabel: "保持账号暂停状态（不自动触发）",
  invalidHhmmErr: "定时触发点格式无效，请使用 00:00–23:59 (HH:MM)",
  invalidProbeIntervalErr: "探测间隔必须为 30–3600 的整数秒",
  accountEmailLabel: "登录账号",
  workspaceLabel: "工作区",
  tierUnknownLabel: "隔离环境",
  emptyAccountsHint: "暂无配置账号，请点击右上角「+ 新增账号」添加并连接官方 CLI。",
  authModalTitle: "官方 CLI 授权终端（仅限登录）",
  authModalHint:
    "仅在账号专属隔离目录内拉起官方登录命令（自动持久化各自随机工作区）。完成 OAuth 授权后点击「验证并完成」。",
  authFinishBtn: "验证并完成",
  resetBreakerBtn: "解除熔断",
  isolationDefault: "自动随机隔离",
  addAccountBtn: "+ 新增账号",
  editBtn: "编辑策略",
  editBtnHint: "编辑账号备注与触发策略",
  deleteBtn: "删除",
  saveBtn: "保存",
  cancelBtn: "取消",
  testWebhookBtn: "发送测试通知",
  zeroCustodyNote:
    "安全承诺：软件仅记录账号别名与隔离目录路径，由本地官方 CLI 自行维护授权与会话刷新，绝不读取或存储您的私钥、Cookie 或明文 Token。",
  noLogsYet: "暂无执行日志。",
  tplWorkday: "工作时段预热",
  tplAlways: "全天候即刻滚动（推荐）",
  tplScheduled: "每日固定时刻触发",
  tplNotifyOnly: "仅通知不发消息",
  resetDefaultBtn: "恢复默认",
  reorderBtn: "调整顺序",
  reorderDoneBtn: "保存顺序",
  reorderHint: "拖拽行或点击上下箭头调整顺序，已简化非必要字段以便识别",
  selectAllInCategory: "全选本分类",
  batchManageBtn: "批量操作",
  exitSelectBtn: "完成",
  pauseSelectedBtn: "暂停运行",
  resumeSelectedBtn: "恢复运行",
  statusPausedBadge: "已暂停",
  updateModalTitle: "版本更新",
  checkUpdateBtn: "检查更新",
  checkingUpdateBtn: "检查中...",
  downloadAndUpdateBtn: "下载并安装",
  downloadingUpdateBtn: "下载中...",
  restartToUpdateBtn: "立即重启生效",
  openReleasesBtn: "GitHub Releases ↗",
  openIssuesBtn: "问题反馈 ↗",
  copyDiagnosticsBtn: "复制诊断",
  diagnosticsCopiedToast: "已复制脱敏诊断信息",
  feedbackRowTitle: "问题反馈与建议",
  feedbackRowDesc: "前往 GitHub Issues 提交 Bug 或建议；可先复制脱敏环境摘要（不含账号、路径或 Token）。",
  upgradeBadgeTooltip: "发现新版本，点击即可升级",
  upgradeBtnLabel: "有新版本可升级",
  newVersionPrefix: "发现新版本",
  updateDetailsLabel: "升级版本信息",
  upToDateToast: "当前已是最新版本",
  templatesScheduleScopeTip:
    "策略模板中的时段、仅工作日与固定触发点仅对 5 小时窗口生效；当周额度刷新进入新周期且未开窗时，将不受模板时间限制立即开窗以最大化周额度利用。",
  retryBackoffPrefix: "退避重试中",
  nextHalfOpenPrefix: "下次自动试探",
  probeFailPrefix: "连续探测失败",
  telemetryTitle: "匿名安装与版本统计",
  telemetryDesc:
    "仅发送随机安装哈希、系统/架构与版本号，用于统计总安装量与版本分布；零账号、零邮箱、零 CLI 数据，可随时关闭。",
  telemetryOnLabel: "已开启",
  telemetryOffLabel: "已关闭",
  resetDuePendingRefresh: "已到重置时间 · 待刷新",
  weeklyDepletedNo5h: "周额度已耗尽",
} as const;

export type MsgKey = keyof typeof ZH;

const EN: Record<MsgKey, string> = {
  appName: "Quota Resets",
  appSubtitle: "AI Quota Cycle Monitor",
  navOverview: "Overview",
  navAccounts: "Accounts",
  navTemplates: "Strategy Templates",
  navLogs: "Audit Logs",
  navSettings: "Settings",
  navSettingsAlerts: "Alerts & Probe",
  navSettingsPrefs: "Appearance & Language",
  navSettingsAbout: "About",
  navNotifications: "Alerts & Probe",
  collapseSidebar: "Collapse sidebar",
  expandSidebar: "Expand sidebar",
  doubleClickRenameHint: "Double-click to rename alias",
  renameEmptyErr: "Alias cannot be empty",
  aliasTooLongErr: "Alias must be 24 characters or fewer",
  dismissToast: "Dismiss notification",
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
  fixedWeeklyBadge: "Fixed Weekly",
  triggerNow: "Trigger Now",
  triggerNowHint: "Outside configured active hours or auto-schedule blocked — click to trigger manually",
  triggeringLabel: "Triggering",
  probeUsageBtn: "Refresh",
  probeUsageHint: "Run local CLI /usage immediately to refresh quota & plan tier",
  probingLabel: "Probing",
  authLoginBtn: "Auth Login",
  authLoginHint: "Open isolated terminal to re-login or switch this account slot",
  reauthRequiredBtn: "Re-auth Required",
  reauthHint: "Session missing or expired for this isolated profile — click to sign in",
  sessionNeedReauth: "Not signed in or session expired for this profile",
  remaining5hLabel: "5h Left",
  remainingWeeklyLabel: "Weekly",
  remaining5hShort: "5h",
  remainingWeeklyShort: "Wk",
  unstartedWindow: "Unstarted · Ready",
  resetsPrefix: "Resets",
  lastProbeShort: "Probe",
  lastWarmupShort: "Warmup",
  warmupModelLabel: "Warmup model",
  emailPending: "Pending login",
  tierPending: "Auto",
  tierPendingHint: "Plan tier is detected automatically after login & /usage probe",
  grokResetOnlyLabel: "Official Reset Notice Only",
  loadingDashboard: "Loading Quota Resets...",
  defaultCircuitReason: "Circuit breaker active",
  vendorsTablistLabel: "Vendors",
  authPtyBadge: "Auth-Only PTY",
  authReconnectBtn: "Reconnect PTY",
  authClosedRetryHint: "Auth terminal closed and verification failed. Click Reconnect PTY to sign in again.",
  keepPausedLabel: "Keep account paused (skip auto warmup)",
  invalidHhmmErr: "Invalid scheduled time slot; use 00:00–23:59 (HH:MM)",
  invalidProbeIntervalErr: "Probe interval must be an integer between 30 and 3600 seconds",
  accountEmailLabel: "Account",
  workspaceLabel: "Workspace",
  tierUnknownLabel: "Isolated Profile",
  emptyAccountsHint: "No accounts configured yet. Click \"+ Add Account\" to connect your CLI profiles.",
  authModalTitle: "Official CLI Auth (Login Only)",
  authModalHint:
    "Runs only the official vendor login inside this account's isolated directory and persistent sandbox workspace. Click Verify & Finish once signed in.",
  authFinishBtn: "Verify & Finish",
  resetBreakerBtn: "Reset Breaker",
  isolationDefault: "Auto Isolated",
  addAccountBtn: "+ Add Account",
  editBtn: "Edit Policy",
  editBtnHint: "Edit account alias and trigger schedule",
  deleteBtn: "Delete",
  saveBtn: "Save",
  cancelBtn: "Cancel",
  testWebhookBtn: "Test Webhook",
  zeroCustodyNote:
    "Zero Credential Custody: Only aliases and isolated directory paths are stored. Official CLIs handle OAuth & sessions locally without exposing private keys or cookies.",
  noLogsYet: "No audit logs recorded yet.",
  tplWorkday: "Workday Pre-warm",
  tplAlways: "Always Rolling (24/7 Recommended)",
  tplScheduled: "Fixed Daily Times",
  tplNotifyOnly: "Notify Only",
  resetDefaultBtn: "Reset Default",
  reorderBtn: "Reorder",
  reorderDoneBtn: "Save Order",
  reorderHint: "Drag rows or use arrow controls to reorder; metrics hidden for quick scanning",
  selectAllInCategory: "Select all",
  batchManageBtn: "Batch Select",
  exitSelectBtn: "Done",
  pauseSelectedBtn: "Pause",
  resumeSelectedBtn: "Resume",
  statusPausedBadge: "Paused",
  updateModalTitle: "Software Update",
  checkUpdateBtn: "Check for Updates",
  checkingUpdateBtn: "Checking...",
  downloadAndUpdateBtn: "Download & Install",
  downloadingUpdateBtn: "Downloading...",
  restartToUpdateBtn: "Restart Now",
  openReleasesBtn: "GitHub Releases ↗",
  openIssuesBtn: "Feedback ↗",
  copyDiagnosticsBtn: "Copy Diagnostics",
  diagnosticsCopiedToast: "Sanitized diagnostics copied",
  feedbackRowTitle: "Feedback & Issues",
  feedbackRowDesc: "Report bugs or feature requests on GitHub Issues with sanitized environment metadata (zero accounts, paths, or tokens).",
  upgradeBadgeTooltip: "Update available — click to upgrade",
  upgradeBtnLabel: "Upgrade available",
  newVersionPrefix: "New Version Available",
  updateDetailsLabel: "Update Details",
  upToDateToast: "Already on the latest version",
  templatesScheduleScopeTip:
    "Template schedules, weekdays-only, and fixed daily times apply only to 5-hour windows. Weekly quota resets open immediately regardless of schedule limits to maximize weekly quota usage.",
  retryBackoffPrefix: "Retry backoff",
  nextHalfOpenPrefix: "Next auto probe",
  probeFailPrefix: "Probe failed",
  telemetryTitle: "Anonymous Install & Version Stats",
  telemetryDesc:
    "Sends only a random install hash, OS/arch, and app version to track installs and version adoption. Zero accounts, emails, or CLI data; turn off anytime.",
  telemetryOnLabel: "On",
  telemetryOffLabel: "Off",
  resetDuePendingRefresh: "Reset due · refreshing",
  weeklyDepletedNo5h: "Weekly quota depleted",
};

export const MESSAGES: Record<Locale, Record<MsgKey, string>> = { zh: ZH, en: EN };

export function formatCountdown(seconds: number | null): string {
  if (seconds === null || seconds < 0) return "--";
  if (seconds === 0) return "0s";
  if (seconds < 60) return `${seconds}s`;
  const mins = Math.floor(seconds / 60);
  const h = Math.floor(mins / 60);
  const m = mins % 60;
  const d = Math.floor(h / 24);
  if (d > 0) return `${d}d ${h % 24}h ${m}m`;
  if (h > 0) return `${h}h ${m}m`;
  return `${m}m`;
}

export function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

export function localizeOutcome(outcome: string, locale: Locale): string {
  if (locale === "en") {
    switch (outcome) {
      case "ok":
        return "OK";
      case "warn":
        return "Warn";
      case "error":
        return "Error";
      case "skipped":
        return "Skipped";
      default:
        return outcome;
    }
  }
  switch (outcome) {
    case "ok":
      return "成功";
    case "warn":
      return "警告";
    case "error":
      return "失败";
    case "skipped":
      return "已跳过";
    default:
      return outcome;
  }
}

export function localizeBackendText(text: string | null, locale: Locale): string | null {
  if (!text || locale === "zh") return text;
  if (text === "策略限制：仅工作日激活（当前周末休眠中）") {
    return "Policy: weekdays only (paused on weekend)";
  }
  const activeHoursMatch = /^策略限制：当前不在活跃时段\s+(.+)$/.exec(text);
  if (activeHoursMatch) {
    return `Policy: outside active hours ${activeHoursMatch[1]}`;
  }
  if (text === "定时模式：等待下一个 HH:MM 触发点") {
    return "Scheduled mode: waiting for next HH:MM slot";
  }
  if (text === "全局处于手动或暂停模式") {
    return "Global mode is manual or paused";
  }
  if (text === "当前账号处于手动/暂停模式") {
    return "Account mode is manual or paused";
  }
  if (text === "CLI 需要重新授权登录") {
    return "CLI requires re-authentication";
  }
  if (text === "仍处于官方限流中，已熔断等待下次 Reset") {
    return "Official rate limit active; circuit broken until next reset";
  }
  const tierMatch = /^(\d+)\s*个模型分档池$/.exec(text);
  if (tierMatch) {
    return `${tierMatch[1]} Model Tiers`;
  }
  const execErrMatch = /^CLI 执行异常，已熔断停机:\s*([\s\S]+)$/.exec(text);
  if (execErrMatch) {
    return `CLI error; circuit breaker tripped: ${execErrMatch[1]}`;
  }
  if (text === "部分模型组仍处于熔断状态") {
    return "Some model groups remain circuit-broken";
  }
  const groupBreakerMatch = /^(?:\[([^\]]+)\]\s*)?连续重试失败，已熔断待自动试探:\s*([\s\S]+)$/.exec(text);
  if (groupBreakerMatch) {
    const scope = groupBreakerMatch[1] ? `[${groupBreakerMatch[1]}] ` : "";
    return `${scope}Retries exhausted; circuit-broken (auto-probe scheduled): ${groupBreakerMatch[2]}`;
  }
  if (text === "测试通知已发送成功") {
    return "Webhook test notification sent";
  }
  return text;
}
