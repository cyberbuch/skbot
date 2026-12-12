//! SK POS fiscal agent — runs on the till machine next to the fiscal device.
//!
//! The cloud/web SK POS server cannot reach the till's local ZFPLabServer,
//! so the browser on the till talks to this agent instead:
//!
//!   browser (web app) → http://127.0.0.1:4445 → ZFPLabServer :4444 → device
//!
//! The agent is scoped to ONE company (tenant): every request must carry the
//! configured company_id, and CORS is restricted to the configured app
//! origins. It exposes a high-level API (print receipt / report / cash move)
//! and executes the Tremol DirectAPI command sequences via the shared `zfp`
//! library.
//!
//! Configuration (environment):
//!   FISCAL_COMPANY_ID  required — e.g. "company:abc123" (from SK POS)
//!   FISCAL_PORT        default 4445
//!   ZFP_URL            default http://127.0.0.1:4444
//!   ALLOWED_ORIGINS    comma-separated app origins, or "*" (dev only)
//!                      default http://localhost:8080,http://127.0.0.1:8080

use axum::{
    extract::State,
    http::{header, HeaderValue, Method, Request, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use zfp::{ReceiptLine, ReceiptPayment, ZfpClient};

struct Config {
    company_id: String,
    zfp_url: String,
    allowed_origins: Vec<String>,
    allow_any_origin: bool,
}

#[derive(Serialize)]
struct OkResponse {
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    company_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    urn: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    rcp_num: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    xml: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    message: Option<String>,
}

#[derive(Serialize)]
struct ErrResponse {
    ok: bool,
    error: String,
}

fn err(status: StatusCode, msg: impl Into<String>) -> Response {
    (status, Json(ErrResponse { ok: false, error: msg.into() })).into_response()
}

fn check_company(cfg: &Config, company_id: &str) -> Result<(), Response> {
    if company_id == cfg.company_id {
        Ok(())
    } else {
        Err(err(StatusCode::FORBIDDEN, "company_id does not match this agent's company"))
    }
}

async fn cors(State(cfg): State<Arc<Config>>, req: Request<axum::body::Body>, next: Next) -> Response {
    let origin = req
        .headers()
        .get(header::ORIGIN)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();

    if req.method() == Method::OPTIONS {
        let mut resp = StatusCode::NO_CONTENT.into_response();
        apply_cors(&cfg, &origin, resp.headers_mut());
        return resp;
    }

    let mut resp = next.run(req).await;
    apply_cors(&cfg, &origin, resp.headers_mut());
    resp
}

fn apply_cors(cfg: &Config, origin: &str, headers: &mut header::HeaderMap) {
    let allowed = cfg.allow_any_origin
        || (!origin.is_empty() && cfg.allowed_origins.iter().any(|o| o == origin));
    if allowed {
        let value = if cfg.allow_any_origin { "*" } else { origin };
        if let Ok(v) = HeaderValue::from_str(value) {
            headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, v);
        }
        headers.insert(
            header::ACCESS_CONTROL_ALLOW_METHODS,
            HeaderValue::from_static("GET, POST, OPTIONS"),
        );
        headers.insert(
            header::ACCESS_CONTROL_ALLOW_HEADERS,
            HeaderValue::from_static("Content-Type"),
        );
    }
}

async fn health(State(cfg): State<Arc<Config>>) -> impl IntoResponse {
    Json(OkResponse {
        ok: true,
        company_id: Some(cfg.company_id.clone()),
        urn: None,
        rcp_num: None,
        xml: None,
        message: Some(format!("fiscal-agent → {}", cfg.zfp_url)),
    })
}

#[derive(Deserialize)]
struct StatusQuery {
    company_id: String,
}

async fn status(State(cfg): State<Arc<Config>>, axum::extract::Query(q): axum::extract::Query<StatusQuery>) -> Response {
    if let Err(e) = check_company(&cfg, &q.company_id) {
        return e;
    }
    let client = ZfpClient::new(&cfg.zfp_url);
    match client.call("ReadStatus", &[]).await {
        Ok(xml) => Json(OkResponse {
            ok: true,
            company_id: None,
            urn: None,
            rcp_num: None,
            xml: Some(xml),
            message: None,
        })
        .into_response(),
        Err(e) => err(StatusCode::BAD_GATEWAY, e.to_string()),
    }
}

#[derive(Deserialize)]
struct PrintRequest {
    company_id: String,
    urn: String,
    oper_num: String,
    oper_pass: String,
    lines: Vec<ReceiptLine>,
    payments: Vec<ReceiptPayment>,
}

async fn print(State(cfg): State<Arc<Config>>, Json(body): Json<PrintRequest>) -> Response {
    if let Err(e) = check_company(&cfg, &body.company_id) {
        return e;
    }
    if body.lines.is_empty() {
        return err(StatusCode::BAD_REQUEST, "empty receipt");
    }
    let client = ZfpClient::new(&cfg.zfp_url);
    // Recover from a previously aborted receipt before opening a new one.
    let _ = client.call("CancelReceipt", &[]).await;
    match zfp::print_receipt(
        &client,
        &body.oper_num,
        &body.oper_pass,
        &body.urn,
        &body.lines,
        &body.payments,
    )
    .await
    {
        Ok(rcp_num) => {
            eprintln!("[fiscal-agent] printed {} (device rcp {})", body.urn, rcp_num);
            Json(OkResponse {
                ok: true,
                company_id: None,
                urn: Some(body.urn),
                rcp_num: Some(rcp_num),
                xml: None,
                message: None,
            })
            .into_response()
        }
        Err(e) => {
            eprintln!("[fiscal-agent] print failed: {}", e);
            err(StatusCode::BAD_GATEWAY, e.to_string())
        }
    }
}

#[derive(Deserialize)]
struct ReportRequest {
    company_id: String,
    /// "X" (no zeroing) or "Z" (zeroing).
    zeroing: String,
}

async fn report(State(cfg): State<Arc<Config>>, Json(body): Json<ReportRequest>) -> Response {
    if let Err(e) = check_company(&cfg, &body.company_id) {
        return e;
    }
    if body.zeroing != "X" && body.zeroing != "Z" {
        return err(StatusCode::BAD_REQUEST, "zeroing must be X or Z");
    }
    let client = ZfpClient::new(&cfg.zfp_url);
    match client
        .call("PrintDailyReport", &[("OptionZeroing", body.zeroing.clone())])
        .await
    {
        Ok(_) => Json(OkResponse {
            ok: true,
            company_id: None,
            urn: None,
            rcp_num: None,
            xml: None,
            message: Some(format!("{} report sent to device", body.zeroing)),
        })
        .into_response(),
        Err(e) => err(StatusCode::BAD_GATEWAY, e.to_string()),
    }
}

#[derive(Deserialize)]
struct CashRequest {
    company_id: String,
    oper_num: String,
    oper_pass: String,
    /// Positive = received on account (in), negative = paid out (out).
    amount: f64,
    text: String,
}

async fn cash(State(cfg): State<Arc<Config>>, Json(body): Json<CashRequest>) -> Response {
    if let Err(e) = check_company(&cfg, &body.company_id) {
        return e;
    }
    if !body.amount.is_finite() || body.amount == 0.0 {
        return err(StatusCode::BAD_REQUEST, "amount must be a non-zero number");
    }
    let client = ZfpClient::new(&cfg.zfp_url);
    match client
        .call(
            "ReceivedOnAccount_PaidOut",
            &[
                ("OperNum", body.oper_num.clone()),
                ("OperPass", body.oper_pass.clone()),
                ("Amount", format!("{:.2}", body.amount)),
                ("Text", body.text.clone()),
            ],
        )
        .await
    {
        Ok(_) => Json(OkResponse {
            ok: true,
            company_id: None,
            urn: None,
            rcp_num: None,
            xml: None,
            message: Some("cash move registered on device".to_string()),
        })
        .into_response(),
        Err(e) => err(StatusCode::BAD_GATEWAY, e.to_string()),
    }
}

#[tokio::main]
async fn main() {
    let company_id = std::env::var("FISCAL_COMPANY_ID").unwrap_or_default();
    if company_id.is_empty() {
        eprintln!("FISCAL_COMPANY_ID is required (e.g. company:abc123 from SK POS).");
        std::process::exit(1);
    }
    let port: u16 = std::env::var("FISCAL_PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(4445);
    let zfp_url = std::env::var("ZFP_URL").unwrap_or_else(|_| "http://127.0.0.1:4444".to_string());
    let origins_raw = std::env::var("ALLOWED_ORIGINS")
        .unwrap_or_else(|_| "http://localhost:8080,http://127.0.0.1:8080".to_string());
    let allow_any_origin = origins_raw.trim() == "*";
    let allowed_origins: Vec<String> = origins_raw
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();

    let cfg = Arc::new(Config { company_id, zfp_url, allowed_origins, allow_any_origin });

    let app = Router::new()
        .route("/health", get(health))
        .route("/status", get(status))
        .route("/print", post(print))
        .route("/report", post(report))
        .route("/cash", post(cash))
        .layer(middleware::from_fn_with_state(cfg.clone(), cors))
        .with_state(cfg.clone());

    let addr = format!("127.0.0.1:{}", port);
    let listener = tokio::net::TcpListener::bind(&addr)
        .await
        .expect("failed to bind local port");
    println!(
        "fiscal-agent listening on http://{} (company {}, device bridge {})",
        addr, cfg.company_id, cfg.zfp_url
    );
    axum::serve(listener, app)
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await
        .expect("server error");
}
