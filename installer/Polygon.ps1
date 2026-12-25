# Standard-user package. Keep this script with polygon.exe and polygon.sha256.
[CmdletBinding()]
param([switch]$Uninstall)

function Invoke-PolygonPackage {
    param([string]$Source, [string]$Folder, [string]$Menu, [switch]$Remove, [scriptblock]$RemoveStartup)
    $ErrorActionPreference = 'Stop'
    $exe = Join-Path $Folder 'polygon.exe'
    $receipt = Join-Path $Folder 'polygon.sha256'
    $shortcut = Join-Path $Menu 'Polygon.lnk'
    $shell = New-Object -ComObject WScript.Shell
    $installed = Test-Path -LiteralPath $exe
    foreach ($file in @($Folder,$exe,$receipt,$shortcut)) {
        if ((Test-Path -LiteralPath $file) -and ((Get-Item -LiteralPath $file -Force).Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            throw 'Refusing to change a redirected package path.'
        }
    }
    if ($installed -ne (Test-Path -LiteralPath $receipt)) { throw 'Incomplete or unrelated installation. No files changed.' }
    if ($installed) {
        $old = (Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash
        if ($old -ne [IO.File]::ReadAllText($receipt).Trim()) { throw 'Installed executable has changed. No files changed.' }
    }
    $linked = Test-Path -LiteralPath $shortcut
    if ($linked -and $shell.CreateShortcut($shortcut).TargetPath -ne $exe) { throw 'Another application owns the shortcut.' }
    if ($Remove) {
        if (!$installed) { return }
        $lock = [IO.File]::Open($exe,'Open','ReadWrite','None')
        $lock.Dispose()
        & $RemoveStartup $exe
        if ($linked) { Remove-Item -LiteralPath $shortcut }
        Remove-Item -LiteralPath $exe
        Remove-Item -LiteralPath $receipt
        if (!(Get-ChildItem -LiteralPath $Folder -Force)) { [IO.Directory]::Delete($Folder) }
        return
    }
    $payload = Join-Path $Source 'polygon.exe'
    $sum = [IO.File]::ReadAllText((Join-Path $Source 'polygon.sha256')).Trim()
    if ($sum -ne (Get-FileHash -LiteralPath $payload -Algorithm SHA256).Hash) { throw 'Package checksum mismatch.' }
    [IO.Directory]::CreateDirectory($Folder) | Out-Null
    $stage = Join-Path $Folder ([guid]::NewGuid().ToString())
    $backup = "$stage.previous"
    $changed = $false
    try {
        [IO.File]::Copy($payload,$stage)
        if ((Get-FileHash -LiteralPath $stage -Algorithm SHA256).Hash -ne $sum) { throw 'Staged copy failed verification.' }
        if ($installed) { [IO.File]::Replace($stage,$exe,$backup) }
        else { [IO.File]::Move($stage,$exe) }
        $changed = $true
        [IO.File]::WriteAllText($receipt,$sum)
        if (!$linked) {
            $link = $shell.CreateShortcut($shortcut)
            $link.TargetPath = $exe
            $link.WorkingDirectory = $Folder
            $link.Save()
        }
    } catch {
        if ($changed) {
            if ($installed) {
                [IO.File]::Replace($backup,$exe,"$stage.failed")
                [IO.File]::WriteAllText($receipt,$old)
                Remove-Item -LiteralPath "$stage.failed"
            } else {
                Remove-Item -LiteralPath $exe
                if (Test-Path -LiteralPath $receipt) { Remove-Item -LiteralPath $receipt }
            }
        }
        throw
    } finally {
        if (Test-Path -LiteralPath $stage) { Remove-Item -LiteralPath $stage }
    }
    if (Test-Path -LiteralPath $backup) { Remove-Item -LiteralPath $backup }
}

if ($MyInvocation.InvocationName -ne '.') {
    $ErrorActionPreference = 'Stop'
    $folder = Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'Programs\Polygon'
    $menu = [Environment]::GetFolderPath('Programs')
    Invoke-PolygonPackage -Source $PSScriptRoot -Folder $folder -Menu $menu -Remove:$Uninstall -RemoveStartup {
        param($target)
        $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Software\Microsoft\Windows\CurrentVersion\Run',$true)
        if ($null -ne $key) {
            try {
                if ($key.GetValue('Polygon',$null,'DoNotExpandEnvironmentNames') -ceq ('"' + $target + '"') -and $key.GetValueKind('Polygon') -eq 'String') {
                    $key.DeleteValue('Polygon')
                }
            } finally { $key.Dispose() }
        }
    }
    if ($Uninstall) { Write-Output 'Polygon removed. Your profile library is preserved.' }
    else { Write-Output 'Polygon installed for this user. Open Polygon from Start.' }
}
