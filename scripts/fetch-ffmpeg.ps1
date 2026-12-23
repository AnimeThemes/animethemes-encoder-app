# Downloads the FFmpeg build pinned in ffmpeg.json and returns its directory.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$cache = Join-Path $root '.ffmpeg-cache'
$pin = Get-Content -LiteralPath (Join-Path $root 'ffmpeg.json') -Raw | ConvertFrom-Json
$directory = Join-Path $cache "ffmpeg-$($pin.version)"
$marker = Join-Path $directory 'sha256.txt'

if ((Test-Path -LiteralPath $marker) -and (Get-Content -LiteralPath $marker -Raw).Trim() -eq $pin.sha256) {
    return $directory
}

New-Item -ItemType Directory -Force $cache | Out-Null
$archive = Join-Path $cache ([IO.Path]::GetFileName($pin.url))
$valid = { (Test-Path -LiteralPath $archive) -and (Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash -eq $pin.sha256 }
if (!(& $valid)) {
    & curl.exe --fail --location --silent --show-error $pin.url --output $archive
    if ($LASTEXITCODE -ne 0) {
        throw "The FFmpeg download failed with code $LASTEXITCODE."
    }
    if (!(& $valid)) {
        throw 'FFmpeg SHA-256 verification failed.'
    }
}

New-Item -ItemType Directory -Force $directory | Out-Null
& "$env:SystemRoot\System32\tar.exe" -xf $archive -C $directory --strip-components 1
if ($LASTEXITCODE -ne 0) {
    throw "The FFmpeg extraction failed with code $LASTEXITCODE."
}
foreach ($tool in 'ffmpeg.exe', 'ffprobe.exe') {
    if (!(Test-Path -LiteralPath (Join-Path $directory "bin/$tool"))) {
        throw 'The FFmpeg archive has an unexpected layout.'
    }
}
# Written last, so an interrupted extraction is repeated.
Set-Content -LiteralPath $marker -Value $pin.sha256 -Encoding ascii
return $directory
