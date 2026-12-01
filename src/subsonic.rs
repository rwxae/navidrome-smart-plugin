use std::fmt::Display;

use anyhow::{Error, anyhow};
use nd_pdk::host::subsonicapi;
use serde::{Deserialize, Serialize, de};
use urlencoding::encode;

#[derive(Debug, Deserialize, Serialize)]
pub struct SubsonicResponse<T> {
    #[serde(rename = "subsonic-response")]
    pub response: SubsonicResponseBody<T>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SubsonicResponseBody<T> {
    pub status: String,
    pub version: String,
    pub r#type: String,
    pub server_version: String,
    pub open_subsonic: bool,

    #[serde(flatten)]
    pub payload: T,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct SubsonicResponseError {
    #[serde(rename = "subsonic-response")]
    pub response: SubsonicResponseBody<SubsonicResponseErrorBody>,
}

impl std::fmt::Display for SubsonicResponseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{}: {}",
            self.response.payload.error.code, self.response.payload.error.message,
        )
    }
}

impl std::error::Error for SubsonicResponseError {}

#[derive(Debug, Deserialize, Serialize)]
pub struct SubsonicResponseErrorBody {
    pub error: SubsonicResponseErrorDetails,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct SubsonicResponseErrorDetails {
    pub code: i32,
    pub message: String,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct CreatePlaylistResponse {
    pub playlist: CreatePlaylistResponseDetails,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct CreatePlaylistResponseDetails {
    pub id: String,
}

fn subsonic_call<T: de::DeserializeOwned>(uri: &str) -> Result<T, Error> {
    let response = subsonicapi::call(uri)?;
    if let Ok(value) = serde_json::from_str::<T>(&response) {
        return Ok(value);
    };
    let err = serde_json::from_str::<SubsonicResponseError>(&response)?;
    Err(anyhow!(err))
}

pub fn create_playlist<T>(
    user: &str,
    name: &str,
    songs: T,
    id: Option<impl Display>,
) -> Result<SubsonicResponse<CreatePlaylistResponse>, Error>
where
    T: IntoIterator,
    T::Item: Display,
{
    let songs_param: String = songs
        .into_iter()
        .map(|id| format!("&songId={}", encode(&id.to_string())))
        .collect();
    let mut uri = format!(
        "rest/createPlaylist?u={}&name={}{}",
        encode(user),
        encode(name),
        songs_param
    );
    if let Some(id) = id {
        uri += &format!("&playlistId={}", encode(&id.to_string()));
    }
    subsonic_call(&uri)
}
