<#
.SYNOPSIS
  Creates a Hyper-V virtual machine for Meridian, starts it, and saves a boot log and a screenshot next to this script.
.DESCRIPTION
  Run in PowerShell as administrator, with meridian.iso in the same folder (or its parts, meridian.iso.001 and so on):
      powershell -ExecutionPolicy Bypass -File .\Start-Meridian.ps1
  It only ever creates or starts the machine with the given name. It never deletes or changes another machine or disk.
.PARAMETER Lan
  Puts the machine in your home network, so that your phone can reach its agent website there. Without it, the machine is
  on Hyper-V's own network, which only this PC can see. Works for a new and for an existing machine. If Hyper-V has no
  external switch yet, one named "Meridian LAN" is made, which interrupts this PC's network for a few seconds.
.PARAMETER Upgrade
  Puts the new meridian.iso into the machine you already have and starts it from there. Nothing on its disk changes until
  you choose "Update, Keep My Files" in Meridian. The machine has to be shut down first.
.EXAMPLE
  .\Start-Meridian.ps1 -Upgrade
.EXAMPLE
  .\Start-Meridian.ps1 -Generation 1 -Width 1280 -Height 800
#>
[CmdletBinding()]
param(
    [string]$Name = 'Meridian',
    [string]$Iso,
    [ValidateSet(1, 2)][int]$Generation = 2,
    [ValidateRange(0, 64)][int]$MemoryGB = 0, # 0: half of this computer's memory, from 4 up to 8
    [ValidateRange(1, 32)][int]$Processors = [Math]::Min(4, [Environment]::ProcessorCount),
    [ValidateRange(8, 2000)][int]$DiskGB = 40, # the file starts small and grows as it fills up
    [int]$Width = 1600,
    [int]$Height = 900,
    [ValidateRange(10, 600)][int]$WatchSeconds = 45,
    [switch]$Lan,
    [switch]$Upgrade,
    [switch]$NoWindow
)
$ErrorActionPreference = 'Stop'
# Windows PowerShell 5.1 does not know $PSScriptRoot yet while it fills in the parameters above
$here = if ($PSScriptRoot) { $PSScriptRoot } else { Split-Path -Parent $MyInvocation.MyCommand.Path }
if (-not $Iso) { $Iso = Join-Path $here 'meridian.iso' }

if (-not (Get-Command New-VM -ErrorAction SilentlyContinue)) {
    throw 'The Hyper-V PowerShell tools are not installed. Turn on "Hyper-V" in "Turn Windows features on or off", then restart.'
}
$me = New-Object Security.Principal.WindowsPrincipal ([Security.Principal.WindowsIdentity]::GetCurrent())
if (-not $me.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    throw 'Run this from PowerShell opened with "Run as administrator".'
}

# A switch that is connected to the home network: one that exists, or a new one on the adapter that leads to the internet
function Get-HomeSwitch {
    $found = Get-VMSwitch -SwitchType External -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($found) { return $found.Name }
    $route = Get-NetRoute -DestinationPrefix '0.0.0.0/0' -ErrorAction SilentlyContinue | Sort-Object { $_.RouteMetric + $_.InterfaceMetric } |
        Where-Object { Get-NetAdapter -InterfaceIndex $_.InterfaceIndex -Physical -ErrorAction SilentlyContinue } | Select-Object -First 1
    if (-not $route) { throw 'No network adapter of this PC leads to a home network, so -Lan cannot be used. Leave it out, and choose Everywhere in Meridian.' }
    $adapter = Get-NetAdapter -InterfaceIndex $route.InterfaceIndex
    Write-Host "Making the switch 'Meridian LAN' on '$($adapter.Name)'. The network of this PC stops for a few seconds."
    (New-VMSwitch -Name 'Meridian LAN' -NetAdapterName $adapter.Name -AllowManagementOS $true).Name
}

# The disc image. It is large, so it may come in parts that belong together; newer parts replace an older image.
function Get-Disc {
    $parts = @(Get-ChildItem -LiteralPath $here -File | Where-Object { $_.Name -match '^meridian\.iso\.\d{3}$' } | Sort-Object Name)
    $sums = Join-Path $here 'meridian.iso.sha256'; $whole = Join-Path $here 'meridian.iso'
    if ($Iso -ne $whole -or -not $parts -or -not (Test-Path -LiteralPath $sums)) {
        if (Test-Path -LiteralPath $Iso) { return (Resolve-Path -LiteralPath $Iso).Path }
        throw "Could not find $Iso. Put meridian.iso, or all of its parts and meridian.iso.sha256, next to this script, or pass -Iso."
    }
    $sum, $count = (Get-Content -LiteralPath $sums -TotalCount 1).Trim() -split '\s+'
    if (Test-Path -LiteralPath $whole) {
        Write-Host 'Checking meridian.iso.'
        if ((Get-FileHash -LiteralPath $whole -Algorithm SHA256).Hash -eq $sum) { return $whole }
    }
    if ($parts.Count -ne [int]$count) { throw "Found $($parts.Count) of the $count parts of meridian.iso in $here. Put all of them there, and no older ones, and run this again." }
    Write-Host "Joining the $count parts of meridian.iso. This happens once."
    $new = "$whole.new"; $out = [IO.File]::Create($new)
    try { foreach ($p in $parts) { $in = [IO.File]::OpenRead($p.FullName); try { $in.CopyTo($out, 4MB) } finally { $in.Dispose() } } } finally { $out.Dispose() }
    if ((Get-FileHash -LiteralPath $new -Algorithm SHA256).Hash -ne $sum) { Remove-Item -LiteralPath $new; throw 'The parts of meridian.iso are damaged or do not belong together. Download them again.' }
    try { Move-Item -LiteralPath $new -Destination $whole -Force } catch { throw "The older meridian.iso could not be replaced. Shut down the machine that uses it, then run this again. ($($_.Exception.Message))" }
    return $whole
}

$pipe = "meridian-$($Name -replace '[^A-Za-z0-9]', '')"
$vm = Get-VM -Name $Name -ErrorAction SilentlyContinue
if ($Upgrade -and -not $vm) { throw "There is no machine called '$Name' to upgrade. Leave out -Upgrade to make one, or give its name with -Name." }
if ($Upgrade) {
    if ($vm.State -ne 'Off') { throw "Shut Meridian down first: its menu at the top left, Shut Down. '$Name' is $($vm.State) at the moment." }
    $Iso = Get-Disc
    $dvd = Get-VMDvdDrive -VMName $Name | Select-Object -First 1
    if ($dvd) { Set-VMDvdDrive -VMName $Name -ControllerNumber $dvd.ControllerNumber -ControllerLocation $dvd.ControllerLocation -Path $Iso } else { Add-VMDvdDrive -VMName $Name -Path $Iso }
    if ($vm.Generation -eq 2) { Set-VMFirmware -VMName $Name -FirstBootDevice (Get-VMDvdDrive -VMName $Name | Select-Object -First 1) }
    else { Set-VMBios -VMName $Name -StartupOrder @('CD', 'IDE', 'LegacyNetworkAdapter', 'Floppy') }
    Write-Host "The new disc is in '$Name'. When Meridian has started, search for `"Install Meridian`", choose the disk and then `"Update, Keep My Files`"." -ForegroundColor Cyan
    Write-Host 'After that, restart. The disc can stay in: it notices that the disk is up to date and starts it.'
}
if ($vm) {
    if (-not $Upgrade) { Write-Host "Using the existing machine '$Name' with the disc it already has. To put a newer meridian.iso into it, shut it down and add -Upgrade." }
    if ($Lan) { Connect-VMNetworkAdapter -VMName $Name -SwitchName (Get-HomeSwitch) }
} else {
    $Iso = Get-Disc
    $folder = Join-Path (Get-VMHost).VirtualHardDiskPath $Name
    $disk = Join-Path $folder "$Name.vhdx"
    if (Test-Path -LiteralPath $disk) { throw "A disk already exists at $disk. Choose another -Name, or move that file away first." }
    New-Item -ItemType Directory -Force -Path $folder | Out-Null
    if ($MemoryGB -eq 0) { $MemoryGB = [int][Math]::Max(4, [Math]::Min(8, [Math]::Floor((Get-VMHost).MemoryCapacity / 2GB))) }

    Write-Host "Creating '$Name' (generation $Generation, $MemoryGB GB memory, $Processors processors, $DiskGB GB disk)."
    $vm = New-VM -Name $Name -Generation $Generation -MemoryStartupBytes ($MemoryGB * 1GB) -NewVHDPath $disk -NewVHDSizeBytes ($DiskGB * 1GB)
    try {
        Set-VM -Name $Name -ProcessorCount $Processors -StaticMemory
        try { Set-VM -Name $Name -AutomaticCheckpointsEnabled $false } catch { Write-Verbose 'This version of Windows has no automatic checkpoints.' }
        $switch = if ($Lan) { Get-HomeSwitch } else { (Get-VMSwitch -ErrorAction SilentlyContinue | Sort-Object { $_.Name -ne 'Default Switch' } | Select-Object -First 1).Name }
        if ($switch) { Connect-VMNetworkAdapter -VMName $Name -SwitchName $switch }
        else { Write-Warning 'No virtual switch was found, so the machine will have no network.' }

        if ($Generation -eq 2) {
            $dvd = Add-VMDvdDrive -VMName $Name -Path $Iso -Passthru
            # Secure Boot only accepts software signed by Microsoft; a home-built system is not
            Set-VMFirmware -VMName $Name -EnableSecureBoot Off -FirstBootDevice $dvd
        } else {
            Set-VMDvdDrive -VMName $Name -Path $Iso
            Set-VMBios -VMName $Name -StartupOrder @('CD', 'IDE', 'LegacyNetworkAdapter', 'Floppy')
        }
        try { Set-VMVideo -VMName $Name -ResolutionType Single -HorizontalResolution $Width -VerticalResolution $Height }
        catch { Write-Warning "Could not set ${Width}x${Height}: $($_.Exception.Message). You can choose a size later in Settings, Display." }
        Set-VMComPort -VMName $Name -Number 1 -Path "\\.\pipe\$pipe"
    } catch { throw "'$Name' was created but not fully set up: $($_.Exception.Message) Delete it in Hyper-V Manager, or run this again with another -Name." }
}

$wasRunning = $vm.State -eq 'Running'
if (-not $wasRunning) { Start-VM -Name $Name }
if (-not $NoWindow) { Start-Process vmconnect.exe -ArgumentList 'localhost', "`"$Name`"" }

# ---- watch it start: collect what the system writes to its serial port ----
$log = Join-Path $here "$Name-boot.log"
$text = New-Object System.Text.StringBuilder
$client = New-Object System.IO.Pipes.NamedPipeClientStream '.', $pipe, ([System.IO.Pipes.PipeDirection]::InOut), ([System.IO.Pipes.PipeOptions]::Asynchronous)
$end = (Get-Date).AddSeconds($WatchSeconds)
Write-Host "Watching it start for up to $WatchSeconds seconds."
try {
    $client.Connect(10000)
    $buffer = New-Object byte[] 4096
    $read = $client.ReadAsync($buffer, 0, $buffer.Length)
    while ((Get-Date) -lt $end) {
        if ($read.Wait(500)) {
            if ($read.Result -eq 0) { break }
            [void]$text.Append([System.Text.Encoding]::UTF8.GetString($buffer, 0, $read.Result))
            $read = $client.ReadAsync($buffer, 0, $buffer.Length)
        }
        if ($text.ToString().Contains('desktop ready')) { Start-Sleep -Seconds 4; break }
    }
} catch { [void]$text.AppendLine("(serial port not available: $($_.Exception.Message))") } finally { $client.Dispose() }

$state = Get-VM -Name $Name
$network = (Get-VMNetworkAdapter -VMName $Name | ForEach-Object { "$($_.SwitchName): $($_.Status)" }) -join '; '
@("Windows: $([Environment]::OSVersion.Version)", "Machine: generation $($state.Generation), $($state.State), up $($state.Uptime), heartbeat $($state.Heartbeat)", "Network: $network", '', $text.ToString()) |
    Set-Content -LiteralPath $log -Encoding UTF8

# ---- picture of its screen, taken by Hyper-V itself ----
$png = Join-Path $here "$Name-screen.png"
try {
    $ns = 'root\virtualization\v2'
    $system = Get-WmiObject -Namespace $ns -Class Msvm_ComputerSystem -Filter "Name='$($state.Id)'"
    $settings = $system.GetRelated('Msvm_VirtualSystemSettingData') | Where-Object { $_.VirtualSystemType -eq 'Microsoft:Hyper-V:System:Realized' } | Select-Object -First 1
    $service = Get-WmiObject -Namespace $ns -Class Msvm_VirtualSystemManagementService
    $shot = $service.GetVirtualSystemThumbnailImage($settings.__PATH, $Width, $Height)
    if ($shot.ReturnValue -ne 0 -or -not $shot.ImageData) { throw "Hyper-V returned code $($shot.ReturnValue)" }
    Add-Type -AssemblyName System.Drawing
    $bitmap = New-Object System.Drawing.Bitmap $Width, $Height, ([System.Drawing.Imaging.PixelFormat]::Format16bppRgb565)
    $area = New-Object System.Drawing.Rectangle 0, 0, $Width, $Height
    $bits = $bitmap.LockBits($area, [System.Drawing.Imaging.ImageLockMode]::WriteOnly, $bitmap.PixelFormat)
    for ($y = 0; $y -lt $Height; $y++) {
        [System.Runtime.InteropServices.Marshal]::Copy([byte[]]$shot.ImageData, $y * $Width * 2, [IntPtr]($bits.Scan0.ToInt64() + $y * $bits.Stride), $Width * 2)
    }
    $bitmap.UnlockBits($bits)
    $bitmap.Save($png, [System.Drawing.Imaging.ImageFormat]::Png)
    $bitmap.Dispose()
} catch { Write-Warning "No screenshot: $($_.Exception.Message)" }

Write-Host ''
if ($text.ToString().Contains('desktop ready')) { Write-Host 'Meridian started and its desktop is running.' -ForegroundColor Green }
elseif ($wasRunning) { Write-Host 'The machine was already running, so there was no start to watch. Shut it down and run this again for a full log.' }
else { Write-Host 'Meridian did not report a working desktop. The two files below show how far it got.' -ForegroundColor Yellow }
Write-Host "  $log"
if (Test-Path -LiteralPath $png) { Write-Host "  $png" }
