use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::Error;
use extism_pdk::{info, warn};
use nd_pdk::host::kvstore;

use crate::{
    audiomuse::{self, TrackPayload, set_track},
    config::Config,
    consts::{KV_SYNC_LAST_SUCCESS, SYNC_INTERVAL_SECS},
};

pub fn execute() -> Result<(), Error> {
    let config = Config::get()?;

    let last_success = kvstore::get(KV_SYNC_LAST_SUCCESS)?
        .and_then(|bytes| {
            let bytes = bytes.get(..size_of::<u64>())?;
            bytes.try_into().ok()
        })
        .map(u64::from_le_bytes);

    if let Some(success) = last_success {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())?;
        if now.saturating_sub(success) < SYNC_INTERVAL_SECS {
            return Ok(());
        }
    }

    let client =
        audiomuse::Client::new(config.audiomuse_url.clone(), config.audiomuse_token.clone());

    let mut page = 1u32;
    let mut success_total = 0u32;

    loop {
        let response = client.sync(page)?;

        let mut success_count = 0u32;

        for track in response.tracks {
            let id = track.id.clone();
            let payload = match TrackPayload::try_from(track) {
                Ok(v) => v,
                Err(err) => {
                    warn!("Failed to parse track payload: {}", err);
                    continue;
                }
            };
            if let Err(err) = set_track(&id, &payload) {
                warn!("Failed to save track payload: {}", err);
                continue;
            };
            success_count += 1;
        }

        success_total += success_count;
        info!("Synced {}/{}", success_total, response.total_tracks);

        page = match response.next_page {
            Some(page) => page,
            None => break,
        }
    }

    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs().to_le_bytes())
        .map_err(Into::into)
        .and_then(|bytes| kvstore::set(KV_SYNC_LAST_SUCCESS, bytes.into()))
}
