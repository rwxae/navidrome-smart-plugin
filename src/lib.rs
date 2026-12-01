mod analysis;
mod audiomuse;
mod config;
mod playlist;
mod subsonic;
mod task;

use extism_pdk::{info, warn};
use nd_pdk::{
    host::{scheduler, users},
    lifecycle::InitProvider,
    scheduler::{CallbackProvider, SchedulerCallbackRequest},
    taskworker::TaskExecuteProvider,
};
use task::create_queue;

use crate::task::{Task, TaskKind, clear_queue, match_queue};

const SCHEDULE_DAILY_ID: &str = "daily";
const SCHEDULE_MINUTELY_ID: &str = "minutely";

#[derive(Default)]
struct SmartPlugin;

impl InitProvider for SmartPlugin {
    fn on_init(&self) -> Result<(), nd_pdk::lifecycle::Error> {
        create_queue().map_err(|err| nd_pdk::lifecycle::Error::new(err.to_string()))?;
        clear_queue().map_err(|err| nd_pdk::lifecycle::Error::new(err.to_string()))?;

        let users =
            users::get_users().map_err(|err| nd_pdk::lifecycle::Error::new(err.to_string()))?;

        for user in &users {
            if let Err(err) = Task::new(&user.user_name, TaskKind::MyVibe).enqueue() {
                warn!("Failed to enqueue a task: {}", err);
            }
            if let Err(err) = Task::new(&user.user_name, TaskKind::DailyMix).enqueue() {
                warn!("Failed to enqueue a task: {}", err);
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
        let users =
            users::get_users().map_err(|err| nd_pdk::scheduler::Error::new(err.to_string()))?;

        match req.payload.as_str() {
            SCHEDULE_MINUTELY_ID => {
                for user in &users {
                    if let Err(err) = Task::new(&user.user_name, TaskKind::MyVibe).enqueue() {
                        warn!("Failed to enqueue a task: {}", err);
                    }
                }
            }
            SCHEDULE_DAILY_ID => {
                for user in &users {
                    if let Err(err) = Task::new(&user.user_name, TaskKind::DailyMix).enqueue() {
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
                    .inspect(|_| info!("Finished a task {:?} for {}", task.kind, task.user))
                    .map_err(|err| nd_pdk::taskworker::Error::new(err.to_string()))
            })
            .map(|_| "".into())
    }
}

nd_pdk::register_lifecycle_init!(SmartPlugin);
nd_pdk::register_scheduler_callback!(SmartPlugin);
nd_pdk::register_taskworker_task_execute!(SmartPlugin);
