"use strict";

const fs = require("node:fs");
const path = require("node:path");

// Each platform's aliases resolve to one signed asset. Prefer patterns in
// declaration order, then the first signed file in the directory listing.
const platforms = [
  [
    ["windows-x86_64", "windows-x86_64-nsis"],
    [/(x64|x86_64).*-setup\.exe$/i, /\.exe$/i, /(x64|x86_64).*\.zip$/i],
  ],
  [["windows-x86_64-msi"], [/(x64|x86_64).*\.msi$/i]],
  [
    ["linux-x86_64", "linux-x86_64-appimage"],
    [/(amd64|x86_64).*AppImage\.tar\.gz$/i, /(amd64|x86_64).*AppImage$/i],
  ],
  [
    ["linux-aarch64", "linux-aarch64-appimage"],
    [/(arm64|aarch64).*AppImage\.tar\.gz$/i, /(arm64|aarch64).*AppImage$/i],
  ],
  [["darwin-x86_64"], [/(x64|x86_64).*app\.tar\.gz$/i, /^Prism\.app\.tar\.gz$/i]],
  [["darwin-aarch64"], [/(aarch64|arm64).*app\.tar\.gz$/i]],
];

function buildManifest(files, readSignature, env, now = new Date()) {
  const names = new Set(files);
  const base = "https://github.com/" + env.GITHUB_REPOSITORY + "/releases/download/" + env.tag_name + "/";
  const commit = (env.GITHUB_SHA || "").slice(0, 7);
  const manifest = {
    version: env.version || "0.1.0",
    notes: "Prism " + env.channel + " build (" + commit + ")",
    pub_date: now.toISOString(),
    platforms: {},
  };

  function findSignedAsset(patterns) {
    for (const pattern of patterns) {
      for (const file of files) {
        const sidecar = file + ".sig";
        if (!pattern.test(file) || !names.has(sidecar)) continue;

        const signature = readSignature(sidecar).trim();
        if (signature) return { signature, url: base + file };
      }
    }
  }

  for (const [keys, patterns] of platforms) {
    const entry = findSignedAsset(patterns);
    if (!entry) continue;
    for (const key of keys) manifest.platforms[key] = entry;
  }
  return manifest;
}

if (require.main === module) {
  const files = fs.readdirSync("dist");
  console.log("Files in dist:", files);
  const manifest = buildManifest(
    files,
    (name) => fs.readFileSync(path.join("dist", name), "utf8"),
    process.env,
  );
  for (const [key, entry] of Object.entries(manifest.platforms)) {
    console.log("Added platform " + key + ": asset=" + path.basename(entry.url));
  }
  const json = JSON.stringify(manifest, null, 2);
  fs.writeFileSync(path.join("dist", "latest.json"), json);
  console.log("Generated latest.json:");
  console.log(json);
}

module.exports = { buildManifest };
