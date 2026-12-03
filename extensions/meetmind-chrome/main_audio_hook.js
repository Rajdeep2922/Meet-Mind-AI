(() => {
  if (window.__meetmindAudioHookInstalled) return;
  window.__meetmindAudioHookInstalled = true;

  const TARGET_SAMPLE_RATE = 16000;
  const USE_TRACK_PROCESSOR = typeof window.MediaStreamTrackProcessor === "function";

  let isArmed = false;
  let localMicUnmuted = false;
  let audioCtx = null;
  let mixGain = null;
  let processor = null;
  let silentSink = null;
  let mixerTimer = null;
  let receiverScanTimer = null;

  // id -> { track, isLocal, reader, sinkEl?, queue: number[], closed: boolean }
  const hookedTracks = new Map();
  const hookedMediaEls = new WeakSet();
  const activePeerConnections = new Set();
  const activeSenderTracks = new Set();
  let lastTrackIds = [];
  let lastActiveSsrcs = [];

  function resumeCtxIfNeeded() {
    if (audioCtx && audioCtx.state === "suspended") {
      audioCtx.resume().then(reportHookDiag).catch(() => {});
    }
  }

  ["pointerdown", "click", "keydown"].forEach((evName) => {
    window.addEventListener(evName, resumeCtxIfNeeded, { capture: true, passive: true });
  });

  function reportHookDiag() {
    let remoteCount = 0;
    let unmuted = 0;
    let localCount = 0;
    for (const entry of hookedTracks.values()) {
      const tr = entry.track;
      if (entry.isLocal) {
        if (tr && tr.readyState === "live") localCount += 1;
        continue;
      }
      remoteCount += 1;
      if (tr && !tr.muted && tr.readyState === "live") unmuted += 1;
    }
    const modeState = USE_TRACK_PROCESSOR
      ? `track-processor (S=${activeSenderTracks.size}, G=${localCount})`
      : audioCtx
        ? audioCtx.state
        : "uninitialized";
    window.postMessage(
      {
        source: "meetmind-audio-diag",
        hookedTrackCount: remoteCount,
        unmutedTrackCount: unmuted,
        localTrackCount: localCount,
        audioCtxState: modeState,
        webrtcTrackIds: lastTrackIds,
        webrtcSsrcs: lastActiveSsrcs,
      },
      "*"
    );
  }

  function pushDownsampledMono(mono, srcRate, queue) {
    if (!mono || mono.length === 0) return;
    if (srcRate === TARGET_SAMPLE_RATE) {
      for (let i = 0; i < mono.length; i++) queue.push(mono[i]);
    } else if (srcRate === 48000) {
      // Exact 3:1 boxcar decimation avoids aliasing for WebRTC 48 kHz Opus audio.
      const outLen = Math.floor(mono.length / 3);
      for (let i = 0; i < outLen; i++) {
        const j = i * 3;
        queue.push((mono[j] + mono[j + 1] + mono[j + 2]) / 3);
      }
    } else {
      const ratio = srcRate / TARGET_SAMPLE_RATE;
      const outLen = Math.max(1, Math.floor(mono.length / ratio));
      for (let i = 0; i < outLen; i++) {
        const pos = i * ratio;
        const idx = Math.floor(pos);
        const frac = pos - idx;
        const a = mono[idx] ?? 0;
        const b = mono[Math.min(idx + 1, mono.length - 1)] ?? a;
        queue.push(a + (b - a) * frac);
      }
    }
    if (queue.length > TARGET_SAMPLE_RATE / 2) {
      queue.splice(0, queue.length - TARGET_SAMPLE_RATE / 2);
    }
  }

  function emitPcmFrame(samples, sampleRate) {
    const len = samples.length;
    if (len === 0) return;
    const pcm = new Int16Array(len);
    let sumSq = 0;
    for (let i = 0; i < len; i++) {
      let s = samples[i];
      if (s > 1) s = 1;
      else if (s < -1) s = -1;
      sumSq += s * s;
      pcm[i] = s < 0 ? Math.round(s * 32768) : Math.round(s * 32767);
    }
    const rms = Math.sqrt(sumSq / len);
    const buf = pcm.buffer;
    window.postMessage(
      {
        source: "meetmind-audio",
        sampleRate,
        rms,
        pcmBuffer: buf,
      },
      "*",
      [buf]
    );
  }

  function flushTrackProcessorAudio() {
    if (!isArmed) {
      for (const entry of hookedTracks.values()) {
        if (entry.queue.length > 0) entry.queue.length = 0;
      }
      return;
    }

    const active = [];
    for (const entry of hookedTracks.values()) {
      if (entry.queue.length > 0) active.push(entry);
    }
    if (active.length === 0) return;

    const lengths = active.map((e) => e.queue.length);
    const maxLen = Math.max(...lengths);
    const minLen = Math.min(...lengths);
    // Keep closely synchronized active streams aligned to 10 ms boundaries without letting a paused track stall emission.
    const outLen =
      active.length === 1 || maxLen - minLen > 480
        ? Math.min(3200, maxLen)
        : Math.min(3200, minLen);
    if (outLen <= 0) return;

    const mixed = new Float32Array(outLen);
    for (const entry of active) {
      const take = Math.min(outLen, entry.queue.length);
      for (let i = 0; i < take; i++) {
        mixed[i] += entry.queue[i];
      }
      entry.queue.splice(0, take);
    }

    emitPcmFrame(mixed, TARGET_SAMPLE_RATE);
  }

  function ensureAudioPipeline() {
    if (USE_TRACK_PROCESSOR) {
      if (!mixerTimer) {
        mixerTimer = setInterval(flushTrackProcessorAudio, 100);
      }
      if (!receiverScanTimer) {
        receiverScanTimer = setInterval(() => {
          if (isArmed) {
            scanReceivers();
            reportHookDiag();
          }
        }, 1000);
      }
      reportHookDiag();
      return null;
    }

    if (audioCtx) {
      resumeCtxIfNeeded();
      return audioCtx;
    }
    const Ctx = window.AudioContext || window.webkitAudioContext;
    if (!Ctx) return null;

    try {
      audioCtx = new Ctx({ sampleRate: TARGET_SAMPLE_RATE });
    } catch (_) {
      audioCtx = new Ctx();
    }

    mixGain = audioCtx.createGain();
    mixGain.gain.value = 1.0;

    processor = audioCtx.createScriptProcessor(4096, 1, 1);
    silentSink = audioCtx.createGain();
    silentSink.gain.value = 0.0;

    processor.onaudioprocess = (ev) => {
      if (!isArmed) return;
      const input = ev.inputBuffer.getChannelData(0);
      if (!input || input.length === 0) return;
      emitPcmFrame(input, audioCtx.sampleRate);
    };

    mixGain.connect(processor);
    processor.connect(silentSink);
    silentSink.connect(audioCtx.destination);
    audioCtx.addEventListener("statechange", reportHookDiag);
    reportHookDiag();
    return audioCtx;
  }

  async function pumpTrackProcessor(entry) {
    let monoScratch = null;
    let ch1Scratch = null;
    try {
      while (!entry.closed) {
        const { value, done } = await entry.reader.read();
        if (done || !value) break;
        try {
          const allowLocal =
            localMicUnmuted ||
            (activeSenderTracks.has(entry.track.id) && entry.track.enabled);
          if (isArmed && (!entry.isLocal || allowLocal)) {
            const n = value.numberOfFrames || 0;
            if (n > 0) {
              if (!monoScratch || monoScratch.length < n) {
                monoScratch = new Float32Array(n);
              }
              const view0 = monoScratch.subarray(0, n);
              value.copyTo(view0, { planeIndex: 0, format: "f32-planar" });

              if ((value.numberOfChannels || 1) >= 2) {
                if (!ch1Scratch || ch1Scratch.length < n) {
                  ch1Scratch = new Float32Array(n);
                }
                const view1 = ch1Scratch.subarray(0, n);
                value.copyTo(view1, { planeIndex: 1, format: "f32-planar" });
                for (let i = 0; i < n; i++) {
                  view0[i] = (view0[i] + view1[i]) * 0.5;
                }
              }

              pushDownsampledMono(view0, value.sampleRate || 48000, entry.queue);
            }
          }
        } finally {
          value.close();
        }
      }
    } catch (_) {
    } finally {
      entry.closed = true;
      try {
        entry.reader?.cancel().catch(() => {});
      } catch (_) {}
    }
  }

  function attachAudioTrack(track, isLocal = false) {
    if (!track || track.kind !== "audio") return;
    if (hookedTracks.has(track.id)) return;

    if (USE_TRACK_PROCESSOR) {
      ensureAudioPipeline();
      try {
        let sinkEl = null;
        if (!isLocal) {
          // Chrome WebRTC only decodes remote jitter-buffer frames once a sink pulls the track;
          // muted=true bypasses Chrome autoplay gesture locks without playing sound twice.
          sinkEl = document.createElement("audio");
          sinkEl.__meetmindSink = true;
          sinkEl.muted = true;
          sinkEl.autoplay = true;
          sinkEl.playsInline = true;
          sinkEl.srcObject = new MediaStream([track]);
          sinkEl.play().catch(() => {});
        }

        const proc = new window.MediaStreamTrackProcessor({ track });
        const reader = proc.readable.getReader();
        const entry = { track, isLocal, reader, sinkEl, queue: [], closed: false };
        hookedTracks.set(track.id, entry);
        track.addEventListener("unmute", reportHookDiag);
        track.addEventListener("mute", reportHookDiag);
        reportHookDiag();
        track.addEventListener("ended", () => {
          entry.closed = true;
          try {
            entry.reader.cancel().catch(() => {});
          } catch (_) {}
          if (entry.sinkEl) {
            try {
              entry.sinkEl.pause();
              entry.sinkEl.srcObject = null;
            } catch (_) {}
          }
          hookedTracks.delete(track.id);
          reportHookDiag();
        });
        pumpTrackProcessor(entry);
      } catch (_) {}
      return;
    }

    if (isLocal) return;
    const ctx = ensureAudioPipeline();
    if (!ctx || !mixGain) return;
    try {
      const stream = new MediaStream([track]);
      const src = ctx.createMediaStreamSource(stream);
      src.connect(mixGain);
      hookedTracks.set(track.id, { track, isLocal: false, queue: [], closed: false });
      track.addEventListener("unmute", reportHookDiag);
      track.addEventListener("mute", reportHookDiag);
      reportHookDiag();
      track.addEventListener("ended", () => {
        try {
          src.disconnect();
        } catch (_) {}
        hookedTracks.delete(track.id);
        reportHookDiag();
      });
    } catch (_) {}
  }

  function scanStream(stream) {
    if (!stream || typeof stream.getAudioTracks !== "function") return;
    for (const tr of stream.getAudioTracks()) {
      attachRemoteAudioTrack(tr);
    }
    if (!stream.__meetmindListening) {
      stream.__meetmindListening = true;
      stream.addEventListener("addtrack", (ev) => {
        if (ev.track && ev.track.kind === "audio") {
          attachRemoteAudioTrack(ev.track);
        }
      });
    }
  }

  function scanMediaElement(el) {
    if (!el || el.__meetmindSink || !el.srcObject) return;
    scanStream(el.srcObject);
    hookedMediaEls.add(el);
  }

  function attachRemoteAudioTrack(track) {
    attachAudioTrack(track, false);
  }

  function scanReceivers() {
    activeSenderTracks.clear();
    const tIds = new Set();
    const ssrcs = new Set();
    for (const pc of activePeerConnections) {
      if (pc.connectionState === "closed") {
        activePeerConnections.delete(pc);
        continue;
      }
      try {
        for (const r of pc.getReceivers()) {
          if (r.track && r.track.kind === "audio") {
            tIds.add(r.track.id);
            if (typeof r.getSynchronizationSources === "function") {
              try {
                for (const src of r.getSynchronizationSources()) {
                  if (src && typeof src.source === "number") {
                    ssrcs.add(src.source);
                  }
                }
              } catch (_) {}
            }
            attachRemoteAudioTrack(r.track);
          }
        }
        for (const s of pc.getSenders()) {
          if (s.track && s.track.kind === "audio") {
            if (s.track.readyState === "live" && s.track.enabled) {
              activeSenderTracks.add(s.track.id);
            }
            attachAudioTrack(s.track, true);
          }
        }
      } catch (_) {}
    }
    lastTrackIds = Array.from(tIds).slice(0, 16);
    lastActiveSsrcs = Array.from(ssrcs).slice(0, 16);
  }

  // 1. Hook RTCPeerConnection remote tracks (recvonly / sendrecv audio)
  const OrigPC = window.RTCPeerConnection;
  if (OrigPC) {
    window.RTCPeerConnection = function (...args) {
      const pc = new OrigPC(...args);
      activePeerConnections.add(pc);
      pc.addEventListener("track", (ev) => {
        if (ev.track && ev.track.kind === "audio") {
          attachRemoteAudioTrack(ev.track);
        }
        if (ev.streams) {
          for (const st of ev.streams) {
            scanStream(st);
          }
        }
      });
      return pc;
    };
    window.RTCPeerConnection.prototype = OrigPC.prototype;
    Object.setPrototypeOf(window.RTCPeerConnection, OrigPC);
  }

  // 1b. Hook MediaDevices.prototype.getUserMedia so manual mic unmute is captured regardless of wrapper target
  const gumTarget =
    (window.MediaDevices && window.MediaDevices.prototype) ||
    navigator.mediaDevices;
  if (gumTarget && typeof gumTarget.getUserMedia === "function") {
    const origGUM = gumTarget.getUserMedia;
    gumTarget.getUserMedia = async function (constraints) {
      const stream = await origGUM.call(this, constraints);
      try {
        if (constraints && constraints.audio) {
          for (const tr of stream.getAudioTracks()) {
            attachAudioTrack(tr, true);
          }
        }
      } catch (_) {}
      return stream;
    };
  }

  // 2. Hook HTMLMediaElement.srcObject setter + play() so remote <audio> tags are always captured
  const srcObjDesc = Object.getOwnPropertyDescriptor(HTMLMediaElement.prototype, "srcObject");
  if (srcObjDesc && srcObjDesc.set) {
    Object.defineProperty(HTMLMediaElement.prototype, "srcObject", {
      configurable: true,
      enumerable: srcObjDesc.enumerable,
      get: srcObjDesc.get,
      set: function (val) {
        srcObjDesc.set.call(this, val);
        if (val) scanStream(val);
      },
    });
  }

  const origPlay = HTMLMediaElement.prototype.play;
  HTMLMediaElement.prototype.play = function (...args) {
    scanMediaElement(this);
    resumeCtxIfNeeded();
    return origPlay.apply(this, args);
  };

  window.addEventListener("message", (ev) => {
    if (ev.source !== window || !ev.data || ev.data.source !== "meetmind-ctrl") return;
    isArmed = Boolean(ev.data.armed);
    localMicUnmuted = Boolean(ev.data.localMicUnmuted);
    if (isArmed) {
      ensureAudioPipeline();
      scanReceivers();
      document.querySelectorAll("audio, video").forEach(scanMediaElement);
      reportHookDiag();
    }
  });
})();
