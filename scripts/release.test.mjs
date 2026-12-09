import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { describe, expect, it } from "vitest";

import {
  buildUpdaterManifest,
  sanitizeAssetName,
} from "./generate-updater-manifest.mjs";
import { verifyReleaseVersion } from "./check-release-version.mjs";

function createMinimalFixtures(tmp) {
  const stageDir = path.join(tmp, "stage");
  const changelogPath = path.join(tmp, "CHANGELOG.md");
  fs.writeFileSync(changelogPath, "# Changelog\n\n## [0.1.0]\n\n- 首个桌面端版本\n");

  const files = [
    ["bundle-darwin-aarch64", "Quota Resets.app.tar.gz"],
    ["bundle-darwin-x86_64", "Quota Resets.app.tar.gz"],
    ["bundle-windows-x86_64", "Quota Resets_0.1.0_x64-setup.exe"],
    ["bundle-linux-x86_64", "Quota Resets_0.1.0_amd64.AppImage"],
    ["bundle-linux-x86_64", "Quota Resets_0.1.0_amd64.deb"],
    ["bundle-linux-x86_64", "Quota Resets-0.1.0-1.x86_64.rpm"],
  ];
  for (const [folder, name] of files) {
    const dir = path.join(stageDir, folder);
    fs.mkdirSync(dir, { recursive: true });
    fs.writeFileSync(path.join(dir, name), "binary");
    fs.writeFileSync(path.join(dir, `${name}.sig`), `sig-${name}`);
  }
  const skippedExtras = [
    ["bundle-darwin-universal", "Quota Resets.app.tar.gz"],
    ["bundle-windows-x86_64", "Quota Resets_0.1.0_x64_en-US.msi"],
    ["bundle-windows-i686", "Quota Resets_0.1.0_x86-setup.exe"],
    ["bundle-linux-x86_64", "linuxdeploy-07333c6-x86_64.AppImage"],
  ];
  for (const [folder, name] of skippedExtras) {
    const dir = path.join(stageDir, folder);
    fs.mkdirSync(dir, { recursive: true });
    fs.writeFileSync(path.join(dir, name), "skipped-binary");
    fs.writeFileSync(path.join(dir, `${name}.sig`), `sig-${name}`);
  }
  return { stageDir, changelogPath };
}

describe("release & updater manifest scripts", () => {
  it("avoids duplicate arch suffixes, maps updater keys, and excludes slimmed targets", () => {
    expect(sanitizeAssetName("Quota Resets_0.1.0_x64.dmg", "x86_64")).toBe(
      "Quota-Resets_0.1.0_x64.dmg",
    );
    expect(sanitizeAssetName("Quota Resets_0.1.0_arm64.dmg", "aarch64")).toBe(
      "Quota-Resets_0.1.0_arm64.dmg",
    );
    expect(sanitizeAssetName("Quota Resets.app.tar.gz", "aarch64")).toBe(
      "Quota-Resets_aarch64.app.tar.gz",
    );

    const windowsConf = JSON.parse(
      fs.readFileSync(path.join(process.cwd(), "src-tauri", "tauri.windows.conf.json"), "utf8"),
    );
    expect(windowsConf.bundle?.targets).toEqual(["nsis"]);

    const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "qr-rel-"));
    try {
      const { stageDir, changelogPath } = createMinimalFixtures(tmp);
      const outDir = path.join(tmp, "out");
      const manifest = buildUpdaterManifest({
        stageDir,
        outDir,
        rawTag: "v0.1.0",
        changelogPath,
      });

      expect(manifest.platforms["darwin-aarch64"]).toEqual({
        signature: "sig-Quota Resets.app.tar.gz",
        url: "https://github.com/Azleal/quota-resets-desktop/releases/download/v0.1.0/Quota-Resets_aarch64.app.tar.gz",
      });
      expect(manifest.platforms["darwin-x86_64"]).toEqual({
        signature: "sig-Quota Resets.app.tar.gz",
        url: "https://github.com/Azleal/quota-resets-desktop/releases/download/v0.1.0/Quota-Resets_x86_64.app.tar.gz",
      });
      expect(manifest.platforms["windows-x86_64"]).toEqual({
        signature: "sig-Quota Resets_0.1.0_x64-setup.exe",
        url: "https://github.com/Azleal/quota-resets-desktop/releases/download/v0.1.0/Quota-Resets_0.1.0_x64-setup.exe",
      });
      expect(manifest.platforms["linux-x86_64"].url).toContain(".AppImage");
      expect(manifest.platforms["linux-x86_64-appimage"].url).toContain(".AppImage");
      expect(manifest.platforms["linux-x86_64-deb"].url).toContain(".deb");
      expect(manifest.platforms["linux-x86_64-rpm"].url).toContain(".rpm");
      expect(manifest.platforms["windows-x86_64-nsis"].url).toContain("-setup.exe");

      expect(manifest.platforms["darwin-universal"]).toBeUndefined();
      expect(manifest.platforms["windows-i686"]).toBeUndefined();
      expect(manifest.platforms["windows-x86_64-msi"]).toBeUndefined();
      expect(manifest.notes).toContain("首个桌面端版本");

      expect(fs.existsSync(path.join(outDir, "Quota-Resets_universal.app.tar.gz"))).toBe(false);
      expect(fs.existsSync(path.join(outDir, "Quota-Resets_0.1.0_x64_en-US.msi"))).toBe(false);
      expect(fs.existsSync(path.join(outDir, "Quota-Resets_0.1.0_x86-setup.exe"))).toBe(false);
      expect(fs.existsSync(path.join(outDir, "linuxdeploy-07333c6-x86_64.AppImage"))).toBe(false);
    } finally {
      fs.rmSync(tmp, { recursive: true, force: true });
    }
  });

  it("fails loudly when .sig is empty, missing, or required platform bundle is absent", () => {
    const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "qr-rel-neg-"));
    try {
      const { stageDir, changelogPath } = createMinimalFixtures(tmp);
      // 1. Installer present but .sig is whitespace-only -> fail before creating manifest
      const sigFile = path.join(stageDir, "bundle-darwin-aarch64", "Quota Resets.app.tar.gz.sig");
      fs.writeFileSync(sigFile, "   \n");
      expect(() =>
        buildUpdaterManifest({
          stageDir,
          outDir: path.join(tmp, "out-empty-sig"),
          rawTag: "v0.1.0",
          changelogPath,
        }),
      ).toThrow(/Empty updater signature file/);
      expect(
        fs.existsSync(path.join(tmp, "out-empty-sig", "Quota-Resets_aarch64.app.tar.gz.sig")),
      ).toBe(false);

      // 2. Installer present but .sig file removed -> Missing signed updater bundles
      fs.rmSync(sigFile);
      expect(() =>
        buildUpdaterManifest({
          stageDir,
          outDir: path.join(tmp, "out-missing-sig"),
          rawTag: "v0.1.0",
          changelogPath,
        }),
      ).toThrow(/Missing signed updater bundles for required platforms: darwin-aarch64/);
    } finally {
      fs.rmSync(tmp, { recursive: true, force: true });
    }
  });

  it("verifies Cargo/Tauri/package versions and non-empty CHANGELOG section strictly", () => {
    const repoRoot = process.cwd();
    const rootPkg = JSON.parse(fs.readFileSync(path.join(repoRoot, "package.json"), "utf8"));
    expect(verifyReleaseVersion({ root: repoRoot })).toBe(rootPkg.version);
    expect(() =>
      verifyReleaseVersion({ root: repoRoot, expectedTag: "v9.9.9" }),
    ).toThrow(/does not match/);

    const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "qr-ver-"));
    try {
      fs.mkdirSync(path.join(tmp, "src-tauri"), { recursive: true });
      fs.writeFileSync(path.join(tmp, "package.json"), JSON.stringify({ version: "0.2.0" }));
      fs.writeFileSync(
        path.join(tmp, "src-tauri", "tauri.conf.json"),
        JSON.stringify({ version: "0.2.0" }),
      );
      fs.writeFileSync(
        path.join(tmp, "src-tauri", "Cargo.toml"),
        '[package]\nname = "demo"\nversion = "0.2.1"\n',
      );
      fs.writeFileSync(path.join(tmp, "CHANGELOG.md"), "## [0.2.0]\n\n- added\n");
      expect(() => verifyReleaseVersion({ root: tmp })).toThrow(/Version mismatch/);

      // Align Cargo.toml, then remove CHANGELOG section to verify changelog enforcement
      fs.writeFileSync(
        path.join(tmp, "src-tauri", "Cargo.toml"),
        '[package]\nname = "demo"\nversion = "0.2.0"\n',
      );
      fs.writeFileSync(path.join(tmp, "CHANGELOG.md"), "## [0.1.0]\n\n- old\n");
      expect(() => verifyReleaseVersion({ root: tmp })).toThrow(/missing a non-empty section/);
    } finally {
      fs.rmSync(tmp, { recursive: true, force: true });
    }
  });
});
