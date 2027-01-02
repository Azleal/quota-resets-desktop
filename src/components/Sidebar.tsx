import { MESSAGES, type Locale } from "../lib/i18n";
import { hasPendingUpdate, type AppUpdateState } from "../lib/updater";
import {
  IconChevron,
  IconDashboard,
  IconGear,
  IconList,
  IconSliders,
  IconUpgrade,
  IconUsers,
} from "./CardActionIcons";

export type NavTab = "overview" | "accounts" | "templates" | "logs" | "settings";

export interface SidebarProps {
  activeTab: NavTab;
  onSelectTab: (tab: NavTab) => void;
  collapsed: boolean;
  onToggleCollapse: () => void;
  locale: Locale;
  theme: "dark" | "light";
  updateState?: AppUpdateState;
  onOpenUpdate?: () => void;
  onToggleLocale: () => void;
  onToggleTheme: () => void;
  onOpenWebsite: () => void;
}

const NAV_ITEMS = [
  { id: "overview", labelKey: "navOverview", icon: IconDashboard },
  { id: "accounts", labelKey: "navAccounts", icon: IconUsers },
  { id: "templates", labelKey: "navTemplates", icon: IconSliders },
  { id: "logs", labelKey: "navLogs", icon: IconList },
  { id: "settings", labelKey: "navSettings", icon: IconGear },
] as const;

export function Sidebar({
  activeTab,
  onSelectTab,
  collapsed,
  onToggleCollapse,
  locale,
  theme,
  updateState,
  onOpenUpdate,
  onToggleLocale,
  onToggleTheme,
  onOpenWebsite,
}: SidebarProps) {
  const t = MESSAGES[locale];
  const hasUpgrade = hasPendingUpdate(updateState);
  const upgradeTooltip = updateState?.info
    ? `${t.newVersionPrefix} v${updateState.info.version} · ${t.upgradeBadgeTooltip}`
    : t.upgradeBadgeTooltip;
  const upgradeChipLabel =
    updateState?.status === "ready_to_restart"
      ? locale === "zh"
        ? "待重启"
        : "Restart"
      : locale === "zh"
        ? "有更新"
        : "Update";

  return (
    <aside
      className={collapsed ? "sidebar collapsed" : "sidebar"}
      aria-label="Primary Navigation"
    >
      <div className="sidebar-brand">
        <div className="sidebar-brand-left">
          <img
            src="/app-icon.png"
            alt=""
            width={26}
            height={26}
            className="brand-icon"
            aria-hidden="true"
          />
          {!collapsed ? (
            <div className="brand-text">
              <div className="brand-title-row">
                <div className="brand-name">{t.appName}</div>
                {hasUpgrade && onOpenUpdate ? (
                  <button
                    type="button"
                    className="brand-upgrade-btn"
                    aria-label={upgradeTooltip}
                    data-tooltip={upgradeTooltip}
                    data-tooltip-pos="bottom"
                    onClick={onOpenUpdate}
                  >
                    <span className="update-red-dot" aria-hidden="true" />
                    <span>{upgradeChipLabel}</span>
                  </button>
                ) : null}
              </div>
              <div className="brand-sub">{t.appSubtitle}</div>
            </div>
          ) : hasUpgrade && onOpenUpdate ? (
            <button
              type="button"
              className="brand-upgrade-btn collapsed-icon"
              aria-label={upgradeTooltip}
              data-tooltip={upgradeTooltip}
              data-tooltip-align="left"
              onClick={onOpenUpdate}
            >
              <IconUpgrade size={14} />
              <span className="update-red-dot badge-corner" aria-hidden="true" />
            </button>
          ) : null}
        </div>
        <button
          type="button"
          className="icon-btn sidebar-collapse-btn"
          aria-label={collapsed ? t.expandSidebar : t.collapseSidebar}
          data-tooltip={collapsed ? t.expandSidebar : t.collapseSidebar}
          data-tooltip-align={collapsed ? "left" : "right"}
          data-tooltip-pos={collapsed ? undefined : "bottom"}
          onClick={onToggleCollapse}
        >
          <IconChevron direction={collapsed ? "right" : "left"} />
        </button>
      </div>

      <nav className="sidebar-nav">
        {NAV_ITEMS.map(({ id, labelKey, icon: Icon }) => {
          const label = t[labelKey];
          const showSettingsDot = id === "settings" && hasUpgrade;
          return (
            <button
              key={id}
              type="button"
              className={`nav-item ${activeTab === id ? "active" : ""}`}
              aria-current={activeTab === id ? "page" : undefined}
              aria-label={label}
              data-tooltip={
                collapsed ? (showSettingsDot ? `${label} · ${upgradeTooltip}` : label) : undefined
              }
              data-tooltip-align="left"
              onClick={() => onSelectTab(id)}
            >
              <span className="nav-icon-wrap">
                <Icon className="nav-item-icon" />
                {collapsed && showSettingsDot ? (
                  <span
                    className="update-red-dot badge-corner"
                    aria-hidden="true"
                    data-testid="nav-settings-update-dot"
                  />
                ) : null}
              </span>
              {!collapsed ? <span className="nav-item-label">{label}</span> : null}
              {!collapsed && showSettingsDot ? (
                <span
                  className="update-red-dot nav-item-dot"
                  aria-hidden="true"
                  data-testid="nav-settings-update-dot"
                />
              ) : null}
            </button>
          );
        })}
      </nav>

      <div className="sidebar-foot">
        <div className={collapsed ? "sidebar-toggles is-collapsed" : "sidebar-toggles"}>
          <button
            type="button"
            className="ghost-btn"
            data-tooltip={collapsed ? (locale === "zh" ? "切换语言" : "Switch language") : undefined}
            data-tooltip-align="left"
            onClick={onToggleLocale}
          >
            {locale === "zh" ? "EN" : "中"}
          </button>
          {!collapsed ? (
            <button type="button" className="ghost-btn" onClick={onToggleTheme}>
              {theme === "light" ? (locale === "zh" ? "深色" : "Dark") : locale === "zh" ? "浅色" : "Light"}
            </button>
          ) : null}
        </div>
        {!collapsed ? (
          <button type="button" className="link-btn sidebar-ext" onClick={onOpenWebsite}>
            {t.openWebsite}
          </button>
        ) : null}
      </div>
    </aside>
  );
}
