//! Closed-day input for the offline building matcher. Capture only itinerary
//! detail already read under live authority. The roster, GPS and scans cannot
//! supply a package's planned pin. A final Routes publication takes precedence.
use dispatch_core::foundation::crypto;
use dispatch_cortex::routes::ItineraryCapture;
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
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
        let data = project(&serde_json::from_str(&text)?, &self.capture.transporter_id)?;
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

// Six columns remain the plain residential format. A seventh column restricts
// a building or a mobile-home space to independently corroborated matches.
#[derive(serde::Serialize)]
struct Row<'a>(
    f64,
    f64,
    &'a str,
    &'a str,
    &'a str,
    &'a str,
    #[serde(skip_serializing_if = "Option::is_none")] Option<String>,
);

fn designator(word: &str) -> bool {
    matches!(
        word.trim_end_matches('.'),
        "APARTMENT" | "APT" | "SUITE" | "STE" | "UNIT" | "SPC" | "SPACE"
    )
}

fn qualifier(text: &str, building: bool) -> Option<String> {
    let (word, id) = text.split_once(' ')?;
    let word = word.strip_suffix('.').unwrap_or(word);
    let id = id.trim_start();
    let id = id.strip_prefix('#').unwrap_or(id).trim_start();
    let digits = id
        .strip_prefix(|c: char| c.is_ascii_uppercase())
        .unwrap_or(id);
    let digits = digits
        .strip_suffix(|c: char| c.is_ascii_uppercase())
        .unwrap_or(digits);
    let numbered = (1..=5).contains(&digits.len()) && digits.bytes().all(|c| c.is_ascii_digit());
    match word {
        "SPC" | "SPACE" if numbered && !building => Some(format!("SPC {id}")),
        "UNIT" if !building => None,
        "APT" | "APARTMENT" | "STE" | "SUITE" | "UNIT"
            if numbered || (id.len() == 1 && id.as_bytes()[0].is_ascii_uppercase()) =>
        {
            Some("building".into())
        }
        _ => None,
    }
}

fn instructions(value: &str) -> bool {
    let upper = value.to_ascii_uppercase().replace('.', "");
    upper.split(|c: char| !c.is_ascii_alphabetic()).any(|word| {
        matches!(
            word,
            "GATE"
                | "CODE"
                | "ACCESS"
                | "LOCKER"
                | "ATTN"
                | "ATTENTION"
                | "DELIVER"
                | "DELIVERY"
                | "LEAVE"
                | "PLEASE"
                | "DOOR"
                | "MAILBOX"
                | "DROP"
                | "BUZZ"
                | "BUZZER"
                | "CALL"
                | "CONTACT"
                | "PASSCODE"
                | "PASSWORD"
                | "INSTRUCTIONS"
                | "RECIPIENT"
        )
    })
}

fn street(line: &str) -> bool {
    // Drop unstructured trailing text before it can reach the spool. The
    // worker independently parses and normalizes the primary address.
    let mut words = line.split_ascii_whitespace();
    let Some(number) = words.next() else {
        return false;
    };
    let digits = number
        .strip_suffix(|c: char| c.is_ascii_uppercase())
        .unwrap_or(number);
    if !(1..=8).contains(&digits.len())
        || digits.starts_with('0')
        || !digits.bytes().all(|c| c.is_ascii_digit())
    {
        return false;
    }
    let mut end = words.next_back().unwrap_or("").trim_end_matches('.');
    if matches!(
        end,
        "N" | "S"
            | "E"
            | "W"
            | "NW"
            | "NE"
            | "SW"
            | "SE"
            | "NORTH"
            | "SOUTH"
            | "EAST"
            | "WEST"
            | "NORTHWEST"
            | "NORTHEAST"
            | "SOUTHWEST"
            | "SOUTHEAST"
    ) {
        end = words.next_back().unwrap_or("").trim_end_matches('.');
    }
    const SUFFIXES: &str = "ALLEY ALY AVENUE AVE BOULEVARD BLVD CIRCLE CIR COURT CT CRESCENT CRES DRIVE DR EXPRESSWAY EXPY FREEWAY FWY HIGHWAY HWY LANE LN PARKWAY PKWY PLACE PL PLAZA PLZ ROAD RD SQUARE SQ STREET ST TERRACE TER TRAIL TRL TURNPIKE TPKE WAY LOOP COVE CV";
    let suffix = |s: &str| SUFFIXES.split_ascii_whitespace().any(|x| x == s);
    if !suffix(end) || words.clone().next().is_none() {
        return false;
    }
    words.enumerate().all(|(index, w)| {
        let word = w.trim_end_matches('.');
        if (index > 0 && suffix(word))
            || matches!(
                word,
                "TRLR"
                    | "APTS"
                    | "FRT"
                    | "FRONT"
                    | "UPSTAIRS"
                    | "DOWNSTAIRS"
                    | "BASEMENT"
                    | "BACK"
                    | "GARAGE"
                    | "LOT"
                    | "REAR"
                    | "PMB"
                    | "BOX"
                    | "ROOM"
                    | "RM"
                    | "FLOOR"
                    | "BLDG"
                    | "BUILDING"
            )
        {
            return false;
        }
        let digits = word.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 {
            return word
                .bytes()
                .all(|c| c.is_ascii_uppercase() || b".'-".contains(&c));
        }
        digits <= 4 && matches!(&word[digits..], "ST" | "ND" | "RD" | "TH")
    })
}

fn address<'a>(x: f64, y: f64, a: &'a Value, t: &Value) -> Option<Row<'a>> {
    let mut residential = false;
    let mut apartment = false;
    let mut business = None;
    let mut delivery = false;
    for kind in t["addressTypeInfo"].as_str()?.split(',') {
        match kind {
            "STREET_DELIVERY" => delivery = true,
            "HAS_CORRECTION" => (),
            "RESIDENTIAL" => residential = true,
            "APARTMENT" | "MULTI_FAMILY" => apartment = true,
            "BUSINESS" | "COMMERCIAL" if business.is_none() || business == Some(kind) => {
                business = Some(kind)
            }
            _ => return None,
        }
    }
    if !delivery
        || business.is_some() == (residential || apartment)
        || !(a["address3"].is_null() || a["address3"] == "")
        || [
            "deliverToStoreTaskFlag",
            "deliverToHubTaskFlag",
            "customerReturnTaskFlag",
            "lockerPickupTaskFlag",
        ]
        .iter()
        .any(|k| !t[k].is_null() && t[k] != false)
    {
        return None;
    }
    let building = apartment || business.is_some();
    let first = a["address1"].as_str()?;
    let second = if a["address2"].is_null() {
        ""
    } else {
        a["address2"].as_str()?
    };
    let city = a["city"].as_str()?;
    let state = a["state"].as_str()?;
    let postal = a["postalCode"].as_str()?;
    if [first, second, city, state, postal]
        .iter()
        .any(|s| s.len() > 160 || !s.bytes().all(|c| c.is_ascii_graphic() || c == b' '))
        || !city
            .bytes()
            .all(|c| c.is_ascii_alphabetic() || b" .'-".contains(&c))
        || state.len() != 2
        || !state.bytes().all(|c| c.is_ascii_alphabetic())
        || !matches!(postal.len(), 5 | 10)
        || !postal.bytes().enumerate().all(|(i, c)| {
            if i == 5 {
                c == b'-'
            } else {
                c.is_ascii_digit()
            }
        })
    {
        return None;
    }
    let upper = first.to_ascii_uppercase();
    let mut primary = first;
    let mut scope = building.then(|| "building".to_owned());
    if let Some((i, _)) = upper
        .match_indices(' ')
        .find(|(i, _)| designator(upper[i + 1..].split(' ').next().unwrap_or("")))
    {
        if !second.is_empty() {
            return None;
        }
        primary = first[..i].trim_end();
        scope = Some(qualifier(upper[i + 1..].trim_end(), building)?);
    } else if !second.is_empty() {
        scope = Some(qualifier(&second.trim().to_ascii_uppercase(), building)?);
    }
    if !street(&upper[..primary.len()]) || instructions(primary) || instructions(city) {
        return None;
    }
    Some(Row(x, y, primary, city, state, postal, scope))
}

fn list(value: &Value) -> io::Result<&[Value]> {
    match value {
        Value::Null => Ok(&[]),
        Value::Array(rows) => Ok(rows),
        _ => Err(io::ErrorKind::InvalidData.into()),
    }
}

fn identifier(value: &Value) -> Option<String> {
    match value {
        Value::Number(n) => Some(n.to_string()),
        Value::String(s)
            if !s.trim().is_empty() && s.len() <= 256 && !s.chars().any(char::is_control) =>
        {
            Some(s.clone())
        }
        _ => None,
    }
}

fn project(body: &Value, transporter: &str) -> io::Result<Vec<u8>> {
    let mut addresses = HashMap::new();
    for a in list(&body["addresses"])? {
        if let Some(id) = a["addressId"].as_str().filter(|s| !s.is_empty()) {
            addresses
                .entry(id)
                .and_modify(|v| *v = None)
                .or_insert(Some(a));
        }
    }
    let mut rows = Vec::new();
    // Mirror Routes' itinerary identity rules, including rescues. The first
    // owned copy wins even when it is a cancellation or a failed delivery.
    let mut stops = HashSet::new();
    let mut tasks = HashSet::new();
    for (index, stop) in list(&body["itineraryDetails"]["stops"])?.iter().enumerate() {
        let n = &stop["sequenceNumber"];
        let id = identifier(&stop["stopId"])
            .or_else(|| {
                n.as_f64()
                    .or_else(|| n.as_str()?.trim().parse::<f64>().ok())
                    .map(|v| format!("seq-{}", v.round() as i64))
            })
            .unwrap_or_else(|| format!("index-{index}"));
        if !stops.insert(id) {
            continue;
        }
        for task in list(&stop["tasks"])? {
            if task["transporterId"]
                .as_str()
                .is_some_and(|t| t != transporter)
                || !identifier(&task["taskId"]).is_some_and(|id| tasks.insert(id))
            {
                continue;
            }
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
            rows.push(address(x, y, a, task).unwrap_or(Row(x, y, "", "", "", "", None)));
        }
    }
    Ok(serde_json::to_vec(&rows)?)
}

#[cfg(test)]
#[path = "../tests/backend/contributions.rs"]
mod tests;
