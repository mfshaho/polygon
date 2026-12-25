$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\Polygon.ps1"
$root = Join-Path $PSScriptRoot "..\desktop\target\package-test-$([guid]::NewGuid())"
$root = [IO.Path]::GetFullPath($root)
$dest = Join-Path $root 'User Programs'
$menu = Join-Path $root 'Start'
$payload = Join-Path $root 'polygon.exe'
$receipt = Join-Path $root 'polygon.sha256'
$testExe = Join-Path $dest 'polygon.exe'
[IO.Directory]::CreateDirectory($menu) | Out-Null
function Set-TestPayload($content) {
    [IO.File]::WriteAllText($payload,$content)
    [IO.File]::WriteAllText($receipt,(Get-FileHash -LiteralPath $payload).Hash)
}
Set-TestPayload 'v1'
Invoke-PolygonPackage $root $dest $menu
if ([IO.File]::ReadAllText($testExe) -ne 'v1') { throw 'Install failed' }
Set-TestPayload 'v2'
Invoke-PolygonPackage $root $dest $menu
if ([IO.File]::ReadAllText($testExe) -ne 'v2') { throw 'Upgrade failed' }
Set-TestPayload 'v3'
$failed = $false
try { Invoke-PolygonPackage $root $dest (Join-Path $root 'missing\menu') } catch { $failed = $true }
if (!$failed -or [IO.File]::ReadAllText($testExe) -ne 'v2') { throw 'Rollback failed' }
[IO.File]::WriteAllText($payload,'tampered')
$failed = $false
try { Invoke-PolygonPackage $root $dest $menu } catch { $failed = $true }
if (!$failed) { throw 'Bad payload accepted' }
$keep = Join-Path $dest 'preserve.txt'
[IO.File]::WriteAllText($keep,'keep')
Invoke-PolygonPackage $root $dest $menu -Remove -RemoveStartup {param($file) if ($file -ne $testExe) {throw 'Wrong startup target'}}
if ((Test-Path -LiteralPath $testExe) -or (Get-ChildItem -LiteralPath $menu) -or !(Test-Path -LiteralPath $keep)) {throw 'Removal failed'}
Remove-Item -LiteralPath $keep,$payload,$receipt
foreach ($folder in @($dest,$menu,$root)) { [IO.Directory]::Delete($folder) }
Write-Output 'Install, upgrade, rollback, integrity rejection and removal passed.'
