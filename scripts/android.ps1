param([switch]$Sign)
$ErrorActionPreference='Stop'
Set-Location -LiteralPath (Split-Path $PSScriptRoot -Parent)
$cli='node_modules/@tauri-apps/cli/tauri.js'
$android='src-tauri/gen/android'
if (!(Test-Path "$android/app/build.gradle.kts")) {
    node $cli android init --ci --skip-targets-install
    if($LASTEXITCODE){throw 'Android initialization failed'}
}
# Tauri caches the absolute Node path at init, even across Node upgrades.
$nodePath = (Get-Command node.exe -CommandType Application | Select-Object -First 1).Source
Get-ChildItem "$android/buildSrc/src" -Recurse -Filter BuildTask.kt | ForEach-Object {
    $task = [IO.File]::ReadAllText($_.FullName)
    $updated = $task -replace 'val executable = """[A-Za-z]:\\[^"\r\n]*\\node(?:\.exe)?"""', ('val executable = """' + $nodePath.Replace('$','$$') + '"""')
    if ($updated -cne $task) { [IO.File]::WriteAllText($_.FullName, $updated) }
}
# Use the stable API 36 package on the build host.
$gradle="$android/app/build.gradle.kts"
(Get-Content $gradle -Raw).Replace('Sdk = 37','Sdk = 36').TrimEnd() | Set-Content $gradle -Encoding utf8
$manifest="$android/app/src/main/AndroidManifest.xml"
$xml=Get-Content $manifest -Raw
if(!$xml.Contains('android:allowBackup=')){
    $xml.Replace('<application','<application android:allowBackup="false"')|Set-Content $manifest -Encoding utf8
}
Copy-Item src-tauri/icons/android/* "$android/app/src/main/res/" -Recurse -Force
node $cli android build --apk --target aarch64 --ci
if($LASTEXITCODE){throw 'Android build failed'}
if(!$Sign){return}
$version=(Get-Content src-tauri/tauri.conf.json -Raw | ConvertFrom-Json).version
$keys=Join-Path $HOME .ltv-tgproxy-signing
$ks=Join-Path $keys android.p12
$pw=Join-Path $keys android.pwd
if(!(Test-Path $ks)){
    if(Test-Path $pw){throw 'Check the Android signing key backup before creating a new key'}
    New-Item -ItemType Directory -Force $keys | Out-Null
    [Convert]::ToBase64String([Security.Cryptography.RandomNumberGenerator]::GetBytes(36)) |Set-Content $pw -Encoding ascii
    keytool -genkeypair -storetype PKCS12 -keystore $ks -storepass:file $pw -alias tgproxy -keyalg RSA -keysize 3072 -validity 12000 -dname 'CN=LeadER TV, OU=LTV TGProxy'
    if($LASTEXITCODE){throw 'Key generation failed'}
}
$tools=Join-Path $env:ANDROID_HOME 'build-tools/37.0.0'
$unsigned="$android/app/build/outputs/apk/universal/release/app-universal-release-unsigned.apk"
New-Item -ItemType Directory -Force release | Out-Null
$apk="release/LTV-TGProxy-$version-android-arm64.apk"
& "$tools/apksigner.bat" sign --ks $ks --ks-key-alias tgproxy --ks-pass "file:$pw" --v4-signing-enabled false --out $apk $unsigned
if($LASTEXITCODE){throw 'APK signing failed'}
& "$tools/apksigner.bat" verify --verbose --print-certs $apk
if($LASTEXITCODE){throw 'Invalid Android signature'}
& "$tools/zipalign.exe" -c -P 16 4 $apk
if($LASTEXITCODE){throw 'Invalid alignment'}
