//! Tests sin red del proveedor InnerTube (fixtures sanitizados + wiremock).

use std::sync::Arc;
use std::time::Duration;

use openwave_backend::config::AppConfig;
use openwave_backend::contracts::YtMusicService;
use openwave_backend::state::ServiceRegistry;
use openwave_backend::ytmusic::transport::{
    FILTER_ALBUMS, FILTER_ARTISTS, FILTER_SONGS, YTM_BASE_API,
};
use openwave_backend::ytmusic::{YtMusicClient, YtMusicConfig};
use serde_json::{json, Value};
use wiremock::matchers::{body_partial_json, method, path, query_param, query_param_is_missing};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn fixture(name: &str) -> Value {
    let raw = match name {
        "search_songs.json" => include_str!("../src/ytmusic/fixtures/search_songs.json"),
        "search_albums.json" => include_str!("../src/ytmusic/fixtures/search_albums.json"),
        "search_artists.json" => include_str!("../src/ytmusic/fixtures/search_artists.json"),
        "search_videos.json" => include_str!("../src/ytmusic/fixtures/search_videos.json"),
        "charts_us.json" => include_str!("../src/ytmusic/fixtures/charts_us.json"),
        "playlist_chart.json" => include_str!("../src/ytmusic/fixtures/playlist_chart.json"),
        "playlist_ola.json" => include_str!("../src/ytmusic/fixtures/playlist_ola.json"),
        "playlist_ola_cont.json" => {
            include_str!("../src/ytmusic/fixtures/playlist_ola_cont.json")
        }
        "player_song.json" => include_str!("../src/ytmusic/fixtures/player_song.json"),
        "next_watch.json" => include_str!("../src/ytmusic/fixtures/next_watch.json"),
        "next_radio.json" => include_str!("../src/ytmusic/fixtures/next_radio.json"),
        "lyrics.json" => include_str!("../src/ytmusic/fixtures/lyrics.json"),
        "album.json" => include_str!("../src/ytmusic/fixtures/album.json"),
        "artist.json" => include_str!("../src/ytmusic/fixtures/artist.json"),
        "artist_albums.json" => include_str!("../src/ytmusic/fixtures/artist_albums.json"),
        _ => panic!("fixture desconocida: {name}"),
    };
    let wrapper: Value = serde_json::from_str(raw).expect("fixture JSON válida");
    wrapper.get("response").cloned().unwrap_or(wrapper)
}

fn test_config(server: &MockServer) -> YtMusicConfig {
    let mut config = YtMusicConfig::default();
    config.base_api = format!("{}/youtubei/v1", server.uri());
    config.domain = server.uri();
    config.fetch_visitor_id = false;
    config.max_retries = 1;
    config.retry_delay = Duration::from_millis(0);
    config.timeout = Duration::from_secs(5);
    config
}

fn make_client(config: YtMusicConfig) -> (YtMusicClient, tempfile::TempDir) {
    let dir = tempfile::tempdir().expect("tempdir");
    let app_config = AppConfig::for_test_dir(dir.path().to_path_buf(), 8765);
    let registry = Arc::new(ServiceRegistry::new(
        Arc::new(app_config),
        reqwest::Client::new(),
        reqwest::Client::new(),
    ));
    (YtMusicClient::with_config(registry, config), dir)
}

#[tokio::test]
async fn transport_headers_context_visitor_and_search_limit() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            "<html><script>ytcfg.set({\"VISITOR_DATA\":\"visitor-test-123\"});</script></html>",
        ))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/youtubei/v1/search"))
        .and(query_param("alt", "json"))
        .and(body_partial_json(json!({
            "query": "Daft Punk Get Lucky",
            "params": FILTER_SONGS
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(fixture("search_songs.json")))
        .mount(&server)
        .await;

    let mut config = test_config(&server);
    config.fetch_visitor_id = true;
    let (client, _dir) = make_client(config);

    // El fixture tiene 20 filas; limit=5 debe recortar como máximo real.
    let items = client
        .search_raw("Daft Punk Get Lucky", "songs", 5)
        .await
        .expect("búsqueda");
    assert_eq!(items.len(), 5);
    assert_eq!(items[0]["videoId"], "4D7u5KF7SP8");
    assert_eq!(
        items[0]["title"],
        "Get Lucky (feat. Pharrell Williams and Nile Rodgers)"
    );
    assert_eq!(items[0]["album"]["id"], "MPREb_K8qWMWVqXGi");

    let requests = server.received_requests().await.unwrap();
    let post = requests
        .iter()
        .find(|r| r.url.path() == "/youtubei/v1/search")
        .expect("POST search");
    assert_eq!(
        post.headers
            .get("x-goog-visitor-id")
            .and_then(|v| v.to_str().ok()),
        Some("visitor-test-123")
    );
    assert_eq!(
        post.headers.get("cookie").and_then(|v| v.to_str().ok()),
        Some("SOCS=CAI")
    );
    assert!(post
        .headers
        .get("origin")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .starts_with("http://127.0.0.1"));
    let body: Value = serde_json::from_slice(&post.body).expect("body JSON");
    assert_eq!(body["context"]["client"]["clientName"], "WEB_REMIX");
    assert_eq!(body["context"]["client"]["hl"], "en");
    let version = body["context"]["client"]["clientVersion"]
        .as_str()
        .expect("clientVersion");
    let re = regex::Regex::new(r"^1\.\d{8}\.01\.00$").unwrap();
    assert!(re.is_match(version), "clientVersion inesperado: {version}");
    assert_eq!(body["context"]["user"], json!({}));
    assert!(post.url.query().unwrap_or("").contains("alt=json"));
}

#[tokio::test]
async fn search_continuation_legacy_query_ctoken_and_continuation() {
    let server = MockServer::start().await;
    let first_response = fixture("search_songs.json");
    let first_row = first_response
        .pointer("/contents/tabbedSearchResultsRenderer/tabs/0/tabRenderer/content/sectionListRenderer/contents/0/musicShelfRenderer/contents/0")
        .cloned()
        .expect("fila inicial");
    let cont_response = json!({
        "continuationContents": {
            "musicShelfContinuation": {
                "contents": [first_row]
            }
        }
    });

    Mock::given(method("POST"))
        .and(path("/youtubei/v1/search"))
        .and(query_param_is_missing("ctoken"))
        .respond_with(ResponseTemplate::new(200).set_body_json(first_response))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/youtubei/v1/search"))
        .and(query_param("ctoken", "REDACTED_TOKEN"))
        .and(query_param("continuation", "REDACTED_TOKEN"))
        .respond_with(ResponseTemplate::new(200).set_body_json(cont_response))
        .mount(&server)
        .await;

    let (client, _dir) = make_client(test_config(&server));
    let items = client
        .search_raw("Daft Punk Get Lucky", "songs", 25)
        .await
        .expect("búsqueda con continuación");
    assert_eq!(items.len(), 21);

    let requests = server.received_requests().await.unwrap();
    let search_reqs: Vec<_> = requests
        .iter()
        .filter(|r| r.url.path() == "/youtubei/v1/search")
        .collect();
    assert_eq!(search_reqs.len(), 2);
    let query = search_reqs[1].url.query().unwrap_or("");
    assert!(query.contains("ctoken=REDACTED_TOKEN"));
    assert!(query.contains("continuation=REDACTED_TOKEN"));
}

#[tokio::test]
async fn playlist_modern_continuation_and_limit_max() {
    let server = MockServer::start().await;
    let first = fixture("playlist_ola.json");
    let cont = fixture("playlist_ola_cont.json");
    let playlist_browse = "VLOLAK5uy_lNVBcjNtiCwq-n95uoxJ-Gd4vsfMkyZNs";

    Mock::given(method("POST"))
        .and(path("/youtubei/v1/browse"))
        .and(body_partial_json(json!({"browseId": playlist_browse})))
        .respond_with(ResponseTemplate::new(200).set_body_json(first.clone()))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/youtubei/v1/browse"))
        .and(body_partial_json(json!({"continuation": "REDACTED_TOKEN"})))
        .respond_with(ResponseTemplate::new(200).set_body_json(cont))
        .mount(&server)
        .await;

    let (client, _dir) = make_client(test_config(&server));

    // limit=60 se queda en la primera página y no pide continuación.
    let limited = client
        .get_playlist("OLAK5uy_lNVBcjNtiCwq-n95uoxJ-Gd4vsfMkyZNs", Some(60))
        .await
        .expect("playlist limitada");
    assert_eq!(limited["tracks"].as_array().unwrap().len(), 60);

    // limit=None recorre la continuación moderna (100 + 47 = 147).
    let full = client
        .get_playlist("OLAK5uy_lNVBcjNtiCwq-n95uoxJ-Gd4vsfMkyZNs", None)
        .await
        .expect("playlist completa");
    assert_eq!(full["tracks"].as_array().unwrap().len(), 147);

    let requests = server.received_requests().await.unwrap();
    let cont_reqs: Vec<_> = requests
        .iter()
        .filter(|r| {
            serde_json::from_slice::<Value>(&r.body)
                .map(|b| b.get("continuation").is_some())
                .unwrap_or(false)
        })
        .collect();
    assert_eq!(cont_reqs.len(), 1);
}

#[tokio::test]
async fn playlist_legacy_continuation_query() {
    let server = MockServer::start().await;
    let first = fixture("playlist_chart.json");
    let row = first
        .pointer("/contents/twoColumnBrowseResultsRenderer/secondaryContents/sectionListRenderer/contents/0/musicPlaylistShelfRenderer/contents/0")
        .cloned()
        .expect("fila playlist");
    let response_first = json!({
        "contents": {
            "twoColumnBrowseResultsRenderer": {
                "secondaryContents": {
                    "sectionListRenderer": {
                        "contents": [{
                            "musicPlaylistShelfRenderer": {
                                "contents": [],
                                "continuations": [{
                                    "nextContinuationData": {
                                        "continuation": "REDACTED_TOKEN"
                                    }
                                }]
                            }
                        }]
                    }
                }
            }
        }
    });
    // Construir shelf con una fila real + continuación legada.
    let mut response_first = response_first;
    response_first["contents"]["twoColumnBrowseResultsRenderer"]["secondaryContents"]
        ["sectionListRenderer"]["contents"][0]["musicPlaylistShelfRenderer"]["contents"] =
        json!([row.clone(), row.clone()]);
    let response_cont = json!({
        "continuationContents": {
            "musicPlaylistShelfContinuation": {
                "contents": [row]
            }
        }
    });

    Mock::given(method("POST"))
        .and(path("/youtubei/v1/browse"))
        .and(query_param_is_missing("ctoken"))
        .respond_with(ResponseTemplate::new(200).set_body_json(response_first))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/youtubei/v1/browse"))
        .and(query_param("ctoken", "REDACTED_TOKEN"))
        .and(query_param("continuation", "REDACTED_TOKEN"))
        .respond_with(ResponseTemplate::new(200).set_body_json(response_cont))
        .mount(&server)
        .await;

    let (client, _dir) = make_client(test_config(&server));
    let value = client
        .get_playlist("OLAK5uy_legacy_test", Some(3))
        .await
        .expect("playlist legada");
    assert_eq!(value["tracks"].as_array().unwrap().len(), 3);
    let requests = server.received_requests().await.unwrap();
    assert_eq!(requests.len(), 2);
    let second_query = requests[1].url.query().unwrap_or("");
    assert!(second_query.contains("ctoken=REDACTED_TOKEN"));
    assert!(second_query.contains("continuation=REDACTED_TOKEN"));
}

#[tokio::test]
async fn charts_get_chart_songs_and_trending() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/youtubei/v1/browse"))
        .and(body_partial_json(json!({"browseId": "FEmusic_charts"})))
        .respond_with(ResponseTemplate::new(200).set_body_json(fixture("charts_us.json")))
        .mount(&server)
        .await;

    let (client, _dir) = make_client(test_config(&server));
    let charts = client.get_charts(Some("US")).await.expect("charts");
    assert_eq!(charts["selectedCountry"], "United States");
    assert!(charts["videos"]
        .as_array()
        .unwrap()
        .iter()
        .any(|p| p["title"].as_str().unwrap_or("").contains("Trending 20")));
    assert!(!charts["genres"].as_array().unwrap().is_empty());
    assert!(!charts["artists"].as_array().unwrap().is_empty());

    let chosen = charts["videos"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["title"].as_str().unwrap_or("").contains("Trending 20"))
        .and_then(|p| p["playlistId"].as_str())
        .expect("playlist trending")
        .to_string();
    Mock::given(method("POST"))
        .and(path("/youtubei/v1/browse"))
        .and(body_partial_json(
            json!({"browseId": format!("VL{chosen}")}),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(fixture("playlist_chart.json")))
        .mount(&server)
        .await;

    let songs = client
        .get_chart_songs(Some("US"), 5)
        .await
        .expect("chart songs");
    assert_eq!(songs.len(), 5);
    assert_eq!(songs[0]["videoId"], "cIXnslm1D9Y");
    assert_eq!(songs[0]["title"], "Suzuki");
    assert_eq!(songs[0]["artist"], "Fuerza Regida");
    assert!(songs[0].get("thumbnail").is_some());
    assert!(songs[0].get("duration").is_some());
    assert!(songs[0].get("downloaded").is_some());
    assert!(songs[0].get("coverLocal").is_some());
}

#[tokio::test]
async fn album_artist_related_songs_lyrics_player_and_watch_fixtures() {
    let server = MockServer::start().await;
    // Álbum
    Mock::given(method("POST"))
        .and(path("/youtubei/v1/browse"))
        .and(body_partial_json(json!({"browseId": "MPREb_album"})))
        .respond_with(ResponseTemplate::new(200).set_body_json(fixture("album.json")))
        .mount(&server)
        .await;
    // Artista (UC…) y relacionados
    Mock::given(method("POST"))
        .and(path("/youtubei/v1/browse"))
        .and(body_partial_json(
            json!({"browseId": "UCRr1xG_2WIDs18a6cIiCxeA"}),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(fixture("artist.json")))
        .mount(&server)
        .await;
    // Playlist de canciones del artista
    Mock::given(method("POST"))
        .and(path("/youtubei/v1/browse"))
        .and(body_partial_json(
            json!({"browseId": "VLOLAK5uy_lNVBcjNtiCwq-n95uoxJ-Gd4vsfMkyZNs"}),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(fixture("playlist_chart.json")))
        .mount(&server)
        .await;
    // Discografía paginada (mismo body params para albums/singles en el mock)
    Mock::given(method("POST"))
        .and(path("/youtubei/v1/browse"))
        .and(body_partial_json(
            json!({"browseId": "MPADUCRr1xG_2WIDs18a6cIiCxeA"}),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(fixture("artist_albums.json")))
        .mount(&server)
        .await;
    // Letras
    Mock::given(method("POST"))
        .and(path("/youtubei/v1/browse"))
        .and(body_partial_json(
            json!({"browseId": "MPLYt_K8qWMWVqXGi-8"}),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(fixture("lyrics.json")))
        .mount(&server)
        .await;
    // Player
    Mock::given(method("POST"))
        .and(path("/youtubei/v1/player"))
        .and(body_partial_json(json!({"video_id": "4D7u5KF7SP8"})))
        .respond_with(ResponseTemplate::new(200).set_body_json(fixture("player_song.json")))
        .mount(&server)
        .await;
    // Next (watch)
    Mock::given(method("POST"))
        .and(path("/youtubei/v1/next"))
        .and(body_partial_json(json!({"videoId": "4D7u5KF7SP8"})))
        .and(query_param_is_missing("ctoken"))
        .respond_with(ResponseTemplate::new(200).set_body_json(fixture("next_watch.json")))
        .mount(&server)
        .await;

    let (client, _dir) = make_client(test_config(&server));

    let album = client.get_album("MPREb_album").await.expect("álbum");
    assert_eq!(
        album["title"],
        "Get Lucky (Originally Performed by Daft Punk & Pharrell Williams) [Karaoke Version]"
    );
    assert_eq!(album["type"], "Single");
    assert_eq!(album["year"], "2014");
    assert_eq!(album["artistBrowseId"], "UCiOJQSTol-GkQCVxbDGwXkg");
    let tracks = album["tracks"].as_array().unwrap();
    assert_eq!(tracks.len(), 3);
    assert_eq!(tracks[0]["videoId"], "-32VNj3BVwM");
    assert_eq!(tracks[0]["trackNumber"], 1);
    assert_eq!(tracks[0]["duration"], 257);
    assert_eq!(tracks[0]["downloaded"], false);
    assert_eq!(tracks[0]["coverLocal"], "");
    assert!(tracks[0]["thumbnail"]
        .as_str()
        .unwrap_or("")
        .contains("googleusercontent"));

    let artist = client
        .get_artist("UCRr1xG_2WIDs18a6cIiCxeA")
        .await
        .expect("artista");
    assert_eq!(artist["name"], "Daft Punk");
    assert_eq!(artist["subscribers"], "7.24M");
    assert_eq!(artist["views"], "6,128,496,727 views");
    assert_eq!(artist["songs"].as_array().unwrap().len(), 5);
    assert_eq!(artist["albums"].as_array().unwrap().len(), 10);
    assert_eq!(artist["singles"].as_array().unwrap().len(), 10);
    assert!(artist["thumbnail"]
        .as_str()
        .unwrap_or("")
        .contains("=w576-h576-l90-rj"));

    let related = client
        .get_related_artists("UCRr1xG_2WIDs18a6cIiCxeA")
        .await
        .expect("relacionados");
    assert_eq!(related["results"][0]["name"], "Miho Hatori");
    assert_eq!(related["results"][0]["subscribers"], "4.17K");
    assert!(related["results"][0]["thumbnail"]
        .as_str()
        .map(|u| !u.is_empty())
        .unwrap_or(false));

    let all_songs = client
        .get_artist_songs("UCRr1xG_2WIDs18a6cIiCxeA")
        .await
        .expect("canciones artista");
    assert_eq!(all_songs["name"], "Daft Punk");
    assert_eq!(all_songs["songs"].as_array().unwrap().len(), 20);
    assert_eq!(all_songs["songs"][0]["videoId"], "cIXnslm1D9Y");

    let all_albums = client
        .get_artist_albums("UCRr1xG_2WIDs18a6cIiCxeA")
        .await
        .expect("albumes artista");
    assert!(!all_albums["albums"].as_array().unwrap().is_empty());
    assert!(!all_albums["singles"].as_array().unwrap().is_empty());
    let album_years: Vec<i64> = all_albums["albums"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|a| a["year"].as_str().and_then(|y| y.parse().ok()))
        .collect();
    assert!(album_years.windows(2).all(|w| w[0] >= w[1]));

    let lyrics = client
        .get_lyrics_by_id("MPLYt_K8qWMWVqXGi-8")
        .await
        .expect("letras");
    assert!(lyrics["lyrics"]
        .as_str()
        .unwrap_or("")
        .starts_with("Like the legend of the phoenix"));
    assert_eq!(lyrics["source"], "Source: Musixmatch");
    assert_eq!(lyrics["hasTimestamps"], false);

    let song = client.get_song("4D7u5KF7SP8").await.expect("player");
    assert_eq!(song["videoId"], "4D7u5KF7SP8");
    assert_eq!(
        song["title"],
        "Get Lucky (feat. Pharrell Williams and Nile Rodgers)"
    );
    assert_eq!(song["lengthSeconds"], 370);
    assert_eq!(song["viewCount"], "362733332");
    assert_eq!(song["available"], true);

    let watch = client
        .get_watch_playlist("4D7u5KF7SP8", 5, false)
        .await
        .expect("watch");
    assert_eq!(watch["tracks"].as_array().unwrap().len(), 5);
    assert_eq!(watch["playlistId"], "RDAMVM4D7u5KF7SP8");
    assert_eq!(watch["lyrics"], "MPLYt_K8qWMWVqXGi-8");
    assert_eq!(watch["related"], "MPTRt_K8qWMWVqXGi-8");
    assert_eq!(watch["tracks"][0]["videoId"], "4D7u5KF7SP8");
    assert_eq!(watch["tracks"][0]["artists"].as_array().unwrap().len(), 3);
    assert_eq!(
        watch["tracks"][0]["album"]["name"],
        "Random Access Memories"
    );
    assert_eq!(watch["tracks"][0]["year"], "2013");
    assert_eq!(watch["tracks"][0]["videoType"], "MUSIC_VIDEO_TYPE_ATV");

    let requests = server.received_requests().await.unwrap();
    let player_req = requests
        .iter()
        .find(|r| r.url.path() == "/youtubei/v1/player")
        .expect("POST player");
    let body: Value = serde_json::from_slice(&player_req.body).unwrap();
    let sig = body["playbackContext"]["contentPlaybackContext"]["signatureTimestamp"]
        .as_i64()
        .expect("signatureTimestamp");
    let days = chrono::Utc::now().timestamp().div_euclid(86_400);
    assert_eq!(sig, days - 1);
}

#[tokio::test]
async fn watch_continuation_legacy_radio_query() {
    let server = MockServer::start().await;
    let first = fixture("next_radio.json");
    let first_entry = first
        .pointer("/contents/singleColumnMusicWatchNextResultsRenderer/tabbedRenderer/watchNextTabbedResultsRenderer/tabs/0/tabRenderer/content/musicQueueRenderer/content/playlistPanelRenderer/contents/0")
        .cloned()
        .expect("pista inicial");
    let cont = json!({
        "continuationContents": {
            "playlistPanelContinuation": {
                "contents": [first_entry]
            }
        }
    });
    Mock::given(method("POST"))
        .and(path("/youtubei/v1/next"))
        .and(query_param_is_missing("ctoken"))
        .respond_with(ResponseTemplate::new(200).set_body_json(first))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/youtubei/v1/next"))
        .and(query_param("ctoken", "REDACTED_TOKEN"))
        .and(query_param("continuation", "REDACTED_TOKEN"))
        .respond_with(ResponseTemplate::new(200).set_body_json(cont))
        .mount(&server)
        .await;

    let (client, _dir) = make_client(test_config(&server));
    let watch = client
        .get_watch_playlist("4D7u5KF7SP8", 51, true)
        .await
        .expect("watch con continuación");
    assert_eq!(watch["tracks"].as_array().unwrap().len(), 51);

    let requests = server.received_requests().await.unwrap();
    let next_reqs: Vec<_> = requests
        .iter()
        .filter(|r| r.url.path() == "/youtubei/v1/next")
        .collect();
    assert_eq!(next_reqs.len(), 2);
    let first_body: Value = serde_json::from_slice(&next_reqs[0].body).unwrap();
    assert_eq!(first_body["params"], "wAEB");
    assert!(first_body
        .get("watchEndpointMusicSupportedConfigs")
        .is_none());
    let second_query = next_reqs[1].url.query().unwrap_or("");
    assert!(second_query.contains("ctoken=REDACTED_TOKEN"));
}

#[tokio::test]
async fn rate_song_anonymous_401_and_transient_retry() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/youtubei/v1/like/like"))
        .respond_with(ResponseTemplate::new(401).set_body_json(json!({
            "error": {"message": "You must be signed in to perform this operation."}
        })))
        .mount(&server)
        .await;

    let (client, _dir) = make_client(test_config(&server));
    let err = client
        .rate_song("4D7u5KF7SP8", "LIKE")
        .await
        .expect_err("401 anónimo");
    assert_eq!(err.status.as_u16(), 401);
    assert!(err.detail.contains("signed in"));
    // 401 no se reintenta.
    let requests = server.received_requests().await.unwrap();
    assert_eq!(requests.len(), 1);

    // Reintento en 500 transitorio: primer intento falla, segundo responde.
    let server2 = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/youtubei/v1/search"))
        .respond_with(ResponseTemplate::new(500).set_body_json(json!({
            "error": {"message": "internal"}
        })))
        .up_to_n_times(1)
        .mount(&server2)
        .await;
    Mock::given(method("POST"))
        .and(path("/youtubei/v1/search"))
        .respond_with(ResponseTemplate::new(200).set_body_json(fixture("search_artists.json")))
        .mount(&server2)
        .await;
    let (client2, _dir2) = make_client(test_config(&server2));
    let artists = client2
        .search_raw("Daft Punk", "artists", 2)
        .await
        .expect("reintento");
    assert_eq!(artists.len(), 2);
    let reqs2 = server2.received_requests().await.unwrap();
    let search_count = reqs2
        .iter()
        .filter(|r| r.url.path() == "/youtubei/v1/search")
        .count();
    assert_eq!(search_count, 2);
}

#[tokio::test]
async fn search_videos_and_videoclip_candidates_shape() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/youtubei/v1/search"))
        .and(body_partial_json(json!({
            "params": "EgWKAQIQAWoMEA4QChADEAQQCRAF"
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(fixture("search_videos.json")))
        .mount(&server)
        .await;
    let (client, _dir) = make_client(test_config(&server));
    let value = client
        .search_videos("Daft Punk Get Lucky", 3)
        .await
        .expect("search videos");
    let results = value["results"].as_array().unwrap();
    assert_eq!(results.len(), 3);
    assert_eq!(results[0]["videoId"], "5NV6Rdv1a3I");
    assert_eq!(results[0]["isVideo"], true);
    assert_eq!(results[0]["artist"], "Daft Punk");
    assert_eq!(results[0]["duration"], 249);
    assert_eq!(results[0]["views"], "889M");
    assert_eq!(results[0]["videoType"], "MUSIC_VIDEO_TYPE_OMV");

    let candidates = client
        .search_videoclip_candidates("Get Lucky", "Daft Punk, Pharrell Williams", 2)
        .await
        .expect("candidatos");
    assert_eq!(candidates.len(), 2);
    assert_eq!(candidates[0]["videoId"], "5NV6Rdv1a3I");
    assert_eq!(candidates[0]["durationSeconds"], 249);
}

#[tokio::test]
async fn search_combined_frontend_json_shapes() {
    let server = MockServer::start().await;
    for (params, fixture_name) in [
        (FILTER_SONGS, "search_songs.json"),
        (FILTER_ARTISTS, "search_artists.json"),
        (FILTER_ALBUMS, "search_albums.json"),
    ] {
        Mock::given(method("POST"))
            .and(path("/youtubei/v1/search"))
            .and(body_partial_json(json!({
                "query": "Daft Punk",
                "params": params
            })))
            .respond_with(ResponseTemplate::new(200).set_body_json(fixture(fixture_name)))
            .mount(&server)
            .await;
    }
    let (client, _dir) = make_client(test_config(&server));
    let value = client
        .search("Daft Punk", 2)
        .await
        .expect("búsqueda combinada");
    let results = value["results"].as_array().unwrap();
    assert_eq!(results.len(), 2);
    assert_eq!(results[0]["videoId"], "4D7u5KF7SP8");
    assert_eq!(
        results[0]["artist"],
        "Daft Punk, Pharrell Williams, Nile Rodgers"
    );
    assert_eq!(results[0]["album"], "Random Access Memories");
    assert_eq!(results[0]["albumBrowseId"], "MPREb_K8qWMWVqXGi");
    assert_eq!(results[0]["artistBrowseId"], "UCRr1xG_2WIDs18a6cIiCxeA");
    assert_eq!(results[0]["duration"], 370);
    assert_eq!(results[0]["downloaded"], false);
    assert_eq!(results[0]["coverLocal"], "");
    assert_eq!(results[0]["thumbnails"].as_array().unwrap().len(), 5);

    let artists = value["artists"].as_array().unwrap();
    assert_eq!(artists.len(), 4);
    assert_eq!(artists[0]["browseId"], "UCRr1xG_2WIDs18a6cIiCxeA");
    assert_eq!(artists[0]["name"], "Daft Punk");
    assert!(artists[0]["thumbnail"]
        .as_str()
        .unwrap_or("")
        .contains("=w576-h576-l90-rj"));
    assert_eq!(artists[0]["thumbnails"][0]["width"], 576);

    let albums = value["albums"].as_array().unwrap();
    assert_eq!(albums.len(), 10);
    assert_eq!(albums[0]["browseId"], "MPREb_vbojUXJfN6o");
    assert_eq!(albums[0]["artist"], "Mega Tracks Karaoke Band");
    assert_eq!(albums[0]["type"], "Single");
    assert_eq!(albums[0]["year"], "2014");
    assert!(albums[0]["thumbnail"]
        .as_str()
        .unwrap_or("")
        .contains("googleusercontent"));
    assert_eq!(albums[0]["thumbnails"].as_array().unwrap().len(), 5);
}

#[tokio::test]
async fn provider_config_defaults_use_public_endpoints() {
    let cfg = YtMusicConfig::default();
    assert_eq!(cfg.base_api, YTM_BASE_API.trim_end_matches('/'));
    assert_eq!(cfg.domain, "https://music.youtube.com");
    assert_eq!(cfg.language, "en");
    assert!(cfg.fetch_visitor_id);
}
