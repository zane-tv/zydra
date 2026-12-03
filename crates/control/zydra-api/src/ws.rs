//! WebSocket `/v1/ws` handler exchanging `WsClientMsg` and `WsServerMsg`.

use crate::AppState;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::State;
use axum::response::IntoResponse;
use futures_util::{SinkExt, StreamExt};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::Mutex;
use tracing::debug;
use zydra_proto::{WsClientMsg, WsServerMsg};
use zydra_types::InstanceId;

#[derive(Debug, Clone, Copy)]
struct Subscription {
    frames: bool,
    logcat: bool,
    http: bool,
}

pub async fn ws_handler(
    ws: WebSocketUpgrade,
    State(state): State<AppState>,
) -> impl IntoResponse {
    ws.on_upgrade(move |socket| handle_ws(socket, state))
}

async fn handle_ws(socket: WebSocket, state: AppState) {
    let (mut sink, mut stream) = socket.split();

    // Immediately send an initial fleet snapshot.
    if let (Ok(instances), Ok(ram_budget)) = (
        state.controller.list_instances().await,
        state.controller.ram_budget().await,
    ) {
        let init = WsServerMsg::Snapshot {
            instances,
            ram_budget,
        };
        if let Ok(text) = serde_json::to_string(&init) {
            if sink.send(Message::Text(text.into())).await.is_err() {
                return;
            }
        }
    }

    let subs: Arc<Mutex<HashMap<InstanceId, Subscription>>> = Arc::new(Mutex::new(HashMap::new()));
    let (out_tx, mut out_rx) = tokio::sync::mpsc::channel::<WsServerMsg>(64);

    // Outbound sender task
    let writer_task = tokio::spawn(async move {
        while let Some(msg) = out_rx.recv().await {
            if let Ok(text) = serde_json::to_string(&msg) {
                if sink.send(Message::Text(text.into())).await.is_err() {
                    break;
                }
            }
        }
    });

    // Periodic pusher for active subscriptions
    let poll_controller = Arc::clone(&state.controller);
    let poll_subs = Arc::clone(&subs);
    let poll_tx = out_tx.clone();
    let poll_task = tokio::spawn(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_millis(500));
        loop {
            interval.tick().await;
            let active: Vec<(InstanceId, Subscription)> = {
                let map = poll_subs.lock().await;
                map.iter().map(|(k, v)| (k.clone(), *v)).collect()
            };
            if active.is_empty() {
                continue;
            }

            for (instance_id, sub) in active {
                if let Ok(metrics) = poll_controller
                    .instance_metrics(instance_id.as_str())
                    .await
                {
                    if poll_tx
                        .send(WsServerMsg::Metrics {
                            instance_id: instance_id.clone(),
                            metrics,
                        })
                        .await
                        .is_err()
                    {
                        return;
                    }
                }
                if sub.frames {
                    if let Ok(cap) = poll_controller.capture_screen(instance_id.as_str()).await {
                        if poll_tx
                            .send(WsServerMsg::Frame {
                                instance_id: instance_id.clone(),
                                width: cap.width,
                                height: cap.height,
                                png_base64: cap.png_base64,
                            })
                            .await
                            .is_err()
                        {
                            return;
                        }
                    }
                }
                if sub.logcat {
                    if let Ok(logs) = poll_controller.logcat(instance_id.as_str(), 10).await {
                        for entry in logs {
                            if poll_tx
                                .send(WsServerMsg::Log {
                                    instance_id: instance_id.clone(),
                                    entry,
                                })
                                .await
                                .is_err()
                            {
                                return;
                            }
                        }
                    }
                }
                if sub.http {
                    if let Ok(reqs) = poll_controller.http_traffic(instance_id.as_str(), 10).await {
                        for entry in reqs {
                            if poll_tx
                                .send(WsServerMsg::Http {
                                    instance_id: instance_id.clone(),
                                    entry,
                                })
                                .await
                                .is_err()
                            {
                                return;
                            }
                        }
                    }
                }
            }
        }
    });

    // Inbound client message loop
    while let Some(Ok(msg)) = stream.next().await {
        match msg {
            Message::Text(text) => match serde_json::from_str::<WsClientMsg>(&text) {
                Ok(WsClientMsg::Ping) => {
                    let _ = out_tx.send(WsServerMsg::Pong).await;
                }
                Ok(WsClientMsg::Input { instance_id, event }) => {
                    let _ = state.controller.send_input(instance_id.as_str(), event).await;
                }
                Ok(WsClientMsg::Subscribe {
                    instance_id,
                    frames,
                    logcat,
                    http,
                }) => {
                    let mut map = subs.lock().await;
                    if !frames && !logcat && !http {
                        map.remove(&instance_id);
                    } else {
                        map.insert(
                            instance_id,
                            Subscription {
                                frames,
                                logcat,
                                http,
                            },
                        );
                    }
                }
                Err(err) => {
                    debug!(error = %err, "ignoring invalid WsClientMsg payload");
                }
            },
            Message::Close(_) => break,
            _ => {}
        }
    }

    poll_task.abort();
    drop(out_tx);
    let _ = writer_task.await;
}
