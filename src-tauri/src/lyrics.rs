use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use serde_json::{json, Value};
use std::time::Duration;
use url::Url;

const LYRIC_ORIGINS: &[&str] = &[
    "https://lrc.red",
    "https://lyrics-api.binimum.org",
    "https://lyrics-api.boidu.dev",
    "https://unison.boidu.dev",
    "https://lyricsplus.prjktla.my.id",
    "https://lyricsplus.atomix.one",
    "https://lyricsplus.binimum.org",
    "https://lyricsplus.prjktla.workers.dev",
    "https://lyricsplus-seven.vercel.app",
    "https://lyrics-plus-backend.vercel.app",
    "https://lrclib.net",
    "https://mobileservice.kugou.com",
    "https://lyrics.kugou.com",
    "https://genius.com",
    "https://music.apple.com",
    "https://amp-api.music.apple.com",
];

pub fn granted_origins(origins: &[String]) -> Vec<String> {
    origins
        .iter()
        .filter(|o| LYRIC_ORIGINS.contains(&o.as_str()))
        .cloned()
        .collect()
}

pub async fn lyrics_fetch(http: &reqwest::Client, params: Value) -> Result<Value, (&'static str, String)> {
    let raw_url = params
        .get("url")
        .and_then(|v| v.as_str())
        .ok_or(("internal", "Missing url".to_string()))?;
    let parsed = Url::parse(raw_url).map_err(|_| ("forbidden", "Malformed lyric URL".to_string()))?;
    let origin = format!(
        "{}://{}{}",
        parsed.scheme(),
        parsed.host_str().unwrap_or(""),
        parsed.port().map(|p| format!(":{p}")).unwrap_or_default()
    );
    if !LYRIC_ORIGINS.contains(&origin.as_str()) {
        return Err(("forbidden", format!("lyrics.fetch doesn't serve {origin}")));
    }

    let method = params.get("method").and_then(|v| v.as_str()).unwrap_or("GET");
    let m = if method.eq_ignore_ascii_case("POST") {
        reqwest::Method::POST
    } else {
        reqwest::Method::GET
    };

    let mut req = http.request(m, parsed.clone()).timeout(Duration::from_secs(15));
    if parsed.host_str() == Some("amp-api.music.apple.com") {
        req = req
            .header("Origin", "https://music.apple.com")
            .header("Referer", "https://music.apple.com/");
    }
    if let Some(hdrs) = params.get("headers").and_then(|v| v.as_object()) {
        for (k, v) in hdrs {
            if let Some(vs) = v.as_str() {
                req = req.header(k.as_str(), vs);
            }
        }
    }
    if let Some(body) = params.get("body").and_then(|v| v.as_str()) {
        req = req.body(body.to_string());
    }

    let resp = req
        .send()
        .await
        .map_err(|e| ("network", format!("Lyrics fetch failed: {e}")))?;
    let status = resp.status().as_u16();
    let final_url = resp.url().to_string();
    let mut out_headers = serde_json::Map::new();
    let mut content_type = String::new();
    for (k, v) in resp.headers() {
        if let Ok(s) = v.to_str() {
            let lower = k.as_str().to_ascii_lowercase();
            if lower == "content-type" {
                content_type = s.to_ascii_lowercase();
            }
            out_headers.insert(lower, json!(s));
        }
    }
    let bytes = resp
        .bytes()
        .await
        .map_err(|e| ("network", format!("Lyrics body read failed: {e}")))?;
    let textual = content_type.is_empty()
        || content_type.contains("json")
        || content_type.contains("text")
        || content_type.contains("javascript")
        || content_type.contains("xml")
        || content_type.contains("html");
    let (body, encoding) = if textual {
        (String::from_utf8_lossy(&bytes).into_owned(), "text")
    } else {
        (STANDARD.encode(&bytes), "base64")
    };
    Ok(json!({
        "status": status,
        "headers": out_headers,
        "body": body,
        "bodyEncoding": encoding,
        "url": final_url,
    }))
}
