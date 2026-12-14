# Build the Windows and Android resources from the same SVG used by the app.
$ErrorActionPreference = 'Stop'
Set-Location -LiteralPath (Split-Path $PSScriptRoot -Parent)
$cli = 'node_modules/@tauri-apps/cli/tauri.js'
$out = 'src-tauri/icons'
$work = New-Item -ItemType Directory -Force .build/branding
[xml]$mark = Get-Content -Raw -Encoding utf8 public/mark.svg

# The launcher supplies its own mask. Keep the shield inside the central
# 72 dp of the 108 dp foreground and use the original tile colour behind it.
$tile = $mark.svg.rect
if (!$tile -or $mark.svg.viewBox -ne '0 0 24 24') {throw 'Expected the 24 x 24 TGProxy mark'}
$bg = $tile.GetAttribute('fill')
$mark.svg.RemoveChild($tile) | Out-Null
$mark.svg.SetAttribute('viewBox','-6 -6 36 36')
$mark.Save("$work/foreground.svg")
@{default='../../public/mark.svg';android_fg='foreground.svg';bg_color=$bg} |
    ConvertTo-Json | Set-Content -Encoding utf8 "$work/icons.json"
# Generate outside src-tauri to avoid Tauri redirecting Android icons to gen/.
node $cli icon "$work/icons.json" -o "$work/icons"
if ($LASTEXITCODE) {throw 'Icon generation failed'}
Copy-Item -LiteralPath "$work/icons/icon.ico","$work/icons/icon.png","$work/icons/android" -Destination $out -Recurse -Force

# NSIS uses opaque 24-bit BMPs with different layouts for the wizard and header.
node $cli icon public/mark.svg -o $work -p 104 -p 42
if ($LASTEXITCODE) {throw 'Installer icon rendering failed'}
Add-Type -AssemblyName System.Drawing
function Save-InstallerBitmap([string]$Name,[int]$Width,[int]$Height,[int]$Size,[string]$Color) {
    $canvas = [Drawing.Bitmap]::new($Width,$Height,[Drawing.Imaging.PixelFormat]::Format24bppRgb)
    $graphics = [Drawing.Graphics]::FromImage($canvas)
    $icon = [Drawing.Image]::FromFile("$work/${Size}x${Size}.png")
    try {
        $graphics.Clear([Drawing.ColorTranslator]::FromHtml($Color))
        $graphics.DrawImageUnscaled($icon,[int](($Width-$Size)/2),[int](($Height-$Size)/2))
        $canvas.Save("$PWD/$out/setup-$Name.bmp",[Drawing.Imaging.ImageFormat]::Bmp)
    } finally {
        $icon.Dispose()
        $graphics.Dispose()
        $canvas.Dispose()
    }
}
Save-InstallerBitmap sidebar 164 314 104 '#191a1d'
Save-InstallerBitmap header 150 57 42 '#ffffff'
