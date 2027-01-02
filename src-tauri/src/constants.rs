/// 站点域名、公开接口端点、仓库路径与 User-Agent 常量（SSOT）。
pub const WEBSITE_HOST: &str = "quota-resets.com";
pub const WEBSITE_WWW_HOST: &str = "www.quota-resets.com";
pub const WEBSITE_BASE_URL: &str = "https://quota-resets.com";

pub const GITHUB_HOST: &str = "github.com";
pub const GITHUB_RELEASES_PATH: &str = "/Azleal/quota-resets-desktop/releases";
pub const GITHUB_ISSUES_PATH: &str = "/Azleal/quota-resets-desktop/issues";
pub const GITHUB_ISSUES_URL: &str = "https://github.com/Azleal/quota-resets-desktop/issues";
pub const GITHUB_LATEST_MANIFEST_URL: &str =
    "https://github.com/Azleal/quota-resets-desktop/releases/latest/download/latest.json";

pub const BUILTIN_PULSE_URL: &str = "https://quota-resets.com/api/v1/pulse.json";
pub const BUILTIN_PULSE_STREAM_URL: &str = "wss://quota-resets.com/api/v1/pulse/stream";
pub const BUILTIN_TELEMETRY_URL: &str = "https://quota-resets.com/api/v1/desktop/telemetry";

/// 与 Cargo.toml / 发布版本自动同步的请求标识，防止硬编码版本漂移。
pub const APP_USER_AGENT: &str = concat!("quota-resets-desktop/", env!("CARGO_PKG_VERSION"));

pub const ALLOWED_EXTERNAL_URL_ERR: &str =
    "Only https://quota-resets.com or official release/issue URLs are permitted.";
