$ErrorActionPreference='Stop'
$ProgressPreference='SilentlyContinue'
$exe=$env:POLYGON_EXE
$folder=[IO.Path]::GetDirectoryName($exe)
$receipt=Join-Path $folder 'polygon.sha256'
$parent=Get-Process -Id $env:POLYGON_PARENT
$old=(Get-FileHash -LiteralPath $exe).Hash
$tracked=[IO.File]::Exists($receipt)
if ($tracked -and [IO.File]::ReadAllText($receipt).Trim() -ne $old) {exit 4}
$work=New-Item -ItemType Directory -Path (Join-Path $folder ([guid]::NewGuid().ToString()))
$asset=Join-Path $work.FullName 'download.zip'
$next=Join-Path $work.FullName 'polygon.exe'
$backup=Join-Path $work.FullName 'previous.exe'
$changed=$false
$approved=$false
try {
    $url="https://github.com/mfshaho/polygon/releases/download/$env:POLYGON_TAG/$env:POLYGON_ASSET"
    Invoke-WebRequest -UseBasicParsing -Uri $url -OutFile $asset -TimeoutSec 180
    if ((Get-FileHash -LiteralPath $asset).Hash -ne $env:POLYGON_HASH) {exit 5}
    if ($env:POLYGON_ASSET -eq 'polygon.exe') {
        [IO.File]::Move($asset,$next)
    } else {
        Add-Type -AssemblyName System.IO.Compression.FileSystem
        $zip=[IO.Compression.ZipFile]::OpenRead($asset)
        try {
            $entry=@($zip.Entries | Where-Object { $_.FullName -ceq 'polygon.exe' })
            if ($entry.Count -ne 1 -or $entry[0].Length -gt 100MB) {exit 5}
            [IO.Compression.ZipFileExtensions]::ExtractToFile($entry[0],$next)
        } finally {$zip.Dispose()}
    }
    $sum=(Get-FileHash -LiteralPath $next).Hash
    $sig=Get-AuthenticodeSignature -LiteralPath $next
    if ($sig.Status -ne 'Valid') {exit 6}
    $current=Get-AuthenticodeSignature -LiteralPath $exe
    if ($current.SignerCertificate -and $current.SignerCertificate.Subject -ne $sig.SignerCertificate.Subject) {exit 6}
    [Console]::WriteLine('ready')
    if ([Console]::ReadLine() -ne 'install') {return}
    $approved=$true
    if (!$parent.WaitForExit(20000)) {throw 'Polygon still running'}
    if ((Get-FileHash -LiteralPath $exe).Hash -ne $old -or (Get-FileHash -LiteralPath $next).Hash -ne $sum) {throw 'Files changed'}
    [IO.File]::Replace($next,$exe,$backup)
    $changed=$true
    if ($tracked) {[IO.File]::WriteAllText($receipt,$sum)}
    Start-Process -FilePath $exe -WorkingDirectory $folder
    $changed=$false
    [IO.File]::Delete($backup)
} catch {
    if ($changed) {
        [IO.File]::Replace($backup,$exe,$next)
        if ($tracked) {[IO.File]::WriteAllText($receipt,$old)}
    }
    if ($approved) {
        Add-Type -AssemblyName System.Windows.Forms
        [void][Windows.Forms.MessageBox]::Show('Update failed. Reopen Polygon to retry.','Polygon')
    }
    exit 1
} finally {
    [IO.File]::Delete($next)
    [IO.File]::Delete($asset)
    if (![IO.File]::Exists($backup)) {[IO.Directory]::Delete($work.FullName)}
}
