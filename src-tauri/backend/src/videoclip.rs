//! Resolución del videoclip oficial de una canción.
//!
//! Para el vídeo de fondo se quiere «el vídeo de la canción», pero en YouTube
//! Music eso suele ser un *art track* (`MUSIC_VIDEO_TYPE_ATV`): una portada
//! fija con el audio, no un videoclip. Este módulo busca el videoclip oficial
//! (`MUSIC_VIDEO_TYPE_OMV`) consultando el contrato [`YtMusicService`] —solo
//! consulta, sin login ni descarga— y guarda el resultado en la base de datos
//! ([`DatabaseService`]) para no repetir la búsqueda al volver a abrir la
//! canción.
//!
//! La búsqueda se hace con el título y el PRIMER artista de la canción: con la
//! lista entera de colaboraciones la query se llena de ruido y el videoclip
//! queda fuera de los primeros resultados.
//!
//! Solo valen tres señales: que YouTube Music declare el vídeo como videoclip
//! oficial (`OMV`), que lo haya subido el canal del propio artista o que lo
//! haya subido el canal del catálogo (el canal de la crew o del sello que
//! aparece varias veces en la misma búsqueda). Una re-subida de un tercero no
//! cuenta aunque copie el título exacto.
//!
//! ## Integración
//!
//! El constructor concreto es [`VideoclipResolver::new`] y la operación pública
//! principal es [`VideoClipResolver::resolve_videoclip`] (implementada por
//! este tipo). También se exponen las funciones puras de normalización y
//! puntuación ([`normalizar_titulo`], [`puntuar_candidato`],
//! [`elegir_candidato`], etc.) para pruebas y reutilización.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use async_trait::async_trait;
use regex::Regex;
use serde_json::Value;

use crate::contracts::VideoClipResolver;
use crate::security::ApiResult;
use crate::state::ServiceRegistry;

/// Tipos de vídeo de YouTube Music que importan aquí.
pub const OMV: &str = "MUSIC_VIDEO_TYPE_OMV"; // videoclip oficial
pub const ATV: &str = "MUSIC_VIDEO_TYPE_ATV"; // «art track»: portada fija con el audio

/// Rechazo rotundo: el candidato no es el videoclip de esta canción.
pub const RECHAZO: f64 = -100.0;

/// Desfase aceptable sin necesidad de medir: dentro de este margen el vídeo
/// suele cuadrar lo bastante con el audio de la app. Si lo supera, el desfase
/// se mide comparando las dos pistas (ver `desfase.rs`).
pub const DESAJUSTE_SIN_MEDIDA: i64 = 5;

/// Tope absoluto: si las duraciones se separan muchísimo, lo más probable es
/// que sea otro vídeo (o una mezcla). Más allá no se acepta ni midiendo.
pub const MAX_DESAJUSTE_ABSOLUTO: i64 = 120;

/// Un canal ajeno sin OMV solo vale con vistas que delaten el clip de verdad.
pub const VISTAS_MINIMAS: i64 = 100_000;

/// Con ruido en el título («Video Lyric») el tope sube: el canal del catálogo
/// que cuelga el clip propio suele pasar del millón, las copias ajenas no se
/// distinguen por canal repetido.
pub const VISTAS_MINIMAS_CON_RUIDO: i64 = 1_000_000;

/// Cuántas veces tiene que aparecer un canal dentro de la MISMA búsqueda para
/// contar como canal del catálogo.
pub const SE_REPITE_CANAL: usize = 2;

/// Vigencia del «esta canción no tiene videoclip»: pasado este tiempo se vuelve
/// a preguntar. Un no-resultado puede ser la huella de un fallo puntual y no
/// puede dejar la canción con la portada indefinidamente; los aciertos no
/// caducan.
pub const VIGENCIA_SIN_CLIP: Duration = Duration::from_secs(60 * 60);

/// La respuesta de la búsqueda VARÍA entre llamadas: el canal del catálogo se
/// puede caer de los 20 resultados y pasar de repetirse. Como el no-resultado
/// se cachea una hora, la segunda oportunidad va dentro del resolver.
pub const BUSQUEDAS_POR_RESOLUCION: usize = 2;
pub const PAUSA_REBUSCA: Duration = Duration::from_millis(1500);

/// Palabras que delatan una versión que NO es el videoclip oficial. Se buscan
/// como palabra completa sobre el título normalizado (con paréntesis
/// incluidos). Si la palabra está también en el título de la canción, no
/// cuenta: forma parte del nombre.
pub const RUIDO: &[&str] = &[
    "lyric",
    "lyrics",
    "letra",
    "letras",
    "cover",
    "live",
    "en vivo",
    "en directo",
    "en concierto",
    "remix",
    "instrumental",
    "karaoke",
    "slowed",
    "reverb",
    "reaction",
    "acapella",
    "a capella",
    "sped up",
    "speed up",
    "nightcore",
    "mashup",
    "8d",
    "audio",
    "tutorial",
    "type beat",
];

/// Ficha de la canción tal como la cuenta YouTube Music.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Cancion {
    titulo: String,
    artista: String,
    duracion: Option<i64>,
    tipo: String,
}

/// Resolver de videoclip oficial.
///
/// Se construye con [`VideoclipResolver::new`] dentro de `AppState`; los
/// servicios (YouTube Music y base de datos) se obtienen de `deps` en tiempo de
/// petición para evitar ciclos de construcción.
pub struct VideoclipResolver {
    pub(crate) deps: Arc<ServiceRegistry>,
    pausa_rebusca: Duration,
}

impl VideoclipResolver {
    /// Constructor concreto usado por `state.rs`.
    pub fn new(deps: Arc<ServiceRegistry>) -> Self {
        Self {
            deps,
            pausa_rebusca: PAUSA_REBUSCA,
        }
    }

    /// Variante para pruebas: permite acortar la espera entre pasadas.
    pub fn with_pausa_rebusca(mut self, pausa: Duration) -> Self {
        self.pausa_rebusca = pausa;
        self
    }

    /// Ficha de la canción según YouTube Music (o `None` si no hay datos).
    ///
    /// `get_watch_playlist` da la ficha «de canción» (incluido `videoType`),
    /// pero falla con algunos ids; `get_song` es el plan B (sin tipo).
    async fn metadata(&self, video_id: &str) -> Option<Cancion> {
        let ytm = self.deps.ytmusic();
        if let Ok(watch) = ytm.get_watch_playlist(video_id, 1, false).await {
            let tracks = watch
                .get("tracks")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            if let Some(t) = tracks.first() {
                let titulo = t
                    .get("title")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let artista = t
                    .get("artists")
                    .and_then(Value::as_array)
                    .map(|artistas| {
                        artistas
                            .iter()
                            .filter_map(|a| a.get("name").and_then(Value::as_str))
                            .collect::<Vec<_>>()
                            .join(", ")
                    })
                    .unwrap_or_default();
                let duracion = segundos(t.get("length"));
                let tipo = t
                    .get("videoType")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                return Some(Cancion {
                    titulo,
                    artista,
                    duracion,
                    tipo,
                });
            }
        }
        if let Ok(song) = ytm.get_song(video_id).await {
            let detalles = song.get("videoDetails");
            if let Some(titulo) = detalles
                .and_then(|d| d.get("title"))
                .and_then(Value::as_str)
                .filter(|t| !t.is_empty())
            {
                return Some(Cancion {
                    titulo: titulo.to_string(),
                    artista: detalles
                        .and_then(|d| d.get("author"))
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    duracion: segundos(detalles.and_then(|d| d.get("lengthSeconds"))),
                    tipo: String::new(),
                });
            }
        }
        None
    }

    async fn buscar_candidatos(&self, query: &str) -> Result<Vec<Value>, ()> {
        let ytm = self.deps.ytmusic();
        let mut resultados = match ytm.search_raw(query, "videos", 20).await {
            Ok(items) => items,
            Err(_) => match ytm.search_videos(query, 20).await {
                Ok(value) => match value {
                    Value::Array(items) => items,
                    Value::Object(ref map) => map
                        .get("results")
                        .and_then(Value::as_array)
                        .cloned()
                        .unwrap_or_default(),
                    _ => Vec::new(),
                },
                Err(_) => return Err(()),
            },
        };
        if resultados.iter().all(|v| !v.is_object()) {
            resultados.clear();
        }
        Ok(resultados)
    }

    /// Una pasada de búsqueda: el mejor candidato o `None`.
    ///
    /// Devuelve `Err(())` cuando la búsqueda no da resultados o falla; el
    /// llamador distingue el vacío (sin cachear) del fallo genérico.
    async fn mejor_de_busqueda(&self, cancion: &Cancion) -> Result<Option<Value>, BusquedaError> {
        let query = format!("{} {}", cancion.titulo, artista_principal(&cancion.artista))
            .trim()
            .to_string();
        let resultados = self
            .buscar_candidatos(&query)
            .await
            .map_err(|_| BusquedaError::Otro("fallo de búsqueda".to_string()))?;
        if resultados.is_empty() {
            return Err(BusquedaError::Vacia(format!(
                "0 resultados para {:?}",
                cancion.titulo
            )));
        }
        Ok(mejor_candidato(
            &cancion.titulo,
            &cancion.artista,
            cancion.duracion,
            &resultados,
        ))
    }

    /// Mejor videoclip que cuadre en la búsqueda: `(vídeo, desajuste)`.
    async fn buscar_candidato(
        &self,
        cancion: &Cancion,
    ) -> Result<Option<(String, Option<i64>)>, BusquedaError> {
        let mut intento: Option<Value> = None;
        for pasada in 0..BUSQUEDAS_POR_RESOLUCION {
            match self.mejor_de_busqueda(cancion).await {
                Ok(Some(c)) => {
                    intento = Some(c);
                    break;
                }
                Ok(None) => {}
                Err(e @ BusquedaError::Vacia(_)) => {
                    if pasada + 1 >= BUSQUEDAS_POR_RESOLUCION {
                        return Err(e);
                    }
                }
                Err(e @ BusquedaError::Otro(_)) => return Err(e),
            }
            if pasada + 1 < BUSQUEDAS_POR_RESOLUCION {
                tokio::time::sleep(self.pausa_rebusca).await;
            }
        }
        let Some(intento) = intento else {
            return Ok(None);
        };
        let Some(video_id) = intento
            .get("videoId")
            .and_then(Value::as_str)
            .filter(|v| !v.is_empty())
            .map(str::to_string)
        else {
            return Ok(None);
        };
        let segundos_candidato = segundos(intento.get("duration"));
        let desajuste = match (cancion.duracion, segundos_candidato) {
            (Some(duracion), Some(segundos)) if duracion > 0 && segundos > 0 => {
                Some((duracion - segundos).abs())
            }
            _ => None,
        };
        Ok(Some((video_id, desajuste)))
    }

    /// `(resultado, desajuste, cacheable)`: `cacheable` en falso si falló.
    async fn resolver(&self, video_id: &str) -> (Option<String>, Option<i64>, bool) {
        let Some(cancion) = self.metadata(video_id).await else {
            // Sin datos (red caída, ytmusic no disponible): se usa el vídeo de
            // la canción como siempre y NO se cachea el no-resultado.
            return (Some(video_id.to_string()), None, false);
        };
        if cancion.tipo == OMV {
            // La canción ya es el videoclip: el audio que suena es el de ese
            // mismo vídeo, así que no hay nada que buscar ni que medir.
            return (Some(video_id.to_string()), Some(0), true);
        }
        match self.buscar_candidato(&cancion).await {
            Ok(Some((oficial_id, desajuste))) => (Some(oficial_id), desajuste, true),
            Ok(None) => (None, None, true),
            Err(BusquedaError::Vacia(e)) => {
                tracing::warn!("videoclip: búsqueda vacía de {video_id}: {e}");
                (None, None, false)
            }
            Err(BusquedaError::Otro(e)) => {
                tracing::warn!("videoclip: búsqueda de {video_id}: {e}");
                (Some(video_id.to_string()), None, false)
            }
        }
    }
}

enum BusquedaError {
    Vacia(String),
    Otro(String),
}

#[async_trait]
impl VideoClipResolver for VideoclipResolver {
    async fn resolve_videoclip(
        &self,
        video_id: &str,
        use_cache: bool,
    ) -> ApiResult<Option<String>> {
        if use_cache {
            let (consultado, guardado) = self
                .deps
                .database()
                .get_videoclip_oficial(video_id, Some(VIGENCIA_SIN_CLIP))
                .await?;
            if consultado {
                return Ok(guardado);
            }
        }
        let (resultado, desajuste, cacheable) = self.resolver(video_id).await;
        if cacheable {
            if let Err(e) = self
                .deps
                .database()
                .set_videoclip_oficial(video_id, resultado.as_deref(), desajuste, None)
                .await
            {
                tracing::warn!("videoclip: no se pudo guardar {video_id} en la BD: {e}");
            }
        }
        Ok(resultado)
    }
}

/// Minúsculas, sin acentos ni signos; deja letras, números y espacios.
pub fn limpiar(texto: &str) -> String {
    let mut salida = String::with_capacity(texto.len());
    for ch in texto.chars() {
        let lower: String = ch.to_lowercase().collect();
        for c in lower.chars() {
            let base = sin_acento(c);
            if base.is_ascii_alphanumeric() {
                salida.push(base);
            } else {
                salida.push(' ');
            }
        }
    }
    salida.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn sin_acento(c: char) -> char {
    match c {
        'á' | 'à' | 'ä' | 'â' | 'ã' | 'å' | 'ā' | 'ă' | 'ą' => 'a',
        'é' | 'è' | 'ë' | 'ê' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => 'e',
        'í' | 'ì' | 'ï' | 'î' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ı' => 'i',
        'ó' | 'ò' | 'ö' | 'ô' | 'õ' | 'ø' | 'ō' | 'ŏ' | 'ő' => 'o',
        'ú' | 'ù' | 'ü' | 'û' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => 'u',
        'ñ' | 'ń' | 'ņ' | 'ň' => 'n',
        'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => 'c',
        'ý' | 'ÿ' | 'ŷ' => 'y',
        'ž' | 'ź' | 'ż' => 'z',
        'š' | 'ś' | 'ŝ' | 'ş' => 's',
        'ť' | 'ţ' => 't',
        'ď' | 'đ' => 'd',
        'ľ' | 'ĺ' | 'ļ' | 'ŀ' | 'ł' => 'l',
        'ŕ' | 'ŗ' | 'ř' => 'r',
        'ĝ' | 'ğ' | 'ġ' | 'ģ' => 'g',
        'ĥ' | 'ħ' => 'h',
        'ĵ' => 'j',
        'ķ' => 'k',
        'ŵ' => 'w',
        // Marcas combinadas (por si el texto ya viene descompuesto).
        '\u{0300}'..='\u{036f}' => ' ',
        otro => otro,
    }
}

/// Título comparable: sin acentos, sin signos y sin el contenido entre
/// paréntesis (`«Mi Alma (Official Video)»` → `«mi alma»`).
pub fn normalizar_titulo(texto: &str) -> String {
    static PARENTESIS: OnceLock<Regex> = OnceLock::new();
    let re =
        PARENTESIS.get_or_init(|| Regex::new(r"[\(\[\{][^\)\]\}]*[\)\]\}]").expect("regex válida"));
    limpiar(&re.replace_all(texto, " "))
}

/// Duración de YouTube Music a segundos: `«3:16»` → 196, `196` → 196.
pub fn segundos(duracion: Option<&Value>) -> Option<i64> {
    let Some(valor) = duracion else {
        return None;
    };
    match valor {
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                return (i > 0).then_some(i);
            }
            let f = n.as_f64()?;
            (f > 0.0).then_some(f as i64)
        }
        Value::String(texto) => {
            static DIGITS: OnceLock<Regex> = OnceLock::new();
            let re = DIGITS.get_or_init(|| Regex::new(r"\d+").expect("regex válida"));
            let mut partes = Vec::new();
            for cap in re.find_iter(texto) {
                if let Ok(n) = cap.as_str().parse::<i64>() {
                    partes.push(n);
                }
            }
            if partes.is_empty() {
                return None;
            }
            let mut total = 0i64;
            for p in partes {
                total = total.checked_mul(60)?.checked_add(p)?;
            }
            (total > 0).then_some(total)
        }
        _ => None,
    }
}

/// Primer artista de la ficha (`«Bardero$, C.R.O»` → `«Bardero$»`).
pub fn artista_principal(artista: &str) -> String {
    artista.split(',').next().unwrap_or("").trim().to_string()
}

/// Vistas del candidato (`«60M»`, `«2.2M»`, `«381.809»`) como número.
pub fn vistas(candidato: &Value) -> Option<i64> {
    let bruto = match candidato.get("views") {
        Some(Value::String(s)) => s.trim().to_string(),
        Some(Value::Number(n)) if n.as_i64() == Some(0) || n.as_f64() == Some(0.0) => String::new(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    };
    if bruto.is_empty() {
        return None;
    }
    let mut t: String = bruto
        .to_lowercase()
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    if t.is_empty() {
        return None;
    }
    let sufijo = t.chars().last().unwrap();
    if matches!(sufijo, 'k' | 'm' | 'b') {
        let multiplicador = match sufijo {
            'k' => 1_000.0,
            'm' => 1_000_000.0,
            _ => 1_000_000_000.0,
        };
        let numero = t[..t.len() - sufijo.len_utf8()].replace(',', ".");
        let valor: f64 = numero.parse().ok()?;
        return Some((valor * multiplicador) as i64);
    }
    t = t.replace(['.', ','], "");
    t.parse::<i64>().ok()
}

fn palabras_dentro(contenido: &str, contenedor: &str) -> bool {
    let palabras: HashSet<&str> = contenido.split_whitespace().collect();
    !palabras.is_empty()
        && palabras.is_subset(&contenedor.split_whitespace().collect::<HashSet<&str>>())
}

fn titulo_corto_dentro(cancion: &str, video: &str, artista: &str) -> bool {
    let propias: HashSet<String> = cancion.split_whitespace().map(str::to_string).collect();
    if propias.is_empty() {
        return false;
    }
    let del_artista: HashSet<String> = limpiar(artista)
        .split_whitespace()
        .map(str::to_string)
        .collect();
    let sobrantes: HashSet<String> = video
        .split_whitespace()
        .filter(|palabra| !del_artista.contains(*palabra))
        .map(str::to_string)
        .collect();
    propias == sobrantes
}

fn puntos_titulo(titulo: &str, candidato: &str, artista: &str) -> f64 {
    let n_cancion = normalizar_titulo(titulo);
    let n_video = normalizar_titulo(candidato);
    if n_cancion.is_empty() || n_video.is_empty() {
        return RECHAZO;
    }
    if n_cancion == n_video {
        return 3.0;
    }
    if n_cancion.chars().count() < 4 || n_video.chars().count() < 4 {
        if titulo_corto_dentro(&n_cancion, &n_video, artista) {
            return 2.0;
        }
        return RECHAZO;
    }
    if palabras_dentro(&n_cancion, &n_video) || palabras_dentro(&n_video, &n_cancion) {
        return 2.0;
    }
    RECHAZO
}

/// Nombres del canal que subió el vídeo, normalizados.
pub fn nombres_canal(candidato: &Value) -> Vec<String> {
    candidato
        .get("artists")
        .and_then(Value::as_array)
        .map(|artistas| {
            artistas
                .iter()
                .filter_map(|a| a.get("name").and_then(Value::as_str))
                .filter(|nombre| !nombre.is_empty())
                .map(limpiar)
                .collect()
        })
        .unwrap_or_default()
}

fn canal_es_del_artista(artista: &str, candidato: &Value) -> bool {
    let n_cancion = limpiar(artista);
    if n_cancion.is_empty() {
        return false;
    }
    let tokens_cancion: HashSet<&str> = n_cancion.split_whitespace().collect();
    for nombre in nombres_canal(candidato) {
        if nombre == n_cancion || nombre.contains(&n_cancion) || n_cancion.contains(&nombre) {
            return true;
        }
        let tokens: HashSet<&str> = nombre.split_whitespace().collect();
        if !tokens.is_empty() && tokens.is_subset(&tokens_cancion) {
            return true;
        }
    }
    false
}

fn canal_topic(candidato: &Value) -> bool {
    nombres_canal(candidato)
        .iter()
        .any(|nombre| nombre.ends_with("topic"))
}

fn artista_en_titulo(artista: &str, titulo: &str) -> bool {
    let n_cancion = limpiar(artista);
    !n_cancion.is_empty() && n_cancion.chars().count() >= 3 && limpiar(titulo).contains(&n_cancion)
}

fn tiene_ruido(titulo_video: &str, titulo_cancion: &str) -> bool {
    let n_video = limpiar(titulo_video);
    let n_cancion = limpiar(titulo_cancion);
    let video_espaciado = format!(" {n_video} ");
    let cancion_espaciado = format!(" {n_cancion} ");
    for palabra in RUIDO {
        let patron = format!(" {palabra} ");
        if video_espaciado.contains(&patron) && !cancion_espaciado.contains(&patron) {
            return true;
        }
    }
    false
}

/// Puntos de un resultado de búsqueda como videoclip oficial de la canción.
///
/// Tiene que ser la misma canción (título) y colgarla el propio artista o estar
/// declarada como videoclip oficial (`OMV`; si la sube un canal ajeno, el
/// artista tiene que aparecer en el título). `catalogo` trae los canales que se
/// repiten en la misma búsqueda ([`canales_repetidos`]).
pub fn puntuar_candidato(
    titulo: &str,
    artista: &str,
    duracion: Option<i64>,
    candidato: &Value,
    catalogo: &HashSet<String>,
) -> f64 {
    let titulo_video = candidato.get("title").and_then(Value::as_str).unwrap_or("");
    let mut puntos = puntos_titulo(titulo, titulo_video, artista);
    if puntos <= RECHAZO {
        return RECHAZO;
    }
    let video_type = candidato
        .get("videoType")
        .and_then(Value::as_str)
        .unwrap_or("");
    if video_type == ATV || canal_topic(candidato) {
        return RECHAZO;
    }

    let ruido = tiene_ruido(titulo_video, titulo);
    let nombres = nombres_canal(candidato);
    let canal_en_catalogo = nombres.iter().any(|n| catalogo.contains(n));
    let vistas_cand = vistas(candidato);
    if ruido && !canal_en_catalogo {
        return RECHAZO;
    }

    let oficial = video_type == OMV;
    let artista_puntos;
    if limpiar(artista).is_empty() {
        if !oficial {
            return RECHAZO;
        }
        artista_puntos = 0.0;
    } else if canal_es_del_artista(artista, candidato) {
        if ruido {
            return RECHAZO;
        }
        artista_puntos = 2.0;
    } else if oficial && artista_en_titulo(artista, titulo_video) {
        artista_puntos = 0.0;
    } else if canal_en_catalogo {
        let minimo = if ruido {
            VISTAS_MINIMAS_CON_RUIDO
        } else {
            VISTAS_MINIMAS
        };
        if vistas_cand.is_none_or(|v| v < minimo) {
            return RECHAZO;
        }
        let principal = artista_principal(artista);
        if !artista_en_titulo(&principal, titulo_video) {
            return RECHAZO;
        }
        artista_puntos = 1.0;
    } else {
        return RECHAZO;
    }

    puntos += artista_puntos;
    if oficial {
        puntos += 1.0;
    }

    let segundos_candidato = segundos(candidato.get("duration"));
    if let (Some(duracion_cancion), Some(segundos_video)) = (duracion, segundos_candidato) {
        if duracion_cancion > 0 && segundos_video > 0 {
            let desajuste = (duracion_cancion - segundos_video).abs();
            if desajuste > MAX_DESAJUSTE_ABSOLUTO {
                return RECHAZO;
            }
            puntos += if desajuste <= 3 { 2.0 } else { 1.0 };
        }
    }
    puntos
}

/// Canales que aparecen varias veces en la MISMA búsqueda.
pub fn canales_repetidos(candidatos: &[Value]) -> HashSet<String> {
    let mut conteo: HashMap<String, usize> = HashMap::new();
    for candidato in candidatos {
        if !candidato.is_object() {
            continue;
        }
        let unicos: HashSet<String> = nombres_canal(candidato).into_iter().collect();
        for nombre in unicos {
            *conteo.entry(nombre).or_insert(0) += 1;
        }
    }
    conteo
        .into_iter()
        .filter(|(_, n)| *n >= SE_REPITE_CANAL)
        .map(|(n, _)| n)
        .collect()
}

fn mejor_candidato(
    titulo: &str,
    artista: &str,
    duracion: Option<i64>,
    candidatos: &[Value],
) -> Option<Value> {
    let catalogo = canales_repetidos(candidatos);
    let mut mejor: Option<&Value> = None;
    let mut mejores_puntos = RECHAZO;
    for candidato in candidatos {
        if !candidato.is_object() {
            continue;
        }
        let tiene_id = candidato
            .get("videoId")
            .and_then(Value::as_str)
            .is_some_and(|v| !v.is_empty());
        if !tiene_id {
            continue;
        }
        let puntos = puntuar_candidato(titulo, artista, duracion, candidato, &catalogo);
        if puntos > RECHAZO && (mejor.is_none() || puntos > mejores_puntos) {
            mejor = Some(candidato);
            mejores_puntos = puntos;
        }
    }
    mejor.cloned()
}

/// ID del mejor candidato (o `None` si ninguno vale).
pub fn elegir_candidato(
    titulo: &str,
    artista: &str,
    duracion: Option<i64>,
    candidatos: &[Value],
) -> Option<String> {
    let mejor = mejor_candidato(titulo, artista, duracion, candidatos)?;
    mejor
        .get("videoId")
        .and_then(Value::as_str)
        .map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normaliza_titulo_y_duraciones() {
        assert_eq!(
            normalizar_titulo("MAMI DÓNDESTÁS? (Official Video)"),
            "mami dondestas"
        );
        assert_eq!(normalizar_titulo(""), "");
        assert_eq!(segundos(Some(&Value::String("3:16".into()))), Some(196));
        assert_eq!(segundos(Some(&Value::String("1:02:03".into()))), Some(3723));
        assert_eq!(segundos(Some(&Value::from(196))), Some(196));
        assert_eq!(segundos(Some(&Value::String("".into()))), None);
        assert_eq!(segundos(Some(&Value::from(0))), None);
    }

    #[test]
    fn vistas_y_artista_principal() {
        assert_eq!(artista_principal("Bardero$, C.R.O, Homer"), "Bardero$");
        assert_eq!(
            vistas(&serde_json::json!({"views": "60M"})),
            Some(60_000_000)
        );
        assert_eq!(
            vistas(&serde_json::json!({"views": "2.2M"})),
            Some(2_200_000)
        );
        assert_eq!(
            vistas(&serde_json::json!({"views": "381.809"})),
            Some(381_809)
        );
        assert_eq!(vistas(&serde_json::json!({"views": ""})), None);
        assert_eq!(vistas(&serde_json::json!({"views": "sin vistas"})), None);
    }
}
