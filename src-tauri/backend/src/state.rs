//! Estado compartido de la aplicación y registro perezoso de servicios.
//!
//! Cada servicio se construye con `new(deps: Arc<ServiceRegistry>)`, lo que le
//! permite obtener en tiempo de petición cualquier otro servicio o los datos
//! comunes (`config`, `http`, `http_no_redirect`) sin cambiar `state.rs` ni
//! las firmas compartidas. Los tests pueden inyectar mocks con
//! `AppState::builder(config).with_<servicio>(mock).build()`.

use std::sync::atomic::AtomicBool;
use std::sync::{Arc, OnceLock};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use reqwest::redirect::Policy;
use reqwest::Client;

use crate::config::AppConfig;
use crate::contracts::{
    CacheService, CookiesService, DatabaseService, DesfaseService, DownloadsService,
    IdentityService, LyricsService, StreamingService, VideoBackgroundService, VideoClipResolver,
    YtMusicService, YtdlpService,
};
use crate::security::{ApiResult, RateLimiter};
use crate::thumbnail::{ThumbnailCache, THUMB_CACHE_MAX_ENTRIES, THUMB_CACHE_TTL};

use crate::cache::CacheManager;
use crate::cookies::CookiesManager;
use crate::db::SqliteDatabase;
use crate::desfase::DesfaseMeasurer;
use crate::downloads::DownloadsManager;
use crate::identity::IdentityManager;
use crate::lyrics::LyricsManager;
use crate::streaming::StreamingManager;
use crate::video_background::VideoBackgroundManager;
use crate::videoclip::VideoclipResolver;
use crate::ytdlp::YtdlpClient;
use crate::ytmusic::YtMusicClient;

/// Dependencias y servicios accesibles por los módulos de la Ola B.
///
/// Los getters de servicios solo deben usarse después de construir el
/// `AppState` (no dentro de los constructores de los servicios).
pub struct ServiceRegistry {
    pub config: Arc<AppConfig>,
    pub http: Client,
    pub http_no_redirect: Client,
    database: OnceLock<Arc<dyn DatabaseService>>,
    cache: OnceLock<Arc<dyn CacheService>>,
    cookies: OnceLock<Arc<dyn CookiesService>>,
    identity: OnceLock<Arc<dyn IdentityService>>,
    ytmusic: OnceLock<Arc<dyn YtMusicService>>,
    ytdlp: OnceLock<Arc<dyn YtdlpService>>,
    streaming: OnceLock<Arc<dyn StreamingService>>,
    downloads: OnceLock<Arc<dyn DownloadsService>>,
    lyrics: OnceLock<Arc<dyn LyricsService>>,
    videoclip: OnceLock<Arc<dyn VideoClipResolver>>,
    video_background: OnceLock<Arc<dyn VideoBackgroundService>>,
    desfase: OnceLock<Arc<dyn DesfaseService>>,
}

impl ServiceRegistry {
    pub fn new(config: Arc<AppConfig>, http: Client, http_no_redirect: Client) -> Self {
        Self {
            config,
            http,
            http_no_redirect,
            database: OnceLock::new(),
            cache: OnceLock::new(),
            cookies: OnceLock::new(),
            identity: OnceLock::new(),
            ytmusic: OnceLock::new(),
            ytdlp: OnceLock::new(),
            streaming: OnceLock::new(),
            downloads: OnceLock::new(),
            lyrics: OnceLock::new(),
            videoclip: OnceLock::new(),
            video_background: OnceLock::new(),
            desfase: OnceLock::new(),
        }
    }

    pub fn database(&self) -> Arc<dyn DatabaseService> {
        self.database
            .get()
            .cloned()
            .expect("servicio database no inicializado")
    }
    pub fn cache(&self) -> Arc<dyn CacheService> {
        self.cache
            .get()
            .cloned()
            .expect("servicio cache no inicializado")
    }
    pub fn cookies(&self) -> Arc<dyn CookiesService> {
        self.cookies
            .get()
            .cloned()
            .expect("servicio cookies no inicializado")
    }
    pub fn identity(&self) -> Arc<dyn IdentityService> {
        self.identity
            .get()
            .cloned()
            .expect("servicio identity no inicializado")
    }
    pub fn ytmusic(&self) -> Arc<dyn YtMusicService> {
        self.ytmusic
            .get()
            .cloned()
            .expect("servicio ytmusic no inicializado")
    }
    pub fn ytdlp(&self) -> Arc<dyn YtdlpService> {
        self.ytdlp
            .get()
            .cloned()
            .expect("servicio ytdlp no inicializado")
    }
    pub fn streaming(&self) -> Arc<dyn StreamingService> {
        self.streaming
            .get()
            .cloned()
            .expect("servicio streaming no inicializado")
    }
    pub fn downloads(&self) -> Arc<dyn DownloadsService> {
        self.downloads
            .get()
            .cloned()
            .expect("servicio downloads no inicializado")
    }
    pub fn lyrics(&self) -> Arc<dyn LyricsService> {
        self.lyrics
            .get()
            .cloned()
            .expect("servicio lyrics no inicializado")
    }
    pub fn videoclip(&self) -> Arc<dyn VideoClipResolver> {
        self.videoclip
            .get()
            .cloned()
            .expect("servicio videoclip no inicializado")
    }
    pub fn video_background(&self) -> Arc<dyn VideoBackgroundService> {
        self.video_background
            .get()
            .cloned()
            .expect("servicio video_background no inicializado")
    }
    pub fn desfase(&self) -> Arc<dyn DesfaseService> {
        self.desfase
            .get()
            .cloned()
            .expect("servicio desfase no inicializado")
    }

    fn set_once<T>(slot: &OnceLock<T>, value: T, nombre: &str) {
        if slot.set(value).is_err() {
            panic!("servicio {nombre} ya inicializado");
        }
    }

    fn install_database(&self, value: Arc<dyn DatabaseService>) {
        Self::set_once(&self.database, value, "database");
    }
    fn install_cache(&self, value: Arc<dyn CacheService>) {
        Self::set_once(&self.cache, value, "cache");
    }
    fn install_cookies(&self, value: Arc<dyn CookiesService>) {
        Self::set_once(&self.cookies, value, "cookies");
    }
    fn install_identity(&self, value: Arc<dyn IdentityService>) {
        Self::set_once(&self.identity, value, "identity");
    }
    fn install_ytmusic(&self, value: Arc<dyn YtMusicService>) {
        Self::set_once(&self.ytmusic, value, "ytmusic");
    }
    fn install_ytdlp(&self, value: Arc<dyn YtdlpService>) {
        Self::set_once(&self.ytdlp, value, "ytdlp");
    }
    fn install_streaming(&self, value: Arc<dyn StreamingService>) {
        Self::set_once(&self.streaming, value, "streaming");
    }
    fn install_downloads(&self, value: Arc<dyn DownloadsService>) {
        Self::set_once(&self.downloads, value, "downloads");
    }
    fn install_lyrics(&self, value: Arc<dyn LyricsService>) {
        Self::set_once(&self.lyrics, value, "lyrics");
    }
    fn install_videoclip(&self, value: Arc<dyn VideoClipResolver>) {
        Self::set_once(&self.videoclip, value, "videoclip");
    }
    fn install_video_background(&self, value: Arc<dyn VideoBackgroundService>) {
        Self::set_once(&self.video_background, value, "video_background");
    }
    fn install_desfase(&self, value: Arc<dyn DesfaseService>) {
        Self::set_once(&self.desfase, value, "desfase");
    }
}

/// Estado compartido por todos los handlers HTTP.
#[derive(Clone)]
pub struct AppState {
    pub config: Arc<AppConfig>,
    pub http: Client,
    pub http_no_redirect: Client,
    pub registry: Arc<ServiceRegistry>,
    pub rate_limiter: Arc<RateLimiter>,
    pub thumbnail_cache: Arc<ThumbnailCache>,
    pub started_at: Instant,
    pub started_at_epoch: i64,
    pub version: String,
    pub health_first_logged: Arc<AtomicBool>,
}

impl AppState {
    pub fn builder(config: AppConfig) -> AppStateBuilder {
        AppStateBuilder::new(config)
    }

    pub fn new(config: AppConfig) -> ApiResult<Self> {
        Self::builder(config).build()
    }

    /// Construcción para tests con los servicios reales sobre el directorio
    /// temporal indicado por `config`.
    pub fn for_tests(config: AppConfig) -> Self {
        Self::builder(config)
            .build()
            .expect("no se pudo construir AppState para tests")
    }

    pub fn db(&self) -> Arc<dyn DatabaseService> {
        self.registry.database()
    }
    pub fn cache(&self) -> Arc<dyn CacheService> {
        self.registry.cache()
    }
    pub fn cookies(&self) -> Arc<dyn CookiesService> {
        self.registry.cookies()
    }
    pub fn identity(&self) -> Arc<dyn IdentityService> {
        self.registry.identity()
    }
    pub fn ytmusic(&self) -> Arc<dyn YtMusicService> {
        self.registry.ytmusic()
    }
    pub fn ytdlp(&self) -> Arc<dyn YtdlpService> {
        self.registry.ytdlp()
    }
    pub fn streaming(&self) -> Arc<dyn StreamingService> {
        self.registry.streaming()
    }
    pub fn downloads(&self) -> Arc<dyn DownloadsService> {
        self.registry.downloads()
    }
    pub fn lyrics(&self) -> Arc<dyn LyricsService> {
        self.registry.lyrics()
    }
    pub fn videoclip(&self) -> Arc<dyn VideoClipResolver> {
        self.registry.videoclip()
    }
    pub fn video_background(&self) -> Arc<dyn VideoBackgroundService> {
        self.registry.video_background()
    }
    pub fn desfase(&self) -> Arc<dyn DesfaseService> {
        self.registry.desfase()
    }
}

type BoxFutureService<T> = Option<Arc<T>>;

/// Constructor encadenable de `AppState` con mocks inyectables.
pub struct AppStateBuilder {
    config: Arc<AppConfig>,
    http: Option<Client>,
    http_no_redirect: Option<Client>,
    database: BoxFutureService<dyn DatabaseService>,
    cache: BoxFutureService<dyn CacheService>,
    cookies: BoxFutureService<dyn CookiesService>,
    identity: BoxFutureService<dyn IdentityService>,
    ytmusic: BoxFutureService<dyn YtMusicService>,
    ytdlp: BoxFutureService<dyn YtdlpService>,
    streaming: BoxFutureService<dyn StreamingService>,
    downloads: BoxFutureService<dyn DownloadsService>,
    lyrics: BoxFutureService<dyn LyricsService>,
    videoclip: BoxFutureService<dyn VideoClipResolver>,
    video_background: BoxFutureService<dyn VideoBackgroundService>,
    desfase: BoxFutureService<dyn DesfaseService>,
    rate_limiter: Option<Arc<RateLimiter>>,
    thumbnail_cache: Option<Arc<ThumbnailCache>>,
    started_at: Option<Instant>,
    started_at_epoch: Option<i64>,
    version: Option<String>,
}

impl AppStateBuilder {
    pub fn new(config: AppConfig) -> Self {
        Self {
            config: Arc::new(config),
            http: None,
            http_no_redirect: None,
            database: None,
            cache: None,
            cookies: None,
            identity: None,
            ytmusic: None,
            ytdlp: None,
            streaming: None,
            downloads: None,
            lyrics: None,
            videoclip: None,
            video_background: None,
            desfase: None,
            rate_limiter: None,
            thumbnail_cache: None,
            started_at: None,
            started_at_epoch: None,
            version: None,
        }
    }

    pub fn with_http(mut self, client: Client) -> Self {
        self.http = Some(client);
        self
    }
    pub fn with_http_no_redirect(mut self, client: Client) -> Self {
        self.http_no_redirect = Some(client);
        self
    }
    pub fn with_database(mut self, service: Arc<dyn DatabaseService>) -> Self {
        self.database = Some(service);
        self
    }
    pub fn with_cache(mut self, service: Arc<dyn CacheService>) -> Self {
        self.cache = Some(service);
        self
    }
    pub fn with_cookies(mut self, service: Arc<dyn CookiesService>) -> Self {
        self.cookies = Some(service);
        self
    }
    pub fn with_identity(mut self, service: Arc<dyn IdentityService>) -> Self {
        self.identity = Some(service);
        self
    }
    pub fn with_ytmusic(mut self, service: Arc<dyn YtMusicService>) -> Self {
        self.ytmusic = Some(service);
        self
    }
    pub fn with_ytdlp(mut self, service: Arc<dyn YtdlpService>) -> Self {
        self.ytdlp = Some(service);
        self
    }
    pub fn with_streaming(mut self, service: Arc<dyn StreamingService>) -> Self {
        self.streaming = Some(service);
        self
    }
    pub fn with_downloads(mut self, service: Arc<dyn DownloadsService>) -> Self {
        self.downloads = Some(service);
        self
    }
    pub fn with_lyrics(mut self, service: Arc<dyn LyricsService>) -> Self {
        self.lyrics = Some(service);
        self
    }
    pub fn with_videoclip(mut self, service: Arc<dyn VideoClipResolver>) -> Self {
        self.videoclip = Some(service);
        self
    }
    pub fn with_video_background(mut self, service: Arc<dyn VideoBackgroundService>) -> Self {
        self.video_background = Some(service);
        self
    }
    pub fn with_desfase(mut self, service: Arc<dyn DesfaseService>) -> Self {
        self.desfase = Some(service);
        self
    }
    pub fn with_rate_limiter(mut self, limiter: Arc<RateLimiter>) -> Self {
        self.rate_limiter = Some(limiter);
        self
    }
    pub fn with_thumbnail_cache(mut self, cache: Arc<ThumbnailCache>) -> Self {
        self.thumbnail_cache = Some(cache);
        self
    }
    pub fn with_started_at(mut self, instant: Instant, epoch: i64) -> Self {
        self.started_at = Some(instant);
        self.started_at_epoch = Some(epoch);
        self
    }
    pub fn with_version(mut self, version: impl Into<String>) -> Self {
        self.version = Some(version.into());
        self
    }

    pub fn build(self) -> ApiResult<AppState> {
        let config = self.config;
        // No tumbar el arranque si algún directorio no se puede crear.
        let errores = config.ensure_directories();
        for (dir, err) in errores {
            tracing::warn!("No se pudo crear el directorio {}: {}", dir.display(), err);
        }

        let http = match self.http {
            Some(c) => c,
            None => build_http_client(true, 30)?,
        };
        let http_no_redirect = match self.http_no_redirect {
            Some(c) => c,
            None => build_http_client(false, 15)?,
        };

        let registry = Arc::new(ServiceRegistry::new(
            Arc::clone(&config),
            http.clone(),
            http_no_redirect.clone(),
        ));

        let database: Arc<dyn DatabaseService> = self
            .database
            .unwrap_or_else(|| Arc::new(SqliteDatabase::new(Arc::clone(&registry))));
        let cache: Arc<dyn CacheService> = self
            .cache
            .unwrap_or_else(|| Arc::new(CacheManager::new(Arc::clone(&registry))));
        let cookies: Arc<dyn CookiesService> = self
            .cookies
            .unwrap_or_else(|| Arc::new(CookiesManager::new(Arc::clone(&registry))));
        let identity: Arc<dyn IdentityService> = self
            .identity
            .unwrap_or_else(|| Arc::new(IdentityManager::new(Arc::clone(&registry))));
        let ytmusic: Arc<dyn YtMusicService> = self
            .ytmusic
            .unwrap_or_else(|| Arc::new(YtMusicClient::new(Arc::clone(&registry))));
        let ytdlp: Arc<dyn YtdlpService> = self
            .ytdlp
            .unwrap_or_else(|| Arc::new(YtdlpClient::new(Arc::clone(&registry))));
        let streaming: Arc<dyn StreamingService> = self
            .streaming
            .unwrap_or_else(|| Arc::new(StreamingManager::new(Arc::clone(&registry))));
        let downloads: Arc<dyn DownloadsService> = self
            .downloads
            .unwrap_or_else(|| Arc::new(DownloadsManager::new(Arc::clone(&registry))));
        let lyrics: Arc<dyn LyricsService> = self
            .lyrics
            .unwrap_or_else(|| Arc::new(LyricsManager::new(Arc::clone(&registry))));
        let videoclip: Arc<dyn VideoClipResolver> = self
            .videoclip
            .unwrap_or_else(|| Arc::new(VideoclipResolver::new(Arc::clone(&registry))));
        let video_background: Arc<dyn VideoBackgroundService> = self
            .video_background
            .unwrap_or_else(|| Arc::new(VideoBackgroundManager::new(Arc::clone(&registry))));
        let desfase: Arc<dyn DesfaseService> = self
            .desfase
            .unwrap_or_else(|| Arc::new(DesfaseMeasurer::new(Arc::clone(&registry))));

        registry.install_database(Arc::clone(&database));
        registry.install_cache(Arc::clone(&cache));
        registry.install_cookies(Arc::clone(&cookies));
        registry.install_identity(Arc::clone(&identity));
        registry.install_ytmusic(Arc::clone(&ytmusic));
        registry.install_ytdlp(Arc::clone(&ytdlp));
        registry.install_streaming(Arc::clone(&streaming));
        registry.install_downloads(Arc::clone(&downloads));
        registry.install_lyrics(Arc::clone(&lyrics));
        registry.install_videoclip(Arc::clone(&videoclip));
        registry.install_video_background(Arc::clone(&video_background));
        registry.install_desfase(Arc::clone(&desfase));

        let now_epoch = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);

        Ok(AppState {
            config: Arc::clone(&config),
            http,
            http_no_redirect,
            registry,
            rate_limiter: self
                .rate_limiter
                .unwrap_or_else(|| Arc::new(RateLimiter::new())),
            thumbnail_cache: self.thumbnail_cache.unwrap_or_else(|| {
                Arc::new(ThumbnailCache::new(
                    THUMB_CACHE_TTL,
                    THUMB_CACHE_MAX_ENTRIES,
                ))
            }),
            started_at: self.started_at.unwrap_or_else(Instant::now),
            started_at_epoch: self.started_at_epoch.unwrap_or(now_epoch),
            version: self.version.unwrap_or_else(|| config.app_version.clone()),
            health_first_logged: Arc::new(AtomicBool::new(false)),
        })
    }
}

fn build_http_client(follow_redirects: bool, timeout_secs: u64) -> ApiResult<Client> {
    let policy = if follow_redirects {
        Policy::limited(10)
    } else {
        Policy::none()
    };
    Client::builder()
        .redirect(policy)
        .connect_timeout(std::time::Duration::from_secs(10))
        .timeout(std::time::Duration::from_secs(timeout_secs))
        .build()
        .map_err(|e| crate::security::AppError::internal(format!("cliente HTTP inválido: {e}")))
}
