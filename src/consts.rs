pub const LISTENING_WEIGHT: f64 = 0.6;
pub const RATING_WEIGHT: f64 = 0.25;
pub const FAVORITE_WEIGHT: f64 = 0.1;
pub const AVG_RATING_WEIGHT: f64 = 0.05;

pub const SIMILARITY_WEIGHT: f64 = 0.65;
pub const SONG_WEIGHT: f64 = 0.35;

pub const RECENT_PLAY_WINDOW: f64 = 3.0 * 24.0 * 60.0 * 60.0;
pub const RECENT_PLAY_PENALTY: f64 = 0.15;

pub const DAILY_MIX_FAMILIAR_COUNT: usize = 35;
pub const DAILY_MIX_SIZE: usize = 50;
pub const DAILY_MIX_RECENCY_HALF_LIFE_DAYS: f64 = 45.0;
pub const DAILY_MIX_ALCHEMY_TEMPERATURE: f32 = 0.1;

pub const MY_VIBE_SIZE: usize = 100;
pub const MY_VIBE_RECENCY_HALF_LIFE_DAYS: f64 = 60.0;
pub const MY_VIBE_ALCHEMY_TEMPERATURE: f32 = 0.5;

pub const SYNC_INTERVAL_SECS: u64 = 7 * 24 * 60 * 60;
pub const KV_SYNC_LAST_SUCCESS: &str = "sync:last_success";

pub const ALCHEMY_SUBTRACT_DISTANCE: f32 = 0.2;

pub const KV_AUDIOMUSE_ITEM_PREFIX: &str = "am:i:";

pub const KV_PLAYLIST_PREFIX: &str = "p:";
