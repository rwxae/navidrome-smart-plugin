mod analysis;
mod audiomuse;
mod config;
mod playlist;
mod subsonic;

use config::Config;
use extism_pdk::{info, warn};
use nd_pdk::{
    host::{scheduler, users},
    lifecycle::InitProvider,
    scheduler::{CallbackProvider, SchedulerCallbackRequest},
};
use playlist::{generate_daily_mixes, generate_my_vibe};

const SCHEDULE_DAILY_ID: &str = "daily";
const SCHEDULE_MINUTELY_ID: &str = "minutely";

#[derive(Default)]
struct SmartPlugin;

impl InitProvider for SmartPlugin {
    fn on_init(&self) -> Result<(), nd_pdk::lifecycle::Error> {
        let config = Config::get().map_err(|err| nd_pdk::lifecycle::Error::new(err.to_string()))?;
        let am_client =
            audiomuse::Client::new(config.audiomuse_url.clone(), config.audiomuse_token.clone());
        let users =
            users::get_users().map_err(|err| nd_pdk::lifecycle::Error::new(err.to_string()))?;

        for user in &users {
            match generate_my_vibe(&am_client, &user.user_name, &config.filters) {
                Ok(_) => info!("Saved My Vibe mix for {}", &user.user_name),
                Err(err) => warn!(
                    "Failed to create My Vibe mix for {}: {}",
                    &user.user_name, err
                ),
            }
            match generate_daily_mixes(&am_client, &user.user_name, &config.filters) {
                Ok(_) => info!("Saved Daily Mixes for {}", &user.user_name),
                Err(err) => warn!(
                    "Failed to create Daily Mixes for {}: {}",
                    &user.user_name, err
                ),
            }
        }

        scheduler::schedule_recurring("*/10 * * * *", SCHEDULE_MINUTELY_ID, SCHEDULE_MINUTELY_ID)
            .map_err(|err| nd_pdk::lifecycle::Error::new(err.to_string()))?;
        scheduler::schedule_recurring("0~59 5 * * *", SCHEDULE_DAILY_ID, SCHEDULE_DAILY_ID)
            .map_err(|err| nd_pdk::lifecycle::Error::new(err.to_string()))?;

        Ok(())
    }
}

impl CallbackProvider for SmartPlugin {
    fn on_callback(&self, req: SchedulerCallbackRequest) -> Result<(), nd_pdk::scheduler::Error> {
        let config = Config::get().map_err(|err| nd_pdk::scheduler::Error::new(err.to_string()))?;
        let am_client =
            audiomuse::Client::new(config.audiomuse_url.clone(), config.audiomuse_token.clone());
        let users =
            users::get_users().map_err(|err| nd_pdk::scheduler::Error::new(err.to_string()))?;

        match req.payload.as_str() {
            SCHEDULE_MINUTELY_ID => {
                for user in &users {
                    match generate_my_vibe(&am_client, &user.user_name, &config.filters) {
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
                    match generate_daily_mixes(&am_client, &user.user_name, &config.filters) {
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
