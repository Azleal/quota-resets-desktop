import fs from "node:fs";
import path from "node:path";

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

function sanitizeAssetName(name, suffixHint) {
  let clean = name.replace(/\s+/g, "-");
  if (suffixHint && !clean.includes(suffixHint)) {
    clean = clean.replace(
      /(\.app\.tar\.gz(?:\.sig)?|\.dmg)$/,
      `_${suffixHint}$1`,
    );
  }
  return clean;
}

function extractChangelogSection(changelogPath, version) {
  if (!fs.existsSync(changelogPath)) return null;
  const content = fs.readFileSync(changelogPath, "utf8");
  const lines = content.split(/\r?\n/);
  const escaped = version.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  const headingPattern = new RegExp(`^##\\s+\\[?v?${escaped}\\]?(?:\\s|$|\\s*-)`);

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

const [, , stageDir = "staged-bundles", outDir = "release-assets", repoSlug = "Azleal/quota-resets-desktop", rawTag = "v0.1.0", notesOutPath = ""] =
  process.argv;

const tag = rawTag.startsWith("v") ? rawTag : `v${rawTag}`;
const version = tag.replace(/^v/, "");
const baseDownloadUrl = `https://github.com/${repoSlug}/releases/download/${tag}`;

fs.mkdirSync(outDir, { recursive: true });

const platformSpecs = [
  { folder: "bundle-darwin-aarch64", updaterKey: "darwin-aarch64", matcher: (f) => f.endsWith(".app.tar.gz"), suffix: "aarch64" },
  { folder: "bundle-darwin-x86_64", updaterKey: "darwin-x86_64", matcher: (f) => f.endsWith(".app.tar.gz"), suffix: "x86_64" },
  { folder: "bundle-darwin-universal", updaterKey: "darwin-universal", matcher: (f) => f.endsWith(".app.tar.gz"), suffix: "universal" },
  { folder: "bundle-windows-x86_64", updaterKey: "windows-x86_64", matcher: (f) => f.endsWith("-setup.exe"), suffix: "" },
  { folder: "bundle-windows-i686", updaterKey: "windows-i686", matcher: (f) => f.endsWith("-setup.exe"), suffix: "" },
  { folder: "bundle-linux-x86_64", updaterKey: "linux-x86_64", matcher: (f) => f.endsWith(".AppImage"), suffix: "" },
];

const platforms = {};

for (const spec of platformSpecs) {
  const dir = path.join(stageDir, spec.folder);
  const files = walkFiles(dir);
  for (const file of files) {
    const base = path.basename(file);
    if (base.endsWith(".sig")) continue;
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
      const targetSigName = `${targetName}.sig`;
      fs.copyFileSync(sigPath, path.join(outDir, targetSigName));
      if (spec.matcher(base) && !platforms[spec.updaterKey]) {
        platforms[spec.updaterKey] = {
          signature: fs.readFileSync(sigPath, "utf8").trim(),
          url: `${baseDownloadUrl}/${targetName}`,
        };
      }
    }
  }
}

const changelogNotes = extractChangelogSection(path.join(process.cwd(), "CHANGELOG.md"), version);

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
console.log("Generated latest.json platforms:", Object.keys(platforms).join(", "));
