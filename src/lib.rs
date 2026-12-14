mod analysis;
mod audiomuse;
mod config;
mod consts;
mod playlist;
mod subsonic;
mod sync;
mod task;

use extism_pdk::{info, warn};
use nd_pdk::{
    host::{scheduler, users},
    lifecycle::InitProvider,
    scheduler::{CallbackProvider, SchedulerCallbackRequest},
    taskworker::TaskExecuteProvider,
};
use task::{Task, clear_queue, create_queue, match_queue};

const SCHEDULE_DAILY_ID: &str = "daily";

#[derive(Default)]
struct SmartPlugin;

impl InitProvider for SmartPlugin {
    fn on_init(&self) -> Result<(), nd_pdk::lifecycle::Error> {
        create_queue().map_err(|err| nd_pdk::lifecycle::Error::new(err.to_string()))?;
        clear_queue().map_err(|err| nd_pdk::lifecycle::Error::new(err.to_string()))?;

        if let Err(err) = Task::AudioMuseSync.enqueue() {
            warn!("Failed to enqueue the embedding sync task: {}", err);
        }

        let users =
            users::get_users().map_err(|err| nd_pdk::lifecycle::Error::new(err.to_string()))?;

        for user in &users {
            if let Err(err) = Task::MyVibe(user.user_name.clone()).enqueue() {
                warn!("Failed to enqueue a task: {}", err);
            }
            if let Err(err) = Task::DailyMix(user.user_name.clone()).enqueue() {
                warn!("Failed to enqueue a task: {}", err);
            }
        }

        scheduler::schedule_recurring("0~59 5 * * *", SCHEDULE_DAILY_ID, SCHEDULE_DAILY_ID)
            .map_err(|err| nd_pdk::lifecycle::Error::new(err.to_string()))?;

        Ok(())
    }
}

impl CallbackProvider for SmartPlugin {
    fn on_callback(&self, req: SchedulerCallbackRequest) -> Result<(), nd_pdk::scheduler::Error> {
        let users =
            users::get_users().map_err(|err| nd_pdk::scheduler::Error::new(err.to_string()))?;

        match req.payload.as_str() {
            SCHEDULE_DAILY_ID => {
                if let Err(err) = Task::AudioMuseSync.enqueue() {
                    warn!("Failed to enqueue the embedding sync task: {}", err);
                }
                for user in &users {
                    if let Err(err) = Task::MyVibe(user.user_name.clone()).enqueue() {
                        warn!("Failed to enqueue a task: {}", err);
                    }
                    if let Err(err) = Task::DailyMix(user.user_name.clone()).enqueue() {
                        warn!("Failed to enqueue a task: {}", err);
                    }
                }
            }
            _ => warn!("Unknown schedule payload: {}", req.payload),
        }

        Ok(())
    }
}

impl TaskExecuteProvider for SmartPlugin {
    fn on_task_execute(
        &self,
        req: nd_pdk::taskworker::TaskExecuteRequest,
    ) -> Result<String, nd_pdk::taskworker::Error> {
        if !match_queue(&req.queue_name) {
            return Err(nd_pdk::taskworker::Error::new(format!(
                "Ignoring unknown queue: {}",
                req.queue_name
            )));
        }
        Task::try_from(req.payload.as_slice())
            .map_err(|err| nd_pdk::taskworker::Error::new(err.to_string()))
            .and_then(|task| {
                task.dispatch()
                    .inspect(|_| info!("Finished task {:?}", task))
                    .map_err(|err| nd_pdk::taskworker::Error::new(err.to_string()))
            })
            .map(|_| "".into())
    }
}

nd_pdk::register_lifecycle_init!(SmartPlugin);
nd_pdk::register_scheduler_callback!(SmartPlugin);
nd_pdk::register_taskworker_task_execute!(SmartPlugin);
