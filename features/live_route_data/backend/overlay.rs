//! Authenticated private and shared building additions are precomputed off the request path. The installer
//! publishes immutable generations by atomically replacing one small descriptor.
use super::numbers;
use crate::api::types::MapOverlay;
use dispatch_core::{
    Error, Result,
    foundation::{config::Config, crypto},
    server::http::input::Reply,
};
use std::{
    io::ErrorKind,
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::{
    fs::File,
    io::AsyncReadExt,
    sync::{Semaphore, SemaphorePermit},
    time::timeout,
};

pub(crate) const ADDRESSES: &str = "live_route_data.address_data";
static READS: Semaphore = Semaphore::const_new(16);
static WAITING: Semaphore = Semaphore::const_new(128);

// Admit the complete read, including both authorization checks. A burst of
// private tiles must not fill the shared database queue for the rest of Dispatch.
// Waiters hold no database slot or file, and a cancelled request loses its turn.
pub(crate) async fn admit() -> Result<SemaphorePermit<'static>> {
    let _slot = WAITING.try_acquire().map_err(|_| unavailable())?;
    timeout(Duration::from_millis(500), READS.acquire())
        .await
        .map_err(|_| unavailable())?
        .map_err(|_| unavailable())
}

fn unavailable() -> Error {
    Error::new("live_routes_unavailable", 503)
}

fn missing() -> Error {
    Error::new("not_found", 404)
}

fn root(config: &Config, dsp: &str) -> PathBuf {
    config
        .environment_root()
        .join("route-maps")
        .join(crypto::sha(dsp))
}

async fn bytes(path: &Path, limit: u64) -> Result<Option<Vec<u8>>> {
    let file = match File::open(path).await {
        Ok(file) => file,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(unavailable()),
    };
    let mut data = Vec::new();
    file.take(limit + 1)
        .read_to_end(&mut data)
        .await
        .map_err(|_| unavailable())?;
    if data.len() as u64 > limit {
        return Err(unavailable());
    }
    Ok(Some(data))
}

async fn descriptor(config: &Config, file: &Path) -> Result<Option<MapOverlay>> {
    let Some(base) = numbers::version(config) else {
        return Ok(None);
    };
    let Some(data) = bytes(file, 1024).await? else {
        return Ok(None);
    };
    let catalog: MapOverlay = serde_json::from_slice(&data).map_err(|_| unavailable())?;
    if catalog.base != base || catalog.bounds.is_empty() {
        return Ok(None);
    }
    let [left, top, right, bottom] = catalog.bounds.as_slice() else {
        return Err(unavailable());
    };
    if left > right
        || top > bottom
        || *right >= 16384
        || *bottom >= 16384
        || catalog.version.len() != 32
        || !catalog
            .version
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        || catalog.edition.is_empty()
        || catalog.edition.len() > 48
        || !catalog
            .edition
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
    {
        return Err(unavailable());
    }
    Ok(Some(catalog))
}

// The shared layer has its own installation root. No caller-supplied DSP or
// region string ever becomes a path. One window covers a zoom-10 block and
// its eight neighbors. Windows have independent, content-derived versions.
fn block(key: &str) -> Result<(u32, u32)> {
    if key.len() != 8
        || !key
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err(missing());
    }
    let n = u32::from_str_radix(key, 16).map_err(|_| missing())?;
    let (x, y) = (n >> 16, n & 0xffff);
    if x >= 1024 || y >= 1024 {
        return Err(missing());
    }
    Ok((x, y))
}

async fn resolve(
    config: &Config,
    dsp: &str,
    window: Option<&str>,
) -> Result<Option<(MapOverlay, PathBuf)>> {
    if let Some(key) = window {
        let (x, y) = block(key)?;
        let shared = config.environment_root().join("route-maps/shared");
        if let Some(active) = descriptor(config, &shared.join("current.json")).await? {
            let folder = shared.join(active.version);
            let Some(view) =
                descriptor(config, &folder.join(format!("{x:04x}{y:04x}.json"))).await?
            else {
                return Ok(None);
            };
            if !view.version.starts_with(key)
                || view.edition != active.edition
                || view
                    .bounds
                    .iter()
                    .enumerate()
                    .any(|(i, n)| (n / 16).abs_diff(if i % 2 == 0 { x } else { y }) > 1)
            {
                return Err(unavailable());
            }
            return Ok(Some((view, folder)));
        }
    }
    let folder = root(config, dsp);
    Ok(descriptor(config, &folder.join("current.json"))
        .await?
        .map(|view| {
            let dir = folder.join(&view.version);
            (view, dir)
        }))
}

pub(crate) async fn current(
    config: &Config,
    dsp: &str,
    window: Option<&str>,
) -> Result<Option<MapOverlay>> {
    Ok(resolve(config, dsp, window).await?.map(|(view, _)| view))
}

fn coordinate(text: &str, z: u8) -> Result<u32> {
    let n: u32 = text.parse().map_err(|_| missing())?;
    if n >= 1 << z || n.to_string() != text {
        return Err(missing());
    }
    Ok(n)
}

pub(crate) async fn tile(
    config: &Config,
    dsp: &str,
    version: &str,
    zoom: &str,
    x: &str,
    y: &str,
) -> Result<Reply> {
    let z = match zoom {
        "14" => 14,
        "15" => 15,
        _ => return Err(missing()),
    };
    let col = coordinate(x, z)?;
    let row = coordinate(y, z)?;
    let window = version.get(..8).filter(|key| block(key).is_ok());
    let (catalog, folder) = resolve(config, dsp, window).await?.ok_or_else(missing)?;
    let (x14, y14) = (col >> (z - 14), row >> (z - 14));
    if version != catalog.version
        || x14 < catalog.bounds[0]
        || y14 < catalog.bounds[1]
        || x14 > catalog.bounds[2]
        || y14 > catalog.bounds[3]
    {
        return Err(missing());
    }
    // Only the validated, installed identifier and canonical numeric coordinates
    // reach a path. No public cache, cross-tenant fallback, or old generation.
    let path = folder.join(format!("{z}-{col}-{row}.gz"));
    let private = bytes(&path, 1024 * 1024);
    let data = if z == 15 {
        // One authenticated round trip. A four-byte big-endian length separates
        // the two independent gzip tiles without decoding either on the server.
        let (public, extra) =
            tokio::try_join!(numbers::address_data(config, &catalog.base, x, y), private)?;
        let extra = extra.unwrap_or_default();
        let mut pair = Vec::with_capacity(4 + public.len() + extra.len());
        pair.extend_from_slice(
            &u32::try_from(public.len())
                .map_err(|_| unavailable())?
                .to_be_bytes(),
        );
        pair.extend_from_slice(&public);
        pair.extend_from_slice(&extra);
        pair
    } else {
        private.await?.unwrap_or_default()
    };
    Ok(Reply::download(
        "application/octet-stream",
        "map.bin",
        Some(data.len() as u64),
        data.into(),
    ))
}
