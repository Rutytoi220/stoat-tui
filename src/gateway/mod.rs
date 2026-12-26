pub mod messages;

use crate::{log_debug, log_error, log_info, log_warn};
use futures_util::{SinkExt, StreamExt};
use messages::{ClientMessage, ServerMessage};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, Mutex};
use tokio::time::sleep;
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::protocol::Message as WsMessage;
use url::Url;

#[allow(dead_code, clippy::large_enum_variant)]
#[derive(Debug, Clone)]
pub enum GatewayEvent {
    Connecting,
    Connected,
    Authenticated,
    Latency(u64),
    MessageReceived(ServerMessage),
    Disconnected(String),
}

/// Parse and sanitize the gateway WebSocket URL using the `url` crate.
/// Ensures valid path target (e.g. "/" if empty) and strictly "?format=json".
pub fn build_gateway_url(raw_url: &str) -> Result<Url, String> {
    let mut ws_url = Url::parse(raw_url)
        .map_err(|e| format!("Invalid gateway URL '{}': {}", raw_url, e))?;

    // Ensure valid path target
    if ws_url.path().is_empty() {
        ws_url.set_path("/");
    }

    // Set ONLY format=json
    ws_url.query_pairs_mut()
        .clear()
        .append_pair("format", "json");

    Ok(ws_url)
}

pub struct BonfireClient {
    gateway_url: String,
    token: String,
    event_tx: mpsc::Sender<GatewayEvent>,
    outbound_rx: Option<mpsc::UnboundedReceiver<ClientMessage>>,
}

impl BonfireClient {
    pub fn new(gateway_url: String, token: String, event_tx: mpsc::Sender<GatewayEvent>) -> Self {
        Self {
            gateway_url,
            token,
            event_tx,
            outbound_rx: None,
        }
    }

    pub fn with_outbound(
        gateway_url: String,
        token: String,
        event_tx: mpsc::Sender<GatewayEvent>,
        outbound_rx: mpsc::UnboundedReceiver<ClientMessage>,
    ) -> Self {
        Self {
            gateway_url,
            token,
            event_tx,
            outbound_rx: Some(outbound_rx),
        }
    }

    pub fn start(mut self) -> tokio::task::JoinHandle<()> {
        tokio::spawn(async move {
            let mut outbound_rx = self.outbound_rx.take();
            let mut backoff = Duration::from_secs(1);
            let max_backoff = Duration::from_secs(30);

            loop {
                let ws_url = match build_gateway_url(&self.gateway_url) {
                    Ok(u) => u,
                    Err(e) => {
                        log_error!("Gateway URL error: {}", e);
                        let _ = self.event_tx.send(GatewayEvent::Disconnected(e)).await;
                        sleep(backoff).await;
                        continue;
                    }
                };

                let ws_url_str = ws_url.as_str();
                log_info!("Connecting to Bonfire gateway at {}", ws_url_str);
                let _ = self.event_tx.send(GatewayEvent::Connecting).await;

                match connect_async(ws_url_str).await {
                    Ok((ws_stream, _)) => {
                        log_info!("Connected to Bonfire gateway WebSocket at {}", ws_url_str);
                        let _ = self.event_tx.send(GatewayEvent::Connected).await;
                        backoff = Duration::from_secs(1); // Reset backoff on successful connect

                        let (mut write, mut read) = ws_stream.split();

                        // 1. Send Authenticate handshake
                        let auth_msg = ClientMessage::Authenticate {
                            token: self.token.clone(),
                        };
                        if let Ok(json) = serde_json::to_string(&auth_msg) {
                            log_debug!("Sending Authenticate handshake to Bonfire gateway");
                            if write.send(WsMessage::Text(json)).await.is_err() {
                                log_error!("Failed to send Authenticate message to Bonfire gateway");
                                let _ = self.event_tx.send(GatewayEvent::Disconnected("Failed to send auth".to_string())).await;
                                sleep(backoff).await;
                                continue;
                            }
                        }

                        // Set up heartbeat timer channel: sends {"type": "Ping", "data": 0} every 20 seconds
                        let (ping_tx, mut ping_rx) = mpsc::channel::<()>(4);
                        let heartbeat_task = tokio::spawn(async move {
                            loop {
                                sleep(Duration::from_secs(20)).await;
                                if ping_tx.send(()).await.is_err() {
                                    break;
                                }
                            }
                        });

                        let last_ping_sent = Arc::new(Mutex::new(None::<Instant>));

                        loop {
                            let ping_sent_clone = last_ping_sent.clone();
                            tokio::select! {
                                Some(_) = ping_rx.recv() => {
                                    let ping = ClientMessage::Ping { data: 0 };
                                    if let Ok(json) = serde_json::to_string(&ping) {
                                        *ping_sent_clone.lock().await = Some(Instant::now());
                                        if write.send(WsMessage::Text(json)).await.is_err() {
                                            log_warn!("Failed to send gateway heartbeat ping");
                                            break;
                                        }
                                    }
                                }
                                Some(out_msg) = async {
                                    match outbound_rx.as_mut() {
                                        Some(rx) => rx.recv().await,
                                        None => std::future::pending().await,
                                    }
                                } => {
                                    if let Ok(json) = serde_json::to_string(&out_msg) {
                                        if write.send(WsMessage::Text(json)).await.is_err() {
                                            log_warn!("Failed to send outbound gateway message");
                                            break;
                                        }
                                    }
                                }
                                msg = read.next() => {
                                    match msg {
                                        Some(Ok(WsMessage::Text(text))) => {
                                            if let Some(server_msg) = ServerMessage::parse_resilient(&text) {
                                                match &server_msg {
                                                    ServerMessage::Ready { servers, channels, users, .. } => {
                                                        log_info!(
                                                            "Gateway Ready event: {} servers, {} channels, {} users",
                                                            servers.len(),
                                                            channels.len(),
                                                            users.len()
                                                        );
                                                    }
                                                    ServerMessage::Authenticated => {
                                                        log_info!("Gateway Authenticated event received");
                                                        let _ = self.event_tx.send(GatewayEvent::Authenticated).await;
                                                    }
                                                    ServerMessage::Pong { .. } => {
                                                        if let Some(sent) = ping_sent_clone.lock().await.take() {
                                                            let latency = sent.elapsed().as_millis() as u64;
                                                            log_debug!("Gateway Pong: {}ms latency", latency);
                                                            let _ = self.event_tx.send(GatewayEvent::Latency(latency)).await;
                                                        }
                                                    }
                                                    _ => {}
                                                }
                                                let _ = self.event_tx.send(GatewayEvent::MessageReceived(server_msg)).await;
                                            }
                                        }
                                        Some(Ok(WsMessage::Close(frame))) => {
                                            let reason = frame.map(|f| format!("code: {}, reason: {}", f.code, f.reason)).unwrap_or_else(|| "Closed by server".to_string());
                                            log_warn!("Bonfire gateway WebSocket closed: {}", reason);
                                            let _ = self.event_tx.send(GatewayEvent::Disconnected(reason)).await;
                                            break;
                                        }
                                        Some(Ok(WsMessage::Ping(data))) => {
                                            let _ = write.send(WsMessage::Pong(data)).await;
                                        }
                                        Some(Err(e)) => {
                                            log_error!("Bonfire gateway WebSocket error: {}", e);
                                            let _ = self.event_tx.send(GatewayEvent::Disconnected(format!("Error: {}", e))).await;
                                            break;
                                        }
                                        None => {
                                            log_warn!("Bonfire gateway WebSocket stream ended");
                                            let _ = self.event_tx.send(GatewayEvent::Disconnected("Stream ended".to_string())).await;
                                            break;
                                        }
                                        _ => {}
                                    }
                                }
                            }
                        }

                        heartbeat_task.abort();
                    }
                    Err(e) => {
                        log_error!("Failed to connect to Bonfire gateway at {}: {}", ws_url, e);
                        let _ = self.event_tx.send(GatewayEvent::Disconnected(format!("Failed to connect: {}", e))).await;
                    }
                }

                sleep(backoff).await;
                backoff = (backoff * 2).min(max_backoff);
            }
        })
    }
}
