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
    analysis::{
        calc_centroid, calc_listening_weights, calc_song_weight, cluster_songs, rank_candidate,
    },
    audiomuse::{self, AlchemyReqBody, AlchemyReqItem, SmartFadeReqBody},
    config::Config,
    consts::*,
    subsonic::{self, SubsonicResponseError},
};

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
    let now = scrobbles
        .first()
        .map(|scrobble| scrobble.submission_time)
        .ok_or_else(|| anyhow!("user {} has no scrobbles", user))?;

    let listening_weights = calc_listening_weights(&scrobbles, MY_VIBE_RECENCY_HALF_LIFE_DAYS)
        .ok_or_else(|| anyhow!("Failed to calculate listing weights for {}", user))?;

    let tracks: HashMap<_, _> = listening_weights
        .keys()
        .filter_map(|id| find_song(id, user).map(|track| (id.to_owned(), track)))
        .filter(|(_, track)| config.filters.matches(track))
        .collect();

    let embeddings: HashMap<_, _> = tracks
        .keys()
        .filter_map(|id| {
            am_client
                .get_embedding_cached(id)
                .inspect_err(|err| warn!("{}", err))
                .ok()
                .map(|embedding| (id.to_owned(), embedding))
        })
        .collect();

    let scores: HashMap<_, _> = tracks
        .iter()
        .map(|(id, track)| {
            (
                id.to_owned(),
                calc_song_weight(listening_weights[id], track, now),
            )
        })
        .collect();

    let avg_embedding = calc_centroid(&embeddings, &scores)
        .ok_or_else(|| anyhow!("failed to calculate embedding centroid for {}", user))?;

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
        n: MY_VIBE_SIZE as u32 * 5,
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
        .take(MY_VIBE_SIZE)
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

    let listening_weights = calc_listening_weights(&scrobbles, DAILY_MIX_RECENCY_HALF_LIFE_DAYS)
        .ok_or_else(|| anyhow!("Failed to calculate listing weights for {}", user))?;

    let tracks: HashMap<_, _> = listening_weights
        .keys()
        .filter_map(|id| find_song(id, user).map(|track| (id.to_owned(), track)))
        .filter(|(_, track)| config.filters.matches(track))
        .collect();

    let scores: HashMap<_, _> = tracks
        .iter()
        .map(|(id, track)| {
            (
                id.to_owned(),
                calc_song_weight(listening_weights[id], track, now),
            )
        })
        .collect();

    let mut best_tracks: Vec<_> = scores.iter().collect();
    best_tracks.sort_by(|a, b| b.1.total_cmp(a.1));

    let embeddings: HashMap<_, _> = best_tracks
        .into_iter()
        .filter_map(|(id, _)| {
            am_client
                .get_embedding_cached(id)
                .inspect_err(|err| warn!("Failed to fetch song embedding: {}", err))
                .ok()
                .map(|embedding| (id.to_owned(), embedding))
        })
        .take(500)
        .collect();

    let (best_tracks, best_tracks_embeddings): (Vec<_>, Vec<_>) = embeddings.iter().unzip();

    let clusters = cluster_songs(&best_tracks_embeddings)?;

    let mut songs_by_cluster: HashMap<usize, Vec<_>> = HashMap::new();
    for ((id, embedding), cluster) in best_tracks
        .into_iter()
        .zip(best_tracks_embeddings)
        .zip(clusters)
    {
        songs_by_cluster
            .entry(cluster)
            .or_default()
            .push((id, embedding));
    }

    for (cluster, mut songs) in songs_by_cluster {
        songs.sort_by(|a, b| scores[b.0].total_cmp(&scores[a.0]));
        let songs: Vec<_> = songs
            .into_iter()
            .map(|(id, v)| (id.to_owned(), v))
            .take(DAILY_MIX_FAMILIAR_COUNT)
            .collect();

        let cluster_embeddings: HashMap<_, _> = songs
            .iter()
            .map(|(id, v)| (id.to_owned(), (*v).clone()))
            .collect();
        let centroid = calc_centroid(&cluster_embeddings, &scores);

        let items = songs
            .iter()
            .map(|(id, _)| AlchemyReqItem {
                id: id.to_owned(),
                op: "ADD".into(),
                r#type: "song".into(),
            })
            .collect();

        let alchemy_body = AlchemyReqBody {
            items,
            n: (DAILY_MIX_SIZE - songs.len()) as u32 * 5,
            subtract_distance: ALCHEMY_SUBTRACT_DISTANCE,
            temperature: ALCHEMY_TEMPERATURE,
        };

        let mut similar_songs: Vec<_> = am_client
            .alchemy(&alchemy_body)?
            .results
            .into_iter()
            .filter_map(|item| find_song(&item.item_id, user))
            .filter(|track| config.filters.matches(track))
            .filter_map(|track| {
                let embedding = embeddings
                    .get(&track.id)
                    .cloned()
                    .or_else(|| am_client.get_embedding_cached(&track.id).ok())?;
                let score = scores.get(&track.id).copied().unwrap_or(0.0);
                let rank = centroid
                    .as_ref()
                    .map(|avg| rank_candidate(avg, &embedding, score))
                    .unwrap_or(score);
                Some((track.id, rank))
            })
            .collect();
        similar_songs.sort_by(|a, b| b.1.total_cmp(&a.1));

        let similar_songs = similar_songs
            .into_iter()
            .take(DAILY_MIX_SIZE - songs.len())
            .map(|(id, _)| id);

        let tracks: Vec<_> = songs
            .into_iter()
            .map(|(id, _)| id)
            .chain(similar_songs)
            .collect();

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
