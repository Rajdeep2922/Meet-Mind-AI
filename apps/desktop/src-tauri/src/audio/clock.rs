/// Shared monotonic session clock using Windows QueryPerformanceCounter (QPC)
/// and WASAPI 100-nanosecond timestamps, plus hardware clock drift tracking.

#[derive(Debug, Clone, Copy)]
pub struct SessionClock {
    pub qpc_origin: i64,
    pub qpc_frequency: i64,
}

impl SessionClock {
    pub fn now_qpc_ticks() -> i64 {
        #[cfg(windows)]
        {
            use windows::Win32::System::Performance::QueryPerformanceCounter;
            let mut counter: i64 = 0;
            unsafe {
                let _ = QueryPerformanceCounter(&mut counter);
            }
            counter
        }
        #[cfg(not(windows))]
        {
            0
        }
    }

    pub fn qpc_frequency() -> i64 {
        #[cfg(windows)]
        {
            use windows::Win32::System::Performance::QueryPerformanceFrequency;
            let mut freq: i64 = 1;
            unsafe {
                let _ = QueryPerformanceFrequency(&mut freq);
            }
            freq.max(1)
        }
        #[cfg(not(windows))]
        {
            10_000_000
        }
    }

    pub fn start_now() -> Self {
        Self {
            qpc_origin: Self::now_qpc_ticks(),
            qpc_frequency: Self::qpc_frequency(),
        }
    }

    pub fn from_parts(qpc_origin: i64, qpc_frequency: i64) -> Self {
        Self {
            qpc_origin,
            qpc_frequency: qpc_frequency.max(1),
        }
    }

    /// Convert raw QueryPerformanceCounter ticks to offset in milliseconds since session start.
    pub fn offset_ms_from_qpc(&self, qpc_ticks: i64) -> i64 {
        let delta = qpc_ticks.saturating_sub(self.qpc_origin) as i128;
        ((delta * 1_000) / (self.qpc_frequency as i128)) as i64
    }

    /// Convert WASAPI `pu64QPCPosition` (which is in 100-nanosecond units) to offset_ms.
    /// Note: Windows `IAudioCaptureClient::GetBuffer` defines `pu64QPCPosition` as
    /// `(QPC * 10_000_000) / QPCFrequency`.
    pub fn offset_ms_from_wasapi_100ns(&self, qpc_100ns: u64) -> i64 {
        let origin_100ns =
            ((self.qpc_origin as i128) * 10_000_000) / (self.qpc_frequency as i128);
        let delta_100ns = (qpc_100ns as i128) - origin_100ns;
        (delta_100ns / 10_000) as i64
    }

    /// Convert WASAPI 100ns position back to approximate raw QPC ticks.
    pub fn qpc_ticks_from_wasapi_100ns(&self, qpc_100ns: u64) -> i64 {
        (((qpc_100ns as i128) * (self.qpc_frequency as i128)) / 10_000_000) as i64
    }
}

/// Measures hardware crystal drift between an audio endpoint's sample clock (`IAudioCaptureClient`
/// `pu64DevicePosition`) and the shared system QPC clock.
#[derive(Debug, Clone)]
pub struct DriftTracker {
    sample_rate: u32,
    anchor_device_pos: Option<u64>,
    anchor_qpc_100ns: Option<u64>,
    last_drift_ppm: Option<f64>,
    last_drift_ms: f64,
}

impl DriftTracker {
    pub fn new(sample_rate: u32) -> Self {
        Self {
            sample_rate: sample_rate.max(1),
            anchor_device_pos: None,
            anchor_qpc_100ns: None,
            last_drift_ppm: None,
            last_drift_ms: 0.0,
        }
    }

    pub fn reset(&mut self) {
        self.anchor_device_pos = None;
        self.anchor_qpc_100ns = None;
    }

    /// Update drift estimate from a packet's `(device_pos, qpc_100ns)`.
    /// Resets anchor automatically on discontinuities.
    pub fn observe(
        &mut self,
        device_pos: u64,
        qpc_100ns: u64,
        is_discontinuity: bool,
    ) -> Option<f64> {
        if is_discontinuity || qpc_100ns == 0 {
            self.reset();
            return self.last_drift_ppm;
        }

        match (self.anchor_device_pos, self.anchor_qpc_100ns) {
            (None, _) | (_, None) => {
                self.anchor_device_pos = Some(device_pos);
                self.anchor_qpc_100ns = Some(qpc_100ns);
                None
            }
            (Some(dev0), Some(qpc0)) => {
                if device_pos <= dev0 || qpc_100ns <= qpc0 {
                    return self.last_drift_ppm;
                }
                let qpc_elapsed_s = ((qpc_100ns - qpc0) as f64) / 10_000_000.0;
                // Require at least 2 seconds of contiguous stream before computing ppm
                if qpc_elapsed_s < 2.0 {
                    return self.last_drift_ppm;
                }
                let dev_elapsed_s = ((device_pos - dev0) as f64) / (self.sample_rate as f64);
                let drift_s = dev_elapsed_s - qpc_elapsed_s;
                let ppm = (drift_s / qpc_elapsed_s) * 1_000_000.0;

                // Reject wild outliers (> 50,000 ppm = 5%) caused by driver position resets
                if ppm.abs() <= 50_000.0 {
                    self.last_drift_ms = drift_s * 1_000.0;
                    self.last_drift_ppm = Some((ppm * 100.0).round() / 100.0);
                }
                self.last_drift_ppm
            }
        }
    }

    pub fn last_drift_ppm(&self) -> Option<f64> {
        self.last_drift_ppm
    }

    pub fn last_drift_ms(&self) -> f64 {
        self.last_drift_ms
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_qpc_offsets_and_clock_drift_ppm() {
        let clock = SessionClock::from_parts(1_000_000, 10_000_000);
        assert_eq!(clock.offset_ms_from_qpc(1_000_000), 0);
        assert_eq!(clock.offset_ms_from_qpc(11_000_000), 1_000);
        assert_eq!(clock.offset_ms_from_wasapi_100ns(1_000_000), 0);
        assert_eq!(clock.offset_ms_from_wasapi_100ns(16_000_000), 1_500);

        let mut drift = DriftTracker::new(48_000);
        assert!(drift.observe(0, 10_000_000, false).is_none());
        // 10.000 seconds QPC elapsed, device advanced by 480,048 frames (+100 ppm)
        let ppm = drift
            .observe(480_048, 110_000_000, false)
            .expect("drift ppm");
        assert!((ppm - 100.0).abs() < 0.1, "expected ~100 ppm, got {}", ppm);

        // Discontinuity resets anchor
        drift.observe(999_999, 120_000_000, true);
        assert!(drift.anchor_device_pos.is_none());
    }
}
