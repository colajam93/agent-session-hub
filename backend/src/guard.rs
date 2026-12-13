use std::net::IpAddr;

use axum::http::uri::Authority;
use axum::http::{header, HeaderMap, HeaderName, Method, StatusCode};

fn single<'a>(headers: &'a HeaderMap, name: &HeaderName) -> Result<Option<&'a str>, ()> {
    let mut values = headers.get_all(name).iter();
    let Some(value) = values.next() else {
        return Ok(None);
    };
    if values.next().is_some() {
        return Err(());
    }
    value.to_str().map(Some).map_err(|_| ())
}

fn is_trusted_host(host: &str, bind_host: &str) -> bool {
    if host.contains('@') {
        return false;
    }
    let Ok(authority) = host.parse::<Authority>() else {
        return false;
    };
    let name = authority.host();
    let ip = name.strip_prefix('[').and_then(|n| n.strip_suffix(']')).unwrap_or(name);
    name.eq_ignore_ascii_case("localhost")
        || name.eq_ignore_ascii_case(bind_host)
        || ip.parse::<IpAddr>().is_ok()
}

fn is_json(content_type: &str) -> bool {
    let mime = content_type.split(';').next().unwrap_or("").trim();
    mime.eq_ignore_ascii_case("application/json")
}

pub fn check(
    method: &Method,
    headers: &HeaderMap,
    bind_host: &str,
) -> Result<(), (StatusCode, &'static str)> {
    let host = match single(headers, &header::HOST) {
        Ok(Some(host)) if is_trusted_host(host, bind_host) => host,
        _ => return Err((StatusCode::FORBIDDEN, "untrusted host")),
    };
    match single(headers, &header::ORIGIN) {
        Ok(None) => {}
        Ok(Some(origin)) if origin.eq_ignore_ascii_case(&format!("http://{host}")) => {}
        _ => return Err((StatusCode::FORBIDDEN, "untrusted origin")),
    }
    if method == Method::POST
        && !matches!(single(headers, &header::CONTENT_TYPE), Ok(Some(c)) if is_json(c))
    {
        return Err((StatusCode::UNSUPPORTED_MEDIA_TYPE, "content type must be application/json"));
    }
    Ok(())
}
