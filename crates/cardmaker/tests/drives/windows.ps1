# Drives for tests/drives.rs on Windows: virtual disks in files, never anything else.
#   windows.ps1 own | attach NAME | detach NAME
param([string]$do, [string]$name)
$ErrorActionPreference = 'Stop'
$file = Join-Path $env:BOOTY_DISKS "$name.vhd"
switch ($do) {
  'own' { Get-Disk | Where-Object BusType -ne 'File Backed Virtual' | ForEach-Object { "\\.\PhysicalDrive$($_.Number)" } }
  'attach' {
    if ($name -eq 'slot') { exit 3 }
    if (-not (Test-Path $file)) {
      $size = if ($name -eq 'small') { 64 } else { 14000 }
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
