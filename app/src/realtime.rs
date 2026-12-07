//! Postgres changes are invalidations, never a source of balances. Reload via
//! the normal staff-only REST paths after join, reconnect, or a queued change.

use dioxus::prelude::*;
use futures::{select, FutureExt, SinkExt, StreamExt};
use gloo_net::websocket::{futures::WebSocket, Message};
use gloo_timers::future::{IntervalStream, TimeoutFuture};
use serde_json::{json, Value};

use crate::{api, data::Ctx, local};

const TOPIC: &str = "realtime:stock";
const TABLES: &[&str] = &[
    "inventory", "items", "categories", "recipe_mappings", "inv_item_details", "inv_shared_moves",
    "inv_costs", "inv_settings", "orders", "order_items", "menu_add_ons",
];

pub fn use_live(mut ctx: Ctx) {
    use_future(move || async move {
        let mut delay = 1_000;
        loop {
            let user = ctx.api.session.peek().as_ref().map(|s| s.user_id.clone());
            if let Some(user) = user.filter(|_| local::online()) {
                let was_live = run(ctx, &user).await;
                ctx.live.set(false);
                delay = if was_live { 1_000 } else { (delay * 2).min(30_000) };
            } else {
                delay = 1_000;
            }
            TimeoutFuture::new(delay).await;
        }
    });
}

async fn run(mut ctx: Ctx, user: &str) -> bool {
    let Some(url) = api::realtime_url() else { return false };
    let Ok(mut token) = ctx.api.bearer().await else { return false };
    let Ok(mut socket) = WebSocket::open(&url) else { return false };
    let join = json!({
        "topic":TOPIC,"event":"phx_join","ref":"1","payload":{
            "config":{
                "broadcast":{"self":false},"presence":{"key":""},"private":false,
                "postgres_changes":TABLES.iter().map(|table|json!({"event":"*","schema":"public","table":table})).collect::<Vec<_>>()
            },
            "access_token": token,
        }
    });
    if !send(&mut socket, join).await { return false; }
    let mut tick = IntervalStream::new(1_000);
    let mut elapsed = 0u32;
    let mut pending_heartbeat = None;
    let mut joined = false;
    let mut dirty = false;
    loop {
        select! {
            message = socket.next().fuse() => {
                let Some(Ok(Message::Text(message))) = message else { break };
                let Ok(message) = serde_json::from_str::<Value>(&message) else { continue };
                let event = message["event"].as_str().unwrap_or("");
                let topic = message["topic"].as_str().unwrap_or("");
                let reference = message["ref"].as_str();
                match (topic, event, reference) {
                    (TOPIC, "phx_reply", Some("1")) => {
                        if message["payload"]["status"] != "ok" { break; }
                        joined = true;
                        ctx.live.set(true);
                        ctx.reload();
                    }
                    (TOPIC, "postgres_changes", _) if joined => { dirty = true; }
                    (TOPIC, "phx_error" | "phx_close", _) => { break; }
                    (TOPIC, "system", _) if message["payload"]["status"] == "error" => { break; }
                    ("phoenix", "phx_reply", Some(r)) if pending_heartbeat.as_deref() == Some(r) => {
                        pending_heartbeat = None;
                    }
                    _ => {}
                }
            }
            _ = tick.next().fuse() => {
                if !local::online() || !ctx.api.session.peek().as_ref().is_some_and(|s| s.user_id == user) { break; }
                elapsed = elapsed.wrapping_add(1);
                if !joined && elapsed >= 10 { break; }
                if dirty {
                    dirty = false;
                    ctx.reload();
                }
                if elapsed % 20 == 0 {
                    if pending_heartbeat.is_some() { break; }
                    let r = format!("heartbeat-{elapsed}");
                    if !send(&mut socket, json!({"topic":"phoenix","event":"heartbeat","ref":r,"payload":{}})).await { break; }
                    pending_heartbeat = Some(r);
                    let Ok(next) = ctx.api.bearer().await else { break };
                    if next != token {
                        if !send(&mut socket, json!({"topic":TOPIC,"event":"access_token",
                            "ref":format!("token-{elapsed}"),"payload":{"access_token":next}})).await { break; }
                        token = next;
                    }
                }
            }
        }
    }
    joined
}

async fn send(socket: &mut WebSocket, message: Value) -> bool {
    let write = socket.send(Message::Text(message.to_string()));
    match futures::future::select(Box::pin(write), TimeoutFuture::new(8_000)).await {
        futures::future::Either::Left((Ok(()), _)) => true,
        _ => false,
    }
}
