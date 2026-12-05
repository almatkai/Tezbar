[CmdletBinding(DefaultParameterSetName="FreshIdle")]
param(
    [Parameter(Mandatory)][string]$InstallDirectory,
    [Parameter(ParameterSetName="FreshIdle")][switch]$Idle,
    [Parameter(ParameterSetName="ExtensionIdle")][switch]$ExtensionIdle
)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
if (!('TezbarProbeWindow' -as [type])) {
    Add-Type @'
using System;
using System.Runtime.InteropServices;

public static class TezbarProbeWindow {
    private delegate bool Callback(IntPtr window, IntPtr context);
    [StructLayout(LayoutKind.Sequential)]
    private struct Rect { public int left, top, right, bottom; }
    [DllImport("user32.dll")] private static extern bool EnumWindows(Callback callback, IntPtr context);
    [DllImport("user32.dll")] private static extern bool IsWindowVisible(IntPtr window);
    [DllImport("user32.dll")] private static extern int GetWindowThreadProcessId(IntPtr window, out int pid);
    [DllImport("user32.dll")] private static extern bool GetWindowRect(IntPtr window, out Rect rect);
    [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr window, uint message, IntPtr key, IntPtr data);
    [DllImport("user32.dll")] public static extern bool RedrawWindow(IntPtr window, IntPtr rect, IntPtr region, uint flags);
    [DllImport("dwmapi.dll")] public static extern int DwmFlush();

    public static IntPtr Find(int pid, IntPtr exclude) {
        IntPtr found = IntPtr.Zero;
        EnumWindows(delegate(IntPtr window, IntPtr context) {
            int owner;
            Rect rect;
            GetWindowThreadProcessId(window, out owner);
            if (owner != pid || window == exclude || !IsWindowVisible(window) || !GetWindowRect(window, out rect))
                return true;
            if (rect.right - rect.left < 300 || rect.bottom - rect.top < 200)
                return true;
            found = window;
            return false;
        }, IntPtr.Zero);
        return found;
    }
}
'@
}

function Wait-Window([int]$OwnerId, [IntPtr]$Exclude = [IntPtr]::Zero) {
    $timer = [Diagnostics.Stopwatch]::StartNew()
    do {
        $handle = [TezbarProbeWindow]::Find($OwnerId, $Exclude)
        if ($handle -ne [IntPtr]::Zero) { return $handle }
        Start-Sleep -Milliseconds 3
    } while ($timer.Elapsed.TotalSeconds -lt 45)
    throw 'Timed out waiting for a visible Tezbar window'
}

function Send-Key([IntPtr]$Window, [int]$KeyCode) {
    foreach ($message in 0x100, 0x101) {
        if (![TezbarProbeWindow]::PostMessage($Window, $message, [IntPtr]$KeyCode, [IntPtr]1)) {
            throw 'Could not send a key to the isolated launcher'
        }
    }
}

$install = (Resolve-Path -LiteralPath $InstallDirectory).Path
$exe = (Get-Item -LiteralPath (Join-Path $install 'tezbar.exe')).FullName
$profileRoot = Join-Path ([IO.Path]::GetTempPath()) ('tezbar-probe-' + [guid]::NewGuid().ToString('N'))
[void][IO.Directory]::CreateDirectory((Join-Path $profileRoot 'config'))
[IO.File]::WriteAllText((Join-Path $profileRoot '.tezbar-native-preview'), "com.tezbar.preview.native`n")
[IO.File]::WriteAllText((Join-Path $profileRoot 'config/config.json'), '{"hasCompletedOnboarding":true}')
if ($ExtensionIdle) {
    $fixture = Join-Path $PSScriptRoot '..\..\tests\fixtures\extensions'
    $extension = Join-Path $profileRoot 'data\extensions\m09-native-fixtures'
    [void][IO.Directory]::CreateDirectory($extension)
    Copy-Item -LiteralPath (Join-Path $fixture 'src') -Destination $extension -Recurse
    Copy-Item -LiteralPath (Join-Path $fixture 'package.json') -Destination $extension
}
$launch = [Diagnostics.ProcessStartInfo]::new()
$launch.FileName = $exe
$launch.UseShellExecute = $false
$launch.Arguments = '--profile "' + $profileRoot + '" --resources "' + $install + '"'
if (!$Idle) { $launch.Arguments += ' --show' }
$result = [ordered]@{ profile = $profileRoot; residentActivation = [bool]$Idle }
$clock = [Diagnostics.Stopwatch]::StartNew()
$app = [Diagnostics.Process]::Start($launch)
$activation = $null
try {
    if ($Idle) {
        Start-Sleep -Seconds 60
        $app.Refresh()
        $result.workingSetBytes = $app.WorkingSet64
        $result.privateBytes = $app.PrivateMemorySize64
        $result.threads = $app.Threads.Count
        $result.children = @(Get-CimInstance Win32_Process -Filter "ParentProcessId=$($app.Id)" | ForEach-Object Name)
        if ([TezbarProbeWindow]::Find($app.Id, [IntPtr]::Zero) -ne [IntPtr]::Zero) { throw 'Launcher was already visible' }
        $launch.Arguments += ' --show'
        $clock.Restart()
        $activation = [Diagnostics.Process]::Start($launch)
    }
    $window = Wait-Window $app.Id
    $result.visibleMs = $clock.Elapsed.TotalMilliseconds
    if (![TezbarProbeWindow]::RedrawWindow($window, [IntPtr]::Zero, [IntPtr]::Zero, 0x101)) { throw 'RedrawWindow failed' }
    if ([TezbarProbeWindow]::DwmFlush() -ne 0) { throw 'DwmFlush failed' }
    $result.paintFlushMs = $clock.Elapsed.TotalMilliseconds

    $tree = [Windows.Automation.TreeScope]::Descendants
    $root = [Windows.Automation.AutomationElement]::FromHandle($window)
    $edit = [Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::NameProperty, 'Search apps, files and commands')
    while (!$root.FindFirst($tree, $edit)) {
        if ($clock.Elapsed.TotalSeconds -gt 30) { throw 'Launcher search field unavailable' }
        Start-Sleep -Milliseconds 8
    }
    $result.searchFieldReadyMs = $clock.Elapsed.TotalMilliseconds
    $listItem = [Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::ControlTypeProperty, [Windows.Automation.ControlType]::ListItem)
    if ($ExtensionIdle) {
        foreach ($char in 'Fixture List'.ToCharArray()) {
            if (![TezbarProbeWindow]::PostMessage($window, 0x102, [IntPtr][int]$char, [IntPtr]1)) { throw 'Character input failed' }
        }
        $clock.Restart()
        do {
            $rows = $root.FindAll($tree, $listItem)
            if ($rows.Count -and $rows[0].Current.Name -eq 'Fixture List') { break }
            if ($clock.Elapsed.TotalSeconds -gt 15) { throw 'Extension fixture missing from launcher results' }
            Start-Sleep -Milliseconds 50
        } while ($true)
        Send-Key $window 13
        $clock.Restart()
        $item = [Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::NameProperty, 'Item 0')
        while (!$root.FindFirst($tree, $item)) {
            if ($clock.Elapsed.TotalSeconds -gt 120) { throw 'Extension did not render its list' }
            Start-Sleep -Milliseconds 50
        }
        $result.extensionReadyMs = $clock.Elapsed.TotalMilliseconds
        Send-Key $window 27
        $clock.Restart()
        while (!$root.FindFirst($tree, $edit)) {
            if ($clock.Elapsed.TotalSeconds -gt 15) { throw 'Extension did not return to the launcher' }
            Start-Sleep -Milliseconds 25
        }
        if (![TezbarProbeWindow]::PostMessage($window, 0x10, [IntPtr]::Zero, [IntPtr]::Zero)) { throw 'Close-to-hide failed' }
        $clock.Restart()
        while ([TezbarProbeWindow]::Find($app.Id, [IntPtr]::Zero) -ne [IntPtr]::Zero) {
            if ($clock.Elapsed.TotalSeconds -gt 10) { throw 'Launcher remained visible' }
            Start-Sleep -Milliseconds 10
        }
        Start-Sleep -Seconds 60
        $app.Refresh()
        $result.appWorkingSetBytes = $app.WorkingSet64
        $result.appPrivateBytes = $app.PrivateMemorySize64
        $result.treeWorkingSetBytes = $result.appWorkingSetBytes
        $result.treePrivateBytes = $result.appPrivateBytes
        $result.descendants = @()
        $processes = Get-CimInstance Win32_Process -Property ProcessId, ParentProcessId, Name
        $parents = @($app.Id)
        while ($parents.Count) {
            $children = @($processes | Where-Object { $parents -contains $_.ParentProcessId })
            $parents = @($children | ForEach-Object ProcessId)
            foreach ($child in $children) {
                $process = Get-Process -Id $child.ProcessId -ErrorAction SilentlyContinue
                if (!$process) { continue }
                $result.descendants += [pscustomobject]@{
                    name = $child.Name
                    workingSetBytes = $process.WorkingSet64
                    privateBytes = $process.PrivateMemorySize64
                }
                $result.treeWorkingSetBytes += $process.WorkingSet64
                $result.treePrivateBytes += $process.PrivateMemorySize64
                $process.Dispose()
            }
        }
        [pscustomobject]$result | ConvertTo-Json -Depth 4
        return
    }
    $queries = [ordered]@{ clipboard = 'Clipboard History'; snippets = 'Snippets'; vault = 'Open Vault'; disk = 'Show Disk Usage'; settings = 'Open Settings' }
    $samples = @()
    $previous = ''
    foreach ($round in 0..4) {
        foreach ($query in $queries.Keys) {
            foreach ($char in $previous.ToCharArray()) { Send-Key $window 8 }
            $clock.Restart()
            foreach ($char in $query.ToCharArray()) {
                if (![TezbarProbeWindow]::PostMessage($window, 0x102, [IntPtr][int]$char, [IntPtr]1)) { throw 'Character input failed' }
            }
            do {
                $rows = @($root.FindAll($tree, $listItem) | ForEach-Object { $_.Current.Name })
                if ($rows -contains $queries[$query] -and $rows -contains "Add quick note: $query") { break }
                if ($clock.Elapsed.TotalSeconds -gt 15) { throw "Missing results for $query" }
                Start-Sleep -Milliseconds 8
            } while ($true)
            if ($round -gt 0) { $samples += $clock.Elapsed.TotalMilliseconds }
            $previous = $query
        }
    }
    $ordered = @($samples | Sort-Object)
    $result.querySamplesMs = $samples
    $result.queryP50Ms = ($ordered[9] + $ordered[10]) / 2
    $result.queryP95Ms = $ordered[18]
    if ($rows[0] -ne 'Open Settings') { throw 'Unexpected first Settings result' }
    $clock.Restart()
    Send-Key $window 13
    $settings = Wait-Window $app.Id $window
    $result.settingsVisibleMs = $clock.Elapsed.TotalMilliseconds
    $settingsRoot = [Windows.Automation.AutomationElement]::FromHandle($settings)
    $knowledge = [Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::NameProperty, 'Knowledge')
    while (!$settingsRoot.FindFirst($tree, $knowledge)) {
        if ($clock.Elapsed.TotalSeconds -gt 30) { throw 'Settings categories unavailable' }
        Start-Sleep -Milliseconds 8
    }
    $result.settingsReadyMs = $clock.Elapsed.TotalMilliseconds
    [pscustomobject]$result | ConvertTo-Json
} finally {
    foreach ($process in @($app, $activation)) {
        if ($process -and !$process.HasExited) { $process.Kill(); $process.WaitForExit() }
        if ($process) { $process.Dispose() }
    }
}
