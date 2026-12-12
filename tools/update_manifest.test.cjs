"use strict";

const { test } = require("node:test");
const assert = require("node:assert/strict");
const { buildManifest } = require("./update_manifest.cjs");

const env = {
  GITHUB_REPOSITORY: "example/prism",
  GITHUB_SHA: "0123456789abcdef",
  channel: "dev",
  tag_name: "dev",
  version: "0.1.0-dev.0123456",
};
const now = new Date("2026-01-02T03:04:05.000Z");
const base = "https://github.com/example/prism/releases/download/dev/";

function build(...assets) {
  const files = assets.flatMap((asset) => [asset, asset + ".sig"]);
  return buildManifest(files, (name) => "  signature-" + name + "\n", env, now);
}

test("aliases share the preferred signed asset across platforms", () => {
  const result = build(
    "universal.exe", "prism_x64.zip", "Prism_x64-setup.exe", "prism_x64.msi",
    "Prism_amd64.AppImage", "Prism_x86_64.AppImage.tar.gz", "Prism_arm64.AppImage",
    "Prism.app.tar.gz", "Prism_x64.app.tar.gz", "Prism_aarch64.app.tar.gz",
  );
  assert.equal(result.version, env.version);
  assert.equal(result.notes, "Prism dev build (0123456)");
  assert.equal(result.pub_date, now.toISOString());
  const expected = {
    "windows-x86_64": "Prism_x64-setup.exe",
    "windows-x86_64-nsis": "Prism_x64-setup.exe",
    "windows-x86_64-msi": "prism_x64.msi",
    "linux-x86_64": "Prism_x86_64.AppImage.tar.gz",
    "linux-x86_64-appimage": "Prism_x86_64.AppImage.tar.gz",
    "linux-aarch64": "Prism_arm64.AppImage",
    "linux-aarch64-appimage": "Prism_arm64.AppImage",
    "darwin-x86_64": "Prism_x64.app.tar.gz",
    "darwin-aarch64": "Prism_aarch64.app.tar.gz",
  };
  assert.deepEqual(Object.keys(result.platforms), Object.keys(expected));
  for (const [key, asset] of Object.entries(expected)) {
    assert.deepEqual(result.platforms[key], {
      url: base + asset,
      signature: "signature-" + asset + ".sig",
    });
  }
});

test("missing and empty signatures are skipped, including on higher priority assets", () => {
  const manifest = buildManifest(
    ["preferred_x64-setup.exe", "unsigned.exe", "unsigned.exe.sig", "x64.zip", "x64.zip.sig",
      "x64.msi.sig", "Prism_arm64.AppImage", "prism-linux-amd64.tar.gz"],
    (name) => name === "x64.zip.sig" ? "zip-sig" : " \n",
    { GITHUB_REPOSITORY: "example/prism", tag_name: "v1", channel: "release" },
    now,
  );
  assert.equal(manifest.notes, "Prism release build ()");
  assert.equal(manifest.version, "0.1.0");
  const entry = { signature: "zip-sig", url: "https://github.com/example/prism/releases/download/v1/x64.zip" };
  assert.deepEqual(manifest.platforms, { "windows-x86_64": entry, "windows-x86_64-nsis": entry });
});

test("fallbacks keep the original directory order and architecture", () => {
  const { platforms } = build("first.exe", "second.exe", "Prism.app.tar.gz", "prism_arm64.AppImage.tar.gz");
  assert.equal(platforms["windows-x86_64"].url, base + "first.exe");
  assert.equal(platforms["darwin-x86_64"].url, base + "Prism.app.tar.gz");
  assert.equal(platforms["linux-aarch64"].url, base + "prism_arm64.AppImage.tar.gz");
  assert.equal(platforms["darwin-aarch64"], undefined);
  assert.deepEqual(build().platforms, {});
});
