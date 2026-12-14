# Disposable GitHub-hosted scratch disk only. Never accept a disk number,
# image name, drive letter or directory from the caller.
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or !$env:RUNNER_TEMP) { throw 'CI only' }
$root = Join-Path $env:RUNNER_TEMP ([guid]::NewGuid().ToString())
New-Item -Type Directory -Path $root -ErrorAction Stop | Out-Null
$file = Join-Path $root 'scratch.vhd'
function Get-ScratchDisk {
    $image = Get-DiskImage -ImagePath $file -ErrorAction Stop
    $disk = @($image | Get-Disk -ErrorAction Stop)
    if (!$image.Attached -or $image.ImagePath -ne $file -or $disk.Count -ne 1 -or
        $disk[0].BusType -ne 'File Backed Virtual' -or $disk[0].IsSystem -or $disk[0].IsBoot -or
        $disk[0].Size -lt 120MB -or $disk[0].Size -gt 130MB) { throw 'Unverified scratch disk' }
    $disk[0]
}
try {
    $script = Join-Path $root 'create.txt'
    "create vdisk file=""$file"" maximum=128 type=expandable" | Set-Content -Encoding Ascii -LiteralPath $script
    diskpart.exe /s $script | Out-Null
    if ($LASTEXITCODE -ne 0) { throw 'VHD creation failed' }
    Mount-DiskImage -ImagePath $file -Access ReadWrite | Out-Null
    $disk = Get-ScratchDisk
    if ($disk.PartitionStyle -ne 'RAW') { throw 'Expected a fresh VHD' }
    $disk | Initialize-Disk -PartitionStyle GPT -PassThru | Out-Null
    $disk = Get-ScratchDisk
    $part = $disk | New-Partition -UseMaximumSize -AssignDriveLetter
    if (!$part.DriveLetter -or $part.DiskNumber -ne $disk.Number) { throw 'Wrong partition' }
    $part | Format-Volume -FileSystem NTFS -NewFileSystemLabel 'OtterFixture' -Confirm:$false | Out-Null
    foreach ($name in @('FOLDER.img','PRIVATE_MARKER_NTFS.img')) {
        Copy-Item -LiteralPath (Join-Path 'qa/generated' $name) -Destination "$($part.DriveLetter):\$name"
    }
    $target = "$($part.DriveLetter):\Photos"
    New-Item -ItemType Directory -Path "$target\Trips" -Force | Out-Null
    [IO.File]::WriteAllText("$target\one.txt",'first')
    [IO.File]::WriteAllText("$target\Trips\two.txt",'second')
    [IO.File]::WriteAllText("$($part.DriveLetter):\outside.txt",'outside')
    foreach ($leaf in @("$target\one.txt","$target\Trips\two.txt","$($part.DriveLetter):\outside.txt")) { [IO.File]::Delete($leaf) }
    Dismount-DiskImage -ImagePath $file | Out-Null
    Mount-DiskImage -ImagePath $file -Access ReadOnly | Out-Null
    $disk = Get-ScratchDisk
    $volume = $disk | Get-Partition | Get-Volume | Where-Object FileSystemLabel -eq 'OtterFixture'
    if (!$disk.IsReadOnly -or !$volume.DriveLetter) { throw 'Expected read-only scratch volume' }
    $env:DISKOTTER_TEST_VOLUME_ID = $volume.Path
    $env:DISKOTTER_CI_SCRATCH = $file
    cargo test --locked -p diskotter-winread --lib scratch_vhd -- --ignored --nocapture
    if ($LASTEXITCODE -ne 0) { throw 'Read-only VHD recovery failed' }
    $env:DISKOTTER_CI_READONLY = "$($volume.DriveLetter):\"
    cargo test --locked --manifest-path apps/desktop/Cargo.toml -- vhd_export --ignored --nocapture
    if ($LASTEXITCODE -ne 0) { throw 'Separate-volume save and retry failed' }
} finally {
    if ((Get-DiskImage -ImagePath $file -ErrorAction SilentlyContinue).Attached) { Dismount-DiskImage -ImagePath $file | Out-Null }
    Remove-Item -LiteralPath $root -Recurse -Force
}
