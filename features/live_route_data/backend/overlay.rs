//! A DSP's private additions are precomputed off the request path. The installer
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
use tokio::{fs::File, io::AsyncReadExt, sync::Semaphore, time::timeout};

pub(crate) const ADDRESSES: &str = "live_route_data.address_data";
static READS: Semaphore = Semaphore::const_new(16);
static SLOTS: Semaphore = Semaphore::const_new(96);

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

pub(crate) async fn current(config: &Config, dsp: &str) -> Result<Option<MapOverlay>> {
    let Some(base) = numbers::version(config) else {
        return Ok(None);
    };
    let Some(data) = bytes(&root(config, dsp).join("current.json"), 1024).await? else {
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
        || !catalog.version.bytes().all(|b| b.is_ascii_hexdigit())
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
    let x = coordinate(x, z)?;
    let y = coordinate(y, z)?;
    let _slot = SLOTS.try_acquire().map_err(|_| unavailable())?;
    let _read = timeout(Duration::from_millis(50), READS.acquire())
        .await
        .map_err(|_| unavailable())?
        .map_err(|_| unavailable())?;
    let catalog = current(config, dsp).await?.ok_or_else(missing)?;
    if version != catalog.version {
        return Err(missing());
    }
    // Only the validated, installed identifier and canonical numeric coordinates
    // reach a path. No public cache, cross-tenant fallback, or old generation.
    let path = root(config, dsp)
        .join(catalog.version)
        .join(format!("{z}-{x}-{y}.gz"));
    let data = bytes(&path, 1024 * 1024).await?.unwrap_or_default();
    Ok(Reply::download(
        "application/octet-stream",
        "overlay.mvt.gz",
        Some(data.len() as u64),
        data.into(),
    ))
}
