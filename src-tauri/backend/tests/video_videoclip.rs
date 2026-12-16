mod video_mocks;

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};
use video_mocks::*;

use openwave_backend::config::AppConfig;
use openwave_backend::contracts::{DatabaseService, VideoClipResolver};
use openwave_backend::state::AppState;
use openwave_backend::videoclip::{
    artista_principal, canales_repetidos, elegir_candidato, normalizar_titulo, puntuar_candidato,
    segundos, vistas, VideoclipResolver, ATV, OMV, VIGENCIA_SIN_CLIP,
};

fn video(id: &str, titulo: &str, artista: &str, duracion: Value, tipo: &str) -> Value {
    video_candidate(id, titulo, artista, duracion, tipo)
}

fn con_vistas(mut candidato: Value, vistas: &str) -> Value {
    candidato["views"] = json!(vistas);
    candidato
}

fn catalogo(nombres: &[&str]) -> HashSet<String> {
    nombres.iter().map(|n| n.to_string()).collect()
}

fn nuevo_estado(yt: Arc<MockYtMusic>, db: Arc<MockDb>) -> (tempfile::TempDir, AppState) {
    let dir = tempfile::tempdir().unwrap();
    let config = AppConfig::for_test_dir(dir.path().to_path_buf(), 8765);
    let state = AppState::builder(config)
        .with_ytmusic(yt)
        .with_database(db)
        .build()
        .unwrap();
    (dir, state)
}

fn resolver_rapido(state: &AppState) -> VideoclipResolver {
    VideoclipResolver::new(Arc::clone(&state.registry)).with_pausa_rebusca(Duration::ZERO)
}

#[test]
fn normalizar_titulo_duraciones_y_ayudas() {
    assert_eq!(
        normalizar_titulo("MAMI DÓNDESTÁS? (Official Video)"),
        "mami dondestas"
    );
    assert_eq!(normalizar_titulo(""), "");

    let t1 = json!("3:16");
    assert_eq!(segundos(Some(&t1)), Some(196));
    let t2 = json!("1:02:03");
    assert_eq!(segundos(Some(&t2)), Some(3723));
    let n = json!(196);
    assert_eq!(segundos(Some(&n)), Some(196));
    let vacio = json!("");
    assert_eq!(segundos(Some(&vacio)), None);
    let cero = json!(0);
    assert_eq!(segundos(Some(&cero)), None);

    assert_eq!(
        artista_principal("Bardero$, C.R.O, Homer el Mero Mero"),
        "Bardero$"
    );
    assert_eq!(artista_principal("  C.R.O  "), "C.R.O");
    assert_eq!(artista_principal("Bardero$"), "Bardero$");
    assert_eq!(artista_principal(""), "");

    for (valor_vistas, esperado) in [
        ("60M", Some(60_000_000)),
        ("2.2M", Some(2_200_000)),
        ("136K", Some(136_000)),
        ("381.809", Some(381_809)),
        ("37", Some(37)),
        ("", None),
        ("sin vistas", None),
    ] {
        assert_eq!(
            vistas(&json!({"views": valor_vistas})),
            esperado,
            "vistas={valor_vistas}"
        );
    }
    assert_eq!(vistas(&json!({})), None);

    let catalogo = canales_repetidos(&[
        video("a", "Surfeando la Ola", "MDBCrew", json!("3:38"), ""),
        video("b", "Otra de Bardero$", "MDBCrew", json!("3:00"), ""),
        video("c", "Otra más", "Gaan.", json!("3:00"), ""),
        json!("no es un dict"),
        json!({"videoId": "sin_canal"}),
    ]);
    assert_eq!(catalogo, catalogo_de(&["mdbcrew"]));
    assert!(canales_repetidos(&[]).is_empty());
    assert!(canales_repetidos(&[video("a", "T1", "MDBCrew", json!("3:00"), "")]).is_empty());
    assert_eq!(
        canales_repetidos(&[
            video("a", "T1", "MDBCrew", json!("3:00"), ""),
            video("b", "T2", "MDBCrew", json!("3:00"), ""),
        ]),
        catalogo_de(&["mdbcrew"])
    );
}

fn catalogo_de(nombres: &[&str]) -> HashSet<String> {
    catalogo(nombres)
}

#[test]
fn puntuacion_de_candidatos_como_en_python() {
    // Videoclip oficial puntúa alto.
    assert!(
        puntuar_candidato(
            "Mi Alma",
            "C.R.O",
            Some(196),
            &video(
                "ok",
                "C.R.O - Mi Alma (Official Video)",
                "C.R.O",
                json!("3:16"),
                OMV
            ),
            &HashSet::new()
        ) > 0.0
    );
    // Art track declarado y por canal - Topic se rechazan.
    assert!(
        puntuar_candidato(
            "Mi Alma",
            "C.R.O",
            Some(196),
            &video("atv", "Mi Alma", "C.R.O - Topic", json!("3:16"), ""),
            &HashSet::new()
        ) < 0.0
    );
    assert!(
        puntuar_candidato(
            "Mi Alma",
            "C.R.O",
            Some(196),
            &video("atv", "Mi Alma", "C.R.O", json!("3:16"), ATV),
            &HashSet::new()
        ) < 0.0
    );
    // Letra / cover se rechazan.
    assert!(
        puntuar_candidato(
            "Mi Alma",
            "C.R.O",
            Some(196),
            &video(
                "letra",
                "C.R.O - Mi Alma (Lyric Video)",
                "C.R.O",
                json!("3:16"),
                OMV
            ),
            &HashSet::new()
        ) < 0.0
    );
    assert!(
        puntuar_candidato(
            "Mi Alma",
            "C.R.O",
            Some(196),
            &video("cover", "Mi Alma (Cover)", "C.R.O", json!("3:16"), OMV),
            &HashSet::new()
        ) < 0.0
    );
    // Palabra de aviso dentro del título de la canción no cuenta.
    assert!(
        puntuar_candidato(
            "La Letra",
            "C.R.O",
            Some(196),
            &video(
                "ok",
                "C.R.O - La Letra (Video Oficial)",
                "C.R.O",
                json!("3:16"),
                OMV
            ),
            &HashSet::new()
        ) > 0.0
    );
    // Otro artista o otra canción se rechaza.
    assert!(
        puntuar_candidato(
            "Mi Alma",
            "C.R.O",
            Some(196),
            &video("otro", "Mi Alma", "Otro Artista", json!("3:16"), OMV),
            &HashSet::new()
        ) < 0.0
    );
    assert!(
        puntuar_candidato(
            "Mi Alma",
            "C.R.O",
            Some(196),
            &video("otra", "Otra Canción", "C.R.O", json!("3:16"), OMV),
            &HashSet::new()
        ) < 0.0
    );
    // Artista en el título con canal ajeno suma menos que en su canal.
    let con_canal = puntuar_candidato(
        "Mi Alma",
        "C.R.O",
        Some(196),
        &video("a", "C.R.O - Mi Alma", "C.R.O", json!("3:16"), OMV),
        &HashSet::new(),
    );
    let sin_canal = puntuar_candidato(
        "Mi Alma",
        "C.R.O",
        Some(196),
        &video("b", "C.R.O - Mi Alma", "Sello Musical", json!("3:16"), OMV),
        &HashSet::new(),
    );
    assert!(sin_canal > 0.0 && sin_canal < con_canal);

    // Canal ajeno sin artista en el título se rechaza.
    assert!(
        puntuar_candidato(
            "Aquella Noche",
            "Bardero$",
            Some(191),
            &video(
                "fan",
                "Aquella Noche",
                "Daniela Lipa",
                json!("3:11"),
                "MUSIC_VIDEO_TYPE_UGC"
            ),
            &HashSet::new()
        ) < 0.0
    );
    // Canal ajeno con artista en el título y sin OMV también se rechaza.
    assert!(
        puntuar_candidato(
            "Behind Me",
            "C.R.O & Fazzini",
            Some(299),
            &video(
                "sello",
                "C.R.O & Fazzini - Behind Me (OfficialVideo)",
                "mdbcrew",
                json!("5:00"),
                "MUSIC_VIDEO_TYPE_UGC"
            ),
            &HashSet::new()
        ) < 0.0
    );
    // Canal del catálogo con vistas se acepta.
    let crew = con_vistas(
        video(
            "crew",
            "C.R.O & Fazzini - Behind Me (OfficialVideo)",
            "MDBCrew",
            json!("5:00"),
            "MUSIC_VIDEO_TYPE_UGC",
        ),
        "60M",
    );
    assert!(
        puntuar_candidato(
            "Behind Me",
            "C.R.O & Fazzini",
            Some(299),
            &crew,
            &catalogo(&["mdbcrew"])
        ) > 0.0
    );
    // Canal del catálogo sin vistas se rechaza.
    assert!(
        puntuar_candidato(
            "Behind Me",
            "C.R.O & Fazzini",
            Some(299),
            &crew,
            &HashSet::new()
        ) < 0.0
    );
    // Video Lyric del canal del catálogo con 47M se acepta.
    let lyric_crew = con_vistas(
        video(
            "crew",
            "2. AQUELLA NOCHE - BARDERO$ (Video Lyric)",
            "MDBCrew",
            json!("3:10"),
            "MUSIC_VIDEO_TYPE_UGC",
        ),
        "47M",
    );
    assert!(
        puntuar_candidato(
            "Aquella Noche",
            "Bardero$",
            Some(191),
            &lyric_crew,
            &catalogo(&["mdbcrew"])
        ) > 0.0
    );
    // Letra ajena con millones de vistas se rechaza.
    let letra_ajena = con_vistas(
        video(
            "letra",
            "bardero$ - bandida [letra]",
            "爱 offering",
            json!("3:44"),
            "MUSIC_VIDEO_TYPE_UGC",
        ),
        "18M",
    );
    assert!(
        puntuar_candidato(
            "Bandida",
            "Bardero$",
            Some(224),
            &letra_ajena,
            &catalogo(&["mdbcrew"])
        ) < 0.0
    );
    // Video Lyric del catálogo con vistas bajas se rechaza.
    let lyric_bajas = con_vistas(
        video(
            "lyric",
            "2. AQUELLA NOCHE - BARDERO$ (Video Lyric)",
            "MDBCrew",
            json!("3:10"),
            "MUSIC_VIDEO_TYPE_UGC",
        ),
        "136K",
    );
    assert!(
        puntuar_candidato(
            "Aquella Noche",
            "Bardero$",
            Some(191),
            &lyric_bajas,
            &catalogo(&["mdbcrew"])
        ) < 0.0
    );
    // Canal del catálogo con otro artista en el título se rechaza.
    let otro_titulo = con_vistas(
        video(
            "otros",
            "AQUELLA NOCHE - LOS LOBOS (Video Lyric)",
            "MDBCrew",
            json!("3:10"),
            "MUSIC_VIDEO_TYPE_UGC",
        ),
        "47M",
    );
    assert!(
        puntuar_candidato(
            "Aquella Noche",
            "Bardero$",
            Some(191),
            &otro_titulo,
            &catalogo(&["mdbcrew"])
        ) < 0.0
    );
    // Re-subida de letra sin OMV ni canal del artista se rechaza.
    assert!(
        puntuar_candidato(
            "Tu Recuerdo",
            "C.R.O",
            Some(149),
            &video(
                "letra_trampa",
                "TU RECUERDO - C.R.O",
                "Trap SAD",
                json!("2:28"),
                "MUSIC_VIDEO_TYPE_UGC"
            ),
            &HashSet::new()
        ) < 0.0
    );
    // Sin artista solo se confía en OMV.
    assert!(
        puntuar_candidato(
            "Mi Alma",
            "",
            Some(196),
            &video("omv", "Mi Alma", "Canal X", json!("3:16"), OMV),
            &HashSet::new()
        ) > 0.0
    );
    assert!(
        puntuar_candidato(
            "Mi Alma",
            "",
            Some(196),
            &video(
                "ugc",
                "Mi Alma",
                "Canal X",
                json!("3:16"),
                "MUSIC_VIDEO_TYPE_UGC"
            ),
            &HashSet::new()
        ) < 0.0
    );
    // Duración muy distinta se rechaza; +30 s se acepta; >2 min se rechaza.
    assert!(
        puntuar_candidato(
            "Mi Alma",
            "C.R.O",
            Some(196),
            &video("a", "Mi Alma", "C.R.O", json!("9:45"), OMV),
            &HashSet::new()
        ) < 0.0
    );
    assert!(
        puntuar_candidato(
            "After House",
            "C.R.O & Cazzu",
            Some(165),
            &video("clip", "After House", "C.R.O", json!("3:15"), OMV),
            &HashSet::new()
        ) > 0.0
    );
    assert!(
        puntuar_candidato(
            "Mi Alma",
            "C.R.O",
            Some(196),
            &video("otro", "Mi Alma", "C.R.O", json!("5:30"), OMV),
            &HashSet::new()
        ) < 0.0
    );
    // Duración casi igual puntúa más.
    let exacta = puntuar_candidato(
        "Mi Alma",
        "C.R.O",
        Some(196),
        &video("a", "Mi Alma", "C.R.O", json!("3:16"), OMV),
        &HashSet::new(),
    );
    let aproximado = puntuar_candidato(
        "Mi Alma",
        "C.R.O",
        Some(196),
        &video("b", "Mi Alma", "C.R.O", json!("3:20"), OMV),
        &HashSet::new(),
    );
    assert!(aproximado > 0.0 && aproximado < exacta);
    // Título corto con el artista como resto vale; con palabras de más no.
    assert!(
        puntuar_candidato(
            "MVP'",
            "C.R.O",
            Some(138),
            &video(
                "clip",
                "C.R.O - MVP' (Video Oficial)",
                "C.R.O",
                json!("2:19"),
                OMV
            ),
            &HashSet::new()
        ) > 0.0
    );
    assert!(
        puntuar_candidato(
            "Gas",
            "C.R.O",
            Some(146),
            &video(
                "deluxe",
                "05. C.R.O - 542 - GAS (Deluxe Edition)",
                "MDBCrew",
                json!("2:30"),
                OMV
            ),
            &HashSet::new()
        ) < 0.0
    );
}

#[test]
fn elegir_candidato_puntua_y_descarta() {
    let elegido = elegir_candidato(
        "Mi Alma",
        "C.R.O",
        Some(196),
        &[
            video("atv", "Mi Alma", "C.R.O - Topic", json!("3:16"), ATV),
            video(
                "clipe",
                "C.R.O - Mi Alma (Official Video)",
                "C.R.O",
                json!("3:16"),
                OMV,
            ),
        ],
    );
    assert_eq!(elegido.as_deref(), Some("clipe"));

    let elegido = elegir_candidato(
        "Mi Alma",
        "C.R.O",
        Some(196),
        &[
            video(
                "menos",
                "C.R.O - Mi Alma (Video Oficial)",
                "C.R.O",
                json!("3:16"),
                OMV,
            ),
            video("mas", "Mi Alma", "C.R.O", json!("3:16"), OMV),
        ],
    );
    assert_eq!(elegido.as_deref(), Some("mas"));

    assert_eq!(
        elegir_candidato(
            "Mi Alma",
            "C.R.O",
            Some(196),
            &[video(
                "live",
                "Mi Alma (En Directo)",
                "C.R.O",
                json!("3:16"),
                OMV
            )]
        ),
        None
    );
    assert_eq!(
        elegir_candidato(
            "Aquella Noche",
            "Bardero$",
            Some(200),
            &[
                video(
                    "letra",
                    "Bardero$ - Aquella Noche (Lyric)",
                    "Bardero$",
                    json!("3:20"),
                    OMV
                ),
                video(
                    "cover",
                    "Aquella Noche (Cover)",
                    "Bardero$",
                    json!("3:20"),
                    OMV
                ),
            ]
        ),
        None
    );
    assert_eq!(
        elegir_candidato(
            "Mi Alma",
            "C.R.O",
            Some(196),
            &[json!({"title": "Mi Alma"})]
        ),
        None
    );
}

#[tokio::test]
async fn resuelve_art_track_y_cachea_positivo() {
    let yt = Arc::new(
        MockYtMusic::new()
            .with_watch(watch_track("Mi Alma", "C.R.O", json!("3:16"), ATV))
            .with_searches(vec![vec![video(
                "clipe",
                "C.R.O - Mi Alma (Official Video)",
                "C.R.O",
                json!("3:16"),
                OMV,
            )]]),
    );
    let db = Arc::new(MockDb::new());
    let (_dir, state) = nuevo_estado(yt, Arc::clone(&db));
    let resolver = resolver_rapido(&state);
    assert_eq!(
        resolver.resolve_videoclip("of_atv_ok", true).await.unwrap(),
        Some("clipe".to_string())
    );
    let row = db.get_row("of_atv_ok").unwrap();
    assert_eq!(row.oficial_id.as_deref(), Some("clipe"));
    assert_eq!(row.desajuste, Some(0));
}

#[tokio::test]
async fn la_busqueda_va_con_el_primer_artista() {
    let yt = Arc::new(
        MockYtMusic::new()
            .with_watch(watch_track(
                "Historia sin Fin",
                "Bardero$, C.R.O, Homer el Mero Mero",
                json!("3:29"),
                ATV,
            ))
            .with_searches(vec![vec![video(
                "clipe",
                "C.R.O - Historia sin Fin",
                "C.R.O",
                json!("3:16"),
                OMV,
            )]]),
    );
    let db = Arc::new(MockDb::new());
    let (_dir, state) = nuevo_estado(Arc::clone(&yt), db);
    let resolver = resolver_rapido(&state);
    assert_eq!(
        resolver
            .resolve_videoclip("of_query_primer", true)
            .await
            .unwrap(),
        Some("clipe".to_string())
    );
    assert_eq!(yt.queries(), vec!["Historia sin Fin Bardero$"]);
    assert_eq!(yt.filters.lock().unwrap().as_slice(), &["videos"]);
}

#[tokio::test]
async fn canal_del_catalogo_y_segunda_busqueda() {
    let yt = Arc::new(
        MockYtMusic::new()
            .with_watch(watch_track(
                "Surfeando la Ola",
                "Bardero$, Frane",
                json!("3:38"),
                ATV,
            ))
            .with_searches(vec![vec![
                con_vistas(
                    video(
                        "letra",
                        "Bardero$ - Surfeando La Ola (Letra)",
                        "Gaan.",
                        json!("2:41"),
                        "MUSIC_VIDEO_TYPE_UGC",
                    ),
                    "136K",
                ),
                video(
                    "otra",
                    "Bardero$ - Blow (Prod. XRIZ)",
                    "MDBCrew",
                    json!("2:48"),
                    OMV,
                ),
                con_vistas(
                    video(
                        "crew",
                        "Bardero$ - Feat Frane  - Surfeando la Ola",
                        "MDBCrew",
                        json!("3:38"),
                        "MUSIC_VIDEO_TYPE_UGC",
                    ),
                    "2.2M",
                ),
            ]]),
    );
    let db = Arc::new(MockDb::new());
    let (_dir, state) = nuevo_estado(yt, db);
    let resolver = resolver_rapido(&state);
    assert_eq!(
        resolver.resolve_videoclip("of_crew", true).await.unwrap(),
        Some("crew".to_string())
    );

    // La segunda pasada recupera el clip cuando la primera no encuentra nada.
    let yt = Arc::new(
        MockYtMusic::new()
            .with_watch(watch_track(
                "Surfeando la Ola",
                "Bardero$, Frane",
                json!("3:38"),
                ATV,
            ))
            .with_searches(vec![
                vec![con_vistas(
                    video(
                        "letra",
                        "Bardero$ - Surfeando La Ola (Letra)",
                        "Gaan.",
                        json!("2:41"),
                        "MUSIC_VIDEO_TYPE_UGC",
                    ),
                    "136K",
                )],
                vec![
                    video(
                        "otra",
                        "Bardero$ - Blow (Prod. XRIZ)",
                        "MDBCrew",
                        json!("2:48"),
                        OMV,
                    ),
                    con_vistas(
                        video(
                            "crew",
                            "Bardero$ - Feat Frane  - Surfeando la Ola",
                            "MDBCrew",
                            json!("3:38"),
                            "MUSIC_VIDEO_TYPE_UGC",
                        ),
                        "2.2M",
                    ),
                ],
            ]),
    );
    let db = Arc::new(MockDb::new());
    let (_dir, state) = nuevo_estado(Arc::clone(&yt), db);
    let resolver = resolver_rapido(&state);
    assert_eq!(
        resolver
            .resolve_videoclip("of_rebusca", true)
            .await
            .unwrap(),
        Some("crew".to_string())
    );
    assert_eq!(
        yt.queries(),
        vec!["Surfeando la Ola Bardero$", "Surfeando la Ola Bardero$"]
    );
}

#[tokio::test]
async fn busqueda_vacia_y_sin_candidato_en_dos_pasadas() {
    // Búsqueda vacía tiene segunda oportunidad y no se cachea si falla.
    let yt = Arc::new(
        MockYtMusic::new()
            .with_watch(watch_track("Mi Alma", "C.R.O", json!("3:16"), ATV))
            .with_searches(vec![
                vec![],
                vec![video(
                    "clipe",
                    "C.R.O - Mi Alma",
                    "C.R.O",
                    json!("3:16"),
                    OMV,
                )],
            ]),
    );
    let db = Arc::new(MockDb::new());
    let (_dir, state) = nuevo_estado(yt, Arc::clone(&db));
    let resolver = resolver_rapido(&state);
    assert_eq!(
        resolver
            .resolve_videoclip("of_rebusca_vacia", true)
            .await
            .unwrap(),
        Some("clipe".to_string())
    );

    let letra = con_vistas(
        video(
            "letra",
            "C.R.O - Mi Alma (Letra)",
            "LetrasRandom",
            json!("3:16"),
            "MUSIC_VIDEO_TYPE_UGC",
        ),
        "18M",
    );
    let yt = Arc::new(
        MockYtMusic::new()
            .with_watch(watch_track("Mi Alma", "C.R.O", json!("3:16"), ATV))
            .with_searches(vec![vec![letra.clone()], vec![letra]]),
    );
    let db = Arc::new(MockDb::new());
    let (_dir, state) = nuevo_estado(Arc::clone(&yt), Arc::clone(&db));
    let resolver = resolver_rapido(&state);
    assert_eq!(
        resolver
            .resolve_videoclip("of_dos_vacias", true)
            .await
            .unwrap(),
        None
    );
    assert_eq!(yt.queries().len(), 2);
    let row = db.get_row("of_dos_vacias").unwrap();
    assert!(row.oficial_id.is_none());
    assert_eq!(
        db.get_videoclip_oficial("of_dos_vacias", Some(VIGENCIA_SIN_CLIP))
            .await
            .unwrap(),
        (true, None)
    );
}

#[tokio::test]
async fn sin_duracion_plan_b_cache_y_errores() {
    // OMV sin duración no se descarta.
    let yt = Arc::new(
        MockYtMusic::new()
            .with_watch(watch_track("Tu Recuerdo", "C.R.O", json!("2:29"), ATV))
            .with_searches(vec![vec![video(
                "35wouAYd1MU",
                "C.R.O - Tu Recuerdo [ Shot by Ballve ]",
                "C.R.O",
                Value::Null,
                OMV,
            )]]),
    );
    let db = Arc::new(MockDb::new());
    let (_dir, state) = nuevo_estado(yt, Arc::clone(&db));
    let resolver = resolver_rapido(&state);
    assert_eq!(
        resolver
            .resolve_videoclip("tu_recuerdo", true)
            .await
            .unwrap(),
        Some("35wouAYd1MU".to_string())
    );
    assert_eq!(db.get_row("tu_recuerdo").unwrap().desajuste, None);

    // Art track sin videoclip devuelve None cacheado.
    let yt = Arc::new(
        MockYtMusic::new()
            .with_watch(watch_track("Aquella Noche", "Bardero$", json!("3:20"), ATV))
            .with_searches(vec![vec![video(
                "l",
                "Bardero$ - Aquella Noche (Lyric)",
                "Bardero$",
                json!("3:20"),
                OMV,
            )]]),
    );
    let db = Arc::new(MockDb::new());
    let (_dir, state) = nuevo_estado(yt, Arc::clone(&db));
    let resolver = resolver_rapido(&state);
    assert_eq!(
        resolver.resolve_videoclip("of_atv_no", true).await.unwrap(),
        None
    );
    assert_eq!(
        db.get_videoclip_oficial("of_atv_no", Some(VIGENCIA_SIN_CLIP))
            .await
            .unwrap(),
        (true, None)
    );

    // «No tiene» reciente no repite la búsqueda.
    let yt = Arc::new(MockYtMusic::new().fail_all());
    let db = Arc::new(MockDb::new());
    db.seed_clip("of_negativa_nueva", None, None, None);
    let (_dir, state) = nuevo_estado(Arc::clone(&yt), db);
    let resolver = resolver_rapido(&state);
    assert_eq!(
        resolver
            .resolve_videoclip("of_negativa_nueva", true)
            .await
            .unwrap(),
        None
    );
    assert!(yt.search_calls.load(std::sync::atomic::Ordering::SeqCst) == 0);

    // «No tiene» caducado se vuelve a buscar.
    let yt = Arc::new(
        MockYtMusic::new()
            .with_watch(watch_track("Mi Alma", "C.R.O", json!("3:16"), ATV))
            .with_searches(vec![vec![video(
                "clipe",
                "C.R.O - Mi Alma",
                "C.R.O",
                json!("3:16"),
                OMV,
            )]]),
    );
    let db = Arc::new(MockDb::new());
    db.seed_clip("of_negativa_vieja", None, Some(13), None);
    db.age_clip(
        "of_negativa_vieja",
        VIGENCIA_SIN_CLIP + Duration::from_secs(60),
    );
    let (_dir, state) = nuevo_estado(yt, Arc::clone(&db));
    let resolver = resolver_rapido(&state);
    assert_eq!(
        resolver
            .resolve_videoclip("of_negativa_vieja", true)
            .await
            .unwrap(),
        Some("clipe".to_string())
    );
    assert_eq!(
        db.get_row("of_negativa_vieja")
            .unwrap()
            .oficial_id
            .as_deref(),
        Some("clipe")
    );

    // Búsqueda vacía no se cachea: cada apertura consulta con su 2.ª oportunidad.
    let yt = Arc::new(MockYtMusic::new().with_watch(watch_track(
        "Aquella Noche",
        "Bardero$",
        json!("3:20"),
        ATV,
    )));
    let db = Arc::new(MockDb::new());
    let (_dir, state) = nuevo_estado(Arc::clone(&yt), Arc::clone(&db));
    let resolver = resolver_rapido(&state);
    assert_eq!(
        resolver.resolve_videoclip("of_vacia", true).await.unwrap(),
        None
    );
    assert_eq!(
        resolver.resolve_videoclip("of_vacia", true).await.unwrap(),
        None
    );
    assert_eq!(yt.search_calls.load(std::sync::atomic::Ordering::SeqCst), 4);
    assert_eq!(db.get_row("of_vacia").map(|r| r.oficial_id), None);
}

#[tokio::test]
async fn omv_sin_metadatos_plan_b_y_error_no_cachean() {
    // OMV usa el propio vídeo sin buscar.
    let yt = Arc::new(MockYtMusic::new().with_watch(watch_track(
        "Mi Alma",
        "C.R.O",
        json!("3:16"),
        OMV,
    )));
    let db = Arc::new(MockDb::new());
    let (_dir, state) = nuevo_estado(Arc::clone(&yt), Arc::clone(&db));
    let resolver = resolver_rapido(&state);
    assert_eq!(
        resolver.resolve_videoclip("of_omv", true).await.unwrap(),
        Some("of_omv".to_string())
    );
    assert_eq!(yt.search_calls.load(std::sync::atomic::Ordering::SeqCst), 0);

    // Sin metadatos usa el vídeo de la canción y no cachea.
    let yt = Arc::new(MockYtMusic::new().fail_all());
    let db = Arc::new(MockDb::new());
    let (_dir, state) = nuevo_estado(Arc::clone(&yt), Arc::clone(&db));
    let resolver = resolver_rapido(&state);
    assert_eq!(
        resolver
            .resolve_videoclip("of_sin_meta", true)
            .await
            .unwrap(),
        Some("of_sin_meta".to_string())
    );
    assert_eq!(
        db.get_videoclip_oficial("of_sin_meta", None).await.unwrap(),
        (false, None)
    );

    // Error de búsqueda devuelve el propio id y no cachea.
    let yt = Arc::new(
        MockYtMusic::new()
            .with_watch(watch_track("Mi Alma", "C.R.O", json!("3:16"), ATV))
            .with_search_error("red caída"),
    );
    let db = Arc::new(MockDb::new());
    let (_dir, state) = nuevo_estado(yt, Arc::clone(&db));
    let resolver = resolver_rapido(&state);
    assert_eq!(
        resolver
            .resolve_videoclip("of_busqueda_falla", true)
            .await
            .unwrap(),
        Some("of_busqueda_falla".to_string())
    );
    assert_eq!(
        db.get_videoclip_oficial("of_busqueda_falla", None)
            .await
            .unwrap(),
        (false, None)
    );

    // Plan B: get_song cuando falla watch_playlist.
    let song = json!({
        "videoDetails": {
            "title": "Mi Alma",
            "author": "C.R.O",
            "lengthSeconds": "196"
        }
    });
    let yt = Arc::new(
        MockYtMusic::new()
            .with_song(song)
            .with_search_results(vec![video(
                "clipe2",
                "C.R.O - Mi Alma",
                "C.R.O",
                json!("3:16"),
                OMV,
            )]),
    );
    let db = Arc::new(MockDb::new());
    let (_dir, state) = nuevo_estado(yt, db);
    let resolver = resolver_rapido(&state);
    assert_eq!(
        resolver.resolve_videoclip("of_plan_b", true).await.unwrap(),
        Some("clipe2".to_string())
    );
}

#[tokio::test]
async fn tipo_desconocido_plan_b() {
    let song = json!({
        "videoDetails": {
            "title": "Aquella Noche",
            "author": "Bardero$",
            "lengthSeconds": "190"
        }
    });
    let yt = Arc::new(
        MockYtMusic::new()
            .with_song(song.clone())
            .with_search_results(vec![video(
                "letra",
                "Bardero$ - Aquella Noche (Lyric)",
                "Bardero$",
                json!("3:10"),
                OMV,
            )]),
    );
    let db = Arc::new(MockDb::new());
    let (_dir, state) = nuevo_estado(yt, Arc::clone(&db));
    let resolver = resolver_rapido(&state);
    assert_eq!(
        resolver
            .resolve_videoclip("of_sin_tipo", true)
            .await
            .unwrap(),
        None
    );
    assert!(db.get_row("of_sin_tipo").unwrap().oficial_id.is_none());

    let song_mi_alma = json!({
        "videoDetails": {
            "title": "Mi Alma",
            "author": "C.R.O",
            "lengthSeconds": "196"
        }
    });
    let yt = Arc::new(
        MockYtMusic::new()
            .with_song(song_mi_alma)
            .with_search_results(vec![video(
                "clipe3",
                "C.R.O - Mi Alma",
                "C.R.O",
                json!("3:16"),
                OMV,
            )]),
    );
    let db = Arc::new(MockDb::new());
    let (_dir, state) = nuevo_estado(yt, db);
    let resolver = resolver_rapido(&state);
    assert_eq!(
        resolver
            .resolve_videoclip("of_plan_b_ok", true)
            .await
            .unwrap(),
        Some("clipe3".to_string())
    );
}
