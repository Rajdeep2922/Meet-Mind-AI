const WS_URL = "ws://127.0.0.1:47821";
let ws = null;
let wsConnected = false;
let armedSession = null;
const tabPorts = new Set();

function broadcastToTabs(msg) {
  for (const p of tabPorts) {
    try {
      p.postMessage(msg);
    } catch (_) {
      tabPorts.delete(p);
    }
  }
}

function sendJson(obj) {
  if (ws && ws.readyState === WebSocket.OPEN) {
    ws.send(JSON.stringify(obj));
  }
}

function base64ToUint8(b64) {
  const bin = atob(b64);
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) {
    out[i] = bin.charCodeAt(i);
  }
  return out;
}

function connectBridge() {
  if (ws && (ws.readyState === WebSocket.OPEN || ws.readyState === WebSocket.CONNECTING)) {
    return;
  }
  try {
    ws = new WebSocket(WS_URL);
    ws.binaryType = "arraybuffer";

    ws.onopen = () => {
      wsConnected = true;
      sendJson({ type: "extension_hello", version: "0.1.0" });
    };

    ws.onmessage = (ev) => {
      if (typeof ev.data !== "string") return;
      try {
        const msg = JSON.parse(ev.data);
        if (msg.type === "arm_session") {
          armedSession = msg;
          chrome.storage.session?.set({ armedSession });
          broadcastToTabs(msg);
        } else if (msg.type === "disarm_session") {
          armedSession = null;
          chrome.storage.session?.remove(["armedSession"]);
          broadcastToTabs(msg);
        }
      } catch (_) {}
    };

    ws.onclose = () => {
      wsConnected = false;
      ws = null;
    };

    ws.onerror = () => {
      wsConnected = false;
    };
  } catch (_) {
    wsConnected = false;
    ws = null;
  }
}

chrome.runtime.onConnect.addListener((port) => {
  if (port.name !== "meetmind-tab") return;
  tabPorts.add(port);
  connectBridge();

  if (armedSession) {
    try {
      port.postMessage(armedSession);
    } catch (_) {}
  }

  port.onMessage.addListener((msg) => {
    if (!msg) return;
    if (msg.type === "pcm_audio") {
      if (!ws || ws.readyState !== WebSocket.OPEN) return;
      const pcmBytes = base64ToUint8(msg.pcmB64);
      // Binary frame format: [u32 sampleRate LE][f32 rms LE][raw i16le PCM bytes]
      const packet = new ArrayBuffer(8 + pcmBytes.byteLength);
      const view = new DataView(packet);
      view.setUint32(0, msg.sampleRate || 16000, true);
      view.setFloat32(4, msg.rms || 0, true);
      new Uint8Array(packet, 8).set(pcmBytes);
      ws.send(packet);
    } else if (msg.type === "meet_state") {
      sendJson(msg);
    }
  });

  port.onDisconnect.addListener(() => {
    tabPorts.delete(port);
  });
});

chrome.runtime.onMessage.addListener((msg, _sender, sendResponse) => {
  if (msg && msg.type === "get_bridge_status") {
    connectBridge();
    sendResponse({
      wsConnected,
      armedSession,
      activeMeetTabs: tabPorts.size,
    });
    return true;
  }
});

// Keep loopback WS alive cleanly while MeetMind Desktop is open, and wake MV3 SW via alarms
connectBridge();
chrome.alarms?.create("meetmind-keepalive", { periodInMinutes: 0.5 });
chrome.alarms?.onAlarm.addListener((alarm) => {
  if (alarm.name === "meetmind-keepalive") {
    connectBridge();
    if (ws && ws.readyState === WebSocket.OPEN) {
      sendJson({ type: "ping" });
    }
  }
});
chrome.runtime.onStartup?.addListener(() => connectBridge());
chrome.runtime.onInstalled?.addListener(() => connectBridge());

setInterval(() => {
  if (!ws || ws.readyState === WebSocket.CLOSED) {
    connectBridge();
  } else if (ws.readyState === WebSocket.OPEN) {
    sendJson({ type: "ping" });
  }
}, 15000);
