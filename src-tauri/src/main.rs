#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

/// Fija el AppUserModelID ANTES de crear la ventana/WebView: sin él Windows
/// agrupa los procesos de WebView2 como «Administrador de WebView2» en vez de
/// «OpenWave». La clave HKCU AppUserModelId\com.soundwave.app la crea el
/// instalador; en desarrollo basta el AUMID del proceso.
#[cfg(windows)]
fn set_appusermodel_id() {
    use windows::core::w;
    use windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;

    // El identificador es el mismo que `bundle.identifier` en
    // tauri.conf.json (com.soundwave.app): mantenerlos sincronizados.
    unsafe {
        let _ = SetCurrentProcessExplicitAppUserModelID(w!("com.soundwave.app"));
    }
}

fn main() {
    #[cfg(windows)]
    set_appusermodel_id();
    #[cfg(target_os = "linux")]
    aplicar_workarounds_webkit();
    app_lib::run();
}

/// Detecta una GPU por vendor o driver en `/sys/class/drm`.
#[cfg(target_os = "linux")]
fn hay_gpu_con(vendor_objetivo: &str, drivers: &[&str]) -> bool {
    let Ok(entradas) = std::fs::read_dir("/sys/class/drm") else {
        return false;
    };
    for entrada in entradas.flatten() {
        if !entrada.file_name().to_string_lossy().starts_with("card") {
            continue;
        }
        let device = entrada.path().join("device");
        if let Ok(vendor) = std::fs::read_to_string(device.join("vendor")) {
            if vendor.trim() == vendor_objetivo {
                return true;
            }
        }
        if let Ok(driver) = std::fs::read_link(device.join("driver")) {
            if driver
                .file_name()
                .and_then(|nombre| nombre.to_str())
                .is_some_and(|nombre| drivers.contains(&nombre))
            {
                return true;
            }
        }
    }
    false
}

/// Detecta GPU NVIDIA.
#[cfg(target_os = "linux")]
fn hay_gpu_nvidia() -> bool {
    hay_gpu_con("0x10de", &["nvidia"])
}

/// Detecta GPU AMD.
#[cfg(target_os = "linux")]
fn hay_gpu_amd() -> bool {
    hay_gpu_con("0x1002", &["amdgpu", "radeon"])
}

/// Backend gráfico de la sesión: `Some(true)` Wayland, `Some(false)` X11,
/// `None` si no se puede saber. `GDK_BACKEND` manda porque es lo que GTK/
/// WebKitGTK van a elegir realmente (lista coma-separada, el primero
/// reconocido gana).
#[cfg(target_os = "linux")]
fn sesion_wayland() -> Option<bool> {
    if let Ok(backends) = std::env::var("GDK_BACKEND") {
        for backend in backends.split(',').map(str::trim) {
            if backend.eq_ignore_ascii_case("wayland") {
                return Some(true);
            }
            if backend.eq_ignore_ascii_case("x11") {
                return Some(false);
            }
        }
    }
    if let Ok(tipo) = std::env::var("XDG_SESSION_TYPE") {
        if tipo.eq_ignore_ascii_case("wayland") {
            return Some(true);
        }
        if tipo.eq_ignore_ascii_case("x11") {
            return Some(false);
        }
    }
    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        return Some(true);
    }
    if std::env::var_os("DISPLAY").is_some() {
        return Some(false);
    }
    None
}

/// Variables de entorno para WebKitGTK antes de crear la ventana.
/// Si el usuario ya fijó alguna, se respeta.
#[cfg(target_os = "linux")]
fn aplicar_workarounds_webkit() {
    if std::env::var_os("WEBKIT_USE_SKIA_FOR_COMPOSITION").is_none() {
        std::env::set_var("WEBKIT_USE_SKIA_FOR_COMPOSITION", "1");
    }
    if std::env::var_os("WEBKIT_DMABUF_RENDERER_FORCE_SHM").is_none() {
        std::env::set_var("WEBKIT_DMABUF_RENDERER_FORCE_SHM", "1");
    }
    if hay_gpu_amd() && std::env::var_os("WEBKIT_SKIA_ENABLE_CPU_RENDERING").is_none() {
        std::env::set_var("WEBKIT_SKIA_ENABLE_CPU_RENDERING", "1");
    }
    if !hay_gpu_nvidia() {
        return;
    }
    if sesion_wayland() == Some(true) && std::env::var_os("__NV_DISABLE_EXPLICIT_SYNC").is_none() {
        std::env::set_var("__NV_DISABLE_EXPLICIT_SYNC", "1");
    }
}
