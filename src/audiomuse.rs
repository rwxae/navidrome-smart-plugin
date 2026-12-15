use std::{
    collections::HashMap,
    ops::{AddAssign, DivAssign, Mul},
};

use anyhow::{Error, anyhow};
use base64::prelude::*;
use extism_pdk::warn;
use nd_pdk::host::{
    http::{self, HTTPResponse},
    kvstore,
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use urlencoding::encode;

pub struct Client {
    api_base: String,
    access_token: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct ApiError {
    pub error: String,
    pub error_class: String,
    pub error_code: u32,
    pub error_message: String,
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} ({}): {}",
            self.error_class, self.error_code, self.error_message
        )
    }
}

impl std::error::Error for ApiError {}

#[derive(Debug, Deserialize, Serialize)]
pub struct AlchemyReqBody {
    pub items: Vec<AlchemyReqItem>,
    pub n: u32,
    pub subtract_distance: f32,
    pub temperature: f32,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct AlchemyReqItem {
    pub id: String,
    pub op: String,
    pub r#type: String,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct AlchemyResponse {
    pub results: Vec<AlchemyResponseItem>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct AlchemyResponseItem {
    pub item_id: String,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct ScoreDataResponse {
    mood_vector: String,
    other_features: String,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct MoodCentroidsResponse {
    pub aggressive: Vec<MoodCentroid>,
    pub danceable: Vec<MoodCentroid>,
    pub happy: Vec<MoodCentroid>,
    pub party: Vec<MoodCentroid>,
    pub relaxed: Vec<MoodCentroid>,
    pub sad: Vec<MoodCentroid>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct MoodCentroid {
    pub cluster_id: u32,
    pub index: u32,
    pub mood_score: f32,
    pub n_songs: u32,
    pub top_tags: Vec<String>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct GetEmbeddingResponse {
    pub embedding: Vec<f32>,
    pub hyperbolic_radius: f32,
    pub item_id: String,
    pub poincare_embedding: Vec<f32>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct SmartFadeReqBody {
    pub item_ids: Vec<String>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct SmartFadeResponse {
    pub count: usize,
    pub results: Vec<SmartFadeResponseItem>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct SmartFadeResponseItem {
    pub duration_seconds: f32,
    pub fade_in_seconds: f32,
    pub fade_out_seconds: f32,
    pub item_id: String,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct SyncResponse {
    pub has_more: bool,
    pub next_page: Option<u32>,
    pub provider_type: String,
    pub total_tracks: u32,
    pub tracks: Vec<SyncResponseTrack>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct SyncResponseTrack {
    pub id: String,
    pub energy: f32,
    pub mood_vector: String,
    pub other_features: String,
    pub embedding: String,
    pub fp: String,
}

impl Client {
    pub fn new(api_base: String, access_token: Option<String>) -> Self {
        Self {
            api_base,
            access_token,
        }
    }

    fn headers(&self) -> HashMap<String, String> {
        let mut headers =
            HashMap::from([("Content-Type".to_owned(), "application/json".to_owned())]);
        if let Some(token) = &self.access_token {
            headers.insert("Authorization".to_owned(), format!("Bearer {}", token));
        }
        headers
    }

    fn send_http(&self, method: &str, url: &str, body: Vec<u8>) -> Result<HTTPResponse, Error> {
        let request = http::HTTPRequest {
            method: method.to_owned(),
            url: url.to_owned(),
            headers: self.headers(),
            body,
            ..Default::default()
        };
        http::send(request)?.ok_or_else(|| anyhow!("audiomuse: empty response"))
    }

    fn parse_response<T: DeserializeOwned>(res: HTTPResponse) -> Result<T, Error> {
        if (200..300).contains(&res.status_code) {
            serde_json::from_slice(&res.body).map_err(Into::into)
        } else {
            serde_json::from_slice::<ApiError>(&res.body)
                .map_err(Into::<Error>::into)
                .and_then(|err| Err(anyhow!(err)))
        }
    }

    pub fn alchemy(&self, body: &AlchemyReqBody) -> Result<AlchemyResponse, Error> {
        let url = format!("{}/api/alchemy", self.api_base);
        let body = serde_json::to_vec(body)?;
        let res = self.send_http("POST", &url, body)?;
        Self::parse_response(res)
    }

    pub fn smart_fade(&self, body: &SmartFadeReqBody) -> Result<SmartFadeResponse, Error> {
        let url = format!("{}/api/recording_search/smart_fade", self.api_base);
        let body = serde_json::to_vec(body)?;
        let res = self.send_http("POST", &url, body)?;
        Self::parse_response(res)
    }

    pub fn get_score(&self, id: &str) -> Result<ScoreDataResponse, Error> {
        let url = format!("{}/external/get_score?id={}", self.api_base, encode(id));
        let res = self.send_http("GET", &url, Default::default())?;
        Self::parse_response(res)
    }

    pub fn mood_centroids(&self) -> Result<MoodCentroidsResponse, Error> {
        let url = format!("{}/api/mood_centroids", self.api_base);
        let res = self.send_http("GET", &url, Default::default())?;
        Self::parse_response(res)
    }

    pub fn sync(&self, page: u32) -> Result<SyncResponse, Error> {
        let url = format!(
            "{}/api/sync?page={}",
            self.api_base,
            encode(&page.to_string())
        );
        let res = self.send_http("GET", &url, Default::default())?;
        Self::parse_response(res)
    }

    fn get_embedding_raw(&self, id: &str) -> Result<GetEmbeddingResponse, Error> {
        let url = format!("{}/external/get_embedding?id={}", self.api_base, encode(id));
        let res = self.send_http("GET", &url, Default::default())?;
        Self::parse_response(res)
    }

    // TODO: rewrite it.
    pub fn get_embedding(&self, id: &str) -> Result<Vec<f32>, Error> {
        let cache_key = format!("am:embedding:{id}");

        let maybe_cached = kvstore::get(&cache_key)
            .inspect_err(|err| warn!("{}", err))
            .ok()
            .flatten()
            .and_then(|bytes| serde_json::from_slice::<Vec<f32>>(&bytes).ok());

        if let Some(cached) = maybe_cached {
            return Ok(cached);
        }

        let embedding = self.get_embedding_raw(id)?.embedding;

        serde_json::to_vec(&embedding)
            .map_err(Into::into)
            .and_then(|bytes| kvstore::set(&cache_key, bytes))
            .inspect_err(|err| warn!("{}", err))
            .ok();

        Ok(embedding)
    }
}

#[derive(Debug, Deserialize, Serialize)]
pub struct TrackPayload {
    pub energy: f32,
    pub mood: TrackMood,
    pub genres: TrackGenres,
    pub embedding: Vec<f32>,
    pub fp: String,
}

impl TryFrom<SyncResponseTrack> for TrackPayload {
    type Error = base64::DecodeError;

    fn try_from(value: SyncResponseTrack) -> Result<Self, Self::Error> {
        let payload = Self {
            energy: value.energy,
            mood: value.mood_vector.into(),
            genres: value.other_features.into(),
            embedding: parse_embedding(&value.embedding)?,
            fp: value.fp,
        };
        Ok(payload)
    }
}

fn parse_embedding(raw: &str) -> Result<Vec<f32>, base64::DecodeError> {
    let embedding = BASE64_STANDARD
        .decode(raw)?
        .as_chunks::<{ size_of::<f32>() }>()
        .0
        .iter()
        .map(|chunk| f32::from_le_bytes(*chunk))
        .collect();
    Ok(embedding)
}

#[derive(Debug)]
pub struct TrackScore {
    pub mood: TrackMood,
    pub genres: TrackGenres,
}

impl From<ScoreDataResponse> for TrackScore {
    fn from(value: ScoreDataResponse) -> Self {
        Self {
            mood: value.mood_vector.into(),
            genres: value.other_features.into(),
        }
    }
}

// TODO: maybe perform accumulation operations in f64?
#[derive(Debug, Default, Deserialize, Serialize)]
pub struct TrackMood {
    pub aggressive: f32,
    pub danceable: f32,
    pub happy: f32,
    pub party: f32,
    pub relaxed: f32,
    pub sad: f32,
}

impl From<String> for TrackMood {
    fn from(value: String) -> Self {
        let mut mood = Self::default();
        value
            .split(",")
            .filter_map(|entry| entry.split_once(":"))
            .filter_map(|(k, v)| Some((k, v.parse::<f32>().ok()?)))
            .for_each(|(k, v)| match k {
                "aggressive" => mood.aggressive = v,
                "danceable" => mood.danceable = v,
                "happy" => mood.happy = v,
                "party" => mood.party = v,
                "relaxed" => mood.relaxed = v,
                "sad" => mood.sad = v,
                _ => warn!("Unknown mood: '{}': {}", k, v),
            });
        mood
    }
}

impl AddAssign for TrackMood {
    fn add_assign(&mut self, rhs: Self) {
        self.aggressive += rhs.aggressive;
        self.danceable += rhs.danceable;
        self.happy += rhs.happy;
        self.party += rhs.party;
        self.relaxed += rhs.relaxed;
        self.sad += rhs.sad;
    }
}

impl DivAssign<f32> for TrackMood {
    fn div_assign(&mut self, rhs: f32) {
        self.aggressive /= rhs;
        self.danceable /= rhs;
        self.happy /= rhs;
        self.party /= rhs;
        self.relaxed /= rhs;
        self.sad /= rhs;
    }
}

impl Mul<f32> for TrackMood {
    type Output = Self;

    fn mul(self, rhs: f32) -> Self::Output {
        Self {
            aggressive: self.aggressive * rhs,
            danceable: self.danceable * rhs,
            happy: self.happy * rhs,
            party: self.party * rhs,
            relaxed: self.relaxed * rhs,
            sad: self.sad * rhs,
        }
    }
}

#[derive(Debug, Default, Deserialize, Serialize)]
pub struct TrackGenres(pub HashMap<String, f32>);

impl From<String> for TrackGenres {
    fn from(value: String) -> Self {
        Self(
            value
                .split(",")
                .filter_map(|entry| entry.split_once(":"))
                .filter_map(|(k, v)| Some((k.to_owned(), v.parse::<f32>().ok()?)))
                .collect(),
        )
    }
}
