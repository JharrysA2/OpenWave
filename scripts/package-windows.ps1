<#
.SNOPSIS
  Compila el instalador MSI de OpenWave en Windows (siguiente-siguiente-siguiente).

.DESCRIPTION
  1. scripts\generate-license.ps1 -> build\windows\licencia.txt (texto del
     diálogo de licencia) + licencia.rtf (para revisión).
  1b. scripts\generate-installer-art.ps1 -> build\windows\banner.bmp y
     dialog.bmp (gráficos de marca del asistente).
  2. scripts\prepare-runtime.ps1  -> build\staging con backend Rust,
     yt-dlp, QuickJS-ng, ffmpeg y licencias (se salta si el marcador .ready
     está vigente).
  2b. scripts\package-appx.ps1    -> build\windows\openwave-identity.msix/.cer
     (paquete sparse de identidad: un solo grupo «OpenWave» en el Task
     Manager; va al MSI via bundle.resources y lo registra la SAC
     RegisterIdentity al instalar; ver docs/PERFORMANCE.md §9.3).
  3. npx tauri build --bundles msi.
  3b. scripts\msi-postprocess.ps1 -> ajustes de tipografía del MSI enlazado
     (sin negrita en los títulos; WixUI_Font_Bigger a 11 pt).
  4. Copia el MSI a build\windows con un nombre limpio y muestra hash/tamaño.

.USO
  powershell -NoProfile -ExecutionPolicy Bypass -File scripts\package-windows.ps1
  powershell -NoProfile -ExecutionPolicy Bypass -File scripts\package-windows.ps1 -SkipRuntime
#>
param(
    [switch]$SkipLicense,   # no regenerar la licencia (ya generada)
    [switch]$SkipRuntime,   # no tocar build\staging (ya preparado con -Force)
    [switch]$NoOpen         # no abrir la carpeta de salida al terminar
)

$ErrorActionPreference = 'Stop'
$ConfirmPreference = 'None'          # nunca preguntar: CI/headless no puede responder
$ProgressPreference = 'SilentlyContinue'

if ($env:OS -ne 'Windows_NT') {
    throw 'package-windows.ps1 solo se ejecuta en Windows.'
}

$root = Split-Path -Parent $PSScriptRoot
$confPath = Join-Path $root 'src-tauri\tauri.conf.json'

Push-Location $root
try {
    Write-Host '== OpenWave: empaquetado del instalador MSI =='

    # ── 0. Prerrequisitos ────────────────────────────────────────────────────
    foreach ($tool in @('node', 'npm', 'cargo')) {
        if (-not (Get-Command $tool -ErrorAction SilentlyContinue)) {
            throw "No se encuentra '$tool' en el PATH."
        }
    }
    $tauriCli = Join-Path $root 'node_modules\.bin\tauri.cmd'
    if (-not (Test-Path -LiteralPath $tauriCli)) {
        throw 'Falta @tauri-apps/cli: ejecuta "npm install" en la raiz del repositorio.'
    }
    if (-not (Test-Path -LiteralPath $confPath)) { throw "No existe $confPath" }

    # ── 1. Licencia ──────────────────────────────────────────────────────────
    if (-not $SkipLicense) {
        Write-Host ''
        Write-Host '--- Licencia ---'
        # Un `throw` dentro del hijo se propaga y, con EAP=Stop, aborta este
        # script; no se comprueba $LASTEXITCODE porque el hijo puede dejar un
        # codigo no cero deliberado (la comprobacion de pip sale 1 al no
        # existir). Las postcondiciones de abajo validan el resultado.
        & (Join-Path $root 'scripts\generate-license.ps1')
    }
    $licenseTxt = Join-Path $root 'build\windows\licencia.txt'
    if (-not (Test-Path -LiteralPath $licenseTxt)) {
        throw "No existe ${licenseTxt}: ejecuta scripts\\generate-license.ps1 (o quita -SkipLicense)."
    }

    # ── 1b. Graficos del asistente ──────────────────────────────────────────
    # banner.bmp (493x58) y dialog.bmp (493x312) que tauri.conf.json inyecta
    # como WixUIBannerBmp/WixUIDialogBmp. Se regeneran siempre: es rapido y
    # el script es el unico dueno de esos ficheros.
    Write-Host ''
    Write-Host '--- Graficos del asistente ---'
    & (Join-Path $root 'scripts\generate-installer-art.ps1')

    # ── 2. Runtime embebido ──────────────────────────────────────────────────
    if (-not $SkipRuntime) {
        Write-Host ''
        Write-Host '--- Runtime embebido ---'
        & (Join-Path $root 'scripts\prepare-runtime.ps1')
    }
    $marker = Join-Path $root 'build\staging\.ready'
    if (-not (Test-Path -LiteralPath $marker)) {
        throw 'build\staging no esta preparado: ejecuta scripts\prepare-runtime.ps1 sin -SkipRuntime.'
    }
    foreach ($req in @(
        (Join-Path $root 'build\staging\backend\openwave-backend.exe'),
        (Join-Path $root 'build\staging\yt-dlp\yt-dlp.exe'),
        (Join-Path $root 'build\staging\qjs\qjs.exe'),
        (Join-Path $root 'build\staging\ffmpeg\ffmpeg.exe'),
        (Join-Path $root 'build\staging\.openwave-installed')
    )) {
        if (-not (Test-Path -LiteralPath $req)) {
            throw "build\staging incompleto: falta $req (relanza scripts\prepare-runtime.ps1 -Force)."
        }
    }

    # ── 2b. Paquete sparse de identidad (plan C: agrupacion en TV) ────
    # openwave-identity.msix/.cer: tauri.conf.json (bundle.resources) los
    # mete en el MSI y la SAC RegisterIdentity registra el paquete al
    # instalar, de modo que OpenWave.exe y sus hijos WebView2 comparten
    # identidad de paquete y el Administrador de Tareas muestra UN solo
    # grupo «OpenWave». Hay que ANTES de `npx tauri build` (los resources
    # tienen que existir al empaquetar). Ver docs/PERFORMANCE.md §9.3.
    Write-Host ''
    Write-Host '--- Paquete de identidad (sparse msix) ---'
    & (Join-Path $root 'scripts\package-appx.ps1')

    # ── 3. Build del MSI ─────────────────────────────────────────────────────
    Write-Host ''
    Write-Host '--- npx tauri build --bundles msi ---'
    $version = (Get-Content -Raw -LiteralPath $confPath | ConvertFrom-Json).version
    & $tauriCli build --bundles msi
    if ($LASTEXITCODE -ne 0) { throw "tauri build ha fallado (codigo $LASTEXITCODE)." }

    # ── 4. Post-proceso y resultado ──────────────────────────────────────────
    $msiDir = Join-Path $root "src-tauri\target\release\bundle\msi"
    $expected = Join-Path $msiDir "OpenWave_${version}_x64_es-ES.msi"
    if (Test-Path -LiteralPath $expected) {
        $msi = Get-Item -LiteralPath $expected
    } else {
        $msi = Get-ChildItem -Path $msiDir -Filter '*.msi' -ErrorAction SilentlyContinue |
               Sort-Object LastWriteTime -Descending | Select-Object -First 1
        if (-not $msi) { throw "No se ha generado ningun MSI en $msiDir" }
    }

    # Tipografia (quita la negrita de los titulos, 12 -> 11 pt en los titulos
    # grandes): UPDATE directo sobre las tablas del MSI ya enlazado.
    Write-Host ''
    & (Join-Path $root 'scripts\msi-postprocess.ps1') -MsiPath $msi.FullName

    $outDir = Join-Path $root 'build\windows'
    if (-not (Test-Path -LiteralPath $outDir)) { New-Item -ItemType Directory -Force -Path $outDir | Out-Null }
    $clean = Join-Path $outDir "OpenWave-$version-x64-es-ES.msi"
    Copy-Item -LiteralPath $msi.FullName -Destination $clean -Force

    # ── Gate: verify-msi ─────────────────────────────────────────────────────
    #    Blinda el payload: icono del taskbar (PRI en la raíz + variantes
    #    TargetSize/altform-unplated + AppList + BackgroundColor transparent),
    #    identidad sparse, LaunchApplication... Si una futura actualización
    #    lo rompe, el build FALLA aquí antes de dar por bueno el instalador.
    #    Ver docs/PERFORMANCE.md §9.3 y §10.
    Write-Host ''
    Write-Host '--- verify-msi (gate) ---'
    & (Join-Path $root 'scripts\verify-msi.ps1') -MsiPath $clean
    if ($LASTEXITCODE -ne 0) { throw "verify-msi ha fallado (codigo $LASTEXITCODE): el payload no es valido (icono/taskbar/registro)." }

    $size = (Get-Item -LiteralPath $clean).Length
    $hash = (Get-FileHash -Algorithm SHA256 -LiteralPath $clean).Hash.ToLower()

    Write-Host ''
    Write-Host '== Instalador generado =='
    Write-Host "  $clean"
    Write-Host ("  tamano : {0:N1} MB" -f ($size / 1MB))
    Write-Host "  sha256 : $hash"
    Write-Host ''
    Write-Host 'Siguiente paso: checklist de aceptacion en docs\instalador\README.md'
    Write-Host "(el MSI original tambien sigue en $msiDir)"

    if (-not $NoOpen) {
        Start-Process explorer.exe -ArgumentList "/select,`"$clean`"" -ErrorAction SilentlyContinue
    }
} finally {
    Pop-Location
}
