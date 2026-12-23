# Drives for tests/drives.rs on Windows: virtual disks in files, never anything else.
#   windows.ps1 own | size FOLDER | check DRIVE | attach NAME | detach NAME
param([string]$do, [string]$name)
$ErrorActionPreference = 'Stop'
$file = Join-Path $env:BOOTY_DISKS "$name.vhd"
switch ($do) {
  'own' { Get-Disk | Where-Object BusType -ne 'File Backed Virtual' | ForEach-Object { "\\.\PhysicalDrive$($_.Number)" } }
  'size' { ([IO.DriveInfo]$name).TotalSize }
  'check' {
    $letter = (Get-Partition -DiskNumber ($name -replace '\D') -PartitionNumber 2).DriveLetter
    chkdsk "${letter}:"
    if ($LASTEXITCODE) { throw 'chkdsk found something' }
  }
  'attach' {
    if ($name -eq 'slot') { exit 3 }
    if (-not (Test-Path $file)) {
      $size = switch ($name) { 'small' { 64 } 'large' { 60000 } default { 14000 } }
      $script = Join-Path $env:BOOTY_DISKS 'create.txt'
      "create vdisk file=`"$file`" maximum=$size type=expandable" | Set-Content -Encoding ascii $script
      diskpart /s $script | Out-Null
      if ($LASTEXITCODE) { throw 'diskpart failed' }
    }
    Mount-DiskImage -ImagePath $file -Access $(if ($name -eq 'locked') { 'ReadOnly' } else { 'ReadWrite' }) | Out-Null
    "\\.\PhysicalDrive$((Get-DiskImage -ImagePath $file).Number)"
  }
  'detach' { if ((Get-DiskImage -ImagePath $file).Attached) { Dismount-DiskImage -ImagePath $file | Out-Null } }
  default { exit 3 }
}
