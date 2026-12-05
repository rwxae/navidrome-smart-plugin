use std::{collections::HashMap, fmt::Display};

use anyhow::{Error, anyhow};
use extism_pdk::warn;
use nd_pdk::{
    host::{
        kvstore,
        matcher::{self, MatchOptions},
        scrobbleretriever::{self, ScrobbleOptions, ScrobbleRef},
    },
    types::{SongRef, Track},
};
use rand::seq::SliceRandom;

use crate::{
    analysis::{calc_listening_profile, cluster_songs, guess_mood},
    audiomuse::{self, AlchemyReqBody, AlchemyReqItem},
    config::Config,
    subsonic::{self, SubsonicResponseError},
};

const PLAYLIST_MAX_SIZE: u32 = 100;
const ALCHEMY_SUBTRACT_DISTANCE: f32 = 0.2;
const ALCHEMY_TEMPERATURE: f32 = 0.2;

enum PlaylistKind {
    MyVibe,
    DailyMix(u8),
}

impl Display for PlaylistKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MyVibe => write!(f, "My Vibe"),
            Self::DailyMix(n) => write!(f, "Daily Mix #{}", n),
        }
    }
}

struct Playlist {
    kind: PlaylistKind,
    owner: String,
}

impl Playlist {
    fn new(kind: PlaylistKind, owner: String) -> Self {
        Self { kind, owner }
    }

    fn get_cache_key(&self) -> String {
        format!("{}:{}", self.owner, self.kind)
    }

    fn save(&self, songs: &[String]) -> Result<(), Error> {
        let cache_key = &self.get_cache_key();
        let title = &self.kind.to_string();

        let maybe_id = kvstore::get(cache_key)?.and_then(|bytes| String::from_utf8(bytes).ok());
        let is_cached = maybe_id.is_some();

        let response = subsonic::create_playlist(&self.owner, title, songs, maybe_id);
        match response {
            Ok(data) => {
                if !is_cached {
                    kvstore::set(
                        cache_key,
                        data.response.payload.playlist.id.clone().into_bytes(),
                    )?;
                }
                Ok(())
            }
            Err(err) => {
                let err = err.downcast::<SubsonicResponseError>()?;
                if err.response.payload.error.code != 70 {
                    return Err(anyhow!(err));
                }
                let data = subsonic::create_playlist(&self.owner, title, songs, None::<&str>)?;
                kvstore::set(
                    cache_key,
                    data.response.payload.playlist.id.clone().into_bytes(),
                )?;
                Ok(())
            }
        }
    }
}

fn get_scrobbles(user: &str, from_timestamp: i64) -> Result<Vec<ScrobbleRef>, Error> {
    let mut options = Some(ScrobbleOptions {
        from_timestamp: Some(from_timestamp),
        descending: true,
        ..Default::default()
    });
    let mut result = Vec::new();
    while let Some(opts) = options.take() {
        let (scrobbles, next_options) = scrobbleretriever::get_scrobbles(user, opts)?;
        result.extend(scrobbles);
        options = next_options;
    }
    Ok(result)
}

fn find_song(id: &str, user: &str) -> Option<Track> {
    matcher::match_songs(
        vec![SongRef {
            id: id.to_owned(),
            ..SongRef::default()
        }],
        MatchOptions {
            username: user.to_owned(),
        },
    )
    .inspect_err(|err| warn!("Failed to match song {}: {}", id, err))
    .ok()
    .and_then(|results| results.into_iter().next())
    .flatten()
}

pub fn generate_my_vibe(user: &str) -> Result<(), Error> {
    let config = Config::get()?;
    let am_client = audiomuse::Client::new(config.audiomuse_url, config.audiomuse_token);

    let (scrobbles, _) = scrobbleretriever::get_scrobbles(
        user,
        ScrobbleOptions {
            descending: true,
            max_items: 15,
            ..Default::default()
        },
    )?;

    let items: Vec<_> = guess_mood(&scrobbles, &am_client)?
        .into_iter()
        .map(|(mood, cluster)| AlchemyReqItem {
            id: format!("{mood}:{cluster}"),
            op: "ADD".into(),
            r#type: "mood".into(),
        })
        .collect();

    let alchemy_body = AlchemyReqBody {
        items,
        n: PLAYLIST_MAX_SIZE,
        subtract_distance: ALCHEMY_SUBTRACT_DISTANCE,
        temperature: ALCHEMY_TEMPERATURE,
    };

    let songs: Vec<_> = am_client
        .alchemy(&alchemy_body)?
        .results
        .into_iter()
        .filter_map(|item| find_song(&item.item_id, user))
        .filter(|track| config.filters.matches(track))
        .map(|song| song.id)
        .collect();

    let playlist = Playlist::new(PlaylistKind::MyVibe, user.to_owned());
    playlist.save(&songs)?;

    Ok(())
}

pub fn generate_daily_mixes(user: &str) -> Result<(), Error> {
    let config = Config::get()?;
    let am_client = audiomuse::Client::new(config.audiomuse_url, config.audiomuse_token);

    let Some(latest_scrobble) = scrobbleretriever::get_last_timestamp(user)? else {
        return Err(anyhow!("user {} has no scrobbles", user));
    };
    let six_months_ago = latest_scrobble - 60 * 60 * 24 * 180;
    let scrobbles = get_scrobbles(user, six_months_ago)?;

    let profile = calc_listening_profile(&scrobbles);

    let mut listened_songs = profile.iter().collect::<Vec<_>>();
    listened_songs.sort_by(|a, b| b.1.total_cmp(a.1));
    let best_songs: Vec<_> = listened_songs
        .into_iter()
        .filter_map(|(id, _)| find_song(id, user))
        .filter(|track| config.filters.matches(track))
        .filter_map(|track| {
            am_client
                .get_embedding(&track.id)
                .inspect_err(|err| warn!("Failed to fetch song embedding: {}", err))
                .ok()
        })
        .take(500)
        .collect();

    let clusters = cluster_songs(&best_songs)?;

    let mut songs_by_cluster: HashMap<usize, Vec<String>> = std::collections::HashMap::new();
    for (song, cluster) in best_songs.into_iter().zip(clusters) {
        songs_by_cluster
            .entry(cluster)
            .or_default()
            .push(song.item_id.clone());
    }

    let mut rng = rand::rng();

    let familiar_count: usize = 30;
    let playlist_size: usize = 50;

    for (cluster, mut songs) in songs_by_cluster {
        songs.sort_by(|a, b| profile[b].total_cmp(&profile[a]));
        let familiar_songs: Vec<_> = songs.into_iter().take(familiar_count).collect();

        let items = familiar_songs
            .iter()
            .map(|id| AlchemyReqItem {
                id: id.clone(),
                op: "ADD".into(),
                r#type: "song".into(),
            })
            .collect();

        let alchemy_body = AlchemyReqBody {
            items,
            n: playlist_size as u32, // Grab a little more so we can skip filtered songs
            subtract_distance: ALCHEMY_SUBTRACT_DISTANCE,
            temperature: ALCHEMY_TEMPERATURE,
        };

        let similar_songs = am_client
            .alchemy(&alchemy_body)?
            .results
            .into_iter()
            .filter_map(|item| find_song(&item.item_id, user))
            .filter(|track| config.filters.matches(track))
            .take(playlist_size - familiar_songs.len())
            .map(|track| track.id);

        let mut track_list: Vec<_> = familiar_songs.into_iter().chain(similar_songs).collect();
        track_list.shuffle(&mut rng);

        let playlist = Playlist::new(PlaylistKind::DailyMix((cluster + 1) as u8), user.to_owned());
        playlist.save(&track_list)?;
    }

    Ok(())
}
