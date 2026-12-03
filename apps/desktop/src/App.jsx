import { useCallback, useEffect, useState } from "react";
import { Sidebar } from "./components/Sidebar";
import { DashboardPage } from "./pages/DashboardPage";
import { MeetAttendeePage } from "./pages/MeetAttendeePage";
import { NewMeetingPage } from "./pages/NewMeetingPage";
import { HistoryPage } from "./pages/HistoryPage";
import { ReadinessPage } from "./pages/ReadinessPage";
import { SettingsPage } from "./pages/SettingsPage";
import { tauriApi } from "./services/tauriApi";

const PAGE_SHORTCUTS = {
  1: "dashboard",
  2: "attendee",
  3: "new-meeting",
  4: "history",
  5: "readiness",
  6: "settings",
};

export function App() {
  const [activePage, setActivePage] = useState("dashboard");
  const [overview, setOverview] = useState(null);
  const [settings, setSettings] = useState(null);
  const [hardware, setHardware] = useState(null);
  const [devices, setDevices] = useState(null);
  const [meetings, setMeetings] = useState([]);
  const [selectedMeetingId, setSelectedMeetingId] = useState(null);
  const [recording, setRecording] = useState(null);
  const [chromeEnv, setChromeEnv] = useState(null);
  const [attendee, setAttendee] = useState(null);
  const [transcriptionReadiness, setTranscriptionReadiness] = useState(null);
  const [transcriptionStatus, setTranscriptionStatus] = useState(null);
  const [intelligenceReadiness, setIntelligenceReadiness] = useState(null);
  const [intelligenceStatus, setIntelligenceStatus] = useState(null);
  const [llmDownloadProgress, setLlmDownloadProgress] = useState(null);
  const [liveSegments, setLiveSegments] = useState([]);
  const [startupRecovery, setStartupRecovery] = useState(null);
  const [loading, setLoading] = useState(true);
  const [refreshing, setRefreshing] = useState(false);
  const [saving, setSaving] = useState(false);
  const [errorBanner, setErrorBanner] = useState("");

  const loadAll = useCallback(async (isInitial = false) => {
    if (isInitial) {
      setLoading(true);
    } else {
      setRefreshing(true);
    }
    setErrorBanner("");
    try {
      const [ov, cfg, hw, devs, mtgs, rec, recov, trReady, trStat, intReady, intStat, chrEnv, attStat] =
        await Promise.all([
          tauriApi.getAppOverview(),
          tauriApi.getSettings(),
          tauriApi.getHardwareProfile(),
          tauriApi.listAudioDevices(),
          tauriApi.listMeetings(""),
          tauriApi.getRecordingStatus(),
          tauriApi.getStartupRecoveryReport(),
          tauriApi.getTranscriptionReadiness(),
          tauriApi.getTranscriptionStatus(),
          tauriApi.getIntelligenceReadiness(),
          tauriApi.getIntelligenceStatus(),
          tauriApi.getChromeAttendeeEnvironment(),
          tauriApi.getAttendeeStatus(),
        ]);
      setOverview(ov);
      setSettings(cfg);
      setHardware(hw);
      setDevices(devs);
      setMeetings(mtgs);
      setRecording(rec);
      setStartupRecovery(recov);
      setTranscriptionReadiness(trReady);
      setTranscriptionStatus(trStat);
      setIntelligenceReadiness(intReady);
      setIntelligenceStatus(intStat);
      setChromeEnv(chrEnv);
      setAttendee(attStat);
      if (rec?.active && rec?.meetingId) {
        const existingSegs = await tauriApi.listMeetingSegments(rec.meetingId);
        setLiveSegments(existingSegs || []);
      } else if (attStat?.active && attStat?.meetingId) {
        const existingSegs = await tauriApi.listMeetingSegments(attStat.meetingId);
        setLiveSegments(existingSegs || []);
      }
    } catch (err) {
      setErrorBanner(
        `${err.code || "ERROR"}: ${err.message || "Unable to communicate with MeetMind backend."}`
      );
    } finally {
      setLoading(false);
      setRefreshing(false);
    }
  }, []);

  useEffect(() => {
    loadAll(true);
  }, [loadAll]);

  useEffect(() => {
    let unlistenRec = null;
    let unlistenSeg = null;
    let unlistenTrStatus = null;
    let unlistenIntel = null;
    let unlistenDl = null;
    let unlistenAtt = null;

    tauriApi
      .onRecordingStatus((snap) => {
        setRecording(snap);
      })
      .then((fn) => {
        unlistenRec = fn;
      })
      .catch(() => {});

    tauriApi
      .onTranscriptionSegment((seg) => {
        setLiveSegments((prev) => {
          if (prev.some((item) => item.id === seg.id)) return prev;
          return [...prev, seg];
        });
      })
      .then((fn) => {
        unlistenSeg = fn;
      })
      .catch(() => {});

    tauriApi
      .onTranscriptionStatus((stat) => {
        setTranscriptionStatus(stat);
      })
      .then((fn) => {
        unlistenTrStatus = fn;
      })
      .catch(() => {});

    tauriApi
      .onIntelligenceStatus((stat) => {
        setIntelligenceStatus(stat);
      })
      .then((fn) => {
        unlistenIntel = fn;
      })
      .catch(() => {});

    tauriApi
      .onLlmDownloadProgress((prog) => {
        setLlmDownloadProgress(prog);
      })
      .then((fn) => {
        unlistenDl = fn;
      })
      .catch(() => {});

    tauriApi
      .onAttendeeStatus((snap) => {
        setAttendee(snap);
      })
      .then((fn) => {
        unlistenAtt = fn;
      })
      .catch(() => {});

    return () => {
      if (typeof unlistenRec === "function") unlistenRec();
      if (typeof unlistenSeg === "function") unlistenSeg();
      if (typeof unlistenTrStatus === "function") unlistenTrStatus();
      if (typeof unlistenIntel === "function") unlistenIntel();
      if (typeof unlistenDl === "function") unlistenDl();
      if (typeof unlistenAtt === "function") unlistenAtt();
    };
  }, []);

  useEffect(() => {
    const onKeyDown = (event) => {
      if (event.altKey && PAGE_SHORTCUTS[event.key]) {
        event.preventDefault();
        setActivePage(PAGE_SHORTCUTS[event.key]);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, []);

  const handleRefreshDevices = async () => {
    try {
      const devs = await tauriApi.listAudioDevices();
      setDevices(devs);
    } catch (err) {
      setErrorBanner(`${err.code || "ERROR"}: ${err.message}`);
    }
  };

  const handleRefreshReadiness = async () => {
    const [trReady, intReady] = await Promise.all([
      tauriApi.getTranscriptionReadiness(),
      tauriApi.getIntelligenceReadiness(),
    ]);
    setTranscriptionReadiness(trReady);
    setIntelligenceReadiness(intReady);
    return trReady;
  };

  const handleDownloadLlm = async (assetId) => {
    setLlmDownloadProgress({
      assetId,
      status: "downloading",
      bytesDownloaded: 0,
      totalBytes: null,
      percent: 0,
    });
    try {
      await tauriApi.downloadLlmModel(assetId);
      const [intReady, ov] = await Promise.all([
        tauriApi.getIntelligenceReadiness(),
        tauriApi.getAppOverview(),
      ]);
      setIntelligenceReadiness(intReady);
      setOverview(ov);
    } catch (err) {
      setLlmDownloadProgress((prev) => ({
        ...(prev || { assetId }),
        status: "failed",
        message: err.message || "Download failed.",
      }));
      throw err;
    }
  };

  const handleCancelLlmDownload = async (assetId) => {
    await tauriApi.cancelLlmDownload(assetId);
  };

  const handleDownloadModel = async (assetId) => {
    await tauriApi.downloadTranscriptionModel(assetId);
    const [trReady, ov] = await Promise.all([
      tauriApi.getTranscriptionReadiness(),
      tauriApi.getAppOverview(),
    ]);
    setTranscriptionReadiness(trReady);
    setOverview(ov);
    return trReady;
  };

  const handleSaveSettings = async (nextSettings) => {
    setSaving(true);
    try {
      const saved = await tauriApi.saveSettings(nextSettings);
      setSettings(saved);
      const [ov, trReady, intReady] = await Promise.all([
        tauriApi.getAppOverview(),
        tauriApi.getTranscriptionReadiness(),
        tauriApi.getIntelligenceReadiness(),
      ]);
      setOverview(ov);
      setTranscriptionReadiness(trReady);
      setIntelligenceReadiness(intReady);
      return saved;
    } finally {
      setSaving(false);
    }
  };

  const handleResetSettings = async () => {
    setSaving(true);
    try {
      const reset = await tauriApi.resetSettings();
      setSettings(reset);
      return reset;
    } finally {
      setSaving(false);
    }
  };

  const handleSearchMeetings = async (search) => {
    try {
      const rows = await tauriApi.listMeetings(search);
      setMeetings(rows);
    } catch (err) {
      setErrorBanner(`${err.code || "ERROR"}: ${err.message}`);
    }
  };

  const handleStartRecording = async (req) => {
    setLiveSegments([]);
    const snap = await tauriApi.startRecording(req);
    setRecording(snap);
    const [mtgs, ov, trStat] = await Promise.all([
      tauriApi.listMeetings(""),
      tauriApi.getAppOverview(),
      tauriApi.getTranscriptionStatus(),
    ]);
    setMeetings(mtgs);
    setOverview(ov);
    setTranscriptionStatus(trStat);
    return snap;
  };

  const handlePauseRecording = async () => {
    const snap = await tauriApi.pauseRecording();
    setRecording(snap);
    return snap;
  };

  const handleResumeRecording = async () => {
    const snap = await tauriApi.resumeRecording();
    setRecording(snap);
    return snap;
  };

  const handleStopRecording = async () => {
    const snap = await tauriApi.stopRecording();
    setRecording(snap);
    const [mtgs, ov] = await Promise.all([
      tauriApi.listMeetings(""),
      tauriApi.getAppOverview(),
    ]);
    setMeetings(mtgs);
    setOverview(ov);
    return snap;
  };

  const handleDeleteMeeting = async (meetingId) => {
    await tauriApi.deleteMeeting(meetingId);
    const [mtgs, ov] = await Promise.all([
      tauriApi.listMeetings(""),
      tauriApi.getAppOverview(),
    ]);
    setMeetings(mtgs);
    setOverview(ov);
  };

  const handleOpenMeetingInHistory = (meetingId) => {
    setSelectedMeetingId(meetingId);
    setActivePage("history");
  };

  const handleJoinMeet = async (req) => {
    setLiveSegments([]);
    const snap = await tauriApi.joinGoogleMeet(req);
    setAttendee(snap);
    const mtgs = await tauriApi.listMeetings("");
    setMeetings(mtgs);
    return snap;
  };

  const handleLeaveMeet = async () => {
    const snap = await tauriApi.leaveGoogleMeet();
    setAttendee(snap);
    const [mtgs, ov] = await Promise.all([
      tauriApi.listMeetings(""),
      tauriApi.getAppOverview(),
    ]);
    setMeetings(mtgs);
    setOverview(ov);
    return snap;
  };

  const handleRefreshChrome = async () => {
    const [env, st] = await Promise.all([
      tauriApi.getChromeAttendeeEnvironment(),
      tauriApi.getAttendeeStatus(),
    ]);
    setChromeEnv(env);
    setAttendee(st);
  };

  const handleRefreshLiveSegments = async (meetingId) => {
    if (!meetingId) return;
    try {
      const detail = await tauriApi.getMeetingDetail(meetingId);
      if (detail?.segments) {
        setLiveSegments(detail.segments);
      }
    } catch {
      // ignore transient reload errors while recording
    }
  };

  return (
    <div className="app-shell">
      <Sidebar
        activePage={activePage}
        onNavigate={setActivePage}
        overview={overview}
        hardware={hardware}
        recording={recording}
        attendee={attendee}
      />

      <main className="main-content">
        {errorBanner && (
          <div className="notice-box notice-error compact" role="alert">
            {errorBanner}
          </div>
        )}

        {loading ? (
          <div className="card">Initializing MeetMind AI local environment...</div>
        ) : (
          <>
            {activePage === "dashboard" && (
              <DashboardPage
                overview={overview}
                settings={settings}
                hardware={hardware}
                devices={devices}
                meetings={meetings}
                recording={recording}
                startupRecovery={startupRecovery}
                transcriptionReadiness={transcriptionReadiness}
                intelligenceReadiness={intelligenceReadiness}
                onNavigate={setActivePage}
                onOpenMeetingInHistory={handleOpenMeetingInHistory}
                onRefreshAll={() => loadAll(false)}
                refreshing={refreshing}
              />
            )}

            {activePage === "attendee" && (
              <MeetAttendeePage
                chromeEnv={chromeEnv}
                attendee={attendee}
                settings={settings}
                transcriptionReadiness={transcriptionReadiness}
                transcriptionStatus={transcriptionStatus}
                liveSegments={liveSegments}
                onJoinMeet={handleJoinMeet}
                onLeaveMeet={handleLeaveMeet}
                onRefreshChrome={handleRefreshChrome}
                onOpenMeetingInHistory={handleOpenMeetingInHistory}
                onRefreshLiveSegments={handleRefreshLiveSegments}
              />
            )}

            {activePage === "new-meeting" && (
              <NewMeetingPage
                settings={settings}
                devices={devices}
                recording={recording}
                transcriptionReadiness={transcriptionReadiness}
                transcriptionStatus={transcriptionStatus}
                liveSegments={liveSegments}
                onStartRecording={handleStartRecording}
                onPauseRecording={handlePauseRecording}
                onResumeRecording={handleResumeRecording}
                onStopRecording={handleStopRecording}
                onRefreshDevices={handleRefreshDevices}
                onOpenMeetingInHistory={handleOpenMeetingInHistory}
                onNavigate={setActivePage}
              />
            )}

            {activePage === "history" && (
              <HistoryPage
                meetings={meetings}
                selectedMeetingId={selectedMeetingId}
                settings={settings}
                intelligenceReadiness={intelligenceReadiness}
                intelligenceStatus={intelligenceStatus}
                onSelectMeeting={setSelectedMeetingId}
                onSearchMeetings={handleSearchMeetings}
                onDeleteMeeting={handleDeleteMeeting}
                onNavigate={setActivePage}
              />
            )}

            {activePage === "readiness" && (
              <ReadinessPage
                hardware={hardware}
                devices={devices}
                overview={overview}
                transcriptionReadiness={transcriptionReadiness}
                intelligenceReadiness={intelligenceReadiness}
                transcriptionStatus={transcriptionStatus}
                intelligenceStatus={intelligenceStatus}
                onDownloadModel={handleDownloadModel}
                onRefreshAll={() => loadAll(false)}
                refreshing={refreshing}
              />
            )}

            {activePage === "settings" && (
              <SettingsPage
                settings={settings}
                devices={devices}
                overview={overview}
                transcriptionReadiness={transcriptionReadiness}
                intelligenceReadiness={intelligenceReadiness}
                llmDownloadProgress={llmDownloadProgress}
                onDownloadModel={handleDownloadModel}
                onDownloadLlm={handleDownloadLlm}
                onCancelLlmDownload={handleCancelLlmDownload}
                onRefreshReadiness={handleRefreshReadiness}
                onSaveSettings={handleSaveSettings}
                onResetSettings={handleResetSettings}
                saving={saving}
              />
            )}
          </>
        )}
      </main>
    </div>
  );
}

export default App;
