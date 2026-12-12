pub const LISTENING_WEIGHT: f64 = 0.6;
pub const RATING_WEIGHT: f64 = 0.25;
pub const FAVORITE_WEIGHT: f64 = 0.1;
pub const AVG_RATING_WEIGHT: f64 = 0.05;

pub const SIMILARITY_WEIGHT: f64 = 0.65;
pub const SONG_WEIGHT: f64 = 0.35;

pub const RECENT_PLAY_WINDOW: f64 = 3.0 * 24.0 * 60.0 * 60.0;
pub const RECENT_PLAY_PENALTY: f64 = 0.15;

pub const DAILY_MIX_FAMILIAR_COUNT: usize = 35;
pub const DAILY_MIX_SIMILAR_COUNT: usize = 15;
pub const DAILY_MIX_SIZE: usize = DAILY_MIX_FAMILIAR_COUNT + DAILY_MIX_SIMILAR_COUNT;

pub const MY_VIBE_SIZE: usize = 100;
