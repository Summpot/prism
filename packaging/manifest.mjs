// Only publish signed artifacts with an exact platform and package match.
// In particular, the CLI and a portable EXE are never NSIS installers.
import { readFileSync, writeFileSync, existsSync } from 'node:fs'
import { join } from 'node:path'
import { pathToFileURL } from 'node:url'

export function manifest(directory, repo, tag, version, channel, sha, now = new Date()) {
  const result = {
    version,
    notes: 'Prism ' + channel + ' build (' + sha.slice(0, 7) + ')',
    pub_date: now.toISOString(),
    platforms: {}
  }
  function add(asset, ...platforms) {
    const path = join(directory, asset)
    if (!existsSync(path) || !existsSync(path + '.sig')) return false
    const signature = readFileSync(path + '.sig', 'utf8').trim()
    if (!signature) return false
    const url = 'https://github.com/' + repo + '/releases/download/' + tag + '/' + asset
    for (const key of platforms) result.platforms[key] = { signature, url }
    return true
  }

  const file = 'Prism_' + version + '_'
  add(file + 'x64-setup.exe', 'windows-x86_64', 'windows-x86_64-nsis')
  add(file + 'x64_en-US.msi', 'windows-x86_64-msi')
  for (const [cpu, linux, mac] of [['x86_64', 'amd64', 'x64'], ['aarch64', 'arm64', 'aarch64']]) {
    const appimage = file + linux + '.AppImage'
    const keys = ['linux-' + cpu, 'linux-' + cpu + '-appimage']
    add(appimage + '.tar.gz', ...keys) || add(appimage, ...keys)
    add(file + mac + '.app.tar.gz', 'darwin-' + cpu)
    const raw = 'prism-gui_' + version + '_' + cpu
    add(raw + '-unknown-linux-gnu', 'linux-' + cpu + '-bin')
    add(raw + '-apple-darwin', 'darwin-' + cpu + '-bin')
  }
  return result
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const { GITHUB_REPOSITORY, tag_name, version, channel, GITHUB_SHA } = process.env
  const data = manifest('dist', GITHUB_REPOSITORY, tag_name, version, channel, GITHUB_SHA)
  writeFileSync('dist/latest.json', JSON.stringify(data, null, 2) + '\n')
  console.log('Signed update targets', Object.keys(data.platforms))
}
