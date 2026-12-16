//! Almacenamiento SQLite: historial, playlists, feedback, descargas, eventos de
//! reproducción y caché de videoclip oficial.
//!
//! Reproduce el esquema, las migraciones y la semántica de `backend/db.py`
//! (compatible con bases de datos de OpenWave 1.4.0), con un pool de conexiones
//! reutilizables y las mismas PRAGMA de rendimiento.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use async_trait::async_trait;
use chrono::{NaiveDateTime, Utc};
use regex::Regex;
use rusqlite::types::ValueRef;
use rusqlite::{params, Connection, OptionalExtension, Transaction};
use serde_json::Value;

use crate::contracts::{
    DatabaseService, DownloadRecord, HistoryEntry, HistoryItem, PlaylistCreated, PlaylistSong,
    PlaylistSummary, RecentPlay, Thumbnail,
};
use crate::security::{ApiResult, AppError};
use crate::state::ServiceRegistry;

/// Versión del esquema/criterios de la caché de videoclips.
const ESQUEMA_VERSION: i64 = 3;
/// Tamaño máximo del pool de conexiones SQLite.
const POOL_SIZE: usize = 6;
/// Entradas de historial extra para deduplicar por título normalizado.
const HISTORY_SCAN_FACTOR: usize = 3;

/// Implementación SQLite del servicio de base de datos.
pub struct SqliteDatabase {
    #[allow(dead_code)]
    pub(crate) deps: Arc<ServiceRegistry>,
    db_file: PathBuf,
    pool: Mutex<Vec<Connection>>,
    write_lock: Mutex<()>,
    init_lock: Mutex<bool>,
}

impl SqliteDatabase {
    pub fn new(deps: Arc<ServiceRegistry>) -> Self {
        let db_file = deps.config.db_file.clone();
        Self {
            deps,
            db_file,
            pool: Mutex::new(Vec::new()),
            write_lock: Mutex::new(()),
            init_lock: Mutex::new(false),
        }
    }

    /// Versión de SQLite enlazada (útil para diagnóstico/health interno).
    pub fn sqlite_version() -> &'static str {
        rusqlite::version()
    }

    /// Ruta del fichero SQLite que gestiona esta instancia.
    pub fn db_file(&self) -> &Path {
        &self.db_file
    }

    fn open_connection(&self) -> ApiResult<Connection> {
        if let Some(parent) = self.db_file.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent).map_err(|e| {
                    AppError::internal(format!(
                        "No se pudo crear el directorio de datos {}: {e}",
                        parent.display()
                    ))
                })?;
            }
        }
        let conn = Connection::open(&self.db_file).map_err(|e| db_error("abrir SQLite", e))?;
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             PRAGMA synchronous=NORMAL;
             PRAGMA cache_size=-32768;
             PRAGMA temp_store=MEMORY;
             PRAGMA busy_timeout=5000;",
        )
        .map_err(|e| db_error("configurar SQLite", e))?;
        Ok(conn)
    }

    fn acquire(&self) -> ApiResult<Connection> {
        let pooled = {
            let mut guard = self
                .pool
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());
            guard.pop()
        };
        match pooled {
            Some(conn) => Ok(conn),
            None => self.open_connection(),
        }
    }

    fn release(&self, conn: Connection) {
        let mut guard = self
            .pool
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        if guard.len() < POOL_SIZE {
            guard.push(conn);
        }
    }

    fn ensure_initialized(&self) -> ApiResult<()> {
        let mut initialized = self
            .init_lock
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        if *initialized {
            return Ok(());
        }
        let mut conn = self.acquire()?;
        let result = run_init(&mut conn);
        match result {
            Ok(()) => {
                *initialized = true;
                self.release(conn);
                Ok(())
            }
            Err(err) => {
                drop(conn);
                Err(err)
            }
        }
    }

    async fn with_conn<T>(
        &self,
        f: impl FnOnce(&mut Connection) -> rusqlite::Result<T>,
    ) -> ApiResult<T> {
        self.ensure_initialized()?;
        let mut conn = self.acquire()?;
        let result = f(&mut conn);
        match result {
            Ok(value) => {
                self.release(conn);
                Ok(value)
            }
            Err(err) => {
                self.release(conn);
                Err(db_error("consulta SQLite", err))
            }
        }
    }

    async fn with_write_tx<T>(
        &self,
        f: impl FnOnce(&Transaction<'_>) -> rusqlite::Result<T>,
    ) -> ApiResult<T> {
        self.ensure_initialized()?;
        let _write_guard = self
            .write_lock
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        let mut conn = self.acquire()?;
        let tx = match conn.transaction() {
            Ok(tx) => tx,
            Err(err) => {
                return Err(db_error("iniciar transacción SQLite", err));
            }
        };
        let result = f(&tx);
        match result {
            Ok(value) => match tx.commit() {
                Ok(()) => {
                    self.release(conn);
                    Ok(value)
                }
                Err(err) => {
                    drop(conn);
                    Err(db_error("confirmar transacción SQLite", err))
                }
            },
            Err(err) => {
                let rollback_ok = tx.rollback().is_ok();
                if rollback_ok {
                    self.release(conn);
                }
                Err(db_error("transacción SQLite", err))
            }
        }
    }
}

fn db_error(contexto: &str, err: rusqlite::Error) -> AppError {
    AppError::internal(format!("Error de base de datos ({contexto}): {err}"))
}

/// Ejecutar la inicialización y migraciones del esquema (idempotente).
fn run_init(conn: &mut Connection) -> ApiResult<()> {
    // Migración: history antigua sin play_count.
    let columnas_history: Vec<String> = conn
        .prepare("PRAGMA table_info(history)")
        .and_then(|mut stmt| {
            let rows = stmt.query_map([], |row| row.get::<_, String>(1))?;
            rows.collect::<rusqlite::Result<Vec<_>>>()
        })
        .map_err(|e| db_error("inspeccionar history", e))?;
    if !columnas_history.is_empty() && !columnas_history.iter().any(|c| c == "play_count") {
        let migracion = r#"
            ALTER TABLE history ADD COLUMN play_count INTEGER DEFAULT 1;
            ALTER TABLE history ADD COLUMN last_played_at TEXT;
            UPDATE history SET last_played_at = played_at WHERE last_played_at IS NULL;
            CREATE TABLE _hist_new (
                video_id TEXT PRIMARY KEY, title TEXT, artist TEXT,
                thumbnail TEXT, duration INTEGER DEFAULT 0,
                play_count INTEGER DEFAULT 1,
                last_played_at TEXT DEFAULT (strftime('%Y-%m-%dT%H:%M:%S','now'))
            );
            INSERT OR REPLACE INTO _hist_new(video_id,title,artist,thumbnail,duration,play_count,last_played_at)
                SELECT video_id,title,artist,thumbnail,duration,
                       SUM(COALESCE(play_count,1)),
                       MAX(COALESCE(last_played_at,'1970-01-01'))
                FROM history GROUP BY video_id;
            DROP TABLE history;
            ALTER TABLE _hist_new RENAME TO history;
        "#;
        if let Err(err) = conn.execute_batch(migracion) {
            tracing::warn!("migración history: {err}");
        }
    }

    // Crear tablas.
    conn.execute_batch(
        r#"
        CREATE TABLE IF NOT EXISTS history (
            video_id TEXT PRIMARY KEY, title TEXT, artist TEXT,
            thumbnail TEXT, duration INTEGER DEFAULT 0,
            play_count INTEGER DEFAULT 1,
            last_played_at TEXT DEFAULT (strftime('%Y-%m-%dT%H:%M:%S','now')),
            album_browse_id TEXT DEFAULT '',
            artist_browse_id TEXT DEFAULT '',
            album_title TEXT DEFAULT '',
            album_type TEXT DEFAULT ''
        );
        CREATE INDEX IF NOT EXISTS idx_h_count ON history(play_count DESC);
        CREATE TABLE IF NOT EXISTS playlists (
            id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL,
            created_at TEXT DEFAULT (strftime('%Y-%m-%dT%H:%M:%S','now'))
        );
        CREATE TABLE IF NOT EXISTS playlist_songs (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            playlist_id INTEGER NOT NULL REFERENCES playlists(id) ON DELETE CASCADE,
            video_id TEXT NOT NULL, title TEXT, artist TEXT,
            thumbnail TEXT, duration INTEGER DEFAULT 0,
            added_at TEXT DEFAULT (strftime('%Y-%m-%dT%H:%M:%S','now'))
        );
        CREATE INDEX IF NOT EXISTS idx_pl_songs ON playlist_songs(playlist_id);
        CREATE TABLE IF NOT EXISTS downloads (
            video_id TEXT PRIMARY KEY, title TEXT, artist TEXT,
            thumbnail TEXT, duration INTEGER DEFAULT 0, file_path TEXT,
            downloaded_at TEXT DEFAULT (strftime('%Y-%m-%dT%H:%M:%S','now')),
            album_title TEXT DEFAULT '', album_type TEXT DEFAULT '',
            album_browse_id TEXT DEFAULT '', artist_browse_id TEXT DEFAULT ''
        );
        "#,
    )
    .map_err(|e| db_error("crear tablas", e))?;

    // Migraciones seguras (columnas nuevas).
    for col in [
        "album_browse_id",
        "artist_browse_id",
        "album_title",
        "album_type",
    ] {
        let _ = conn.execute(
            &format!("ALTER TABLE history ADD COLUMN {col} TEXT DEFAULT ''"),
            [],
        );
    }
    let _ = conn.execute("ALTER TABLE playlists ADD COLUMN cover TEXT", []);
    let _ = conn.execute("ALTER TABLE playlists ADD COLUMN color TEXT", []);
    for col in [
        "album_title",
        "album_type",
        "album_browse_id",
        "artist_browse_id",
    ] {
        let _ = conn.execute(
            &format!("ALTER TABLE downloads ADD COLUMN {col} TEXT DEFAULT ''"),
            [],
        );
    }
    for tabla in ["history", "downloads", "playlist_songs"] {
        let _ = conn.execute(
            &format!("ALTER TABLE {tabla} ADD COLUMN thumbnails TEXT DEFAULT '[]'"),
            [],
        );
    }

    // Feedback para recomendaciones.
    conn.execute_batch(
        r#"
        CREATE TABLE IF NOT EXISTS song_feedback (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            video_id TEXT NOT NULL,
            action TEXT NOT NULL,
            artist TEXT DEFAULT '',
            track_title TEXT DEFAULT '',
            created_at TEXT DEFAULT (strftime('%Y-%m-%dT%H:%M:%S','now'))
        );
        CREATE INDEX IF NOT EXISTS idx_feedback_artist ON song_feedback(artist);
        CREATE INDEX IF NOT EXISTS idx_feedback_action ON song_feedback(action);
        CREATE INDEX IF NOT EXISTS idx_feedback_video ON song_feedback(video_id);
        "#,
    )
    .map_err(|e| db_error("crear song_feedback", e))?;

    // Eventos de reproducción para la ventana reciente del mix.
    conn.execute_batch(
        r#"
        CREATE TABLE IF NOT EXISTS play_events (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            video_id TEXT NOT NULL,
            played_at TEXT DEFAULT (datetime('now'))
        );
        CREATE INDEX IF NOT EXISTS idx_play_events_time ON play_events(played_at);
        CREATE INDEX IF NOT EXISTS idx_play_events_video ON play_events(video_id);
        "#,
    )
    .map_err(|e| db_error("crear play_events", e))?;

    // Videoclip oficial resuelto por canción y desfase medido.
    conn.execute_batch(
        r#"
        CREATE TABLE IF NOT EXISTS videoclip_oficial (
            video_id TEXT PRIMARY KEY,
            oficial_id TEXT DEFAULT '',
            desajuste INTEGER,
            desfase REAL,
            resuelto_at TEXT DEFAULT (strftime('%Y-%m-%dT%H:%M:%S','now'))
        );
        "#,
    )
    .map_err(|e| db_error("crear videoclip_oficial", e))?;

    for col in [("desajuste", "INTEGER"), ("desfase", "REAL")] {
        let _ = conn.execute(
            &format!(
                "ALTER TABLE videoclip_oficial ADD COLUMN {} {}",
                col.0, col.1
            ),
            [],
        );
    }

    let version: i64 = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .map_err(|e| db_error("leer user_version", e))?;
    if version < ESQUEMA_VERSION {
        let migracion = (|| -> rusqlite::Result<()> {
            conn.execute("DELETE FROM videoclip_oficial WHERE oficial_id = ''", [])?;
            conn.execute(&format!("PRAGMA user_version = {ESQUEMA_VERSION}"), [])?;
            Ok(())
        })();
        if let Err(err) = migracion {
            tracing::warn!("migración videoclip: {err}");
        }
    }

    Ok(())
}

fn parse_thumbs_json(raw: Option<&str>) -> Vec<Thumbnail> {
    let Some(texto) = raw else {
        return Vec::new();
    };
    if texto.trim().is_empty() {
        return Vec::new();
    }
    match serde_json::from_str::<Vec<Thumbnail>>(texto) {
        Ok(items) => items,
        Err(_) => Vec::new(),
    }
}

fn thumbs_to_json(thumbs: &[Thumbnail]) -> String {
    serde_json::to_string(thumbs).unwrap_or_else(|_| "[]".to_string())
}

fn value_is_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().map(|v| v != 0.0).unwrap_or(false),
        Value::String(s) => !s.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(map) => !map.is_empty(),
    }
}

fn value_int(value: Option<&Value>) -> i64 {
    match value {
        Some(Value::Number(n)) => n
            .as_i64()
            .or_else(|| n.as_u64().map(|v| v as i64))
            .or_else(|| n.as_f64().map(|v| v as i64))
            .unwrap_or(0),
        Some(Value::String(s)) => s.trim().parse::<i64>().unwrap_or(0),
        Some(Value::Bool(b)) => i64::from(*b),
        _ => 0,
    }
}

fn value_string(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Null) | None => String::new(),
        Some(other) => other.to_string(),
    }
}

fn value_i64_or_none(value: &ValueRef<'_>) -> Option<i64> {
    match value {
        ValueRef::Null => None,
        ValueRef::Integer(i) => Some(*i),
        ValueRef::Real(f) => Some(*f as i64),
        ValueRef::Text(bytes) => std::str::from_utf8(bytes).ok()?.trim().parse().ok(),
        ValueRef::Blob(_) => None,
    }
}

fn value_f64_or_none(value: &ValueRef<'_>) -> Option<f64> {
    match value {
        ValueRef::Null => None,
        ValueRef::Integer(i) => Some(*i as f64),
        ValueRef::Real(f) => Some(*f),
        ValueRef::Text(bytes) => std::str::from_utf8(bytes).ok()?.trim().parse().ok(),
        ValueRef::Blob(_) => None,
    }
}

fn normalize_title(title: &str) -> String {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r"(?i)\s*(\(feat\..*?\)|\(with.*?\)|\[.*?\])\s*").expect("regex válida")
    });
    re.replace_all(title, "").trim().to_lowercase()
}

fn parse_resuelto_seconds(marca: Option<&str>) -> Option<NaiveDateTime> {
    let marca = marca?;
    NaiveDateTime::parse_from_str(marca, "%Y-%m-%dT%H:%M:%S").ok()
}

fn resuelto_caducado(marca: Option<&str>, vigencia_secs: f64) -> bool {
    let Some(cuando) = parse_resuelto_seconds(marca) else {
        return true;
    };
    let cuando = cuando.and_utc();
    let edad = (Utc::now() - cuando).num_milliseconds() as f64 / 1000.0;
    edad > vigencia_secs
}

fn row_to_history_item(row: &rusqlite::Row<'_>) -> rusqlite::Result<HistoryItem> {
    let thumb_raw: Option<String> = row.get("thumbnails")?;
    Ok(HistoryItem {
        entry: HistoryEntry {
            video_id: row
                .get::<_, Option<String>>("video_id")?
                .unwrap_or_default(),
            title: row.get::<_, Option<String>>("title")?.unwrap_or_default(),
            artist: row.get::<_, Option<String>>("artist")?.unwrap_or_default(),
            thumbnail: row
                .get::<_, Option<String>>("thumbnail")?
                .unwrap_or_default(),
            thumbnails: parse_thumbs_json(thumb_raw.as_deref()),
            duration: row.get::<_, Option<i64>>("duration")?.unwrap_or(0).max(0) as u64,
            album_browse_id: row
                .get::<_, Option<String>>("album_browse_id")?
                .unwrap_or_default(),
            artist_browse_id: row
                .get::<_, Option<String>>("artist_browse_id")?
                .unwrap_or_default(),
            album_title: row
                .get::<_, Option<String>>("album_title")?
                .unwrap_or_default(),
            album_type: row
                .get::<_, Option<String>>("album_type")?
                .unwrap_or_default(),
        },
        play_count: row.get::<_, Option<i64>>("play_count")?.unwrap_or(1),
        last_played_at: row
            .get::<_, Option<String>>("last_played_at")?
            .unwrap_or_default(),
    })
}

fn select_history_rows(
    conn: &Connection,
    sql: &str,
    params: &[&dyn rusqlite::ToSql],
) -> rusqlite::Result<Vec<HistoryItem>> {
    let mut stmt = conn.prepare(sql)?;
    let rows = stmt.query_map(params, row_to_history_item)?;
    rows.collect()
}

const HISTORY_SELECT: &str = "SELECT video_id,title,artist,thumbnail,duration,thumbnails,\
    play_count,last_played_at,\
    COALESCE(album_browse_id,'') AS album_browse_id,\
    COALESCE(artist_browse_id,'') AS artist_browse_id,\
    COALESCE(album_title,'') AS album_title,\
    COALESCE(album_type,'') AS album_type \
    FROM history";

fn row_to_download_record(row: &rusqlite::Row<'_>) -> rusqlite::Result<DownloadRecord> {
    let thumb_raw: Option<String> = row.get("thumbnails")?;
    Ok(DownloadRecord {
        video_id: row
            .get::<_, Option<String>>("video_id")?
            .unwrap_or_default(),
        title: row.get::<_, Option<String>>("title")?.unwrap_or_default(),
        artist: row.get::<_, Option<String>>("artist")?.unwrap_or_default(),
        thumbnail: row
            .get::<_, Option<String>>("thumbnail")?
            .unwrap_or_default(),
        thumbnails: parse_thumbs_json(thumb_raw.as_deref()),
        duration: row.get::<_, Option<i64>>("duration")?.unwrap_or(0).max(0) as u64,
        file_path: row
            .get::<_, Option<String>>("file_path")?
            .unwrap_or_default(),
        downloaded_at: row
            .get::<_, Option<String>>("downloaded_at")?
            .unwrap_or_default(),
        album_title: row
            .get::<_, Option<String>>("album_title")?
            .unwrap_or_default(),
        album_type: row
            .get::<_, Option<String>>("album_type")?
            .unwrap_or_default(),
        album_browse_id: row
            .get::<_, Option<String>>("album_browse_id")?
            .unwrap_or_default(),
        artist_browse_id: row
            .get::<_, Option<String>>("artist_browse_id")?
            .unwrap_or_default(),
    })
}

#[async_trait]
impl DatabaseService for SqliteDatabase {
    async fn init(&self) -> ApiResult<()> {
        let mut initialized = self
            .init_lock
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        let mut conn = self.acquire()?;
        let result = run_init(&mut conn);
        match result {
            Ok(()) => {
                *initialized = true;
                self.release(conn);
                Ok(())
            }
            Err(err) => {
                drop(conn);
                Err(err)
            }
        }
    }

    async fn log_history(&self, entry: HistoryEntry) -> ApiResult<()> {
        let thumbnails_json = thumbs_to_json(&entry.thumbnails);
        self.with_write_tx(|tx| {
            tx.execute(
                "INSERT INTO history(video_id,title,artist,thumbnail,duration,
                   thumbnails,play_count,last_played_at,
                   album_browse_id,artist_browse_id,album_title,album_type)
                   VALUES(?,?,?,?,?,?,1,strftime('%Y-%m-%dT%H:%M:%S','now'),?,?,?,?)
                   ON CONFLICT(video_id) DO UPDATE SET
                       play_count = play_count + 1,
                       last_played_at = strftime('%Y-%m-%dT%H:%M:%S','now'),
                       title = excluded.title, artist = excluded.artist,
                       thumbnail = excluded.thumbnail, duration = excluded.duration,
                       thumbnails = excluded.thumbnails,
                       album_browse_id = CASE WHEN excluded.album_browse_id != '' THEN excluded.album_browse_id ELSE history.album_browse_id END,
                       artist_browse_id = CASE WHEN excluded.artist_browse_id != '' THEN excluded.artist_browse_id ELSE history.artist_browse_id END,
                       album_title = CASE WHEN excluded.album_title != '' THEN excluded.album_title ELSE history.album_title END,
                       album_type = CASE WHEN excluded.album_type != '' THEN excluded.album_type ELSE history.album_type END",
                params![
                    entry.video_id,
                    entry.title,
                    entry.artist,
                    entry.thumbnail,
                    entry.duration as i64,
                    thumbnails_json,
                    entry.album_browse_id,
                    entry.artist_browse_id,
                    entry.album_title,
                    entry.album_type,
                ],
            )?;
            if !entry.video_id.is_empty() {
                tx.execute(
                    "INSERT INTO play_events(video_id) VALUES(?)",
                    params![entry.video_id],
                )?;
            }
            Ok(())
        })
        .await
    }

    async fn get_history(&self, limit: usize) -> ApiResult<Vec<HistoryItem>> {
        self.with_conn(|conn| {
            let scan = (limit.saturating_mul(HISTORY_SCAN_FACTOR)).max(1) as i64;
            let sql =
                format!("{HISTORY_SELECT} ORDER BY play_count DESC, last_played_at DESC LIMIT ?");
            let rows = select_history_rows(conn, &sql, &[&scan])?;
            let mut seen: HashSet<String> = HashSet::new();
            let mut out = Vec::new();
            for item in rows {
                let norm = normalize_title(&item.entry.title);
                if !norm.is_empty() && !seen.insert(norm) {
                    continue;
                }
                out.push(item);
                if out.len() >= limit {
                    break;
                }
            }
            Ok(out)
        })
        .await
    }

    async fn get_recent_history(&self, limit: usize) -> ApiResult<Vec<HistoryItem>> {
        self.with_conn(|conn| {
            let sql = format!("{HISTORY_SELECT} ORDER BY last_played_at DESC LIMIT ?");
            let rows = select_history_rows(conn, &sql, &[&(limit as i64)])?;
            let mut seen: HashSet<String> = HashSet::new();
            let mut out = Vec::new();
            for item in rows {
                let norm = normalize_title(&item.entry.title);
                if !seen.insert(norm) {
                    continue;
                }
                out.push(item);
            }
            Ok(out)
        })
        .await
    }

    async fn get_top_history(&self, limit: usize) -> ApiResult<Vec<HistoryItem>> {
        self.with_conn(|conn| {
            let sql =
                format!("{HISTORY_SELECT} ORDER BY play_count DESC, last_played_at DESC LIMIT ?");
            select_history_rows(conn, &sql, &[&(limit as i64)])
        })
        .await
    }

    async fn get_top_artists(&self, limit: usize) -> ApiResult<Vec<String>> {
        self.with_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT DISTINCT artist FROM history \
                 ORDER BY play_count DESC, last_played_at DESC LIMIT ?",
            )?;
            let rows =
                stmt.query_map(params![limit as i64], |row| row.get::<_, Option<String>>(0))?;
            let mut out = Vec::new();
            for row in rows {
                if let Some(artist) = row? {
                    if !artist.is_empty() {
                        out.push(artist);
                    }
                }
            }
            Ok(out)
        })
        .await
    }

    async fn delete_history(&self, video_ids: &[String]) -> ApiResult<()> {
        self.with_write_tx(|tx| {
            for vid in video_ids {
                tx.execute("DELETE FROM history WHERE video_id=?", params![vid])?;
                tx.execute("DELETE FROM play_events WHERE video_id=?", params![vid])?;
            }
            Ok(())
        })
        .await
    }

    async fn clear_history(&self) -> ApiResult<()> {
        self.with_write_tx(|tx| {
            tx.execute("DELETE FROM history", [])?;
            tx.execute("DELETE FROM play_events", [])?;
            Ok(())
        })
        .await
    }

    async fn import_history(&self, entries: &[Value]) -> ApiResult<usize> {
        let ahora = Utc::now().format("%Y-%m-%dT%H:%M:%S").to_string();
        let mut importadas = 0usize;
        self.with_write_tx(|tx| {
            for entry in entries {
                let Value::Object(map) = entry else {
                    continue;
                };
                let vid = map
                    .get("videoId")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                if vid.is_empty() {
                    continue;
                }
                let thumbs_json = match map.get("thumbnails") {
                    Some(v) if value_is_truthy(v) => {
                        serde_json::to_string(v).unwrap_or_else(|_| "[]".to_string())
                    }
                    _ => "[]".to_string(),
                };
                let mut play_count = value_int(map.get("playCount"));
                if play_count == 0 {
                    play_count = 1;
                }
                let last_played = map
                    .get("lastPlayedAt")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| ahora.clone());
                let title = value_string(map.get("title"));
                let artist = value_string(map.get("artist"));
                let thumbnail = value_string(map.get("thumbnail"));
                let duration = value_int(map.get("duration"));
                let album_browse_id = value_string(map.get("albumBrowseId"));
                let artist_browse_id = value_string(map.get("artistBrowseId"));
                let album_title = value_string(map.get("albumTitle"));
                let album_type = value_string(map.get("albumType"));
                tx.execute(
                    "INSERT INTO history(video_id,title,artist,thumbnail,duration,
                       thumbnails,play_count,last_played_at,
                       album_browse_id,artist_browse_id,album_title,album_type)
                       VALUES(?,?,?,?,?,?,?,?,?,?,?,?)
                       ON CONFLICT(video_id) DO UPDATE SET
                           play_count = MAX(COALESCE(history.play_count,1),
                                            COALESCE(excluded.play_count,1)),
                           last_played_at = MAX(COALESCE(history.last_played_at,''),
                                                COALESCE(excluded.last_played_at,'')),
                           title = excluded.title, artist = excluded.artist,
                           thumbnail = excluded.thumbnail, duration = excluded.duration,
                           thumbnails = excluded.thumbnails,
                           album_browse_id = excluded.album_browse_id,
                           artist_browse_id = excluded.artist_browse_id,
                           album_title = excluded.album_title,
                           album_type = excluded.album_type",
                    params![
                        vid,
                        title,
                        artist,
                        thumbnail,
                        duration,
                        thumbs_json,
                        play_count,
                        last_played,
                        album_browse_id,
                        artist_browse_id,
                        album_title,
                        album_type,
                    ],
                )?;
                importadas += 1;
            }
            Ok(importadas)
        })
        .await
    }

    async fn get_recent_plays(&self, hours: i64, limit: usize) -> ApiResult<Vec<RecentPlay>> {
        self.with_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT h.video_id, h.title, h.artist, h.thumbnail, h.duration, \
                 h.thumbnails, COUNT(e.id) AS plays, MAX(e.played_at) AS last_played_at \
                 FROM play_events e JOIN history h ON h.video_id = e.video_id \
                 WHERE e.played_at >= datetime('now', ?) \
                 GROUP BY e.video_id ORDER BY plays DESC, last_played_at DESC LIMIT ?",
            )?;
            let ventana = format!("-{hours} hours");
            let rows = stmt.query_map(params![ventana, limit as i64], |row| {
                let thumb_raw: Option<String> = row.get("thumbnails")?;
                Ok(RecentPlay {
                    video_id: row
                        .get::<_, Option<String>>("video_id")?
                        .unwrap_or_default(),
                    title: row.get::<_, Option<String>>("title")?.unwrap_or_default(),
                    artist: row.get::<_, Option<String>>("artist")?.unwrap_or_default(),
                    thumbnail: row
                        .get::<_, Option<String>>("thumbnail")?
                        .unwrap_or_default(),
                    thumbnails: parse_thumbs_json(thumb_raw.as_deref()),
                    duration: row.get::<_, Option<i64>>("duration")?.unwrap_or(0).max(0) as u64,
                    plays: row.get::<_, Option<i64>>("plays")?.unwrap_or(0),
                    last_played_at: row
                        .get::<_, Option<String>>("last_played_at")?
                        .unwrap_or_default(),
                })
            })?;
            rows.collect()
        })
        .await
    }

    async fn get_long_term_video_ids(&self) -> ApiResult<Vec<String>> {
        self.with_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT video_id FROM \
                 (SELECT video_id FROM history ORDER BY play_count DESC LIMIT 100) \
                 UNION SELECT video_id FROM song_feedback WHERE action = 'like'",
            )?;
            let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
            rows.collect()
        })
        .await
    }

    async fn get_song_metadata_map(&self) -> ApiResult<HashMap<String, (String, String)>> {
        self.with_conn(|conn| {
            let mut canciones: HashMap<String, (String, String)> = HashMap::new();
            for tabla in ["history", "downloads", "playlist_songs"] {
                let sql = format!("SELECT video_id, title, artist FROM {tabla}");
                let mut stmt = conn.prepare(&sql)?;
                let rows = stmt.query_map([], |row| {
                    Ok((
                        row.get::<_, Option<String>>(0)?.unwrap_or_default(),
                        row.get::<_, Option<String>>(1)?.unwrap_or_default(),
                        row.get::<_, Option<String>>(2)?.unwrap_or_default(),
                    ))
                })?;
                for row in rows {
                    let (vid, title, artist) = row?;
                    if !vid.is_empty() {
                        canciones.entry(vid).or_insert_with(|| (title, artist));
                    }
                }
            }
            Ok(canciones)
        })
        .await
    }

    async fn record_feedback(
        &self,
        video_id: &str,
        action: &str,
        artist: &str,
        title: &str,
    ) -> ApiResult<()> {
        let video_id = video_id.to_string();
        let action = action.to_string();
        let artist = artist.to_string();
        let title = title.to_string();
        self.with_write_tx(|tx| {
            tx.execute(
                "INSERT INTO song_feedback(video_id, action, artist, track_title) VALUES(?,?,?,?)",
                params![video_id, action, artist, title],
            )?;
            Ok(())
        })
        .await
    }

    async fn get_artist_feedback_scores(
        &self,
        artist_names: &[String],
    ) -> ApiResult<HashMap<String, f64>> {
        if artist_names.is_empty() {
            return Ok(HashMap::new());
        }
        let mut scores: HashMap<String, f64> =
            artist_names.iter().map(|n| (n.clone(), 0.5)).collect();
        let names: Vec<String> = artist_names
            .iter()
            .filter(|n| !n.is_empty())
            .cloned()
            .collect();
        if names.is_empty() {
            return Ok(scores);
        }
        let rows: Vec<(String, String)> = self
            .with_conn(|conn| {
                let mut stmt = conn.prepare(
                    "SELECT artist, action FROM song_feedback \
                     WHERE action IN ('skip','complete')",
                )?;
                let rows = stmt.query_map([], |row| {
                    Ok((
                        row.get::<_, Option<String>>(0)?.unwrap_or_default(),
                        row.get::<_, Option<String>>(1)?.unwrap_or_default(),
                    ))
                })?;
                rows.collect()
            })
            .await?;

        let lowered: HashMap<&str, String> = names
            .iter()
            .map(|n| (n.as_str(), n.to_lowercase()))
            .collect();
        let mut skips: HashMap<String, i64> = names.iter().map(|n| (n.clone(), 0)).collect();
        let mut totals: HashMap<String, i64> = names.iter().map(|n| (n.clone(), 0)).collect();
        for (artist_db, action) in rows {
            if artist_db.is_empty() {
                continue;
            }
            let artist_db = artist_db.to_lowercase();
            for name in &names {
                if let Some(lower) = lowered.get(name.as_str()) {
                    if artist_db.contains(lower.as_str()) {
                        if action == "skip" {
                            *skips.entry(name.clone()).or_insert(0) += 1;
                        }
                        *totals.entry(name.clone()).or_insert(0) += 1;
                    }
                }
            }
        }
        for name in &names {
            let total = *totals.get(name).unwrap_or(&0);
            if total > 0 {
                let skip = *skips.get(name).unwrap_or(&0);
                scores.insert(name.clone(), skip as f64 / total as f64);
            }
        }
        Ok(scores)
    }

    async fn list_playlists(&self) -> ApiResult<Vec<PlaylistSummary>> {
        self.with_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT p.*,
                   COALESCE(s.song_count,0) as song_count,
                   s.first_cover
                   FROM playlists p
                   LEFT JOIN (
                     SELECT playlist_id, COUNT(*) as song_count,
                            (
                              SELECT thumbnail FROM playlist_songs ps2
                              WHERE ps2.playlist_id = ps.playlist_id
                                AND thumbnail IS NOT NULL AND thumbnail != ''
                              ORDER BY ps2.added_at ASC LIMIT 1
                            ) as first_cover
                     FROM playlist_songs ps
                     GROUP BY playlist_id
                   ) s ON p.id = s.playlist_id
                   ORDER BY p.created_at DESC",
            )?;
            let rows = stmt.query_map([], |row| {
                Ok(PlaylistSummary {
                    id: row.get("id")?,
                    name: row.get::<_, Option<String>>("name")?.unwrap_or_default(),
                    color: row.get("color")?,
                    cover: row.get("cover")?,
                    created_at: row.get("created_at")?,
                    song_count: row.get::<_, Option<i64>>("song_count")?.unwrap_or(0),
                    first_cover: row.get("first_cover")?,
                })
            })?;
            rows.collect()
        })
        .await
    }

    async fn create_playlist(
        &self,
        name: &str,
        color: Option<&str>,
        cover: Option<&str>,
    ) -> ApiResult<PlaylistCreated> {
        let name = name.to_string();
        let color = color.map(str::to_string);
        let cover = cover.map(str::to_string);
        self.with_write_tx(|tx| {
            tx.execute(
                "INSERT INTO playlists(name, color, cover) VALUES(?, ?, ?)",
                params![name, color, cover],
            )?;
            let id = tx.last_insert_rowid();
            Ok(PlaylistCreated {
                id,
                name,
                color,
                cover,
                song_count: 0,
            })
        })
        .await
    }

    async fn update_playlist(
        &self,
        id: i64,
        name: Option<&str>,
        color: Option<&str>,
        cover: Option<&str>,
    ) -> ApiResult<()> {
        let name = name.map(str::to_string);
        let color = color.map(str::to_string);
        let cover = cover.map(str::to_string);
        self.with_write_tx(|tx| {
            if let Some(name) = &name {
                tx.execute("UPDATE playlists SET name=? WHERE id=?", params![name, id])?;
            }
            if let Some(cover) = &cover {
                tx.execute(
                    "UPDATE playlists SET cover=? WHERE id=?",
                    params![cover, id],
                )?;
            }
            if let Some(color) = &color {
                tx.execute(
                    "UPDATE playlists SET color=? WHERE id=?",
                    params![color, id],
                )?;
            }
            Ok(())
        })
        .await
    }

    async fn update_playlist_fields(
        &self,
        id: i64,
        name: Option<Option<&str>>,
        color: Option<Option<&str>>,
        cover: Option<Option<&str>>,
    ) -> ApiResult<()> {
        let name = name.map(|v| v.map(str::to_string));
        let color = color.map(|v| v.map(str::to_string));
        let cover = cover.map(|v| v.map(str::to_string));
        self.with_write_tx(|tx| {
            if let Some(name) = &name {
                tx.execute("UPDATE playlists SET name=? WHERE id=?", params![name, id])?;
            }
            if let Some(cover) = &cover {
                tx.execute(
                    "UPDATE playlists SET cover=? WHERE id=?",
                    params![cover, id],
                )?;
            }
            if let Some(color) = &color {
                tx.execute(
                    "UPDATE playlists SET color=? WHERE id=?",
                    params![color, id],
                )?;
            }
            Ok(())
        })
        .await
    }

    async fn delete_playlist(&self, id: i64) -> ApiResult<()> {
        self.with_write_tx(|tx| {
            tx.execute(
                "DELETE FROM playlist_songs WHERE playlist_id=?",
                params![id],
            )?;
            tx.execute("DELETE FROM playlists WHERE id=?", params![id])?;
            Ok(())
        })
        .await
    }

    async fn get_playlist_songs(&self, id: i64) -> ApiResult<Vec<PlaylistSong>> {
        self.with_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT * FROM playlist_songs WHERE playlist_id=? ORDER BY added_at ASC",
            )?;
            let rows = stmt.query_map(params![id], |row| {
                let thumb_raw: Option<String> = row.get("thumbnails")?;
                Ok(PlaylistSong {
                    video_id: row
                        .get::<_, Option<String>>("video_id")?
                        .unwrap_or_default(),
                    title: row.get::<_, Option<String>>("title")?.unwrap_or_default(),
                    artist: row.get::<_, Option<String>>("artist")?.unwrap_or_default(),
                    thumbnail: row
                        .get::<_, Option<String>>("thumbnail")?
                        .unwrap_or_default(),
                    thumbnails: parse_thumbs_json(thumb_raw.as_deref()),
                    duration: row.get::<_, Option<i64>>("duration")?.unwrap_or(0).max(0) as u64,
                })
            })?;
            rows.collect()
        })
        .await
    }

    async fn add_playlist_songs(
        &self,
        id: i64,
        video_ids: &[String],
        songs_meta: &[Value],
    ) -> ApiResult<()> {
        let video_ids = video_ids.to_vec();
        let songs_meta = songs_meta.to_vec();
        self.with_write_tx(|tx| {
            let mut meta_map: HashMap<String, Value> = HashMap::new();
            for song in &songs_meta {
                if let Some(vid) = song.get("videoId").and_then(Value::as_str) {
                    if !vid.is_empty() {
                        meta_map.insert(vid.to_string(), song.clone());
                    }
                }
            }
            for vid in &video_ids {
                let meta = meta_map.get(vid);
                let mut title = String::new();
                let mut artist = String::new();
                let mut thumbnail = String::new();
                let mut duration: i64 = 0;
                let mut thumbs_json = "[]".to_string();

                if let Some(meta) = meta {
                    title = value_string(meta.get("title"));
                    artist = value_string(meta.get("artist"));
                    thumbnail = value_string(meta.get("thumbnail"));
                    duration = value_int(meta.get("duration"));
                    if let Some(thumbs) = meta.get("thumbnails") {
                        if value_is_truthy(thumbs) {
                            thumbs_json = serde_json::to_string(thumbs)
                                .unwrap_or_else(|_| "[]".to_string());
                        }
                    }
                }

                if title.is_empty() {
                    let existente: Option<(String, String, String, i64)> = tx
                        .query_row(
                            "SELECT title, artist, thumbnail, duration FROM history WHERE video_id=? \
                             UNION SELECT title, artist, thumbnail, duration FROM downloads WHERE video_id=?",
                            params![vid, vid],
                            |row| {
                                Ok((
                                    row.get::<_, Option<String>>(0)?.unwrap_or_default(),
                                    row.get::<_, Option<String>>(1)?.unwrap_or_default(),
                                    row.get::<_, Option<String>>(2)?.unwrap_or_default(),
                                    row.get::<_, Option<i64>>(3)?.unwrap_or(0),
                                ))
                            },
                        )
                        .optional()?;
                    if let Some((t, a, th, d)) = existente {
                        title = t;
                        artist = a;
                        thumbnail = th;
                        duration = d;
                    }
                }

                if thumbs_json.is_empty() || thumbs_json == "[]" {
                    let thumbs_row: Option<Option<String>> = tx
                        .query_row(
                            "SELECT thumbnails FROM history WHERE video_id=? \
                             UNION SELECT thumbnails FROM downloads WHERE video_id=?",
                            params![vid, vid],
                            |row| row.get::<_, Option<String>>(0),
                        )
                        .optional()?;
                    if let Some(Some(raw)) = thumbs_row {
                        if !raw.is_empty() {
                            thumbs_json = raw;
                        }
                    }
                }

                tx.execute(
                    "INSERT OR IGNORE INTO playlist_songs(playlist_id,video_id,title,artist,thumbnail,duration,thumbnails) \
                     VALUES(?,?,?,?,?,?,?)",
                    params![
                        id,
                        vid,
                        title,
                        artist,
                        thumbnail,
                        duration,
                        thumbs_json
                    ],
                )?;
            }
            Ok(())
        })
        .await
    }

    async fn remove_playlist_song(&self, id: i64, video_id: &str) -> ApiResult<()> {
        let video_id = video_id.to_string();
        self.with_write_tx(|tx| {
            tx.execute(
                "DELETE FROM playlist_songs WHERE playlist_id=? AND video_id=?",
                params![id, video_id],
            )?;
            Ok(())
        })
        .await
    }

    async fn reorder_playlist(&self, id: i64, video_ids: &[String]) -> ApiResult<()> {
        let video_ids = video_ids.to_vec();
        self.with_write_tx(|tx| {
            for (idx, vid) in video_ids.iter().enumerate() {
                let offset = format!("-{idx} seconds");
                tx.execute(
                    "UPDATE playlist_songs SET added_at = datetime('now', ?) \
                     WHERE playlist_id=? AND video_id=?",
                    params![offset, id, vid],
                )?;
            }
            Ok(())
        })
        .await
    }

    async fn import_playlists(&self, playlists: &[Value]) -> ApiResult<usize> {
        let playlists = playlists.to_vec();
        self.with_write_tx(|tx| {
            let mut by_name: HashMap<String, i64> = HashMap::new();
            {
                let mut stmt = tx.prepare("SELECT id, name FROM playlists")?;
                let rows = stmt.query_map([], |row| {
                    Ok((
                        row.get::<_, Option<String>>(1)?.unwrap_or_default(),
                        row.get::<_, i64>(0)?,
                    ))
                })?;
                for row in rows {
                    let (name, id) = row?;
                    by_name.entry(name).or_insert(id);
                }
            }

            let mut restored = 0usize;
            for pl in &playlists {
                let Value::Object(map) = pl else {
                    continue;
                };
                let raw_name = map
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let name = if raw_name.is_empty() {
                    "Nueva playlist".to_string()
                } else {
                    raw_name
                };
                let songs: Vec<&Value> = map
                    .get("songs")
                    .and_then(Value::as_array)
                    .map(|arr| arr.iter().filter(|s| s.is_object()).collect())
                    .unwrap_or_default();

                let pid = match by_name.get(&name).copied() {
                    Some(pid) => pid,
                    None => {
                        let color = map.get("color").and_then(Value::as_str);
                        let cover = map.get("cover").and_then(Value::as_str);
                        tx.execute(
                            "INSERT INTO playlists(name, color, cover) VALUES(?, ?, ?)",
                            params![name, color, cover],
                        )?;
                        let pid = tx.last_insert_rowid();
                        by_name.insert(name.clone(), pid);
                        pid
                    }
                };

                let mut have: HashSet<String> = {
                    let mut stmt =
                        tx.prepare("SELECT video_id FROM playlist_songs WHERE playlist_id=?")?;
                    let rows =
                        stmt.query_map(params![pid], |row| row.get::<_, Option<String>>(0))?;
                    let mut set = HashSet::new();
                    for row in rows {
                        if let Some(vid) = row? {
                            set.insert(vid);
                        }
                    }
                    set
                };

                for song in songs {
                    let vid = song
                        .get("videoId")
                        .and_then(Value::as_str)
                        .filter(|v| !v.is_empty())
                        .or_else(|| {
                            song.get("video_id")
                                .and_then(Value::as_str)
                                .filter(|v| !v.is_empty())
                        })
                        .unwrap_or("")
                        .trim()
                        .to_string();
                    if vid.is_empty() || have.contains(&vid) {
                        continue;
                    }
                    have.insert(vid.clone());
                    let thumbs_json = match song.get("thumbnails") {
                        Some(Value::Array(arr)) => {
                            serde_json::to_string(arr).unwrap_or_else(|_| "[]".to_string())
                        }
                        _ => "[]".to_string(),
                    };
                    let title = value_string(song.get("title"));
                    let artist = value_string(song.get("artist"));
                    let thumbnail = value_string(song.get("thumbnail"));
                    let duration = value_int(song.get("duration"));
                    tx.execute(
                        "INSERT INTO playlist_songs(playlist_id, video_id, title, \
                         artist, thumbnail, thumbnails, duration) VALUES(?,?,?,?,?,?,?)",
                        params![pid, vid, title, artist, thumbnail, thumbs_json, duration],
                    )?;
                }
                restored += 1;
            }
            Ok(restored)
        })
        .await
    }

    async fn upsert_download(&self, record: DownloadRecord) -> ApiResult<()> {
        let thumbnails_json = thumbs_to_json(&record.thumbnails);
        self.with_write_tx(|tx| {
            let downloaded_at = if record.downloaded_at.is_empty() {
                None
            } else {
                Some(record.downloaded_at.clone())
            };
            tx.execute(
                "INSERT INTO downloads(video_id,title,artist,thumbnail,duration,file_path,
                   downloaded_at,album_title,album_type,thumbnails,album_browse_id,artist_browse_id)
                   VALUES(?,?,?,?,?,?,COALESCE(?, strftime('%Y-%m-%dT%H:%M:%S','now')),?,?,?,?,?)
                   ON CONFLICT(video_id) DO UPDATE SET
                       downloaded_at=strftime('%Y-%m-%dT%H:%M:%S','now'),
                       album_title=CASE WHEN excluded.album_title != '' THEN excluded.album_title ELSE downloads.album_title END,
                       album_type=CASE WHEN excluded.album_type != '' THEN excluded.album_type ELSE downloads.album_type END,
                       album_browse_id=CASE WHEN excluded.album_browse_id != '' THEN excluded.album_browse_id ELSE downloads.album_browse_id END,
                       artist_browse_id=CASE WHEN excluded.artist_browse_id != '' THEN excluded.artist_browse_id ELSE downloads.artist_browse_id END,
                       thumbnails=excluded.thumbnails",
                params![
                    record.video_id,
                    record.title,
                    record.artist,
                    record.thumbnail,
                    record.duration as i64,
                    record.file_path,
                    downloaded_at,
                    record.album_title,
                    record.album_type,
                    thumbnails_json,
                    record.album_browse_id,
                    record.artist_browse_id,
                ],
            )?;
            Ok(())
        })
        .await
    }

    async fn list_downloads(&self) -> ApiResult<Vec<DownloadRecord>> {
        self.with_conn(|conn| {
            let mut stmt = conn.prepare("SELECT * FROM downloads ORDER BY downloaded_at DESC")?;
            let rows = stmt.query_map([], row_to_download_record)?;
            rows.collect()
        })
        .await
    }

    async fn get_download(&self, video_id: &str) -> ApiResult<Option<DownloadRecord>> {
        let video_id = video_id.to_string();
        self.with_conn(move |conn| {
            conn.query_row(
                "SELECT * FROM downloads WHERE video_id=?",
                params![video_id],
                row_to_download_record,
            )
            .optional()
        })
        .await
    }

    async fn delete_download(&self, video_id: &str) -> ApiResult<()> {
        let video_id = video_id.to_string();
        self.with_write_tx(|tx| {
            tx.execute("DELETE FROM downloads WHERE video_id=?", params![video_id])?;
            Ok(())
        })
        .await
    }

    async fn delete_downloads(&self, video_ids: &[String]) -> ApiResult<()> {
        if video_ids.is_empty() {
            return Ok(());
        }
        let video_ids = video_ids.to_vec();
        self.with_write_tx(|tx| {
            for vid in &video_ids {
                tx.execute("DELETE FROM downloads WHERE video_id=?", params![vid])?;
            }
            Ok(())
        })
        .await
    }

    async fn clear_downloads(&self) -> ApiResult<()> {
        self.with_write_tx(|tx| {
            tx.execute("DELETE FROM downloads", [])?;
            Ok(())
        })
        .await
    }

    async fn get_videoclip_oficial(
        &self,
        video_id: &str,
        vigencia: Option<Duration>,
    ) -> ApiResult<(bool, Option<String>)> {
        let video_id = video_id.to_string();
        let row: Option<(Option<String>, Option<String>)> = self
            .with_conn(move |conn| {
                conn.query_row(
                    "SELECT oficial_id, resuelto_at FROM videoclip_oficial WHERE video_id=?",
                    params![video_id],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()
            })
            .await?;
        let Some((oficial_id, resuelto_at)) = row else {
            return Ok((false, None));
        };
        let oficial = oficial_id.filter(|s| !s.is_empty());
        if oficial.is_none() {
            if let Some(vigencia) = vigencia {
                if resuelto_caducado(resuelto_at.as_deref(), vigencia.as_secs_f64()) {
                    return Ok((false, None));
                }
            }
        }
        Ok((true, oficial))
    }

    async fn set_videoclip_oficial(
        &self,
        video_id: &str,
        official_id: Option<&str>,
        desajuste: Option<i64>,
        desfase: Option<f64>,
    ) -> ApiResult<()> {
        let video_id = video_id.to_string();
        let oficial = official_id.unwrap_or("").to_string();
        self.with_write_tx(|tx| {
            tx.execute(
                "INSERT INTO videoclip_oficial(video_id, oficial_id, desajuste, desfase, resuelto_at) \
                 VALUES(?,?,?,?,strftime('%Y-%m-%dT%H:%M:%S','now')) \
                 ON CONFLICT(video_id) DO UPDATE SET \
                     oficial_id = excluded.oficial_id, \
                     desajuste = COALESCE(excluded.desajuste, videoclip_oficial.desajuste), \
                     desfase = COALESCE(excluded.desfase, videoclip_oficial.desfase), \
                     resuelto_at = excluded.resuelto_at",
                params![video_id, oficial, desajuste, desfase],
            )?;
            Ok(())
        })
        .await
    }

    async fn get_desfase_videoclip(&self, video_id: &str) -> ApiResult<(Option<i64>, Option<f64>)> {
        let video_id = video_id.to_string();
        self.with_conn(move |conn| {
            conn.query_row(
                "SELECT desajuste, desfase FROM videoclip_oficial WHERE video_id=?",
                params![video_id],
                |row| {
                    let desajuste = row.get_ref(0)?;
                    let desfase = row.get_ref(1)?;
                    Ok((value_i64_or_none(&desajuste), value_f64_or_none(&desfase)))
                },
            )
            .optional()
            .map(|fila| fila.unwrap_or((None, None)))
        })
        .await
    }

    async fn set_desfase_videoclip(&self, video_id: &str, desfase: Option<f64>) -> ApiResult<()> {
        let video_id = video_id.to_string();
        self.with_write_tx(|tx| {
            tx.execute(
                "UPDATE videoclip_oficial SET desfase=? WHERE video_id=?",
                params![desfase, video_id],
            )?;
            Ok(())
        })
        .await
    }

    async fn delete_videoclip_oficial(&self, video_id: &str) -> ApiResult<()> {
        let video_id = video_id.to_string();
        self.with_write_tx(|tx| {
            tx.execute(
                "DELETE FROM videoclip_oficial WHERE video_id=?",
                params![video_id],
            )?;
            Ok(())
        })
        .await
    }

    async fn delete_all_videoclip_oficial(&self) -> ApiResult<()> {
        self.with_write_tx(|tx| {
            tx.execute("DELETE FROM videoclip_oficial", [])?;
            Ok(())
        })
        .await
    }
}

/// Helper para tests de integración: abrir una conexión de solo lectura con
/// las mismas PRAGMA y consultar el estado del esquema.
pub fn open_inspection_connection(path: &Path) -> ApiResult<Connection> {
    Connection::open(path).map_err(|e| db_error("abrir SQLite para inspección", e))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::AppConfig;

    fn test_db() -> (tempfile::TempDir, SqliteDatabase) {
        let dir = tempfile::tempdir().unwrap();
        let config = AppConfig::for_test_dir(dir.path().to_path_buf(), 8765);
        let config = Arc::new(config);
        let client = reqwest::Client::new();
        let registry = Arc::new(ServiceRegistry::new(config, client.clone(), client));
        let db = SqliteDatabase::new(registry);
        (dir, db)
    }

    #[test]
    fn conexion_aplica_pragmas_de_rendimiento() {
        let (_dir, db) = test_db();
        let conn = db.open_connection().unwrap();
        let journal: String = conn
            .query_row("PRAGMA journal_mode", [], |row| row.get(0))
            .unwrap();
        assert_eq!(journal.to_lowercase(), "wal");
        let synchronous: i64 = conn
            .query_row("PRAGMA synchronous", [], |row| row.get(0))
            .unwrap();
        assert_eq!(synchronous, 1);
        let cache_size: i64 = conn
            .query_row("PRAGMA cache_size", [], |row| row.get(0))
            .unwrap();
        assert_eq!(cache_size, -32768);
        let temp_store: i64 = conn
            .query_row("PRAGMA temp_store", [], |row| row.get(0))
            .unwrap();
        assert_eq!(temp_store, 2);
        let busy_timeout: i64 = conn
            .query_row("PRAGMA busy_timeout", [], |row| row.get(0))
            .unwrap();
        assert_eq!(busy_timeout, 5000);
    }

    #[tokio::test]
    async fn pool_reutiliza_conexion_y_hace_rollback() {
        let (_dir, db) = test_db();
        db.with_conn(|conn| conn.execute_batch("CREATE TABLE t (x INTEGER)"))
            .await
            .unwrap();
        db.with_conn(|conn| conn.execute("INSERT INTO t VALUES (1)", []))
            .await
            .unwrap();
        // Dos lecturas consecutivas reutilizan la misma conexión del pool.
        let n1: i64 = db
            .with_conn(|conn| conn.query_row("SELECT COUNT(*) FROM t", [], |r| r.get(0)))
            .await
            .unwrap();
        assert_eq!(n1, 1);
        assert_eq!(db.pool.lock().unwrap().len(), 1);
        let n2: i64 = db
            .with_conn(|conn| conn.query_row("SELECT COUNT(*) FROM t", [], |r| r.get(0)))
            .await
            .unwrap();
        assert_eq!(n2, 1);
        assert_eq!(db.pool.lock().unwrap().len(), 1);

        let err: ApiResult<()> = db
            .with_write_tx(|tx| {
                tx.execute("INSERT INTO t VALUES (2)", [])?;
                Err(rusqlite::Error::InvalidQuery)
            })
            .await;
        assert!(err.is_err());
        let n3: i64 = db
            .with_conn(|conn| conn.query_row("SELECT COUNT(*) FROM t", [], |r| r.get(0)))
            .await
            .unwrap();
        assert_eq!(n3, 1);
        assert_eq!(db.pool.lock().unwrap().len(), 1);
    }
}
