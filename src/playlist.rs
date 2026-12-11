use std::{
    collections::{HashMap, HashSet},
    fmt::Display,
};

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
    analysis::{
        build_user_profile, calc_listening_weights, calc_song_weight, cluster_songs, rank_candidate,
    },
    audiomuse::{self, AlchemyReqBody, AlchemyReqItem, SmartFadeReqBody},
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
    tracks: Vec<String>,
}

impl Playlist {
    fn new(kind: PlaylistKind, owner: String, tracks: Vec<String>) -> Self {
        Self {
            kind,
            owner,
            tracks,
        }
    }

    fn get_cache_key(&self) -> String {
        format!("{}:{}", self.owner, self.kind)
    }

    fn reorder(&mut self, am: &audiomuse::Client) -> Result<&Self, Error> {
        let body = SmartFadeReqBody {
            item_ids: self.tracks.clone(),
        };

        match am.smart_fade(&body) {
            Ok(response) => {
                self.tracks = response
                    .results
                    .into_iter()
                    .map(|item| item.item_id)
                    .collect();
            }
            Err(err) => {
                warn!(
                    "Failed to use smart fade: {}. Falling back to shuffle mode",
                    err
                );
                let mut rng = rand::rng();
                self.tracks.shuffle(&mut rng);
            }
        }

        Ok(self)
    }

    fn save(&self) -> Result<(), Error> {
        let cache_key = &self.get_cache_key();
        let title = &self.kind.to_string();

        let maybe_id = kvstore::get(cache_key)
            .inspect_err(|err| warn!("{}", err))
            .ok()
            .flatten()
            .and_then(|bytes| String::from_utf8(bytes).ok());
        let is_cached = maybe_id.is_some();

        let response = subsonic::create_playlist(&self.owner, title, &self.tracks, maybe_id);
        match response {
            Ok(data) => {
                if is_cached {
                    Ok(())
                } else {
                    kvstore::set(cache_key, data.response.payload.playlist.id.into_bytes())
                }
            }
            Err(err) => {
                let err = err.downcast::<SubsonicResponseError>()?;
                if err.response.payload.error.code != 70 {
                    return Err(anyhow!(err));
                }
                let data =
                    subsonic::create_playlist(&self.owner, title, &self.tracks, None::<&str>)?;
                kvstore::set(cache_key, data.response.payload.playlist.id.into_bytes())
            }
        }
    }
}

fn get_scrobbles(user: &str, from_timestamp: Option<i64>) -> Result<Vec<ScrobbleRef>, Error> {
    let mut options = Some(ScrobbleOptions {
        from_timestamp,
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

    let scrobbles = get_scrobbles(user, None)?;
    if scrobbles.is_empty() {
        return Err(anyhow!("user {} has no scrobbles", user));
    }

    let unique_song_ids: HashSet<String> =
        scrobbles.iter().map(|s| s.media_file_id.clone()).collect();

    let tracks: HashMap<String, Track> = unique_song_ids
        .iter()
        .filter_map(|id| find_song(id, user).map(|track| (id.to_owned(), track)))
        .filter(|(_, track)| config.filters.matches(track))
        .collect();

    let embeddings: HashMap<String, Vec<f64>> = unique_song_ids
        .iter()
        .filter_map(|id| {
            am_client
                .get_embedding_cached(id)
                .inspect_err(|err| warn!("{}", err))
                .ok()
                .map(|embedding| (id.to_owned(), embedding))
        })
        .collect();

    let (avg_embedding, scores) = build_user_profile(&scrobbles, &tracks, &embeddings)
        .ok_or_else(|| anyhow!("failed to build a profile for {}", user))?;

    let mut scored_songs: Vec<_> = scores.iter().collect();
    scored_songs.sort_by(|a, b| b.1.total_cmp(a.1));
    let top_50_songs: Vec<String> = scored_songs
        .into_iter()
        .map(|(id, _)| id.clone())
        .take(50)
        .collect();

    let items: Vec<_> = top_50_songs
        .iter()
        .map(|id| AlchemyReqItem {
            id: id.clone(),
            op: "ADD".into(),
            r#type: "song".into(),
        })
        .collect();

    let alchemy_body = AlchemyReqBody {
        items,
        n: 500,
        subtract_distance: ALCHEMY_SUBTRACT_DISTANCE,
        temperature: 0.4,
    };

    let mut candidates: Vec<_> = am_client
        .alchemy(&alchemy_body)?
        .results
        .into_iter()
        .filter_map(|i| find_song(&i.item_id, user))
        .filter(|track| config.filters.matches(track))
        .filter_map(|track| {
            if let Some(embedding) = embeddings.get(&track.id) {
                Some((track.id, embedding.clone()))
            } else if let Ok(embedding) = am_client.get_embedding_cached(&track.id) {
                Some((track.id, embedding))
            } else {
                warn!("Failed to fetch embedding for candidate {}", track.id);
                None
            }
        })
        .map(|(id, embedding)| {
            let score = scores.get(&id).copied().unwrap_or(0.0);
            (id, rank_candidate(&avg_embedding, &embedding, score))
        })
        .collect();
    candidates.sort_by(|a, b| b.1.total_cmp(&a.1));

    let top_songs: Vec<String> = candidates
        .into_iter()
        .map(|(id, _)| id)
        .take(PLAYLIST_MAX_SIZE as usize)
        .collect();

    Playlist::new(PlaylistKind::MyVibe, user.to_owned(), top_songs)
        .reorder(&am_client)?
        .save()
}

pub fn generate_daily_mixes(user: &str) -> Result<(), Error> {
    let config = Config::get()?;
    let am_client = audiomuse::Client::new(config.audiomuse_url, config.audiomuse_token);

    let now = scrobbleretriever::get_last_timestamp(user)?
        .ok_or_else(|| anyhow!("user {} has no scrobbles", user))?;
    let six_months_ago = now - 60 * 60 * 24 * 180;
    let scrobbles = get_scrobbles(user, Some(six_months_ago))?;

    let listening_weights = calc_listening_weights(&scrobbles, 45.0)
        .ok_or_else(|| anyhow!("Failed to calculate listing weights for {}", user))?;

    let tracks: HashMap<_, _> = listening_weights
        .keys()
        .filter_map(|id| find_song(id, user).map(|track| (id.to_owned(), track)))
        .filter(|(_, track)| config.filters.matches(track))
        .collect();

    let mut scored_tracks: Vec<_> = tracks
        .iter()
        .filter_map(|(id, track)| listening_weights.get(id).map(|&w| (id, track, w)))
        .map(|(id, track, l)| (id.to_owned(), calc_song_weight(l, track, now)))
        .collect();
    scored_tracks.sort_by(|a, b| b.1.total_cmp(&a.1));
    let (best_songs, best_songs_embeddings): (Vec<_>, Vec<_>) = scored_tracks
        .into_iter()
        .filter_map(|(id, _)| {
            am_client
                .get_embedding_cached(&id)
                .inspect_err(|err| warn!("Failed to fetch song embedding: {}", err))
                .ok()
                .map(|embedding| (id, embedding))
        })
        .take(500)
        .unzip();

    let clusters = cluster_songs(&best_songs_embeddings)?;

    let mut songs_by_cluster: HashMap<usize, Vec<String>> = std::collections::HashMap::new();
    for (id, cluster) in best_songs.into_iter().zip(clusters) {
        songs_by_cluster.entry(cluster).or_default().push(id);
    }

    let familiar_count: usize = 30;
    let playlist_size: usize = 50;

    for (cluster, mut songs) in songs_by_cluster {
        songs.sort_by(|a, b| listening_weights[b].total_cmp(&listening_weights[a]));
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

        let tracks: Vec<_> = familiar_songs.into_iter().chain(similar_songs).collect();

        Playlist::new(
            PlaylistKind::DailyMix((cluster + 1) as u8),
            user.to_owned(),
            tracks,
        )
        .reorder(&am_client)?
        .save()?;
    }

    Ok(())
}
