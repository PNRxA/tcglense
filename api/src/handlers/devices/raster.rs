//! Serving a packed raster to a device — a printer's job, a card display's frame: the whole
//! of it, or one bounded chunk at a time for a microcontroller's small buffers.

use axum::{
    Json,
    body::Body,
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use serde::Deserialize;

use crate::printers::raster::chunk_range;

#[derive(Debug, Default, Deserialize)]
pub struct RasterQuery {
    pub offset: Option<u64>,
    pub limit: Option<u64>,
}

/// `bytes` as `application/octet-stream` with its `Content-Length`: whole with no parameters,
/// else a chunk of at most 16 KiB. An `offset` at or past the end is `416` (with
/// `Content-Range: bytes */<size>`).
pub fn raster_response(bytes: &[u8], query: &RasterQuery) -> Response {
    let Some((start, end)) = chunk_range(bytes.len(), query.offset, query.limit) else {
        let mut response = (
            StatusCode::RANGE_NOT_SATISFIABLE,
            Json(serde_json::json!({ "error": "offset is past the end of the raster" })),
        )
            .into_response();
        if let Ok(value) = HeaderValue::from_str(&format!("bytes */{}", bytes.len())) {
            response.headers_mut().insert(header::CONTENT_RANGE, value);
        }
        return response;
    };
    let chunk = bytes[start..end].to_vec();
    let length = chunk.len();
    let mut response = Response::new(Body::from(chunk));
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/octet-stream"),
    );
    headers.insert(header::CONTENT_LENGTH, HeaderValue::from(length));
    response
}
