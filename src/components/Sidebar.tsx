import { MESSAGES, type Locale } from "../lib/i18n";

export type NavTab = "overview" | "accounts" | "templates" | "notifications" | "logs";

export interface SidebarProps {
  activeTab: NavTab;
  onSelectTab: (tab: NavTab) => void;
  locale: Locale;
  theme: "dark" | "light";
  onToggleLocale: () => void;
  onToggleTheme: () => void;
  onOpenWebsite: () => void;
}

const NAV_ITEMS: ReadonlyArray<{ id: NavTab; labelKey: keyof (typeof MESSAGES)["zh"] }> = [
  { id: "overview", labelKey: "navOverview" },
  { id: "accounts", labelKey: "navAccounts" },
  { id: "templates", labelKey: "navTemplates" },
  { id: "notifications", labelKey: "navNotifications" },
  { id: "logs", labelKey: "navLogs" },
];

export function Sidebar({
  activeTab,
  onSelectTab,
  locale,
  theme,
  onToggleLocale,
  onToggleTheme,
  onOpenWebsite,
}: SidebarProps) {
  const t = MESSAGES[locale];

  return (
    <aside className="sidebar" aria-label="Primary Navigation">
      <div className="sidebar-brand">
        <span className="brand-dot" aria-hidden="true" />
        <div>
          <div className="brand-name">{t.appName}</div>
          <div className="brand-sub">{t.appSubtitle}</div>
        </div>
      </div>

      <nav className="sidebar-nav">
        {NAV_ITEMS.map((item) => (
          <button
            key={item.id}
            type="button"
            className={`nav-item ${activeTab === item.id ? "active" : ""}`}
            aria-current={activeTab === item.id ? "page" : undefined}
            onClick={() => onSelectTab(item.id)}
          >
            {t[item.labelKey]}
          </button>
        ))}
      </nav>

      <div className="sidebar-foot">
        <div className="sidebar-toggles">
          <button type="button" className="pill-btn" onClick={onToggleLocale}>
            {locale === "zh" ? "EN" : "中文"}
          </button>
          <button type="button" className="pill-btn" onClick={onToggleTheme}>
            {theme === "light" ? (locale === "zh" ? "深色" : "Dark") : locale === "zh" ? "浅色" : "Light"}
          </button>
        </div>
        <button type="button" className="link-btn sidebar-ext" onClick={onOpenWebsite}>
          {t.openWebsite}
        </button>
      </div>
    </aside>
  );
}
