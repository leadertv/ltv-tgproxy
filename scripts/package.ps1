param([switch]$Sign)
$ErrorActionPreference = 'Stop'
Set-Location -LiteralPath (Split-Path $PSScriptRoot -Parent)
$version = (Get-Content src-tauri/tauri.conf.json -Raw | ConvertFrom-Json).version
if ($version -notmatch '^\d+\.\d+\.\d+$') {throw 'Expected semantic version'}
$target = 'src-tauri/target/release'
$exe = Join-Path $target 'ltv-tgproxy.exe'
node scripts/check-manifest.mjs $exe
if ($LASTEXITCODE) {throw 'Invalid Windows application manifest'}
$name = "LTV-TGProxy-$version-win64"
$dir = New-Item -ItemType Directory -Force "release/$name-portable"
Copy-Item -LiteralPath $exe -Destination "$dir/LTV TGProxy.exe" -Force
$files = @("$dir/LTV TGProxy.exe")
if (Test-Path "$target/WebView2Loader.dll") {
    Copy-Item "$target/WebView2Loader.dll" $dir -Force
    $files += "$dir/WebView2Loader.dll"
}
Copy-Item START.txt,NOTICES.md $dir -Force
$files += "$dir/START.txt","$dir/NOTICES.md"
Compress-Archive -LiteralPath $files -DestinationPath "release/$name-portable.zip" -Force
$setup = @(Get-ChildItem "$target/bundle/nsis" -Filter "*_${version}_x64-setup.exe")
if ($setup.Count -ne 1) {throw 'Expected one NSIS setup file'}
Copy-Item -LiteralPath $setup[0].FullName -Destination "release/$name-setup.exe" -Force
if ($Sign) {
    node scripts/sign-update.mjs
    if ($LASTEXITCODE) {throw 'Update signing failed'}
}
Get-ChildItem release -File | Where-Object { $_.Name -like "LTV-TGProxy-$version-*" -and $_.Extension -ne '.idsig' } |
    Sort-Object Name | ForEach-Object { (Get-FileHash -LiteralPath $_.FullName).Hash.ToLowerInvariant()+'  '+$_.Name } |
    Set-Content release/SHA256SUMS.txt -Encoding ascii
