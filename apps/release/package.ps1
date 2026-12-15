param([switch]$Sign,[long]$BuildNumber=0)
$ErrorActionPreference = 'Stop'
$Root = (Resolve-Path "$PSScriptRoot/../..").Path
$version = (Get-Content "$Root/apps/desktop/tauri.conf.json" -Raw | ConvertFrom-Json).version
if ($version -notmatch '^\d+\.\d+\.\d+$') { throw 'Invalid app version' }
$exe = "$Root/apps/desktop/target/release/diskotter-desktop.exe"
$destination = "$Root/apps/desktop/target/package"
$setup = "$destination/DiskOtter-Setup-x64.exe"
New-Item -ItemType Directory -Path $destination -Force | Out-Null
$compiler = Get-Command ISCC.exe -ErrorAction SilentlyContinue
if ($compiler) { $iscc = $compiler.Source } else { $iscc = "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe" }
if (!(Test-Path $iscc)) { throw 'Install Inno Setup 6 to build this package' }
function Set-DiskOtterSignature([string]$file) {
    $result = Set-AuthenticodeSignature -FilePath $file -Certificate $certificate -HashAlgorithm SHA256 -TimestampServer $conf.windows_timestamp_url
    if ($result.Status -ne 'Valid') { throw 'Publisher verification failed' }
}
if ($Sign) {
    $conf = Get-Content "$Root/config/release.local.json" -Raw | ConvertFrom-Json
    $pub = Get-Content "$Root/config/public.json" -Raw | ConvertFrom-Json
    $id = $conf.windows_certificate_store_thumbprint
    if ($id -notmatch '^[0-9A-Fa-f]{40}$' -or $id -ne $pub.windows_publisher_thumbprint -or $BuildNumber -le 0 -or $conf.windows_timestamp_url -notmatch '^https://') { throw 'Missing release configuration' }
    $certificate = Get-Item "Cert:\CurrentUser\My\$id"
    Set-DiskOtterSignature $exe
}
& $iscc /Qp "/DAppVersion=$version" "/DBinary=$exe" "/DDestination=$destination" "$PSScriptRoot/DiskOtter.iss"
if ($LASTEXITCODE -ne 0 -or !(Test-Path $setup)) { throw 'Setup compilation failed' }
if ($Sign) {
    Set-DiskOtterSignature $setup
    foreach ($binary in @($exe,$setup)) {
        $kind = if ($binary -eq $setup) { 'installer' } else { 'update' }
        python "$PSScriptRoot/manage.py" sign --kind $kind --source $binary --build $BuildNumber --manifest "$binary.$BuildNumber.json"
        if ($LASTEXITCODE -ne 0) { throw 'Release signing failed' }
    }
}
Get-FileHash -Algorithm SHA256 $exe,$setup
