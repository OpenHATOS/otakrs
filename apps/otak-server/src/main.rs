use std::{env, net::SocketAddr, sync::Arc};

use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Query, Request, State},
    http::{StatusCode, header},
    middleware::{self, Next},
    response::Response,
    routing::get,
};
use otak_cot::{Feature, Pin};
use otak_pins::{FEATURES, PAGE_SIZE, PATH, Record};
use redb::{Database, ReadableDatabase, ReadableTable, TableDefinition};
use subtle::ConstantTimeEq;

type Error = Box<dyn std::error::Error + Send + Sync>;
const EVENTS: TableDefinition<i64, &str> = TableDefinition::new("events");
const IDS: TableDefinition<u128, i64> = TableDefinition::new("ids");

#[derive(Clone)]
struct Archive {
    db: Arc<Database>,
    pins_only: bool,
}

impl Archive {
    fn open(path: impl AsRef<std::path::Path>) -> Result<Self, Error> {
        let db = Database::create(path)?;
        let init = db.begin_write()?;
        init.open_table(EVENTS)?;
        init.open_table(IDS)?;
        init.commit()?;
        Ok(Self {
            db: Arc::new(db),
            pins_only: false,
        })
    }

    async fn run<T: Send + 'static>(
        self,
        op: impl FnOnce(&Database) -> Result<T, Error> + Send + 'static,
    ) -> Result<T, StatusCode> {
        tokio::task::spawn_blocking(move || {
            op(&self.db).map_err(|error| {
                eprintln!("Map archive: {error}");
                StatusCode::INTERNAL_SERVER_ERROR
            })
        })
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    }
}

async fn publish(
    State(db): State<Archive>,
    headers: axum::http::HeaderMap,
    xml: String,
) -> Result<StatusCode, StatusCode> {
    let mime = headers
        .get(header::CONTENT_TYPE)
        .and_then(|h| h.to_str().ok())
        .and_then(|v| v.split(';').next());
    if mime != Some("application/xml") {
        return Err(StatusCode::UNSUPPORTED_MEDIA_TYPE);
    }
    let feature = Feature::from_xml(&xml).ok_or(StatusCode::BAD_REQUEST)?;
    if db.pins_only && !matches!(feature, Feature::Pin(_)) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let uid = feature.anchor().uid.as_u128();
    db.run(move |db| {
        let tx = db.begin_write()?;
        {
            let mut ids = tx.open_table(IDS)?;
            let mut events = tx.open_table(EVENTS)?;
            if let Some(id) = ids.get(uid)? {
                let same = events
                    .get(id.value())?
                    .is_some_and(|stored| stored.value() == xml);
                return Ok(if same {
                    StatusCode::NO_CONTENT
                } else {
                    StatusCode::CONFLICT
                });
            }
            let next = events.last()?.map_or(1, |(id, _)| id.value() + 1);
            events.insert(next, xml.as_str())?;
            ids.insert(uid, next)?;
        }
        tx.commit()?;
        Ok(StatusCode::CREATED)
    })
    .await
}

async fn list(
    State(db): State<Archive>,
    Query(query): Query<std::collections::HashMap<String, i64>>,
) -> Result<Json<Vec<Record>>, StatusCode> {
    let after = query.get("after").copied().unwrap_or_default();
    if after < 0 {
        return Err(StatusCode::BAD_REQUEST);
    }
    let pins_only = db.pins_only;
    db.run(move |db| {
        use std::ops::Bound::{Excluded, Unbounded};
        let events = db.begin_read()?.open_table(EVENTS)?;
        let mut page = Vec::new();
        for entry in events.range((Excluded(after), Unbounded))? {
            let (id, xml) = entry?;
            if pins_only && Pin::from_xml(xml.value()).is_none() {
                continue;
            }
            page.push(Record {
                id: id.value(),
                xml: xml.value().to_owned(),
            });
            if page.len() == PAGE_SIZE {
                break;
            }
        }
        Ok(Json(page))
    })
    .await
}

async fn authenticate(
    State(expected): State<Arc<str>>,
    request: Request,
    next: Next,
) -> Result<Response, StatusCode> {
    let supplied = request
        .headers()
        .get(header::AUTHORIZATION)
        .ok_or(StatusCode::UNAUTHORIZED)?;
    if !bool::from(expected.as_bytes().ct_eq(supplied.as_bytes())) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    Ok(next.run(request).await)
}

#[tokio::main]
async fn main() -> Result<(), Error> {
    let address: SocketAddr = env::var("OTAK_BIND")
        .unwrap_or_else(|_| otak_pins::DEFAULT_ADDRESS.into())
        .parse()?;
    let token = otak_pins::token()?;
    if token.is_none() && !address.ip().is_loopback() {
        return Err(
            "Set OTAK_TOKEN_FILE to listen outside loopback. Use a private network or TLS proxy."
                .into(),
        );
    }
    let db = Archive::open(env::var_os("OTAK_DB").unwrap_or_else(|| "otak-pins.redb".into()))?;
    let pins = Archive {
        db: db.db.clone(),
        pins_only: true,
    };
    let mut app = Router::new()
        .route(PATH, get(list).post(publish).with_state(pins))
        .route(FEATURES, get(list).post(publish).with_state(db))
        .layer(DefaultBodyLimit::max(Pin::MAX_BYTES));
    if let Some(token) = token {
        let expected: Arc<str> = format!("Bearer {token}").into();
        app = app.layer(middleware::from_fn_with_state(expected, authenticate));
    }
    let listener = tokio::net::TcpListener::bind(address).await?;
    println!("Listening on http://{}{FEATURES}", listener.local_addr()?);
    axum::serve(listener, app).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn legacy_feed_never_leaks_drawings_or_loses_later_pins() {
        let dir = tempfile::tempdir().unwrap();
        let archive = Archive::open(dir.path().join("map.redb")).unwrap();
        let pins = Archive {
            db: archive.db.clone(),
            pins_only: true,
        };
        let headers = [(header::CONTENT_TYPE, "application/xml".parse().unwrap())]
            .into_iter()
            .collect::<axum::http::HeaderMap>();
        // Synthetic two-vertex CoT drawing and a spot point.
        let line = r#"<event version="2.0" uid="00000000-0000-0000-0000-000000000001" type="u-d-f" time="2026-01-01T00:00:00Z" start="2026-01-01T00:00:00Z" stale="2027-01-01T00:00:00Z" how="h-e"><point lat="1" lon="2"/><detail><link point="1,2"/><link point="3,4"/></detail></event>"#;
        let pin = line
            .replace("u-d-f", "b-m-p-s-p-i")
            .replace("000001\"", "000002\"")
            .replace(r#"<link point="1,2"/><link point="3,4"/>"#, "");
        assert_eq!(
            publish(State(pins.clone()), headers.clone(), line.into()).await,
            Err(StatusCode::BAD_REQUEST)
        );
        assert_eq!(
            publish(State(archive.clone()), headers.clone(), line.into()).await,
            Ok(StatusCode::CREATED)
        );
        assert_eq!(
            publish(State(pins.clone()), headers, pin.clone()).await,
            Ok(StatusCode::CREATED)
        );
        let Json(legacy) = list(State(pins), Query(std::collections::HashMap::new()))
            .await
            .unwrap();
        assert_eq!(legacy.len(), 1);
        assert_eq!(legacy[0].xml, pin);
        let Json(all) = list(State(archive), Query(std::collections::HashMap::new()))
            .await
            .unwrap();
        assert_eq!(all[0].xml, line);
        assert_eq!(all[1].id, legacy[0].id);
    }

    #[tokio::test]
    async fn reopens_without_duplicates_and_resumes_after_cursor() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pins.redb");
        let db = Archive::open(&path).unwrap();
        let headers = [(header::CONTENT_TYPE, "application/xml".parse().unwrap())]
            .into_iter()
            .collect::<axum::http::HeaderMap>();
        // Synthetic CoT points, no captured user locations.
        let event = |id, lat| {
            format!(
                r#"<event version="2.0" uid="00000000-0000-0000-0000-00000000000{id}" type="b-m-p-s-p-i" time="2026-01-01T00:00:00Z" start="2026-01-01T00:00:00Z" stale="2027-01-01T00:00:00Z" how="h-e"><point lat="{lat}" lon="-1"/></event>"#
            )
        };
        for (id, lat, status) in [
            (1, 2, StatusCode::CREATED),
            (1, 2, StatusCode::NO_CONTENT),
            (1, 3, StatusCode::CONFLICT),
            (2, 3, StatusCode::CREATED),
        ] {
            assert_eq!(
                publish(State(db.clone()), headers.clone(), event(id, lat)).await,
                Ok(status)
            );
        }
        drop(db);
        let db = Archive::open(path).unwrap();
        let Json(all) = list(State(db.clone()), Query(std::collections::HashMap::new()))
            .await
            .unwrap();
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].xml, event(1, 2));
        let Json(rest) = list(State(db), Query([("after".to_owned(), all[0].id)].into()))
            .await
            .unwrap();
        assert_eq!(rest.len(), 1);
        assert_eq!(rest[0].xml, event(2, 3));
    }
}
