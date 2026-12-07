import fs from "node:fs";
import path from "node:path";

const root = process.cwd();
const pkg = JSON.parse(fs.readFileSync(path.join(root, "package.json"), "utf8"));
const tauriConf = JSON.parse(
  fs.readFileSync(path.join(root, "src-tauri", "tauri.conf.json"), "utf8"),
);
const cargoToml = fs.readFileSync(path.join(root, "src-tauri", "Cargo.toml"), "utf8");
const cargoMatch = cargoToml.match(/^version\s*=\s*"([^"]+)"/m);
const cargoVersion = cargoMatch?.[1] ?? "";

const expectedTag = process.argv[2]?.replace(/^v/, "").trim() || null;

if (
  !pkg.version ||
  pkg.version !== tauriConf.version ||
  pkg.version !== cargoVersion
) {
  console.error(
    `Version mismatch: package.json=${pkg.version}, tauri.conf.json=${tauriConf.version}, Cargo.toml=${cargoVersion}`,
  );
  process.exit(1);
}

if (expectedTag && pkg.version !== expectedTag) {
  console.error(`Tag version ${expectedTag} does not match manifest version ${pkg.version}`);
  process.exit(1);
}

console.log(`Release version verified: v${pkg.version}`);
