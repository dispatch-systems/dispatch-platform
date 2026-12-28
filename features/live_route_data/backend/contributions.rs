//! Closed-day input for the offline building matcher. Capture only itinerary
//! detail already read under live authority. The roster, GPS and scans cannot
//! supply a package's planned pin. A final Routes publication takes precedence.
use dispatch_core::foundation::crypto;
use dispatch_cortex::routes::ItineraryCapture;
use serde_json::Value;
use std::{
    collections::HashMap,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{
        OnceLock,
        mpsc::{self, SyncSender},
    },
};

struct Batch {
    folder: PathBuf,
    day: String,
    capture: ItineraryCapture,
}

// A single writer preserves route refresh order. Full queues and I/O errors
// may cost a provisional observation, but never delay a route read.
pub(super) fn offer(folder: &Path, day: &str, capture: ItineraryCapture) {
    static QUEUE: OnceLock<Option<SyncSender<Batch>>> = OnceLock::new();
    if capture.detail.bytes > 8 * 1024 * 1024 || capture.detail.body.len() > 1024 * 1024 {
        return;
    }
    let Some(queue) = QUEUE.get_or_init(|| {
        let (tx, rx) = mpsc::sync_channel::<Batch>(8);
        std::thread::Builder::new()
            .name("map-input".into())
            .spawn(move || {
                for batch in rx {
                    if batch.store().is_err() {
                        eprintln!("Live Routes could not save provisional map input");
                    }
                }
            })
            .ok()?;
        Some(tx)
    }) else {
        return;
    };
    if queue
        .try_send(Batch {
            folder: folder.to_owned(),
            day: day.to_owned(),
            capture,
        })
        .is_err()
    {
        eprintln!("Live Routes provisional map input is busy");
    }
}

impl Batch {
    fn store(&self) -> io::Result<()> {
        if !self.folder.join("enabled").is_file() || self.day.parse::<jiff::civil::Date>().is_err()
        {
            return Ok(());
        }
        let text = self
            .capture
            .detail
            .text()
            .map_err(|_| io::ErrorKind::InvalidData)?;
        let data = project(&serde_json::from_str(&text)?)?;
        if data.len() > 1024 * 1024 {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let day = self.folder.join(&self.day);
        let route = crypto::sha(&self.capture.id);
        let file = day.join(format!("{route}.json"));
        if fs::read(&file).is_ok_and(|prior| prior == data) {
            return Ok(());
        }
        fs::create_dir_all(&day)?;
        let temp = day.join(format!("{route}.tmp"));
        let mut options = fs::OpenOptions::new();
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut out = options
            .write(true)
            .create(true)
            .truncate(true)
            .open(&temp)?;
        out.write_all(&data)?;
        out.sync_all()?;
        drop(out);
        if !self.folder.join("enabled").is_file() {
            return fs::remove_file(temp);
        }
        fs::rename(temp, file)
    }
}

fn eligible(a: &Value, t: &Value) -> bool {
    let kinds = t["addressTypeInfo"]
        .as_str()
        .unwrap_or("")
        .split(',')
        .collect::<Vec<_>>();
    kinds.contains(&"STREET_DELIVERY")
        && kinds.contains(&"RESIDENTIAL")
        && kinds
            .iter()
            .all(|s| matches!(*s, "STREET_DELIVERY" | "RESIDENTIAL" | "HAS_CORRECTION"))
        && ["address2", "address3"]
            .iter()
            .all(|k| a[k].is_null() || a[k] == "")
        && [
            "deliverToStoreTaskFlag",
            "deliverToHubTaskFlag",
            "customerReturnTaskFlag",
            "lockerPickupTaskFlag",
        ]
        .iter()
        .all(|k| t[k].is_null() || t[k] == false)
        && ["address1", "city", "state", "postalCode"].iter().all(|k| {
            a[k].as_str().is_some_and(|v| {
                v.len() <= 160
                    && v.chars()
                        .all(|c| c.is_ascii_alphanumeric() || " .'-".contains(c))
            })
        })
}

fn project(body: &Value) -> io::Result<Vec<u8>> {
    let mut addresses = HashMap::new();
    for a in body["addresses"]
        .as_array()
        .ok_or(io::ErrorKind::InvalidData)?
    {
        if let Some(id) = a["addressId"].as_str().filter(|s| !s.is_empty()) {
            addresses
                .entry(id)
                .and_modify(|v| *v = None)
                .or_insert(Some(a));
        }
    }
    let mut rows = Vec::new();
    for stop in body["itineraryDetails"]["stops"]
        .as_array()
        .ok_or(io::ErrorKind::InvalidData)?
    {
        for task in stop["tasks"].as_array().ok_or(io::ErrorKind::InvalidData)? {
            if task["taskType"] != "DROP_OFF"
                || task["taskState"] != "DELIVERED"
                || task["executionStatus"] != "COMPLETE"
            {
                continue;
            }
            let Some(Some(a)) = task["addressId"].as_str().and_then(|id| addresses.get(id)) else {
                continue;
            };
            let geo = &a["geocode"];
            let Some((x, y)) = geo["longitude"].as_f64().zip(geo["latitude"].as_f64()) else {
                continue;
            };
            // Retain an unsupported delivery as a veto, without any text.
            let cols = if eligible(a, task) {
                ["address1", "city", "state", "postalCode"].map(|k| a[k].as_str().unwrap_or(""))
            } else {
                [""; 4]
            };
            rows.push((x, y, cols[0], cols[1], cols[2], cols[3]));
        }
    }
    Ok(serde_json::to_vec(&rows)?)
}

#[cfg(test)]
#[path = "../tests/backend/contributions.rs"]
mod tests;
