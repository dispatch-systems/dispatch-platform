use dispatch_core::foundation::crypto;
use serde_json::Value;

// Independent confirmation is mandatory for every new address category.
// Store only a comparison token for them, even if untrusted text resembles
// a plausible street or municipality. All rows remain private.
#[derive(serde::Serialize)]
#[serde(untagged)]
pub(super) enum Row<'a> {
    Plain(f64, f64, &'a str, &'a str, &'a str, &'a str),
    Check(f64, f64, String),
}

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

fn instructions(value: &str, street_line: bool) -> bool {
    let upper = value.to_ascii_uppercase().replace('.', "");
    let words = upper
        .split(|c: char| !c.is_ascii_alphabetic())
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>();
    // Only a parsed street may use Ring as its name.
    if !street_line && words.contains(&"RING") {
        return true;
    }
    if words.windows(2).any(|pair| {
        matches!(
            pair,
            ["CARE", "OF"]
                | ["DO", "NOT"]
                | ["IN" | "AT" | "TO", "FRONT" | "BACK"]
                | ["BACK" | "FRONT" | "AT", "GATE"]
                | ["BACK" | "FRONT", "LEFT" | "RIGHT" | "PORCH"]
                | ["RING", "BELL" | "DOORBELL" | "THE" | "BUZZER"]
        )
    }) {
        return true;
    }
    words.into_iter().any(|word| {
        matches!(
            word,
            "USE"
                | "ENTER"
                | "ENTRANCE"
                | "MEET"
                | "PICKUP"
                | "DELIVERIES"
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

fn direction(word: &str) -> Option<&'static str> {
    Some(match word {
        "N" | "NORTH" => "N",
        "S" | "SOUTH" => "S",
        "E" | "EAST" => "E",
        "W" | "WEST" => "W",
        "NW" | "NORTHWEST" => "NW",
        "NE" | "NORTHEAST" => "NE",
        "SW" | "SOUTHWEST" => "SW",
        "SE" | "SOUTHEAST" => "SE",
        _ => return None,
    })
}

fn suffix(word: &str) -> Option<&'static str> {
    Some(match word {
        "ALLEY" | "ALY" => "ALY",
        "AVENUE" | "AVE" => "AVE",
        "BOULEVARD" | "BLVD" => "BLVD",
        "CIRCLE" | "CIR" => "CIR",
        "COURT" | "CT" => "CT",
        "CRESCENT" | "CRES" => "CRES",
        "DRIVE" | "DR" => "DR",
        "EXPRESSWAY" | "EXPY" => "EXPY",
        "FREEWAY" | "FWY" => "FWY",
        "HIGHWAY" | "HWY" => "HWY",
        "LANE" | "LN" => "LN",
        "PARKWAY" | "PKWY" => "PKWY",
        "PLACE" | "PL" => "PL",
        "PLAZA" | "PLZ" => "PLZ",
        "ROAD" | "RD" => "RD",
        "SQUARE" | "SQ" => "SQ",
        "STREET" | "ST" => "ST",
        "TERRACE" | "TER" => "TER",
        "TRAIL" | "TRL" => "TRL",
        "TURNPIKE" | "TPKE" => "TPKE",
        "WAY" => "WAY",
        "LOOP" => "LOOP",
        "COVE" | "CV" => "CV",
        _ => return None,
    })
}

// Keep the same canonical number and street key as the independent reader.
fn street(line: &str) -> Option<(String, bool)> {
    let (number, rest) = line.trim().split_once(' ')?;
    let digits = number
        .strip_suffix(|c: char| c.is_ascii_uppercase())
        .unwrap_or(number);
    if !(1..=8).contains(&digits.len())
        || digits.starts_with('0')
        || !digits.bytes().all(|c| c.is_ascii_digit())
    {
        return None;
    }
    let clean = rest.replace('.', "");
    let mut words = clean.split_ascii_whitespace().collect::<Vec<_>>();
    let mut end = words.len().checked_sub(1)?;
    if let Some(d) = direction(words[end]) {
        words[end] = d;
        end = end.checked_sub(1)?;
    }
    if end == 0 {
        return None;
    }
    words[end] = suffix(words[end])?;
    if let Some(d) = direction(words[0]) {
        words[0] = d;
    }
    // Front Street and Back Bay Road start with a name. A position after
    // other words may be an instruction such as "park in back alley".
    let name_start = usize::from(direction(words[0]).is_some());
    for (index, word) in words[..end].iter().copied().enumerate() {
        let positional = word
            .split(['-', '\''])
            .any(|w| matches!(w, "FRONT" | "BACK" | "RING"));
        if positional
            && (index != name_start
                || !matches!(word, "FRONT" | "BACK" | "RING")
                || (word == "RING" && end != index + 1))
        {
            return None;
        }
        if index > 0 && suffix(word).is_some()
            || designator(word)
            || matches!(
                word,
                "TRLR"
                    | "APTS"
                    | "FRT"
                    | "UPSTAIRS"
                    | "DOWNSTAIRS"
                    | "BASEMENT"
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
            return None;
        }
        let digits = word.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 {
            if !word
                .bytes()
                .all(|c| c.is_ascii_uppercase() || b"'-".contains(&c))
            {
                return None;
            }
        } else if digits > 4 || !matches!(&word[digits..], "ST" | "ND" | "RD" | "TH") {
            return None;
        }
    }
    // A compound name can also be a direction. Only independent address
    // data can supply its text, even for a residential observation.
    let confirm = end > name_start + 1 && matches!(words[name_start], "BACK" | "FRONT");
    Some((format!("{number}|{}", words.join(" ")), confirm))
}

pub(super) fn address<'a>(x: f64, y: f64, a: &'a Value, t: &Value) -> Option<Row<'a>> {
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
    if instructions(primary, true) || instructions(city, false) {
        return None;
    }
    let (mut key, confirm) = street(&upper[..primary.len()])?;
    if scope.is_some() || confirm {
        if let Some(scope) = scope.filter(|s| s.starts_with("SPC ")) {
            key.push(' ');
            key.push_str(&scope);
        }
        let city = city
            .to_ascii_uppercase()
            .replace('.', "")
            .split_ascii_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        let state = state.to_ascii_uppercase();
        let proof = crypto::sha(format!("{key}|{city}|{state}|{}", &postal[..5]));
        return Some(Row::Check(x, y, proof));
    }
    Some(Row::Plain(x, y, primary, city, state, postal))
}
