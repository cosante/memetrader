//! ChatGPT Apps SDK wiring: `_meta["openai/outputTemplate"]` for the 3
//! tools that get an inline result card, and the `ui://` resources those
//! templates point at. Zero tool-logic duplication: a card only reads the
//! same `structuredContent` `tools/call` already returns (`launch::describe`
//! via `parabolic_launch`, `holder::buy`'s simulate-first result via
//! `parabolic_buy`, `parabolic_index::records::dev_record`'s JSON via
//! `parabolic_dev_record`). The HTML lives under `apps/parabolic/chatgpt/`
//! (not inside this crate) so it is one thing to open and edit for the
//! ChatGPT/Claude-connector surface; `include_str!` pulls it into the
//! binary at compile time, so there is nothing to ship or path-resolve at
//! runtime.
//!
//! Apps SDK widgets are plain sandboxed HTML (`text/html+skybridge`), not
//! an Astryx/React bundle: there is no build step inside the iframe the
//! host loads, so each widget is hand-written CSS using Astryx's token
//! *names and values* (`astryx docs tokens-color`/`tokens-radius`, 2026-12)
//! — one accent (`--color-accent`), neutral surfaces, no gradients, no
//! emoji — rather than a false claim that the Astryx runtime itself runs
//! here.

use serde_json::{json, Value};

/// `ui://` URI, mime type and the embedded HTML for one widget.
struct Widget {
    uri: &'static str,
    title: &'static str,
    html: &'static str,
}

const LAUNCH_HTML: &str = include_str!("../../../apps/parabolic/chatgpt/widgets/launch-card.html");
const TRADE_HTML: &str = include_str!("../../../apps/parabolic/chatgpt/widgets/trade-card.html");
const DEV_RECORD_HTML: &str =
    include_str!("../../../apps/parabolic/chatgpt/widgets/dev-record-card.html");

const WIDGET_MIME: &str = "text/html+skybridge";

const WIDGETS: &[Widget] = &[
    Widget {
        uri: "ui://widget/parabolic-launch.html",
        title: "Parabolic launch card",
        html: LAUNCH_HTML,
    },
    Widget {
        uri: "ui://widget/parabolic-trade.html",
        title: "Parabolic trade card",
        html: TRADE_HTML,
    },
    Widget {
        uri: "ui://widget/parabolic-dev-record.html",
        title: "Parabolic dev record card",
        html: DEV_RECORD_HTML,
    },
];

/// `_meta` for `tools/list`, for exactly the tools that have a card.
/// `None` for every other tool: `tools/list` adds nothing for them, so
/// non-ChatGPT clients (Claude Code's stdio plugin, the Streamable HTTP
/// transport without a `ui://`-aware host) see the same tool they always
/// did.
pub fn widget_meta(tool_name: &str) -> Option<Value> {
    let (uri, invoking, invoked) = match tool_name {
        "parabolic_launch" => (
            "ui://widget/parabolic-launch.html",
            "Checking the launch on Parabolic...",
            "Launch checked",
        ),
        "parabolic_buy" => (
            "ui://widget/parabolic-trade.html",
            "Pricing the trade on Parabolic's curve...",
            "Trade simulated",
        ),
        "parabolic_dev_record" => (
            "ui://widget/parabolic-dev-record.html",
            "Pulling the dev's record on Parabolic...",
            "Dev record ready",
        ),
        _ => return None,
    };
    Some(json!({
        "openai/outputTemplate": uri,
        "openai/toolInvocation/invoking": invoking,
        "openai/toolInvocation/invoked": invoked,
        "openai/widgetAccessible": true,
    }))
}

/// `resources/list`: the 3 widget templates, nothing else. Parabolic has
/// no other resource kind today.
pub fn resources_list() -> Vec<Value> {
    WIDGETS
        .iter()
        .map(|w| {
            json!({
                "uri": w.uri,
                "name": w.title,
                "mimeType": WIDGET_MIME,
            })
        })
        .collect()
}

/// `resources/read`: the one `contents` entry for `uri`, or `None` if it
/// names no widget this server has.
pub fn resource_read(uri: &str) -> Option<Value> {
    let w = WIDGETS.iter().find(|w| w.uri == uri)?;
    Some(json!({
        "uri": w.uri,
        "mimeType": WIDGET_MIME,
        "text": w.html,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meta_only_for_the_three_named_tools() {
        assert!(widget_meta("parabolic_launch").is_some());
        assert!(widget_meta("parabolic_buy").is_some());
        assert!(widget_meta("parabolic_dev_record").is_some());
        assert!(widget_meta("parabolic_sell").is_none());
        assert!(widget_meta("parabolic_launches").is_none());
    }

    #[test]
    fn every_meta_uri_resolves_to_a_resource() {
        for name in ["parabolic_launch", "parabolic_buy", "parabolic_dev_record"] {
            let meta = widget_meta(name).unwrap();
            let uri = meta["openai/outputTemplate"].as_str().unwrap();
            let resource = resource_read(uri).expect("resource for the tool's own template");
            assert_eq!(resource["mimeType"], WIDGET_MIME);
            assert!(resource["text"].as_str().unwrap().contains("<html"));
        }
    }

    #[test]
    fn resources_list_matches_resource_read() {
        let listed = resources_list();
        assert_eq!(listed.len(), WIDGETS.len());
        for entry in listed {
            let uri = entry["uri"].as_str().unwrap();
            assert!(resource_read(uri).is_some());
        }
    }

    #[test]
    fn unknown_resource_is_none() {
        assert!(resource_read("ui://widget/does-not-exist.html").is_none());
    }
}
