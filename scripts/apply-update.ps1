param([string]$Root,[string]$Package,[int]$AppPid)
$ErrorActionPreference = 'Stop'
Wait-Process -Id $AppPid -ErrorAction SilentlyContinue
$backup = Join-Path (Split-Path -Parent $Root) ('.animethemes-backup-' + [guid]::NewGuid().ToString())
New-Item -ItemType Directory -Path $backup | Out-Null
$files = @('animethemes-encoder.exe','ffmpeg/bin/ffmpeg.exe','ffmpeg/bin/ffprobe.exe','ffmpeg/LICENSE','ffmpeg/README.txt','FFMPEG-BUILD.txt','README.md','LICENSE')
$modified = @()
try {
    foreach ($file in $files) {
        $source = Join-Path $Package $file
        $destination = Join-Path $Root $file
        if (!(Test-Path -LiteralPath $source -PathType Leaf)) { throw "Missing $file" }
        $previous = Join-Path $backup $file
        New-Item -ItemType Directory -Force (Split-Path -Parent $previous),(Split-Path -Parent $destination) | Out-Null
        if (Test-Path -LiteralPath $destination) { Copy-Item -LiteralPath $destination -Destination $previous -Force }
        $modified += $file
        Copy-Item -LiteralPath $source -Destination $destination -Force
    }
} catch {
    foreach ($file in $modified) {
        $previous = Join-Path $backup $file
        if (Test-Path -LiteralPath $previous) { Copy-Item -LiteralPath $previous -Destination (Join-Path $Root $file) -Force }
    }
}
Start-Process -FilePath (Join-Path $Root 'animethemes-encoder.exe')
