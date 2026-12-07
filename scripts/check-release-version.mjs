import fs from "node:fs";
import path from "node:path";
import { pathToFileURL } from "node:url";

import { extractChangelogSection } from "./generate-updater-manifest.mjs";

export function verifyReleaseVersion({ root = process.cwd(), expectedTag = "" } = {}) {
  const pkg = JSON.parse(fs.readFileSync(path.join(root, "package.json"), "utf8"));
  const tauriConf = JSON.parse(
    fs.readFileSync(path.join(root, "src-tauri", "tauri.conf.json"), "utf8"),
  );
  const cargoToml = fs.readFileSync(path.join(root, "src-tauri", "Cargo.toml"), "utf8");
  const cargoMatch = cargoToml.match(/^version\s*=\s*"([^"]+)"/m);
  const cargoVersion = cargoMatch?.[1] ?? "";
  const normalizedTag = expectedTag.replace(/^v/, "").trim() || null;

  if (!pkg.version || pkg.version !== tauriConf.version || pkg.version !== cargoVersion) {
    throw new Error(
      `Version mismatch: package.json=${pkg.version}, tauri.conf.json=${tauriConf.version}, Cargo.toml=${cargoVersion}`,
    );
  }

  if (normalizedTag && pkg.version !== normalizedTag) {
    throw new Error(`Tag version ${normalizedTag} does not match manifest version ${pkg.version}`);
  }

  const changelogNotes = extractChangelogSection(path.join(root, "CHANGELOG.md"), pkg.version);
  if (!changelogNotes) {
    throw new Error(`CHANGELOG.md is missing a non-empty section for version ${pkg.version}`);
  }

  return pkg.version;
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  try {
    const version = verifyReleaseVersion({ expectedTag: process.argv[2] ?? "" });
    console.log(`Release version and CHANGELOG verified: v${version}`);
  } catch (err) {
    console.error(err instanceof Error ? err.message : String(err));
    process.exit(1);
  }
}
