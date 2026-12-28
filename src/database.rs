use std::collections::HashMap;
use std::io;

use crate::persist::{Reader, Writer};
use crate::read::invalid;

#[derive(Clone, Default)]
pub(crate) struct Database {
    tables: Vec<(String, Table)>,
    active: Option<String>,
}

#[derive(Clone, Default)]
struct Table {
    columns: HashMap<String, usize>,
    defaults: Vec<String>,
    rows: Vec<Vec<String>>,
    cursor: usize,
    persistent: bool,
}

impl Database {
    pub(crate) fn encode(&self, w: &mut Writer) {
        w.len(self.tables.len());
        for (name, table) in &self.tables {
            w.str(name);
            let mut columns: Vec<_> = table.columns.iter().collect();
            columns.sort_by_key(|(name, _)| *name);
            w.len(columns.len());
            for (name, index) in columns {
                w.str(name);
                w.u64(*index as u64);
            }
            w.len(table.defaults.len());
            for value in &table.defaults {
                w.str(value);
            }
            w.len(table.rows.len());
            for row in &table.rows {
                w.len(row.len());
                for value in row {
                    w.str(value);
                }
            }
            w.u64(table.cursor as u64);
            w.bool(table.persistent);
        }
        w.bool(self.active.is_some());
        if let Some(name) = &self.active {
            w.str(name);
        }
    }

    pub(crate) fn decode(r: &mut Reader<'_>) -> io::Result<Database> {
        let mut tables = Vec::new();
        for _ in 0..r.len()? {
            let name = r.str()?;
            let mut columns = HashMap::new();
            for _ in 0..r.len()? {
                let column = r.str()?;
                let index = usize::try_from(r.u64()?).map_err(|_| invalid("saved column index"))?;
                columns.insert(column, index);
            }
            let defaults = (0..r.len()?).map(|_| r.str()).collect::<io::Result<_>>()?;
            let rows = (0..r.len()?)
                .map(|_| (0..r.len()?).map(|_| r.str()).collect::<io::Result<_>>())
                .collect::<io::Result<_>>()?;
            let cursor = usize::try_from(r.u64()?).map_err(|_| invalid("saved database cursor"))?;
            tables.push((
                name,
                Table {
                    columns,
                    defaults,
                    rows,
                    cursor,
                    persistent: r.bool()?,
                },
            ));
        }
        let active = if r.bool()? { Some(r.str()?) } else { None };
        Ok(Self { tables, active })
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Restore non-persistent tables from a save slot while keeping live persistent (Status) tables.
    pub fn restore_from_save(&mut self, saved: Database) {
        let persistent: Vec<(String, Table)> = self
            .tables
            .drain(..)
            .filter(|(_, table)| table.persistent)
            .collect();
        let mut tables: Vec<(String, Table)> = saved
            .tables
            .into_iter()
            .filter(|(name, table)| {
                !table.persistent || !persistent.iter().any(|(live, _)| live == name)
            })
            .collect();
        tables.extend(persistent);
        let active = saved
            .active
            .filter(|name| tables.iter().any(|(key, _)| key == name));
        self.tables = tables;
        self.active = active;
    }

    pub fn delete(&mut self, name: &str) -> bool {
        let Some(index) = self.tables.iter().position(|(key, _)| key == name) else {
            return false;
        };
        self.tables.remove(index);
        if self.active.as_deref() == Some(name) {
            self.active = None;
        }
        true
    }

    pub fn tables_count(&self) -> usize {
        self.tables.len()
    }

    pub fn table_info(&self, index: usize) -> Option<(&str, bool)> {
        self.tables
            .get(index)
            .map(|(name, table)| (name.as_str(), table.persistent))
    }

    fn get(&self, name: &str) -> Option<&Table> {
        self.tables
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, table)| table)
    }

    fn get_mut(&mut self, name: &str) -> Option<&mut Table> {
        self.tables
            .iter_mut()
            .find(|(key, _)| key == name)
            .map(|(_, table)| table)
    }

    pub fn named_count(&self, name: &str) -> i32 {
        self.get(name).map_or(-1, |table| table.rows.len() as i32)
    }

    pub fn direct_text(
        &mut self,
        table: &str,
        condition: (&str, &str),
        ignore_case: bool,
        partial: bool,
        field: &str,
    ) -> Option<&str> {
        let table = self.get_mut(table)?;
        let (key, query) = condition;
        let key = *table.columns.get(key)?;
        let field = *table.columns.get(field)?;
        let query = if ignore_case {
            query.to_lowercase()
        } else {
            query.to_owned()
        };
        let cursor = table.rows.iter().position(|row| {
            row.get(key).is_some_and(|value| {
                let value = if ignore_case {
                    std::borrow::Cow::Owned(value.to_lowercase())
                } else {
                    std::borrow::Cow::Borrowed(value.as_str())
                };
                if partial {
                    value.contains(&query)
                } else {
                    value == query
                }
            })
        })?;
        // Direct getters select the matching record of that table. Scripts subsequently
        // inspect its other fields with DBGetStr (notably the dictionary's effect flag).
        table.cursor = cursor;
        table.rows[cursor].get(field).map(String::as_str)
    }

    pub fn create(&mut self, name: String, persistent: bool) {
        let table = Table {
            persistent,
            ..Table::default()
        };
        if let Some(existing) = self.get_mut(&name) {
            *existing = table;
        } else {
            self.tables.push((name.clone(), table));
        }
        self.active = Some(name);
    }

    pub fn add_field(&mut self, name: String, default: String) -> bool {
        let Ok(table) = self.current() else {
            return false;
        };
        if table.columns.contains_key(&name) {
            return true;
        }
        let index = table.columns.values().copied().max().map_or(0, |m| m + 1);
        table.columns.insert(name, index);
        if table.defaults.len() <= index {
            table.defaults.resize(index + 1, String::new());
        }
        table.defaults[index].clone_from(&default);
        if !default.is_empty() {
            for row in &mut table.rows {
                if row.len() <= index {
                    row.resize(index + 1, String::new());
                }
                row[index].clone_from(&default);
            }
        }
        true
    }

    pub fn add_record(&mut self) -> bool {
        let Ok(table) = self.current() else {
            return false;
        };
        table.rows.push(table.defaults.clone());
        table.cursor = table.rows.len() - 1;
        true
    }

    pub fn delete_record(&mut self) -> bool {
        let Ok(table) = self.current() else {
            return false;
        };
        if table.cursor >= table.rows.len() {
            return false;
        }
        table.rows.remove(table.cursor);
        if table.cursor >= table.rows.len() {
            table.cursor = table.rows.len().saturating_sub(1);
        }
        true
    }

    pub fn activate(&mut self, name: &str) -> bool {
        self.active = self.get(name).map(|_| name.to_owned());
        self.active.is_some()
    }

    pub fn active_name(&self) -> &str {
        self.active
            .as_deref()
            .filter(|name| self.get(name).is_some())
            .unwrap_or("")
    }

    pub fn load(&mut self, tsv: &str) -> Result<(), String> {
        let mut lines = tsv.split('\n').map(|line| line.trim_end_matches('\r'));
        let header = lines
            .next()
            .ok_or("table has no TSV header")?
            .trim_start_matches('\u{feff}');
        let columns = header
            .split('\t')
            .enumerate()
            .map(|(index, name)| {
                (
                    name.split_whitespace().next().unwrap_or("").to_owned(),
                    index,
                )
            })
            .collect();
        let rows = lines
            .filter(|line| !line.is_empty())
            .map(|line| line.split('\t').map(str::to_owned).collect())
            .collect();
        let table = self.current()?;
        table.columns = columns;
        table.defaults = vec![String::new(); table.columns.len()];
        table.rows = rows;
        table.cursor = 0;
        Ok(())
    }

    pub fn text(&self, field: &str) -> &str {
        self.active
            .as_ref()
            .and_then(|name| self.get(name))
            .and_then(|table| table.cell(field))
            .unwrap_or("")
    }

    pub fn set_text(&mut self, field: &str, value: String) -> bool {
        let Ok(table) = self.current() else {
            return false;
        };
        let Some(&index) = table.columns.get(field) else {
            return false;
        };
        let Some(row) = table.rows.get_mut(table.cursor) else {
            return false;
        };
        if row.len() <= index {
            row.resize(index + 1, String::new());
        }
        row[index] = value;
        true
    }

    pub fn first(&mut self) -> bool {
        self.seek(0)
    }

    pub fn next(&mut self) -> bool {
        let position = self.position();
        position >= 0 && self.seek(position.saturating_add(1))
    }

    pub fn prior(&mut self) -> bool {
        let position = self.position();
        position > 0 && self.seek(position - 1)
    }

    pub fn position(&self) -> i32 {
        self.active
            .as_ref()
            .and_then(|name| self.get(name))
            .filter(|table| table.cursor < table.rows.len())
            .map_or(-1, |table| table.cursor as i32)
    }

    pub fn seek(&mut self, row: i32) -> bool {
        let Ok(table) = self.current() else {
            return false;
        };
        if row < 0 || row as usize >= table.rows.len() {
            return false;
        }
        table.cursor = row as usize;
        true
    }

    pub fn count(&self) -> i32 {
        self.active
            .as_deref()
            .map_or(-1, |name| self.named_count(name))
    }

    pub fn locate(&mut self, field: &str, value: &str) -> bool {
        let Ok(table) = self.current() else {
            return false;
        };
        let Some(&index) = table.columns.get(field) else {
            return false;
        };
        if let Some(cursor) = table
            .rows
            .iter()
            .position(|row| row.get(index).is_some_and(|cell| cell == value))
        {
            table.cursor = cursor;
            true
        } else {
            false
        }
    }

    pub fn extract(&mut self, dest: &str, field: &str, value: &str) -> bool {
        let Some(active) = self.active.clone() else {
            return false;
        };
        let Some(source) = self.get(&active) else {
            return false;
        };
        let Some(&index) = source.columns.get(field) else {
            return false;
        };
        let columns = source.columns.clone();
        let defaults = source.defaults.clone();
        let rows: Vec<Vec<String>> = source
            .rows
            .iter()
            .filter(|row| row.get(index).is_some_and(|cell| cell == value))
            .cloned()
            .collect();
        if let Some(target) = self.get_mut(dest) {
            target.columns = columns;
            target.defaults = defaults;
            target.rows = rows;
            target.cursor = 0;
        } else {
            self.tables.push((
                dest.to_owned(),
                Table {
                    columns,
                    defaults,
                    rows,
                    cursor: 0,
                    persistent: false,
                },
            ));
        }
        true
    }

    fn current(&mut self) -> Result<&mut Table, String> {
        let active = self.active.clone().ok_or("no active table")?;
        self.get_mut(&active)
            .ok_or_else(|| "no active table".into())
    }
}

impl Table {
    fn cell(&self, field: &str) -> Option<&str> {
        let index = *self.columns.get(field)?;
        self.rows.get(self.cursor)?.get(index).map(String::as_str)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn database_round_trip_preserves_all_tables_and_active_cursor() {
        let mut db = Database::default();
        db.create("persistent".into(), true);
        db.add_field("id".into(), "default id".into());
        db.add_field("text".into(), "default text".into());
        db.add_record();
        db.set_text("text", "first\trow\n日本語".into());
        db.add_record();
        db.set_text("id", "second".into());
        db.create("temporary".into(), false);
        db.load("id\ttext\textra\n1\tshort\n2\tlong\tvalue")
            .unwrap();
        db.seek(1);
        db.create("empty".into(), false);
        db.activate("persistent");
        let mut w = Writer::default();
        db.encode(&mut w);
        let mut r = Reader::new(&w.bytes);
        let mut restored = Database::decode(&mut r).unwrap();
        assert!(r.input.is_empty());
        assert_eq!(restored.tables_count(), 3);
        assert_eq!(restored.table_info(0), Some(("persistent", true)));
        assert_eq!(restored.table_info(1), Some(("temporary", false)));
        assert_eq!(restored.table_info(2), Some(("empty", false)));
        assert_eq!(restored.active_name(), "persistent");
        assert_eq!(restored.position(), 1);
        assert_eq!(restored.text("id"), "second");
        restored.first();
        assert_eq!(restored.text("text"), "first\trow\n日本語");
        restored.add_record();
        assert_eq!(restored.text("id"), "default id");
        assert_eq!(restored.text("text"), "default text");
        restored.activate("temporary");
        assert_eq!(restored.position(), 1);
        assert_eq!(restored.text("extra"), "value");
        restored.first();
        assert_eq!(restored.text("extra"), "");
        restored.activate("empty");
        assert_eq!(restored.position(), -1);

        // Re-encoding preserves even ragged TSV rows exactly, and no active table is valid.
        let mut copy = Writer::default();
        Database::decode(&mut Reader::new(&w.bytes))
            .unwrap()
            .encode(&mut copy);
        assert_eq!(copy.bytes, w.bytes);
        db.activate("absent");
        let mut w = Writer::default();
        db.encode(&mut w);
        assert!(
            Database::decode(&mut Reader::new(&w.bytes))
                .unwrap()
                .active
                .is_none()
        );
    }

    #[test]
    fn table_info_preserves_order_and_persistence_across_reverse_cleanup() {
        let mut db = Database::default();
        db.create("temp1".into(), false);
        db.create("keep".into(), true);
        db.create("temp2".into(), false);
        assert_eq!(db.tables_count(), 3);
        assert_eq!(db.table_info(0), Some(("temp1", false)));
        assert_eq!(db.table_info(1), Some(("keep", true)));
        assert_eq!(db.table_info(2), Some(("temp2", false)));
        assert_eq!(db.table_info(3), None);

        for index in (0..db.tables_count()).rev() {
            let Some((name, persistent)) = db.table_info(index) else {
                continue;
            };
            let name = name.to_owned();
            if !persistent {
                assert!(db.delete(&name));
            }
        }
        assert_eq!(db.tables_count(), 1);
        assert_eq!(db.table_info(0), Some(("keep", true)));
    }

    #[test]
    fn add_field_add_record_and_delete_record_clamp_cursor() {
        let mut db = Database::default();
        db.create("chat".into(), false);
        assert!(db.add_field("id".into(), "0".into()));
        assert!(db.add_field("label".into(), "default".into()));
        assert!(db.add_record());
        assert!(db.add_record());
        assert_eq!(db.count(), 2);
        assert_eq!(db.position(), 1);
        assert_eq!(db.text("label"), "default");
        assert!(db.set_text("id", "2".into()));
        assert!(db.seek(0));
        assert!(db.set_text("id", "1".into()));

        // Deleting last record clamps cursor to the new final row.
        assert!(db.seek(1));
        assert!(db.delete_record());
        assert_eq!(db.count(), 1);
        assert_eq!(db.position(), 0);
        assert_eq!(db.text("id"), "1");

        // Deleting the final remaining row leaves an empty table safely.
        assert!(db.delete_record());
        assert_eq!(db.count(), 0);
        assert_eq!(db.position(), -1);
        assert!(!db.delete_record());
    }

    #[test]
    fn extract_copies_matching_rows_into_new_or_existing_table() {
        let mut db = Database::default();
        db.create("src".into(), true);
        db.add_field("arc".into(), String::new());
        db.add_field("id".into(), String::new());
        for (arc, id) in [("A", "1"), ("B", "2"), ("A", "3")] {
            db.add_record();
            db.set_text("arc", arc.into());
            db.set_text("id", id.into());
        }

        assert!(db.extract("filtered", "arc", "A"));
        assert!(db.activate("filtered"));
        assert_eq!(db.count(), 2);
        assert_eq!(db.text("id"), "1");
        assert!(db.next());
        assert_eq!(db.text("id"), "3");

        // Re-extracting into an existing destination overwrites previous rows.
        assert!(db.activate("src"));
        assert!(db.extract("filtered", "arc", "B"));
        assert!(db.activate("filtered"));
        assert_eq!(db.count(), 1);
        assert_eq!(db.text("id"), "2");
    }

    #[test]
    fn locate_and_extract_return_false_without_active_table_or_field() {
        let mut db = Database::default();
        assert!(!db.locate("id", "1"));
        assert!(!db.extract("dest", "id", "1"));

        db.create("t".into(), false);
        db.add_field("id".into(), String::new());
        db.add_record();
        db.set_text("id", "1".into());
        assert!(db.locate("id", "1"));
        assert!(!db.locate("missing_col", "1"));
        assert!(!db.extract("dest", "missing_col", "1"));

        assert!(!db.activate("absent"));
        assert!(!db.locate("id", "1"));
        assert!(!db.extract("dest", "id", "1"));
    }

    #[test]
    fn restore_from_save_keeps_live_persistent_tables() {
        let mut live = Database::default();
        live.create("status_tbl".into(), true);
        live.add_field("v".into(), String::new());
        live.add_record();
        live.set_text("v", "updated".into());
        live.create("temp_live".into(), false);
        live.add_field("v".into(), String::new());
        live.add_record();
        live.set_text("v", "discard".into());

        let mut saved = Database::default();
        saved.create("status_tbl".into(), true);
        saved.add_field("v".into(), String::new());
        saved.add_record();
        saved.set_text("v", "stale".into());
        saved.create("temp_saved".into(), false);
        saved.add_field("v".into(), String::new());
        saved.add_record();
        saved.set_text("v", "restored".into());
        saved.activate("temp_saved");

        live.restore_from_save(saved);
        assert_eq!(live.active_name(), "temp_saved");
        assert_eq!(live.text("v"), "restored");
        assert!(!live.activate("temp_live"));
        assert!(live.activate("status_tbl"));
        assert_eq!(live.text("v"), "updated");
    }
}
