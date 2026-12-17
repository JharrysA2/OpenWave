<#
.SNOPSIS
  Prepara build\staging con el backend Rust y las herramientas pineadas para
  que `tauri build` pueda empaquetarlo en el MSI.

.DESCRIPTION
  build\staging\backend\openwave-backend.exe   binario Rust release
  build\staging\yt-dlp\yt-dlp.exe              yt-dlp standalone 2026.11.23
  build\staging\qjs\qjs.exe                    QuickJS-ng 0.18.0 (retos JS)
  build\staging\ffmpeg\ffmpeg.exe              ffmpeg (MP3 y calidad «Baja»)
  build\staging\licenses\                      licencias de las herramientas
  build\staging\.openwave-installed            marca del layout empaquetado

  Todo se descarga a build\cache (herramientas y licencias) y se verifica por
  SHA-256 contra los pines de este script; el backend se compila con cargo
  desde src-tauri\backend.

  Idempotente: si existe build\staging\.ready y no han cambiado el código del
  backend Rust ni los pines, no hace nada. Usa -Force para reconstruir a mano.

.NOTES
  Se ejecuta en Windows:  powershell -NoProfile -ExecutionPolicy Bypass -File scripts\prepare-runtime.ps1
  Desde WSL:             powershell.exe -NoProfile -ExecutionPolicy Bypass -File 'C:\...\OpenWave\scripts\prepare-runtime.ps1'
#>
param(
    [switch]$Force     # reconstruir aunque el marcador .ready esté vigente
)

$ErrorActionPreference = 'Stop'
$ConfirmPreference = 'None'                # nunca preguntar: CI/headless no puede responder
$ProgressPreference = 'SilentlyContinue'   # sin barra de progreso: descargas mucho más rápidas

if ($env:OS -ne 'Windows_NT') {
    throw 'prepare-runtime.ps1 solo se ejecuta en Windows.'
}

$root = Split-Path -Parent $PSScriptRoot
$cache = Join-Path $root 'build\cache'
$stage = Join-Path $root 'build\staging'
$marker = Join-Path $stage '.ready'
$installedMarker = Join-Path $stage '.openwave-installed'
$backendSrc = Join-Path $root 'src-tauri\backend'
$backendDst = Join-Path $stage 'backend'
$ytdlpDir = Join-Path $stage 'yt-dlp'
$qjsDir = Join-Path $stage 'qjs'
$ffmpegDir = Join-Path $stage 'ffmpeg'
$licensesDir = Join-Path $stage 'licenses'

# Version del layout del staging. Subirla al cambiar como se empaqueta
# invalida los .ready antiguos.
$LayoutVersion = 3

# ── Pines (URL + SHA-256) ────────────────────────────────────────────────────
$YtDlpVersion = '2026.11.23'
$YtDlpUrl = "https://github.com/yt-dlp/yt-dlp/releases/download/$YtDlpVersion/yt-dlp.exe"
$YtDlpSha256 = '622ed48023cac1daa52a3bf3a6ac38f03514de214b5f0fa069389fd0f6d17e5c'

$QjsVersion = '0.18.0'
$QjsUrl = "https://github.com/quickjs-ng/quickjs/releases/download/v$QjsVersion/qjs-windows-x86_64.exe"
$QjsSha256 = 'ff03398d74ea6e6bd3a8e58058f7003225abcac229d7d57775b7aaae812a49c7'

$FfmpegVersion = '9.0.2'
# Espejo en GitHub del mismo asset que publica gyan.dev (sha256 identico):
# gyan.dev devuelve 503 con Retry-After en picos y rompia el release en CI.
$FfmpegUrl = "https://github.com/GyanD/codexffmpeg/releases/download/$FfmpegVersion/ffmpeg-$FfmpegVersion-essentials_build.zip"
$FfmpegSha256 = '60f467265b1e312373dbcd92200c2618a74850f98d3d078e94296bb3fa2047ba'

$LicYtDlpUrl = "https://raw.githubusercontent.com/yt-dlp/yt-dlp/$YtDlpVersion/LICENSE"
$LicYtDlpSha256 = '7e12e5df4bae12cb21581ba157ced20e1986a0508dd10d0e8a4ab9a4cf94e85c'
$LicYtDlpThirdUrl = "https://raw.githubusercontent.com/yt-dlp/yt-dlp/$YtDlpVersion/THIRD_PARTY_LICENSES.txt"
$LicYtDlpThirdSha256 = '510233b06ab5222b087d3384ac82ee3f369fde9991fb71e08175d88b72383584'
$LicQjsUrl = "https://raw.githubusercontent.com/quickjs-ng/quickjs/v$QjsVersion/LICENSE"
$LicQjsSha256 = '96f73f9d2a16c21a36b418f06073be26e7d6d5e7c1bc99756b21a4f2c74ef171'
$LicFfmpegUrl = 'https://raw.githubusercontent.com/FFmpeg/FFmpeg/n8.1.3/COPYING.GPLv3'
$LicFfmpegSha256 = '8ceb4b9ee5adedde47b31e975c1d90c73ad27b6b165a1dcd80c7c545eb65b903'

$script:pins = @(
    $YtDlpVersion, $YtDlpSha256,
    $QjsVersion, $QjsSha256,
    $FfmpegVersion, $FfmpegSha256,
    $LicYtDlpSha256, $LicYtDlpThirdSha256, $LicQjsSha256, $LicFfmpegSha256
) -join '|'

# ── Utilidades ───────────────────────────────────────────────────────────────
function Get-Sha256([string]$path) {
    (Get-FileHash -Algorithm SHA256 -LiteralPath $path).Hash.ToLower()
}

# Hash de texto normalizado (CRLF -> LF): en Windows el checkout deja CRLF y
# algunas herramientas (p. ej. tauri build sobre Cargo.toml) reescriben en LF;
# el contenido es el mismo y no debe invalidar el staging.
function Get-SourceSha256([string]$path) {
    $text = [System.IO.File]::ReadAllText($path).Replace("`r`n", "`n")
    $sha = [System.Security.Cryptography.SHA256]::Create()
    $bytes = [System.Text.Encoding]::UTF8.GetBytes($text)
    ([BitConverter]::ToString($sha.ComputeHash($bytes)) -replace '-', '').ToLower()
}

# Hash canonico del codigo Rust del backend (mismo algoritmo que verify-msi.ps1).
function Get-BackendCodeHash([string]$repoRoot) {
    $files = New-Object System.Collections.Generic.List[object]
    $srcDir = Join-Path $repoRoot 'src-tauri\backend\src'
    Get-ChildItem -Path $srcDir -Recurse -File | ForEach-Object { $files.Add($_) }
    # Cargo.lock se excluye: Cargo puede reescribirlo durante el build en el
    # runner (resolucion de dependencias por plataforma) sin cambiar el codigo
    # empaquetado, y hacia fallar el gate de frescura de verify-msi.
    foreach ($rel in @('src-tauri\backend\Cargo.toml', 'src-tauri\Cargo.toml')) {
        $p = Join-Path $repoRoot $rel
        if (Test-Path -LiteralPath $p) { $files.Add((Get-Item -LiteralPath $p)) }
    }
    $parts = foreach ($f in ($files | Sort-Object { ($_.FullName.Substring($repoRoot.Length).TrimStart('\')).ToLowerInvariant() })) {
        $rel = $f.FullName.Substring($repoRoot.Length).TrimStart('\').Replace('\', '/').ToLowerInvariant()
        '{0} {1}' -f $rel, (Get-SourceSha256 $f.FullName)
    }
    $sha = [System.Security.Cryptography.SHA256]::Create()
    $bytes = [System.Text.Encoding]::UTF8.GetBytes(($parts -join "`n"))
    ([BitConverter]::ToString($sha.ComputeHash($bytes)) -replace '-', '').ToLower()
}

function Get-PinnedFile([string]$url, [string]$dest, [string]$expectedSha, [string]$what) {
    if (-not (Test-Path -LiteralPath $dest) -or ((Get-Sha256 $dest) -ne $expectedSha.ToLower())) {
        $dir = Split-Path -Parent $dest
        if (-not (Test-Path -LiteralPath $dir)) { New-Item -ItemType Directory -Force -Path $dir | Out-Null }
        Write-Host "  descargando $what ..."
        $lastErr = $null
        for ($attempt = 1; $attempt -le 3; $attempt++) {
            try {
                Invoke-WebRequest -UseBasicParsing -Uri $url -OutFile $dest -TimeoutSec 600
                $lastErr = $null
                break
            } catch {
                $lastErr = $_
                if (Test-Path -LiteralPath $dest) { Remove-Item -Force -LiteralPath $dest }
                if ($attempt -lt 3) {
                    Write-Host "  fallo temporal ($($_.Exception.Message)); reintento $attempt/3"
                    Start-Sleep -Seconds (3 * $attempt)
                }
            }
        }
        if ($lastErr) {
            throw "No se pudo descargar $what ($url): $($lastErr.Exception.Message)"
        }
    }
    $actual = Get-Sha256 $dest
    if ($actual -ne $expectedSha.ToLower()) {
        if (Test-Path -LiteralPath $dest) { Remove-Item -Force -LiteralPath $dest }
        throw ("Hash distinto en $what.`n  esperado: $expectedSha`n  obtenido: $actual`n" +
               "Si el proveedor publico una version nueva, actualiza el pin en scripts\\prepare-runtime.ps1.")
    }
    $dest
}

# Ejecuta un comando nativo y devuelve salida + codigo de salida.
function Invoke-Native([string]$exe, [string[]]$argumentList) {
    $previous = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    try {
        $out = (& $exe @argumentList 2>&1 | Out-String)
        $code = $LASTEXITCODE
    } finally {
        $ErrorActionPreference = $previous
    }
    [pscustomobject]@{ Output = $out; ExitCode = $code }
}

function Invoke-Checked([string]$exe, [string[]]$argumentList, [string]$what) {
    $r = Invoke-Native $exe $argumentList
    if ($r.ExitCode -ne 0) {
        throw "$what ha fallado (codigo $($r.ExitCode)):`n$($r.Output)"
    }
    $r.Output
}

function Test-RequiresRebuild {
    if ($Force) { return $true }
    if (-not (Test-Path -LiteralPath $marker)) { return $true }
    try {
        $prev = Get-Content -Raw -LiteralPath $marker | ConvertFrom-Json
    } catch {
        return $true
    }
    if ($prev.layoutVersion -ne $LayoutVersion) {
        Write-Host '  el layout del staging ha cambiado: se reconstruye.'
        return $true
    }
    if ($prev.pins -ne $script:pins) {
        Write-Host '  cambiaron los pines de herramientas: se reconstruye.'
        return $true
    }
    if ($prev.backendHash -ne $script:backendHash) {
        Write-Host '  el backend Rust ha cambiado: se reconstruye.'
        return $true
    }
    foreach ($p in @($backendDst, $ytdlpDir, $qjsDir, $ffmpegDir, $licensesDir, $installedMarker)) {
        if (-not (Test-Path -LiteralPath $p)) { return $true }
    }
    return $false
}

if (-not (Test-Path -LiteralPath $backendSrc)) { throw "No existe $backendSrc" }
if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    throw 'No se encuentra cargo en el PATH (hace falta para compilar openwave-backend).'
}
$script:backendHash = Get-BackendCodeHash $root

if (-not (Test-RequiresRebuild)) {
    Write-Host "Runtime ya preparado (build\staging\.ready). Usa -Force para reconstruir."
    return
}

Write-Host '== OpenWave: preparacion del staging (Rust + yt-dlp + QuickJS + ffmpeg) =='

# ── 1. Descargas con hash ────────────────────────────────────────────────────
Write-Host '[1/7] Descargas (build\cache)'
$ytdlpFile = Get-PinnedFile $YtDlpUrl (Join-Path $cache 'yt-dlp.exe') $YtDlpSha256 "yt-dlp $YtDlpVersion"
$qjsFile = Get-PinnedFile $QjsUrl (Join-Path $cache 'qjs-windows-x86_64.exe') $QjsSha256 "QuickJS-ng $QjsVersion"
$ffmpegZip = Get-PinnedFile $FfmpegUrl (Join-Path $cache "ffmpeg-$FfmpegVersion-essentials_build.zip") $FfmpegSha256 "ffmpeg $FfmpegVersion"
$licYtDlp = Get-PinnedFile $LicYtDlpUrl (Join-Path $cache 'yt-dlp-LICENSE') $LicYtDlpSha256 'licencia yt-dlp'
$licYtDlpThird = Get-PinnedFile $LicYtDlpThirdUrl (Join-Path $cache 'yt-dlp-THIRD_PARTY_LICENSES.txt') $LicYtDlpThirdSha256 'licencias de terceros de yt-dlp'
$licQjs = Get-PinnedFile $LicQjsUrl (Join-Path $cache 'quickjs-ng-LICENSE') $LicQjsSha256 'licencia QuickJS-ng'
$licFfmpeg = Get-PinnedFile $LicFfmpegUrl (Join-Path $cache 'ffmpeg-COPYING.GPLv3') $LicFfmpegSha256 'licencia ffmpeg'

# ── 2. Staging limpio ────────────────────────────────────────────────────────
Write-Host '[2/7] Staging limpio'
if (Test-Path -LiteralPath $stage) { Remove-Item -Recurse -Force -LiteralPath $stage }
New-Item -ItemType Directory -Force -Path $backendDst, $ytdlpDir, $qjsDir, $ffmpegDir, $licensesDir | Out-Null

# ── 3. Backend Rust ──────────────────────────────────────────────────────────
Write-Host '[3/7] Backend Rust -> build\staging\backend\openwave-backend.exe'
$manifest = Join-Path $root 'src-tauri\Cargo.toml'
$null = Invoke-Checked 'cargo' @('build', '--manifest-path', $manifest, '--release', '-p', 'openwave-backend') 'cargo build openwave-backend'
$backendBin = Join-Path $root 'src-tauri\target\release\openwave-backend.exe'
if (-not (Test-Path -LiteralPath $backendBin)) {
    throw "No se genero $backendBin tras cargo build openwave-backend."
}
Copy-Item -LiteralPath $backendBin -Destination (Join-Path $backendDst 'openwave-backend.exe') -Force

# ── 4. yt-dlp ────────────────────────────────────────────────────────────────
Write-Host "[4/7] yt-dlp $YtDlpVersion -> build\staging\yt-dlp"
$ytdlpDest = Join-Path $ytdlpDir 'yt-dlp.exe'
Copy-Item -LiteralPath $ytdlpFile -Destination $ytdlpDest -Force
$ytdlpVer = (Invoke-Checked $ytdlpDest @('--version') 'yt-dlp --version').Trim()
if ($ytdlpVer -ne $YtDlpVersion) {
    throw "yt-dlp inesperado: '$ytdlpVer' (se esperaba $YtDlpVersion)."
}
Write-Host "  yt-dlp $ytdlpVer"

# ── 5. QuickJS-ng ────────────────────────────────────────────────────────────
Write-Host "[5/7] QuickJS-ng $QjsVersion -> build\staging\qjs"
$qjsDest = Join-Path $qjsDir 'qjs.exe'
Copy-Item -LiteralPath $qjsFile -Destination $qjsDest -Force
$qjsVer = (Invoke-Checked $qjsDest @('--version') 'QuickJS --version').Trim()
if ($qjsVer -ne $QjsVersion) {
    throw "QuickJS-ng inesperado: '$qjsVer' (se esperaba $QjsVersion)."
}
$qjsRun = Invoke-Checked $qjsDest @('-e', 'console.log("ok")') 'QuickJS -e'
if ($qjsRun.Trim() -ne 'ok') { throw "QuickJS-ng no ejecuta scripts: $qjsRun" }

# ── 6. ffmpeg ────────────────────────────────────────────────────────────────
Write-Host "[6/7] ffmpeg $FfmpegVersion -> build\staging\ffmpeg"
$ffmpegTmp = Join-Path $env:TEMP ("openwave-ffmpeg-" + [guid]::NewGuid().ToString('N'))
Add-Type -AssemblyName System.IO.Compression.FileSystem
[System.IO.Compression.ZipFile]::ExtractToDirectory($ffmpegZip, $ffmpegTmp)
try {
    $ff = Get-ChildItem -Path $ffmpegTmp -Recurse -File -Filter 'ffmpeg.exe' | Select-Object -First 1
    if (-not $ff) { throw 'No se encontro ffmpeg.exe dentro del zip de ffmpeg.' }
    Copy-Item -LiteralPath $ff.FullName -Destination (Join-Path $ffmpegDir 'ffmpeg.exe') -Force
} finally {
    Remove-Item -Recurse -Force -LiteralPath $ffmpegTmp -ErrorAction SilentlyContinue
}

# ── 7. Licencias, smoke test y marcador ──────────────────────────────────────
Write-Host '[7/7] Licencias, smoke test y marcador'
Copy-Item -LiteralPath $licYtDlp -Destination (Join-Path $licensesDir 'yt-dlp-LICENSE') -Force
Copy-Item -LiteralPath $licYtDlpThird -Destination (Join-Path $licensesDir 'yt-dlp-THIRD_PARTY_LICENSES.txt') -Force
Copy-Item -LiteralPath $licQjs -Destination (Join-Path $licensesDir 'quickjs-ng-LICENSE') -Force
Copy-Item -LiteralPath $licFfmpeg -Destination (Join-Path $licensesDir 'ffmpeg-COPYING.GPLv3') -Force
[System.IO.File]::WriteAllText($installedMarker, "layout=rust`n", (New-Object System.Text.UTF8Encoding($false)))

# Smoke test contra el staging: arranca el binario Rust igual que la app
# instalada y comprueba /health.
$smokeId = [guid]::NewGuid().ToString('N')
$smokeDir = Join-Path $env:TEMP "openwave-smoke-$smokeId"
$smokeErr = Join-Path $env:TEMP "openwave-smoke-$smokeId.err.log"
$smokeOut = Join-Path $env:TEMP "openwave-smoke-$smokeId.out.log"
New-Item -ItemType Directory -Force -Path $smokeDir | Out-Null
$smokeExe = Join-Path $backendDst 'openwave-backend.exe'
$smokeProc = $null
$oldDataDir = $env:OPENWAVE_DATA_DIR
$oldYtdlp = $env:OPENWAVE_YTDLP
$oldQjs = $env:OPENWAVE_QJS
$oldFfmpeg = $env:OPENWAVE_FFMPEG
try {
    if (Get-NetTCPConnection -LocalPort 8765 -State Listen -ErrorAction SilentlyContinue) {
        throw 'El puerto 8765 ya esta en uso: cierra OpenWave antes de empaquetar (el smoke test arranca el backend).'
    }
    $env:OPENWAVE_DATA_DIR = $smokeDir
    $env:OPENWAVE_YTDLP = $ytdlpDest
    $env:OPENWAVE_QJS = $qjsDest
    $env:OPENWAVE_FFMPEG = (Join-Path $ffmpegDir 'ffmpeg.exe')
    $smokeProc = Start-Process -FilePath $smokeExe -WorkingDirectory $env:TEMP `
        -RedirectStandardError $smokeErr -RedirectStandardOutput $smokeOut -PassThru -WindowStyle Hidden
    $up = $false
    for ($i = 0; $i -lt 120 -and -not $up; $i++) {
        Start-Sleep -Milliseconds 500
        if ($smokeProc.HasExited) { break }
        try {
            $r = Invoke-WebRequest -Uri 'http://127.0.0.1:8765/health' -UseBasicParsing -TimeoutSec 2
            if ($r.StatusCode -eq 200 -and $r.Content -match 'OpenWave') { $up = $true }
        } catch { }
    }
    if (-not $up) {
        $err = if (Test-Path -LiteralPath $smokeErr) { Get-Content -Raw -LiteralPath $smokeErr } else { '(sin stderr)' }
        throw "El backend Rust no ha arrancado desde el staging.`n--- stderr ---`n$err"
    }
    Write-Host '  backend Rust arrancado y GET /health -> 200'
} finally {
    if ($smokeProc -and -not $smokeProc.HasExited) {
        Stop-Process -Id $smokeProc.Id -Force -ErrorAction SilentlyContinue
        Start-Sleep -Milliseconds 800
    }
    $env:OPENWAVE_DATA_DIR = $oldDataDir
    $env:OPENWAVE_YTDLP = $oldYtdlp
    $env:OPENWAVE_QJS = $oldQjs
    $env:OPENWAVE_FFMPEG = $oldFfmpeg
    Remove-Item -Recurse -Force -LiteralPath $smokeDir -ErrorAction SilentlyContinue
    Remove-Item -Force -LiteralPath $smokeErr, $smokeOut -ErrorAction SilentlyContinue
}

$sizeBackend = (Get-ChildItem -Path $backendDst -Recurse -File -ErrorAction SilentlyContinue | Measure-Object -Property Length -Sum).Sum
$sizeYtdlp = (Get-ChildItem -Path $ytdlpDir -Recurse -File -ErrorAction SilentlyContinue | Measure-Object -Property Length -Sum).Sum
$sizeQjs = (Get-ChildItem -Path $qjsDir -Recurse -File -ErrorAction SilentlyContinue | Measure-Object -Property Length -Sum).Sum
$sizeFfmpeg = (Get-ChildItem -Path $ffmpegDir -Recurse -File -ErrorAction SilentlyContinue | Measure-Object -Property Length -Sum).Sum
Write-Host ''
Write-Host ("Backend  : {0:N1} MB" -f ($sizeBackend / 1MB))
Write-Host ("yt-dlp   : {0:N1} MB" -f ($sizeYtdlp / 1MB))
Write-Host ("QuickJS  : {0:N1} MB" -f ($sizeQjs / 1MB))
Write-Host ("FFmpeg   : {0:N1} MB" -f ($sizeFfmpeg / 1MB))
Write-Host 'Listo: build\staging preparado para tauri build.'

# Recalcular tras el build: si Cargo hubiera tocado algun fichero del conjunto
# hash, el marcador debe reflejar el estado final que vera verify-msi.
$script:backendHash = Get-BackendCodeHash $root
$markerData = @{
    layoutVersion = $LayoutVersion
    pins          = $script:pins
    ytdlp         = $YtDlpVersion
    quickjs       = $QjsVersion
    ffmpeg        = $FfmpegVersion
    backendHash   = $script:backendHash
    createdAt     = (Get-Date).ToString('o')
} | ConvertTo-Json
[System.IO.File]::WriteAllText($marker, $markerData, (New-Object System.Text.UTF8Encoding($false)))

# Deja el codigo de salida en 0: ejecutado como paso de CI, el wrapper de
# `shell: pwsh` acaba con `exit $LASTEXITCODE`, y un $LASTEXITCODE heredado
# marcaria el paso como fallido aunque todo haya ido bien.
$global:LASTEXITCODE = 0
