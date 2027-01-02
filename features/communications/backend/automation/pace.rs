//! The phone has the final say on SMS encoding and device limits. Keep the server queue
//! conservative too, even across workers, restarts and runs from different automations.
use dispatch_core::{Result, db::Store};
use rusqlite::params;
use std::collections::VecDeque;

pub(super) const GAP: i64 = 4_000;
pub(super) const PARTS: usize = 15;
const MINUTE: i64 = 60_000;

/// Estimate GSM septets (including escapes), otherwise count UTF-16 units.
pub(super) fn parts(body: &str) -> usize {
    let (length, one, each) = if body.is_ascii() && !body.contains('`') {
        let escapes = body
            .matches(['^', '{', '}', '[', ']', '~', '|', '\\', '\x0c'])
            .count();
        (body.len() + escapes, 160, 153)
    } else {
        (body.encode_utf16().count(), 70, 67)
    };
    if length <= one {
        1
    } else {
        length.div_ceil(each)
    }
}

#[derive(Default)]
pub(super) struct Pace {
    recent: VecDeque<(i64, usize)>,
    pub pending: bool,
    pub paused_until: i64,
}

impl Pace {
    pub fn read(db: &Store, dsp: &str, device: &str, at: i64) -> Result<Self> {
        let db = db.dsp(dsp)?;
        let pending = db.one(
            "SELECT 1 FROM phones_texts WHERE device_id=? AND status='waiting' AND origin='dispatch' LIMIT 1",
            [device],
        )?.is_some();
        let paused_until = db
            .one_as::<(i64,)>(
                "SELECT until FROM phones_sms_pauses WHERE device_id=?",
                [device],
            )?
            .map_or(0, |(until,)| until);
        // Count dispatcher traffic too. Only automation waits on this budget.
        let recent = db
            .query_as::<(i64, String)>(
                "SELECT at,CASE WHEN automation=?3 THEN COALESCE((SELECT a.body FROM communications_automated_texts a \
                WHERE a.text_id=phones_texts.id AND a.automation=?3),body) ELSE body END \
                FROM phones_texts INDEXED BY phones_texts_written \
             WHERE at>?1 AND device_id=?2 AND origin='dispatch' ORDER BY at,rowid",
                params![at - MINUTE, device, dispatch_communications_contract::PRIVATE_DOCUMENT],
            )?
            .into_iter()
            .map(|(start, body)| (start, parts(&body)))
            .collect();
        Ok(Self {
            pending,
            paused_until,
            recent,
        })
    }

    /// The first available slot. Advance the same window for History's queue estimate.
    pub fn slot(&mut self, at: i64, needs: usize) -> i64 {
        let mut start = at.max(self.paused_until);
        if let Some((last, _)) = self.recent.back() {
            start = start.max(last + GAP);
        }
        let mut used = self.recent.iter().map(|(_, count)| count).sum::<usize>();
        debug_assert!(needs <= PARTS);
        while let Some(&(time, count)) = self.recent.front() {
            if time + MINUTE > start && used + needs <= PARTS {
                break;
            }
            start = start.max(time + MINUTE);
            used -= count;
            self.recent.pop_front();
        }
        self.recent.push_back((start, needs));
        start
    }
}
