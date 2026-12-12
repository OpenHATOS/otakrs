use crate::map::Tile;
use iced::widget::image::Handle;
use otak_cot::Feature;
use otak_pins::{FEATURES, Record};
use reqwest::{Client, RequestBuilder};
use std::{
    env,
    path::{Path, PathBuf},
    time::Duration,
};

type Error = Box<dyn std::error::Error + Send + Sync>;

pub struct Network {
    http: Client,
    endpoint: String,
    token: Option<String>,
    cache: PathBuf,
    pub cache_only: bool,
}

impl Network {
    pub fn new() -> Result<Self, Error> {
        let api = env::var("OTAK_API")
            .unwrap_or_else(|_| format!("http://{}", otak_pins::DEFAULT_ADDRESS));
        let endpoint = format!("{}{FEATURES}", api.trim_end_matches('/'));
        let url = reqwest::Url::parse(&endpoint)?;
        if !matches!(url.scheme(), "http" | "https") || url.host().is_none() {
            return Err("OTAK_API requires an HTTP or HTTPS origin".into());
        }
        let http = Client::builder()
            .user_agent(concat!(
                "otak-map/",
                env!("CARGO_PKG_VERSION"),
                " (+",
                env!("CARGO_PKG_REPOSITORY"),
                ")"
            ))
            .timeout(Duration::from_secs(10))
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        let cache = env::var_os("OTAK_OSM_CACHE")
            .map(PathBuf::from)
            .or_else(|| dirs::cache_dir().map(|dir| dir.join("otak-map/osm")))
            .ok_or("No OS cache directory")?;
        std::fs::create_dir_all(&cache)?;
        Ok(Self {
            http,
            endpoint,
            token: otak_pins::token()?,
            cache,
            cache_only: env::var_os("OTAK_OSM_CACHE_ONLY").is_some_and(|value| value == "1"),
        })
    }

    fn api(&self, request: RequestBuilder) -> RequestBuilder {
        let request = request.timeout(Duration::from_secs(3));
        if let Some(token) = &self.token {
            request.bearer_auth(token)
        } else {
            request
        }
    }

    pub async fn publish(&self, xml: String) -> Result<(), Error> {
        let response = self
            .api(self.http.post(&self.endpoint))
            .header("content-type", "application/xml")
            .body(xml)
            .send()
            .await?
            .error_for_status()?;
        if !response.status().is_success() {
            return Err("Unexpected map server response".into());
        }
        Ok(())
    }

    pub async fn read(&self, after: i64) -> Result<Vec<(i64, Feature)>, Error> {
        let records: Vec<Record> = self
            .api(self.http.get(&self.endpoint))
            .query(&[("after", after)])
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        records
            .into_iter()
            .map(|record| {
                let feature =
                    Feature::from_xml(&record.xml).ok_or("Invalid CoT map event from API")?;
                Ok((record.id, feature))
            })
            .collect()
    }

    pub async fn tile(&self, key: Tile, refresh: bool) -> Result<TileImage, Error> {
        let Tile(z, x, y) = key;
        let file = self.cache.join(format!("{z}-{x}-{y}.png"));
        if !refresh {
            if let Some(tile) = cached(&file).await {
                return Ok(tile);
            }
        }
        if self.cache_only {
            return Err("Tile not cached".into());
        }
        let bytes = self
            .http
            .get(format!("https://tile.openstreetmap.org/{z}/{x}/{y}.png"))
            .send()
            .await?
            .error_for_status()?
            .bytes()
            .await?;
        let handle = decode(&bytes)?;
        // Another window may be reading this tile. Replace the file atomically.
        let directory = self.cache.clone();
        if let Err(error) = tokio::task::spawn_blocking(move || -> std::io::Result<()> {
            use std::io::Write;
            let mut tmp = tempfile::NamedTempFile::new_in(directory)?;
            tmp.write_all(&bytes)?;
            tmp.persist(file)?;
            Ok(())
        })
        .await?
        {
            eprintln!("Cannot cache tile: {error}");
        }
        Ok(TileImage {
            handle,
            stale: false,
        })
    }
}

#[derive(Clone, Debug)]
pub struct TileImage {
    pub handle: Handle,
    pub stale: bool,
}

async fn cached(file: &Path) -> Option<TileImage> {
    let modified = tokio::fs::metadata(file).await.ok()?.modified().ok()?;
    let handle = decode(&tokio::fs::read(file).await.ok()?).ok()?;
    let stale = modified.elapsed().unwrap_or_default() >= Duration::from_secs(7 * 86400);
    Some(TileImage { handle, stale })
}

fn decode(bytes: &[u8]) -> Result<Handle, Error> {
    let pixels = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)?.into_rgba8();
    if pixels.dimensions() != (256, 256) {
        return Err("Unexpected OSM tile dimensions".into());
    }
    Ok(Handle::from_rgba(
        pixels.width(),
        pixels.height(),
        pixels.into_raw(),
    ))
}
