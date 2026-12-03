(() => {
  const port = chrome.runtime.connect({ name: "meetmind-tab" });

  let armedSession = null; // { meetingId, targetMeetCode, autoJoin, muteMic, cameraOff, selfName }
  let joinAttempted = false;
  let captionsAttempted = false;
  let lastState = "";
  let lastParticipantsKey = "";
  let hookDiag = {
    hookedTrackCount: 0,
    unmutedTrackCount: 0,
    localTrackCount: 0,
    audioCtxState: "uninitialized",
    webrtcTrackIds: [],
    webrtcSsrcs: [],
  };
  // Per-participant speaking pulse score updated by DOM mutations inside participant tiles
  const speakerPulse = new Map(); // participantKey -> score
  let lastStickySpeaker = null;
  let lastStickySpeakerAt = 0;
  let lastCaptionKey = "";
  let lastCaptionSpeaker = null;
  let lastCaptionAt = 0;
  let lastRosterSyncAt = 0;
  const cachedParticipants = new Map(); // normalizedKey -> { pid, name, isSelf, isMuted, isSpeaking, lastSeenAt }

  function parseRgbComponents(colorStr) {
    if (!colorStr || !colorStr.includes("rgb")) return null;
    const m = colorStr.match(/rgba?\(\s*(\d+)\s*,\s*(\d+)\s*,\s*(\d+)(?:\s*,\s*([\d.]+))?/i);
    if (!m) return null;
    const a = m[4] !== undefined ? parseFloat(m[4]) : 1;
    if (a <= 0.05) return null;
    return [parseInt(m[1], 10), parseInt(m[2], 10), parseInt(m[3], 10)];
  }

  function isMeetActiveBlue(rgb) {
    return Boolean(rgb && rgb[2] >= 150 && rgb[2] >= rgb[0] + 45);
  }

  function hasBlueSpeakingRing(tile) {
    if (!tile) return false;
    const candidates = [tile, ...Array.from(tile.children)];
    for (const el of candidates) {
      try {
        const cs = getComputedStyle(el);
        const bc = parseRgbComponents(cs.borderTopColor) || parseRgbComponents(cs.borderColor);
        const oc = parseRgbComponents(cs.outlineColor);
        const sc = parseRgbComponents(cs.boxShadow);
        if (
          (cs.borderTopWidth !== "0px" && isMeetActiveBlue(bc)) ||
          (cs.outlineStyle !== "none" && cs.outlineWidth !== "0px" && isMeetActiveBlue(oc)) ||
          isMeetActiveBlue(sc)
        ) {
          return true;
        }
      } catch (_) {}
    }
    return false;
  }

  function hasRunningEqualizerAnimation(tile) {
    if (!tile || typeof tile.getAnimations !== "function") return false;
    try {
      const els = tile.querySelectorAll("div, span, svg");
      for (const el of els) {
        if (typeof el.getAnimations !== "function") continue;
        const anims = el.getAnimations();
        if (!anims || anims.length === 0) continue;
        if (anims.some((a) => a.playState === "running")) {
          const r = el.getBoundingClientRect();
          if (r.width > 0 && r.width <= 56 && r.height > 0 && r.height <= 56) {
            return true;
          }
        }
      }
    } catch (_) {}
    return false;
  }

  function ensureCaptionsEnabled() {
    if (captionsAttempted) return;
    const alreadyOn = document.querySelector(
      'button[aria-label*="Turn off captions" i], button[aria-label*="Hide captions" i]'
    );
    if (alreadyOn) {
      captionsAttempted = true;
      return;
    }
    const ccBtn = document.querySelector(
      'button[aria-label*="Turn on captions" i], button[aria-label*="Show captions" i]'
    );
    if (ccBtn && !ccBtn.disabled) {
      captionsAttempted = true;
      setTimeout(() => {
        const fresh = document.querySelector(
          'button[aria-label*="Turn on captions" i], button[aria-label*="Show captions" i]'
        );
        if (fresh && !fresh.disabled) fresh.click();
      }, 1200);
    }
  }

  function detectCaptionSpeaker(knownNames, selfName) {
    const capRegion = document.querySelector(
      '[role="region"][aria-label*="caption" i], [aria-live][aria-label*="caption" i]'
    );
    if (!capRegion) return null;

    const nameMap = new Map();
    for (const n of knownNames) {
      nameMap.set(n.toLowerCase(), n);
    }
    if (selfName) nameMap.set("you", selfName);

    // Walk elements bottom-up to find the latest speaker badge inside Google Meet's live captions region
    const nodes = Array.from(capRegion.querySelectorAll("span, div"));
    let latestSpeaker = null;
    for (let i = nodes.length - 1; i >= 0; i--) {
      const txt = (nodes[i].innerText || "").replace(/\s*\(you\)\s*$/i, "").trim();
      if (!txt || txt.length > 64 || txt.includes("\n")) continue;
      const mapped = nameMap.get(txt.toLowerCase());
      if (mapped) {
        latestSpeaker = mapped;
        break;
      }
    }
    if (!latestSpeaker) return null;

    const tailText = (capRegion.innerText || "").trim().slice(-80);
    const key = `${latestSpeaker}::${tailText}`;
    const now = Date.now();
    if (key !== lastCaptionKey) {
      lastCaptionKey = key;
      lastCaptionSpeaker = latestSpeaker;
      lastCaptionAt = now;
    }
    return now - lastCaptionAt < 2600 ? lastCaptionSpeaker : null;
  }

  function installSpeakerObserver() {
    if (window.__meetmindSpeakerObserver || !document.body) return;
    const obs = new MutationObserver((mutations) => {
      if (!matchesArmedSession()) return;
      for (const m of mutations) {
        const target = m.target instanceof Element ? m.target : null;
        if (!target) continue;
        const tag = target.tagName;
        if (tag === "VIDEO" || tag === "CANVAS" || tag === "IMG") continue;
        if (target.closest('[role="tooltip"], [role="menu"]')) continue;
        const tile = target.closest(
          '[data-participant-id], [data-requested-participant-id], [role="listitem"]'
        );
        if (!tile) continue;
        const pid =
          tile.getAttribute("data-participant-id") ||
          tile.getAttribute("data-requested-participant-id") ||
          extractListItemKey(tile);
        if (!pid) continue;
        // Skip muted tiles
        if (isTileMuted(tile)) {
          speakerPulse.set(pid, 0);
          continue;
        }
        // Score equalizer / speaking ring / DOM animation updates inside active tiles or People roster rows
        const rect = target.getBoundingClientRect();
        const isSmallAudioWidget = rect.width > 0 && rect.width <= 64 && rect.height > 0 && rect.height <= 64;
        const isTileRing = target === tile || target.parentElement === tile;
        if (isSmallAudioWidget || isTileRing || m.type === "childList") {
          const prev = speakerPulse.get(pid) || 0;
          speakerPulse.set(pid, Math.min(20, prev + (isSmallAudioWidget ? 1.8 : 0.9)));
        }
      }
    });
    obs.observe(document.body, {
      subtree: true,
      childList: true,
      attributes: true,
      attributeFilter: ["class", "style", "data-speaking", "data-is-muted", "aria-label"],
    });
    window.__meetmindSpeakerObserver = obs;
  }

  function extractListItemKey(node) {
    if (!node) return "";
    const txt = (node.innerText || "").trim().split("\n")[0].trim().toLowerCase();
    return txt && txt.length >= 2 && txt.length <= 64 ? `item:${txt}` : "";
  }

  function isTileMuted(node) {
    if (!node) return false;
    if (
      node.querySelector(
        '[data-is-muted="true"], [aria-label*="microphone is off" i], [aria-label*="microphone is muted" i], [aria-label*="mic is off" i], [aria-label*="is muted" i], [aria-label*="unmute" i], [data-tooltip*="muted" i], [data-icon="mic_off"]'
      )
    ) {
      return true;
    }
    const selfAria = (node.getAttribute("aria-label") || "").toLowerCase();
    if (selfAria.includes("is muted") || selfAria.includes("mic is off") || selfAria.includes("microphone is off")) {
      return true;
    }
    return Array.from(node.querySelectorAll("span, i")).some((el) => {
      const txt = (el.innerText || "").trim().toLowerCase();
      return txt === "mic_off" || txt === "volume_off";
    });
  }

  function getMeetCodeFromLocation() {
    const m = location.pathname.match(/^\/([a-z]{3}-[a-z]{4}-[a-z]{3})(?:\/|$)/i);
    return m ? m[1].toLowerCase() : null;
  }

  function matchesArmedSession() {
    if (!armedSession) return false;
    const code = getMeetCodeFromLocation();
    if (!code) return false;
    const target = String(armedSession.targetMeetCode || "").toLowerCase();
    return target === "*" || code === target;
  }

  function findMicButton() {
    const buttons = Array.from(document.querySelectorAll("button, [role='button']"));
    // Prioritize exact Meet primary microphone toggle over settings/device dropdown buttons
    const primary = buttons.find((b) => {
      const l = ((b.getAttribute("aria-label") || "") + " " + (b.getAttribute("data-tooltip") || "")).toLowerCase();
      if (l.includes("settings") || l.includes("device") || l.includes("troubleshoot") || l.includes("options") || l.includes("menu")) {
        return false;
      }
      return l.includes("turn on microphone") || l.includes("turn off microphone");
    });
    if (primary) return primary;

    return buttons.find((b) => {
      const l = ((b.getAttribute("aria-label") || "") + " " + (b.getAttribute("data-tooltip") || "")).toLowerCase();
      if (!l.includes("microphone") && !l.includes("mic")) return false;
      if (l.includes("settings") || l.includes("device") || l.includes("troubleshoot") || l.includes("options") || l.includes("menu")) {
        return false;
      }
      return (
        b.hasAttribute("data-is-muted") ||
        l.includes("turn off") ||
        l.includes("turn on") ||
        l.includes("unmute")
      );
    });
  }

  function isLocalMicUnmuted() {
    const micBtn = findMicButton();
    return micBtn ? !isButtonMuted(micBtn) : false;
  }

  function syncAudioHookArming(localMicUnmuted = false) {
    const active = matchesArmedSession();
    window.postMessage({ source: "meetmind-ctrl", armed: active, localMicUnmuted }, "*");
  }

  function bytesToBase64(uint8) {
    let bin = "";
    const chunk = 0x8000;
    for (let i = 0; i < uint8.length; i += chunk) {
      bin += String.fromCharCode.apply(null, uint8.subarray(i, i + chunk));
    }
    return btoa(bin);
  }

  window.addEventListener("message", (ev) => {
    if (ev.source !== window || !ev.data) return;
    if (ev.data.source === "meetmind-audio-diag") {
      hookDiag = {
        hookedTrackCount: ev.data.hookedTrackCount || 0,
        unmutedTrackCount: ev.data.unmutedTrackCount || 0,
        localTrackCount: ev.data.localTrackCount || 0,
        audioCtxState: ev.data.audioCtxState || "unknown",
        webrtcTrackIds: Array.isArray(ev.data.webrtcTrackIds) ? ev.data.webrtcTrackIds : [],
        webrtcSsrcs: Array.isArray(ev.data.webrtcSsrcs) ? ev.data.webrtcSsrcs : [],
      };
      return;
    }
    if (ev.data.source !== "meetmind-audio") return;
    if (!matchesArmedSession()) return;
    const { sampleRate, rms, pcmBuffer } = ev.data;
    if (!(pcmBuffer instanceof ArrayBuffer)) return;
    try {
      port.postMessage({
        type: "pcm_audio",
        meetingId: armedSession.meetingId,
        sampleRate,
        rms,
        pcmB64: bytesToBase64(new Uint8Array(pcmBuffer)),
      });
    } catch (_) {}
  });

  function isButtonMuted(btn) {
    if (!btn) return false;
    const label = ((btn.getAttribute("aria-label") || "") + " " + (btn.getAttribute("data-tooltip") || "")).toLowerCase();
    // Explicit human-facing action labels are the ground truth in Meet
    if (label.includes("turn on microphone") || label.includes("turn on mic") || label.includes("unmute")) {
      return true;
    }
    if (label.includes("turn off microphone") || label.includes("turn off mic")) {
      return false;
    }
    const isMutedAttr = btn.getAttribute("data-is-muted");
    if (isMutedAttr === "true") return true;
    if (isMutedAttr === "false") return false;
    const pressed = btn.getAttribute("aria-pressed");
    if (pressed === "true") return true;
    return label.includes("turn on");
  }

  function enforcePrejoinMuteAndCam() {
    if (!armedSession) return;
    const buttons = Array.from(document.querySelectorAll("button, [role='button']"));
    if (armedSession.muteMic !== false) {
      const micBtn = findMicButton();
      if (micBtn && !isButtonMuted(micBtn)) {
        micBtn.click();
      }
    }
    if (armedSession.cameraOff !== false) {
      const camBtn = buttons.find((b) => {
        const l = (b.getAttribute("aria-label") || "").toLowerCase();
        return l.includes("camera") && (l.includes("turn off") || l.includes("turn on"));
      });
      if (camBtn && !isButtonMuted(camBtn)) {
        camBtn.click();
      }
    }
  }

  function findJoinButton() {
    const candidates = Array.from(document.querySelectorAll("button, [role='button']"));
    return candidates.find((b) => {
      if (b.disabled) return false;
      const txt = (b.innerText || b.textContent || "").trim().toLowerCase();
      return (
        txt === "join now" ||
        txt === "ask to join" ||
        txt === "switch here" ||
        txt === "join anyway" ||
        (txt.length < 28 && (txt.includes("join now") || txt.includes("ask to join")))
      );
    });
  }

  function isValidParticipantLabel(raw) {
    if (!raw) return "";
    const ignoredUiTokens = new Set([
      "frame_person",
      "frame_personreframe",
      "reframe",
      "mic_off",
      "mic",
      "videocam_off",
      "videocam",
      "more_vert",
      "push_pin",
      "keep",
      "visual_effects",
      "backgrounds",
      "domain",
      "devices",
      "closed_caption",
      "present_to_all",
      "you",
      "meeting host",
      "host",
      "in call",
      "contributors",
      "people",
      "chat",
    ]);
    const clean = String(raw).trim().split("\n")[0].trim();
    const lower = clean.toLowerCase();
    if (!clean || clean.length < 2 || clean.length > 64) return "";
    if (ignoredUiTokens.has(lower)) return "";
    if (lower.startsWith("frame_person") || lower.includes("_off") || lower.includes("might still see")) return "";
    if (/^\d+$/.test(clean) || clean.includes("_")) return "";
    return clean;
  }

  function extractNameFromAriaLabel(label) {
    if (!label) return "";
    const patterns = [
      /(?:more actions for|more options for|pin|unpin|mute|unmute|remove|spotlight)\s+(.+?)(?:\s+to your main screen|\s+for everyone|'s microphone.*)?$/i,
      /^(.+?)'s\s+microphone\s+is\s+(?:muted|off|on)/i,
    ];
    for (const re of patterns) {
      const m = label.trim().match(re);
      if (m && m[1]) {
        const clean = isValidParticipantLabel(m[1]);
        if (clean) return clean;
      }
    }
    return "";
  }

  function getRosterButtonAndCount() {
    const btns = Array.from(document.querySelectorAll("button, [role='button']"));
    for (const b of btns) {
      const label = ((b.getAttribute("aria-label") || "") + " " + (b.getAttribute("data-tooltip") || "")).trim();
      const lower = label.toLowerCase();
      if (lower.includes("show everyone") || lower.startsWith("people")) {
        let count = 0;
        const m = (label + " " + (b.innerText || "")).match(/\b(\d{1,3})\b/);
        if (m) count = parseInt(m[1], 10);
        return { btn: b, expectedCount: count };
      }
    }
    return { btn: null, expectedCount: 0 };
  }

  function maybeSyncPeopleRoster(visibleRemoteCount) {
    const now = Date.now();
    if (now - lastRosterSyncAt < 10000) return;
    const { btn, expectedCount } = getRosterButtonAndCount();
    if (!btn) return;
    const panelOpen =
      btn.getAttribute("aria-pressed") === "true" ||
      Boolean(document.querySelector('[aria-label*="Participants" i] [role="listitem"], [aria-label*="People" i] [role="list"] [role="listitem"]'));
    if (!panelOpen && (expectedCount > visibleRemoteCount + 1 || (visibleRemoteCount === 0 && expectedCount >= 2))) {
      lastRosterSyncAt = now;
      try {
        btn.click();
        setTimeout(() => {
          try {
            collectParticipantMeta(isLocalMicUnmuted());
            const freshBtn = getRosterButtonAndCount().btn;
            if (freshBtn && freshBtn.getAttribute("aria-pressed") === "true") {
              freshBtn.click();
            }
          } catch (_) {}
        }, 500);
      } catch (_) {}
    }
  }

  function collectParticipantMeta(localMicOpen) {
    const nodeList = Array.from(
      document.querySelectorAll(
        '[data-participant-id], [data-requested-participant-id], [role="list"] [role="listitem"]'
      )
    );
    const entries = [];
    const byKey = new Map();
    let domSelfName = null;

    const addEntry = (pid, name, isSelf, isMuted, isSpeaking, pulse) => {
      const norm = (pid || name.toLowerCase()).trim();
      const existing = byKey.get(norm);
      if (existing) {
        if (!existing.pid && pid) existing.pid = pid;
        if (isSelf) existing.isSelf = true;
        if (!isMuted) existing.isMuted = false;
        if (isSpeaking) existing.isSpeaking = true;
        existing.pulse = Math.max(existing.pulse, pulse);
        return;
      }
      const item = { pid: pid || name.toLowerCase(), name, isSelf, isMuted, isSpeaking, pulse };
      byKey.set(norm, item);
      entries.push(item);
    };

    for (const node of nodeList) {
      const pid =
        node.getAttribute("data-participant-id") ||
        node.getAttribute("data-requested-participant-id") ||
        extractListItemKey(node);
      const selfEl =
        (node.hasAttribute("data-self-name") ? node : null) ||
        node.querySelector("[data-self-name]");
      const labelTexts = Array.from(
        node.querySelectorAll("span, div[dir='auto'], [role='heading']")
      )
        .filter((sp) => {
          const cls = (sp.className || "").toLowerCase();
          return !cls.includes("material") && !cls.includes("icon") && !cls.includes("google-symbols");
        })
        .map((sp) => isValidParticipantLabel(sp.innerText || sp.textContent || ""))
        .filter(Boolean);

      let clean = "";
      if (selfEl) {
        clean = isValidParticipantLabel(selfEl.getAttribute("data-self-name") || selfEl.innerText || labelTexts[0] || "");
      }
      if (!clean && labelTexts.length > 0) {
        clean = labelTexts[0];
      }
      if (!clean) {
        const ariaEls = [node, ...Array.from(node.querySelectorAll("[aria-label]"))];
        for (const el of ariaEls) {
          clean = extractNameFromAriaLabel(el.getAttribute("aria-label") || "");
          if (clean) break;
        }
      }

      const nodeAllText = (node.innerText || "").toLowerCase();
      const rawTextLower = ((selfEl?.innerText || labelTexts[0] || "") + "").trim().toLowerCase();
      const hasSelfVisualControls =
        Boolean(
          node.querySelector(
            '[aria-label*="visual effects" i], [aria-label*="backgrounds" i], [data-tooltip*="visual effects" i], [data-tooltip*="backgrounds" i]'
          )
        ) ||
        nodeAllText.includes("visual_effects") ||
        nodeAllText.includes("backgrounds");
      const hasYouTag =
        rawTextLower === "you" ||
        rawTextLower.endsWith("(you)") ||
        /\(\s*you\s*\)/i.test(nodeAllText) ||
        Boolean(node.querySelector('[aria-label*="(you)" i]'));
      const isSelf =
        Boolean(selfEl) ||
        hasSelfVisualControls ||
        hasYouTag ||
        Boolean(domSelfName && clean && clean.toLowerCase() === domSelfName.toLowerCase());
      if (!clean) continue;
      if (isSelf) domSelfName = clean;

      const isMuted = isTileMuted(node);
      const isExplicitSpeaking =
        Boolean(
          node.querySelector(
            '[data-speaking="true"], [aria-label*="is talking" i], [aria-label*="speaking" i]'
          )
        ) ||
        (!isMuted && (hasBlueSpeakingRing(node) || hasRunningEqualizerAnimation(node)));
      const pulseKey = pid || clean.toLowerCase();
      const rawPulse = speakerPulse.get(pulseKey) || 0;
      speakerPulse.set(pulseKey, isMuted ? 0 : rawPulse * 0.65);
      addEntry(pid, clean, isSelf, isMuted, isExplicitSpeaking, isMuted ? 0 : rawPulse);
    }

    // Reconcile self flag cleanly across duplicates (e.g. grid tile + People roster item)
    if (domSelfName) {
      for (const e of entries) {
        if (e.name.toLowerCase() === domSelfName.toLowerCase()) {
          e.isSelf = true;
        }
      }
    }

    // Fallback: scan global tile/toolbar ARIA buttons (`Pin <Name>`, `More actions for <Name>`)
    if (entries.filter((e) => !e.isSelf).length === 0) {
      document.querySelectorAll("button[aria-label], [role='button'][aria-label]").forEach((el) => {
        const clean = extractNameFromAriaLabel(el.getAttribute("aria-label") || "");
        if (clean && (!domSelfName || clean.toLowerCase() !== domSelfName.toLowerCase())) {
          addEntry("", clean, false, false, false, 0);
        }
      });
    }

    // Merge with recently verified People drawer roster so off-screen speakers remain known
    const nowMs = Date.now();
    const { expectedCount } = getRosterButtonAndCount();
    const visibleRemoteCount = entries.filter((e) => !e.isSelf).length;
    maybeSyncPeopleRoster(visibleRemoteCount);

    for (const e of entries) {
      cachedParticipants.set(e.name.toLowerCase(), { ...e, lastSeenAt: nowMs });
    }
    if (expectedCount > visibleRemoteCount + 1) {
      for (const [k, cached] of cachedParticipants.entries()) {
        if (!byKey.has(cached.pid) && !entries.some((e) => e.name.toLowerCase() === k) && nowMs - cached.lastSeenAt < 120000) {
          addEntry(cached.pid, cached.name, cached.isSelf, true, false, 0);
        }
      }
    }

    const remotes = entries.filter((e) => !e.isSelf);
    const participants = entries.slice(0, 30).map((e) => e.name);
    const resolvedSelfName = domSelfName || null;

    let activeSpeaker = detectCaptionSpeaker(participants, resolvedSelfName);
    let speakerSource = activeSpeaker ? "captions" : "none";

    if (!activeSpeaker) {
      const speakingTile =
        remotes.find((e) => e.isSpeaking) ||
        (localMicOpen ? entries.find((e) => e.isSpeaking) : null);
      if (speakingTile) {
        activeSpeaker = speakingTile.name;
        speakerSource = "tile_ring";
      }
    }

    if (!activeSpeaker) {
      const candidates = entries
        .filter((e) => !e.isMuted && (localMicOpen || !e.isSelf))
        .sort((a, b) => b.pulse - a.pulse);
      if (candidates.length >= 1) {
        const top = candidates[0];
        const runner = candidates[1];
        if (top.pulse >= 1.5 && (!runner || top.pulse >= runner.pulse * 1.35 + 0.5)) {
          activeSpeaker = top.name;
          speakerSource = "pulse";
        }
      }
    }

    if (!activeSpeaker && !localMicOpen) {
      const unmutedRemotes = remotes.filter((e) => !e.isMuted);
      if (unmutedRemotes.length === 1) {
        activeSpeaker = unmutedRemotes[0].name;
        speakerSource = "single_unmuted";
      } else if (remotes.length === 1 && entries.length <= 2) {
        activeSpeaker = remotes[0].name;
        speakerSource = "one_on_one";
      }
    }

    const now = Date.now();
    if (activeSpeaker) {
      lastStickySpeaker = activeSpeaker;
      lastStickySpeakerAt = now;
    } else if (lastStickySpeaker && now - lastStickySpeakerAt < 1800 && participants.includes(lastStickySpeaker)) {
      activeSpeaker = lastStickySpeaker;
      speakerSource = "sticky";
    } else {
      lastStickySpeaker = null;
    }

    const participantEntries = entries.slice(0, 30).map((e) => ({
      key: e.pid || e.name.toLowerCase(),
      name: e.name,
      isSelf: Boolean(e.isSelf),
      isMuted: Boolean(e.isMuted),
      isSpeaking: Boolean(e.isSpeaking),
    }));

    return { participants, participantEntries, activeSpeaker, speakerSource };
  }

  function inspectCallState() {
    const bodyText = (document.body?.innerText || "").toLowerCase();

    const leaveBtn = document.querySelector('button[aria-label*="Leave call" i], [data-tooltip*="Leave call" i]');
    if (leaveBtn) {
      const micOpen = isLocalMicUnmuted();
      return {
        state: "joined",
        localMicUnmuted: micOpen,
        detail: `In active Google Meet call · Capturing live meeting audio (${micOpen ? "mic unmuted" : "mic muted"}).`,
      };
    }

    if (
      bodyText.includes("asking to be let in") ||
      bodyText.includes("you'll join the call when someone lets you in") ||
      bodyText.includes("waiting for the host")
    ) {
      return { state: "waiting_for_admission", detail: "Waiting for host admission in lobby." };
    }

    if (
      bodyText.includes("you can't join this video call") ||
      bodyText.includes("someone in the call denied your request") ||
      bodyText.includes("asking to join was denied") ||
      bodyText.includes("your request to join was denied") ||
      bodyText.includes("this meeting is full")
    ) {
      return { state: "rejected", detail: "Meeting host or policy denied join request." };
    }

    if (
      bodyText.includes("you left the meeting") ||
      bodyText.includes("the call ended") ||
      bodyText.includes("return to home screen") ||
      bodyText.includes("removed from the meeting")
    ) {
      return { state: "disconnected", detail: "Call ended or attendee disconnected." };
    }

    const joinBtn = findJoinButton();
    if (joinBtn) {
      return { state: "prejoin", detail: `Ready on prejoin screen (${joinBtn.innerText.trim()}).` };
    }

    return { state: "loading", detail: "Loading Google Meet page..." };
  }

  function tick() {
    if (!matchesArmedSession()) return;
    installSpeakerObserver();
    const { state, detail, localMicUnmuted = false } = inspectCallState();
    syncAudioHookArming(state === "joined" && localMicUnmuted);

    if (state === "joined") {
      ensureCaptionsEnabled();
    }

    if (state === "prejoin") {
      enforcePrejoinMuteAndCam();
      if (armedSession.autoJoin !== false && !joinAttempted) {
        const joinBtn = findJoinButton();
        if (joinBtn) {
          joinAttempted = true;
          setTimeout(() => {
            enforcePrejoinMuteAndCam();
            const fresh = findJoinButton();
            if (fresh) fresh.click();
          }, 900);
        }
      }
    }

    const { participants, participantEntries, activeSpeaker, speakerSource } =
      state === "joined"
        ? collectParticipantMeta(localMicUnmuted)
        : { participants: [], participantEntries: [], activeSpeaker: null, speakerSource: "none" };
    const effectiveDetail =
      state === "joined" && activeSpeaker
        ? `${detail} · Speaking: ${activeSpeaker} (${speakerSource})`
        : detail;
    const trackKey = (hookDiag.webrtcTrackIds || []).join(",");
    const ssrcKey = (hookDiag.webrtcSsrcs || []).join(",");
    const pKey = `${participants.join("|")}::${activeSpeaker || ""}::${speakerSource}::${hookDiag.hookedTrackCount}::${hookDiag.unmutedTrackCount || 0}::${hookDiag.localTrackCount || 0}::${localMicUnmuted}::${hookDiag.audioCtxState}::${trackKey}::${ssrcKey}`;
    if (state !== lastState || pKey !== lastParticipantsKey) {
      lastState = state;
      lastParticipantsKey = pKey;
      try {
        port.postMessage({
          type: "meet_state",
          meetingId: armedSession.meetingId,
          meetCode: getMeetCodeFromLocation(),
          state,
          detail: effectiveDetail,
          participants,
          participantEntries,
          activeSpeaker,
          speakerSource,
          localMicUnmuted,
          webrtcTrackIds: hookDiag.webrtcTrackIds || [],
          webrtcSsrcs: hookDiag.webrtcSsrcs || [],
        });
      } catch (_) {}
    }
  }

  port.onMessage.addListener((msg) => {
    if (!msg) return;
    if (msg.type === "arm_session") {
      const sameMeeting = armedSession && armedSession.meetingId === msg.meetingId;
      armedSession = msg;
      if (!sameMeeting) {
        joinAttempted = false;
        captionsAttempted = false;
        lastState = "";
        lastParticipantsKey = "";
      }
      syncAudioHookArming();
      tick();
    } else if (msg.type === "disarm_session") {
      armedSession = null;
      joinAttempted = false;
      captionsAttempted = false;
      syncAudioHookArming();
    }
  });

  chrome.storage.session?.get(["armedSession"], (res) => {
    if (res && res.armedSession) {
      armedSession = res.armedSession;
      syncAudioHookArming();
      tick();
    }
  });

  setInterval(tick, 300);
  window.addEventListener("beforeunload", () => {
    if (matchesArmedSession() && lastState === "joined") {
      try {
        port.postMessage({
          type: "meet_state",
          meetingId: armedSession.meetingId,
          meetCode: getMeetCodeFromLocation(),
          state: "disconnected",
          detail: "Google Meet tab closed or navigated away.",
          participants: [],
        });
      } catch (_) {}
    }
  });
})();
