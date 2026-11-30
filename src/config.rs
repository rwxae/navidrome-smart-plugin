use anyhow::{Error, anyhow};
use nd_pdk::{host::config, types::Track};

pub struct Config {
    pub audiomuse_url: String,
    pub audiomuse_token: Option<String>,
    pub filters: SongFilters,
}

impl Config {
    pub fn get() -> Result<Self, Error> {
        let audiomuse_url = config::get("audiomuse_url")?
            .ok_or_else(|| anyhow!("config: audiomuse/url is required"))?;
        let audiomuse_token = config::get("audiomuse_token")?;
        let filters = SongFilters::get()?;

        Ok(Self {
            audiomuse_url,
            audiomuse_token,
            filters,
        })
    }
}

pub struct SongFilters {
    pub exclude_libraries: Vec<i32>,
    // Other Ideas:
    // include_missing: bool (default: false)
    // rating_gte: Option<i32>
    // avg_rating_gte: Option<f64>
    // exclude_tags: Vec<String>
    // exclude_genres: Vec<String>
}

impl SongFilters {
    pub fn get() -> Result<Self, Error> {
        let exclude_libraries: Vec<_> = config::get("exclude_libraries")?
            .iter()
            .flat_map(|v| v.split(","))
            .filter_map(|v| v.parse::<i32>().ok())
            .collect();

        Ok(Self { exclude_libraries })
    }

    pub fn matches(&self, track: &Track) -> bool {
        if self.exclude_libraries.contains(&track.library_id) {
            return false;
        }
        true
    }
}
