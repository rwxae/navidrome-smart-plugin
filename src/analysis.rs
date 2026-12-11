use std::{
    collections::HashMap,
    f64::consts::LN_2,
    time::{Duration, UNIX_EPOCH},
};

use anyhow::{Error, anyhow};
use extism_pdk::warn;
use linfa::prelude::*;
use linfa_clustering::KMeans;
use nd_pdk::{host::scrobbleretriever::ScrobbleRef, types::Track};
use ndarray::Array1;

use crate::audiomuse::{self, CentroidMetadata, SongScore, SongScoreMood};

const RECENT_PLAY_WINDOW: f64 = 3.0 * 24.0 * 60.0 * 60.0;
const RECENT_PLAY_PENALTY: f64 = 0.15;

pub fn guess_mood(
    scrobbles: &[ScrobbleRef],
    am_client: &audiomuse::Client,
) -> Result<[(String, u32); 3], Error> {
    let mut scrobbles = scrobbles
        .iter()
        .filter_map(|scrobble| {
            am_client
                .get_score(&scrobble.media_file_id)
                .inspect_err(|err| warn!("{}", err))
                .ok()
                .map(SongScore::from)
                .map(|score| {
                    (
                        score,
                        UNIX_EPOCH + Duration::from_secs(scrobble.submission_time as u64),
                    )
                })
        })
        .peekable();

    let latest_timestamp = scrobbles
        .peek()
        .map(|scrobble| scrobble.1 + Duration::from_hours(1))
        .ok_or_else(|| anyhow!("Empty listening history"))?;

    let mut avg_mood = SongScoreMood::default();
    let mut avg_genres: HashMap<String, f64> = HashMap::new();
    let mut total_recency_weight = 0.0;

    for (song_score, listened_at) in scrobbles {
        let hours_elapsed = latest_timestamp
            .duration_since(listened_at)
            .map(|d| d.as_secs_f64() / 3600.0)
            .expect("Latest submission_time + 1 hour must exceed every scrobble submission_time");

        let recency_weight = 2.0f64.powf(-hours_elapsed / 24.0);
        total_recency_weight += recency_weight;

        avg_mood += song_score.mood * recency_weight;

        for (key, value) in song_score.genres {
            *avg_genres.entry(key).or_insert(0.0) += recency_weight * value;
        }
    }

    avg_mood /= total_recency_weight;

    for weight in avg_genres.values_mut() {
        *weight /= total_recency_weight;
    }

    let centroids = am_client.mood_centroids()?;

    let moods = [
        if avg_mood.aggressive >= avg_mood.party {
            (
                "aggressive".into(),
                get_best_cluster(&centroids.aggressive, &avg_genres),
            )
        } else {
            (
                "party".into(),
                get_best_cluster(&centroids.party, &avg_genres),
            )
        },
        if avg_mood.danceable >= avg_mood.relaxed {
            (
                "danceable".into(),
                get_best_cluster(&centroids.danceable, &avg_genres),
            )
        } else {
            (
                "relaxed".into(),
                get_best_cluster(&centroids.relaxed, &avg_genres),
            )
        },
        if avg_mood.happy >= avg_mood.sad {
            (
                "happy".into(),
                get_best_cluster(&centroids.happy, &avg_genres),
            )
        } else {
            ("sad".into(), get_best_cluster(&centroids.sad, &avg_genres))
        },
    ];

    Ok(moods)
}

fn get_best_cluster(clusters: &[CentroidMetadata], genres: &HashMap<String, f64>) -> u32 {
    let mut doc_freq: HashMap<String, usize> = HashMap::new();
    for cluster in clusters {
        for tag in &cluster.top_tags {
            *doc_freq.entry(tag.into()).or_insert(0) += 1;
        }
    }
    let n_clusters = clusters.len() as f64;
    let idf: HashMap<String, f64> = doc_freq
        .into_iter()
        .map(|(tag, df)| {
            let idf_value = ((n_clusters + 1.0) / (df as f64 + 1.0)).ln() + 1.0;
            (tag, idf_value)
        })
        .collect();

    let user_tf_idf: HashMap<String, f64> = genres
        .iter()
        .map(|(genre, &tf)| {
            let idf_value = idf.get(genre).copied().unwrap_or(0.0);
            (genre.into(), tf * idf_value)
        })
        .collect();

    clusters
        .iter()
        .map(|cluster| {
            let similarity: f64 = cluster
                .top_tags
                .iter()
                .map(|tag| user_tf_idf.get(tag).copied().unwrap_or(0.0))
                .sum();
            (similarity, cluster.cluster_id)
        })
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, cluster_id)| cluster_id)
        .expect("At least one cluster for the given mood")
}

pub fn cluster_songs(songs: &[Vec<f64>]) -> Result<Vec<usize>, Error> {
    if songs.is_empty() {
        return Err(Error::msg(
            "Failed to perform clustering: empty list of songs",
        ));
    }

    let n = songs.len();
    let n_features = songs[0].len();
    let flat: Vec<f64> = songs
        .iter()
        .flat_map(|embedding| embedding.iter().copied())
        .collect();

    let xs = ndarray::Array2::from_shape_vec((n, n_features), flat)?;

    let k = ((n as f64).sqrt().ceil() as usize).min(6);

    let dataset = DatasetBase::from(xs.clone());
    let model = KMeans::params(k).fit(&dataset)?;

    let mut predictions = Array1::<usize>::zeros(n);
    model.predict_inplace(&xs, &mut predictions);

    Ok(predictions.into_iter().collect())
}

pub fn calc_listening_weights(
    scrobbles: &[ScrobbleRef],
    half_life_days: f64,
) -> Option<HashMap<String, f64>> {
    let decay_rate = LN_2 / half_life_days;
    let now = scrobbles.first()?.submission_time as f64;

    let mut weights: HashMap<String, f64> = HashMap::new();

    for scrobble in scrobbles {
        let age = (now - scrobble.submission_time as f64) / 60.0 / 60.0 / 24.0;
        let weight = (-decay_rate * age).exp();
        *weights
            .entry(scrobble.media_file_id.to_owned())
            .or_insert(0.0) += weight;
    }

    for weight in weights.values_mut() {
        *weight = weight.ln_1p();
    }

    let max_weight = weights.values().copied().reduce(f64::max)?;

    if !max_weight.is_normal() {
        return None;
    }

    for weight in weights.values_mut() {
        *weight /= max_weight;
    }

    Some(weights)
}

fn normalize_rating(rating: f64) -> Option<f64> {
    match rating {
        1.0..=5.0 => Some((rating - 1.0) / 4.0),
        _ => None,
    }
}

pub fn calc_song_weight(l: f64, track: &Track, now: i64) -> f64 {
    let listening_weight = 0.55;
    let rating_weight = 0.25;
    let favorite_weight = 0.15;
    let avg_rating_weight = 0.05;

    let mut total_weight = listening_weight + favorite_weight;

    let f = if track.starred { 1.0 } else { 0.0 };
    let mut weight = listening_weight * l + favorite_weight * f;

    if let Some(rating) = normalize_rating(track.rating as f64) {
        weight += rating_weight * rating;
        total_weight += rating_weight;
    }

    if let Some(rating) = normalize_rating(track.average_rating) {
        weight += avg_rating_weight * rating;
        total_weight += avg_rating_weight;
    }

    let result = weight / total_weight;

    let recent_penalty = track
        .play_date
        .map(|played_at| (now - played_at).max(0) as f64)
        .filter(|&age| age < RECENT_PLAY_WINDOW)
        .map(|age| 1.0 - RECENT_PLAY_PENALTY * (1.0 - age / RECENT_PLAY_WINDOW))
        .unwrap_or(1.0);

    result * recent_penalty
}

pub fn cosine_similarity(a: &[f64], b: &[f64]) -> f64 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }

    let dot_product: f64 = a.iter().zip(b.iter()).map(|(x, y)| x * y).sum();
    let norm_a: f64 = a.iter().map(|x| x * x).sum::<f64>().sqrt();
    let norm_b: f64 = b.iter().map(|x| x * x).sum::<f64>().sqrt();

    if norm_a == 0.0 || norm_b == 0.0 {
        return 0.0;
    }

    dot_product / (norm_a * norm_b)
}

pub fn rank_candidate(profile: &[f64], embedding: &[f64], score: f64) -> f64 {
    let similarity = cosine_similarity(profile, embedding);
    0.65 * similarity + 0.35 * score
}

pub fn build_user_profile(
    scrobbles: &[ScrobbleRef],
    tracks: &HashMap<String, Track>,
    embeddings: &HashMap<String, Vec<f64>>,
) -> Option<(Vec<f64>, HashMap<String, f64>)> {
    let listening_weights = calc_listening_weights(scrobbles, 60.0)?;
    let now = scrobbles.first()?.submission_time;

    let mut song_weights: HashMap<String, f64> = HashMap::new();

    let size = embeddings.values().next().map(|v| v.len()).unwrap();
    let mut avg_embedding: Vec<f64> = vec![0.0; size];
    let mut total_weight = 0.0;

    for (song_id, &wr) in &listening_weights {
        let Some(track) = tracks.get(song_id) else {
            continue;
        };
        let Some(embedding) = embeddings.get(song_id) else {
            continue;
        };

        let weight = calc_song_weight(wr, track, now);
        song_weights.insert(song_id.clone(), weight);

        total_weight += weight;

        for (i, &val) in embedding.iter().enumerate() {
            avg_embedding[i] += weight * val;
        }
    }

    if total_weight <= 0.0 {
        return None;
    }

    for val in &mut avg_embedding {
        *val /= total_weight;
    }

    Some((avg_embedding, song_weights))
}
