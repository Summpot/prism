# Run from the repository root after publishing the desktop app.
$ErrorActionPreference = 'Stop'
if (-not $env:TARGET -or -not $env:BASE_VERSION) {
    throw 'Expected Windows target and version settings from the release workflow.'
}
$version = ([string]$env:VERSION).TrimStart('v')
$cleanVersion = if ($version -match '^\d+(\.\d+){1,3}') { $matches[0] } else { $env:BASE_VERSION }

$outdir = "artifacts"
New-Item -ItemType Directory -Force -Path $outdir | Out-Null

$target = $env:TARGET
$binDir = (Resolve-Path "desktop_publish").Path
$binPath = (Join-Path $binDir "prism.exe")
$iconPath = (Resolve-Path "crates/prism/icons/icon.ico").Path

Copy-Item -Force -Path $binPath -Destination (Join-Path $outdir "prism_${version}_${target}.exe")

# Install packaging tools (NSIS) via Chocolatey
choco install nsis --no-progress -y
$env:PATH += ";C:\Program Files (x86)\NSIS"

# 1. NSIS Installer (.exe)
$makensis = (Get-Command makensis.exe -ErrorAction SilentlyContinue).Source
if (-not $makensis) {
  if (Test-Path "C:\Program Files (x86)\NSIS\makensis.exe") {
    $makensis = "C:\Program Files (x86)\NSIS\makensis.exe"
  } else {
    $makensis = "makensis.exe"
  }
}
$nsisOut = [System.IO.Path]::GetFullPath((Join-Path $outdir "Prism_${version}_x64-setup.exe"))
$installerNsi = (Resolve-Path "packaging/windows/installer.nsi").Path
& $makensis /DVERSION="$version" /DARCH="x64" /DOUTFILE="$nsisOut" /DBIN_PATH="$binPath" /DBIN_DIR="$binDir" /DICON_PATH="$iconPath" "$installerNsi"

# 2. WiX Toolset MSI (.msi)
$env:PATH += ";C:\Program Files (x86)\WiX Toolset v3.11\bin"
$candle = (Get-Command candle.exe -ErrorAction SilentlyContinue).Source
$light = (Get-Command light.exe -ErrorAction SilentlyContinue).Source
if ($candle -and $light) {
  $msiOut = [System.IO.Path]::GetFullPath((Join-Path $outdir "Prism_${version}_x64_en-US.msi"))
  $mainWxs = (Resolve-Path "packaging/windows/main.wxs").Path
  & $candle -dVersion="$cleanVersion" -dBinPath="$binPath" -dIconPath="$iconPath" "$mainWxs" -out main.wixobj
  & $light -ext WixUIExtension -sval main.wixobj -out "$msiOut"
  Remove-Item -Force main.wixobj, main.wixpdb -ErrorAction SilentlyContinue
} else {
  Write-Warning "WiX Toolset not found; skipping MSI build"
}

# 3. Optional standalone zip archive
$zipOut = Join-Path $outdir "prism_${version}_x64.zip"
$filesToZip = @($binPath)
$angleDll = Join-Path $binDir "av_libglesv2.dll"
if (Test-Path $angleDll) {
  $filesToZip += $angleDll
}
Compress-Archive -Path $filesToZip -DestinationPath $zipOut -CompressionLevel NoCompression -Force
