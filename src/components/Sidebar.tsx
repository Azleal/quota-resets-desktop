import { useState } from "react";
import { MESSAGES, type Locale } from "../lib/i18n";
import { IconChevron, IconDashboard, IconGear, IconList, IconUsers } from "./CardActionIcons";

export type NavTab =
  | "overview"
  | "accounts"
  | "logs"
  | "settings-alerts"
  | "settings-preferences";

export interface SidebarProps {
  activeTab: NavTab;
  onSelectTab: (tab: NavTab) => void;
  collapsed: boolean;
  onToggleCollapse: () => void;
  locale: Locale;
  theme: "dark" | "light";
  onToggleLocale: () => void;
  onToggleTheme: () => void;
  onOpenWebsite: () => void;
}

const MAIN_NAV_ITEMS = [
  { id: "overview", labelKey: "navOverview", icon: IconDashboard },
  { id: "accounts", labelKey: "navAccounts", icon: IconUsers },
  { id: "logs", labelKey: "navLogs", icon: IconList },
] as const;

const SETTINGS_SUB_ITEMS = [
  { id: "settings-alerts", labelKey: "navSettingsAlerts" },
  { id: "settings-preferences", labelKey: "navSettingsPrefs" },
] as const;

export function Sidebar({
  activeTab,
  onSelectTab,
  collapsed,
  onToggleCollapse,
  locale,
  theme,
  onToggleLocale,
  onToggleTheme,
  onOpenWebsite,
}: SidebarProps) {
  const t = MESSAGES[locale];
  const [settingsExpanded, setSettingsExpanded] = useState(true);
  const isSettingsActive = activeTab === "settings-alerts" || activeTab === "settings-preferences";

  function handleSettingsGroupClick() {
    if (collapsed) {
      onSelectTab(isSettingsActive ? activeTab : "settings-alerts");
      return;
    }
    if (!isSettingsActive) {
      setSettingsExpanded(true);
      onSelectTab("settings-alerts");
      return;
    }
    setSettingsExpanded((prev) => !prev);
  }

  return (
    <aside
      className={collapsed ? "sidebar collapsed" : "sidebar"}
      aria-label="Primary Navigation"
    >
      <div className="sidebar-brand">
        <div className="sidebar-brand-left">
          <span className="brand-dot" aria-hidden="true" />
          {!collapsed ? (
            <div className="brand-text">
              <div className="brand-name">{t.appName}</div>
              <div className="brand-sub">{t.appSubtitle}</div>
            </div>
          ) : null}
        </div>
        <button
          type="button"
          className="icon-btn sidebar-collapse-btn"
          aria-label={collapsed ? t.expandSidebar : t.collapseSidebar}
          data-tooltip={collapsed ? t.expandSidebar : t.collapseSidebar}
          data-tooltip-align="left"
          onClick={onToggleCollapse}
        >
          <IconChevron direction={collapsed ? "right" : "left"} />
        </button>
      </div>

      <nav className="sidebar-nav">
        {MAIN_NAV_ITEMS.map(({ id, labelKey, icon: Icon }) => {
          const label = t[labelKey];
          return (
            <button
              key={id}
              type="button"
              className={`nav-item ${activeTab === id ? "active" : ""}`}
              aria-current={activeTab === id ? "page" : undefined}
              aria-label={label}
              data-tooltip={collapsed ? label : undefined}
              data-tooltip-align="left"
              onClick={() => onSelectTab(id)}
            >
              <Icon className="nav-item-icon" />
              {!collapsed ? <span className="nav-item-label">{label}</span> : null}
            </button>
          );
        })}

        <div className="nav-group nav-group-bottom">
          <button
            type="button"
            className={`nav-item nav-item-group ${isSettingsActive ? "active" : ""}`}
            aria-expanded={!collapsed ? settingsExpanded : undefined}
            aria-label={t.navSettings}
            data-tooltip={collapsed ? t.navSettings : undefined}
            data-tooltip-align="left"
            onClick={handleSettingsGroupClick}
          >
            <IconGear className="nav-item-icon" />
            {!collapsed ? (
              <>
                <span className="nav-item-label">{t.navSettings}</span>
                <IconChevron
                  className="nav-group-caret"
                  direction={settingsExpanded ? "down" : "right"}
                />
              </>
            ) : null}
          </button>

          {!collapsed && settingsExpanded ? (
            <div className="sidebar-submenu" role="group" aria-label={t.navSettings}>
              {SETTINGS_SUB_ITEMS.map(({ id, labelKey }) => {
                const subLabel = t[labelKey];
                return (
                  <button
                    key={id}
                    type="button"
                    className={`nav-subitem ${activeTab === id ? "active" : ""}`}
                    aria-current={activeTab === id ? "page" : undefined}
                    onClick={() => onSelectTab(id)}
                  >
                    {subLabel}
                  </button>
                );
              })}
            </div>
          ) : null}
        </div>
      </nav>

      <div className="sidebar-foot">
        <div className="sidebar-toggles">
          <button
            type="button"
            className="pill-btn compact"
            data-tooltip={collapsed ? (locale === "zh" ? "切换语言" : "Switch language") : undefined}
            data-tooltip-align="left"
            onClick={onToggleLocale}
          >
            {locale === "zh" ? "EN" : "中"}
          </button>
          {!collapsed ? (
            <button type="button" className="pill-btn compact" onClick={onToggleTheme}>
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
