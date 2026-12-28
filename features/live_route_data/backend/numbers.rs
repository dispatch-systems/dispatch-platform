//! A single immutable archive per server. Only the zoom-16 labels are public.
//! Zoom-15 points also require the Address data switch.
use axum::{
    body::Bytes,
    extract::Request,
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use dispatch_core::foundation::{
    config::{Config, Site},
    crypto,
};
use dispatch_core::{Error, Result, db::HOUSE_NUMBERS, server::http::input::Reply};
use pmtiles::{
    AsyncPmTilesReader, Compression, FileBackend, MokaCache, PmTilesReader, TileCoord, TileType,
};
use std::sync::OnceLock;
use tokio::sync::{OnceCell, Semaphore};

pub(crate) const PATH: &str = "/map-tiles/house-numbers/{version}/{z}/{x}/{tile}";
const ZOOM: u8 = 16;
const ADDRESSES: u8 = 15;
static READS: Semaphore = Semaphore::const_new(32);
const SAMPLE: &[u8] = include_bytes!("numbers.pmtiles");

// Only the version published by this installation can be read. A refresh installs a new
// immutable file and changes the setting at restart. Never open a request-supplied path.
pub(crate) fn version(config: &Config) -> Option<String> {
    if config.fixture {
        static VERSION: OnceLock<String> = OnceLock::new();
        return Some(
            VERSION
                .get_or_init(|| crypto::sha(SAMPLE)[..16].to_owned())
                .clone(),
        );
    }
    config
        .setting("HOUSE_NUMBERS_VERSION")
        .filter(|v| v.len() == 16 && v.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn index(part: &str) -> Option<u32> {
    let n = part.parse::<u32>().ok()?;
    (n.to_string() == part).then_some(n)
}

fn coordinate(path: &str, version: &str) -> Option<TileCoord> {
    let mut parts = path.strip_prefix("/map-tiles/house-numbers/")?.split('/');
    if parts.next()? != version || parts.next()? != "16" {
        return None;
    }
    let x = index(parts.next()?)?;
    let y = index(parts.next()?.strip_suffix(".mvt")?)?;
    if parts.next().is_some() {
        return None;
    }
    TileCoord::new(ZOOM, x, y).ok()
}

async fn read(
    config: &Config,
    version: &str,
    coord: TileCoord,
) -> pmtiles::PmtResult<Option<Bytes>> {
    if config.fixture {
        static DEMO: OnceLock<PmTilesReader<Bytes>> = OnceLock::new();
        return DEMO
            .get_or_init(|| {
                PmTilesReader::try_from_source(Bytes::from_static(SAMPLE))
                    .expect("bundled demo house numbers")
            })
            .get_tile(coord);
    }

    static ARCHIVE: OnceCell<AsyncPmTilesReader<FileBackend, MokaCache>> = OnceCell::const_new();
    let archive = ARCHIVE
        .get_or_try_init(|| async {
            let file = config
                .environment_root()
                .join(HOUSE_NUMBERS)
                .join(format!("{version}.pmtiles"));
            AsyncPmTilesReader::new_with_path_and_cache(
                file,
                MokaCache::with_max_bytes(8 * 1024 * 1024),
            )
            .await
        })
        .await?;
    let header = archive.get_header();
    if header.tile_type != TileType::Mvt
        || header.tile_compression != Compression::Gzip
        || !matches!(header.min_zoom, ADDRESSES | ZOOM)
        || header.max_zoom != ZOOM
    {
        return Err(std::io::Error::other("unexpected house number archive").into());
    }
    archive.get_tile(coord).await
}

pub(crate) async fn address_data(config: &Config, id: &str, x: &str, y: &str) -> Result<Bytes> {
    let missing = || Error::new("not_found", 404);
    let unavailable = || Error::new("live_routes_unavailable", 503);
    if version(config).as_deref() != Some(id) {
        return Err(missing());
    }
    let coord = TileCoord::new(
        ADDRESSES,
        index(x).ok_or_else(missing)?,
        index(y).ok_or_else(missing)?,
    )
    .map_err(|_| missing())?;
    let _permit = READS.try_acquire().map_err(|_| unavailable())?;
    let data = read(config, id, coord)
        .await
        .map_err(|_| unavailable())?
        .unwrap_or_default();
    Ok(data)
}

pub(crate) async fn addresses(config: &Config, id: &str, x: &str, y: &str) -> Result<Reply> {
    let data = address_data(config, id, x, y).await?;
    Ok(Reply::download(
        "application/octet-stream",
        "addresses.mvt.gz",
        Some(data.len() as u64),
        data.into(),
    ))
}

pub(crate) async fn tile(config: &Config, request: Request) -> Response {
    if request.uri().query().is_some() || request.extensions().get::<Site>() == Some(&Site::Invite)
    {
        return StatusCode::NOT_FOUND.into_response();
    }
    let Some(version) = version(config) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Some(coord) = coordinate(request.uri().path(), &version) else {
        return StatusCode::NOT_FOUND.into_response();
    };

    // A burst of optional label reads must not queue behind, or exhaust, the server's workers.
    let Ok(_permit) = READS.try_acquire() else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    let Ok(tile) = read(config, &version, coord).await else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    // An empty protobuf is a valid empty vector tile. Cache gaps in coverage too.
    let compressed = tile.is_some();
    let mut response = (
        [
            (header::CONTENT_TYPE, "application/vnd.mapbox-vector-tile"),
            (header::CACHE_CONTROL, "public, max-age=2592000, immutable"),
        ],
        tile.unwrap_or_default(),
    )
        .into_response();
    if compressed {
        response
            .headers_mut()
            .insert(header::CONTENT_ENCODING, "gzip".parse().unwrap());
    }
    response
}
