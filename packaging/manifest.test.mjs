import assert from 'node:assert/strict'
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import test from 'node:test'
import { manifest } from './manifest.mjs'

const assets = JSON.parse(readFileSync(new URL('../tests/contracts/update_platforms.json', import.meta.url), 'utf8'))
const now = new Date('2026-01-02T03:04:05.000Z')

function fixture(t) {
  const dir = mkdtempSync(join(tmpdir(), 'prism-manifest-'))
  t.after(() => rmSync(dir, { recursive: true }))
  const generate = () => manifest(dir, 'owner/prism', 'v1.2.3', '1.2.3', 'release', '0123456789', now)
  const publish = (file, signature = '  signed-' + file + '\n') => {
    writeFileSync(join(dir, file), 'fixture')
    if (signature !== null) writeFileSync(join(dir, file + '.sig'), signature)
  }
  return { generate, publish }
}

test('signed packages match every updater key and architecture', t => {
  const { generate, publish } = fixture(t)
  for (const file of new Set(Object.values(assets))) publish(file)
  publish('Prism_1.2.3_amd64.AppImage')
  const result = generate()
  assert.equal(result.version, '1.2.3')
  assert.equal(result.notes, 'Prism release build (0123456)')
  assert.equal(result.pub_date, now.toISOString())
  assert.deepEqual(Object.keys(result.platforms).sort(), Object.keys(assets).sort())
  for (const [key, name] of Object.entries(assets)) {
    assert.deepEqual(result.platforms[key], {
      url: 'https://github.com/owner/prism/releases/download/v1.2.3/' + name,
      signature: 'signed-' + name
    })
  }
})

test('installers never fall back to an unsigned, portable, stale or unrelated executable', t => {
  const { generate, publish } = fixture(t)
  assert.deepEqual(generate().platforms, {})
  for (const file of [
    'prism_1.2.3_x86_64-pc-windows-msvc.exe',
    'prism-gui_1.2.3_x86_64-pc-windows-msvc.exe',
    'Prism_1.2.2_x64-setup.exe',
    'Prism_1.2.3_aarch64-setup.exe',
    'Prism.app.tar.gz',
    'prism-gui_1.2.3_x86_64-unknown-linux-musl'
  ]) publish(file)
  publish('Prism_1.2.3_x64-setup.exe', null)
  publish('Prism_1.2.3_x64_en-US.msi', ' \t ')
  assert.deepEqual(generate().platforms, {})
  publish('Prism_1.2.3_x64-setup.exe')
  const { platforms } = generate()
  assert.deepEqual(Object.keys(platforms), ['windows-x86_64', 'windows-x86_64-nsis'])
  assert.deepEqual(platforms['windows-x86_64'], platforms['windows-x86_64-nsis'])
})

test('an unsigned archive cannot suppress the signed AppImage for the same CPU', t => {
  const { generate, publish } = fixture(t)
  publish('Prism_1.2.3_arm64.AppImage.tar.gz', ' \n')
  publish('Prism_1.2.3_arm64.AppImage')
  const { platforms } = generate()
  assert.deepEqual(Object.keys(platforms), ['linux-aarch64', 'linux-aarch64-appimage'])
  assert.equal(platforms['linux-aarch64'].signature, 'signed-Prism_1.2.3_arm64.AppImage')
  assert.deepEqual(platforms['linux-aarch64'], platforms['linux-aarch64-appimage'])
})
