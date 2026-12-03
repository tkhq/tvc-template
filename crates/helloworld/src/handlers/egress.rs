use crate::{response::AppError, state::AppState};
use axum::{Json, extract::State};
use reqwest::{
    Method,
    header::{HeaderMap, HeaderName, HeaderValue},
};
use serde::{Deserialize, Serialize};
use url::Url;

#[derive(Deserialize)]
pub(crate) struct EgressRequest {
    method: String,
    url: Url,
    #[serde(default)]
    headers: Vec<(String, String)>,
    #[serde(default)]
    body: String,
}

#[derive(Serialize)]
pub(crate) struct EgressResponse {
    status: u16,
    headers: Vec<(String, String)>,
    body: String,
}

pub(crate) async fn handler(
    State(state): State<AppState>,
    Json(request): Json<EgressRequest>,
) -> Result<Json<EgressResponse>, AppError> {
    let EgressRequest {
        method,
        url,
        headers,
        body,
    } = request;

    let method = method
        .parse::<Method>()
        .map_err(|error| AppError::bad_request(format!("invalid HTTP method: {error}")))?;

    if !matches!(url.scheme(), "http" | "https") {
        return Err(AppError::bad_request("url must use http or https"));
    }

    let request_headers = headers
        .into_iter()
        .map(|(name, value)| {
            let name = HeaderName::try_from(name)
                .map_err(|error| AppError::bad_request(format!("invalid HTTP header: {error}")))?;
            let value = HeaderValue::try_from(value).map_err(|error| {
                AppError::bad_request(format!("invalid value for HTTP header {name}: {error}"))
            })?;

            Ok((name, value))
        })
        .collect::<Result<HeaderMap, _>>()?;

    let request = state
        .http_client
        .request(method, url)
        .headers(request_headers);

    let request = if body.is_empty() {
        request
    } else {
        request.body(body)
    };

    let mut response = request.send().await.map_err(|error| {
        AppError::bad_gateway(format!("outbound request failed: {}", error.without_url()))
    })?;

    let headers = response
        .headers_mut()
        .into_iter()
        .map(|(name, value)| {
            let value = std::mem::replace(value, HeaderValue::from_static(""));

            let value = value.to_str().map_err(|_| {
                AppError::bad_gateway(format!("upstream HTTP header {name} is not valid UTF-8"))
            })?;

            Ok((name.to_string(), value.to_owned()))
        })
        .collect::<Result<_, _>>()?;

    let status = response.status().as_u16();

    let body = response.text().await.map_err(|error| {
        AppError::bad_gateway(format!(
            "upstream response body failed: {}",
            error.without_url()
        ))
    })?;

    let response = EgressResponse {
        status,
        headers,
        body,
    }
    .into();

    Ok(response)
}
