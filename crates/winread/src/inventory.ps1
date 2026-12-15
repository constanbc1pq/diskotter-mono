# Static query. No user input or filesystem path is interpolated here.
$ErrorActionPreference='Stop'
$ProgressPreference='SilentlyContinue'
[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
$systemPartition = @(Get-Partition -DriveLetter ($env:SystemRoot.Substring(0,1)))
if ($systemPartition.Count -ne 1) { throw 'system identity unavailable' }
$rows = @(
    foreach ($d in (Get-Disk | Sort-Object Number)) {
        if ($null -eq $d.Number -or $d.IsOffline -or $d.IsClustered -or
            $d.HealthStatus -ne 'Healthy' -or $d.PartitionStyle -notin @('GPT','MBR') -or
            $d.BusType -notin @('USB','SATA','ATA','NVMe','SD','MMC','SAS') -or
            $d.LogicalSectorSize -notin @(512,4096) -or $d.PhysicalSectorSize -notin @(512,4096)) { continue }
        $id=([string]$d.UniqueId).Trim()
        if (!$id) { $id=([string]$d.SerialNumber).Trim() }
        if (!$id) { continue }
        $parts=@(Get-Partition -DiskNumber $d.Number | Sort-Object Offset)
        # Offer only unlocked data volumes on the boot device. No EFI, WinRE or MSR.
        $startup = ($d.Number -eq $systemPartition[0].DiskNumber -or $d.IsBoot -ne $false -or
            $d.IsSystem -ne $false -or @($parts | Where-Object { $_.IsSystem -or $_.IsBoot }).Count -gt 0)
        $items=@(
            foreach ($p in ($parts | Sort-Object Offset)) {
                if ($p.IsHidden -or $p.IsOffline -or $p.IsShadowCopy -or
                    $p.Type -notin @('Basic','IFS','FAT32','FAT16','FAT12','FAT32 LBA','FAT16 LBA')) { continue }
                $vols=@($p | Get-Volume -ErrorAction SilentlyContinue)
                if ($vols.Count -ne 1) { continue }
                $v=$vols[0]
                if ($v.FileSystem -notin @('NTFS','FAT32','exFAT') -or $v.HealthStatus -ne 'Healthy' -or
                    !$v.Path -or $p.AccessPaths -notcontains $v.Path) { continue }
                $letter=''
                if ([string]$v.DriveLetter -match '^[a-z]$') { $letter=([string]$v.DriveLetter).ToUpperInvariant() }
                if ($startup -and (!$letter -or $v.FileSystem -ne 'NTFS' -or $p.IsSystem -and !$p.IsBoot)) { continue }
                [pscustomobject]@{number=$p.PartitionNumber;letter=$letter;guid=[string]$v.Path;start=[uint64]$p.Offset;bytes=[uint64]$p.Size;fs=[string]$v.FileSystem}
            }
        )
        if ($items.Count -gt 0) {
            [pscustomobject]@{number=$d.Number;startup=[bool]$startup;bytes=[uint64]$d.Size;sector=$d.LogicalSectorSize;model=[string]$d.FriendlyName;
                bus=[string]$d.BusType;identity=$id;partitions=$items}
        }
    }
)
ConvertTo-Json -InputObject $rows -Compress -Depth 5
