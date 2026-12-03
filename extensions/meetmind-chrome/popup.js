chrome.runtime.sendMessage({ type: "get_bridge_status" }, (res) => {
  const wsEl = document.getElementById("ws-status");
  const sesEl = document.getElementById("session-info");
  if (!res) {
    wsEl.textContent = "Extension idle";
    wsEl.className = "row warn";
    return;
  }
  if (res.wsConnected) {
    wsEl.textContent = "Connected to MeetMind Desktop";
    wsEl.className = "row ok";
  } else {
    wsEl.textContent = "Waiting for MeetMind Desktop (127.0.0.1:47821)";
    wsEl.className = "row warn";
  }
  if (res.armedSession) {
    sesEl.textContent = `Armed for Meet: ${res.armedSession.targetMeetCode} (${res.activeMeetTabs} tab)`;
  } else {
    sesEl.textContent = `No armed Meet session (${res.activeMeetTabs} Meet tab open).`;
  }
});
