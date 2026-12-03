-- Migration 0010: Default live turbo + 750ms VAD silence + mandatory English transcript translation setting

INSERT INTO settings (key, value_json, updated_at)
VALUES ('translate_to_english', 'true', strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
ON CONFLICT(key) DO NOTHING;

UPDATE settings
SET value_json = '750',
    updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
WHERE key = 'vad_min_silence_ms' AND CAST(value_json AS INTEGER) < 700;

UPDATE settings
SET value_json = '"ggml-large-v3-turbo-q5_0"',
    updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
WHERE key = 'live_whisper_model'
  AND value_json IN ('"ggml-tiny-q5_1"', '"ggml-small-q5_1"');
