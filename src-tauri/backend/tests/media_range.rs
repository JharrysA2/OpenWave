mod media_support;

use axum::http::{header, StatusCode};
use http_body_util::BodyExt;
use openwave_backend::range::{parse_range, range_file_response, RangeParse};

#[test]
fn parse_range_cubre_todos_los_casos_del_contrato() {
    assert_eq!(parse_range(None, 1000), RangeParse::None);
    assert_eq!(parse_range(Some(""), 1000), RangeParse::None);
    assert_eq!(parse_range(Some("items=0-5"), 1000), RangeParse::None);
    assert_eq!(parse_range(Some("bytes=0-1,5-9"), 1000), RangeParse::None);
    assert_eq!(
        parse_range(Some("bytes=0-"), 1000),
        RangeParse::Range { start: 0, end: 999 }
    );
    assert_eq!(
        parse_range(Some("bytes=500-"), 1000),
        RangeParse::Range {
            start: 500,
            end: 999
        }
    );
    assert_eq!(
        parse_range(Some("bytes=100-199"), 1000),
        RangeParse::Range {
            start: 100,
            end: 199
        }
    );
    assert_eq!(
        parse_range(Some("bytes=0-0"), 1000),
        RangeParse::Range { start: 0, end: 0 }
    );
    assert_eq!(
        parse_range(Some("bytes=900-99999"), 1000),
        RangeParse::Range {
            start: 900,
            end: 999
        }
    );
    assert_eq!(
        parse_range(Some("bytes=-50"), 1000),
        RangeParse::Range {
            start: 950,
            end: 999
        }
    );
    assert_eq!(parse_range(Some("bytes=1000-"), 1000), RangeParse::Invalid);
    assert_eq!(
        parse_range(Some("bytes=5000-6000"), 1000),
        RangeParse::Invalid
    );
    assert_eq!(
        parse_range(Some("bytes=500-100"), 1000),
        RangeParse::Invalid
    );
    assert_eq!(
        parse_range(Some("bytes=abc-def"), 1000),
        RangeParse::Invalid
    );
    assert_eq!(parse_range(Some("bytes=-0"), 1000), RangeParse::Invalid);
    assert_eq!(parse_range(Some("bytes=0-"), 0), RangeParse::Invalid);
    assert_eq!(parse_range(Some("bytes=-10"), 0), RangeParse::Invalid);
}

async fn body_bytes(resp: axum::response::Response) -> bytes::Bytes {
    resp.into_body().collect().await.unwrap().to_bytes()
}

#[tokio::test]
async fn range_file_response_200_206_416_y_404() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("audio.mp3");
    std::fs::write(&path, b"0123456789").unwrap();

    let resp = range_file_response(&path, "audio/mpeg", None)
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(resp.headers()[header::CONTENT_TYPE], "audio/mpeg");
    assert_eq!(resp.headers()[header::ACCEPT_RANGES], "bytes");
    assert_eq!(resp.headers()[header::CONTENT_LENGTH], "10");
    assert!(resp.headers().get(header::CONTENT_RANGE).is_none());
    assert_eq!(body_bytes(resp).await, &b"0123456789"[..]);

    let resp = range_file_response(&path, "audio/mpeg", Some("bytes=2-5"))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(resp.headers()[header::CONTENT_RANGE], "bytes 2-5/10");
    assert_eq!(resp.headers()[header::CONTENT_LENGTH], "4");
    assert_eq!(resp.headers()[header::ACCEPT_RANGES], "bytes");
    assert_eq!(body_bytes(resp).await, &b"2345"[..]);

    let resp = range_file_response(&path, "audio/mpeg", Some("bytes=-3"))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(resp.headers()[header::CONTENT_RANGE], "bytes 7-9/10");
    assert_eq!(body_bytes(resp).await, &b"789"[..]);

    let resp = range_file_response(&path, "audio/mpeg", Some("bytes=999-"))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::RANGE_NOT_SATISFIABLE);
    assert_eq!(resp.headers()[header::CONTENT_RANGE], "bytes */10");
    assert_eq!(resp.headers()[header::ACCEPT_RANGES], "bytes");
    assert!(body_bytes(resp).await.is_empty());

    let missing = dir.path().join("noexiste.mp3");
    let err = range_file_response(&missing, "audio/mpeg", None)
        .await
        .unwrap_err();
    assert_eq!(err.status, StatusCode::NOT_FOUND);
    assert!(err.detail.contains("Archivo no encontrado"));
}

#[tokio::test]
async fn range_file_response_vacio() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("vacio.mp3");
    std::fs::write(&path, b"").unwrap();
    let resp = range_file_response(&path, "audio/mpeg", None)
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(resp.headers()[header::CONTENT_LENGTH], "0");
    assert!(body_bytes(resp).await.is_empty());

    let resp = range_file_response(&path, "audio/mpeg", Some("bytes=0-"))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::RANGE_NOT_SATISFIABLE);
    assert_eq!(resp.headers()[header::CONTENT_RANGE], "bytes */0");
}
