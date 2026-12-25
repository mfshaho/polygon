$ErrorActionPreference = 'Stop'
$target = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..\desktop\target'))
$folder = Join-Path $target 'package'
[IO.Directory]::CreateDirectory($folder) | Out-Null
$exe = Join-Path $folder 'polygon.exe'
$script = Join-Path $folder 'Polygon.ps1'
$receipt = Join-Path $folder 'polygon.sha256'
$instructions = Join-Path $folder 'Install.txt'
Copy-Item -LiteralPath (Join-Path $target 'release\polygon.exe') -Destination $exe
Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'Polygon.ps1') -Destination $script
[IO.File]::WriteAllText($receipt,(Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash)
@"
Polygon for Windows x64 | Unsigned development preview
Exit Polygon before installing or upgrading. Extract the entire archive.
From PowerShell in the extracted folder, run .\Polygon.ps1 to install for this user.
Open Polygon from Start. Startup is optional in Settings.
Keep this archive. To remove Polygon, run .\Polygon.ps1 -Uninstall from the extracted folder.
Your profiles remain in %LOCALAPPDATA%\Polygon. No drivers are included.
If script execution is blocked, keep the system policy and use polygon.exe directly.
"@ | Set-Content -LiteralPath $instructions -Encoding ascii
$zip = Join-Path $target 'Polygon-Windows-x64-preview.zip'
Compress-Archive -LiteralPath $exe,$script,$receipt,$instructions -DestinationPath $zip -Force
Get-FileHash -LiteralPath $zip,$exe -Algorithm SHA256 | Format-List
