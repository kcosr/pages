use axum::{
    body::Body,
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use include_dir::{Dir, include_dir};

static UI: Dir<'_> = include_dir!("$CARGO_MANIFEST_DIR/web/dist");

pub fn get(path: &str) -> Response {
    let asset = path.starts_with("/assets/");
    let name = if asset {
        path.trim_start_matches('/')
    } else {
        "index.html"
    };
    let Some(file) = UI.get_file(name) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let mut response = Response::new(Body::from(file.contents()));
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        mime_guess::from_path(name)
            .first_or_octet_stream()
            .as_ref()
            .parse()
            .unwrap(),
    );
    headers.insert(
        header::CACHE_CONTROL,
        if asset {
            "public, max-age=31536000, immutable"
        } else {
            "no-cache"
        }
        .parse()
        .unwrap(),
    );
    response
}
