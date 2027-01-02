import type { ProviderId } from "../types";

/** 站点域名、官方 Release 白名单与默认厂商常量（SSOT）。 */
export const WEBSITE_HOST = "quota-resets.com";
export const WEBSITE_WWW_HOST = "www.quota-resets.com";
export const WEBSITE_BASE_URL = `https://${WEBSITE_HOST}`;

export const GITHUB_HOST = "github.com";
export const GITHUB_RELEASES_PATH = "/Azleal/quota-resets-desktop/releases";
export const GITHUB_ISSUES_PATH = "/Azleal/quota-resets-desktop/issues";
export const RELEASES_PAGE_URL = `https://${GITHUB_HOST}${GITHUB_RELEASES_PATH}`;
export const ISSUES_PAGE_URL = `https://${GITHUB_HOST}${GITHUB_ISSUES_PATH}`;
export const NEW_ISSUE_URL = `${ISSUES_PAGE_URL}/new`;

export const ALLOWED_EXTERNAL_URL_ERR =
  "Only https://quota-resets.com or official release/issue URLs are permitted.";

/** 与 Web 端展示顺序保持一致的默认首位厂商。 */
export const DEFAULT_PROVIDER_ID: ProviderId = "agy";
