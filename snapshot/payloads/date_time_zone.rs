//! In-window zone search. A staged selection owns the same TZif snapshot
//! throughout the preview and is discarded on Cancel or window close.
use gultall_settings::timezone::{Catalog, Config, Id, Zone};

pub const ROWS: usize = 5;

pub struct Picker {
    source: Option<(Config, Catalog)>,
    pub selected: Option<Zone>,
    pub query: crate::path_field::Field,
    top: usize,
}

impl Picker {
    pub fn new() -> Self {
        Self {
            source: None,
            selected: None,
            query: crate::path_field::Field::empty(),
            top: 0,
        }
    }

    pub fn open(&mut self) -> Result<(), i64> {
        self.source = None;
        let previous = self.selected.take();
        let config = Config::load()?;
        let catalog = config.catalog()?;
        self.selected = previous.and_then(|zone| config.zone(zone.id).ok());
        self.source = Some((config, catalog));
        Ok(())
    }

    fn matches(&self) -> impl Iterator<Item = Id> + '_ {
        let query = &self.query.bytes[..];
        self.source
            .iter()
            .flat_map(|(_, zones)| zones.ids().iter().copied())
            .filter(move |id| {
                query.is_empty()
                    || id
                        .as_str()
                        .as_bytes()
                        .windows(query.len())
                        .any(|part| part.eq_ignore_ascii_case(query))
            })
    }

    pub fn rows(&self) -> impl Iterator<Item = Id> + '_ {
        self.matches().skip(self.top).take(ROWS)
    }

    pub fn query_changed(&mut self) {
        self.top = 0;
    }

    pub fn scroll(&mut self, delta: isize) {
        self.top = self
            .top
            .saturating_add_signed(delta)
            .min(self.matches().count().saturating_sub(ROWS));
    }

    pub fn select(&mut self, row: usize) -> Result<(), i64> {
        let id = self.rows().nth(row).ok_or(-2)?;
        self.selected = Some(self.source.as_ref().ok_or(-2)?.0.zone(id)?);
        Ok(())
    }
}
