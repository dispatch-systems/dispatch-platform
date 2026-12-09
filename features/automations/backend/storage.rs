//! Automations's storage: its `automations_items` table, in each DSP's own database.
//! Only this crate writes SQL against it.
use dispatch_core::{
    Result,
    db::{FromRow, Row, Store, iso},
    foundation::crypto,
};
use rusqlite::params;
use serde::Serialize;

/// One row of `automations_items`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AutomationsItem {
    pub id: String,
    pub name: String,
    pub created_at: String,
}
impl FromRow for AutomationsItem {
    fn from_row(row: &Row<'_>) -> Result<Self> {
        Ok(Self {
            id: row.get("id")?,
            name: row.get("name")?,
            created_at: row.get("created_at")?,
        })
    }
}

/// What Automations reads and writes for one DSP.
pub trait AutomationsStore {
    fn automations_items(&self, dsp: &str) -> Result<Vec<AutomationsItem>>;
    fn add_automations_item(&self, dsp: &str, name: &str) -> Result<AutomationsItem>;
}
impl AutomationsStore for Store {
    fn automations_items(&self, dsp: &str) -> Result<Vec<AutomationsItem>> {
        let db = self.dsp(dsp)?;
        db.query_as("SELECT * FROM automations_items ORDER BY created_at,id", [])
    }
    fn add_automations_item(&self, dsp: &str, name: &str) -> Result<AutomationsItem> {
        let item = AutomationsItem {
            id: crypto::token()?,
            name: name.to_owned(),
            created_at: iso(),
        };
        let db = self.dsp(dsp)?;
        db.exec(
            "INSERT INTO automations_items (id,name,created_at) VALUES (?,?,?)",
            params![item.id, item.name, item.created_at],
        )?;
        Ok(item)
    }
}

#[cfg(test)]
#[path = "../tests/backend/storage.rs"]
mod tests;
