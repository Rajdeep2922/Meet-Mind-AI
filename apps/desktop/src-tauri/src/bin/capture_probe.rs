use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use meetmind_desktop_lib::audio::recovery::{inspect_meeting_audio, recover_unfinished_recordings};
use meetmind_desktop_lib::audio::session::{SessionManager, StartRecordingRequest};
use meetmind_desktop_lib::database::capture_repo::{NewAudioGapRecord, NewAudioTrackRecord, NewMeetingRecord};
use meetmind_desktop_lib::database::transcription_repo::NewTranscriptSegment;
use meetmind_desktop_lib::database::Database;
use meetmind_desktop_lib::intelligence::IntelligenceManager;
use meetmind_desktop_lib::storage::StoragePaths;
use meetmind_desktop_lib::transcription::language::TrackLanguageTracker;
use meetmind_desktop_lib::transcription::models::{
    resolve_silero_vad_path, resolve_whisper_model_path, resolve_whisper_server_exe,
};
use meetmind_desktop_lib::transcription::resampler::{read_wav_as_mono_f32, Mono16kResampler};
use meetmind_desktop_lib::transcription::vad::{segment_vad_probabilities, SileroVad, VadConfig, VAD_FRAME_SAMPLES};
use meetmind_desktop_lib::transcription::whisper_sidecar::WhisperSidecar;
use meetmind_desktop_lib::transcription::TranscriptionManager;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 3 {
        eprintln!("Usage: capture_probe <data_dir> <system_only|mic_only|both|pause_resume|crash_hold|recover|live|crash_hold_live|transcribe_recover|eval_wav> [arg3] [arg4] [arg5]");
        std::process::exit(2);
    }

    let data_dir = PathBuf::from(&args[1]);
    let action = args[2].as_str();

    if action == "eval_wav" {
        run_eval_wav(&args);
        return;
    }

    if action == "intel_eval" {
        run_intel_eval(&args);
        return;
    }

    let secs: u64 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(4);

    let storage = StoragePaths::initialize(data_dir).expect("init storage");
    let db = Arc::new(Database::open_at(&storage.db_path).expect("open db"));

    if action == "recover" || action == "transcribe_recover" {
        let rep = recover_unfinished_recordings(&db, &storage.recordings_dir).expect("recover");
        println!("RECOVERY_REPORT={}", serde_json::to_string(&rep).unwrap());
        let tm = TranscriptionManager::new(db.clone(), storage.clone());
        let settings = db.get_settings().expect("settings");
        let meetings = db.list_meetings(None).expect("list");
        for m in meetings {
            if action == "transcribe_recover" && m.status == "interrupted_recoverable" {
                let tr_snap = tm
                    .transcribe_recorded_meeting(&m.id, &settings, false, None)
                    .expect("transcribe recovered");
                println!("RECOVER_TRANSCRIBE_SNAP={}", serde_json::to_string(&tr_snap).unwrap());
            }
            let detail = db.get_meeting_detail(&m.id).expect("detail");
            let insp = inspect_meeting_audio(&db, &m.id).expect("inspect");
            println!("MEETING_DETAIL={}", serde_json::to_string(&detail).unwrap());
            println!("AUDIO_INSPECTION={}", serde_json::to_string(&insp).unwrap());
        }
        return;
    }

    let mgr = SessionManager::new(db.clone(), storage.clone());
    let enable_live = action == "live" || action == "crash_hold_live";
    let tm = if enable_live {
        let mut settings = db.get_settings().expect("settings");
        settings.live_transcription_enabled = true;
        if let Some(model_arg) = args.get(4) {
            if !model_arg.trim().is_empty() {
                settings.live_whisper_model = model_arg.clone();
            }
        }
        db.save_settings(&settings).expect("save settings");
        Some(TranscriptionManager::new(db.clone(), storage.clone()))
    } else {
        None
    };

    let mode = match action {
        "system_only" => "system_only",
        "mic_only" => "mic_only",
        _ => "both",
    };

    let t0 = Instant::now();
    let snap = mgr
        .start_recording_with_transcription(
            StartRecordingRequest {
                title: format!("Probe {}", action),
                platform_hint: Some("Probe".to_string()),
                capture_mode: mode.to_string(),
                output_device_id: None,
                input_device_id: None,
                consent_acknowledged: true,
                report_language: Some("en".to_string()),
            },
            None,
            tm.as_ref(),
        )
        .expect("start_recording");

    let meeting_id = snap.meeting_id.clone().expect("meeting_id");
    println!("STARTED_MEETING={}", meeting_id);

    if action == "pause_resume" {
        std::thread::sleep(Duration::from_secs(2));
        let paused = mgr.pause_recording().expect("pause");
        println!("PAUSED_ELAPSED_MS={}", paused.elapsed_ms);
        std::thread::sleep(Duration::from_secs(2));
        let resumed = mgr.resume_recording().expect("resume");
        println!("RESUMED_ELAPSED_MS={}", resumed.elapsed_ms);
        std::thread::sleep(Duration::from_secs(2));
    } else if action == "crash_hold" || action == "crash_hold_live" {
        // Hold open until external TerminateProcess kills us mid-write!
        loop {
            std::thread::sleep(Duration::from_millis(500));
            let s = mgr.snapshot().expect("snap");
            let tr_segs = tm.as_ref().map(|t| t.snapshot().emitted_segments).unwrap_or(0);
            println!(
                "TICK elapsed_ms={} a_frames={} b_frames={} tr_segments={}",
                s.elapsed_ms, s.track_a.total_frames, s.track_b.total_frames, tr_segs
            );
        }
    } else if action == "live" {
        let end_deadline = Instant::now() + Duration::from_secs(secs);
        while Instant::now() < end_deadline {
            std::thread::sleep(Duration::from_secs(5));
            let s = mgr.snapshot().expect("snap");
            let t = tm.as_ref().map(|m| m.snapshot()).unwrap_or_default();
            println!(
                "SOAK_TICK elapsed_ms={} a_over={} b_over={} a_drop={} b_drop={} tr_state={} chunks={} segs={} def={} q={}",
                s.elapsed_ms,
                s.track_a.buffer_overruns,
                s.track_b.buffer_overruns,
                s.track_a.dropped_packets,
                s.track_b.dropped_packets,
                t.state,
                t.processed_chunks,
                t.emitted_segments,
                t.deferred_chunks,
                t.queued_windows
            );
        }
    } else {
        std::thread::sleep(Duration::from_secs(secs));
    }

    let live_snap = mgr.snapshot().expect("live snapshot");
    println!("LIVE_SNAPSHOT={}", serde_json::to_string(&live_snap).unwrap());

    let stopped = mgr.stop_recording(None).expect("stop");
    if let Some(ref tr_mgr) = tm {
        let tr_final = tr_mgr.stop_and_drain();
        println!("TRANSCRIPTION_SNAPSHOT={}", serde_json::to_string(&tr_final).unwrap());
    }
    println!("STOPPED_ELAPSED_MS={} WALL_MS={}", stopped.elapsed_ms, t0.elapsed().as_millis());

    let detail = db.get_meeting_detail(&meeting_id).expect("detail");
    let insp = inspect_meeting_audio(&db, &meeting_id).expect("inspect");
    println!("MEETING_DETAIL={}", serde_json::to_string(&detail).unwrap());
    println!("AUDIO_INSPECTION={}", serde_json::to_string(&insp).unwrap());
}

fn run_eval_wav(args: &[String]) {
    let storage = StoragePaths::initialize(PathBuf::from(&args[1])).expect("storage");
    let wav_path = PathBuf::from(&args[3]);
    let model_id = args.get(4).map(String::as_str).unwrap_or("ggml-base-q5_1");
    let lang_hint = args.get(5).map(String::as_str).unwrap_or("auto");

    let server_exe = resolve_whisper_server_exe(&storage).expect("whisper-server");
    let vad_path = resolve_silero_vad_path(&storage).expect("silero_vad");
    let model_path = resolve_whisper_model_path(&storage, model_id).expect("whisper model");

    let t_load = Instant::now();
    let mut vad = SileroVad::from_file(&vad_path).expect("load vad");
    let mut sidecar = WhisperSidecar::start(server_exe, model_path, 6).expect("start whisper");
    let load_ms = t_load.elapsed().as_millis();

    let decoded = read_wav_as_mono_f32(&wav_path).expect("read wav");
    let audio_dur_ms = (decoded.mono_samples.len() as f64 * 1000.0) / decoded.sample_rate as f64;
    let mut resampler = Mono16kResampler::new(decoded.sample_rate).expect("resampler");
    let mono_16k = resampler.resample_mono(&decoded.mono_samples).expect("resample");

    let probs = vad.score_samples_16k(&mono_16k).expect("vad probs");
    let spans = segment_vad_probabilities(
        &probs,
        mono_16k.len(),
        VAD_FRAME_SAMPLES,
        16_000,
        &VadConfig::default(),
    );

    let mut tracker = TrackLanguageTracker::default();
    let mut total_inf_ms: i64 = 0;
    let mut out_segments = Vec::new();
    let mode = if lang_hint == "auto" { "auto" } else { "manual" };
    let prefs = if lang_hint == "auto" {
        vec!["en".into(), "hi".into(), "bn".into()]
    } else {
        vec![lang_hint.to_string()]
    };

    for span in &spans {
        let slice = &mono_16k[span.start_sample..span.end_sample];
        let win_dur_ms = ((slice.len() as i64) * 1000) / 16_000;
        let res = sidecar.infer_samples_16k(slice, lang_hint).expect("infer");
        total_inf_ms += res.inference_ms;
        let dec = tracker.resolve(
            mode,
            &prefs,
            res.detected_language.as_deref(),
            res.detected_language_probability,
            &res.language_probabilities,
            win_dur_ms,
            &res.full_text,
            res.segments.first().and_then(|s| s.no_speech_prob).map(|v| v as f32),
            0.50,
        );
        out_segments.push(serde_json::json!({
            "startMs": (span.start_sample as i64 * 1000) / 16_000,
            "endMs": (span.end_sample as i64 * 1000) / 16_000,
            "inferenceMs": res.inference_ms,
            "vadMean": span.mean_prob,
            "detectedLanguage": dec.detected_language,
            "langConfidence": dec.language_confidence,
            "rawTopLang": dec.raw_top_language,
            "text": res.full_text.trim(),
        }));
    }

    sidecar.stop();
    println!(
        "EVAL_RESULT={}",
        serde_json::to_string(&serde_json::json!({
            "model": model_id,
            "langHint": lang_hint,
            "loadMs": load_ms,
            "audioDurationMs": audio_dur_ms.round(),
            "vadSpans": spans.len(),
            "totalInferenceMs": total_inf_ms,
            "rtf": if audio_dur_ms > 0.0 { total_inf_ms as f64 / audio_dur_ms } else { 0.0 },
            "segments": out_segments,
        }))
        .unwrap()
    );
}

#[derive(serde::Deserialize)]
struct IntelFixtureSeg {
    id: String,
    start_ms: i64,
    end_ms: i64,
    track_role: String,
    lang: Option<String>,
    text: String,
}

#[derive(serde::Deserialize)]
struct IntelFixture {
    title: String,
    report_language: String,
    #[serde(default)]
    has_missing_gap: bool,
    segments: Vec<IntelFixtureSeg>,
}

fn run_intel_eval(args: &[String]) {
    let storage = StoragePaths::initialize(PathBuf::from(&args[1])).expect("storage");
    let db = Arc::new(Database::open_at(&storage.db_path).expect("db"));
    let fixture_path = PathBuf::from(&args[3]);
    let model_id = args.get(4).cloned().unwrap_or_else(|| "qwen2.5-1.5b-instruct-q4_k_m".into());
    let backend = args.get(5).cloned().unwrap_or_else(|| "cpu".into());

    let raw = std::fs::read_to_string(&fixture_path).expect("read fixture");
    let fix: IntelFixture = serde_json::from_str(&raw).expect("parse fixture");

    let mid = format!("m-eval-{}", uuid::Uuid::new_v4());
    db.create_recording_meeting(&NewMeetingRecord {
        id: &mid,
        title: &fix.title,
        platform_hint: Some("Probe"),
        started_at: "2026-11-30T12:00:00Z",
        qpc_origin: 0,
        qpc_frequency: 10_000_000,
        report_language: Some(&fix.report_language),
        consent_acknowledged: true,
    })
    .expect("meeting");
    db.update_meeting_status(&mid, "completed", Some("2026-11-30T12:15:00Z"), Some(900_000), None)
        .expect("complete meeting");

    let tr = db
        .ensure_live_transcript(&uuid::Uuid::new_v4().to_string(), &mid, "ggml-tiny-q5_1", "auto", &["en".into(), "hi".into(), "bn".into()])
        .expect("tr");

    for s in &fix.segments {
        db.insert_transcript_segment(
            &NewTranscriptSegment {
                id: &s.id,
                transcript_id: &tr.id,
                meeting_id: &mid,
                track_id: None,
                chunk_id: None,
                speaker_id: None,
                speaker_name: None,
                diarization_cluster: None,
                speaker_confidence: "unknown",
                speaker_attribution_source: None,
                speaker_evidence_json: None,
                is_overlapping_speech: false,
                start_offset_ms: s.start_ms,
                end_offset_ms: s.end_ms,
                text: &s.text,
                raw_text: None,
                detected_language: s.lang.as_deref(),
                language_confidence: Some(0.90),
                confidence: Some(0.90),
                is_gap_interrupted: false,
                vad_probability: Some(0.90),
                inference_ms: Some(150),
            },
            Some(&s.track_role),
        )
        .expect("seg");
    }

    if fix.has_missing_gap {
        let tid = format!("t-gap-{}", uuid::Uuid::new_v4());
        db.insert_audio_track(&NewAudioTrackRecord {
            id: &tid,
            meeting_id: &mid,
            track_role: "system_loopback",
            device_id: "spk",
            device_name: "Speakers",
            sample_rate: 48_000,
            channels: 2,
            sample_format: "f32le",
            file_path: "track_a",
            started_offset_ms: 0,
        })
        .expect("track");
        db.insert_audio_gap(&NewAudioGapRecord {
            id: &uuid::Uuid::new_v4().to_string(),
            meeting_id: &mid,
            track_id: &tid,
            track_role: "system_loopback",
            gap_category: "missing_audio",
            reason: "buffer_overrun",
            qpc_ticks: 100_000_000,
            start_offset_ms: 15_000,
            end_offset_ms: 18_500,
            starting_frame_pos: 720_000,
            missing_frames: 168_000,
            missing_duration_ms: 3_500,
            sample_rate: 48_000,
        })
        .expect("gap");
    }

    let mut settings = db.get_settings().expect("settings");
    settings.llm_model = model_id.clone();
    settings.llm_backend = backend.clone();
    if backend == "vulkan" || backend == "cuda" {
        settings.llm_gpu_layers = 99;
    } else {
        settings.llm_gpu_layers = 0;
    }
    db.save_settings(&settings).expect("save settings");

    let intel = IntelligenceManager::new(db.clone(), storage);
    let t0 = Instant::now();
    let pending = intel
        .start_analysis(mid.clone(), Some(model_id), Some(fix.report_language), &settings, None, None)
        .expect("start_analysis");

    loop {
        std::thread::sleep(Duration::from_millis(200));
        let st = intel.status();
        if !st.active && st.report_id.as_deref() == Some(pending.id.as_str()) {
            let bundle = intel.get_bundle(&mid, None).expect("bundle");
            println!(
                "INTEL_EVAL_RESULT={}",
                serde_json::to_string(&serde_json::json!({
                    "wallMs": t0.elapsed().as_millis(),
                    "jobStatus": st,
                    "bundle": bundle,
                }))
                .unwrap()
            );
            break;
        }
    }
}
