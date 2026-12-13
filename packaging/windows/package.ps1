param(
    [Parameter(Mandatory)][string]$Version,
    [Parameter(Mandatory)][string]$Binary
)
$ErrorActionPreference = 'Stop'
$binPath = (Resolve-Path -LiteralPath $Binary).Path
$iconPath = (Resolve-Path -LiteralPath "crates/prism/icons/icon.ico").Path
$outDir = (New-Item -ItemType Directory -Force -Path artifacts).FullName
$setup = Join-Path $outDir "Prism_${Version}_x64-setup.exe"
$makensis = (Get-Command makensis.exe -ErrorAction SilentlyContinue).Source
if (-not $makensis) { $makensis = "C:\Program Files (x86)\NSIS\makensis.exe" }
& $makensis "/DVERSION=$Version" "/DARCH=x64" "/DOUTFILE=$setup" "/DBIN_PATH=$binPath" "/DICON_PATH=$iconPath" "$PSScriptRoot\installer.nsi"
if ($LASTEXITCODE -ne 0) { throw "NSIS failed with exit code $LASTEXITCODE" }

# WiX 3 remains optional on a local developer machine.
$cleanVersion = ($Version -split '[-+]')[0]
$env:Path += ";C:\Program Files (x86)\WiX Toolset v3.11\bin;C:\Program Files (x86)\WiX Toolset v3.14\bin"
$candle = (Get-Command candle.exe -ErrorAction SilentlyContinue).Source
$light = (Get-Command light.exe -ErrorAction SilentlyContinue).Source
if ($candle -and $light) {
    $msi = Join-Path $outDir "Prism_${Version}_x64_en-US.msi"
    & $candle "-dVersion=$cleanVersion" "-dBinPath=$binPath" "-dIconPath=$iconPath" "$PSScriptRoot\main.wxs" -out target/main.wixobj
    if ($LASTEXITCODE -ne 0) { throw "WiX compilation failed" }
    & $light -ext WixUIExtension -sval -spdb target/main.wixobj -out "$msi"
    if ($LASTEXITCODE -ne 0) { throw "WiX linking failed" }
} else {
    Write-Warning "WiX Toolset 3 unavailable, skipping the optional MSI."
}

Compress-Archive -LiteralPath $binPath -DestinationPath (Join-Path $outDir "prism-gui_${Version}_x64.zip") -Force
