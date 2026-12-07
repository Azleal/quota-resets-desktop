import fs from "node:fs";
import path from "node:path";
import { pathToFileURL } from "node:url";

export const REQUIRED_UPDATER_PLATFORMS = [
  "darwin-aarch64",
  "darwin-x86_64",
  "windows-x86_64",
  "linux-x86_64",
];

export const PLATFORM_SPECS = [
  {
    folder: "bundle-darwin-aarch64",
    suffix: "aarch64",
    rules: [{ matcher: (f) => f.endsWith(".app.tar.gz"), updaterKeys: ["darwin-aarch64"] }],
  },
  {
    folder: "bundle-darwin-x86_64",
    suffix: "x86_64",
    rules: [{ matcher: (f) => f.endsWith(".app.tar.gz"), updaterKeys: ["darwin-x86_64"] }],
  },
  {
    folder: "bundle-darwin-universal",
    suffix: "universal",
    rules: [{ matcher: (f) => f.endsWith(".app.tar.gz"), updaterKeys: ["darwin-universal"] }],
  },
  {
    folder: "bundle-windows-x86_64",
    suffix: "",
    rules: [
      {
        matcher: (f) => f.endsWith("-setup.exe"),
        updaterKeys: ["windows-x86_64", "windows-x86_64-nsis"],
      },
      { matcher: (f) => f.endsWith(".msi"), updaterKeys: ["windows-x86_64-msi"] },
    ],
  },
  {
    folder: "bundle-windows-i686",
    suffix: "",
    rules: [
      {
        matcher: (f) => f.endsWith("-setup.exe"),
        updaterKeys: ["windows-i686", "windows-i686-nsis"],
      },
      { matcher: (f) => f.endsWith(".msi"), updaterKeys: ["windows-i686-msi"] },
    ],
  },
  {
    folder: "bundle-linux-x86_64",
    suffix: "",
    rules: [
      {
        matcher: (f) => f.endsWith(".AppImage"),
        updaterKeys: ["linux-x86_64", "linux-x86_64-appimage"],
      },
      { matcher: (f) => f.endsWith(".deb"), updaterKeys: ["linux-x86_64-deb"] },
      { matcher: (f) => f.endsWith(".rpm"), updaterKeys: ["linux-x86_64-rpm"] },
    ],
  },
];

function walkFiles(dir) {
  if (!fs.existsSync(dir)) return [];
  const results = [];
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      results.push(...walkFiles(full));
    } else if (entry.isFile()) {
      results.push(full);
    }
  }
  return results;
}

export function sanitizeAssetName(name, suffixHint) {
  const clean = name.replace(/\s+/g, "-");
  if (!suffixHint) return clean;
  const lower = clean.toLowerCase();
  const hasEquivalentArch =
    lower.includes(suffixHint.toLowerCase()) ||
    (suffixHint === "x86_64" && (lower.includes("x64") || lower.includes("amd64"))) ||
    (suffixHint === "aarch64" && (lower.includes("arm64") || lower.includes("aarch64")));
  if (hasEquivalentArch) return clean;
  return clean.replace(/(\.app\.tar\.gz(?:\.sig)?|\.dmg)$/, `_${suffixHint}$1`);
}

export function extractChangelogSection(changelogPath, version) {
  if (!fs.existsSync(changelogPath)) return null;
  const content = fs.readFileSync(changelogPath, "utf8");
  const lines = content.split(/\r?\n/);
  const escaped = version.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  const headingPattern = new RegExp(`^##\\s+\\[?v?${escaped}\\]?(?:\\s|$)`);

  let capturing = false;
  const captured = [];
  for (const line of lines) {
    if (!capturing) {
      if (headingPattern.test(line.trim())) {
        capturing = true;
      }
      continue;
    }
    if (/^##\s+/.test(line)) {
      break;
    }
    captured.push(line);
  }
  const body = captured.join("\n").trim();
  return body.length > 0 ? body : null;
}

export function buildUpdaterManifest({
  stageDir = "staged-bundles",
  outDir = "release-assets",
  repoSlug = "Azleal/quota-resets-desktop",
  rawTag = "v0.1.0",
  changelogPath = path.join(process.cwd(), "CHANGELOG.md"),
  notesOutPath = "",
  allowPartial = false,
} = {}) {
  const tag = rawTag.startsWith("v") ? rawTag : `v${rawTag}`;
  const version = tag.replace(/^v/, "");
  const baseDownloadUrl = `https://github.com/${repoSlug}/releases/download/${tag}`;

  fs.mkdirSync(outDir, { recursive: true });
  const platforms = {};

  for (const spec of PLATFORM_SPECS) {
    const dir = path.join(stageDir, spec.folder);
    const files = walkFiles(dir);
    for (const file of files) {
      const base = path.basename(file);
      if (base.endsWith(".sig") || base.startsWith("linuxdeploy")) continue;
      const isInstaller =
        base.endsWith(".dmg") ||
        base.endsWith(".app.tar.gz") ||
        base.endsWith(".exe") ||
        base.endsWith(".msi") ||
        base.endsWith(".AppImage") ||
        base.endsWith(".deb") ||
        base.endsWith(".rpm");
      if (!isInstaller) continue;

      const targetName = sanitizeAssetName(base, spec.suffix);
      fs.copyFileSync(file, path.join(outDir, targetName));

      const sigPath = `${file}.sig`;
      if (fs.existsSync(sigPath)) {
        const signature = fs.readFileSync(sigPath, "utf8").trim();
        if (!signature) {
          throw new Error(`Empty updater signature file: ${sigPath}`);
        }
        const targetSigName = `${targetName}.sig`;
        fs.copyFileSync(sigPath, path.join(outDir, targetSigName));
        for (const rule of spec.rules) {
          if (!rule.matcher(base)) continue;
          for (const key of rule.updaterKeys) {
            if (!platforms[key]) {
              platforms[key] = {
                signature,
                url: `${baseDownloadUrl}/${targetName}`,
              };
            }
          }
        }
      }
    }
  }

  if (!allowPartial) {
    const missing = REQUIRED_UPDATER_PLATFORMS.filter((key) => !platforms[key]);
    if (missing.length > 0) {
      throw new Error(
        `Missing signed updater bundles for required platforms: ${missing.join(", ")}`,
      );
    }
  }

  const changelogNotes = extractChangelogSection(changelogPath, version);
  const manifest = {
    version,
    notes: changelogNotes ?? `Release ${tag}`,
    pub_date: new Date().toISOString(),
    platforms,
  };

  fs.writeFileSync(path.join(outDir, "latest.json"), `${JSON.stringify(manifest, null, 2)}\n`);
  if (notesOutPath) {
    const dir = path.dirname(notesOutPath);
    if (dir && dir !== ".") fs.mkdirSync(dir, { recursive: true });
    fs.writeFileSync(notesOutPath, changelogNotes ? `${changelogNotes}\n` : "");
  }

  return manifest;
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const args = process.argv.slice(2);
  const allowPartial = args.includes("--allow-partial");
  const pos = args.filter((a) => a !== "--allow-partial");
  const [
    stageDir = "staged-bundles",
    outDir = "release-assets",
    repoSlug = "Azleal/quota-resets-desktop",
    rawTag = "v0.1.0",
    notesOutPath = "",
  ] = pos;
  buildUpdaterManifest({ stageDir, outDir, repoSlug, rawTag, notesOutPath, allowPartial });
}
