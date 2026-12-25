# Lab build for Phase 7A. Launch as standard user with reviewed SHA-256 digest.
param([Parameter(Mandatory)][ValidatePattern('^[0-9a-fA-F]{64}$')][string]$ExpectedHash)
$ErrorActionPreference = 'Stop'
$source = (Resolve-Path -LiteralPath "$PSScriptRoot\..\target\release\polygon-usb.exe").Path
if ((Get-FileHash -LiteralPath $source).Hash -ne $ExpectedHash) { throw 'Build hash mismatch' }
# Pass fixed operations and reviewed digest by value. Never elevate a writable script file.
$install = @'
$ErrorActionPreference = 'Stop'
$directory = 'C:\Program Files\Polygon USB'
$file = [IO.Path]::Combine($directory,'polygon-usb.exe')
$upgrade = [IO.Directory]::Exists($directory)
if ($upgrade) {
    $previous = (Get-FileHash -LiteralPath $file).Hash
    if ($previous -notin @('3BD611B9026A0ACDF00140DA7F3496E29B2ED5498EEFE7C555C4C4A0F173A257','99C266FDF3B98A3E0F085498AA2542943381973984945A9F64B6EAD4965686BF')) { throw 'Unexpected installed helper' }
    $lock = [IO.File]::Open([IO.Path]::Combine($directory,'busy'),[IO.FileMode]::Open,[IO.FileAccess]::Write,[IO.FileShare]::None)
}
$bytes = [IO.File]::ReadAllBytes('__SOURCE__')
$actual = [BitConverter]::ToString([Security.Cryptography.SHA256]::Create().ComputeHash($bytes)).Replace('-','')
if ($actual -ne '__HASH__') { throw 'Source changed' }
if (-not $upgrade) { New-Item -ItemType Directory -Path $directory -ErrorAction Stop | Out-Null }
$stage = $file + '.new'
$stream = [IO.File]::Open($stage,[IO.FileMode]::CreateNew,[IO.FileAccess]::Write,[IO.FileShare]::None)
try { $stream.Write($bytes,0,$bytes.Length); $stream.Flush($true) } finally { $stream.Dispose() }
if ($upgrade) {
    [IO.File]::Replace($stage,$file,($file + '.' + $previous + '.previous'))
    $lock.Dispose()
} else { [IO.File]::Move($stage,$file) }
'@
$install = $install.Replace('__HASH__',$ExpectedHash).Replace('__SOURCE__',$source.Replace("'","''"))
$arguments = '-NoProfile -NonInteractive -Command "' + $install + '"'
$p = Start-Process -FilePath 'C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe' -WorkingDirectory 'C:\Windows\System32' -Verb RunAs -ArgumentList $arguments -PassThru -Wait -WindowStyle Hidden
if ($p.ExitCode -ne 0) { throw "Helper installation failed ($($p.ExitCode))" }
$helper = 'C:\Program Files\Polygon USB\polygon-usb.exe'
if ((Get-FileHash -LiteralPath $helper).Hash -ne $ExpectedHash) { throw 'Installed hash mismatch' }
Write-Output 'Protected helper installed and verified.'
