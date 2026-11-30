mod analysis;
mod audiomuse;
mod playlist;
mod subsonic;

use extism_pdk::{info, warn};
use nd_pdk::{
    host::{config, scheduler, users},
    lifecycle::InitProvider,
    scheduler::{CallbackProvider, SchedulerCallbackRequest},
};
use playlist::{SongFilters, generate_daily_mixes, generate_my_vibe};

const SCHEDULE_DAILY_ID: &str = "daily";
const SCHEDULE_MINUTELY_ID: &str = "minutely";

#[derive(Default)]
struct SmartPlugin;

impl InitProvider for SmartPlugin {
    fn on_init(&self) -> Result<(), nd_pdk::lifecycle::Error> {
        scheduler::schedule_recurring("*/10 * * * *", SCHEDULE_MINUTELY_ID, SCHEDULE_MINUTELY_ID)
            .map_err(|err| nd_pdk::lifecycle::Error::new(err.to_string()))?;
        scheduler::schedule_recurring("0~59 5 * * *", SCHEDULE_DAILY_ID, SCHEDULE_DAILY_ID)
            .map_err(|err| nd_pdk::lifecycle::Error::new(err.to_string()))?;
        Ok(())
    }
}

impl CallbackProvider for SmartPlugin {
    fn on_callback(&self, req: SchedulerCallbackRequest) -> Result<(), nd_pdk::scheduler::Error> {
        let audiomuse_url = config::get("audiomuse_url")
            .map_err(|err| nd_pdk::scheduler::Error::new(err.to_string()))?
            .ok_or_else(|| nd_pdk::scheduler::Error::new("config: audiomuse/url is required"))?;
        let audiomuse_token = config::get("audiomuse_token")
            .map_err(|err| nd_pdk::scheduler::Error::new(err.to_string()))?;
        let am_client = audiomuse::Client::new(audiomuse_url, audiomuse_token);

        let exclude_libraries: Vec<_> = config::get("exclude_libraries")
            .map_err(|err| nd_pdk::scheduler::Error::new(err.to_string()))?
            .iter()
            .flat_map(|v| v.split(","))
            .filter_map(|v| v.parse::<i32>().ok())
            .collect();

        let song_filters = SongFilters::default().exclude_libraries(exclude_libraries);

        let users =
            users::get_users().map_err(|err| nd_pdk::scheduler::Error::new(err.to_string()))?;

        match req.payload.as_str() {
            SCHEDULE_MINUTELY_ID => {
                for user in &users {
                    match generate_my_vibe(&am_client, &user.user_name, &song_filters) {
                        Ok(_) => info!("Saved My Vibe mix for {}", &user.user_name),
                        Err(err) => warn!(
                            "Failed to create My Vibe mix for {}: {}",
                            &user.user_name, err
                        ),
                    }
                }
            }
            SCHEDULE_DAILY_ID => {
                for user in &users {
                    match generate_daily_mixes(&am_client, &user.user_name, &song_filters) {
                        Ok(_) => info!("Saved Daily Mixes for {}", &user.user_name),
                        Err(err) => warn!(
                            "Failed to create Daily Mixes for {}: {}",
                            &user.user_name, err
                        ),
                    }
                }
            }
            _ => warn!("Unknown schedule payload: {}", req.payload),
        }

        Ok(())
    }
}

nd_pdk::register_lifecycle_init!(SmartPlugin);
nd_pdk::register_scheduler_callback!(SmartPlugin);
