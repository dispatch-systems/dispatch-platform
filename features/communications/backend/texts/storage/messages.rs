//! Each conversation by text and the texts filed in it, and whether each conversation waits, kept
//! beside its texts each time they change. Each conversation is of one line, the line of the phones
//! its texts went through: Dispatch Phone's own (none), or another feature's, whose are all
//! numbers'. A text is the phone side's row of it (`phones_texts`),
//! on which this keeps the conversation it's filed in (`conversation_id`, none while it waits to
//! be, and since when placing it failed while it waits), the conversation one Dispatch sent was
//! written in, the name its sender was shown by as it was filed, whether its number was blocked as
//! it came, and the Done that covered it; the rest of the row, and the text's files, are the phone
//! side's (`phone::storage`).
use super::contacts::BLOCKED;
use crate::backend::origins::{self, Transport};
use crate::backend::{
    changes::changed_conversation,
    lines::On,
    model::{ConversationState, TEXT_PREFIX},
    phone::storage::FileStore,
    texts::model::{Filed, Text, TextConversation, Unfiled},
};
use dispatch_core::{
    Error, Result,
    db::{Db, Store, migrations::add_column, now},
    ensure,
    foundation::crypto,
};
use rusqlite::{Params, params};
use std::collections::{BTreeSet, HashMap};

/// What texting reads and writes of its conversations and their texts.
pub trait TextStore {
    /// The conversation `id`, of whichever line.
    fn communications_text_conversation(
        &self,
        dsp: &str,
        id: &str,
    ) -> Result<Option<TextConversation>>;
    /// The conversations `ids` names, of whichever line, in no order.
    fn communications_text_conversations(
        &self,
        dsp: &str,
        ids: &[String],
    ) -> Result<Vec<TextConversation>>;
    /// The numbers' conversations of the line `line` waiting, but those of numbers it blocked, the
    /// longest waiting first.
    fn waiting_communications_texts(
        &self,
        dsp: &str,
        line: Option<&str>,
    ) -> Result<Vec<TextConversation>>;
    /// How many of the line's listed numbers wait.
    fn count_waiting_communications_texts(&self, dsp: &str, line: Option<&str>) -> Result<usize>;
    /// The numbers' conversations of the line `line` answered, but those of numbers it blocked,
    /// the latest first, before `before` (when last written in, and the ID), the latest `most`.
    fn answered_communications_texts(
        &self,
        dsp: &str,
        line: Option<&str>,
        before: Option<(i64, &str)>,
        most: usize,
    ) -> Result<Vec<TextConversation>>;
    /// Every number's conversation of the line `line`, those holding no text too, blocked ones
    /// too.
    fn communications_numbers(
        &self,
        dsp: &str,
        line: Option<&str>,
    ) -> Result<Vec<TextConversation>>;
    /// The conversations of the numbers `numbers` of Dispatch Phone's own line, in no order.
    fn communications_numbers_of(
        &self,
        dsp: &str,
        numbers: &[String],
    ) -> Result<Vec<TextConversation>>;
    /// The latest text of each conversation `ids` names.
    fn latest_communications_texts(&self, dsp: &str, ids: &[String]) -> Result<Vec<Text>>;
    /// The latest text the other party wrote in each conversation `ids` names, but one that came
    /// while their number was blocked.
    fn latest_communications_texts_in(&self, dsp: &str, ids: &[String]) -> Result<Vec<Text>>;
    /// The conversation's texts before `before`, when written and the ID, the latest `most`, in
    /// the order written.
    fn communications_texts(
        &self,
        dsp: &str,
        conversation: &str,
        before: Option<(i64, &str)>,
        most: usize,
    ) -> Result<Vec<Text>>;
    /// A complete bounded window; hydrate files only after choosing its rows.
    fn communications_text_window(
        &self,
        dsp: &str,
        conversation: &str,
        anchor: Option<(i64, &str, usize)>,
    ) -> Result<crate::backend::windows::Rows<Text>>;
    /// The text `id`, filed or waiting to be.
    fn communications_text(&self, dsp: &str, id: &str) -> Result<Option<Text>>;
    /// Of the texts `ids`, those waiting to be filed, in no order.
    fn unfiled_communications_texts_of(&self, dsp: &str, ids: &[String]) -> Result<Vec<Unfiled>>;
    /// Every text filed in a conversation of Dispatch Phone's own line that was written from `from`
    /// until `to`, oldest first: only its own are filed by route data.
    /// This scan leaves `files` empty because refiling uses only the text rows.
    fn communications_texts_between(&self, dsp: &str, from: i64, to: i64) -> Result<Vec<Text>>;
    /// When each text with `number` filed on Dispatch Phone's own line was written.
    fn communications_texted_at(&self, dsp: &str, number: &str) -> Result<Vec<i64>>;
    /// The texts waiting to be filed of a phone of a line `on`, after `after`, when written and
    /// the ID, the oldest `most`, oldest first: each when written and its ID.
    fn unfiled_communications_texts(
        &self,
        dsp: &str,
        on: &On,
        after: Option<(i64, &str)>,
        most: usize,
    ) -> Result<Vec<(i64, String)>>;
    /// Keeps that the text `id` Dispatch queued was written in the conversation `conversation`,
    /// which Retry sends it again from, wherever it's filed.
    fn queued_communications_text(&self, dsp: &str, id: &str, conversation: &str) -> Result<()>;
    /// Keeps that each of the texts `ids`, waiting to be filed, couldn't be placed at `at`: one
    /// that couldn't before keeps since when.
    fn unplaced_communications_texts(&self, dsp: &str, ids: &[String], at: i64) -> Result<()>;
    /// The texts waiting to be filed of a phone of a line `on` that couldn't be placed since
    /// `since` or before, the oldest `most`, oldest first.
    fn overdue_communications_texts(
        &self,
        dsp: &str,
        on: &On,
        since: i64,
        most: usize,
    ) -> Result<Vec<Unfiled>>;
    /// Files the text `id`, waiting to be, of a phone of the line `line`, as `filed` on that line,
    /// sent by someone at the DSP shown by `sender_name`, as their name stands now, an
    /// automation's keeping the name it was queued under: one with a
    /// number of its own as blocked while the line blocks its number. The conversation it's in.
    /// Where a text is filed is decided again only as its day's route data changes
    /// (`refile_communications_texts`), and only Dispatch Phone's own line's.
    fn place_communications_text(
        &self,
        dsp: &str,
        id: &str,
        line: Option<&str>,
        filed: &Filed,
        sender_name: Option<&str>,
    ) -> Result<String>;
    /// Keeps whether the conversation each of the texts `ids` is filed in waits, as they changed:
    /// the lines of those filed in one.
    fn settle_communications_texts(
        &self,
        dsp: &str,
        ids: &[String],
    ) -> Result<BTreeSet<Option<String>>>;
    /// Moves each text filed on Dispatch Phone's own line to where it's filed now, by its ID: the
    /// conversations changed.
    fn refile_communications_texts(
        &self,
        dsp: &str,
        moves: &[(String, Filed)],
    ) -> Result<BTreeSet<String>>;
    /// The conversations of the drivers `ids` of the source `source`, in no order.
    fn communications_drivers(
        &self,
        dsp: &str,
        source: &str,
        ids: &[String],
    ) -> Result<Vec<TextConversation>>;
    /// The work conversations, drivers' and work phones' nobody had, holding a text written from
    /// `from` on, in no order.
    fn communications_work_from(&self, dsp: &str, from: i64) -> Result<Vec<TextConversation>>;
    /// Every work conversation holding a text, in no order.
    fn communications_work(&self, dsp: &str) -> Result<Vec<TextConversation>>;
    /// The numbers each work conversation's texts were with, by its ID: each work phone a
    /// driver's was texted on, or a work phone's own.
    fn communications_work_numbers(&self, dsp: &str) -> Result<HashMap<String, Vec<String>>>;
    /// The work conversations waiting by all their texts, whichever day they were written.
    fn waiting_communications_work(&self, dsp: &str) -> Result<Vec<TextConversation>>;
    /// The work conversations written in, of any day, waiting by their texts or not, the latest
    /// first, before `before` (when last written in, and the ID), the latest `most`.
    fn latest_communications_work(
        &self,
        dsp: &str,
        before: Option<(i64, &str)>,
        most: usize,
    ) -> Result<Vec<TextConversation>>;
    /// Of the conversations `ids`, those waiting on texts written from `from` on, each with since
    /// when: the first of those after its latest answer, or Done.
    fn communications_waiting_from(
        &self,
        dsp: &str,
        ids: &[String],
        from: i64,
    ) -> Result<Vec<(String, i64)>>;
    /// Notes changed, for the pages waiting on changes, each work conversation waiting by its
    /// texts written in from `from` on, as whether it waits counts only on the live day, which
    /// began or ended: whether any was.
    fn changed_communications_waiting(&self, dsp: &str, from: i64) -> Result<bool>;
    /// Notes changed, for the pages waiting on changes, the conversation of each of `drivers`, by
    /// the source naming them and their ID, or every driver's with none, texted in or not, as the
    /// work phone they have changed: whether any was.
    fn changed_communications_drivers(
        &self,
        dsp: &str,
        drivers: Option<&[(String, String)]>,
    ) -> Result<bool>;
    /// The conversation texts filed so on the line `line` would be in, made with no text if it's
    /// new.
    fn open_communications_text(
        &self,
        dsp: &str,
        line: Option<&str>,
        filed: &Filed,
    ) -> Result<TextConversation>;
    /// The conversation texts filed so on Dispatch Phone's own line are in, once it's made.
    fn communications_filed(&self, dsp: &str, filed: &Filed) -> Result<Option<String>>;
    /// Marks the conversation done without an answer, as the member `by`, while it waits, and
    /// each text in it the Done covers, which stays so wherever it's filed again: those up to
    /// `seen`, the latest the member was shown (when written and the ID), else every one. Whether
    /// it was waiting.
    fn mark_communications_text_done(
        &self,
        dsp: &str,
        id: &str,
        by: &str,
        seen: Option<(i64, &str)>,
    ) -> Result<bool>;
}

/// When the conversation `c`'s latest text out that didn't fail was written: one someone at the
/// DSP wrote or the phone sent itself, as an automation's answers nobody.
macro_rules! last_out {
    () => {
        "(SELECT max(o.at) FROM phones_texts o WHERE o.conversation_id=c.id \
         AND o.direction='out' AND o.automation IS NULL \
         AND coalesce(o.status,'sent')<>'failed')"
    };
}
/// Since when the conversation `c` waits, on texts written from `?1` on: the first text in, but
/// one that came while its number was blocked or one a Done covered, wherever it was filed then,
/// after the latest text out that didn't fail; none when it waits on nothing written from then.
macro_rules! waiting_since {
    () => {
        concat!(
            "(SELECT min(t.at) FROM phones_texts t WHERE t.conversation_id=c.id \
             AND t.direction='in' AND t.blocked=0 AND t.at>=?1 AND t.done_at IS NULL \
             AND t.at>coalesce(",
            last_out!(),
            ",-1))"
        )
    };
}

/// The numbers' conversations of the line `?1` that are listed: those of numbers it didn't block.
fn listed() -> String {
    format!("kind='number' AND line IS ?1 AND number NOT IN {BLOCKED}")
}
/// The listed numbers of the line `?1` waiting on an answer.
fn waiting() -> String {
    format!(
        "FROM communications_text_conversations WHERE state='waiting' AND {}",
        listed()
    )
}
/// A text waiting to be filed, as `Unfiled` reads it, with the line of its phone, from `t`.
const UNFILED: &str = "t.id,t.number,t.at,t.sent_by,d.line FROM phones_texts t \
                       JOIN phones_devices d ON d.id=t.device_id \
                       WHERE t.conversation_id IS NULL";
/// Where a first page starts, as `before`: after every conversation and text.
const END: (i64, &str) = (i64::MAX, "\u{10FFFF}");
/// Where a first page of texts oldest first starts, as `after`: before every text.
const START: (i64, &str) = (i64::MIN, "");

impl TextStore for Store {
    fn communications_text_conversation(
        &self,
        dsp: &str,
        id: &str,
    ) -> Result<Option<TextConversation>> {
        self.dsp(dsp)?.one_as(
            "SELECT * FROM communications_text_conversations WHERE id=?",
            [id],
        )
    }
    fn communications_text_conversations(
        &self,
        dsp: &str,
        ids: &[String],
    ) -> Result<Vec<TextConversation>> {
        self.dsp(dsp)?.query_as(
            "SELECT * FROM communications_text_conversations \
             WHERE id IN (SELECT value FROM json_each(?))",
            [serde_json::to_string(ids)?],
        )
    }
    fn waiting_communications_texts(
        &self,
        dsp: &str,
        line: Option<&str>,
    ) -> Result<Vec<TextConversation>> {
        self.dsp(dsp)?.query_as(
            &format!("SELECT * {} ORDER BY waiting_since,id", waiting()),
            [line],
        )
    }
    fn count_waiting_communications_texts(&self, dsp: &str, line: Option<&str>) -> Result<usize> {
        Ok(self
            .dsp(dsp)?
            .count(&format!("SELECT count(*) {}", waiting()), [line])? as usize)
    }
    fn answered_communications_texts(
        &self,
        dsp: &str,
        line: Option<&str>,
        before: Option<(i64, &str)>,
        most: usize,
    ) -> Result<Vec<TextConversation>> {
        let (at, id) = before.unwrap_or(END);
        self.dsp(dsp)?.query_as(
            &format!(
                "SELECT * FROM communications_text_conversations WHERE state<>'waiting' \
                 AND last_at IS NOT NULL AND {} AND (last_at<?2 OR (last_at=?2 AND id<?3)) \
                 ORDER BY last_at DESC,id DESC LIMIT ?4",
                listed()
            ),
            params![line, at, id, most as i64],
        )
    }
    fn communications_numbers(
        &self,
        dsp: &str,
        line: Option<&str>,
    ) -> Result<Vec<TextConversation>> {
        self.dsp(dsp)?.query_as(
            "SELECT * FROM communications_text_conversations WHERE kind='number' AND line IS ? \
             ORDER BY id",
            [line],
        )
    }
    fn communications_numbers_of(
        &self,
        dsp: &str,
        numbers: &[String],
    ) -> Result<Vec<TextConversation>> {
        self.dsp(dsp)?.query_as(
            "SELECT * FROM communications_text_conversations WHERE kind='number' AND line IS NULL \
             AND number IN (SELECT value FROM json_each(?))",
            [serde_json::to_string(numbers)?],
        )
    }
    fn latest_communications_texts(&self, dsp: &str, ids: &[String]) -> Result<Vec<Text>> {
        texts(
            self,
            dsp,
            "SELECT * FROM phones_texts WHERE id IN (\
             SELECT (SELECT id FROM phones_texts WHERE conversation_id=requested.value \
             ORDER BY at DESC,id DESC LIMIT 1) FROM json_each(?) requested)",
            [serde_json::to_string(ids)?],
        )
    }
    fn latest_communications_texts_in(&self, dsp: &str, ids: &[String]) -> Result<Vec<Text>> {
        texts(
            self,
            dsp,
            "SELECT * FROM phones_texts WHERE id IN (\
             SELECT (SELECT id FROM phones_texts WHERE conversation_id=requested.value \
             AND direction='in' AND blocked=0 ORDER BY at DESC,id DESC LIMIT 1) \
             FROM json_each(?) requested)",
            [serde_json::to_string(ids)?],
        )
    }
    fn communications_texts(
        &self,
        dsp: &str,
        conversation: &str,
        before: Option<(i64, &str)>,
        most: usize,
    ) -> Result<Vec<Text>> {
        let (at, id) = before.unwrap_or(END);
        let mut texts = texts(
            self,
            dsp,
            "SELECT * FROM phones_texts WHERE conversation_id=?1 \
             AND (at<?2 OR (at=?2 AND id<?3)) ORDER BY at DESC,id DESC LIMIT ?4",
            params![conversation, at, id, most as i64],
        )?;
        texts.reverse();
        Ok(texts)
    }
    fn communications_text_window(
        &self,
        dsp: &str,
        conversation: &str,
        anchor: Option<(i64, &str, usize)>,
    ) -> Result<crate::backend::windows::Rows<Text>> {
        use crate::backend::{model::WINDOW, windows::select};
        let db = self.dsp(dsp)?;
        let most = (WINDOW + 1) as i64;
        let mut rows = match anchor {
            None => {
                let left = db.query_as(
                    "SELECT * FROM phones_texts WHERE conversation_id=? \
                     ORDER BY at DESC,id DESC LIMIT ?",
                    params![conversation, most],
                )?;
                select(left, Vec::new(), WINDOW)
            }
            Some((at, id, leading)) => {
                let left = db.query_as(
                    "SELECT * FROM phones_texts WHERE conversation_id=? AND (at,id)<(?,?) \
                     ORDER BY at DESC,id DESC LIMIT ?",
                    params![conversation, at, id, most],
                )?;
                let right = db.query_as(
                    "SELECT * FROM phones_texts WHERE conversation_id=? AND (at,id)>=(?,?) \
                     ORDER BY at,id LIMIT ?",
                    params![conversation, at, id, most],
                )?;
                select(left, right, leading)
            }
        };
        attach(self, dsp, &mut rows.messages)?;
        Ok(rows)
    }
    fn communications_text(&self, dsp: &str, id: &str) -> Result<Option<Text>> {
        Ok(texts(self, dsp, "SELECT * FROM phones_texts WHERE id=?", [id])?.pop())
    }
    fn unfiled_communications_texts_of(&self, dsp: &str, ids: &[String]) -> Result<Vec<Unfiled>> {
        self.dsp(dsp)?.query_as(
            &format!("SELECT {UNFILED} AND t.id IN (SELECT value FROM json_each(?))"),
            [serde_json::to_string(ids)?],
        )
    }
    fn communications_texts_between(&self, dsp: &str, from: i64, to: i64) -> Result<Vec<Text>> {
        self.dsp(dsp)?.query_as(
            "SELECT t.* FROM phones_texts t \
             JOIN communications_text_conversations c ON c.id=t.conversation_id \
             WHERE c.line IS NULL AND t.at>=?1 AND t.at<?2 ORDER BY t.at,t.id",
            [from, to],
        )
    }
    fn communications_texted_at(&self, dsp: &str, number: &str) -> Result<Vec<i64>> {
        let at: Vec<(i64,)> = self.dsp(dsp)?.query_as(
            "SELECT t.at FROM phones_texts t \
             JOIN communications_text_conversations c ON c.id=t.conversation_id \
             WHERE c.line IS NULL AND t.number=?",
            [number],
        )?;
        Ok(at.into_iter().map(|(at,)| at).collect())
    }
    fn unfiled_communications_texts(
        &self,
        dsp: &str,
        on: &On,
        after: Option<(i64, &str)>,
        most: usize,
    ) -> Result<Vec<(i64, String)>> {
        let (at, id) = after.unwrap_or(START);
        self.dsp(dsp)?.query_as(
            &format!(
                "SELECT t.at,t.id FROM phones_texts t JOIN phones_devices d ON d.id=t.device_id \
                 WHERE t.conversation_id IS NULL AND (t.at>?1 OR (t.at=?1 AND t.id>?2)) AND {} \
                 ORDER BY t.at,t.id LIMIT ?3",
                On::includes("d.line", 4)
            ),
            params![at, id, most as i64, on.json()],
        )
    }
    fn queued_communications_text(&self, dsp: &str, id: &str, conversation: &str) -> Result<()> {
        self.dsp(dsp)?.exec(
            "UPDATE phones_texts SET queued_in=? WHERE id=?",
            params![conversation, id],
        )?;
        Ok(())
    }
    fn unplaced_communications_texts(&self, dsp: &str, ids: &[String], at: i64) -> Result<()> {
        self.dsp(dsp)?.exec(
            "UPDATE phones_texts SET unfiled_since=?1 WHERE id IN (SELECT value FROM json_each(?2)) \
             AND conversation_id IS NULL AND unfiled_since IS NULL",
            params![at, serde_json::to_string(ids)?],
        )?;
        Ok(())
    }
    fn overdue_communications_texts(
        &self,
        dsp: &str,
        on: &On,
        since: i64,
        most: usize,
    ) -> Result<Vec<Unfiled>> {
        self.dsp(dsp)?.query_as(
            &format!(
                "SELECT {UNFILED} AND t.unfiled_since<=?1 AND {} ORDER BY t.at,t.id LIMIT ?2",
                On::includes("d.line", 3)
            ),
            params![since, most as i64, on.json()],
        )
    }
    fn place_communications_text(
        &self,
        dsp: &str,
        id: &str,
        line: Option<&str>,
        filed: &Filed,
        sender_name: Option<&str>,
    ) -> Result<String> {
        let db = self.dsp(dsp)?;
        db.transaction(|| {
            let conversation = conversation(&db, line, filed)?;
            // A text from a number blocked as it came never makes its conversation wait.
            let sql = format!("SELECT count(*) FROM {BLOCKED} WHERE number=?2");
            let blocked = match filed {
                Filed::Number(number) => db.count(&sql, params![line, number])? > 0,
                Filed::Driver { .. } | Filed::WorkPhone(_) => false,
            };
            // Only on its own phone's line.
            let placed = origins::place(&db, Transport::Text, id, Some(&conversation), || {
                db.exec(
                    "UPDATE phones_texts SET conversation_id=?,sender_name=coalesce(?,sender_name),blocked=? \
                     WHERE id=? AND conversation_id IS NULL \
                     AND device_id IN (SELECT id FROM phones_devices WHERE line IS ?)",
                    params![conversation, sender_name, blocked, id, line],
                )
            })?;
            ensure(placed == 1, "communications_message_not_found", 404)?;
            Ok(conversation)
        })
    }
    fn settle_communications_texts(
        &self,
        dsp: &str,
        ids: &[String],
    ) -> Result<BTreeSet<Option<String>>> {
        let db = self.dsp(dsp)?;
        db.transaction(|| {
            let filed: Vec<(String, Option<String>)> = db.query_as(
                "SELECT DISTINCT c.id,c.line FROM phones_texts t \
                 JOIN communications_text_conversations c ON c.id=t.conversation_id \
                 WHERE t.id IN (SELECT value FROM json_each(?))",
                [serde_json::to_string(ids)?],
            )?;
            for (conversation, _) in &filed {
                settle(&db, conversation)?;
            }
            Ok(filed.into_iter().map(|(_, line)| line).collect())
        })
    }
    fn refile_communications_texts(
        &self,
        dsp: &str,
        moves: &[(String, Filed)],
    ) -> Result<BTreeSet<String>> {
        let db = self.dsp(dsp)?;
        db.transaction(|| {
            let mut touched = BTreeSet::new();
            for (text, filed) in moves {
                let to = conversation(&db, None, filed)?;
                let Some(was) = filed_in(&db, text)? else {
                    continue;
                };
                if was == to {
                    continue;
                }
                origins::change(&db, Transport::Text, text, Some(&to), || {
                    db.exec(
                        "UPDATE phones_texts SET conversation_id=? WHERE id=?",
                        params![to, text],
                    )
                })?;
                touched.insert(was);
                touched.insert(to);
            }
            for conversation in &touched {
                settle(&db, conversation)?;
            }
            Ok(touched)
        })
    }
    fn communications_drivers(
        &self,
        dsp: &str,
        source: &str,
        ids: &[String],
    ) -> Result<Vec<TextConversation>> {
        self.dsp(dsp)?.query_as(
            "SELECT * FROM communications_text_conversations WHERE source=? \
             AND driver_id IN (SELECT value FROM json_each(?))",
            params![source, serde_json::to_string(ids)?],
        )
    }
    fn communications_work_from(&self, dsp: &str, from: i64) -> Result<Vec<TextConversation>> {
        self.dsp(dsp)?.query_as(
            "SELECT * FROM communications_text_conversations WHERE kind='work' AND last_at>=?",
            [from],
        )
    }
    fn communications_work(&self, dsp: &str) -> Result<Vec<TextConversation>> {
        self.dsp(dsp)?.query_as(
            "SELECT * FROM communications_text_conversations \
             WHERE kind='work' AND last_at IS NOT NULL",
            [],
        )
    }
    fn communications_work_numbers(&self, dsp: &str) -> Result<HashMap<String, Vec<String>>> {
        let texted: Vec<(String, String)> = self.dsp(dsp)?.query_as(
            "SELECT DISTINCT t.conversation_id,t.number FROM phones_texts t \
             JOIN communications_text_conversations c ON c.id=t.conversation_id \
             WHERE c.kind='work'",
            [],
        )?;
        let mut numbers: HashMap<String, Vec<String>> = HashMap::new();
        for (conversation, number) in texted {
            numbers.entry(conversation).or_default().push(number);
        }
        Ok(numbers)
    }
    fn waiting_communications_work(&self, dsp: &str) -> Result<Vec<TextConversation>> {
        self.dsp(dsp)?.query_as(
            "SELECT * FROM communications_text_conversations WHERE kind='work' AND state='waiting'",
            [],
        )
    }
    fn latest_communications_work(
        &self,
        dsp: &str,
        before: Option<(i64, &str)>,
        most: usize,
    ) -> Result<Vec<TextConversation>> {
        let (at, id) = before.unwrap_or(END);
        self.dsp(dsp)?.query_as(
            "SELECT * FROM communications_text_conversations WHERE kind='work' \
             AND last_at IS NOT NULL AND (last_at<?1 OR (last_at=?1 AND id<?2)) \
             ORDER BY last_at DESC,id DESC LIMIT ?3",
            params![at, id, most as i64],
        )
    }
    fn communications_waiting_from(
        &self,
        dsp: &str,
        ids: &[String],
        from: i64,
    ) -> Result<Vec<(String, i64)>> {
        self.dsp(dsp)?.query_as(
            concat!(
                "SELECT id,since FROM (SELECT c.id,",
                waiting_since!(),
                " AS since FROM communications_text_conversations c \
                 WHERE c.id IN (SELECT value FROM json_each(?2))) WHERE since IS NOT NULL"
            ),
            params![from, serde_json::to_string(ids)?],
        )
    }
    fn changed_communications_waiting(&self, dsp: &str, from: i64) -> Result<bool> {
        let db = self.dsp(dsp)?;
        changed(
            &db,
            "SELECT id FROM communications_text_conversations WHERE kind='work' \
             AND state='waiting' AND last_at>=?",
            [from],
        )
    }
    fn changed_communications_drivers(
        &self,
        dsp: &str,
        drivers: Option<&[(String, String)]>,
    ) -> Result<bool> {
        let drivers = drivers.map(serde_json::to_string).transpose()?;
        let db = self.dsp(dsp)?;
        changed(
            &db,
            "SELECT id FROM communications_text_conversations WHERE kind='work' \
             AND driver_id IS NOT NULL AND (?1 IS NULL OR (source,driver_id) IN \
             (SELECT json_extract(value,'$[0]'),json_extract(value,'$[1]') \
             FROM json_each(?1)))",
            [drivers],
        )
    }
    fn open_communications_text(
        &self,
        dsp: &str,
        line: Option<&str>,
        filed: &Filed,
    ) -> Result<TextConversation> {
        let db = self.dsp(dsp)?;
        db.transaction(|| {
            let id = conversation(&db, line, filed)?;
            db.one_as(
                "SELECT * FROM communications_text_conversations WHERE id=?",
                [&id],
            )?
            .ok_or_else(|| Error::new("communications_conversation_not_found", 404))
        })
    }
    fn communications_filed(&self, dsp: &str, filed: &Filed) -> Result<Option<String>> {
        let db = self.dsp(dsp)?;
        found(&db, None, filed)
    }
    fn mark_communications_text_done(
        &self,
        dsp: &str,
        id: &str,
        by: &str,
        seen: Option<(i64, &str)>,
    ) -> Result<bool> {
        let (until, last) = seen.unwrap_or(END);
        let db = self.dsp(dsp)?;
        db.transaction(|| {
            let at = now();
            let marked = db.exec(
                "UPDATE communications_text_conversations SET done_at=?,done_by=? \
                 WHERE id=? AND state='waiting'",
                params![at, by, id],
            )?;
            if marked > 0 {
                db.exec(
                    "UPDATE phones_texts SET done_at=?1,done_by=?2 \
                     WHERE conversation_id=?3 AND direction='in' AND done_at IS NULL \
                     AND (at<?4 OR (at=?4 AND id<=?5))",
                    params![at, by, id, until, last],
                )?;
                settle(&db, id)?;
            }
            Ok(marked > 0)
        })
    }
}

/// The conversation a text filed so on the line `line` is in, made if it's new: its ID. Another
/// line's texts are only ever filed under their number.
fn conversation(db: &Db, line: Option<&str>, filed: &Filed) -> Result<String> {
    if let Some(id) = found(db, line, filed)? {
        return Ok(id);
    }
    let (kind, source, driver, number) = match filed {
        Filed::Driver { source, id } => ("work", Some(source), Some(id), None),
        Filed::WorkPhone(number) => ("work", None, None, Some(number)),
        Filed::Number(number) => ("number", None, None, Some(number)),
    };
    let id = crypto::id(TEXT_PREFIX)?;
    db.exec(
        "INSERT INTO communications_text_conversations (id,kind,source,driver_id,number,line) \
         VALUES (?,?,?,?,?,?)",
        params![id, kind, source, driver, number, line],
    )?;
    Ok(id)
}
/// The conversation a text filed so on the line `line` is in, once it's made: its ID.
fn found(db: &Db, line: Option<&str>, filed: &Filed) -> Result<Option<String>> {
    let sql = "SELECT id FROM communications_text_conversations \
               WHERE kind=? AND number=? AND line IS ? AND driver_id IS NULL";
    let found: Option<(String,)> = match filed {
        Filed::Driver { source, id } => db.one_as(
            "SELECT id FROM communications_text_conversations \
             WHERE source=? AND driver_id=? AND line IS ?",
            params![source, id, line],
        )?,
        Filed::WorkPhone(number) => db.one_as(sql, params!["work", number, line])?,
        Filed::Number(number) => db.one_as(sql, params!["number", number, line])?,
    };
    Ok(found.map(|(id,)| id))
}

/// Notes changed, for the pages waiting on changes, each conversation `sql` reads the ID of:
/// whether any was.
fn changed(db: &Db, sql: &str, params: impl Params) -> Result<bool> {
    db.transaction(|| {
        let changed: Vec<(String,)> = db.query_as(sql, params)?;
        for (id,) in &changed {
            changed_conversation(db, id)?;
        }
        Ok(!changed.is_empty())
    })
}

/// The conversation the text `id` is filed in, if it's filed.
fn filed_in(db: &Db, id: &str) -> Result<Option<String>> {
    let found: Option<(Option<String>,)> =
        db.one_as("SELECT conversation_id FROM phones_texts WHERE id=?", [id])?;
    Ok(found.and_then(|(conversation,)| conversation))
}

/// The DSP's texts `sql` reads, each with its files as the phone side keeps them.
fn texts(db: &Store, dsp: &str, sql: &str, params: impl Params) -> Result<Vec<Text>> {
    let mut texts: Vec<Text> = db.dsp(dsp)?.query_as(sql, params)?;
    attach(db, dsp, &mut texts)?;
    Ok(texts)
}

fn attach(db: &Store, dsp: &str, texts: &mut [Text]) -> Result<()> {
    let ids: Vec<String> = texts.iter().map(|text| text.id.clone()).collect();
    let mut files = db.phones_files_of(dsp, &ids)?;
    for text in texts {
        text.files = files.remove(&text.id).unwrap_or_default();
    }
    Ok(())
}

/// Keeps whether the conversation waits on an answer, and since when, from its texts and which a
/// Done covered, done when it was marked so after its latest answer, and notes it changed: by all
/// its texts, whichever day they were written (`waiting_since`, from the earliest).
fn settle(db: &Db, conversation: &str) -> Result<()> {
    let (since, done): (Option<i64>, bool) = db
        .one_as(
            concat!(
                "SELECT ",
                waiting_since!(),
                ",coalesce(c.done_at,-1)>coalesce(",
                last_out!(),
                ",-1) FROM communications_text_conversations c WHERE c.id=?2"
            ),
            params![i64::MIN, conversation],
        )?
        .ok_or_else(|| Error::new("communications_conversation_not_found", 404))?;
    let state = if since.is_some() {
        ConversationState::Waiting
    } else if done {
        ConversationState::Done
    } else {
        ConversationState::Responded
    };
    db.exec(
        "UPDATE communications_text_conversations SET state=?2,waiting_since=?3,\
         last_at=(SELECT max(at) FROM phones_texts WHERE conversation_id=?1) \
         WHERE id=?1",
        params![conversation, state, since],
    )?;
    changed_conversation(db, conversation)
}

/// Communications' migration 6: Done marks each text it covered (`communications_texts.done_at`,
/// `done_by`), so it stays handled wherever it's filed again; each text a conversation's Done
/// covered as it stands, written before it, is marked so. On the copy that kept the texts filed
/// until migration 9, which takes the marks onto the texts' own rows.
pub(crate) fn add_text_done(db: &Db) -> Result<()> {
    add_column(db, "communications_texts", "done_at", "INTEGER")?;
    add_column(db, "communications_texts", "done_by", "TEXT")?;
    db.exec(
        "UPDATE communications_texts SET \
         done_at=(SELECT c.done_at FROM communications_text_conversations c \
         WHERE c.id=communications_texts.conversation_id),\
         done_by=(SELECT c.done_by FROM communications_text_conversations c \
         WHERE c.id=communications_texts.conversation_id) \
         WHERE direction='in' AND done_at IS NULL AND at<=(SELECT c.done_at \
         FROM communications_text_conversations c WHERE c.id=communications_texts.conversation_id)",
        [],
    )?;
    Ok(())
}

/// Communications' migration 9: each text is filed on the phone side's row of it, `phones_texts`,
/// which alone keeps it from now on: the conversation it's in (`conversation_id`, none while it
/// waits to be filed), the name its sender was shown by as it was filed (`sender_name`), whether
/// its number was blocked as it came (`blocked`), and the Done that covered it (`done_at`,
/// `done_by`), each copied as `communications_texts` kept it, never worked out again. A text that
/// copy never had, as one changed after the copy last read the phone side, waits to be filed,
/// which the next upkeep does; a conversation whose texts changed after that read is settled from
/// them as they are. Migration 10 then drops the copy, and how far it read
/// (`communications_texting`). Each step is taken only if it wasn't.
pub(crate) fn add_filing(db: &Db) -> Result<()> {
    add_column(
        db,
        "phones_texts",
        "conversation_id",
        "TEXT REFERENCES communications_text_conversations (id)",
    )?;
    add_column(db, "phones_texts", "sender_name", "TEXT")?;
    // Settling, below, reads the automation a text was sent for, which a database this old gets
    // only with migration 28: added here first, which that one then finds done.
    add_column(db, "phones_texts", "automation", "TEXT")?;
    add_column(db, "phones_texts", "blocked", "INTEGER NOT NULL DEFAULT 0")?;
    add_column(db, "phones_texts", "done_at", "INTEGER")?;
    add_column(db, "phones_texts", "done_by", "TEXT")?;
    db.exec(
        "CREATE INDEX IF NOT EXISTS phones_texts_filed ON phones_texts (conversation_id, at, id)",
        [],
    )?;
    db.exec(
        "CREATE INDEX IF NOT EXISTS phones_texts_written ON phones_texts (at)",
        [],
    )?;
    db.exec(
        "UPDATE phones_texts SET conversation_id=c.conversation_id,sender_name=c.sender_name,\
         blocked=c.blocked,done_at=c.done_at,done_by=c.done_by FROM communications_texts c \
         WHERE c.id=phones_texts.id AND phones_texts.conversation_id IS NULL",
        [],
    )?;
    let changed: Vec<(String,)> = db.query_as(
        "SELECT DISTINCT conversation_id FROM phones_texts WHERE conversation_id IS NOT NULL \
         AND change>(SELECT coalesce(max(read_to),0) FROM communications_texting)",
        [],
    )?;
    for (conversation,) in changed {
        settle(db, &conversation)?;
    }
    Ok(())
}
