import { MESSAGES, type Locale } from "../lib/i18n";
import {
  IconChevron,
  IconDashboard,
  IconGear,
  IconList,
  IconSliders,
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
  onToggleLocale: () => void;
  onToggleTheme: () => void;
  onOpenWebsite: () => void;
}

const NAV_ITEMS = [
  { id: "overview", labelKey: "navOverview", icon: IconDashboard, bottom: false },
  { id: "accounts", labelKey: "navAccounts", icon: IconUsers, bottom: false },
  { id: "templates", labelKey: "navTemplates", icon: IconSliders, bottom: false },
  { id: "logs", labelKey: "navLogs", icon: IconList, bottom: false },
  { id: "settings", labelKey: "navSettings", icon: IconGear, bottom: true },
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
          data-tooltip-align={collapsed ? "left" : "right"}
          data-tooltip-pos={collapsed ? undefined : "bottom"}
          onClick={onToggleCollapse}
        >
          <IconChevron direction={collapsed ? "right" : "left"} />
        </button>
      </div>

      <nav className="sidebar-nav">
        {NAV_ITEMS.map(({ id, labelKey, icon: Icon, bottom }) => {
          const label = t[labelKey];
          return (
            <button
              key={id}
              type="button"
              className={`nav-item ${bottom ? "nav-item-bottom" : ""} ${activeTab === id ? "active" : ""}`}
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
