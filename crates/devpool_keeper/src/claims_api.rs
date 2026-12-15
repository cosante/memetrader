//! `GET /v1/check?q=<handle|wallet|mint>&claimed_wins=N`: which claims
//! about a builder or coin are real (crate `verified::claims`). The
//! handle -> wallet registry is the verifier's evidence directory.
//!
//! `GET /check` is the same check as a public HTML page (MEM-14): a
//! search box, then one row per claim with its verdict and proof link.
//! Every value is escaped and only `https://` proof links are linked.

use std::path::PathBuf;
use std::sync::Arc;

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{Html, IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use rpc::Pool;
use serde::Deserialize;
use solana_sdk::pubkey::Pubkey;
use verified::claims::{check, load_registry, ClaimCtx, ClaimReport, Verdict};

pub struct ClaimsState {
    pub pool: Pool,
    pub explorer_suffix: String,
    pub dbc_configs: Vec<Pubkey>,
    pub evidence_dir: PathBuf,
    pub http: reqwest::Client,
}

#[derive(Deserialize)]
pub struct CheckQuery {
    q: String,
    claimed_wins: Option<u32>,
}

const BAD_QUERY: &str = "q must be a handle, wallet or mint";

/// A handle, wallet or mint: 1 to 64 of letters, digits, `-`, `_`, `@`.
pub fn valid_query(q: &str) -> bool {
    !q.is_empty() && q.len() <= 64 && q.chars().all(|c| c.is_ascii_alphanumeric() || "-_@".contains(c))
}

async fn run_check(s: &ClaimsState, q: &str, claimed_wins: Option<u32>) -> ClaimReport {
    let registry = load_registry(&s.evidence_dir);
    let ctx = ClaimCtx {
        http: &s.http,
        pool: &s.pool,
        explorer_suffix: &s.explorer_suffix,
        dbc_configs: &s.dbc_configs,
        registry: Some(&registry),
    };
    check(&ctx, q, claimed_wins).await
}

async fn check_claim(State(s): State<Arc<ClaimsState>>, Query(p): Query<CheckQuery>) -> Response {
    let q = p.q.trim();
    if !valid_query(q) {
        return (StatusCode::BAD_REQUEST, BAD_QUERY).into_response();
    }
    Json(run_check(&s, q, p.claimed_wins).await).into_response()
}

#[derive(Deserialize)]
pub struct PageQuery {
    q: Option<String>,
    claimed_wins: Option<String>,
}

async fn check_page(State(s): State<Arc<ClaimsState>>, Query(p): Query<PageQuery>) -> Response {
    let q = p.q.as_deref().unwrap_or("").trim().to_string();
    // An empty box from the form sends `claimed_wins=`: treat it as unset.
    let wins = match p.claimed_wins.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(w) => match w.parse::<u32>() {
            Ok(n) => Some(n),
            Err(_) => {
                let html = render_page(&q, None, None, Some("claimed wins must be a whole number"));
                return (StatusCode::BAD_REQUEST, Html(html)).into_response();
            }
        },
    };
    if q.is_empty() {
        return Html(render_page("", None, None, None)).into_response();
    }
    if !valid_query(&q) {
        return (StatusCode::BAD_REQUEST, Html(render_page(&q, wins, None, Some(BAD_QUERY)))).into_response();
    }
    let report = run_check(&s, &q, wins).await;
    Html(render_page(&q, wins, Some(&report), None)).into_response()
}

pub fn router(state: Arc<ClaimsState>) -> Router {
    Router::new()
        .route("/v1/check", get(check_claim))
        .route("/check", get(check_page))
        .with_state(state)
}

/// Minimal HTML escaping for text and attribute values.
pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

fn verdict_label(v: Verdict) -> (&'static str, &'static str) {
    match v {
        Verdict::Verified => ("verified", "Verified"),
        Verdict::NotVerified => ("not-verified", "Not verified"),
        Verdict::False => ("false", "False"),
        Verdict::Unknown => ("unknown", "Unknown"),
    }
}

fn proof_cell(url: Option<&str>) -> String {
    match url {
        Some(u) if u.starts_with("https://") && !u.chars().any(char::is_whitespace) => {
            format!("<a href=\"{0}\" rel=\"nofollow noopener\">{0}</a>", escape(u))
        }
        Some(u) => escape(u),
        None => String::new(),
    }
}

/// A failed lookup's detail carries the RPC error, which can name the
/// endpoint URL (paid endpoints put their key in it): the public page
/// says only that the lookup failed.
fn public_detail(v: Verdict, detail: &str) -> &str {
    if v == Verdict::Unknown && detail.starts_with("lookup failed") {
        "The lookup failed, so nothing is said either way. Try again in a minute."
    } else {
        detail
    }
}

/// The whole `/check` page: the search form, then the report or an error.
pub fn render_page(q: &str, wins: Option<u32>, report: Option<&ClaimReport>, error: Option<&str>) -> String {
    let mut body = format!(
        "<h1>Parabolic claim checker</h1>\
         <p>Paste an X or GitHub handle, a wallet or a coin's mint. Each claim comes back as \
         verified, not verified, false or unknown, with the link that proves it.</p>\
         <form method=\"get\" action=\"/check\">\
         <input name=\"q\" value=\"{}\" placeholder=\"handle, wallet or mint\" maxlength=\"64\" required>\
         <input name=\"claimed_wins\" value=\"{}\" placeholder=\"wins they claim (optional)\" inputmode=\"numeric\">\
         <button type=\"submit\">Check</button></form>",
        escape(q),
        wins.map(|w| w.to_string()).unwrap_or_default()
    );
    if let Some(e) = error {
        body.push_str(&format!("<p class=\"error\">{}</p>", escape(e)));
    }
    if let Some(r) = report {
        body.push_str(&format!(
            "<h2>{} <small>({})</small></h2><p class=\"summary\">{}</p>",
            escape(&r.query),
            escape(&r.subject),
            escape(&r.summary)
        ));
        if r.lines.is_empty() {
            body.push_str("<p>Nothing to check for this.</p>");
        } else {
            body.push_str("<table><thead><tr><th>Claim</th><th>Verdict</th><th>Detail</th><th>Proof</th></tr></thead><tbody>");
            for l in &r.lines {
                let (class, label) = verdict_label(l.verdict);
                body.push_str(&format!(
                    "<tr><td>{}</td><td class=\"v-{class}\">{label}</td><td>{}</td><td>{}</td></tr>",
                    escape(&l.claim),
                    escape(public_detail(l.verdict, &l.detail)),
                    proof_cell(l.proof_url.as_deref())
                ));
            }
            body.push_str("</tbody></table>");
        }
    }
    format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
         <title>Parabolic claim checker</title><style>{STYLE}</style></head>\
         <body><main>{body}</main></body></html>"
    )
}

const STYLE: &str = "body{font-family:system-ui,sans-serif;margin:0;padding:1rem;color:#111;background:#fff}\
main{max-width:56rem;margin:0 auto}input{padding:.4rem;margin:.2rem}button{padding:.4rem .8rem}\
table{border-collapse:collapse;width:100%;margin-top:1rem}td,th{border-bottom:1px solid #ddd;padding:.4rem;text-align:left;vertical-align:top}\
td a{word-break:break-all}.error{color:#b00020}.v-verified{color:#0a7d32;font-weight:600}\
.v-false{color:#b00020;font-weight:600}.v-not-verified{color:#8a5a00}.v-unknown{color:#666}\
@media (prefers-color-scheme:dark){body{background:#111;color:#eee}td,th{border-color:#333}}";

#[cfg(test)]
mod tests {
    use super::*;
    use verified::claims::ClaimLine;

    fn report() -> ClaimReport {
        ClaimReport {
            query: "scriptscrypt".into(),
            subject: "handle".into(),
            summary: "claims 6 wins -> 4 verified".into(),
            lines: vec![
                ClaimLine {
                    claim: "win: <script>alert(1)</script>".into(),
                    verdict: Verdict::Verified,
                    detail: "announced \"winner\"".into(),
                    proof_url: Some("https://earn.superteam.fun/listing/x".into()),
                },
                ClaimLine {
                    claim: "6 wins".into(),
                    verdict: Verdict::False,
                    detail: "only 4 announced".into(),
                    proof_url: Some("javascript:alert(1)".into()),
                },
                ClaimLine {
                    claim: "linked wallet".into(),
                    verdict: Verdict::Unknown,
                    detail: "lookup failed: https://rpc.example/?api-key=SECRET".into(),
                    proof_url: None,
                },
            ],
        }
    }

    #[test]
    fn queries_are_handles_wallets_or_mints_only() {
        assert!(valid_query("scriptscrypt"));
        assert!(valid_query("@some_dev-1"));
        assert!(valid_query("HwaSe4LvNra6KuNUCjr163UiWTAHRTXSEQnJmjM83p8Q"));
        assert!(!valid_query(""));
        assert!(!valid_query("a b"));
        assert!(!valid_query("<x>"));
        assert!(!valid_query(&"a".repeat(65)));
    }

    #[test]
    fn the_empty_page_is_just_the_form() {
        let html = render_page("", None, None, None);
        assert!(html.contains("<form method=\"get\" action=\"/check\">"));
        assert!(!html.contains("<table>"));
        assert!(!html.contains("class=\"error\""));
    }

    #[test]
    fn a_report_renders_one_row_per_claim_with_its_verdict() {
        let r = report();
        let html = render_page(&r.query, Some(6), Some(&r), None);
        assert_eq!(html.matches("<tr><td>").count(), 3);
        assert!(html.contains("claims 6 wins -&gt; 4 verified"));
        assert!(html.contains("<td class=\"v-verified\">Verified</td>"));
        assert!(html.contains("<td class=\"v-false\">False</td>"));
        assert!(html.contains("<td class=\"v-unknown\">Unknown</td>"));
        assert!(html.contains("name=\"claimed_wins\" value=\"6\""));
    }

    #[test]
    fn every_value_is_escaped_and_only_https_proofs_are_links() {
        let r = report();
        let html = render_page("x\"><script>", None, Some(&r), Some("<b>bad</b>"));
        assert!(!html.contains("<script>"));
        assert!(html.contains("win: &lt;script&gt;alert(1)&lt;/script&gt;"));
        assert!(html.contains("announced &quot;winner&quot;"));
        assert!(html.contains("value=\"x&quot;&gt;&lt;script&gt;\""));
        assert!(html.contains("&lt;b&gt;bad&lt;/b&gt;"));
        assert!(html.contains("<a href=\"https://earn.superteam.fun/listing/x\""));
        assert!(!html.contains("href=\"javascript:"));
        assert!(html.contains("<td>javascript:alert(1)</td>"));
    }

    #[test]
    fn a_failed_lookup_never_shows_the_rpc_error() {
        let r = report();
        let html = render_page(&r.query, None, Some(&r), None);
        assert!(!html.contains("SECRET"));
        assert!(html.contains("The lookup failed, so nothing is said either way."));
    }

    #[test]
    fn an_empty_report_says_so() {
        let mut r = report();
        r.lines.clear();
        let html = render_page(&r.query, None, Some(&r), None);
        assert!(html.contains("Nothing to check for this."));
        assert!(!html.contains("<table>"));
    }

    #[tokio::test]
    async fn the_page_route_serves_the_form_and_refuses_bad_input_without_any_lookup() {
        // No RPC endpoint is reachable: these requests must never need one.
        let state = Arc::new(ClaimsState {
            pool: Pool::new(vec![rpc::Endpoint::new(
                "unreachable",
                "http://127.0.0.1:1",
                None,
                rpc::RpcKind::Local,
                0,
            )]),
            explorer_suffix: "?cluster=devnet".into(),
            dbc_configs: Vec::new(),
            evidence_dir: PathBuf::from("/nonexistent"),
            http: reqwest::Client::new(),
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, router(state)).await.unwrap() });
        let http = reqwest::Client::builder().no_proxy().build().unwrap();
        let get = |path: &str| http.get(format!("http://{addr}{path}")).send();

        let r = get("/check").await.unwrap();
        assert_eq!(r.status(), 200);
        assert!(r.headers()["content-type"].to_str().unwrap().starts_with("text/html"));
        assert!(r.text().await.unwrap().contains("Parabolic claim checker"));

        let r = get("/check?q=&claimed_wins=").await.unwrap();
        assert_eq!(r.status(), 200);

        let r = get("/check?q=a%20b").await.unwrap();
        assert_eq!(r.status(), 400);
        assert!(r.text().await.unwrap().contains(BAD_QUERY));

        let r = get("/check?q=dev&claimed_wins=lots").await.unwrap();
        assert_eq!(r.status(), 400);
        assert!(r.text().await.unwrap().contains("whole number"));

        // The JSON route keeps its plain-text refusal.
        let r = get("/v1/check?q=%3Cx%3E").await.unwrap();
        assert_eq!(r.status(), 400);
    }
}
