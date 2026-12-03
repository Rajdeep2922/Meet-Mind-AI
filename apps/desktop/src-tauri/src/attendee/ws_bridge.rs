use std::io::ErrorKind;
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crossbeam_channel::{unbounded, Receiver, Sender};
use serde::{Deserialize, Serialize};
use tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tungstenite::{accept_hdr, Error as WsError, Message};

pub const ATTENDEE_WS_PORT: u16 = 47821;

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum BridgeOutboundMsg {
    #[serde(rename = "arm_session")]
    ArmSession {
        #[serde(rename = "meetingId")]
        meeting_id: String,
        #[serde(rename = "targetMeetCode")]
        target_meet_code: String,
        #[serde(rename = "autoJoin")]
        auto_join: bool,
        #[serde(rename = "muteMic")]
        mute_mic: bool,
        #[serde(rename = "cameraOff")]
        camera_off: bool,
        #[serde(rename = "selfName", default)]
        self_name: Option<String>,
    },
    #[serde(rename = "disarm_session")]
    DisarmSession,
}

#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ParticipantWireEntry {
    #[serde(default)]
    pub key: String,
    pub name: String,
    #[serde(default)]
    pub is_self: bool,
    #[serde(default)]
    pub is_muted: bool,
    #[serde(default)]
    pub is_speaking: bool,
}

#[derive(Debug, Clone)]
pub enum BridgeInboundEvent {
    ExtensionConnected,
    ExtensionDisconnected,
    MeetState {
        meeting_id: String,
        state: String,
        detail: Option<String>,
        participants: Vec<String>,
        active_speaker: Option<String>,
        participant_entries: Vec<ParticipantWireEntry>,
        speaker_source: Option<String>,
        local_mic_unmuted: bool,
        webrtc_track_ids: Vec<String>,
        webrtc_ssrcs: Vec<u32>,
    },
    PcmAudio {
        sample_rate: u32,
        rms: f32,
        pcm_i16le: Vec<u8>,
    },
}

#[derive(Debug, Deserialize)]
struct RawInboundJson {
    #[serde(rename = "type")]
    msg_type: String,
    #[serde(rename = "meetingId", default)]
    meeting_id: String,
    #[serde(default)]
    state: String,
    #[serde(default)]
    detail: Option<String>,
    #[serde(default)]
    participants: Vec<String>,
    #[serde(rename = "activeSpeaker", default)]
    active_speaker: Option<String>,
    #[serde(rename = "participantEntries", default)]
    participant_entries: Vec<ParticipantWireEntry>,
    #[serde(rename = "speakerSource", default)]
    speaker_source: Option<String>,
    #[serde(rename = "localMicUnmuted", default)]
    local_mic_unmuted: bool,
    #[serde(rename = "webrtcTrackIds", default)]
    webrtc_track_ids: Vec<String>,
    #[serde(rename = "webrtcSsrcs", default)]
    webrtc_ssrcs: Vec<u32>,
}

pub struct WsBridgeHandle {
    listening: Arc<AtomicBool>,
    last_error: Arc<Mutex<Option<String>>>,
    connected_count: Arc<AtomicUsize>,
    current_arm: Arc<Mutex<Option<BridgeOutboundMsg>>>,
    client_senders: Arc<Mutex<Vec<Sender<BridgeOutboundMsg>>>>,
    shutdown: Arc<AtomicBool>,
    handle: Mutex<Option<JoinHandle<()>>>,
}

impl WsBridgeHandle {
    pub fn start(port: u16, inbound_tx: Sender<BridgeInboundEvent>) -> std::io::Result<Self> {
        let listening = Arc::new(AtomicBool::new(false));
        let last_error = Arc::new(Mutex::new(None));
        let connected_count = Arc::new(AtomicUsize::new(0));
        let current_arm = Arc::new(Mutex::new(None));
        let client_senders: Arc<Mutex<Vec<Sender<BridgeOutboundMsg>>>> =
            Arc::new(Mutex::new(Vec::new()));
        let shutdown = Arc::new(AtomicBool::new(false));

        // Attempt immediate bind; if port is temporarily busy (e.g. previous instance closing),
        // the background thread keeps retrying every 500ms cleanly instead of giving up permanently.
        let initial_listener = TcpListener::bind(("127.0.0.1", port));
        if let Ok(ref l) = initial_listener {
            let _ = l.set_nonblocking(true);
            listening.store(true, Ordering::SeqCst);
        } else if let Err(ref e) = initial_listener {
            if let Ok(mut g) = last_error.lock() {
                *g = Some(format!("Port {} bind pending: {}", port, e));
            }
        }

        let listen_flag = listening.clone();
        let err_ref = last_error.clone();
        let cc = connected_count.clone();
        let arm_ref = current_arm.clone();
        let senders_ref = client_senders.clone();
        let stop_ref = shutdown.clone();

        let handle = thread::Builder::new()
            .name("mm-attendee-ws".to_string())
            .spawn(move || {
                let mut bound_listener = initial_listener.ok();
                while !stop_ref.load(Ordering::SeqCst) {
                    if bound_listener.is_none() {
                        match TcpListener::bind(("127.0.0.1", port)) {
                            Ok(l) => {
                                let _ = l.set_nonblocking(true);
                                listen_flag.store(true, Ordering::SeqCst);
                                if let Ok(mut g) = err_ref.lock() {
                                    *g = None;
                                }
                                bound_listener = Some(l);
                            }
                            Err(e) => {
                                listen_flag.store(false, Ordering::SeqCst);
                                if let Ok(mut g) = err_ref.lock() {
                                    *g = Some(format!("Waiting for localhost port {}: {}", port, e));
                                }
                                thread::sleep(Duration::from_millis(500));
                                continue;
                            }
                        }
                    }

                    if let Some(ref listener) = bound_listener {
                        match listener.accept() {
                            Ok((stream, _addr)) => {
                                let cc2 = cc.clone();
                                let arm2 = arm_ref.clone();
                                let senders2 = senders_ref.clone();
                                let stop2 = stop_ref.clone();
                                let tx2 = inbound_tx.clone();
                                thread::spawn(move || {
                                    handle_client(stream, cc2, arm2, senders2, stop2, tx2);
                                });
                            }
                            Err(ref e) if e.kind() == ErrorKind::WouldBlock => {
                                thread::sleep(Duration::from_millis(40));
                            }
                            Err(_) => {
                                thread::sleep(Duration::from_millis(100));
                            }
                        }
                    }
                }
                listen_flag.store(false, Ordering::SeqCst);
            })?;

        Ok(Self {
            listening,
            last_error,
            connected_count,
            current_arm,
            client_senders,
            shutdown,
            handle: Mutex::new(Some(handle)),
        })
    }

    pub fn is_listening(&self) -> bool {
        self.listening.load(Ordering::SeqCst)
    }

    pub fn last_error(&self) -> Option<String> {
        self.last_error.lock().ok().and_then(|g| g.clone())
    }

    pub fn is_extension_connected(&self) -> bool {
        self.connected_count.load(Ordering::SeqCst) > 0
    }

    pub fn set_armed(&self, msg: BridgeOutboundMsg) {
        if let Ok(mut guard) = self.current_arm.lock() {
            *guard = Some(msg.clone());
        }
        self.broadcast(msg);
    }

    pub fn disarm(&self) {
        if let Ok(mut guard) = self.current_arm.lock() {
            *guard = None;
        }
        self.broadcast(BridgeOutboundMsg::DisarmSession);
    }

    fn broadcast(&self, msg: BridgeOutboundMsg) {
        if let Ok(mut guard) = self.client_senders.lock() {
            guard.retain(|tx| tx.send(msg.clone()).is_ok());
        }
    }

    pub fn shutdown(&self) {
        self.shutdown.store(true, Ordering::SeqCst);
        if let Ok(mut g) = self.handle.lock() {
            if let Some(h) = g.take() {
                let _ = h.join();
            }
        }
    }
}

impl Drop for WsBridgeHandle {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn verify_extension_origin(req: &Request, resp: Response) -> Result<Response, ErrorResponse> {
    let origin_ok = req
        .headers()
        .get("origin")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|s| s.starts_with("chrome-extension://"));
    if origin_ok {
        Ok(resp)
    } else {
        let mut err = ErrorResponse::new(Some("Forbidden origin".to_string()));
        *err.status_mut() = tungstenite::http::StatusCode::FORBIDDEN;
        Err(err)
    }
}

fn handle_client(
    stream: TcpStream,
    connected_count: Arc<AtomicUsize>,
    current_arm: Arc<Mutex<Option<BridgeOutboundMsg>>>,
    client_senders: Arc<Mutex<Vec<Sender<BridgeOutboundMsg>>>>,
    shutdown: Arc<AtomicBool>,
    inbound_tx: Sender<BridgeInboundEvent>,
) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_millis(30)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(250)));

    let Ok(mut ws) = accept_hdr(stream, verify_extension_origin) else {
        return;
    };

    let (out_tx, out_rx): (Sender<BridgeOutboundMsg>, Receiver<BridgeOutboundMsg>) = unbounded();
    if let Ok(mut g) = client_senders.lock() {
        g.push(out_tx.clone());
    }
    connected_count.fetch_add(1, Ordering::SeqCst);
    let _ = inbound_tx.send(BridgeInboundEvent::ExtensionConnected);

    // Immediately push current armed session if MeetMind already armed before extension reconnected
    if let Ok(g) = current_arm.lock() {
        if let Some(ref msg) = *g {
            let _ = out_tx.send(msg.clone());
        }
    }

    while !shutdown.load(Ordering::SeqCst) {
        while let Ok(cmd) = out_rx.try_recv() {
            if let Ok(txt) = serde_json::to_string(&cmd) {
                if ws.send(Message::Text(txt.into())).is_err() {
                    break;
                }
            }
        }

        match ws.read() {
            Ok(Message::Text(txt)) => {
                if let Ok(parsed) = serde_json::from_str::<RawInboundJson>(&txt) {
                    if parsed.msg_type == "meet_state" {
                        let _ = inbound_tx.send(BridgeInboundEvent::MeetState {
                            meeting_id: parsed.meeting_id,
                            state: parsed.state,
                            detail: parsed.detail,
                            participants: parsed.participants,
                            active_speaker: parsed.active_speaker,
                            participant_entries: parsed.participant_entries,
                            speaker_source: parsed.speaker_source,
                            local_mic_unmuted: parsed.local_mic_unmuted,
                            webrtc_track_ids: parsed.webrtc_track_ids,
                            webrtc_ssrcs: parsed.webrtc_ssrcs,
                        });
                    }
                }
            }
            Ok(Message::Binary(bin)) => {
                // Header: [u32 sample_rate LE][f32 rms LE][raw i16le PCM]
                if bin.len() > 8 && (bin.len() - 8) % 2 == 0 {
                    let sr = u32::from_le_bytes([bin[0], bin[1], bin[2], bin[3]]);
                    let rms = f32::from_le_bytes([bin[4], bin[5], bin[6], bin[7]]);
                    let pcm_i16le = bin[8..].to_vec();
                    let _ = inbound_tx.send(BridgeInboundEvent::PcmAudio {
                        sample_rate: sr,
                        rms,
                        pcm_i16le,
                    });
                }
            }
            Ok(Message::Ping(payload)) => {
                let _ = ws.send(Message::Pong(payload));
            }
            Ok(Message::Close(_)) => break,
            Ok(_) => {}
            Err(WsError::Io(ref e))
                if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(_) => break,
        }
    }

    if connected_count.fetch_sub(1, Ordering::SeqCst) <= 1 {
        let _ = inbound_tx.send(BridgeInboundEvent::ExtensionDisconnected);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tungstenite::client::IntoClientRequest;
    use tungstenite::connect;

    #[test]
    fn rejects_non_extension_origin_and_streams_pcm_from_extension() {
        let port = 47891;
        let (tx, rx) = unbounded();
        let bridge = WsBridgeHandle::start(port, tx).expect("start bridge");

        // Non-extension origin must be rejected
        let bad_req = format!("ws://127.0.0.1:{}", port)
            .into_client_request()
            .unwrap();
        assert!(connect(bad_req).is_err());

        // Extension origin succeeds and streams state + PCM audio frame
        let mut req = format!("ws://127.0.0.1:{}", port)
            .into_client_request()
            .unwrap();
        req.headers_mut().insert(
            "Origin",
            "chrome-extension://abcdefghijklmnop".parse().unwrap(),
        );
        let (mut client, _) = connect(req).expect("extension connect");

        bridge.set_armed(BridgeOutboundMsg::ArmSession {
            meeting_id: "m1".into(),
            target_meet_code: "abc-defg-hij".into(),
            auto_join: true,
            mute_mic: true,
            camera_off: true,
            self_name: Some("Alice".into()),
        });

        let arm_msg = client.read().expect("read arm");
        assert!(arm_msg.to_text().unwrap().contains("abc-defg-hij"));

        let mut frame = Vec::new();
        frame.extend_from_slice(&16000u32.to_le_bytes());
        frame.extend_from_slice(&0.25f32.to_le_bytes());
        frame.extend_from_slice(&[0u8; 320]); // 10ms @ 16kHz i16le
        client.send(Message::Binary(frame.into())).expect("send pcm");

        client
            .send(Message::Text(
                r#"{"type":"meet_state","meetingId":"m1","state":"joined","detail":"Joined call","participants":["Alice"]}"#.into(),
            ))
            .expect("send state");

        let mut got_pcm = false;
        let mut got_joined = false;
        for _ in 0..10 {
            if let Ok(ev) = rx.recv_timeout(Duration::from_millis(300)) {
                match ev {
                    BridgeInboundEvent::PcmAudio { sample_rate, pcm_i16le, .. } => {
                        assert_eq!(sample_rate, 16000);
                        assert_eq!(pcm_i16le.len(), 320);
                        got_pcm = true;
                    }
                    BridgeInboundEvent::MeetState { state, participants, .. } => {
                        assert_eq!(state, "joined");
                        assert_eq!(participants, vec!["Alice".to_string()]);
                        got_joined = true;
                    }
                    _ => {}
                }
            }
            if got_pcm && got_joined {
                break;
            }
        }
        assert!(got_pcm && got_joined);
        let _ = client.close(None);
        bridge.shutdown();
    }
}
