#![cfg(feature = "server")]

//! S3 архивиране на SurrealDB базата: експорт към `.surql` и качване/списък
//! в S3-съвместимо хранилище (AWS S3, MinIO, Cloudflare R2, Wasabi и др.)
//! с AWS Signature Version 4.

use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

use dioxus::prelude::ServerFnError;
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};

use crate::db::query;
use crate::models::S3BackupInfo;
use crate::params;

type HmacSha256 = Hmac<Sha256>;

#[derive(Debug, Clone, Default)]
pub struct S3Config {
    pub endpoint: String,
    pub region: String,
    pub bucket: String,
    pub access_key: String,
    pub secret_key: String,
    pub prefix: String,
    pub path_style: bool,
}

pub async fn load_config(company_id: &str) -> Result<S3Config, ServerFnError> {
    let rows = query(
        "SELECT key, value FROM setting WHERE company_id = type::record($company_id)",
        params! { "company_id" => company_id.to_string() },
    )
    .await
    .map_err(ServerFnError::new)?;
    let mut map: HashMap<String, String> = HashMap::new();
    for r in rows {
        if let Some(k) = r.get("key").and_then(|v| v.as_str()) {
            let v = r.get("value").and_then(|v| v.as_str()).unwrap_or("").to_string();
            map.insert(k.to_string(), v);
        }
    }
    let get = |k: &str| map.get(k).cloned().unwrap_or_default().trim().to_string();
    let mut prefix = get("s3_prefix");
    if !prefix.is_empty() {
        prefix = prefix.trim_start_matches('/').to_string();
        if !prefix.ends_with('/') {
            prefix.push('/');
        }
    }
    let region = {
        let r = get("s3_region");
        if r.is_empty() { "us-east-1".to_string() } else { r }
    };
    let path_style = {
        let v = get("s3_path_style");
        if v.is_empty() { true } else { v == "1" || v == "true" }
    };
    Ok(S3Config {
        endpoint: get("s3_endpoint").trim_end_matches('/').to_string(),
        region,
        bucket: get("s3_bucket"),
        access_key: get("s3_access_key"),
        secret_key: get("s3_secret_key"),
        prefix,
        path_style,
    })
}

fn sha256_hex(data: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(data);
    h.finalize().iter().map(|b| format!("{:02x}", b)).collect()
}

fn hmac_sha256(key: &[u8], data: &str) -> Vec<u8> {
    let mut mac = HmacSha256::new_from_slice(key).expect("hmac key");
    mac.update(data.as_bytes());
    mac.finalize().into_bytes().to_vec()
}

fn percent_encode(raw: &str, encode_slash: bool) -> String {
    let mut out = String::new();
    for b in raw.as_bytes() {
        let ch = *b;
        let unreserved = ch.is_ascii_alphanumeric() || matches!(ch, b'-' | b'_' | b'.' | b'~');
        if unreserved || (ch == b'/' && !encode_slash) {
            out.push(ch as char);
        } else {
            out.push_str(&format!("%{:02X}", ch));
        }
    }
    out
}

fn encode_key(key: &str) -> String {
    key.trim_start_matches('/')
        .split('/')
        .map(|seg| percent_encode(seg, false))
        .collect::<Vec<_>>()
        .join("/")
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { (mp + 3) as u32 } else { (mp - 9) as u32 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// (YYYYMMDD, YYYYMMDDTHHMMSSZ, YYYY-MM-DDTHH:MM:SSZ)
fn utc_now_parts() -> (String, String, String) {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let days = secs.div_euclid(86400);
    let sod = secs.rem_euclid(86400);
    let (y, m, d) = civil_from_days(days);
    let hh = sod / 3600;
    let mm = (sod % 3600) / 60;
    let ss = sod % 60;
    (
        format!("{:04}{:02}{:02}", y, m, d),
        format!("{:04}{:02}{:02}T{:02}{:02}{:02}Z", y, m, d, hh, mm, ss),
        format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z", y, m, d, hh, mm, ss),
    )
}

fn split_endpoint(endpoint: &str) -> Result<(String, String, String), ServerFnError> {
    let ep = endpoint.trim().trim_end_matches('/');
    let (scheme, rest) = ep
        .split_once("://")
        .ok_or_else(|| ServerFnError::new("S3 endpoint трябва да започва с http:// или https://"))?;
    let (host, base_path) = match rest.split_once('/') {
        Some((h, p)) => (h.to_string(), format!("/{}", p.trim_matches('/'))),
        None => (rest.to_string(), String::new()),
    };
    if host.trim().is_empty() {
        return Err(ServerFnError::new("S3 endpoint е невалиден."));
    }
    Ok((scheme.to_string(), host, base_path))
}

fn validate(cfg: &S3Config) -> Result<(), ServerFnError> {
    if cfg.endpoint.trim().is_empty() || cfg.bucket.trim().is_empty() {
        return Err(ServerFnError::new("Попълнете S3 endpoint и bucket."));
    }
    if cfg.access_key.trim().is_empty() || cfg.secret_key.trim().is_empty() {
        return Err(ServerFnError::new("Попълнете S3 Access Key и Secret Key."));
    }
    Ok(())
}

fn signed_request(
    method: reqwest::Method,
    cfg: &S3Config,
    key: &str,
    query_pairs: &[(&str, &str)],
    payload: &[u8],
) -> Result<reqwest::RequestBuilder, ServerFnError> {
    validate(cfg)?;
    let (scheme, host, base_path) = split_endpoint(&cfg.endpoint)?;
    let enc_key = encode_key(key);
    let (host_header, canonical_uri) = if cfg.path_style {
        let base = base_path.trim_end_matches('/');
        let uri = if enc_key.is_empty() {
            format!("{}/{}", base, percent_encode(cfg.bucket.trim(), false))
        } else {
            format!(
                "{}/{}/{}",
                base,
                percent_encode(cfg.bucket.trim(), false),
                enc_key
            )
        };
        (host.clone(), uri)
    } else {
        let bucket_host = format!("{}.{}", cfg.bucket.trim(), host);
        let uri = if enc_key.is_empty() {
            format!("{}/", base_path)
        } else {
            format!("{}/{}", base_path, enc_key)
        };
        (bucket_host, uri)
    };
    let mut pairs: Vec<(String, String)> = query_pairs
        .iter()
        .map(|(k, v)| (percent_encode(k, true), percent_encode(v, true)))
        .collect();
    pairs.sort();
    let canonical_query = pairs
        .iter()
        .map(|(k, v)| format!("{}={}", k, v))
        .collect::<Vec<_>>()
        .join("&");

    let (datestamp, amzdate, _) = utc_now_parts();
    let payload_hash = sha256_hex(payload);
    let canonical_headers = format!(
        "host:{}\nx-amz-content-sha256:{}\nx-amz-date:{}\n",
        host_header, payload_hash, amzdate
    );
    let signed_headers = "host;x-amz-content-sha256;x-amz-date";
    let canonical_request = format!(
        "{}\n{}\n{}\n{}\n{}\n{}",
        method.as_str(),
        canonical_uri,
        canonical_query,
        canonical_headers,
        signed_headers,
        payload_hash
    );
    let scope = format!("{}/{}/s3/aws4_request", datestamp, cfg.region);
    let string_to_sign = format!(
        "AWS4-HMAC-SHA256\n{}\n{}\n{}",
        amzdate,
        scope,
        sha256_hex(canonical_request.as_bytes())
    );
    let k_date = hmac_sha256(format!("AWS4{}", cfg.secret_key).as_bytes(), &datestamp);
    let k_region = hmac_sha256(&k_date, &cfg.region);
    let k_service = hmac_sha256(&k_region, "s3");
    let k_signing = hmac_sha256(&k_service, "aws4_request");
    let signature: String = hmac_sha256(&k_signing, &string_to_sign)
        .iter()
        .map(|b| format!("{:02x}", b))
        .collect();
    let auth = format!(
        "AWS4-HMAC-SHA256 Credential={}/{}, SignedHeaders={}, Signature={}",
        cfg.access_key, scope, signed_headers, signature
    );
    let mut url = format!("{scheme}://{host_header}{canonical_uri}");
    if !canonical_query.is_empty() {
        url.push('?');
        url.push_str(&canonical_query);
    }
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(180))
        .build()
        .map_err(|e| ServerFnError::new(format!("HTTP client error: {}", e)))?;
    let mut req = client
        .request(method, url)
        .header("x-amz-date", amzdate)
        .header("x-amz-content-sha256", payload_hash)
        .header("Authorization", auth);
    if !payload.is_empty() {
        req = req.body(payload.to_vec());
    }
    Ok(req)
}

pub async fn create_backup(company_id: &str) -> Result<S3BackupInfo, ServerFnError> {
    let cfg = load_config(company_id).await?;
    validate(&cfg)?;
    let dump = crate::db::export_database()
        .await
        .map_err(ServerFnError::new)?;
    let (datestamp, amzdate, _) = utc_now_parts();
    let time_part = amzdate.get(9..15).unwrap_or("000000");
    let file_name = format!("skpos-{}-{}.surql", datestamp, time_part);
    let key = format!("{}{}", cfg.prefix, file_name);
    let req = signed_request(reqwest::Method::PUT, &cfg, &key, &[], &dump)?;
    let resp = req
        .send()
        .await
        .map_err(|e| ServerFnError::new(format!("S3 качване неуспешно: {}", e)))?;
    if !resp.status().is_success() {
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        return Err(ServerFnError::new(format!(
            "S3 върна {}: {}",
            status,
            body.chars().take(300).collect::<String>()
        )));
    }
    let (_, _, iso) = utc_now_parts();
    Ok(S3BackupInfo {
        key,
        file_name,
        size: dump.len() as i64,
        last_modified: iso,
    })
}

fn xml_unescape(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
}

fn xml_tag(block: &str, tag: &str) -> Option<String> {
    let open = format!("<{}>", tag);
    let close = format!("</{}>", tag);
    let start = block.find(&open)? + open.len();
    let end = block[start..].find(&close)? + start;
    Some(xml_unescape(block[start..end].trim()))
}

pub async fn list_backups(company_id: &str) -> Result<Vec<S3BackupInfo>, ServerFnError> {
    let cfg = load_config(company_id).await?;
    validate(&cfg)?;
    let mut pairs: Vec<(&str, &str)> = vec![("list-type", "2")];
    if !cfg.prefix.is_empty() {
        pairs.push(("prefix", cfg.prefix.as_str()));
    }
    let req = signed_request(reqwest::Method::GET, &cfg, "", &pairs, &[])?;
    let resp = req
        .send()
        .await
        .map_err(|e| ServerFnError::new(format!("S3 списък неуспешен: {}", e)))?;
    if !resp.status().is_success() {
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        return Err(ServerFnError::new(format!(
            "S3 върна {}: {}",
            status,
            body.chars().take(300).collect::<String>()
        )));
    }
    let body = resp.text().await.map_err(ServerFnError::new)?;
    let mut out = Vec::new();
    let mut rest = body.as_str();
    while let Some(pos) = rest.find("<Contents>") {
        let after = &rest[pos + "<Contents>".len()..];
        let Some(end) = after.find("</Contents>") else {
            break;
        };
        let block = &after[..end];
        if let Some(key) = xml_tag(block, "Key") {
            let size = xml_tag(block, "Size")
                .and_then(|s| s.parse::<i64>().ok())
                .unwrap_or(0);
            let last_modified = xml_tag(block, "LastModified").unwrap_or_default();
            let file_name = if !cfg.prefix.is_empty() && key.starts_with(&cfg.prefix) {
                key[cfg.prefix.len()..].to_string()
            } else {
                key.rsplit('/').next().unwrap_or(&key).to_string()
            };
            if file_name.ends_with(".surql") {
                out.push(S3BackupInfo {
                    key,
                    file_name,
                    size,
                    last_modified,
                });
            }
        }
        rest = &after[end + "</Contents>".len()..];
    }
    out.sort_by(|a, b| b.key.cmp(&a.key));
    out.truncate(100);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sigv4_helpers_and_key_encoding() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(encode_key("skbot/backups/a b.surql"), "skbot/backups/a%20b.surql");
        assert_eq!(percent_encode("a/b c", true), "a%2Fb%20c");
        assert!(split_endpoint("https://s3.eu-central-1.amazonaws.com").is_ok());
        assert!(split_endpoint("minio:9000").is_err());
    }
}
