$ErrorActionPreference='Stop'
$ProgressPreference='SilentlyContinue'
$repo='https://api.github.com/repos/mfshaho/polygon'
$headers=@{ Accept='application/vnd.github+json'; 'User-Agent'='Polygon-Desktop' }
try {
    $r=Invoke-RestMethod "$repo/releases/latest" -Headers $headers -TimeoutSec 20
} catch {
    if ($_.Exception.Response.StatusCode.value__ -ne 404) {throw}
    $project=Invoke-RestMethod $repo -Headers $headers -TimeoutSec 15
    if ($project.full_name -ne 'mfshaho/polygon') {throw}
    'none'
    exit 0
}
if ($r.draft -or $r.prerelease -or $r.tag_name -cnotmatch '^v?[0-9]{1,9}\.[0-9]{1,9}\.[0-9]{1,9}$') { exit 3 }
foreach($file in 'Polygon-Windows-x64.zip','Polygon-Windows-x64-preview.zip','polygon.exe'){
    $a=@($r.assets | Where-Object { $_.name -ceq $file -and $_.state -eq 'uploaded' })
    if ($a.Count -eq 1 -and $a[0].size -gt 0 -and $a[0].size -le 100MB -and $a[0].digest -match '^sha256:[a-f0-9]{64}$'){
        "$($r.tag_name) $file $($a[0].digest.Substring(7))"
        exit 0
    }
}
$r.tag_name
