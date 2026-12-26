use super::StorageInitializerRegistry;
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Represents a collection of values initialized from a CSV slice.
#[derive(Debug)]
struct SliceInit {
    values: HashMap<u32, HashMap<String, String>>,
}

/// Initializes storage with values loaded from CSV files for specific agents.
///
/// This struct is responsible for reading CSV files named according to a convention that includes
/// the agent ID and loading those values into a structured format for easy access and initialization
/// of storage components.
#[derive(Debug)]
pub struct CsvStorageInitializer {
    agent_id: u64,
    base_path: PathBuf,
    slices: Arc<Mutex<RefCell<HashMap<String, SliceInit>>>>,
}

impl CsvStorageInitializer {
    /// Creates a new `CsvStorageInitializer`.
    ///
    /// # Parameters
    ///
    /// - `dir`: The base directory where CSV files are located.
    /// - `agent_id`: The unique identifier for the agent.
    ///
    /// # Returns
    ///
    /// Returns an instance of `CsvStorageInitializer` configured to load data from the specified directory
    /// and for the specified agent.
    pub fn new(dir: PathBuf, agent_id: u64) -> Self {
        Self {
            agent_id,
            base_path: dir,
            slices: Arc::new(Mutex::new(RefCell::new(Default::default()))),
        }
    }

    fn load_slice(&self, name: &str) -> SliceInit {
        let filename = format!("{name}-{}.csv", self.agent_id);
        let slice = if let Ok(mut values) =
            csv::Reader::from_path(self.base_path.join(Path::new(&filename)))
        {
            values
                .deserialize()
                .filter_map(|record: Result<HashMap<String, String>, _>| {
                    // Every column is text, so that a pin such as 0042 stays as it is written.
                    let mut columns = record
                        .map_err(|err| log::warn!("Error parsing csv entry - {err}"))
                        .ok()?;
                    let id = columns.remove("id").and_then(|id| id.trim().parse().ok());
                    if id.is_none() {
                        log::warn!("Skipping a csv entry without a valid id in {filename}");
                    }
                    Some((id?, columns))
                })
                .collect()
        } else {
            Default::default()
        };
        SliceInit { values: slice }
    }
}

impl StorageInitializerRegistry for CsvStorageInitializer {
    fn initial_values_for(&self, name: &str, bot_id: u32) -> HashMap<String, String> {
        self.slices
            .lock()
            .expect("Error locking storage")
            .borrow_mut()
            .entry(name.to_string())
            .or_insert_with(|| self.load_slice(name))
            .values
            .get(&bot_id)
            .cloned()
            .unwrap_or_default()
    }
}
